//! Workspace operations: the focused editor.

use crate::domain::workspace::*;

impl<D: Clone, K: Clone + Ord> Workspace<D, K> {
    // ---- The focused editor ------------------------------------------------

    /// Active tab of the active pane.
    pub fn active(&self) -> Option<ViewId> {
        self.active_pane_ref().active
    }

    /// Tabs of the active pane.
    pub fn active_items(&self) -> &[ViewId] {
        &self.active_pane_ref().items
    }

    pub fn preview(&self) -> Option<ViewId> {
        self.active_pane_ref().preview
    }

    pub fn promote_preview(&mut self, pane: PaneId, id: ViewId) -> bool {
        match self.panes.get_mut(&pane) {
            Some(pane) if pane.preview == Some(id) => {
                pane.preview = None;
                true
            }
            _ => false,
        }
    }

    pub fn promote_active_preview(&mut self) -> bool {
        let pane = self.active_pane;
        self.active()
            .is_some_and(|id| self.promote_preview(pane, id))
    }

    pub fn active_meta(&self) -> Option<&FileMeta> {
        self.view_meta(self.active()?)
    }

    /// Path of the active file or diff; built-in pages have none.
    pub fn active_path(&self) -> Option<&Path> {
        if self.active_page().is_some() {
            return None;
        }
        self.active_meta()
            .and_then(|meta| meta.resource.local_path())
    }

    pub fn active_diff(&self) -> Option<&D> {
        self.diff_of(self.active()?)
    }

    pub fn active_page(&self) -> Option<AppPage> {
        self.active().and_then(|id| self.page(id))
    }

    pub fn active_is_settings(&self) -> bool {
        self.active_page() == Some(AppPage::Settings)
    }

