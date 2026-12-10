//! The rows of a diff, kept as a small index over their text instead of a value per line.
//!
//! A diff of a million changed lines used to hold a record and a heap string for every one of
//! them, twice over for the side-by-side view. Here the text of every row is written once, one
//! row per line, to a store that stays outside the process heap when it is large; what stays in
//! memory is the shape of the diff, which grows with the number of change blocks and not with the
//! number of lines.
//!
//! Row `i` is line `i + 1` of the store (line 0 is an empty guard, so that a row beginning with a
//! byte order mark is never mistaken for one of the store). Everything else about a row, its kind
//! and both line numbers, follows from the run it belongs to.

use std::io;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use loog_editor_core::text::{FileIndex, IndexBuilder, MemorySource, TextSource, display_width};

use super::LineChange;
use super::diff_document::{ChangeBlock, DiffRow, DiffRowKind, SplitDiffRow};

/// Rows whose text stays below this many bytes are held in memory: a file per small diff would
/// cost more than the diff.
const MEMORY_LIMIT: usize = 64 * 1024;

/// Where the text of a large diff goes while it is written.
pub trait SpoolWriter: Send {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Ends the text; `index` describes exactly the bytes written.
    fn finish(self: Box<Self>, index: FileIndex) -> io::Result<Arc<dyn TextSource>>;
}

pub type SpoolFactory = fn() -> io::Result<Box<dyn SpoolWriter>>;

static SPOOL: OnceLock<SpoolFactory> = OnceLock::new();

/// Installs the store large diffs are written to. Without one, every diff stays in memory.
pub fn install_spool(factory: SpoolFactory) {
    let _ = SPOOL.set(factory);
}

/// A run of rows that share a shape. Units follow each other without gaps, in both the row and
/// the side-by-side row coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Unit {
    row: usize,
    rows: usize,
    split: usize,
    split_rows: usize,
    /// Side-by-side rows that have text on each side before this unit.
    present_before: [usize; 2],
    shape: Shape,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    /// Unchanged rows; the line numbers are those of the first row.
    Context {
        old: Option<usize>,
        new: Option<usize>,
    },
    Hunk,
    /// A block of additions and deletions, as parts in row order.
    Change {
        parts: Range<usize>,
        deletions: usize,
        additions: usize,
    },
}

/// A run of rows of one change kind inside a block.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    deletion: bool,
    row: usize,
    len: usize,
    /// Line number of the first row on the side the part changes.
    line: Option<usize>,
    /// How many deletions and additions of the block come before this part.
    deletions_before: usize,
    additions_before: usize,
}

impl Unit {
    fn present(&self, side: usize) -> usize {
        match &self.shape {
            Shape::Context { .. } | Shape::Hunk => self.split_rows,
            Shape::Change {
                deletions,
                additions,
                ..
            } => [*deletions, *additions][side],
        }
    }
}

/// What a pass over the rows learns besides the rows themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub additions: usize,
    pub deletions: usize,
    pub longest_inline: usize,
    pub longest_split: usize,
    pub inline_starts: Vec<usize>,
    pub split_starts: Vec<usize>,
    pub inline_marks: Vec<(usize, usize, LineChange)>,
    pub split_marks: Vec<(usize, usize, LineChange)>,
    pub blocks: Vec<ChangeBlock>,
    /// Block ranges in side-by-side rows.
    pub changes: Vec<Range<usize>>,
}

enum Sink {
    Memory(Vec<u8>),
    Spool(Box<dyn SpoolWriter>),
    /// The store failed; rows keep their shape but their text is gone.
    Lost,
}

struct OpenBlock {
    row: usize,
    split: usize,
    present_before: [usize; 2],
    parts_start: usize,
    deletions: usize,
    additions: usize,
}

/// Writes rows in order and learns their shape.
pub struct RowsBuilder {
    sink: Sink,
    memory_limit: usize,
    spool: Option<SpoolFactory>,
    index: IndexBuilder,
    units: Vec<Unit>,
    parts: Vec<Part>,
    rows: usize,
    split: usize,
    present: [usize; 2],
    open: Option<OpenBlock>,
    last_old: usize,
    last_new: usize,
    stats: Stats,
}

impl Default for RowsBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl RowsBuilder {
    pub fn new() -> Self {
        Self::with_spool(MEMORY_LIMIT, SPOOL.get().copied())
    }

