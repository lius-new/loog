//! Open documents and the editor panes that show them.
//!
//! Documents are shared: a file opened in two panes has one text buffer, one
//! undo history and one dirty state. Each pane keeps its tab list and preview
//! slot. Independent ViewIds own selection, scroll and presentation state.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::domain::dirty::DirtyCache;
use crate::domain::document::{
    DiskRead, DiskState, DocumentStamp, FileId, FileMeta, ResolvedLanguage,
};
use crate::domain::geometry::Rect;
use crate::domain::identity::{DiffId, ViewId};
use crate::domain::language::LanguageRules;
use crate::domain::pane_layout::{Direction, PaneId, PaneNode};
use crate::domain::view::{DocumentView, Presentation, ReaderPosition, ViewTarget};
use loog_editor_core::text::{Editor, EditorMut, Selection, TextBuffer};
use loog_workspace_api::ResourceRef;

pub use crate::domain::view::AppPage;

#[derive(Clone)]
pub(crate) struct OpenDocument {
    /// Which lifetime of this document services and caches belong to. Zero until
    /// the workspace installs it; see `Workspace::insert_document`.
    pub(crate) incarnation: u64,
    pub(crate) meta: FileMeta,
    pub(crate) buffer: TextBuffer,
    pub(crate) saved_text: Arc<String>,
    pub(crate) saved_format: crate::domain::encoding::TextFormat,
    /// Raw disk bytes and the current unsaved byte interpretation. Neither is
    /// rebuilt from replacement characters when an encoding is selected again.
    pub(crate) disk_bytes: Option<Arc<Vec<u8>>>,
    pub(crate) encoding_bytes: Option<Arc<Vec<u8>>>,
    pub(crate) recovery: Option<crate::domain::workspace_session::SavedEncoding>,
    dirty_cache: Arc<Mutex<DirtyCache>>,
    /// Membership index only. Per-view state lives in Workspace::views.
    pub(crate) view_ids: BTreeSet<ViewId>,
    pub(crate) disk_state: DiskState,
    pub(crate) provider: Option<(loog_workspace_api::ScopeId, Option<String>)>,
    /// A notification requests a baseline check; it is not itself a conflict.
    pub(crate) resource_check: bool,
    /// Last watcher observation, separate from the saved disk baseline. Dirty
    /// conflicts deliberately leave disk_state unchanged.
    pub(crate) disk_observation: u64,
    pub(crate) observed_disk: Option<DiskState>,
    pub(crate) disk_conflict: bool,
    pub(crate) missing_on_disk: bool,
    /// A restored tab has metadata before its text is ready. Never expose its
    /// empty staging buffer to editing, saving or disk reconciliation.
    pub(crate) loading: Option<bool>,
    /// A failed file keeps its tab and path, but never exposes a staging buffer.
    pub(crate) open_error: Option<String>,
    pub(crate) image: Option<Arc<crate::domain::media::Image>>,
    pub(crate) preview: Option<crate::domain::preview::Owner>,
}

impl OpenDocument {
    pub(crate) fn new(meta: FileMeta, contents: String, disk_state: DiskState) -> Self {
        Self::with_buffer(meta, TextBuffer::new(contents), disk_state)
    }

    pub(crate) fn with_buffer(
        meta: FileMeta,
        mut buffer: TextBuffer,
        disk_state: DiskState,
    ) -> Self {
        let saved_format = disk_state.format;
        buffer.initialize_metadata(saved_format.code());
        let saved_text = buffer.text_snapshot();
        let dirty_cache = Arc::new(Mutex::new(DirtyCache::clean(&buffer, &saved_text)));
        Self {
            incarnation: 0,
            meta,
            buffer,
            saved_text,
            saved_format,
            disk_bytes: None,
            encoding_bytes: None,
            recovery: None,
            dirty_cache,
            view_ids: BTreeSet::new(),
            disk_state,
            provider: None,
            resource_check: false,
            disk_observation: 0,
            observed_disk: None,
            disk_conflict: false,
            missing_on_disk: false,
            loading: None,
            open_error: None,
            image: None,
            preview: None,
        }
    }

