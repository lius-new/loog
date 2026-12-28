//! Replacing what a search of the folder found, in every file.

use crate::features::localization::{tr, tr_with};
use super::*;
use crate::features::search::{replace, FileMatches, Matcher};
use crate::infrastructure::document_filesystem as disk;
use loog_editor_core::text::EditKind;
use std::sync::Arc;

impl Shell {
    pub(super) fn ask_replace_everywhere(&mut self) {
        let results = self.search.results();
        if !results.complete || results.matches == 0 {
            self.message = Some(tr("Wait for the search to finish").into());
            return;
        }
        let mut message = tr_with("{matches} matches in {files} files will be replaced.", &[("files", &results.files.len().to_string()), ("matches", &results.matches.to_string())]);
        if results.limit_hit {
            message.push_str(tr(" Only some results are listed; the others will not be replaced."));
        }
        message.push_str(tr(" Files that are not open are written to disk."));
        self.dialog = Some(Dialog {
            title: tr("Replace all?").into(),
            message,
            buttons: vec![(tr("Replace"), Command::ReplaceEverywhere), (tr("Cancel"), Command::Dismiss)],
            selected: 1,
        });
    }

    pub(super) fn replace_everywhere(&mut self) {
        let spec = self.search.spec();
        let matcher = match Matcher::new(&spec) {
            Ok(matcher) => matcher,
            Err(error) => {
                self.message = Some(error);
                return;
            }
        };
        let template = self.search.replacement.text().to_owned();
        let files = self.search.results().files.clone();
        let (mut done, mut failed) = (0, Vec::new());
        for file in files {
            match self.replace_in(&matcher, &file, None, &template) {
                Ok(()) => done += 1,
                Err(error) => failed.push(format!("{}: {error}", file.name())),
            }
        }
        self.message = Some(match failed.first() {
            None => tr_with("Replaced in {count} files", &[("count", &done.to_string())]),
            Some(first) => tr_with("Replaced in {done} files, {failed} failed ({first})", &[("done", &done.to_string()), ("failed", &failed.len().to_string()), ("first", first)]),
        });
        self.search_again();
    }

    /// Replaces the match of one row.
    pub(super) fn replace_match(&mut self, row: usize) {
        let Some(&crate::ui::search::Row::Match(file, index)) = self.search.rows.get(row) else { return };
        let results = self.search.results().clone();
        let status = self.search.model.status();
        if status.running || status.error.is_some() {
            return;
        }
        let matcher = match Matcher::new(&self.search.spec()) {
            Ok(matcher) => matcher,
            Err(error) => {
                self.message = Some(error);
                return;
            }
        };
        let template = self.search.replacement.text().to_owned();
        let Some(file) = results.files.get(file) else { return };
        self.message = Some(match self.replace_in(&matcher, file, Some(index), &template) {
            Ok(()) => tr("Replaced 1 match").to_owned(),
            Err(error) => format!("{}: {error}", file.name()),
        });
        self.search_again();
    }

    /// An open file is edited and left unsaved; any other is rewritten in the
    /// encoding it has.
    fn replace_in(
        &mut self,
        matcher: &Matcher,
        file: &Arc<FileMatches>,
        only: Option<usize>,
        template: &str,
    ) -> Result<(), String> {
        let path = file.path.local_path().ok_or(tr("Not a local file"))?.to_path_buf();
        let open = self.workspace.file_id_for_path(&path);
        if let Some(id) = open.filter(|id| self.workspace.open_error(*id).is_none()) {
            let document = self.workspace.core.documents.get(&id).ok_or(tr("The file was closed"))?;
            if document.meta.read_only {
                return Err(tr("Read-Only").into());
            }
            let changes = replace::plan(matcher, document.buffer.text(), file, only, template)?;
            let mut editor = self.workspace.document_editor_mut(id).ok_or(tr("Cannot be edited"))?;
            editor.begin_transaction(u64::MAX);
            // From the end, so that the ranges before stay where they are.
            for (range, new) in changes.into_iter().rev() {
                editor.replace(range, &new, EditKind::Other).map_err(|e| e.to_string())?;
            }
            editor.end_transaction();
            return Ok(());
        }
        let (decoded, _) = disk::read_encoded(&path, None, disk::MAX_EDITABLE_FILE_BYTES)
            .map_err(|e| e.to_string())?;
        let changes = replace::plan(matcher, &decoded.text, file, only, template)?;
        let new = replace::apply(&decoded.text, &changes);
        disk::write_encoded(&path, &new, decoded.format).map_err(|e| e.to_string())
    }
}
