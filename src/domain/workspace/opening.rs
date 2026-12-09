//! Workspace operations: opening.

use crate::domain::workspace::*;

impl<D: Clone, K: Clone + Ord> Workspace<D, K> {
    // ---- Opening -----------------------------------------------------------

    /// Restore only metadata and tab order on the UI thread, without touching
    /// the file or building a line index. The background restorer fills it in.
    pub(crate) fn open_deferred(&mut self, path: PathBuf) -> FileId {
        if let Some(id) = self.file_id_for_path(&path) {
            return self.attach_text_tab(id, OpenMode::Permanent);
        }
        let mut document = OpenDocument::new(
            FileMeta::from_path(path.clone()),
            String::new(),
            DiskState::from_contents(""),
        );
        document.loading = Some(false);
        let id = self.allocate_file_id();
        self.insert_document(id, document);
        self.paths.insert(ResourceRef::local(path), id);
        self.attach_text_tab(id, OpenMode::Permanent)
    }

    pub(crate) fn is_loading(&self, id: FileId) -> bool {
        self.documents.get(&id).is_some_and(|d| d.loading.is_some())
    }

    pub(crate) fn open_error(&self, id: FileId) -> Option<&str> {
        self.documents.get(&id)?.open_error.as_deref()
    }

    pub(crate) fn pane_open_error(&self, pane: PaneId) -> Option<&str> {
        self.open_error(self.pane_document(pane)?)
    }

    pub(crate) fn fail_open(&mut self, id: FileId, path: &Path, error: String) -> bool {
        let Some(document) = self.documents.get_mut(&id).filter(|document| {
            document.loading.is_some() && document.meta.resource.local_path() == Some(path)
        }) else {
            return false;
        };
        document.loading = None;
        document.open_error = Some(error);
        true
    }

    pub(crate) fn loading_indicator(&self, id: FileId) -> bool {
        self.documents
            .get(&id)
            .is_some_and(|d| d.loading == Some(true))
    }

    pub(crate) fn show_restore_indicators(&mut self) -> bool {
        let mut changed = false;
        for document in self.documents.values_mut() {
            if document.loading == Some(false) {
                document.loading = Some(true);
                changed = true;
            }
        }
        changed
    }

    /// Active documents first, followed by tabs in visible order. Shared
    /// documents are prepared once even when shown in more than one pane.
    pub(crate) fn loading_files(&self) -> Vec<(FileId, PathBuf)> {
        let mut ids = Vec::new();
        if let Some(id) = self.active_document() {
            ids.push(id);
        }
        for pane in self.pane_ids() {
            if let Some(id) = self.pane_document(pane) {
                ids.push(id);
            }
        }
        ids.extend(self.ordered_documents());
        let mut seen = std::collections::HashSet::new();
        ids.into_iter()
            .filter(|id| seen.insert(*id) && self.is_loading(*id))
            .filter_map(|id| Some((id, self.meta(id)?.resource.local_path()?.to_path_buf())))
            .collect()
    }

    /// Fill a surviving placeholder in place. Loading must not reactivate,
    /// reorder or resurrect a tab the user moved or closed in the meantime.
    pub(crate) fn install_restored(
        &mut self,
        id: FileId,
        path: &Path,
        prepared: PreparedTextFile,
    ) -> bool {
        let Some(document) = self.documents.get_mut(&id).filter(|d| {
            d.loading.is_some()
                && d.meta.resource.local_path() == Some(path)
                && prepared.0.meta.resource.local_path() == Some(path)
        }) else {
            self.retired.push(Retired::Document(prepared.0));
            return false;
        };
        let mut replacement = prepared.0;
        replacement.recovery = document.recovery.take();
        restore_encoding(&mut replacement);
        replacement.view_ids = std::mem::take(&mut document.view_ids);
        replacement.incarnation = document.incarnation;
        self.retired
            .push(Retired::Document(std::mem::replace(document, replacement)));
        self.clamp_document_views(id);
        true
    }

