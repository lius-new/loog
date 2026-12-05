//! Workspace operations: tabs of one pane.

use crate::domain::workspace::*;

impl<D: Clone, K: Clone + Ord> Workspace<D, K> {
    // ---- Tabs of one pane ---------------------------------------------------

    /// Labels for a pane's tabs. Duplicate file names receive the shortest
    /// parent path suffix that distinguishes them within that pane.
    pub fn tab_labels(&self, pane: PaneId) -> HashMap<ViewId, String> {
        let Some(pane) = self.panes.get(&pane) else {
            return HashMap::new();
        };
        let mut groups: HashMap<String, Vec<(ViewId, &FileMeta)>> = HashMap::new();
        for id in &pane.items {
            let Some(meta) = self.view_meta(*id) else {
                continue;
            };
            groups
                .entry(meta.name.clone())
                .or_default()
                .push((*id, meta));
        }

        let mut labels = HashMap::with_capacity(pane.items.len());
        for (name, documents) in groups {
            if documents.len() == 1 {
                labels.insert(documents[0].0, name);
                continue;
            }

            let parents = documents
                .iter()
                .map(|(_, meta)| match &meta.resource {
                    ResourceRef::Local { path } => parent_components(path),
                    ResourceRef::Provided { environment, path } => {
                        vec![environment.instance().to_owned(), path.as_str().to_owned()]
                    }
                    // Untitled names carry their own number, so they never collide.
                    ResourceRef::Untitled { .. } => Vec::new(),
                })
                .collect::<Vec<_>>();
            for (index, (id, _)) in documents.iter().enumerate() {
                let parts = &parents[index];
                let mut distinguishing = String::new();
                for depth in 1..=parts.len().max(1) {
                    let candidate = parent_suffix(parts, depth);
                    let normalized = candidate.to_lowercase();
                    let unique = parents.iter().enumerate().all(|(other_index, other)| {
                        other_index == index
                            || parent_suffix(other, depth).to_lowercase() != normalized
                    });
                    distinguishing = candidate;
                    if unique {
                        break;
                    }
                }
                let label = if distinguishing.is_empty() {
                    name.clone()
                } else {
                    format!("{name} — {distinguishing}")
                };
                labels.insert(*id, label);
            }
        }
        labels
    }

    /// Activate a tab of a pane and focus that pane.
    pub fn activate(&mut self, pane: PaneId, id: ViewId) -> bool {
        let Some(target) = self.panes.get_mut(&pane) else {
            return false;
        };
        if !target.contains(id) {
            return false;
        }
        let changed = target.active != Some(id) || self.active_pane != pane;
        target.active = Some(id);
        self.activate_pane(pane);
        changed
    }

    /// Reveal an open document: activate it in the active pane if it is there,
    /// otherwise in the most recent pane that shows it.
    pub fn set_active(&mut self, id: ViewId) {
        if let Some(pane) = self.pane_of(id) {
            self.activate(pane, id);
        }
    }

    pub fn activate_at(&mut self, index: usize) -> bool {
        let Some(id) = self.active_pane_ref().items.get(index).copied() else {
            return false;
        };
        let pane = self.active_pane_mut();
        let changed = pane.active != Some(id);
        pane.active = Some(id);
        changed
    }

    pub fn activate_last(&mut self) -> bool {
        let Some(id) = self.active_pane_ref().items.last().copied() else {
            return false;
        };
        let pane = self.active_pane_mut();
        let changed = pane.active != Some(id);
        pane.active = Some(id);
        changed
    }

    pub fn next(&mut self) {
        self.cycle(1);
    }

    pub fn prev(&mut self) {
        self.cycle(-1);
    }

    pub(crate) fn cycle(&mut self, step: isize) {
        let pane = self.active_pane_mut();
        if let Some(position) = pane
            .active
            .and_then(|active| pane.items.iter().position(|id| *id == active))
        {
            let len = pane.items.len() as isize;
            pane.active = Some(pane.items[(position as isize + step).rem_euclid(len) as usize]);
        }
    }

    /// Move a tab to a final index within its pane while preserving its
    /// document and active state. Returns whether the visible order changed.
    pub fn move_tab(&mut self, pane: PaneId, id: ViewId, target_index: usize) -> bool {
        let Some(pane) = self.panes.get_mut(&pane) else {
            return false;
        };
        let Some(source_index) = pane.items.iter().position(|&file| file == id) else {
            return false;
        };
        let target_index = target_index.min(pane.items.len().saturating_sub(1));
        if source_index == target_index {
            return false;
        }
        let id = pane.items.remove(source_index);
        pane.items.insert(target_index, id);
        true
    }

    /// Remove a tab from one pane. The document is released when no pane
    /// shows it any more, and an emptied pane (other than the last) closes.
    pub fn close_item(&mut self, pane: PaneId, id: ViewId) {
        if !self.panes.get_mut(&pane).is_some_and(|p| p.remove(id)) {
            return;
        }
        for other in self.views.values_mut() {
            if other.associated_source == Some(id) {
                other.associated_source = None;
            }
        }
        if let Some(view) = self.views.remove(&id) {
            match view.target {
                ViewTarget::Text(document) => {
                    let orphan = self.documents.get_mut(&document).is_some_and(|d| {
                        d.view_ids.remove(&id);
                        d.view_ids.is_empty()
                    });
                    if orphan && let Some(d) = self.documents.remove(&document) {
                        self.paths.remove(&d.meta.resource);
                        self.retired.push(Retired::Document(d));
                    }
                }
                ViewTarget::Diff(diff) => {
                    if let Some(d) = self.diffs.remove(&diff) {
                        self.retired.push(Retired::Diff(d));
                    }
                }
                ViewTarget::Builtin(_) => {}
            }
        }
        self.remove_pane_if_empty(pane);
    }

    /// Close a document in every pane that shows it.
    pub fn close(&mut self, id: FileId) {
        for (pane, view) in self.tabs_of(id) {
            self.close_item(pane, view);
        }
    }

    /// Every tab showing a document, in pane order.
    pub fn tabs_of(&self, id: FileId) -> Vec<(PaneId, ViewId)> {
        self.pane_ids()
            .into_iter()
            .flat_map(|pane| {
                self.panes[&pane]
                    .items
                    .iter()
                    .copied()
                    .filter(move |view| self.view_document(*view) == Some(id))
                    .map(move |view| (pane, view))
            })
            .collect()
    }

    /// The documents that closing these tabs would release, i.e. those with no
    /// remaining tab elsewhere.
    pub fn released_by(&self, targets: &[(PaneId, ViewId)]) -> Vec<FileId> {
        let mut released = Vec::new();
        for &(pane, view) in targets {
            if self.pane_of(view) != Some(pane) {
                continue;
            }
            let Some(id) = self.view_document(view) else {
                continue;
            };
            if !released.contains(&id) && self.tabs_of(id).iter().all(|pair| targets.contains(pair))
            {
                released.push(id);
            }
        }
        released
    }
}
