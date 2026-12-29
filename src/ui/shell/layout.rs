//! Which rows a pane shows: wrapped lines, collapsed folds, and the headers
//! that stay at the top while their blocks scroll by.

use loog_ui::core::id;
use loog_ui::display::fold_progress;
use super::super::code::Pin;
use super::super::indent_folds;
use super::*;
use crate::domain::workspace_session::SavedFold;
use crate::domain::document::DocumentStamp;
use loog_editor_core::normal::Movement;
use loog_editor_core::text::{DisplayMap, Selection, TextBuffer};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// A text longer than this is not scanned for folds on the thread that draws.
const MAX_INDENT_BYTES: usize = 1 << 20;
/// The share of a pane's height the pinned headers may take.
const PINNED_SHARE: f32 = 0.4;

/// A fold that is opening or closing, to be drawn part way.
#[derive(Clone, Copy)]
struct Turning {
    view: ViewId,
    /// The block's header.
    line: usize,
    closing: bool,
}

/// A block that folds: its header's line and the last line it takes with it.
type Block = (usize, usize);

/// The folds a tab keeps closed, as of one state of its text.
struct Closed {
    stamp: DocumentStamp,
    ranges: Vec<Range<usize>>,
}

struct Mapped {
    stamp: DocumentStamp,
    columns: Option<usize>,
    closed: Vec<Range<usize>>,
    tab: usize,
    map: Rc<DisplayMap>,
}

#[derive(Default)]
pub(crate) struct Layouts {
    maps: HashMap<PaneId, Mapped>,
    closed: HashMap<ViewId, Closed>,
    turning: Option<Turning>,
    /// The blocks of a document, and whether its syntax tree named them.
    blocks: HashMap<FileId, (DocumentStamp, bool, Rc<Vec<Block>>)>,
    /// Documents whose wrapping was switched for this window.
    pub(super) wrapping: HashMap<FileId, bool>,
}