    /// Puts the other form of an open file into its document: its text in place of its
    /// extension preview, or the preview in place of its text. Tabs, panes and views stay as
    /// they are. Nothing changes when the file is the same form, has unsaved changes, or is
    /// not the document's file.
    pub(crate) fn switch_document_form(
        &mut self,
        id: FileId,
        path: &Path,
        prepared: PreparedTextFile,
    ) -> bool {
        let next_incarnation = self.next_incarnation;
        let Some(document) = self.documents.get_mut(&id).filter(|d| {
            d.meta.resource.local_path() == Some(path)
                && prepared.0.meta.resource.local_path() == Some(path)
                && d.open_error.is_none()
                && d.loading.is_none()
                && prepared.0.open_error.is_none()
                && d.preview.is_some() != prepared.0.preview.is_some()
                && !d.is_dirty()
        }) else {
            self.retired.push(Retired::Document(prepared.0));
            return false;
        };
        let mut replacement = prepared.0;
        replacement.view_ids = std::mem::take(&mut document.view_ids);
        replacement.recovery = document.recovery.take();
        // A new incarnation, so that nothing computed for the old form is taken for this one.
        replacement.incarnation = next_incarnation;
        if replacement.preview.is_none() {
            restore_encoding(&mut replacement);
        }
        let old = std::mem::replace(document, replacement);
        self.next_incarnation += 1;
        let language = self.language_for(path);
        if let Some(document) = self.documents.get_mut(&id) {
            document.meta.lang = language;
        }
        self.retired.push(Retired::Document(old));
        self.clamp_document_views(id);
        true
    }

    pub(crate) fn attach_text_tab(&mut self, id: FileId, mode: OpenMode) -> FileId {
        let pane = self.active_pane;
        let svg = crate::domain::media::is_svg(self.documents[&id].meta.language_hint());
        let presentation = if self.documents[&id].image.is_some() || svg {
            Presentation::Image
        } else {
            Presentation::Source
        };
        let same_document = |v: &ViewId| {
            self.views[v].document() == Some(id)
                && (svg || self.views[v].presentation == presentation)
        };
        let existing = self.panes[&pane]
            .active
            .filter(same_document)
            .or_else(|| self.panes[&pane].items.iter().copied().find(same_document));
        let view = if let Some(view) = existing {
            if mode == OpenMode::Permanent {
                self.promote_preview(pane, view);
            }
            view
        } else {
            let index = self
                .preview_replacement_index(pane, mode)
                .unwrap_or(usize::MAX);
            let source = self
                .tabs_of(id)
                .first()
                .and_then(|(_, v)| self.views.get(v))
                .cloned();
            let view = self.create_view(ViewTarget::Text(id), presentation);
            if let Some(source) = source {
                self.views.get_mut(&view).unwrap().source = source.source;
            }
            self.insert_item(pane, view, index);
            if mode == OpenMode::Preview {
                self.replace_preview_slot(pane, view);
            }
            view
        };
        self.active_pane_mut().active = Some(view);
        id
    }

    pub(crate) fn open_prepared_text(
        &mut self,
        prepared: PreparedTextFile,
        mode: OpenMode,
    ) -> FileId {
        let resource = prepared.0.meta.resource.clone();
        if let Some(id) = self.file_id_for_resource(&resource) {
            if self.open_error(id).is_some() {
                let old = self.documents.remove(&id).expect("failed document exists");
                let mut replacement = prepared.0;
                replacement.view_ids = old.view_ids.clone();
                replacement.recovery = old.recovery.clone();
                if replacement.open_error.is_none() {
                    restore_encoding(&mut replacement);
                }
                self.insert_document(id, replacement);
                self.retired.push(Retired::Document(old));
                self.clamp_document_views(id);
            } else {
                self.retired.push(Retired::Document(prepared.0));
            }
            return self.attach_text_tab(id, mode);
        }
        let id = self.allocate_file_id();
        self.insert_document(id, prepared.0);
        self.paths.insert(resource, id);
        self.attach_text_tab(id, mode)
    }

    /// Whether opening in `mode` takes over the pane's clean preview tab, so the
    /// pane ends up with the same number of tabs.
    pub(crate) fn replaces_clean_preview(&self, pane: PaneId, mode: OpenMode) -> bool {
        mode == OpenMode::Preview
            && self
                .panes
                .get(&pane)
                .and_then(|pane| pane.preview)
                .is_some_and(|preview| !self.is_view_dirty(preview))
    }

    /// Where a new preview tab goes: in place of the pane's clean preview.
    pub(crate) fn preview_replacement_index(
        &mut self,
        pane: PaneId,
        mode: OpenMode,
    ) -> Option<usize> {
        if mode != OpenMode::Preview {
            return None;
        }
        let preview = self.panes[&pane].preview?;
        if self.is_view_dirty(preview) {
            // Defensive promotion: UI edit paths promote eagerly, but no
            // missed path may allow a dirty preview to be replaced.
            self.panes.get_mut(&pane).unwrap().preview = None;
            return None;
        }
        self.panes[&pane]
            .items
            .iter()
            .position(|id| *id == preview)
            // The new tab is inserted before the old preview is closed.
            .map(|index| index + 1)
    }