    /// The identity of this document's text, language and lifetime right now.
    /// Results keyed by an older stamp must not be shown or published.
    pub(crate) fn stamp(&self, id: FileId) -> DocumentStamp {
        DocumentStamp::new(
            id,
            self.incarnation,
            self.meta.language_generation,
            &self.buffer,
        )
    }

    /// Whether this tab edits a file on disk (not a diff or the settings page).
    pub(crate) fn is_text(&self) -> bool {
        self.loading.is_none()
            && self.open_error.is_none()
            && self.image.is_none()
            && self.preview.is_none()
    }

    pub(crate) fn format(&self) -> crate::domain::encoding::TextFormat {
        crate::domain::encoding::TextFormat::from_code(self.buffer.metadata())
    }
    /// Whether the text is small enough, and held as one string, to be given to language
    /// servers. A document whose text stays in its file has no string to give: a server would
    /// be told it is empty, and answer for that, whatever limit is set.
    pub(crate) fn within_language_limit(&self, max_bytes: usize) -> bool {
        !self.buffer.is_file_backed() && self.buffer.len() <= max_bytes
    }
    /// Whether extensions are told of this document and can read its text.
    pub(crate) fn readable_by_extensions(&self, max_bytes: usize) -> bool {
        self.is_text() && self.meta.extension_path().is_some() && self.within_language_limit(max_bytes)
    }
    pub(crate) fn is_dirty(&self) -> bool {
        if !self.is_text() {
            return false;
        }
        if self.format() != self.saved_format {
            return true;
        }
        // Its text is never held as a string, so it is dirty exactly when it differs from the file.
        if let Some(unchanged) = self.buffer.file_unchanged() {
            return !unchanged;
        }
        self.dirty_cache
            .lock()
            .unwrap()
            .is_dirty(&self.buffer, &self.saved_text)
    }
}

/// Diff payloads have their own identity and never allocate a text buffer.
#[derive(Clone)]
pub(crate) struct DiffRecord<D, K> {
    pub(crate) meta: FileMeta,
    pub(crate) content: Arc<D>,
    pub(crate) collapsed_diffs: BTreeSet<K>,
    pub(crate) focused_diff: Option<K>,
    pub(crate) view: ViewId,
}

/// One editor pane: an ordered tab list with an active and a preview tab.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pane {
    pub(crate) items: Vec<ViewId>,
    pub(crate) active: Option<ViewId>,
    /// The one replaceable tab of this pane.
    pub(crate) preview: Option<ViewId>,
}

impl Pane {
    pub fn items(&self) -> &[ViewId] {
        &self.items
    }

    pub fn active(&self) -> Option<ViewId> {
        self.active
    }

    pub fn preview(&self) -> Option<ViewId> {
        self.preview
    }

    pub fn is_preview(&self, id: ViewId) -> bool {
        self.preview == Some(id)
    }

