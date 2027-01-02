//! Input an extension owns: the keys it takes from the editor and the writes it asks for.

use super::*;
use crate::features::extensions::input::Write;
use loog_editor_core::text::{normalize_endings, Assoc, Edit, Selection};
use loog_extension_host::{
    WriteAction, WriteApplied, WriteCaret, WriteGroup, WriteRange, WriteRejection, WriteReveal, WriteStatus,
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
        // An extension cannot answer a key of a document it is not told of or cannot
        // read: the editor keeps that key.
        let limit = self.settings.language_features.max_document_bytes;
        let readable = self
            .workspace
            .active_document()
            .and_then(|file| self.workspace.core.documents.get(&file))
            .is_some_and(|document| document.readable_by_extensions(limit));
        if !readable {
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
            match self.apply_write(&write) {
                // Answered when the window hands the clipboard over.
                Ok(_) if matches!(write.action, WriteAction::ReadClipboard) => {
                    self.clipboard_wanted.push(write);
                    self.requests.push(loog_render::desktop::Request::ReadClipboard);
                }
                Ok(version) => self.answer_applied(&write, version, None),
                Err(rejection) => self.answer(&write, WriteStatus::Rejected(rejection)),
            }
        }
        // Nothing is left to end a step whose extension stopped owning input.
        if self.input_mode.is_none() {
            self.close_write_group();
            self.highlighted = None;
        }
    }

    /// `path` when an extension may have it opened: a file already open, or one inside a
    /// folder of the window, links followed.
    pub(super) fn openable(&self, path: &str) -> Option<std::path::PathBuf> {
        let path = std::path::PathBuf::from(path);
        let documents = &self.workspace.core.documents;
        if documents.values().any(|d| d.meta.local_path() == Some(path.as_path())) {
            return Some(path);
        }
        let real = std::fs::canonicalize(&path).ok()?;
        let inside = self.explorer.roots().iter().any(|root| {
            std::fs::canonicalize(root).is_ok_and(|root| real.starts_with(root))
        });
        (inside && real.is_file()).then_some(path)
    }

    /// The ranges an extension marked in `pane`'s text, while it has not changed since.
    pub(super) fn highlights(&self, pane: PaneId) -> Vec<std::ops::Range<usize>> {
        let Some((file, version, ranges)) = &self.highlighted else { return Vec::new() };
        let shown = self.workspace.active_pane() == pane
            && self.workspace.active_document() == Some(*file)
            && self.workspace.core.documents.get(file).is_some_and(|d| d.buffer.version() == *version);
        if shown { ranges.clone() } else { Vec::new() }
    }

    /// The clipboard an extension asked to read; empty when it holds no text.
    pub(super) fn clipboard_arrived(&mut self, text: &str) {
        for write in std::mem::take(&mut self.clipboard_wanted) {
            let version = self.workspace.core.documents.get(&write.file).map(|d| d.buffer.version());
            match version {
                Some(version) => self.answer_applied(&write, version, Some(text.to_owned())),
                None => self.answer(&write, WriteStatus::Rejected(WriteRejection::Stale)),
            }
        }
    }

    fn answer_applied(&mut self, write: &Write, version: u64, clipboard: Option<String>) {
        let pane = self.workspace.active_pane();
        let line_height = self.code.line_height.max(1.0);
        let rows = self.pane_area_of(pane).map_or(0, |area| (area.h / line_height) as u32);
        let top = self.top_line(pane);
        let selections = self.written_selections();
        self.answer(write, WriteStatus::Applied(WriteApplied { version, selections, rows, top, clipboard }));
    }

    /// The line of the document at the top of the pane's view.
    fn top_line(&mut self, pane: PaneId) -> u32 {
        let (Some(map), Some(editor)) = (self.display_map(pane), self.workspace.editor(pane)) else { return 0 };
        let row = (self.workspace.scroll(pane).1 / self.code.line_height.max(1.0)).ceil() as usize;
        let buffer = editor.buffer();
        // The first line whose caret is in view: folds and wrapping set rows and lines apart.
        let (mut low, mut high) = (0, buffer.line_count().saturating_sub(1));
        while low < high {
            let line = (low + high) / 2;
            if map.caret_row(buffer, buffer.line_start(line), Assoc::After) < row {
                low = line + 1;
            } else {
                high = line;
            }
        }
        low as u32
    }

    fn answer(&mut self, write: &Write, status: WriteStatus) {
        if let Some(services) = &self.language.services {
            services.written(write, status);
        }
    }

    /// Scrolls so that the primary caret shows where `reveal` says.
    fn reveal_at(&mut self, reveal: WriteReveal) {
        let pane = self.workspace.active_pane();
        self.reveal_caret(pane);
        let (Some(area), Some(map)) = (self.pane_area_of(pane), self.display_map(pane)) else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let caret = editor.selection_state();
        let row = map.caret_row(editor.buffer(), caret.cursor, caret.wrap_affinity);
        let line_height = self.code.line_height;
        let room = (area.h - line_height).max(0.0);
        let above = match reveal {
            WriteReveal::Top => 0.0,
            WriteReveal::Center => room / 2.0,
            WriteReveal::Bottom => room,
        };
        let x = self.workspace.scroll(pane).0;
        self.scroll_pane(pane, x, row as f32 * line_height - above);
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
            _ => false,
        };
        if !document.is_text() || self.reading() || (changes_text && document.meta.read_only) {
            return Err(WriteRejection::ReadOnly);
        }
        match &write.action {
            WriteAction::Copy(text) => self.copied = Some(text.clone()),
            WriteAction::ReadClipboard => {}
            WriteAction::Highlight(ranges) => {
                let text = self.workspace.core.documents[&write.file].buffer.text_snapshot();
                let length = text.len();
                let mut marks: Vec<_> = ranges
                    .iter()
                    .map(|r| r.start as usize..r.end as usize)
                    .filter(|r| r.start < r.end && r.end <= length)
                    .collect();
                // The editor looks marks up by where they are.
                marks.sort_by_key(|r| r.start);
                self.highlighted = Some((write.file, write.version, marks));
            }
            WriteAction::Open(place) => {
                let path = self.openable(&place.path).ok_or(WriteRejection::Denied)?;
                let (line, column) = (place.line as usize, place.column as usize);
                self.jump(path, move |text| {
                    let start = text.split_inclusive('\n').take(line).map(str::len).sum::<usize>();
                    let rest = &text[start..];
                    let length = rest.find(['\r', '\n']).unwrap_or(rest.len());
                    let mut at = start + column.min(length);
                    while !text.is_char_boundary(at) {
                        at -= 1;
                    }
                    at..at
                });
                return Ok(write.version);
            }
            WriteAction::Save => {
                self.run(Command::Do(Action::Save));
            }
            WriteAction::SaveAll => {
                let dirty: Vec<_> = self.workspace.core.documents.iter().filter(|(_, d)| d.is_dirty()).map(|(id, _)| *id).collect();
                for id in dirty {
                    self.save_document(id);
                }
            }
            WriteAction::Close | WriteAction::SaveAndClose | WriteAction::DiscardAndClose => {
                let pane = self.workspace.active_pane();
                let view = self.workspace.active().ok_or(WriteRejection::NotFocused)?;
                self.highlighted = None;
                self.run(match write.action {
                    WriteAction::Close => Command::CloseTab(pane, view),
                    WriteAction::SaveAndClose => Command::SaveAndClose(pane, view),
                    _ => Command::Discard(pane, view),
                });
                // The tab, and with it the document, may be gone.
                return Ok(write.version);
            }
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
                if let Some(reveal) = change.reveal {
                    self.reveal_at(reveal);
                }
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