    pub fn active_editor(&self) -> Option<Editor<'_>> {
        self.editor(self.active_pane)
    }

    pub fn active_editor_mut(&mut self) -> Option<EditorMut<'_>> {
        self.editor_mut(self.active_pane)
    }

    /// The text editor of a pane's active tab, if that tab is a file.
    pub fn editor(&self, pane: PaneId) -> Option<Editor<'_>> {
        let view = self
            .views
            .get(&self.panes.get(&pane)?.active?)
            .filter(|v| v.accepts_text())?;
        let document = self
            .documents
            .get(&view.document()?)
            .filter(|d| d.is_text())?;
        Some(
            Editor::new(&document.buffer, view.source.selection)
                .with_secondary(&view.source.secondary),
        )
    }

    /// The editor of one specific view: `document` as shown in `pane`, whether
    /// or not it is the pane's active tab.
    pub fn view_editor_mut(&mut self, pane: PaneId, view: ViewId) -> Option<EditorMut<'_>> {
        if !self.panes.get(&pane)?.contains(view) {
            return None;
        }
        let id = self
            .views
            .get(&view)
            .filter(|v| v.accepts_text())?
            .document()?;
        self.document_view_editor_mut(id, view)
    }
    pub(crate) fn document_editor_mut(&mut self, id: FileId) -> Option<EditorMut<'_>> {
        let document = self.documents.get(&id)?;
        let view = self
            .active()
            .filter(|v| {
                self.views
                    .get(v)
                    .is_some_and(|v| v.document() == Some(id) && v.accepts_text())
            })
            .or_else(|| {
                document
                    .view_ids
                    .iter()
                    .copied()
                    .find(|v| self.views.get(v).is_some_and(|v| v.accepts_text()))
            })
            .or_else(|| document.view_ids.iter().next().copied())?;
        self.document_view_editor_mut(id, view)
    }
    pub(crate) fn document_view_editor_mut(
        &mut self,
        id: FileId,
        view: ViewId,
    ) -> Option<EditorMut<'_>> {
        // A read-only document still moves its selection and scrolls, but its editor
        // refuses every change to the text.
        let document = self.documents.get_mut(&id).filter(|d| d.is_text())?;
        let read_only = document.meta.read_only;
        let mut own = None;
        let mut extra = None;
        let mut peers = Vec::new();
        let mut readers = Vec::new();
        for v in self.views.values_mut().filter(|v| v.document() == Some(id)) {
            if v.id == view {
                own = Some(&mut v.source.selection);
                extra = Some(&mut v.source.secondary);
            } else {
                peers.push(&mut v.source.selection);
                peers.extend(v.source.secondary.iter_mut());
            }
            readers.push((
                &mut v.reader.source_byte,
                loog_editor_core::text::Assoc::After,
            ));
        }
        Some(
            EditorMut::new(&mut document.buffer, own?, peers)
                .with_secondary(extra?)
                .with_anchors(readers)
                .with_read_only(read_only),
        )
    }

    pub fn editor_mut(&mut self, pane: PaneId) -> Option<EditorMut<'_>> {
        self.view_editor_mut(pane, self.panes.get(&pane)?.active?)
    }

    /// The diff shown by a pane's active tab.
    pub fn diff(&self, pane: PaneId) -> Option<&D> {
        self.diff_of(self.panes.get(&pane)?.active?)
    }

    pub fn collapsed_diffs(&self, pane: PaneId) -> BTreeSet<K> {
        self.panes
            .get(&pane)
            .and_then(|p| p.active)
            .and_then(|id| self.diff_record(id))
            .map(|d| d.collapsed_diffs.clone())
            .unwrap_or_default()
    }

    pub fn toggle_diff_section(&mut self, pane: PaneId, request: K) {
        let Some(ViewTarget::Diff(id)) = self
            .panes
            .get(&pane)
            .and_then(|p| p.active)
            .and_then(|v| self.views.get(&v))
            .map(|v| v.target)
        else {
            return;
        };
        let d = self.diffs.get_mut(&id).unwrap();
        if !d.collapsed_diffs.insert(request.clone()) {
            d.collapsed_diffs.remove(&request);
        }
    }

    /// The built-in page shown by a pane's active tab.
    pub fn pane_page(&self, pane: PaneId) -> Option<AppPage> {
        let id = self.panes.get(&pane)?.active?;
        self.page(id)
    }

    /// Scroll offset of a pane's active tab.
    pub fn scroll(&self, pane: PaneId) -> (f32, f32) {
        self.panes
            .get(&pane)
            .and_then(|p| p.active)
            .and_then(|v| self.views.get(&v))
            .map_or((0.0, 0.0), |v| (v.source.scroll_x, v.source.scroll_y))
    }

    pub fn set_scroll(&mut self, pane: PaneId, x: f32, y: f32) {
        if let Some(v) = self
            .panes
            .get(&pane)
            .and_then(|p| p.active)
            .and_then(|id| self.views.get_mut(&id))
            .filter(|v| v.presentation == Presentation::Source)
        {
            v.source.scroll_x = x.max(0.0);
            v.source.scroll_y = y.max(0.0);
        }
    }

    pub fn active_scroll(&self) -> (f32, f32) {
        self.scroll(self.active_pane)
    }

    /// Keeps every code view on the same line after the code font changes.
    /// `text` and `diff` are the new-to-old ratios of the editor line height
    /// and the diff row height.
    pub fn rescale_code_scroll(&mut self, text: f32, diff: f32) {
        for v in self.views.values_mut() {
            match v.target {
                ViewTarget::Text(_) => v.source.scroll_y *= text,
                ViewTarget::Diff(_) => v.source.scroll_y *= diff,
                ViewTarget::Builtin(_) => {}
            }
        }
    }

    pub fn set_active_scroll(&mut self, x: f32, y: f32) {
        self.set_scroll(self.active_pane, x, y);
    }

    pub fn active_save_snapshot(&self) -> Option<(FileId, PathBuf, String)> {
        self.save_snapshot(self.active_document()?)
    }
}