    pub fn contains(&self, id: ViewId) -> bool {
        self.items.contains(&id)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Remove a tab, activating its right neighbour (or the new last tab).
    fn remove(&mut self, id: ViewId) -> bool {
        let Some(index) = self.items.iter().position(|item| *item == id) else {
            return false;
        };
        self.items.remove(index);
        if self.preview == Some(id) {
            self.preview = None;
        }
        if self.active == Some(id) {
            self.active = self
                .items
                .get(index.min(self.items.len().saturating_sub(1)))
                .copied();
        }
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconcileResult {
    Unchanged(PathBuf),
    Reloaded(PathBuf),
    Conflict(PathBuf),
    Missing(PathBuf),
    Failed(PathBuf, String),
    /// A local watcher must not reconcile a provided resource.
    Provided(ResourceRef),
}

#[derive(Clone)]
pub struct PreparedDiskUpdate {
    pub(crate) id: FileId,
    pub(crate) path: PathBuf,
    pub(crate) expected_disk: DiskState,
    pub(crate) expected_observation: u64,
    pub(crate) expected_saved: Arc<String>,
    pub(crate) expected_version: u64,
    pub(crate) replacement: OpenDocument,
    pub(crate) outcome: ReconcileResult,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenMode {
    Preview,
    Permanent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResourceResolution {
    Check,
    KeepEditor,
    Reload,
}

/// Constructed entirely on a worker; installing it does not scan the text.
pub(crate) struct PreparedTextFile(OpenDocument);

impl PreparedTextFile {
    pub(crate) fn text_snapshot(&self) -> Arc<String> {
        self.0.buffer.text_snapshot()
    }
    pub(crate) fn with_provider_root(mut self, root: Option<ResourceRef>) -> Self {
        self.0.meta.provider_root = root;
        self
    }
    pub(crate) fn is_failed(&self) -> bool {
        self.0.open_error.is_some()
    }
    pub(crate) fn read_only(mut self) -> Self {
        self.0.meta.read_only = true;
        self
    }
    pub(crate) fn with_read_override(
        mut self,
        format: Option<crate::domain::encoding::TextFormat>,
    ) -> Self {
        self.0.meta.read_override = format;
        self
    }
    pub(crate) fn with_resource_language(
        mut self,
        relative: Option<Vec<String>>,
        language: ResolvedLanguage,
    ) -> Self {
        self.0.meta.provider_relative = relative;
        self.0.meta.set_language(language);
        self
    }
    pub(crate) fn offline(
        resource: ResourceRef,
        name: String,
        recovery: Option<crate::domain::workspace_session::SavedEncoding>,
    ) -> Self {
        let contents = recovery
            .as_ref()
            .and_then(|r| r.saved_text.as_ref())
            .map(|s| s.as_ref().clone())
            .unwrap_or_default();
        let mut disk = DiskState::from_contents(&contents);
        if let Some(recovery) = &recovery {
            disk.format = recovery.saved;
        }
        let mut value = Self::with_resource(resource, name, contents, disk);
        if recovery
            .as_ref()
            .is_none_or(|r| r.saved_text.is_none() && r.unsaved_text.is_none())
        {
            value.0.open_error =
                Some("Resource is offline. Connect its provider and open the file again.".into());
        }
        value.0.recovery = recovery;
        if value.0.open_error.is_none() {
            restore_encoding(&mut value.0);
        }
        value
    }
    pub(crate) fn provided(
        resource: ResourceRef,
        name: String,
        scope: loog_workspace_api::ScopeId,
        revision: Option<String>,
        decoded: crate::domain::encoding::DecodedText,
    ) -> Self {
        let mut disk = DiskState::from_contents(&decoded.text);
        disk.size = decoded.bytes.len() as u64;
        disk.format = decoded.format;
        let mut value = Self::with_resource(resource, name, decoded.text, disk);
        value.0.meta.encoding_source = decoded.source;
        value.0.disk_bytes = Some(decoded.bytes.clone());
        value.0.encoding_bytes = Some(decoded.bytes);
        value.0.provider = Some((scope, revision));
        value
    }
    pub(crate) fn with_file_options(
        mut self,
        options: loog_editor_core::text::FileOptions,
    ) -> Self {
        self.0.buffer.initialize_file_options(options);
        self
    }

    pub(crate) fn image(
        path: PathBuf,
        image: crate::domain::media::Image,
        disk: DiskState,
    ) -> Self {
        let mut value = Self::with_disk_state(path, String::new(), disk);
        value.0.image = Some(Arc::new(image));
        value
    }
    pub(crate) fn provided_image(
        resource: ResourceRef,
        name: String,
        scope: loog_workspace_api::ScopeId,
        revision: Option<String>,
        image: crate::domain::media::Image,
    ) -> Self {
        let disk = DiskState {
            modified_time: None,
            size: image.byte_len,
            content_hash: image.identity,
            format: Default::default(),
        };
        let mut value = Self::with_resource(resource, name, String::new(), disk);
        value.0.image = Some(Arc::new(image));
        value.0.provider = Some((scope, revision));
        value
    }

    pub(crate) fn with_preview(
        mut self,
        bytes: Option<Arc<Vec<u8>>>,
        owner: crate::domain::preview::Owner,
    ) -> Self {
        if let Some(bytes) = bytes {
            self.0.disk_state.content_hash = crate::domain::document_snapshot::bytes_hash(&bytes);
            self.0.disk_state.size = bytes.len() as u64;
            self.0.disk_bytes = Some(bytes);
        }
        self.0.preview = Some(owner);
        self
    }

    pub(crate) fn with_provider(
        mut self,
        scope: loog_workspace_api::ScopeId,
        revision: Option<String>,
    ) -> Self {
        self.0.provider = Some((scope, revision));
        self
    }
    pub(crate) fn failed(path: PathBuf, error: String) -> Self {
        let mut value = Self::with_disk_state(path, String::new(), DiskState::from_contents(""));
        value.0.open_error = Some(error);
        value
    }

    pub fn with_encoding(
        path: PathBuf,
        decoded: crate::domain::encoding::DecodedText,
        disk: DiskState,
    ) -> Self {
        let mut value = Self::with_disk_state(path, decoded.text, disk);
        value.0.meta.encoding_source = decoded.source;
        // Empty means the reader did not retain the bytes (lossless UTF-8).
        if !decoded.bytes.is_empty() {
            value.0.disk_bytes = Some(decoded.bytes.clone());
            value.0.encoding_bytes = Some(decoded.bytes);
        }
        value
    }
    /// A document whose text stays in its file (see `TextBuffer::from_file`).
    pub(crate) fn file_backed(path: PathBuf, buffer: TextBuffer, disk: DiskState) -> Self {
        let mut value = Self(OpenDocument::with_buffer(
            FileMeta::from_path(path),
            buffer,
            disk,
        ));
        value.0.meta.encoding_source = crate::domain::encoding::EncodingSource::Utf8;
        value
    }
    pub fn with_disk_state(path: PathBuf, contents: String, disk: DiskState) -> Self {
        Self(OpenDocument::new(FileMeta::from_path(path), contents, disk))
    }

    pub fn with_resource(
        resource: ResourceRef,
        name: String,
        contents: String,
        disk: DiskState,
    ) -> Self {
        Self(OpenDocument::new(
            FileMeta::provided(resource, name),
            contents,
            disk,
        ))
    }
}

#[derive(Clone)]
pub struct Workspace<D, K> {
    pub(crate) documents: HashMap<FileId, OpenDocument>,
    pub(crate) paths: HashMap<ResourceRef, FileId>,
    pub(crate) views: HashMap<ViewId, DocumentView>,
    pub(crate) diffs: HashMap<DiffId, DiffRecord<D, K>>,
    next_view_id: u64,
    next_diff_id: u64,
    pub(crate) panes: HashMap<PaneId, Pane>,
    pub(crate) layout: PaneNode,
    pub(crate) active_pane: PaneId,
    /// Panes by recency of focus, most recent first.
    pub(crate) pane_mru: Vec<PaneId>,
    pub(crate) next_file_id: u64,
    next_incarnation: u64,
    /// File associations from settings, tried before the built-in recognition.
    language_rules: Arc<LanguageRules>,
    language_registry: Arc<crate::domain::language::Registry>,
    pub(crate) next_pane_id: u64,
    retired: Vec<Retired<D, K>>,
}

#[derive(Clone)]
pub(crate) enum Retired<D, K> {
    Document(OpenDocument),
    Update(PreparedDiskUpdate),
    Diff(DiffRecord<D, K>),
}

impl<D: Clone, K: Clone + Ord> Workspace<D, K> {
    pub(crate) fn take_retired(&mut self) -> Vec<Retired<D, K>> {
        std::mem::take(&mut self.retired)
    }

    pub fn mark_saved_with_disk(&mut self, id: FileId, disk: DiskState) -> bool {
        let Some(document) = self.documents.get_mut(&id) else {
            return false;
        };
        if !document.is_text() {
            return false;
        }
        document.saved_text = Arc::new(document.buffer.text().to_owned());
        document
            .buffer
            .initialize_metadata((document.buffer.metadata() & !255) | disk.format.code());
        document.saved_format = disk.format;
        document.disk_bytes = None;
        document.encoding_bytes = None;
        if document.meta.read_override.is_some() {
            document.meta.read_override = Some(disk.format);
        }
        document.disk_state = disk;
        document.disk_conflict = false;
        document.missing_on_disk = false;
        document.buffer.break_undo_group();
        true
    }

    pub fn reconcile_with_disk(&mut self, id: FileId, observation: DiskRead) -> ReconcileResult {
        let Some(document) = self.documents.get(&id) else {
            return ReconcileResult::Failed(PathBuf::new(), "Document is not open.".into());
        };
        let Some(path) = document.meta.resource.local_path().map(Path::to_path_buf) else {
            return ReconcileResult::Provided(document.meta.resource.clone());
        };
        if !document.is_text() {
            return ReconcileResult::Unchanged(path);
        }
        let dirty = document.is_dirty();
        let previous = document.disk_state.clone();
        let (contents, current, bytes) = match observation {
            DiskRead::Found {
                contents,
                state,
                bytes,
            } => (contents, state, bytes),
            DiskRead::Missing => {
                if let Some(document) = self.documents.get_mut(&id) {
                    document.disk_observation += 1;
                    document.observed_disk = None;
                    document.missing_on_disk = true;
                    document.disk_conflict = dirty;
                }
                return ReconcileResult::Missing(path);
            }
            DiskRead::Failed(error) => return ReconcileResult::Failed(path, error),
        };
        if let Some(document) = self.documents.get_mut(&id) {
            document.disk_observation += 1;
            document.observed_disk = Some(current.clone());
        }
        if previous.content_hash == current.content_hash && previous.size == current.size {
            if let Some(document) = self.documents.get_mut(&id) {
                document.disk_state = current;
                document.missing_on_disk = false;
                document.disk_conflict = false;
            }
            return ReconcileResult::Unchanged(path);
        }
        let document = self.documents.get_mut(&id).expect("document remains open");
        document.missing_on_disk = false;
        if dirty {
            document.disk_conflict = true;
            ReconcileResult::Conflict(path)
        } else {
            replace_buffer_from_disk(document, contents.clone());
            document.saved_text = Arc::new(contents);
            document.buffer.initialize_metadata(current.format.code());
            document.saved_format = current.format;
            document.disk_bytes = bytes.clone();
            document.encoding_bytes = bytes;
            document.disk_state = current;
            document.disk_conflict = false;
            self.clamp_document_views(id);
            ReconcileResult::Reloaded(path)
        }
    }

    /// A document whose text stays in its file, when the file on disk is not the one it
    /// reads: reload it if it has no edits, otherwise it is a conflict the user resolves.
    pub fn reconcile_large(
        &mut self,
        id: FileId,
        file: loog_editor_core::text::SharedSource,
        current: DiskState,
    ) -> ReconcileResult {
        let Some(document) = self.documents.get_mut(&id) else {
            return ReconcileResult::Failed(PathBuf::new(), "Document is not open.".into());
        };
        let Some(path) = document.meta.resource.local_path().map(Path::to_path_buf) else {
            return ReconcileResult::Provided(document.meta.resource.clone());
        };
        let dirty = document.is_dirty();
        document.disk_observation += 1;
        document.observed_disk = Some(current.clone());
        document.missing_on_disk = false;
        if dirty {
            document.disk_conflict = true;
            return ReconcileResult::Conflict(path);
        }
        document.buffer.reload_file(file);
        document.buffer.initialize_metadata(current.format.code());
        document.saved_text = document.buffer.text_snapshot();
        document.saved_format = current.format;
        document.disk_state = current;
        document.disk_conflict = false;
        self.clamp_document_views(id);
        ReconcileResult::Reloaded(path)
    }

    /// Replace a file-backed document by what is on disk now, whatever it had.
    pub fn accept_disk_large(
        &mut self,
        id: FileId,
        file: loog_editor_core::text::SharedSource,
        disk: DiskState,
    ) -> Result<(), String> {
        let document = self
            .documents
            .get_mut(&id)
            .ok_or_else(|| "Document is not open.".to_owned())?;
        document.buffer.reload_file(file);
        document.buffer.initialize_metadata(disk.format.code());
        document.saved_text = document.buffer.text_snapshot();
        document.saved_format = disk.format;
        document.disk_state = disk;
        document.disk_conflict = false;
        document.missing_on_disk = false;
        self.clamp_document_views(id);
        Ok(())
    }

    pub fn accept_disk_with(
        &mut self,
        id: FileId,
        contents: String,
        disk: DiskState,
    ) -> Result<(), String> {
        let document = self
            .documents
            .get_mut(&id)
            .ok_or_else(|| "Document is not open.".to_owned())?;
        if !document.is_text() {
            return Err("Diff documents are read-only.".to_owned());
        }
        replace_buffer_from_disk(document, contents.clone());
        document.saved_text = Arc::new(contents);
        document.buffer.initialize_metadata(disk.format.code());
        document.saved_format = disk.format;
        document.disk_bytes = None;
        document.encoding_bytes = None;
        if document.meta.read_override.is_some() {
            document.meta.read_override = Some(disk.format);
        }
        document.disk_state = disk;
        document.disk_conflict = false;
        document.missing_on_disk = false;
        self.clamp_document_views(id);
        Ok(())
    }

    pub fn keep_editor_with_disk(&mut self, id: FileId, disk: Option<DiskState>) -> bool {
        let Some(document) = self.documents.get_mut(&id) else {
            return false;
        };
        if !document.is_text() {
            return false;
        }
        if let Some(state) = disk {
            document.disk_state = state;
        }
        document.disk_conflict = false;
        true
    }

    pub fn move_path_with_disk(
        &mut self,
        old_path: &Path,
        new_path: PathBuf,
        disk: DiskState,
    ) -> bool {
        self.retarget_resource(&ResourceRef::local(old_path), new_path, disk)
    }

    /// Open an empty buffer that has no file yet, numbered after the ones in use.
    pub fn open_untitled(&mut self) -> FileId {
        let number = (1..)
            .find(|number| !self.paths.contains_key(&ResourceRef::untitled(*number)))
            .expect("an unused untitled number");
        let prepared = PreparedTextFile::with_resource(
            ResourceRef::untitled(number),
            format!("Untitled-{number}"),
            String::new(),
            DiskState::from_contents(""),
        );
        self.open_prepared_text(prepared, OpenMode::Permanent)
    }

    /// Whether `id` is a buffer that has never been given a file.
    pub fn is_untitled(&self, id: FileId) -> bool {
        self.documents
            .get(&id)
            .is_some_and(|document| document.meta.resource.is_untitled())
    }

    /// Give an untitled buffer its file. Views, history and edits stay; the
    /// text is still unsaved until the write that follows is acknowledged.
    pub fn name_untitled(&mut self, id: FileId, path: PathBuf) -> bool {
        let Some(resource) = self
            .documents
            .get(&id)
            .map(|document| document.meta.resource.clone())
            .filter(ResourceRef::is_untitled)
        else {
            return false;
        };
        // Another open document already owns that file.
        if self.file_id_for_path(&path).is_some() {
            return false;
        }
        self.retarget_resource(&resource, path, DiskState::from_contents(""))
    }

    fn retarget_resource(&mut self, old: &ResourceRef, new_path: PathBuf, disk: DiskState) -> bool {
        let Some(id) = self.paths.remove(old) else {
            return false;
        };
        let language = self.language_for(&new_path);
        let Some(document) = self.documents.get_mut(&id) else {
            return false;
        };
        // The file decides the language, so a rename may change it. Results
        // computed for the old language must stop matching, which only a bumped
        // generation guarantees; a plain rename within one language keeps it.
        let previous = std::mem::replace(&mut document.meta, FileMeta::from_path(new_path.clone()));
        document.meta.lang = language;
        document.meta.language_generation =
            previous.language_generation + u64::from(previous.lang != document.meta.lang);
        document.meta.encoding_source = previous.encoding_source;
        document.meta.read_override = previous.read_override;
        document.disk_state = disk;
        document.missing_on_disk = false;
        self.paths.insert(ResourceRef::local(new_path), id);
        self.clamp_document_views(id);
        true
    }

    /// Apply provider-supplied path mappings without interpreting their paths.
    /// Disk revisions are checked again before saving at the new identities.
    pub fn relocate_resources(
        &mut self,
        environment: &loog_workspace_api::EnvironmentKey,
        entries: &[loog_workspace_api::ResourceMove],
    ) -> Result<(), String> {
        let mut sources = std::collections::HashSet::new();
        let mut targets = std::collections::HashSet::new();
        let mut updates = Vec::new();
        for entry in entries {
            let source = ResourceRef::Provided {
                environment: environment.clone(),
                path: entry.source.clone(),
            };
            let target = ResourceRef::Provided {
                environment: environment.clone(),
                path: entry.target.clone(),
            };
            if !sources.insert(source.clone())
                || !targets.insert(target.clone())
                || entry.name.is_empty()
            {
                return Err("Invalid resource rename mapping".into());
            }
            if let Some(id) = self.file_id_for_resource(&source) {
                let language = self.language_registry.resolve_filename(&entry.name);
                updates.push((id, source, target, entry.name.clone(), language));
            }
        }
        for (_, _, target, _, _) in &updates {
            if self.file_id_for_resource(target).is_some() && !sources.contains(target) {
                return Err("Renamed resource is already open as another document".into());
            }
        }
        for (_, source, _, _, _) in &updates {
            self.paths.remove(source);
        }
        for (id, _, target, name, language) in updates {
            let document = self.documents.get_mut(&id).unwrap();
            document.meta.resource = target.clone();
            document.meta.name = name;
            document.meta.provider_relative = None;
            document.meta.lang = language;
            document.meta.language_generation += 1;
            document.disk_conflict = true;
            document.missing_on_disk = false;
            self.paths.insert(target, id);
        }
        Ok(())
    }

    pub fn new() -> Self {
        let pane = PaneId::new(1);
        Self {
            documents: HashMap::new(),
            paths: HashMap::new(),
            views: HashMap::new(),
            diffs: HashMap::new(),
            next_view_id: 1,
            next_diff_id: 1,
            panes: HashMap::from([(pane, Pane::default())]),
            layout: PaneNode::Leaf(pane),
            active_pane: pane,
            pane_mru: vec![pane],
            next_file_id: 1,
            next_incarnation: 1,
            language_rules: Arc::default(),
            language_registry: crate::domain::language::Registry::builtin(),
            next_pane_id: 2,
            retired: Vec::new(),
        }
    }
}

/// External reloads reset edit history but retain each view's caret and
/// selection as far as the new document length permits. Scroll positions
/// live in the views and are therefore preserved as well.
pub(crate) fn replace_buffer_from_disk(document: &mut OpenDocument, contents: String) {
    document.buffer.reload(contents);
}

fn parent_components(path: &Path) -> Vec<String> {
    path.parent()
        .into_iter()
        .flat_map(Path::components)
        .filter_map(|component| {
            let value = component.as_os_str().to_string_lossy();
            (!value.is_empty() && value != "\\" && value != "/").then(|| value.into_owned())
        })
        .collect()
}

/// A path without the Windows verbatim prefix, for comparing spellings.
fn comparable(path: &Path) -> &Path {
    let Some(value) = path.to_str() else {
        return path;
    };
    match value.strip_prefix(r"\\?\") {
        Some(local) if local.as_bytes().get(1) == Some(&b':') => Path::new(local),
        _ => path,
    }
}

fn parent_suffix(parts: &[String], depth: usize) -> String {
    let start = parts.len().saturating_sub(depth);
    parts[start..].join("/")
}

mod disk;
mod documents;
mod editor;
#[cfg(test)]
mod media_tests;
mod opening;
mod panes;
mod tabs;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;

pub(crate) fn restore_encoding(document: &mut OpenDocument) {
    if let Some(recovery) = document.recovery.take() {
        let restore_unsaved = recovery.unsaved_text.is_some();
        let ending = recovery.line_ending.as_deref().and_then(|e| match e {
            "LF" => Some(loog_editor_core::text::LineEnding::Lf),
            "CRLF" => Some(loog_editor_core::text::LineEnding::Crlf),
            _ => None,
        });
        document.meta.read_override = recovery.read_override;
        if let Some(text) = recovery.unsaved_text {
            document.open_error = None;
            document.loading = None;
            let disk_changed = document.buffer.text()
                != recovery
                    .saved_text
                    .as_ref()
                    .map_or(document.buffer.text(), |text| text.as_str())
                || document.saved_format != recovery.saved;
            document.buffer = TextBuffer::new(text.as_ref().clone());
            document.saved_text = recovery
                .saved_text
                .unwrap_or_else(|| Arc::new(String::new()));
            document.saved_format = recovery.saved;
            document.disk_conflict = disk_changed;
            document.buffer.initialize_metadata(recovery.current.code());
            document.encoding_bytes = recovery.source_bytes;
        }
        if let Some(ending) = ending.filter(|e| {
            restore_unsaved
                || document.buffer.line_count() == 1
                || document.buffer.line_ending() == e.text()
        }) {
            document.buffer.initialize_line_ending(ending);
        }
    }
}