    pub(crate) fn with_spool(memory_limit: usize, spool: Option<SpoolFactory>) -> Self {
        let mut builder = Self {
            sink: Sink::Memory(Vec::new()),
            memory_limit,
            spool,
            index: IndexBuilder::new(),
            units: Vec::new(),
            parts: Vec::new(),
            rows: 0,
            split: 0,
            present: [0; 2],
            open: None,
            last_old: 0,
            last_new: 0,
            stats: Stats::default(),
        };
        builder.write(b"\n");
        builder
    }

    fn write(&mut self, bytes: &[u8]) {
        self.index.feed(bytes);
        if let Sink::Memory(buffer) = &mut self.sink
            && buffer.len() + bytes.len() > self.memory_limit
            && let Some(factory) = self.spool
            // No file to be had: the text stays in memory rather than being lost.
            && let Ok(mut spool) = factory()
            && spool.write_all(buffer).is_ok()
        {
            self.sink = Sink::Spool(spool);
        }
        match &mut self.sink {
            Sink::Memory(buffer) => buffer.extend_from_slice(bytes),
            Sink::Spool(spool) => {
                if spool.write_all(bytes).is_err() {
                    self.sink = Sink::Lost;
                }
            }
            Sink::Lost => {}
        }
    }

    /// Appends the next row. `old_line` and `new_line` are its numbers on each side.
    pub fn push(
        &mut self,
        kind: DiffRowKind,
        text: &str,
        old_line: Option<usize>,
        new_line: Option<usize>,
    ) {
        self.write(text.as_bytes());
        self.write(b"\n");
        let width = display_width(text);
        self.stats.longest_inline = self.stats.longest_inline.max(width);
        if kind != DiffRowKind::Hunk {
            self.stats.longest_split = self.stats.longest_split.max(width);
        }
        match kind {
            DiffRowKind::Context => self.push_context(old_line, new_line),
            DiffRowKind::Hunk => {
                self.close_block();
                self.push_unit(1, Shape::Hunk, [1, 1]);
            }
            DiffRowKind::Addition | DiffRowKind::Deletion => {
                self.push_change(kind == DiffRowKind::Deletion, old_line, new_line);
            }
        }
    }

    fn push_unit(&mut self, rows: usize, shape: Shape, present: [usize; 2]) {
        let before = self.present;
        self.units.push(Unit {
            row: self.rows,
            rows,
            split: self.split,
            split_rows: rows,
            present_before: before,
            shape,
        });
        self.rows += rows;
        self.split += rows;
        self.present = [before[0] + present[0], before[1] + present[1]];
    }

    fn push_context(&mut self, old: Option<usize>, new: Option<usize>) {
        self.close_block();
        if let Some(old) = old {
            self.last_old = old;
        }
        if let Some(new) = new {
            self.last_new = new;
        }
        if let Some(unit) = self.units.last_mut()
            && let Shape::Context {
                old: first_old,
                new: first_new,
            } = &unit.shape
            && follows(*first_old, unit.rows, old)
            && follows(*first_new, unit.rows, new)
        {
            unit.rows += 1;
            unit.split_rows += 1;
            self.rows += 1;
            self.split += 1;
            self.present[0] += 1;
            self.present[1] += 1;
            return;
        }
        self.push_unit(1, Shape::Context { old, new }, [1, 1]);
    }

    fn push_change(&mut self, deletion: bool, old: Option<usize>, new: Option<usize>) {
        if self.open.is_none() {
            self.open = Some(OpenBlock {
                row: self.rows,
                split: self.split,
                present_before: self.present,
                parts_start: self.parts.len(),
                deletions: 0,
                additions: 0,
            });
        }
        let block = self.open.as_mut().unwrap();
        let line = if deletion { old } else { new };
        if deletion {
            self.stats.deletions += 1;
        } else {
            self.stats.additions += 1;
        }
        let extends = self.parts.len() > block.parts_start
            && self.parts.last().is_some_and(|part| {
                part.deletion == deletion && follows(part.line, part.len, line)
            });
        if extends {
            self.parts.last_mut().unwrap().len += 1;
        } else {
            self.parts.push(Part {
                deletion,
                row: self.rows,
                len: 1,
                line,
                deletions_before: block.deletions,
                additions_before: block.additions,
            });
        }
        if deletion {
            block.deletions += 1;
        } else {
            block.additions += 1;
        }
        self.rows += 1;
    }

