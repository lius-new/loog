//! The text of one document, the queries editing behaviours build on, and
//! the one place where the text changes.

use std::sync::Arc;
use std::{collections::VecDeque, ops::Range};

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use super::change::{Change, ChangeSet, Edit, EditError, validate};
use super::history::History;
use super::lines::{LineIndex, grapheme_width_with_tab_width};
use super::selection::Selection;

/// The line break ending the first line, if it has one.
fn first_line_ending(text: &str, lines: &LineIndex) -> Option<&'static str> {
    let next = lines.next_start(text, 0)?;
    Some(if next >= 2 && text.as_bytes()[next - 2] == b'\r' {
        "\r\n"
    } else {
        "\n"
    })
}

/// Apply validated, sorted edits to `text` in one pass.
pub(super) fn apply(text: &mut String, edits: Vec<Edit>) -> ChangeSet {
    let mut changes = Vec::with_capacity(edits.len());
    if let [single] = edits.as_slice() {
        let range = single.range.clone();
        let removed = text[range.clone()].to_owned();
        text.replace_range(range.clone(), &single.text);
        changes.push(Change {
            new_start: range.start,
            old: range,
            removed,
            inserted: single.text.clone(),
        });
        return ChangeSet::new(changes);
    }
    let mut tail_delta = 0isize;
    let mut moved = 0usize;
    let mut peak_len = text.len();
    for edit in edits.iter().rev() {
        let delta = edit.text.len() as isize - edit.range.len() as isize;
        if delta != 0 {
            moved = moved
                .saturating_add((text.len() - edit.range.end).saturating_add_signed(tail_delta));
        }
        tail_delta += delta;
        peak_len = peak_len.max(text.len().saturating_add_signed(tail_delta));
    }
    if peak_len <= text.capacity() && moved <= text.len().saturating_add(4096) {
        let mut delta = 0isize;
        for edit in edits {
            let new_start = (edit.range.start as isize + delta) as usize;
            delta += edit.text.len() as isize - edit.range.len() as isize;
            changes.push(Change {
                removed: text[edit.range.clone()].to_owned(),
                old: edit.range,
                new_start,
                inserted: edit.text,
            });
        }
        // Descending old offsets remain valid. The estimate above bounds total
        // suffix movement; equal-length edits move no untouched bytes at all.
        for change in changes.iter().rev() {
            text.replace_range(change.old.clone(), &change.inserted);
        }
        return ChangeSet::new(changes);
    }
    let (out, changes) = rebuild(text, edits);
    *text = out;
    changes
}

/// Build a batch directly from a shared source without first cloning it.
fn rebuild(text: &str, edits: Vec<Edit>) -> (String, ChangeSet) {
    let inserted: usize = edits.iter().map(|edit| edit.text.len()).sum();
    let removed: usize = edits.iter().map(|edit| edit.range.len()).sum();
    let capacity = (text.len() - removed + inserted).saturating_add(4096);
    let mut out = String::with_capacity(capacity);
    let mut changes = Vec::with_capacity(edits.len());
    let mut copied = 0;
    for edit in edits {
        out.push_str(&text[copied..edit.range.start]);
        let new_start = out.len();
        out.push_str(&edit.text);
        changes.push(Change {
            removed: text[edit.range.clone()].to_owned(),
            old: edit.range.clone(),
            new_start,
            inserted: edit.text,
        });
        copied = edit.range.end;
    }
    out.push_str(&text[copied..]);
    (out, ChangeSet::new(changes))
}

/// The text of one document with its line index and undo history.
///
/// Cloning is cheap: the text, lines and history are shared until the next
/// change, which copies them only while an older clone is still alive.
#[derive(Clone, Debug)]
pub struct TextBuffer {
    pub(super) pairs: Arc<Vec<super::pairs::Pair>>,
    text: Arc<String>,
    lines: Arc<LineIndex>,
    history: Arc<History>,
    version: u64,
    metadata: u32,
    revisions: Arc<VecDeque<super::revision::TextRevision>>,
    /// The line break of the first line, kept for when no line break is left.
    pub(super) ending: &'static str,
    observed_ending: bool,
    bracket_index: Arc<std::sync::OnceLock<Vec<(usize, usize)>>>,
    options: super::options::EditingOptions,
    file_options: super::options::FileOptions,
    /// What the first lines say about indentation, judged once when first asked.
    detected_indent: Arc<std::sync::OnceLock<Option<super::indent_style::DetectedIndent>>>,
    /// A text that stays in its file and is read in ranges; `text` and `lines` are then empty.
    /// Such a buffer is read only.
    file: Option<super::pieces::PieceText>,
}

