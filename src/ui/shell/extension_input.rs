//! Input an extension owns: the keys it takes from the editor and the writes it asks for.

use super::*;
use crate::features::extensions::input::Write;
use loog_editor_core::text::{normalize_endings, Edit, Selection};
use loog_extension_host::{
    WriteAction, WriteApplied, WriteCaret, WriteGroup, WriteRange, WriteRejection, WriteStatus,
};

impl Shell {
    /// Gives a key the editor would have handled to the extension that captures input.
    /// `keys` is the character typed, or a key that does not type in key file notation.
    pub(super) fn captured(&mut self, keys: &str) -> bool {
        if self.focus != Focus::Text || self.covered() {
            return false;
        }
        let Some(hook) = &self.input_capture else { return false };
        if self.workspace.active_editor().is_none() {
            return false;
        }
        if let Some(services) = &self.language.services {
            services.run_hook(hook, keys);
        }
        true
    }

    /// Makes the writes extensions asked for and answers each.
    pub(super) fn apply_writes(&mut self, writes: Vec<Write>) {
        for write in writes {
            let status = match self.apply_write(&write) {
                Ok(version) => WriteStatus::Applied(WriteApplied {
                    version,
                    selections: self.written_selections(),
                }),
                Err(rejection) => WriteStatus::Rejected(rejection),
            };
            if let Some(services) = &self.language.services {
                services.written(&write, status);
            }
        }
        // Nothing is left to end a step whose extension stopped owning input.
        if self.input_mode.is_none() {
            self.close_write_group();
        }
    }

    fn apply_write(&mut self, write: &Write) -> Result<u64, WriteRejection> {
        let document = self
            .workspace
            .core
            .documents
            .get(&write.file)
            .ok_or(WriteRejection::Stale)?;
        if document.incarnation != write.incarnation || document.buffer.version() != write.version {
            return Err(WriteRejection::Stale);
        }
        if self.workspace.active_document() != Some(write.file) {
            return Err(WriteRejection::NotFocused);
        }
        let changes_text = match &write.action {
            WriteAction::Change(change) => !change.edits.is_empty(),
            WriteAction::Undo | WriteAction::Redo => true,
        };
        if !document.is_text() || self.reading() || (changes_text && document.meta.read_only) {
            return Err(WriteRejection::ReadOnly);
        }
        match &write.action {
            WriteAction::Undo => {
                self.write_group = None;
                self.edit(|editor| editor.undo());
            }
            WriteAction::Redo => {
                self.write_group = None;
                self.edit(|editor| editor.redo());
            }
            WriteAction::Change(change) => {
                let (edits, selections) = self.planned(write.file, change)?;
                if change.group == Some(WriteGroup::Open) && self.write_group != Some(write.file) {
                    self.close_write_group();
                }
                let open = change.group == Some(WriteGroup::Open);
                let made = self.edit(|editor| {
                    if open && !editor.in_group() {
                        editor.begin_group();
                    } else if !editor.in_group() {
                        editor.break_undo_group();
                    }
                    editor.write(edits, selections)
                });
                if open {
                    self.write_group = Some(write.file);
                }
                if change.group == Some(WriteGroup::Close) {
                    self.close_write_group();
                }
                made.ok_or(WriteRejection::ReadOnly)?
                    .map_err(|_| WriteRejection::Invalid)?;
            }
        }
        self.workspace
            .core
            .documents
            .get(&write.file)
            .map(|document| document.buffer.version())
            .ok_or(WriteRejection::Stale)
    }

    /// The selections of the focused editor as an extension reads them.
    fn written_selections(&self) -> Vec<WriteCaret> {
        let Some(editor) = self.workspace.active_editor() else { return Vec::new() };
        editor
            .selections()
            .into_iter()
            .map(|s| {
                let (start, end) = s.range().map_or((s.cursor, s.cursor), |r| (r.start, r.end));
                WriteCaret {
                    range: WriteRange { start: start as u64, end: end as u64 },
                    reversed: s.anchor.is_some_and(|anchor| s.cursor < anchor),
                }
            })
            .collect()
    }

    /// The change's edits and selections, once all of it is known to fit the document.
    fn planned(
        &self,
        file: crate::domain::identity::FileId,
        change: &loog_extension_host::WriteChange,
    ) -> Result<(Vec<Edit>, Vec<Selection>), WriteRejection> {
        let buffer = &self.workspace.core.documents[&file].buffer;
        let text = buffer.text_snapshot();
        let wire: Vec<_> = change
            .edits
            .iter()
            .map(|edit| loog_extension_api::edit::TextEdit {
                range: loog_extension_api::edit::ByteRange::new(
                    edit.range.start as usize,
                    edit.range.end as usize,
                ),
                text: edit.text.clone(),
            })
            .collect();
        loog_extension_api::edit::validate(&text, &wire).map_err(|_| WriteRejection::Invalid)?;
        let ending = buffer.line_ending();
        let edits: Vec<Edit> = change
            .edits
            .iter()
            .map(|edit| {
                Edit::replace(
                    edit.range.start as usize..edit.range.end as usize,
                    normalize_endings(&edit.text, ending),
                )
            })
            .collect();
        // The buffer snaps a selection to a character boundary; only its length is known
        // before the edits, and that is what an extension can get wrong.
        let length = edits
            .iter()
            .fold(text.len(), |length, edit| length + edit.text.len() - edit.range.len());
        let mut selections = Vec::with_capacity(change.selections.len());
        for caret in &change.selections {
            let (start, end) = (caret.range.start as usize, caret.range.end as usize);
            if start > end || end > length {
                return Err(WriteRejection::Invalid);
            }
            selections.push(match (start == end, caret.reversed) {
                (true, _) => Selection::caret(start),
                (false, false) => Selection::spanning(start, end),
                (false, true) => Selection::spanning(end, start),
            });
        }
        Ok((edits, selections))
    }

    fn close_write_group(&mut self) {
        if let Some(file) = self.write_group.take() {
            if let Some(document) = self.workspace.core.documents.get_mut(&file) {
                document.buffer.close_groups();
            }
        }
    }
}
