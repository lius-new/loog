//! Workspace operations: panes.

use crate::domain::workspace::*;

impl<D: Clone, K: Clone + Ord> Workspace<D, K> {
    // ---- Panes ------------------------------------------------------------

    pub fn layout(&self) -> &PaneNode {
        &self.layout
    }

    pub fn layout_mut(&mut self) -> &mut PaneNode {
        &mut self.layout
    }

    /// Panes in reading order.
    pub fn pane_ids(&self) -> Vec<PaneId> {
        self.layout.leaves()
    }

    pub fn pane_count(&self) -> usize {
        self.panes.len()
    }

    pub fn active_pane(&self) -> PaneId {
        self.active_pane
    }

    pub fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.get(&id)
    }

    pub(crate) fn active_pane_ref(&self) -> &Pane {
        &self.panes[&self.active_pane]
    }

    pub(crate) fn active_pane_mut(&mut self) -> &mut Pane {
        self.panes
            .get_mut(&self.active_pane)
            .expect("the active pane exists")
    }

    /// Focus a pane. Returns whether the focus changed.
    pub fn activate_pane(&mut self, pane: PaneId) -> bool {
        if !self.panes.contains_key(&pane) {
            return false;
        }
        self.pane_mru.retain(|id| *id != pane);
        self.pane_mru.insert(0, pane);
        let changed = self.active_pane != pane;
        self.active_pane = pane;
        changed
    }

    /// The most recently focused of several candidate panes.
    pub fn most_recent_pane(&self, candidates: &[PaneId]) -> Option<PaneId> {
        self.pane_mru
            .iter()
            .copied()
            .find(|id| candidates.contains(id))
            .or_else(|| candidates.first().copied())
    }

    /// Which pane shows `id`, preferring the active pane, then recency.
    pub fn pane_of(&self, id: ViewId) -> Option<PaneId> {
        self.pane_ids()
            .into_iter()
            .find(|pane| self.panes[pane].contains(id))
    }

    /// Split `pane`, copying its active tab (with its view) into a new pane on
    /// the `direction` side, and focus the new pane. Built-in pages and diffs
    /// exist once, so a pane showing one splits into an empty pane.
    pub fn split(&mut self, pane: PaneId, direction: Direction) -> Option<PaneId> {
        let copied = self.panes.get(&pane)?.active.filter(|id| self.is_file(*id));
        let new = self.add_pane(pane, direction)?;
        if let Some(id) = copied {
            self.copy_item(pane, id, new, 0);
        }
        self.activate_pane(new);
        Some(new)
    }

    /// Replace the layout of a workspace without open tabs by `shape`, whose
    /// leaves are numbered `0..` in reading order. Each leaf becomes a new empty
    /// pane; the new panes are returned in that order.
    pub fn restore_layout(&mut self, mut shape: PaneNode) -> Vec<PaneId> {
        if !self.views.is_empty() {
            return self.pane_ids();
        }
        let count = shape.leaves().len();
        let ids = (0..count)
            .map(|_| {
                let id = PaneId::new(self.next_pane_id);
                self.next_pane_id += 1;
                id
            })
            .collect::<Vec<_>>();
        shape.map_leaves(&mut |leaf| ids[leaf.get() as usize]);
        shape.normalize();
        self.panes = ids.iter().map(|id| (*id, Pane::default())).collect();
        self.layout = shape;
        self.active_pane = ids[0];
        self.pane_mru = ids.clone();
        ids
    }

    /// Split `pane`, leaving the new pane empty and unfocused.
    pub fn split_empty(&mut self, pane: PaneId, direction: Direction) -> Option<PaneId> {
        self.add_pane(pane, direction)
    }

    /// Insert an empty pane next to `pane` without focusing it.
    pub(in crate::domain::workspace) fn add_pane(
        &mut self,
        pane: PaneId,
        direction: Direction,
    ) -> Option<PaneId> {
        let new = PaneId::new(self.next_pane_id);
        if !self.panes.contains_key(&pane) || !self.layout.split(pane, new, direction) {
            return None;
        }
        self.next_pane_id += 1;
        self.panes.insert(new, Pane::default());
        Some(new)
    }

    /// The pane next to the active one in `direction`; among several, the
    /// most recently focused.
    pub fn neighbor(&self, direction: Direction) -> Option<PaneId> {
        // Sizes are proportional, so any area gives the same adjacency.
        const AREA: Rect = Rect::new(0.0, 0.0, 10_000.0, 10_000.0);
        let candidates = self.layout.neighbors(AREA, self.active_pane, direction);
        self.most_recent_pane(&candidates)
    }

    /// Focus the neighbouring pane in `direction`.
    pub fn activate_neighbor(&mut self, direction: Direction) -> bool {
        self.neighbor(direction)
            .is_some_and(|pane| self.activate_pane(pane))
    }

    /// Focus the next (or previous) pane in reading order, wrapping around.
    pub fn activate_next_pane(&mut self, forward: bool) -> bool {
        let panes = self.pane_ids();
        let Some(index) = panes.iter().position(|pane| *pane == self.active_pane) else {
            return false;
        };
        let len = panes.len();
        let next = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
        self.activate_pane(panes[next])
    }

    /// Move the active tab to the neighbouring pane in `direction`, creating
    /// that pane when there is none. A pane's only tab stays put when there is
    /// no neighbour, since splitting would just move the whole pane.
    pub fn move_active_item(&mut self, direction: Direction) -> bool {
        let from = self.active_pane;
        let Some(id) = self.active() else {
            return false;
        };
        let target = match self.neighbor(direction) {
            Some(pane) => pane,
            None if self.active_pane_ref().items.len() > 1 => {
                match self.add_pane(from, direction) {
                    Some(pane) => pane,
                    None => return false,
                }
            }
            None => return false,
        };
        self.move_item(from, id, target, usize::MAX)
    }

    /// Close a pane and all its tabs without prompting; callers resolve dirty
    /// documents first. The last pane only loses its tabs.
    pub fn close_pane(&mut self, pane: PaneId) {
        let Some(items) = self.panes.get(&pane).map(|p| p.items.clone()) else {
            return;
        };
        for id in items {
            self.close_item(pane, id);
        }
        self.remove_pane_if_empty(pane);
    }

    pub(in crate::domain::workspace) fn remove_pane_if_empty(&mut self, pane: PaneId) {
        if self.panes.len() <= 1 || !self.panes.get(&pane).is_some_and(Pane::is_empty) {
            return;
        }
        if !self.layout.remove(pane) {
            return;
        }
        self.panes.remove(&pane);
        self.pane_mru.retain(|id| *id != pane);
        if self.active_pane == pane {
            let next = self
                .pane_mru
                .first()
                .copied()
                .unwrap_or_else(|| self.layout.leaves()[0]);
            self.activate_pane(next);
        }
    }

    /// Insert a reference to an open document into a pane, creating its view
    /// from `view_source`'s view (or the most recently focused one).
    pub(crate) fn insert_item(&mut self, pane: PaneId, id: ViewId, index: usize) {
        let target = self.panes.get_mut(&pane).expect("view destination exists");
        assert!(!target.contains(id), "one view occupies exactly one slot");
        target.items.insert(index.min(target.items.len()), id);
    }

    pub(crate) fn create_view(&mut self, target: ViewTarget, presentation: Presentation) -> ViewId {
        let id = ViewId::new(self.next_view_id);
        self.next_view_id += 1;
        self.views
            .insert(id, DocumentView::new(id, target, presentation));
        if let ViewTarget::Text(document) = target {
            self.documents
                .get_mut(&document)
                .expect("document exists")
                .view_ids
                .insert(id);
        }
        id
    }

    pub(crate) fn insert_diff(
        &mut self,
        pane: PaneId,
        mut meta: FileMeta,
        content: Arc<D>,
    ) -> ViewId {
        if meta.local_path().is_some() {
            meta.lang = self.language_for(meta.language_hint());
        }
        let id = DiffId::new(self.next_diff_id);
        self.next_diff_id += 1;
        let view = self.create_view(ViewTarget::Diff(id), Presentation::Source);
        self.diffs.insert(
            id,
            DiffRecord {
                meta,
                content,
                collapsed_diffs: BTreeSet::new(),
                focused_diff: None,
                view,
            },
        );
        self.insert_item(pane, view, usize::MAX);
        self.activate(pane, view);
        view
    }

    pub fn view_document(&self, id: ViewId) -> Option<FileId> {
        self.views.get(&id)?.document()
    }
    pub fn pane_document(&self, pane: PaneId) -> Option<FileId> {
        self.view_document(self.panes.get(&pane)?.active?)
    }
    pub fn active_document(&self) -> Option<FileId> {
        self.view_document(self.active()?)
    }
    pub fn view(&self, id: ViewId) -> Option<&DocumentView> {
        self.views.get(&id)
    }
    pub fn view_meta(&self, id: ViewId) -> Option<&FileMeta> {
        match self.views.get(&id)?.target {
            ViewTarget::Text(id) => self.meta(id),
            ViewTarget::Diff(id) => Some(&self.diffs.get(&id)?.meta),
            ViewTarget::Builtin(page) => {
                static SETTINGS: std::sync::LazyLock<FileMeta> = std::sync::LazyLock::new(|| {
                    FileMeta::from_path(PathBuf::from(AppPage::Settings.title()))
                });
                static KEYMAP: std::sync::LazyLock<FileMeta> = std::sync::LazyLock::new(|| {
                    FileMeta::from_path(PathBuf::from(AppPage::Keymap.title()))
                });
                static EXTENSIONS: std::sync::LazyLock<FileMeta> = std::sync::LazyLock::new(|| {
                    FileMeta::from_path(PathBuf::from(AppPage::Extensions.title()))
                });
                Some(match page {
                    AppPage::Settings => &SETTINGS,
                    AppPage::Keymap => &KEYMAP,
                    AppPage::Extensions => &EXTENSIONS,
                })
            }
        }
    }
    pub fn is_view_dirty(&self, id: ViewId) -> bool {
        self.view_document(id).is_some_and(|id| self.is_dirty(id))
    }
    pub fn set_presentation(&mut self, id: ViewId, presentation: Presentation) -> bool {
        if presentation == Presentation::Image
            && self
                .view_document(id)
                .and_then(|id| self.documents.get(&id))
                .is_some_and(|doc| {
                    doc.image.is_none() && !crate::domain::media::is_svg(doc.meta.language_hint())
                })
        {
            return false;
        }
        if self
            .view_document(id)
            .and_then(|id| self.documents.get(&id))
            .is_some_and(|doc| doc.image.is_some())
            && presentation != Presentation::Image
        {
            return false;
        }
        let Some(view) = self.views.get_mut(&id).filter(|v| v.document().is_some()) else {
            return false;
        };
        if view.presentation == presentation {
            return false;
        }
        view.presentation = presentation;
        if presentation == Presentation::Source {
            view.associated_source = None;
        }
        view.input_generation += 1;
        if let Some(document) = view.document().and_then(|id| self.documents.get_mut(&id)) {
            document.buffer.break_undo_group();
        }
        if presentation != Presentation::Source {
            for other in self.views.values_mut() {
                if other.associated_source == Some(id) {
                    other.associated_source = None;
                }
            }
        }
        true
    }
    pub fn set_reader_position(&mut self, id: ViewId, position: ReaderPosition) -> bool {
        let Some(document) = self
            .view_document(id)
            .and_then(|id| self.documents.get(&id))
        else {
            return false;
        };
        let view = self.views.get_mut(&id).unwrap();
        view.reader = ReaderPosition {
            source_byte: document
                .buffer
                .clamp(Selection::caret(position.source_byte))
                .cursor,
            block_fraction: if position.block_fraction.is_finite() {
                position.block_fraction.clamp(0.0, 1.0)
            } else {
                0.0
            },
        };
        true
    }
    pub fn activate_document(&mut self, id: FileId) {
        let candidates = self.tabs_of(id);
        let pane = if candidates.iter().any(|(p, _)| *p == self.active_pane) {
            Some(self.active_pane)
        } else {
            self.most_recent_pane(&candidates.iter().map(|(p, _)| *p).collect::<Vec<_>>())
        };
        if let Some(pane) = pane {
            if let Some((_, view)) = candidates
                .iter()
                .find(|(p, v)| *p == pane && self.views[v].accepts_text())
            {
                self.activate(pane, *view);
                return;
            }
            self.activate_pane(pane);
        }
        if self.documents.contains_key(&id) {
            self.attach_text_tab(id, OpenMode::Permanent);
        }
    }
    pub(crate) fn restore_view(
        &mut self,
        pane: PaneId,
        document: FileId,
        saved: &crate::domain::workspace_session::SavedView,
    ) -> ViewId {
        let id = self.create_view(ViewTarget::Text(document), Presentation::Source);
        saved.apply(self.views.get_mut(&id).unwrap());
        self.insert_item(pane, id, usize::MAX);
        if !self.is_loading(document) {
            self.clamp_document_views(document);
        }
        id
    }
    pub(in crate::domain::workspace) fn clamp_document_views(&mut self, id: FileId) {
        if let Some(document) = self.documents.get(&id) {
            for view in self.views.values_mut().filter(|v| v.document() == Some(id)) {
                if document.image.is_some() && view.presentation != Presentation::Image {
                    view.presentation = Presentation::Image;
                    view.input_generation += 1;
                } else if document.image.is_none()
                    && view.presentation == Presentation::Image
                    && !crate::domain::media::is_svg(document.meta.language_hint())
                {
                    view.presentation = Presentation::Source;
                    view.associated_source = None;
                    view.input_generation += 1;
                }
                view.source.selection = document.buffer.clamp(view.source.selection);
                for selection in &mut view.source.secondary {
                    *selection = document.buffer.clamp(*selection);
                }
                view.reader.source_byte = document
                    .buffer
                    .clamp(Selection::caret(view.reader.source_byte))
                    .cursor;
            }
        }
    }

    /// Put a tab into a new pane on `direction`'s side of `target`, moving it
    /// (or copying a file when `copy`). Splitting a pane with its only tab is
    /// a no-op, like VSCode.
    pub fn split_with_item(
        &mut self,
        from: PaneId,
        id: ViewId,
        target: PaneId,
        direction: Direction,
        copy: bool,
    ) -> bool {
        if !self.panes.get(&from).is_some_and(|p| p.contains(id)) || (copy && !self.is_file(id)) {
            return false;
        }
        if !copy && from == target && self.panes[&from].items.len() == 1 {
            return false;
        }
        let Some(new) = self.add_pane(target, direction) else {
            return false;
        };
        if copy {
            self.copy_item(from, id, new, 0)
        } else {
            self.move_item(from, id, new, 0)
        }
    }

    /// Move a tab to another pane (or reorder within one) at `index`, and
    /// activate it there. A pane left empty is removed.
    pub fn move_item(&mut self, from: PaneId, id: ViewId, to: PaneId, index: usize) -> bool {
        if from == to {
            return self.move_tab(from, id, index);
        }
        if !self.panes.get(&from).is_some_and(|p| p.contains(id)) || !self.panes.contains_key(&to) {
            return false;
        }
        let preview = self.panes[&from].is_preview(id);
        self.panes.get_mut(&from).unwrap().remove(id);
        self.insert_item(to, id, index);
        if preview {
            self.replace_preview_slot(to, id);
        }
        self.activate(to, id);
        self.remove_pane_if_empty(from);
        true
    }

    /// Copy a tab into another pane at `index` and activate it there.
    /// Built-in pages and diffs cannot be copied.
    pub fn copy_item(&mut self, from: PaneId, id: ViewId, to: PaneId, index: usize) -> bool {
        if !self.panes.get(&from).is_some_and(|p| p.contains(id))
            || !self.panes.contains_key(&to)
            || !self.is_file(id)
        {
            return false;
        }
        let source = self.views[&id].clone();
        let new = self.create_view(source.target, source.presentation);
        self.views.insert(
            new,
            DocumentView {
                id: new,
                input_generation: 0,
                associated_source: None,
                ..source
            },
        );
        self.insert_item(to, new, index);
        self.activate(to, new);
        true
    }

    /// Give `pane`'s preview slot to `id`, closing a clean previous preview.
    pub(in crate::domain::workspace) fn replace_preview_slot(&mut self, pane: PaneId, id: ViewId) {
        if let Some(old) = self.panes[&pane].preview.filter(|old| *old != id) {
            if self.is_view_dirty(old) {
                self.panes.get_mut(&pane).unwrap().preview = None;
            } else {
                self.close_item(pane, old);
            }
        }
        self.panes.get_mut(&pane).unwrap().preview = Some(id);
    }
}
