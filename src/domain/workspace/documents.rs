//! Workspace operations: documents.

use crate::domain::workspace::*;

impl<D: Clone, K: Clone + Ord> Workspace<D, K> {
    // ---- Documents ---------------------------------------------------------

    /// Every open document, in pane order then tab order, without repeats.
    pub(crate) fn ordered_documents(&self) -> Vec<FileId> {
        let mut ids = Vec::new();
        for pane in self.pane_ids() {
            for view in &self.panes[&pane].items {
                if let Some(id) = self.view_document(*view)
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
        }
        ids
    }

    pub fn open_paths(&self) -> Vec<PathBuf> {
        self.ordered_documents()
            .into_iter()
            .filter_map(|id| self.documents.get(&id))
            .filter(|document| document.is_text())
            .filter_map(|document| document.meta.resource.local_path().map(Path::to_path_buf))
            .collect()
    }

    pub fn meta(&self, id: FileId) -> Option<&FileMeta> {
        self.documents.get(&id).map(|document| &document.meta)
    }

    /// The diff shown by tab `id`, if it is a diff tab.
    pub fn diff_of(&self, id: ViewId) -> Option<&D> {
        Some(&self.diff_record(id)?.content)
    }
    pub(crate) fn diff_record(&self, id: ViewId) -> Option<&DiffRecord<D, K>> {
        let ViewTarget::Diff(id) = self.views.get(&id)?.target else {
            return None;
        };
        self.diffs.get(&id)
    }

    pub fn is_diff(&self, id: ViewId) -> bool {
        self.diff_record(id).is_some()
    }

    pub fn file_id_for_path(&self, path: &Path) -> Option<FileId> {
        self.file_id_for_resource(&ResourceRef::local(path))
    }

    pub fn file_id_for_resource(&self, resource: &ResourceRef) -> Option<FileId> {
        if let Some(id) = self.paths.get(resource) {
            return Some(*id);
        }
        let path = resource.local_path()?;
        // `\\?\D:\dir` (from `fs::canonicalize`, as the file tree reports) and
        // `D:\dir` (from the shell or a dialog) name the same file.
        let wanted = comparable(path);
        self.paths.iter().find_map(|(open, id)| {
            open.local_path()
                .filter(|path| comparable(path) == wanted)
                .map(|_| *id)
        })
    }

    pub fn is_dirty(&self, id: FileId) -> bool {
        self.documents
            .get(&id)
            .is_some_and(|document| document.is_dirty())
    }

    pub fn dirty_paths(&self) -> Vec<PathBuf> {
        self.dirty_file_ids()
            .into_iter()
            .filter_map(|id| self.documents.get(&id))
            .filter_map(|document| document.meta.resource.local_path().map(Path::to_path_buf))
            .collect()
    }

    pub fn dirty_file_ids(&self) -> Vec<FileId> {
        self.ordered_documents()
            .into_iter()
            .filter(|id| self.is_dirty(*id))
            .collect()
    }

    pub fn has_dirty_paths_under(&self, root: &Path) -> bool {
        self.documents.iter().any(|(id, document)| {
            document
                .meta
                .resource
                .local_path()
                .is_some_and(|path| path.starts_with(root))
                && self.is_dirty(*id)
        })
    }

    pub fn has_disk_conflict(&self, id: FileId) -> bool {
        self.documents
            .get(&id)
            .is_some_and(|document| document.is_text() && document.disk_conflict)
    }

    pub fn is_missing_on_disk(&self, id: FileId) -> bool {
        self.documents
            .get(&id)
            .is_some_and(|document| document.is_text() && document.missing_on_disk)
    }

    pub fn set_encoding(
        &mut self,
        id: FileId,
        format: crate::domain::encoding::TextFormat,
    ) -> Result<bool, String> {
        format.validate()?;
        let document = self.documents.get_mut(&id).ok_or("Document is not open")?;
        if !document.is_text() {
            return Err("Document is loading".into());
        }
        if document.format() == format {
            return Ok(false);
        }
        document
            .buffer
            .set_metadata((document.buffer.metadata() & !255) | format.code());
        document.buffer.break_undo_group();

        Ok(true)
    }

    pub(crate) fn set_decoded_encoding(
        &mut self,
        id: FileId,
        decoded: crate::domain::encoding::DecodedText,
    ) -> Result<bool, String> {
        let metadata = self
            .documents
            .get(&id)
            .ok_or("Document is not open")?
            .buffer
            .metadata();
        self.document_editor_mut(id)
            .ok_or("Document is not editable")?
            .replace_with_metadata(&decoded.text, (metadata & !255) | decoded.format.code())
            .map_err(|error| error.to_string())?;
        let document = self.documents.get_mut(&id).ok_or("Document is not open")?;
        document.encoding_bytes = Some(decoded.bytes);
        document.meta.read_override = Some(decoded.format);
        document.meta.encoding_source = decoded.source;
        self.clamp_document_views(id);
        Ok(true)
    }

    /// Whether the document's text stays in its file, so it is saved by `file_save_snapshot`.
    pub fn is_file_backed(&self, id: FileId) -> bool {
        self.documents
            .get(&id)
            .is_some_and(|d| d.is_text() && d.buffer.is_file_backed())
    }

    pub fn file_save_snapshot(
        &self,
        id: FileId,
    ) -> Option<crate::domain::document::FileSaveSnapshot> {
        let document = self.documents.get(&id).filter(|d| d.is_text())?;
        Some(crate::domain::document::FileSaveSnapshot {
            stamp: document.stamp(id),
            path: document.meta.resource.local_path()?.to_path_buf(),
            pieces: document.buffer.file_pieces()?,
            format: document.format(),
        })
    }

    /// A completed write of a file-backed document. Its text now is the file just written, so it
    /// is read from there again, unless it was edited since the snapshot, which stays unsaved.
    pub fn mark_file_saved(
        &mut self,
        saved: &crate::domain::document::FileSaveSnapshot,
        file: loog_editor_core::text::SharedSource,
        disk: DiskState,
    ) -> bool {
        let Some(document) = self.documents.get_mut(&saved.stamp.document).filter(|d| {
            d.is_text()
                && d.incarnation == saved.stamp.incarnation
                && d.meta.resource.local_path() == Some(saved.path.as_path())
        }) else {
            return false;
        };
        document.disk_state = disk;
        document.disk_conflict = false;
        document.missing_on_disk = false;
        if document.buffer.version() == saved.stamp.version {
            document.buffer.break_undo_group();
            document.buffer.rebase_file(file);
        }
        true
    }

    pub fn shared_save_snapshot(
        &self,
        id: FileId,
    ) -> Option<crate::domain::document::SaveSnapshot> {
        // A file-backed document holds no text to write back, so it can never be saved.
        let document = self
            .documents
            .get(&id)
            .filter(|d| d.is_text() && !d.buffer.is_file_backed())?;
        Some(crate::domain::document::SaveSnapshot {
            stamp: document.stamp(id),
            path: document.meta.resource.local_path()?.to_path_buf(),
            text: document.buffer.text_snapshot(),
            disk_observation: document.disk_observation,
            format: document.format(),
        })
    }

    pub(crate) fn resource_save_snapshot(
        &self,
        id: FileId,
    ) -> Option<crate::domain::document::ResourceSaveSnapshot> {
        let document = self.documents.get(&id).filter(|d| d.is_text())?;
        let (scope, revision) = document.provider.as_ref()?;
        Some(crate::domain::document::ResourceSaveSnapshot {
            stamp: document.stamp(id),
            resource: document.meta.resource.clone(),
            scope: *scope,
            revision: revision.clone(),
            text: document.buffer.text_snapshot(),
            format: document.format(),
        })
    }

    pub(crate) fn mark_resource_saved(
        &mut self,
        saved: &crate::domain::document::ResourceSaveSnapshot,
        revision: Option<String>,
    ) -> bool {
        let Some(document) = self.documents.get_mut(&saved.stamp.document).filter(|d| {
            d.is_text()
                && d.incarnation == saved.stamp.incarnation
                && d.meta.resource == saved.resource
                && d.provider.as_ref() == Some(&(saved.scope, saved.revision.clone()))
        }) else {
            return false;
        };
        document.provider = Some((saved.scope, revision));
        document.saved_text = saved.text.clone();
        document.saved_format = saved.format;
        document.disk_bytes = None;
        document.encoding_bytes = None;
        document.disk_conflict = false;
        if document.buffer.version() == saved.stamp.version {
            document.buffer.break_undo_group();
            if document.buffer.snapshot_identity() == saved.stamp.snapshot_identity {
                *document.dirty_cache.lock().unwrap() =
                    DirtyCache::clean(&document.buffer, &document.saved_text);
            }
        }
        true
    }

    /// A new scope must observe the baseline before it may save recovered edits.
    pub(crate) fn reconnect_resource(
        &mut self,
        id: FileId,
        prepared: PreparedTextFile,
    ) -> Result<(), &'static str> {
        self.resolve_resource(id, prepared, ResourceResolution::Check)
    }
    pub(crate) fn resolve_resource(
        &mut self,
        id: FileId,
        prepared: PreparedTextFile,
        resolution: ResourceResolution,
    ) -> Result<(), &'static str> {
        let Some(document) = self
            .documents
            .get_mut(&id)
            .filter(|d| d.meta.resource == prepared.0.meta.resource)
        else {
            return Err("Resource is no longer open");
        };
        let mut replacement = prepared.0;
        document.resource_check = false;
        document.meta.provider_relative = replacement.meta.provider_relative.clone();
        document.meta.set_language(replacement.meta.lang.clone());
        if replacement.is_text() {
            document
                .buffer
                .initialize_file_options(replacement.buffer.file_options());
        }
        if document.is_text()
            && replacement.is_text()
            && document.buffer.text() == replacement.saved_text.as_str()
            && document.format() == replacement.saved_format
        {
            document.provider = replacement.provider.take();
            document.meta.provider_root = replacement.meta.provider_root.clone();
            document.saved_text = replacement.saved_text.clone();
            document.saved_format = replacement.saved_format;
            document.disk_bytes = replacement.disk_bytes.clone();
            document.disk_conflict = false;
            document.missing_on_disk = false;
            self.retired.push(Retired::Document(replacement));
            return Ok(());
        }
        if document.is_text() && document.is_dirty() && resolution != ResourceResolution::Reload {
            document.provider = replacement.provider.take();
            document.meta.provider_root = replacement.meta.provider_root.clone();
            let matches_current = document.buffer.text() == replacement.saved_text.as_str()
                && document.format() == replacement.saved_format;
            if resolution == ResourceResolution::KeepEditor || matches_current {
                document.saved_text = replacement.saved_text.clone();
                document.saved_format = replacement.saved_format;
                document.disk_bytes = replacement.disk_bytes.clone();
            } else if document.saved_text != replacement.saved_text
                || document.saved_format != replacement.saved_format
            {
                document.disk_conflict = true;
                self.retired.push(Retired::Document(replacement));
                return Err(
                    "Resource changed while disconnected. Your edits are preserved; resolve the conflict before saving.",
                );
            }
            document.disk_conflict = false;
            self.retired.push(Retired::Document(replacement));
        } else {
            replacement.view_ids = document.view_ids.clone();
            let old = self.documents.remove(&id).unwrap();
            self.insert_document(id, replacement);
            self.retired.push(Retired::Document(old));
            self.clamp_document_views(id);
        }
        Ok(())
    }

    /// A completed write advances only the saved baseline, never newer edits.
    pub fn mark_snapshot_saved(
        &mut self,
        saved: &crate::domain::document::SaveSnapshot,
        disk: DiskState,
    ) -> bool {
        let Some(document) = self.documents.get_mut(&saved.stamp.document).filter(|d| {
            d.is_text()
                && d.incarnation == saved.stamp.incarnation
                && d.meta.resource.local_path() == Some(saved.path.as_path())
        }) else {
            return false;
        };
        // A watcher may have observed another writer after this save started.
        // A known conflict must not be cleared by a delayed completion or an
        // older save; an echo of these exact bytes is safe to acknowledge.
        let newer_conflict = document.disk_conflict
            && document.disk_observation != saved.disk_observation
            && (document.missing_on_disk
                || document.observed_disk.as_ref().is_none_or(|observed| {
                    observed.content_hash != disk.content_hash || observed.size != disk.size
                }));
        document.saved_text = saved.text.clone();
        document.saved_format = saved.format;
        if !newer_conflict {
            document.disk_state = disk;
            document.disk_bytes = None;
            document.disk_conflict = false;
            document.missing_on_disk = false;
        }
        document.encoding_bytes = None;
        if document.buffer.version() == saved.stamp.version {
            document.buffer.break_undo_group();
            if document.buffer.snapshot_identity() == saved.stamp.snapshot_identity {
                *document.dirty_cache.lock().unwrap() =
                    DirtyCache::clean(&document.buffer, &document.saved_text);
            }
        }
        true
    }

    pub fn save_snapshot(&self, id: FileId) -> Option<(FileId, PathBuf, String)> {
        let document = self.documents.get(&id)?;
        if !document.is_text() || document.buffer.is_file_backed() {
            return None;
        }
        Some((
            id,
            document.meta.resource.local_path()?.to_path_buf(),
            document.buffer.text().to_owned(),
        ))
    }

    /// Documents are shared across panes, so each text document appears once.
    pub fn text_snapshots(&self) -> Vec<crate::domain::document_snapshot::DocumentSnapshot> {
        self.documents
            .values()
            .filter(|document| document.is_text())
            .filter_map(|document| {
                Some(crate::domain::document_snapshot::DocumentSnapshot {
                    path: document.meta.resource.local_path()?.to_path_buf(),
                    text: document.buffer.text_snapshot(),
                    version: document.buffer.version(),
                    pieces: document.buffer.file_pieces(),
                })
            })
            .collect()
    }

    pub fn dirty_text_versions(&self) -> Vec<(PathBuf, u64)> {
        let mut versions = self
            .documents
            .values()
            .filter(|document| document.is_dirty())
            .filter_map(|document| {
                Some((
                    document.meta.resource.local_path()?.to_path_buf(),
                    document.buffer.version(),
                ))
            })
            .collect::<Vec<_>>();
        versions.sort();
        versions
    }
}