    fn close_block(&mut self) {
        let Some(block) = self.open.take() else {
            return;
        };
        let (deletions, additions) = (block.deletions, block.additions);
        let split_rows = deletions.max(additions);
        let parts = block.parts_start..self.parts.len();
        let mut change = ChangeBlock {
            old_start: self.last_old,
            old_lines: 0,
            new_start: self.last_new,
            new_lines: 0,
        };
        for part in &self.parts[parts.clone()] {
            let kind = if part.deletion {
                LineChange::Deleted
            } else {
                LineChange::Added
            };
            match self.stats.inline_marks.last_mut() {
                Some((first, lines, previous))
                    if *previous == kind && *first + *lines == part.row =>
                {
                    *lines += part.len;
                }
                _ => self.stats.inline_marks.push((part.row, part.len, kind)),
            }
            let Some(line) = part.line else {
                continue;
            };
            let (start, lines, last) = if part.deletion {
                (
                    &mut change.old_start,
                    &mut change.old_lines,
                    &mut self.last_old,
                )
            } else {
                (
                    &mut change.new_start,
                    &mut change.new_lines,
                    &mut self.last_new,
                )
            };
            if *lines == 0 {
                *start = line;
            }
            *lines += part.len;
            *last = line + part.len - 1;
        }
        self.stats.blocks.push(change);
        self.stats.inline_starts.push(block.row);
        self.stats.split_starts.push(block.split);
        self.stats
            .changes
            .push(block.split..block.split + split_rows);
        let both = deletions.min(additions);
        if both > 0 {
            self.stats
                .split_marks
                .push((block.split, both, LineChange::Modified));
        }
        if deletions != additions {
            let (kind, extra) = if deletions > additions {
                (LineChange::Deleted, deletions - additions)
            } else {
                (LineChange::Added, additions - deletions)
            };
            self.stats
                .split_marks
                .push((block.split + both, extra, kind));
        }
        self.units.push(Unit {
            row: block.row,
            rows: deletions + additions,
            split: block.split,
            split_rows,
            present_before: block.present_before,
            shape: Shape::Change {
                parts,
                deletions,
                additions,
            },
        });
        self.split += split_rows;
        self.present = [
            block.present_before[0] + deletions,
            block.present_before[1] + additions,
        ];
    }

    pub fn finish(mut self) -> (DiffRows, Stats) {
        self.close_block();
        let index = self.index.finish();
        let text: Arc<dyn TextSource> = match self.sink {
            Sink::Memory(bytes) => Arc::new(MemorySource::new(bytes)),
            Sink::Spool(spool) => spool.finish(index).unwrap_or_else(|_| lost_text()),
            Sink::Lost => lost_text(),
        };
        self.units.shrink_to_fit();
        self.parts.shrink_to_fit();
        let rows = DiffRows {
            inner: Arc::new(Inner {
                units: self.units,
                parts: self.parts,
                text,
                rows: self.rows,
                split_rows: self.split,
                present: self.present,
            }),
        };
        (rows, self.stats)
    }
}

/// A text with no lines in it: what rows read as when their store failed.
fn lost_text() -> Arc<dyn TextSource> {
    Arc::new(MemorySource::new(Vec::new()))
}

/// Whether `next` numbers the row after `len` rows that start at `first`.
fn follows(first: Option<usize>, len: usize, next: Option<usize>) -> bool {
    match (first, next) {
        (Some(first), Some(next)) => first + len == next,
        (None, None) => true,
        _ => false,
    }
}

struct Inner {
    units: Vec<Unit>,
    parts: Vec<Part>,
    text: Arc<dyn TextSource>,
    rows: usize,
    split_rows: usize,
    present: [usize; 2],
}

/// The rows of one diff, inline and side by side.
#[derive(Clone)]
pub struct DiffRows {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for DiffRows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiffRows")
            .field("rows", &self.inner.rows)
            .field("split_rows", &self.inner.split_rows)
            .field("units", &self.inner.units.len())
            .finish()
    }
}