/// Apply sorted, valid edits to a file's pieces. Undo keeps the text an edit removes, so an edit
/// that removes more than `MAX_REMOVED` is applied without keeping it: its changes carry no
/// removed text (`ChangeSet::undoable` says so) and the caller drops the history it cannot
/// restore, rather than refusing the edit.
fn apply_to_pieces(
    file: &mut super::pieces::PieceText,
    edits: Vec<Edit>,
) -> Result<ChangeSet, EditError> {
    let removed: usize = edits.iter().map(|edit| edit.range.len()).sum();
    let keep = removed <= super::pieces::MAX_REMOVED;
    let mut changes = Vec::with_capacity(edits.len());
    let mut delta = 0isize;
    for edit in &edits {
        changes.push(Change {
            new_start: (edit.range.start as isize + delta) as usize,
            removed: if keep {
                file.text(edit.range.clone())
            } else {
                String::new()
            },
            old: edit.range.clone(),
            inserted: edit.text.clone(),
        });
        delta += edit.text.len() as isize - edit.range.len() as isize;
    }
    // One pass over the pieces, however many edits there are.
    let batch: Vec<_> = edits
        .iter()
        .map(|edit| (edit.range.clone(), edit.text.as_str()))
        .collect();
    file.replace_many(&batch);
    Ok(ChangeSet::new(changes))
}

/// The shared empty text of every file-backed buffer, so their text snapshots compare equal to
/// the saved snapshot of their document and they never look modified.
fn empty_text() -> Arc<String> {
    static EMPTY: std::sync::OnceLock<Arc<String>> = std::sync::OnceLock::new();
    EMPTY.get_or_init(Arc::default).clone()
}

/// A line is read at most this far when a query needs its text, so one enormous line cannot
/// make a single frame read the whole file.
const MAX_LINE_READ: usize = 1 << 20;

