//! Workspace operations: disk.

use crate::domain::workspace::*;

impl<D: Clone, K: Clone + Ord> Workspace<D, K> {
    // ---- Disk --------------------------------------------------------------

    /// Delayed disk notifications never overwrite a save, rename, closed tab,
    /// or editor changes made while the worker was reading the file.
    pub fn apply_disk_updates(&mut self, updates: Vec<PreparedDiskUpdate>) -> Vec<ReconcileResult> {
        let mut outcomes = Vec::new();
        let mut retired = Vec::new();
        for update in updates {
            let Some(document) = self.documents.get_mut(&update.id) else {
                retired.push(update);
                continue;
            };
            if document.meta.resource.local_path() != Some(update.path.as_path())
                || document.disk_state != update.expected_disk
                || document.disk_observation != update.expected_observation
                || !Arc::ptr_eq(&document.saved_text, &update.expected_saved)
            {
                retired.push(update);
                continue;
            }
            document.disk_observation += 1;
            document.observed_disk = update.replacement.observed_disk.clone();
            if matches!(update.outcome, ReconcileResult::Reloaded(_))
                && document.buffer.version() != update.expected_version
            {
                document.disk_conflict = true;
                outcomes.push(ReconcileResult::Conflict(update.path.clone()));
                retired.push(update);
                continue;
            }
            let old = document.clone();
            if matches!(update.outcome, ReconcileResult::Reloaded(_)) {
                document
                    .buffer
                    .install_prepared(update.replacement.buffer.clone());
                document.saved_text = update.replacement.saved_text.clone();
                document.saved_format = update.replacement.saved_format;
                document.disk_bytes = update.replacement.disk_bytes.clone();
                document.encoding_bytes = update.replacement.encoding_bytes.clone();
            }
            document.disk_state = update.replacement.disk_state.clone();
            document.disk_conflict = update.replacement.disk_conflict;
            if matches!(update.outcome, ReconcileResult::Missing(_))
                && document.buffer.version() != update.expected_version
            {
                document.disk_conflict = true;
            }
            document.missing_on_disk = update.replacement.missing_on_disk;
            if document.image.is_some() || update.replacement.image.is_some() {
                document.image = update.replacement.image.clone();
                document.open_error = update.replacement.open_error.clone();
            }
            if document.preview.is_some() {
                document.open_error = update.replacement.open_error.clone();
            }
            outcomes.push(update.outcome.clone());
            // Keep old shared text alive until the reclaimer frees it.
            self.retired.push(Retired::Document(old));
            self.clamp_document_views(update.id);
            retired.push(update);
        }
        self.retired
            .extend(retired.into_iter().map(Retired::Update));
        outcomes
    }

    /// Close every editable document below a directory removed on disk.
    pub fn close_paths_under(&mut self, root: &Path) -> usize {
        let ids = self
            .paths
            .iter()
            .filter_map(|(path, id)| {
                path.local_path()
                    .is_some_and(|path| path.starts_with(root))
                    .then_some(*id)
            })
            .collect::<Vec<_>>();
        let count = ids.len();
        for id in ids {
            self.close(id);
        }
        count
    }
}