    /// The one way a document enters the workspace: it gets a fresh incarnation,
    /// so a stale result for an earlier document can never match it.
    pub(crate) fn insert_document(&mut self, id: FileId, mut document: OpenDocument) {
        document.incarnation = self.next_incarnation;
        self.next_incarnation += 1;
        if document.meta.local_path().is_some() {
            document.meta.lang = self.language_for(document.meta.language_hint());
        }
        self.documents.insert(id, document);
    }

    /// The language the file decides: an association first, then the built-in
    /// recognition by name and extension.
    pub(crate) fn language_for(&self, path: &Path) -> ResolvedLanguage {
        self.language_rules
            .resolve(path)
            .unwrap_or_else(|| self.language_registry.resolve_path(path))
    }

    /// Installs new associations and re-recognizes every open file. A document
    /// whose language changes gets a new language generation, so results for
    /// the old language stop matching. Returns whether any document changed.
    pub(crate) fn set_language_rules(
        &mut self,
        registry: Arc<crate::domain::language::Registry>,
        rules: Arc<LanguageRules>,
    ) -> bool {
        let mut changed = false;
        let text = self
            .documents
            .values_mut()
            .filter(|document| document.is_text())
            .map(|document| &mut document.meta);
        let diffs = self.diffs.values_mut().map(|diff| &mut diff.meta);
        for meta in text.chain(diffs) {
            if meta.resource.environment().is_some() {
                continue;
            }
            let language = rules
                .resolve(meta.language_hint())
                .unwrap_or_else(|| registry.resolve_path(meta.language_hint()));
            let generation = meta.language_generation;
            meta.set_language(language);
            changed |= meta.language_generation != generation;
        }
        self.language_registry = registry;
        self.language_rules = rules;
        changed
    }

    pub(crate) fn allocate_file_id(&mut self) -> FileId {
        let id = FileId::new(self.next_file_id);
        self.next_file_id += 1;
        id
    }

    /// Activate an existing single-instance tab wherever it is.
    pub(crate) fn reveal(&mut self, id: ViewId) -> bool {
        match self.pane_of(id) {
            Some(pane) => {
                self.activate(pane, id);
                true
            }
            None => false,
        }
    }

    /// Open the settings page, or focus it if it is already open.
    pub fn open_settings(&mut self) -> ViewId {
        self.open_page(AppPage::Settings)
    }

    /// Open the keymap page, or focus it if it is already open.
    pub fn open_keymap(&mut self) -> ViewId {
        self.open_page(AppPage::Keymap)
    }

    /// Open the extensions page, or focus it if it is already open.
    pub fn open_extensions(&mut self) -> ViewId {
        self.open_page(AppPage::Extensions)
    }

    /// Open a built-in page; each page has at most one tab in the workspace.
    pub fn open_page(&mut self, page: AppPage) -> ViewId {
        if let Some(id) = self.page_id(page) {
            self.reveal(id);
            return id;
        }
        let id = self.create_view(ViewTarget::Builtin(page), Presentation::Source);
        let pane = self.active_pane;
        self.insert_item(pane, id, usize::MAX);
        self.activate(pane, id);
        id
    }

    pub fn page_id(&self, page: AppPage) -> Option<ViewId> {
        self.views
            .values()
            .find(|v| v.target == ViewTarget::Builtin(page))
            .map(|v| v.id)
    }

    /// The built-in page a tab shows, if it is not a file or diff.
    pub fn page(&self, id: ViewId) -> Option<AppPage> {
        match self.views.get(&id)?.target {
            ViewTarget::Builtin(page) => Some(page),
            _ => None,
        }
    }

    pub fn settings_id(&self) -> Option<ViewId> {
        self.page_id(AppPage::Settings)
    }

    pub fn is_settings(&self, id: ViewId) -> bool {
        self.page(id) == Some(AppPage::Settings)
    }

    /// Whether a tab is backed by a file (rather than a diff or settings).
    pub fn is_file(&self, id: ViewId) -> bool {
        self.view_document(id).is_some()
    }

    /// A document view a later run can reopen. A buffer that never had a file
    /// has nothing to reopen; closing the window asks to save it first.
    pub fn is_restorable(&self, id: ViewId) -> bool {
        self.view_document(id)
            .is_some_and(|document| !self.is_untitled(document))
    }
}