impl TextBuffer {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let lines = LineIndex::new(&text);
        let observed_ending = lines.len() > 1;
        let ending = first_line_ending(&text, &lines).unwrap_or("\n");
        Self {
            pairs: Arc::default(),
            lines: Arc::new(lines),
            text: Arc::new(text),
            history: Arc::default(),
            version: 0,
            metadata: 0,
            revisions: Arc::default(),
            ending,
            observed_ending,
            bracket_index: Arc::default(),
            options: Default::default(),
            file_options: Default::default(),
            detected_indent: Arc::default(),
            file: None,
        }
    }

    /// A read-only buffer over a text that stays in its file.
    pub fn from_source(file: super::SharedSource) -> Self {
        let mut buffer = Self::new(String::new());
        buffer.text = empty_text();
        buffer.observed_ending = file.line_count() > 1;
        buffer.ending = if file.first_line_is_crlf() {
            "\r\n"
        } else {
            "\n"
        };
        buffer.file = Some(super::pieces::PieceText::new(file));
        buffer
    }

    /// Whether the text stays in its file: such a buffer cannot be edited, and its text is not
    /// available as one string (see `slice`).
    pub fn is_file_backed(&self) -> bool {
        self.file.is_some()
    }

    /// The text of a file-backed buffer as it is now, to be written out from another thread.
    pub fn file_pieces(&self) -> Option<super::pieces::PieceText> {
        self.file.clone()
    }

    /// After a file-backed buffer's text was written to its file, read from the file again: the
    /// text is unchanged, so only where it is stored changes, and it is the file as opened again.
    pub fn rebase_file(&mut self, file: super::SharedSource) {
        if self.file.is_some() {
            self.file = Some(super::pieces::PieceText::new(file));
        }
    }

    /// For a file-backed buffer: whether its text is still exactly the file as it was opened.
    pub fn file_unchanged(&self) -> Option<bool> {
        self.file.as_ref().map(|file| file.is_unchanged())
    }

    /// The bytes `range` of the text. Borrowed from memory, or read from the file.
    pub fn slice(&self, range: Range<usize>) -> std::borrow::Cow<'_, str> {
        match &self.file {
            None => std::borrow::Cow::Borrowed(&self.text[range]),
            Some(file) => std::borrow::Cow::Owned(file.text(range)),
        }
    }

    /// The line containing `offset` with its line break, and where it starts. Read from the
    /// file, at most `MAX_LINE_READ` bytes of it.
    /// A small in-memory buffer holding one line's content, to answer questions about the line
    /// with the same code as for any text, and where the line starts. Kept in a cache.
    fn line_proxy(&self, line: usize) -> (usize, Arc<TextBuffer>) {
        self.line_proxy_of(line, true)
    }

    /// As `line_proxy`, optionally with the line break, which word queries treat as text.
    fn line_proxy_of(&self, line: usize, with_break: bool) -> (usize, Arc<TextBuffer>) {
        let file = self.file.as_ref().expect("only for file-backed buffers");
        let range = if with_break {
            self.line_range_with_break(line)
        } else {
            self.line_range(line)
        };
        let key = (
            range.start,
            self.options.tab_width * 2 + usize::from(with_break),
        );
        if let Some(proxy) = file.cached_line(key) {
            return (range.start, proxy);
        }
        let end = range.end.min(range.start + MAX_LINE_READ);
        let mut proxy = TextBuffer::new(file.text(range.start..end));
        proxy.configure(self.options.clone());
        let proxy = Arc::new(proxy);
        file.cache_line(key, proxy.clone());
        (range.start, proxy)
    }

    fn file_line(&self, file: &super::pieces::PieceText, offset: usize) -> (usize, String) {
        let line = file.line_of(offset);
        let start = file.line_start(line);
        let end = file.line_start(line + 1).min(start + MAX_LINE_READ);
        (start, file.text(start..end))
    }

    /// Opaque document metadata, with undo steps interleaved with text edits.
    pub fn metadata(&self) -> u32 {
        self.metadata
    }
    pub fn initialize_metadata(&mut self, value: u32) {
        self.metadata = value;
    }
    pub fn set_metadata(&mut self, value: u32) {
        if self.metadata != value {
            let before = self.metadata;
            self.history_mut().record_metadata(before, value);
            self.change_metadata(value);
        }
    }
    pub(super) fn replay_metadata(&mut self, value: u32) {
        self.change_metadata(value);
    }
    fn change_metadata(&mut self, value: u32) {
        let before = self.version;
        let identity = self.snapshot_identity();
        self.metadata = value;
        self.version += 1;
        let revision = super::revision::TextRevision {
            before_version: before,
            after_version: self.version,
            before_snapshot: identity,
            after_snapshot: identity,
            edits: Arc::from([]),
        };
        let journal = Arc::make_mut(&mut self.revisions);
        journal.push_back(revision);
        while journal.len() > 64 {
            journal.pop_front();
        }
    }
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Immutable text only: background readers do not retain undo history.
    pub fn text_snapshot(&self) -> Arc<String> {
        self.text.clone()
    }

    pub fn matches_snapshot(&self, saved: &Arc<String>) -> bool {
        if let Some(file) = &self.file {
            return file.is_unchanged();
        }
        Arc::ptr_eq(&self.text, saved) || self.text.as_str() == saved.as_str()
    }

    pub fn snapshot_identity(&self) -> usize {
        Arc::as_ptr(&self.text) as usize
    }

    pub fn len(&self) -> usize {
        self.file
            .as_ref()
            .map_or(self.text.len(), |file| file.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Increases with every change to the text.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Returns exact edit provenance, or None after reload/history eviction.
    /// No source strings or undo payloads are retained by this journal.
    pub fn revisions_since(
        &self,
        version: u64,
        snapshot: usize,
    ) -> Option<Vec<super::revision::TextRevision>> {
        let mut current = (version, snapshot);
        let mut result = Vec::new();
        for revision in self.revisions.iter().filter(|r| r.after_version > version) {
            if (revision.before_version, revision.before_snapshot) != current {
                return None;
            }
            current = (revision.after_version, revision.after_snapshot);
            result.push(revision.clone());
        }
        (current == (self.version, self.snapshot_identity())).then_some(result)
    }

    pub fn revision_log(&self) -> Arc<VecDeque<super::revision::TextRevision>> {
        self.revisions.clone()
    }

    /// Replace the whole text with a version loaded from disk. History is
    /// reset because it describes a different file revision.
    pub fn reload(&mut self, contents: String) {
        let version = self.version + 1;
        let options = self.options.clone();
        let file_options = self.file_options;
        *self = Self::new(contents);
        self.configure(options);
        self.file_options = file_options;
        self.version = version;
    }

    /// As `reload`, for a text that stays in its file: the buffer now reads `file` instead.
    pub fn reload_file(&mut self, file: super::SharedSource) {
        let version = self.version + 1;
        let options = self.options.clone();
        let file_options = self.file_options;
        *self = Self::from_source(file);
        self.configure(options);
        self.file_options = file_options;
        self.version = version;
    }

    pub fn install_prepared(&mut self, mut prepared: Self) {
        prepared.configure(self.options.clone());
        if prepared.file_options == Default::default() {
            prepared.file_options = self.file_options;
        }
        prepared.version = self.version + 1;
        *self = prepared;
    }

    /// Validate and apply `edits`, all given in the current text's offsets.
    /// Nothing changes when any edit is invalid.
    pub(super) fn apply_edits(&mut self, edits: Vec<Edit>) -> Result<ChangeSet, EditError> {
        let edits = match &self.file {
            Some(file) => super::change::validate_file(file, edits)?,
            None => validate(&self.text, edits)?,
        };
        if edits.is_empty() {
            return Ok(ChangeSet::default());
        }
        let before_snapshot = self.snapshot_identity();
        let before_version = self.version;
        // Points describe the text before the transaction, so take them while
        // the old text and line index still exist. `validate` sorted the edits
        // and `apply` yields one change per edit in that order.
        let points: Vec<_> = edits
            .iter()
            .map(|edit| {
                (
                    self.byte_point(edit.range.start),
                    self.byte_point(edit.range.end),
                )
            })
            .collect();
        self.bracket_index = Arc::default();
        // Lines of the blocks these edits rebuild are read from the text, so before it changes.
        if self.file.is_none() {
            Arc::make_mut(&mut self.lines)
                .prepare(&self.text, edits.iter().map(|e| e.range.clone()));
        }
        let changes = if let Some(file) = &mut self.file {
            let changes = apply_to_pieces(file, edits)?;
            // Each state of the text has its own identity, though it holds no string.
            self.text = Arc::new(String::new());
            changes
        } else if Arc::strong_count(&self.text) > 1 {
            // Copy directly into the final layout with insertion headroom.
            // Cloning String first would allocate again when it grows, and a
            // batch would then build another full output from that clone.
            let (text, changes) = rebuild(&self.text, edits);
            self.text = Arc::new(text);
            changes
        } else {
            apply(Arc::make_mut(&mut self.text), edits)
        };
        Arc::make_mut(&mut self.pairs).retain_mut(|pair| {
            if let Some(mapped) = pair.transform(&changes) {
                *pair = mapped;
                true
            } else {
                false
            }
        });
        if self.file.is_none() {
            Arc::make_mut(&mut self.lines).update(&self.text, &changes);
        }
        self.version += 1;
        let revision = super::revision::TextRevision {
            before_version,
            after_version: self.version,
            before_snapshot,
            after_snapshot: self.snapshot_identity(),
            edits: changes
                .changes()
                .iter()
                .zip(points)
                .map(
                    |(change, (old_start_point, old_end_point))| super::revision::RevisionEdit {
                        old: change.old.clone(),
                        new: change.new_range(),
                        old_start_point,
                        old_end_point,
                        inserted_extent: super::revision::TextExtent::of(&change.inserted),
                        // Text that was not kept may well have held line breaks.
                        line_breaks: change.removed.len() != change.old.len()
                            || change.removed.contains(['\r', '\n'])
                            || change.inserted.contains(['\r', '\n']),
                    },
                )
                .collect::<Vec<_>>()
                .into(),
        };
        let journal = Arc::make_mut(&mut self.revisions);
        journal.push_back(revision);
        while journal.len() > 64 || journal.iter().map(|r| r.edits.len()).sum::<usize>() > 2048 {
            journal.pop_front();
        }
        if self.file.is_some() {
            return Ok(changes);
        }
        if let Some(ending) = first_line_ending(&self.text, &self.lines) {
            self.ending = ending;
            self.observed_ending = true;
        }
        Ok(changes)
    }

    pub(super) fn history_mut(&mut self) -> &mut History {
        Arc::make_mut(&mut self.history)
    }

    /// Whether `edits` could be applied to the text now, without applying them.
    pub fn check_edits(&self, edits: Vec<Edit>) -> Result<(), EditError> {
        match &self.file {
            Some(file) => super::change::validate_file(file, edits).map(|_| ()),
            None => super::change::validate(self.text(), edits).map(|_| ()),
        }
    }

    /// Edits made until `set_transaction(None)` form one undo step tagged `id`,
    /// for a change that spans several documents.
    pub fn set_transaction(&mut self, id: Option<u64>) {
        self.history_mut().set_transaction(id);
    }

    /// The transaction the next undo would undo, if it belongs to one.
    pub fn undo_transaction(&self) -> Option<u64> {
        self.history.top_undo_transaction()
    }

    /// The transaction the next redo would redo, if it belongs to one.
    pub fn redo_transaction(&self) -> Option<u64> {
        self.history.top_redo_transaction()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub(super) fn in_group(&self) -> bool {
        self.history.in_group()
    }

    /// Ends every explicit undo group, for one whose owner is gone.
    pub fn close_groups(&mut self) {
        if self.history.in_group() {
            self.history_mut().close_groups();
        }
    }

    /// Start a new undo step with the next edit, unless an explicit group
    /// is open.
    pub fn break_undo_group(&mut self) {
        if !self.history.in_group() {
            self.history_mut().break_typing();
        }
    }

    /// Bytes held by the undo and redo history.
    #[cfg(any(test, feature = "diagnostics"))]
    pub fn history_bytes(&self) -> usize {
        self.history.bytes()
    }
}

mod characters;
mod columns;
mod lines;
#[cfg(test)]
mod tests;
mod words;