/// A short print of a line, to tell whether a fold still begins and ends as it did.
fn line_print(buffer: &TextBuffer, line: usize) -> u64 {
    let range = buffer.line_range(line);
    let mut end = range.end.min(range.start + 256);
    while end > range.start && !buffer.is_grapheme_boundary(end) {
        end -= 1;
    }
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ range.len() as u64;
    for byte in buffer.slice(range.start..end).bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Whether a saved fold still fits the text: it covers whole lines and begins
/// and ends with the lines it was made on.
fn still_fits(buffer: &TextBuffer, fold: &SavedFold) -> bool {
    if fold.start >= fold.end || fold.end > buffer.len() {
        return false;
    }
    let (first, last) = (buffer.line_of(fold.start), buffer.line_of(fold.end - 1));
    last > first
        && buffer.line_start(first) == fold.start
        && (fold.end == buffer.len() || buffer.line_start(buffer.line_of(fold.end)) == fold.end)
        && line_print(buffer, first) == fold.head
        && line_print(buffer, last) == fold.tail
}

impl Shell {
    /// The closed folds of a tab as the session remembers them.
    pub(super) fn saved_folds(&self, view: ViewId) -> Vec<SavedFold> {
        let Some(closed) = self.layouts.closed.get(&view) else { return Vec::new() };
        let document = self.workspace.view_document(view).and_then(|id| self.workspace.core.documents.get(&id));
        let Some(document) = document else { return Vec::new() };
        let buffer = &document.buffer;
        closed
            .ranges
            .iter()
            .filter(|range| range.start < range.end && range.end <= buffer.len())
            .map(|range| SavedFold {
                start: range.start,
                end: range.end,
                head: line_print(buffer, buffer.line_of(range.start)),
                tail: line_print(buffer, buffer.line_of(range.end - 1)),
            })
            .collect()
    }

    /// Closes again the folds of a tab that still fit its text.
    pub(super) fn restore_folds(&mut self, view: ViewId, folds: &[SavedFold]) {
        let Some(id) = self.workspace.view_document(view) else { return };
        let Some(document) = self.workspace.core.documents.get(&id) else { return };
        let ranges: Vec<Range<usize>> = folds
            .iter()
            .filter(|fold| still_fits(&document.buffer, fold))
            .map(|fold| fold.start..fold.end)
            .collect();
        if !ranges.is_empty() {
            self.layouts.closed.insert(view, Closed { stamp: document.stamp(id), ranges });
        }
    }
}

/// The whole lines a block covers.
fn block_range(buffer: &TextBuffer, (first, last): Block) -> Range<usize> {
    let end = if last + 1 < buffer.line_count() {
        buffer.line_start(last + 1)
    } else {
        buffer.len()
    };
    buffer.line_start(first)..end
}

/// One block per header, nested and never crossing.
fn blocks_of(buffer: &TextBuffer, ranges: &[Range<usize>]) -> Vec<Block> {
    let mut found: Vec<Block> = ranges
        .iter()
        .filter(|r| r.start < r.end && r.end <= buffer.len())
        .map(|r| (buffer.line_of(r.start), buffer.line_of(r.end - 1)))
        .filter(|(first, last)| last > first)
        .collect();
    // The farthest end first among those sharing a header.
    found.sort_by_key(|&(first, last)| (first, std::cmp::Reverse(last)));
    found.dedup_by_key(|block| block.0);
    let mut open: Vec<usize> = Vec::new();
    found.retain(|&(first, last)| {
        while open.last().is_some_and(|&end| end < first) {
            open.pop();
        }
        let nested = open.last().is_none_or(|&end| last <= end);
        if nested {
            open.push(last);
        }
        nested
    });
    found
}

/// The headers to pin over a view scrolled to `scroll`, the outermost first.
fn pins(
    buffer: &TextBuffer,
    map: &DisplayMap,
    blocks: &[Block],
    scroll: f32,
    line_height: f32,
    most: usize,
) -> Vec<Pin> {
    let mut found = Vec::new();
    if scroll <= 0.0 || line_height <= 0.0 {
        return found;
    }
    let first = (scroll / line_height).floor() as usize;
    for depth in 0..most {
        let probe = first + depth;
        if probe >= map.len() {
            break;
        }
        let line = map.source_line(probe);
        let chain = blocks.iter().filter(|(from, to)| *from <= line && line <= *to);
        let Some(&(header, last)) = chain.clone().nth(depth) else { break };
        if map.hidden(buffer, buffer.line_start(header)) {
            break;
        }
        let row = map.row_of(buffer, buffer.line_start(header));
        let slot = depth as f32 * line_height;
        if row as f32 * line_height - scroll >= slot {
            break;
        }
        let end = if last + 1 < buffer.line_count() {
            map.row_of(buffer, buffer.line_start(last + 1))
        } else {
            map.len()
        };
        // The end of a block pushes its header out.
        let top = slot.min(end as f32 * line_height - scroll - line_height);
        if top > -line_height {
            found.push(Pin { line: header, row, top });
        }
    }
    found
}

impl Shell {
    fn wraps(&self, pane: PaneId) -> bool {
        self.workspace
            .pane_document(pane)
            .and_then(|file| self.layouts.wrapping.get(&file).copied())
            .unwrap_or_else(|| self.editor_settings(pane).soft_wrap)
    }

    pub(super) fn toggle_wrap(&mut self) {
        let pane = self.workspace.active_pane();
        let Some(file) = self.workspace.pane_document(pane) else { return };
        let wraps = !self.wraps(pane);
        self.layouts.wrapping.insert(file, wraps);
        let (_, y) = self.workspace.scroll(pane);
        self.workspace.set_scroll(pane, 0.0, y);
        self.follow = true;
    }

    fn view_shown(&self, pane: PaneId) -> Option<(ViewId, FileId, DocumentStamp)> {
        let view = self.workspace.pane(pane)?.active()?;
        let file = self.workspace.pane_document(pane)?;
        let stamp = self.workspace.core.documents.get(&file)?.stamp(file);
        Some((view, file, stamp))
    }

    /// The closed folds of the tab `pane` shows, carried along with the edits
    /// made since they were closed.
    fn closed(&mut self, pane: PaneId) -> Vec<Range<usize>> {
        let Some((view, file, stamp)) = self.view_shown(pane) else { return Vec::new() };
        let Some(closed) = self.layouts.closed.get_mut(&view) else { return Vec::new() };
        if closed.stamp == stamp {
            return closed.ranges.clone();
        }
        let buffer = &self.workspace.core.documents[&file].buffer;
        match buffer.revisions_since(closed.stamp.version, closed.stamp.snapshot_identity) {
            Some(revisions) if closed.stamp.incarnation == stamp.incarnation => {
                for range in &mut closed.ranges {
                    for revision in &revisions {
                        *range = revision.map(range.start, true)..revision.map(range.end, false);
                    }
                }
                closed.ranges.retain(|r| {
                    r.start < r.end
                        && r.end <= buffer.len()
                        && buffer.line_of(r.end - 1) > buffer.line_of(r.start)
                });
            }
            _ => closed.ranges.clear(),
        }
        closed.stamp = stamp;
        closed.ranges.clone()
    }

    pub(super) fn display_map(&mut self, pane: PaneId) -> Option<Rc<DisplayMap>> {
        let area = self.pane_area_of(pane)?;
        let mut closed = self.closed(pane);
        // A block on its way shut is still laid out until it has gone.
        if let Some(turning) = self.layouts.turning.filter(|t| t.closing) {
            let view = self.view_shown(pane).map(|shown| shown.0);
            let buffer = self.workspace.pane_document(pane).map(|file| &self.workspace.core.documents[&file].buffer);
            if let Some(buffer) = buffer.filter(|_| view == Some(turning.view)) {
                closed.retain(|range| buffer.line_of(range.start) != turning.line);
            }
        }
        let wraps = self.wraps(pane);
        let file = self.workspace.pane_document(pane)?;
        let document = self.workspace.core.documents.get(&file)?;
        let buffer = &document.buffer;
        let stamp = document.stamp(file);
        let columns = wraps.then(|| self.code.columns(buffer, area.w));
        let tab = buffer.options().tab_width;
        if let Some(mapped) = self.layouts.maps.get(&pane) {
            if mapped.stamp == stamp
                && mapped.columns == columns
                && mapped.closed == closed
                && mapped.tab == tab
            {
                return Some(mapped.map.clone());
            }
        }
        let wide = self.code.wide_cells();
        let map = Rc::new(DisplayMap::with_wide_cells(buffer, columns, wide, &closed));
        let mapped = Mapped { stamp, columns, closed, tab, map: map.clone() };
        self.layouts.maps.insert(pane, mapped);
        Some(map)
    }

    /// What can be folded in the document `pane` shows: what its syntax tree
    /// names, or what its indentation suggests.
    pub(super) fn blocks(&mut self, pane: PaneId) -> Rc<Vec<Block>> {
        let none = Rc::new(Vec::new());
        let Some((_, file, stamp)) = self.view_shown(pane) else { return none };
        let settings = self.editor_settings(pane);
        let syntax = self.highlighter.as_ref().and_then(|w| w.folding(stamp));
        let named = syntax.as_ref().is_some_and(|ranges| !ranges.is_empty());
        if let Some((of, by_tree, blocks)) = self.layouts.blocks.get(&file) {
            if *of == stamp && *by_tree == named {
                return blocks.clone();
            }
        }
        let Some(document) = self.workspace.core.documents.get(&file) else { return none };
        let buffer = &document.buffer;
        let ranges = match syntax {
            Some(ranges) if named => ranges.to_vec(),
            _ if self.language.ambient.folds(file, stamp.version).is_some() => {
                self.language.ambient.folds(file, stamp.version).unwrap_or_default().to_vec()
            }
            _ if settings.fold_by_indent
                && !buffer.is_file_backed()
                && buffer.len() <= MAX_INDENT_BYTES =>
            {
                indent_folds::ranges(buffer.text(), settings.tab_width, &|| false).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        let blocks = Rc::new(blocks_of(buffer, &ranges));
        self.layouts.blocks.insert(file, (stamp, named, blocks.clone()));
        blocks
    }

    /// Reads the blocks of `file` again when they are next asked for.
    pub(super) fn forget_blocks(&mut self, file: FileId) {
        self.layouts.blocks.remove(&file);
    }

    /// The headers pinned over `pane`.
    pub(super) fn pinned(&mut self, pane: PaneId) -> Vec<Pin> {
        let settings = self.editor_settings(pane);
        if !settings.sticky_scroll {
            return Vec::new();
        }
        let Some(area) = self.pane_area_of(pane) else { return Vec::new() };
        let Some(map) = self.display_map(pane) else { return Vec::new() };
        let blocks = self.blocks(pane);
        let Some(editor) = self.workspace.editor(pane) else { return Vec::new() };
        let line_height = self.code.line_height;
        let room = (area.h * PINNED_SHARE / line_height).floor() as usize;
        let most = settings.sticky_scroll_max_lines.min(room).max(1);
        let scroll = self.workspace.scroll(pane).1;
        pins(editor.buffer(), &map, &blocks, scroll, line_height, most)
    }

    /// Opens whatever hides the caret.
    pub(super) fn reveal_caret(&mut self, pane: PaneId) {
        let closed = self.closed(pane);
        if closed.is_empty() {
            return;
        }
        let Some((view, ..)) = self.view_shown(pane) else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let buffer = editor.buffer();
        let cursor = editor.cursor();
        let line = buffer.line_of(cursor);
        let hides = |range: &Range<usize>| {
            line > buffer.line_of(range.start) && line <= buffer.line_of(range.end - 1)
        };
        if let Some(kept) = self.layouts.closed.get_mut(&view) {
            kept.ranges.retain(|range| !hides(range));
        }
    }

    /// Replaces the closed folds of the active tab by what `change` makes of
    /// them, and takes the carets out of what is now hidden.
    fn close_folds(
        &mut self,
        pane: PaneId,
        change: impl FnOnce(&mut Vec<Range<usize>>, &TextBuffer),
    ) {
        let mut ranges = self.closed(pane);
        let Some((view, file, stamp)) = self.view_shown(pane) else { return };
        let Some(document) = self.workspace.core.documents.get(&file) else { return };
        let before = ranges.clone();
        change(&mut ranges, &document.buffer);
        ranges.sort_by_key(|r| r.start);
        ranges.dedup();
        // One block opened or shut is shown on its way; many at once just are.
        let only = |a: &[Range<usize>], b: &[Range<usize>]| {
            let mut extra = a.iter().filter(|range| !b.contains(range));
            extra.next().filter(|_| extra.next().is_none()).map(|range| range.start)
        };
        let turned = match (only(&ranges, &before), only(&before, &ranges)) {
            (Some(at), None) if ranges.len() == before.len() + 1 => Some((at, true)),
            (None, Some(at)) if before.len() == ranges.len() + 1 => Some((at, false)),
            _ => None,
        };
        self.layouts.turning = turned.map(|(at, closing)| {
            Turning { view, line: document.buffer.line_of(at), closing }
        });
        self.layouts.closed.insert(view, Closed { stamp, ranges: ranges.clone() });
        let Some(mut editor) = self.workspace.editor_mut(pane) else { return };
        editor.map_selections(|buffer, mut selection| {
            for range in &ranges {
                let header = buffer.line_of(range.start);
                let last = buffer.line_of(range.end - 1);
                let end = buffer.line_range(header).end;
                let hidden = |at: usize| (header + 1..=last).contains(&buffer.line_of(at));
                if hidden(selection.cursor) {
                    selection.cursor = end;
                }
                if selection.anchor.is_some_and(hidden) {
                    selection.anchor = Some(end);
                }
            }
            selection
        });
    }

    /// The rows of the block of `pane` that is opening or shutting: the first,
    /// how many, and how much of them shows.
    pub(super) fn unfolding(&mut self, pane: PaneId, map: &DisplayMap) -> Option<(usize, usize, f32)> {
        let turning = self.layouts.turning?;
        let (view, file, _) = self.view_shown(pane)?;
        if view != turning.view {
            return None;
        }
        let name = id(&format!("fold {view:?} {} {}", turning.line, turning.closing));
        let p = fold_progress(&mut self.controls.ui, name, turning.closing);
        if p == if turning.closing { 0.0 } else { 1.0 } {
            self.layouts.turning = None;
            return None;
        }
        let &(_, last) = self.blocks(pane).iter().find(|block| block.0 == turning.line)?;
        let buffer = &self.workspace.core.documents.get(&file)?.buffer;
        let row = |line: usize| {
            if line < buffer.line_count() {
                map.row_of(buffer, buffer.line_start(line))
            } else {
                map.len()
            }
        };
        let (first, end) = (row(turning.line + 1), row(last + 1));
        Some((first, end.saturating_sub(first), p))
    }

    pub(super) fn toggle_fold(&mut self, pane: PaneId, line: usize) {
        let blocks = self.blocks(pane);
        self.close_folds(pane, |closed, buffer| {
            let start = buffer.line_start(line);
            let before = closed.len();
            closed.retain(|range| range.start != start);
            if closed.len() == before {
                if let Some(&block) = blocks.iter().find(|block| block.0 == line) {
                    closed.push(block_range(buffer, block));
                }
            }
        });
    }

    pub(super) fn fold_command(&mut self, action: Action) {
        let pane = self.workspace.active_pane();
        let blocks = self.blocks(pane);
        let Some(editor) = self.workspace.editor(pane) else { return };
        let buffer = editor.buffer();
        let line = buffer.line_of(editor.cursor());
        let selected: Vec<Block> = editor
            .selections()
            .iter()
            .filter_map(|s| s.range())
            .map(|r| (buffer.line_of(r.start), buffer.line_of(r.end - 1)))
            .filter(|(first, last)| last > first)
            .collect();
        self.close_folds(pane, |closed, buffer| match action {
            Action::UnfoldAll => closed.clear(),
            Action::FoldAll => {
                closed.extend(blocks.iter().map(|&block| block_range(buffer, block)));
            }
            Action::FoldSelection => {
                closed.extend(selected.iter().map(|&block| block_range(buffer, block)));
            }
            Action::Fold => {
                let innermost = blocks
                    .iter()
                    .filter(|(first, last)| *first <= line && line <= *last)
                    .filter(|&&(first, _)| {
                        !closed.iter().any(|r| r.start == buffer.line_start(first))
                    })
                    .max_by_key(|block| block.0);
                if let Some(&block) = innermost {
                    closed.push(block_range(buffer, block));
                }
            }
            Action::Unfold => {
                let found = closed
                    .iter()
                    .position(|r| buffer.line_of(r.start) == line);
                if let Some(at) = found {
                    closed.remove(at);
                }
            }
            _ => {}
        });
        self.follow = true;
    }

    /// Moves the carets over rows as shown where those differ from lines.
    /// Returns whether it did.
    pub(super) fn move_over_rows(&mut self, movement: Movement, extend: bool) -> bool {
        let pane = self.workspace.active_pane();
        let Some(map) = self.display_map(pane) else { return false };
        let vertical = matches!(
            movement,
            Movement::Up | Movement::Down | Movement::PageUp(_) | Movement::PageDown(_)
        );
        let within = matches!(movement, Movement::Home | Movement::End);
        if !(vertical && (map.wrapped() || map.folded()) || within && map.wrapped()) {
            return false;
        }
        self.edit(|editor| {
            editor.map_selections(|buffer, selection| {
                map.navigate(buffer, selection, movement, extend)
            });
        });
        true
    }

    /// Puts the caret on a pinned header and brings its line into view.
    pub(super) fn go_to_pinned(&mut self, pane: PaneId, line: usize) {
        self.workspace.core.activate_pane(pane);
        self.focus = Focus::Text;
        let Some(mut editor) = self.workspace.editor_mut(pane) else { return };
        let offset = editor.buffer().line_start(line);
        editor.set_selection(Selection::caret(offset));
        let Some(map) = self.display_map(pane) else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let row = map.row_of(editor.buffer(), offset);
        let blocks = self.blocks(pane);
        // The headers around it stay pinned above it.
        let above = blocks.iter().filter(|(from, to)| *from < line && line <= *to).count();
        let above = above.min(self.editor_settings(pane).sticky_scroll_max_lines);
        let x = self.workspace.scroll(pane).0;
        let y = row.saturating_sub(above) as f32 * self.code.line_height;
        self.workspace.set_scroll(pane, x, y);
    }
}