impl PartialEq for DiffRows {
    fn eq(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.inner, &other.inner) {
            return true;
        }
        let (a, b) = (&self.inner, &other.inner);
        if a.units != b.units
            || a.parts != b.parts
            || a.rows != b.rows
            || a.text.len() != b.text.len()
        {
            return false;
        }
        const CHUNK: usize = 1 << 20;
        (0..a.text.len().div_ceil(CHUNK)).all(|chunk| {
            let range = chunk * CHUNK..((chunk + 1) * CHUNK).min(a.text.len());
            a.text.read(range.clone()).ok() == b.text.read(range).ok()
        })
    }
}

impl Eq for DiffRows {}

impl DiffRows {
    /// A diff with no rows.
    pub fn empty() -> Self {
        RowsBuilder::new().finish().0
    }

    pub fn len(&self) -> usize {
        self.inner.rows
    }

    pub fn is_empty(&self) -> bool {
        self.inner.rows == 0
    }

    pub fn get(&self, row: usize) -> Option<DiffRow> {
        let (old_line, new_line, kind) = self.shape(row)?;
        Some(DiffRow {
            old_line,
            new_line,
            text: self.text(row),
            kind,
        })
    }

    /// The rows of `range`, read from the store together.
    pub fn range(&self, range: Range<usize>) -> Vec<DiffRow> {
        let range = range.start.min(self.len())..range.end.min(self.len());
        let texts = self.texts(range.clone());
        range
            .zip(texts)
            .filter_map(|(row, text)| {
                let (old_line, new_line, kind) = self.shape(row)?;
                Some(DiffRow {
                    old_line,
                    new_line,
                    text,
                    kind,
                })
            })
            .collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = DiffRow> + '_ {
        self.iter_from(0)
    }

    /// The rows from `start` on, read in chunks as they are asked for.
    pub fn iter_from(&self, start: usize) -> impl Iterator<Item = DiffRow> + '_ {
        const CHUNK: usize = 512;
        (0..self.len().saturating_sub(start).div_ceil(CHUNK)).flat_map(move |chunk| {
            let from = start + chunk * CHUNK;
            self.range(from..from + CHUNK)
        })
    }

    /// The side-by-side view of the same rows.
    pub fn split(&self) -> SplitRows<'_> {
        SplitRows { rows: self }
    }

    fn unit_of_row(&self, row: usize) -> Option<&Unit> {
        let units = &self.inner.units;
        let at = units.partition_point(|unit| unit.row + unit.rows <= row);
        units.get(at).filter(|unit| unit.row <= row)
    }

    fn unit_of_split(&self, split: usize) -> Option<&Unit> {
        let units = &self.inner.units;
        let at = units.partition_point(|unit| unit.split + unit.split_rows <= split);
        units.get(at).filter(|unit| unit.split <= split)
    }

    fn parts_of<'a>(&'a self, unit: &Unit) -> &'a [Part] {
        match &unit.shape {
            Shape::Change { parts, .. } => &self.inner.parts[parts.clone()],
            _ => &[],
        }
    }

    /// Line numbers and kind of a row, which the runs know without reading its text.
    fn shape(&self, row: usize) -> Option<(Option<usize>, Option<usize>, DiffRowKind)> {
        let unit = self.unit_of_row(row)?;
        let offset = row - unit.row;
        Some(match &unit.shape {
            Shape::Context { old, new } => (
                old.map(|line| line + offset),
                new.map(|line| line + offset),
                DiffRowKind::Context,
            ),
            Shape::Hunk => (None, None, DiffRowKind::Hunk),
            Shape::Change { .. } => {
                let parts = self.parts_of(unit);
                let part = &parts[parts.partition_point(|part| part.row + part.len <= row)];
                let line = part.line.map(|line| line + (row - part.row));
                if part.deletion {
                    (line, None, DiffRowKind::Deletion)
                } else {
                    (None, line, DiffRowKind::Addition)
                }
            }
        })
    }

    fn text(&self, row: usize) -> Arc<str> {
        self.texts(row..row + 1)
            .pop()
            .unwrap_or_else(|| Arc::from(""))
    }

    /// The text of the rows in `range`, which must lie within the diff.
    fn texts(&self, range: Range<usize>) -> Vec<Arc<str>> {
        if range.is_empty() {
            return Vec::new();
        }
        let source = &self.inner.text;
        let start = source.line_start(range.start + 1);
        let end = source.line_start(range.end + 1);
        let bytes = source.read(start..end).unwrap_or_default();
        let text = String::from_utf8(bytes)
            .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned());
        let mut texts: Vec<Arc<str>> = text.split('\n').take(range.len()).map(Arc::from).collect();
        // A store that lost its text still has rows.
        texts.resize_with(range.len(), || Arc::from(""));
        texts
    }

    /// Kind, text and numbers of the `n`th deletion or addition of a change block.
    fn nth_change(&self, unit: &Unit, n: usize, deletion: bool) -> Option<(usize, Option<usize>)> {
        let parts = self.parts_of(unit);
        let before = |part: &Part| {
            if deletion {
                part.deletions_before
            } else {
                part.additions_before
            }
        };
        let mut at = parts.partition_point(|part| before(part) <= n);
        while at > 0 {
            at -= 1;
            let part = &parts[at];
            if part.deletion == deletion {
                let offset = n - before(part);
                return (offset < part.len)
                    .then(|| (part.row + offset, part.line.map(|line| line + offset)));
            }
        }
        None
    }

    fn split_row(&self, split: usize) -> Option<SplitDiffRow> {
        let unit = self.unit_of_split(split)?;
        let offset = split - unit.split;
        match &unit.shape {
            Shape::Context { old, new } => {
                let text = self.text(unit.row + offset);
                Some(SplitDiffRow {
                    old_line: old.map(|line| line + offset),
                    old_text: Some(text.clone()),
                    new_line: new.map(|line| line + offset),
                    new_text: Some(text),
                    hunk: None,
                    changed: false,
                })
            }
            Shape::Hunk => Some(SplitDiffRow {
                old_line: None,
                old_text: None,
                new_line: None,
                new_text: None,
                hunk: Some(self.text(unit.row).to_string()),
                changed: false,
            }),
            Shape::Change { .. } => {
                let old = self.nth_change(unit, offset, true);
                let new = self.nth_change(unit, offset, false);
                Some(SplitDiffRow {
                    old_line: old.and_then(|(_, line)| line),
                    old_text: old.map(|(row, _)| self.text(row)),
                    new_line: new.and_then(|(_, line)| line),
                    new_text: new.map(|(row, _)| self.text(row)),
                    hunk: None,
                    changed: true,
                })
            }
        }
    }

    /// How many side-by-side rows have text on `side` before row `row`.
    fn present_before(&self, side: usize, row: usize) -> usize {
        if row >= self.inner.split_rows {
            return self.inner.present[side];
        }
        let Some(unit) = self.unit_of_split(row) else {
            return self.inner.present[side];
        };
        unit.present_before[side] + (row - unit.split).min(unit.present(side))
    }

    /// Rows with text on `side`: what that side scrolls through.
    pub(super) fn side_len(&self, side: usize) -> usize {
        self.inner.present[side]
    }

    /// The side-by-side row that is the `compact`th with text on `side`.
    pub(super) fn shared_row(&self, side: usize, compact: usize) -> Option<usize> {
        if compact >= self.inner.present[side] {
            return None;
        }
        let units = &self.inner.units;
        let at =
            units.partition_point(|unit| unit.present_before[side] + unit.present(side) <= compact);
        let unit = units.get(at)?;
        Some(unit.split + (compact - unit.present_before[side]))
    }

    /// Fractional side-by-side rows map continuously onto a side's rows, empty ranges included.
    pub(super) fn position(&self, side: usize, row: f32) -> f32 {
        let end = self.inner.split_rows;
        let row = row.clamp(0.0, end as f32);
        let index = (row.floor() as usize).min(end);
        let next = (index + 1).min(end);
        let low = self.present_before(side, index);
        let high = self.present_before(side, next);
        low as f32 + (high - low) as f32 * row.fract()
    }
}

/// The side-by-side rows of a diff.
#[derive(Clone, Copy)]
pub struct SplitRows<'a> {
    rows: &'a DiffRows,
}

impl SplitRows<'_> {
    pub fn len(&self) -> usize {
        self.rows.inner.split_rows
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, row: usize) -> Option<SplitDiffRow> {
        self.rows.split_row(row)
    }

    pub fn iter(&self) -> impl Iterator<Item = SplitDiffRow> + '_ {
        (0..self.len()).filter_map(|row| self.rows.split_row(row))
    }
}

#[cfg(test)]
mod tests;
