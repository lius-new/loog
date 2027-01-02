//! The text of one editor pane: measuring it, drawing it and finding what is
//! under the pointer.

use crate::domain::line_change::LineChange;
use crate::features::git::conflict::{ConflictPart, ConflictRegion};
use loog_ui::kit::disclosure;
use super::theme::*;
use crate::features::settings::font::{parse_stack, FontSettings};
use crate::features::syntax::TokenSpan;
use super::indent::Spacing;
use loog_editor_core::text::{Assoc, DisplayMap, Editor, Selection, TextBuffer};
use super::caret::{CaretMotion, Within};
use crate::domain::identity::PaneId;
use crate::features::extensions::input::CaretShape;
use loog_render::{platform::win32::TextShaper, Canvas, Color, Line, Rect};
use std::{collections::HashMap, ops::Range, rc::Rc};

const PADDING: f32 = 4.0;
/// Either side of the numbers: from the edge, and to the fold arrows.
const NUMBER_PAD: f32 = 7.0;
/// The fold arrows, and what is left after them: the change bar, and room that
/// keeps it apart from an arrow.
pub(crate) const FOLD: f32 = 10.0;
pub(crate) const FOLD_PAD: f32 = 8.0;
/// A change bar, at the gutter's edge. Lit, it reaches as far again into the
/// room left of the text.
pub(crate) const CHANGE_BAR: f32 = 3.0;
/// Room the scrollbar takes from a wrapped row.
const SCROLLBAR: f32 = 12.0;
/// Shaped lines kept before the cache starts over.
const CACHED_LINES: usize = 1024;
const CACHED_CELLS: usize = 4096;
/// A line longer than this, when not wrapped, is shaped only where it is seen.
const LONG_LINE: usize = 4096;
pub(crate) const DEFAULT_FAMILIES: [&str; 6] = ["Cascadia Mono", "Cascadia Code", "Consolas", "Courier New", "Noto Sans SC", "DengXian"];

pub(crate) struct Code {
    shaper: TextShaper,
    shaped: HashMap<String, Rc<Line>>,
    /// Single cells of a grid, in the regular face and the bold one.
    cells: [HashMap<String, Rc<Line>>; 2],
    bold: Option<TextShaper>,
    families: Vec<String>,
    weight: u16,
    /// Text size in physical pixels, that `shaped` holds.
    px: u16,
    pub(crate) scale: f32,
    default_size: f32,
    pub(crate) font_size: f32,
    spacing: f32,
    pub(crate) line_height: f32,
    /// Width of a digit, in logical pixels.
    pub(crate) column: f32,
    /// The spaces of one level of indentation; `None` draws no guides.
    pub(crate) indent: Option<usize>,
    pub(crate) tab: usize,
    pub(crate) brackets: bool,
    /// Marks blanks.
    pub(crate) whitespace: bool,
    pub(crate) caret: CaretMotion,
    /// How the carets are drawn, as whatever owns input asks.
    pub(crate) shape: CaretShape,
    /// Text the servers show inside lines, by the text it belongs to.
    pub(crate) hints: HashMap<usize, (u64, Rc<Vec<(usize, String)>>)>,
    /// The changed lines Git reports, and of which file of them.
    pub(crate) changes: Option<(std::sync::Arc<LineChanges>, std::path::PathBuf)>,
    /// How far the change bar of each line, counted from zero, has widened
    /// under the pointer.
    pub(crate) lit_changes: std::collections::BTreeMap<usize, f32>,
    /// The conflicts of the pane being drawn.
    pub(crate) conflicts: Rc<Vec<ConflictRegion>>,
    /// Who last changed a line, said after it.
    pub(crate) blame: Option<(usize, String)>,
    /// The text of the pane being drawn that a Ctrl+click goes from.
    pub(crate) link: Option<Range<usize>>,
}

/// The lines of each file that differ from what Git holds, numbered from one.
pub(crate) type LineChanges =
    std::collections::BTreeMap<std::path::PathBuf, std::collections::BTreeMap<usize, LineChange>>;

/// Where a pane's text is shown.
#[derive(Clone, Copy)]
pub(crate) struct View {
    pub(crate) area: Rect,
    pub(crate) scroll: (f32, f32),
}

/// A header kept at the top while its block scrolls by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pin {
    pub(crate) line: usize,
    /// The row that shows the header.
    pub(crate) row: usize,
    /// Below the top of the text.
    pub(crate) top: f32,
}

/// What the gutter says about folding.
pub(crate) struct Folds<'a> {
    /// The lines that start a block, in order.
    pub(crate) headers: &'a [usize],
    /// The pointer is over the gutter, which shows what can be closed.
    pub(crate) pointed: f32,
    /// A block on its way open or shut: its first line, and how open it is.
    pub(crate) turn: Option<(usize, f32)>,
}

/// What an input method is composing, and the caret in it, in characters.
pub(crate) struct Composing<'a> {
    pub(crate) text: &'a str,
    pub(crate) caret: usize,
}

impl Code {
    pub(crate) fn new(font: &FontSettings) -> Result<Code, String> {
        let stack = parse_stack(&font.family);
        let families: Vec<&str> = stack.iter().map(String::as_str).chain(DEFAULT_FAMILIES).collect();
        let size = f32::from(font.size);
        let weight = font.clamped().weight;
        let mut code = Code {
            shaper: TextShaper::new(&families, 4)?.weighted(weight),
            weight,
            shaped: HashMap::new(),
            cells: Default::default(),
            bold: None,
            families: families.iter().map(|family| family.to_string()).collect(),
            px: 0,
            scale: 1.0,
            default_size: size,
            font_size: size,
            spacing: f32::from(font.line_height) / 100.0,
            line_height: 0.0,
            column: size * 0.6,
            indent: Some(4),
            tab: 4,
            brackets: true,
            whitespace: false,
            caret: CaretMotion::default(),
            shape: CaretShape::default(),
            hints: HashMap::new(),
            link: None,
            changes: None,
            lit_changes: Default::default(),
            conflicts: Rc::default(),
            blame: None,
        };
        code.set_size(size);
        Ok(code)
    }

    fn set_size(&mut self, size: f32) {
        self.font_size = size.clamp(8.0, 40.0);
        self.line_height = (self.font_size * self.spacing).round();
        self.column = self.font_size * 0.6;
        self.px = 0;
    }

    /// Makes the text `steps` points larger; 0 goes back to the settings' size.
    pub(crate) fn zoom(&mut self, steps: f32) {
        let size = if steps == 0.0 { self.default_size } else { self.font_size + steps };
        self.set_size(size);
    }

    pub(crate) fn resize(&mut self, scale: f32) {
        let px = (self.font_size * scale).round().max(1.0) as u16;
        if px != self.px || scale != self.scale {
            self.shaped.clear();
            self.cells.iter_mut().for_each(HashMap::clear);
            self.px = px;
            self.scale = scale;
            self.column = self.shaper.column(px) / scale;
        }
    }

    pub(crate) fn shape(&mut self, text: &str) -> Rc<Line> {
        if let Some(line) = self.shaped.get(text) {
            return line.clone();
        }
        if self.shaped.len() >= CACHED_LINES {
            self.shaped.clear();
        }
        let line = Rc::new(self.shaper.shape(text, self.px.max(1)));
        self.shaped.insert(text.to_owned(), line.clone());
        line
    }

    /// One cell of a character grid, in the regular or the bold face. Each is
    /// shaped on its own, so no ligature joins it to its neighbours.
    pub(crate) fn cell(&mut self, text: &str, bold: bool) -> Rc<Line> {
        if let Some(line) = self.cells[usize::from(bold)].get(text) {
            return line.clone();
        }
        if self.cells[0].len() + self.cells[1].len() >= CACHED_CELLS {
            self.cells.iter_mut().for_each(HashMap::clear);
        }
        let px = self.px.max(1);
        let line = if bold {
            if self.bold.is_none() {
                self.bold = TextShaper::new(&self.families.iter().map(String::as_str).collect::<Vec<_>>(), 4)
                    .ok()
                    .map(|shaper| shaper.weighted(self.weight).bold());
            }
            match &mut self.bold {
                Some(shaper) => Rc::new(shaper.shape(text, px)),
                None => Rc::new(self.shaper.shape(text, px)),
            }
        } else {
            Rc::new(self.shaper.shape(text, px))
        };
        self.cells[usize::from(bold)].insert(text.to_owned(), line.clone());
        line
    }

    /// The shaped text of a displayed row.
    fn row(&mut self, buffer: &TextBuffer, range: &Range<usize>) -> Rc<Line> {
        let text = buffer.slice(range.clone()).into_owned();
        self.shape(&text)
    }

    /// What of a row is shaped, and how far along the row that starts. The
    /// bounds move in steps, so that small scrolls reuse the shaped fragment.
    fn part(&self, buffer: &TextBuffer, map: &DisplayMap, row: usize, view: View) -> (Range<usize>, f32) {
        let shown = map.row(buffer, row);
        if map.wrapped() || shown.range.len() <= LONG_LINE {
            return (shown.range.clone(), 0.0);
        }
        let left = (view.scroll.0 / self.column).floor() as usize;
        let right = ((view.scroll.0 + view.area.w) / self.column).ceil() as usize;
        let left = left.saturating_sub(16) / 32 * 32;
        let right = right.saturating_add(16).div_ceil(32) * 32;
        let part = buffer.display_column_range(shown.line, left, right).unwrap_or_else(|| {
            let end = buffer.line_end(shown.line);
            end..end
        });
        // A folded row ends before its line does.
        let part = part.start.clamp(shown.range.start, shown.range.end)..part.end.clamp(shown.range.start, shown.range.end);
        let along = (buffer.display_column(part.start) - buffer.display_column(shown.range.start)) as f32 * self.column;
        (part, along)
    }

    pub(crate) fn set_hints(&mut self, buffer: &TextBuffer, hints: Rc<Vec<(usize, String)>>) {
        if self.hints.len() >= 16 {
            self.hints.clear();
        }
        self.hints.insert(buffer.snapshot_identity(), (buffer.version(), hints));
    }

    /// The hints inside `range` of the text, placed from its start.
    fn inlays(&self, buffer: &TextBuffer, range: &Range<usize>, ends: bool) -> Inlays {
        let Some((version, hints)) = self.hints.get(&buffer.snapshot_identity()) else { return Inlays::default() };
        if *version != buffer.version() {
            return Inlays::default();
        }
        let first = hints.partition_point(|hint| hint.0 < range.start);
        Inlays(
            hints[first..]
                .iter()
                .take_while(|hint| hint.0 < range.end || (ends && hint.0 == range.end))
                .map(|(at, text)| (at - range.start, text.clone()))
                .collect(),
        )
    }

    /// How far along its row the character at `offset` stands.
    fn along(&mut self, buffer: &TextBuffer, map: &DisplayMap, row: usize, view: View, offset: usize) -> f32 {
        let shown = map.row(buffer, row);
        let offset = offset.clamp(shown.range.start, shown.range.end);
        let (part, start) = self.part(buffer, map, row, view);
        if offset < part.start || offset > part.end {
            // Out of sight: counted in columns, without shaping what lies between.
            return (buffer.display_column(offset) - buffer.display_column(shown.range.start)) as f32 * self.column;
        }
        let inlays = self.inlays(buffer, &part, part.end == shown.range.end);
        let text = inlays.within(&buffer.slice(part.clone()));
        start + self.shape(&text).x_of(inlays.before(offset - part.start)) / self.scale
    }

    /// The cells a wrapped row of a pane this wide holds.
    pub(crate) fn columns(&self, buffer: &TextBuffer, width: f32) -> usize {
        let room = width - self.gutter(buffer) - PADDING - SCROLLBAR;
        (room / self.column).floor().max(4.0) as usize
    }

    /// How many cells a wide character is drawn with.
    pub(crate) fn wide_cells(&mut self) -> f32 {
        let wide = self.shape("中").width / self.scale;
        wide / self.column
    }

    pub(crate) fn gutter(&self, buffer: &TextBuffer) -> f32 {
        let digits = (buffer.line_count().max(1).ilog10() + 1).max(2);
        NUMBER_PAD + (digits as f32 * self.column).ceil() + NUMBER_PAD + FOLD + FOLD_PAD
    }

    /// The height of everything, with room to scroll the last line to the top.
    /// Where the text itself shows in a pane: right of the gutter and left of
    /// the vertical scrollbar.
    pub(crate) fn text_area(&self, buffer: &TextBuffer, view: Rect) -> Rect {
        let left = self.gutter(buffer);
        Rect::new(view.x + left, view.y, (view.w - left - SCROLLBAR).max(0.0), view.h)
    }

    /// How far the text can be moved sideways: what of its longest line is past
    /// the edge. Wrapped text does not move.
    pub(crate) fn most_across(&self, buffer: &TextBuffer, map: &DisplayMap, view: Rect) -> f32 {
        if map.wrapped() {
            return 0.0;
        }
        // Room after the line's end for the caret.
        let length = PADDING + (buffer.max_line_display_width() + 4) as f32 * self.column;
        (length - self.text_area(buffer, view).w).max(0.0)
    }

    pub(crate) fn content_height(&self, map: &DisplayMap, view: Rect) -> f32 {
        (map.len() - 1) as f32 * self.line_height + view.h
    }

    pub(crate) fn page(&self, view: Rect) -> usize {
        (view.h / self.line_height).floor().max(2.0) as usize - 1
    }

    /// The rows that can be seen.
    pub(crate) fn visible(&self, map: &DisplayMap, view: View) -> Range<usize> {
        let count = map.len();
        let first = ((view.scroll.1 / self.line_height).floor() as usize).min(count - 1);
        let last = ((view.scroll.1 + view.area.h) / self.line_height).ceil() as usize;
        first..last.clamp(first + 1, count)
    }

    /// The byte offset shown at a point of the window.
    /// The row under a point of the window.
    pub(crate) fn row_at(&self, map: &DisplayMap, view: View, y: f32) -> usize {
        let row = ((y - view.area.y + view.scroll.1) / self.line_height).floor().max(0.0) as usize;
        row.min(map.len() - 1)
    }

    /// The byte offset shown at a point of the window.
    pub(crate) fn offset_at(
        &mut self,
        buffer: &TextBuffer,
        map: &DisplayMap,
        view: View,
        x: f32,
        y: f32,
    ) -> usize {
        let row = self.row_at(map, view, y);
        let (part, start) = self.part(buffer, map, row, view);
        let ends = part.end == map.row(buffer, row).range.end;
        let left = view.area.x + self.gutter(buffer) + PADDING;
        let along = (x - left + view.scroll.0 - start) * self.scale;
        let inlays = self.inlays(buffer, &part, ends);
        let text = inlays.within(&buffer.slice(part.clone()));
        let line = self.shape(&text);
        part.start + inlays.source(line.offset_at(along))
    }

    /// The left and top of the character at `offset`.
    pub(crate) fn point_of(
        &mut self,
        buffer: &TextBuffer,
        map: &DisplayMap,
        view: View,
        offset: usize,
    ) -> (f32, f32) {
        let offset = offset.min(buffer.len());
        let at = map.row_of(buffer, offset);
        let along = self.along(buffer, map, at, view, offset);
        (
            view.area.x + self.gutter(buffer) + PADDING - view.scroll.0 + along,
            view.area.y + at as f32 * self.line_height - view.scroll.1,
        )
    }

    /// The scroll position that shows the caret.
    pub(crate) fn follow(
        &mut self,
        buffer: &TextBuffer,
        map: &DisplayMap,
        caret: (usize, Assoc),
        view: View,
    ) -> (f32, f32) {
        let (mut x, mut y) = view.scroll;
        let at = map.caret_row(buffer, caret.0, caret.1);
        let top = at as f32 * self.line_height;
        if top < y {
            y = top;
        } else if top + self.line_height > y + view.area.h {
            y = top + self.line_height - view.area.h;
        }
        if map.wrapped() {
            return (0.0, y.max(0.0));
        }
        let along = self.along(buffer, map, at, view, caret.0);
        let room = (view.area.w - self.gutter(buffer) - PADDING - self.column * 3.0).max(self.column);
        if along < x {
            x = (along - self.column * 4.0).max(0.0);
        } else if along > x + room {
            x = along - room;
        }
        (x, y.max(0.0))
    }

    /// Draws the headers that stay at the top, over the text.
    pub(crate) fn draw_pinned(
        &mut self,
        canvas: &mut Canvas<'_>,
        buffer: &TextBuffer,
        map: &DisplayMap,
        view: View,
        spans: &[TokenSpan],
        pins: &[Pin],
    ) {
        let area = view.area;
        let gutter = self.gutter(buffer);
        let origin = area.x + gutter + PADDING - view.scroll.0;
        // The inner headers slide out from under the outer ones.
        for pin in pins.iter().rev() {
            let top = area.y + pin.top;
            let baseline = top + self.line_height * 0.5 + self.font_size * 0.36;
            canvas.fill(Rect::new(area.x, top, area.w, self.line_height), c().bg);
            let number = self.shape(&(pin.line + 1).to_string());
            let number_left = area.x + gutter - FOLD - FOLD_PAD - NUMBER_PAD - number.width / self.scale;
            canvas.line_glyphs(number_left, baseline, &number, c().text_faint);
            let (part, start) = self.part(buffer, map, pin.row, view);
            let line = self.row(buffer, &part);
            let colors = runs(&line, spans, &part, 0, 0, &Inlays::default());
            let text = Rect::new(area.x + gutter, top, area.w - gutter, self.line_height);
            canvas.clip(text, |canvas| {
                canvas.line_colored(origin + start, baseline, &line, |x| color_at(&colors, x));
            });
        }
        if let Some(bottom) = pins.iter().map(|pin| pin.top + self.line_height).reduce(f32::max) {
            canvas.fill(Rect::new(area.x, area.y + bottom - 1.0, area.w, 1.0), c().border);
        }
    }

    /// Draws the text and returns where the caret of the primary selection is.
    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        editor: &Editor<'_>,
        map: &DisplayMap,
        view: View,
        spans: &[TokenSpan],
        focused: bool,
        marks: &[Range<usize>],
        underlines: &[(Range<usize>, Color)],
        composing: Option<Composing<'_>>,
        folds: Folds<'_>,
        pane: PaneId,
    ) {
        let buffer = editor.buffer();
        let area = view.area;
        let selections = editor.selections();
        let primary = selections[0];
        let cursor_line = buffer.line_of(primary.cursor);
        let cursor_at = map.caret_row(buffer, primary.cursor, primary.wrap_affinity);
        let gutter = self.gutter(buffer);
        let origin = area.x + gutter + PADDING - view.scroll.0;
        let text_area = Rect::new(area.x + gutter, area.y, area.w - gutter, area.h);

        let brackets = (focused && self.brackets).then(|| buffer.matching_brackets(primary.cursor)).flatten();
        let spacing = self.indent.map(|spaces| Spacing { tab: self.tab.max(1), spaces });
        // The guide of the block the caret is in stands out.
        let active = spacing.and_then(|spacing| spacing.active(buffer, cursor_line));
        // Carets are painted over every row, as one on its way crosses them.
        let mut carets = Vec::new();
        for at_row in self.visible(map, view) {
            let top = area.y + at_row as f32 * self.line_height - view.scroll.1;
            let baseline = top + self.line_height * 0.5 + self.font_size * 0.36;
            let shown = map.row(buffer, at_row);
            let row = shown.line;
            let current = row == cursor_line;
            if current && focused && primary.range().is_none() {
                canvas.fill(Rect::new(area.x, top, area.w, self.line_height), c().active_line);
            }
            let conflict = self.conflicts.iter().find_map(|region| region.part_of(row + 1)).map(|part| match part {
                ConflictPart::Current => c().diff.add_bg,
                ConflictPart::Incoming => c().conflict.incoming_bg,
                ConflictPart::Marker => c().conflict.marker_bg,
            });
            if let Some(back) = conflict {
                canvas.fill(Rect::new(area.x + gutter, top, area.w - gutter, self.line_height), back);
            }
            let (range, start) = self.part(buffer, map, at_row, view);
            // Whether the row's end is in what is shaped.
            let ends = range.end == shown.range.end;
            let text = buffer.slice(range.clone()).into_owned();
            // The next row goes on with the same line.
            let goes_on = at_row + 1 < map.len() && {
                let next = map.row(buffer, at_row + 1);
                next.continuation && next.line == row
            };
            let column = primary.cursor.saturating_sub(range.start).min(text.len());
            // What is being composed is shown in the line, at the caret.
            let composed = composing.as_ref().filter(|c| at_row == cursor_at && !c.text.is_empty());
            // While something is composed the row shows that and no hints.
            let inlays = if composed.is_some() { Inlays::default() } else { self.inlays(buffer, &range, ends) };
            let line = match composed {
                Some(composed) => {
                    let mut shown = text.clone();
                    shown.insert_str(column, composed.text);
                    self.shape(&shown)
                }
                None => self.shape(&inlays.within(&text)),
            };

            let folded = map.visible_folds().binary_search_by_key(&row, |fold| fold.0).is_ok() && !goes_on;
            if !shown.continuation {
                let number = self.shape(&(row + 1).to_string());
                let number_left = area.x + gutter - FOLD - FOLD_PAD - NUMBER_PAD - number.width / self.scale;
                let number_color = if current { c().text } else { c().text_faint };
                canvas.line_glyphs(number_left, baseline, &number, number_color);
                let closed = map.visible_folds().binary_search_by_key(&row, |fold| fold.0).is_ok();
                let open = folds.pointed > 0.0 && folds.headers.binary_search(&row).is_ok();
                let turning = folds.turn.filter(|turn| turn.0 == row).map(|turn| turn.1);
                if closed || open || turning.is_some() {
                    // In the empty column between the number and the text.
                    let (x, y) = (area.x + gutter - FOLD_PAD - FOLD * 0.5, top + self.line_height * 0.5);
                    let arrow = Rect::new(x - 8.0, y - 8.0, 16.0, 16.0);
                    let shown = turning.unwrap_or(if closed { 0.0 } else { 1.0 });
                    let color = c().text_muted.mix(c().text_dim, shown);
                    let there = if closed || turning.is_some() { 1.0 } else { folds.pointed };
                    disclosure(canvas, arrow, 14.0, color.fade(there), shown);
                }
            }

            let marked = self.changes.as_ref().and_then(|(all, path)| all.get(path));
            let change = marked.and_then(|lines| lines.get(&(row + 1)).copied());
            // A conflict's bar replaces the change bar: Git sees its lines as
            // plain additions.
            if conflict.is_some() {
                canvas.fill(Rect::new(area.x + gutter - CHANGE_BAR, top, CHANGE_BAR, self.line_height), c().warning);
            } else if let Some(change) = change {
                let colors = c().diff;
                let color = match change {
                    LineChange::Added => colors.add_mark,
                    LineChange::Modified => colors.mod_mark,
                    LineChange::Deleted => colors.del_mark,
                };
                // Neighbouring lines of one kind make one bar, short of its
                // ends; it widens towards the text, clear of the fold arrows.
                let same = |line: usize| marked.and_then(|lines| lines.get(&line).copied()) == Some(change);
                let above = if shown.continuation || same(row) { 0.0 } else { 2.0 };
                let below = if goes_on || same(row + 2) { 0.0 } else { 2.0 };
                let wide = CHANGE_BAR * (1.0 + self.lit_changes.get(&row).copied().unwrap_or(0.0));
                canvas.fill(Rect::new(area.x + gutter - CHANGE_BAR, top + above, wide, self.line_height - above - below), color);
            }
            let said = self.blame.as_ref().filter(|blame| blame.0 == row && !goes_on && composed.is_none());
            let said = said.map(|blame| blame.1.clone());
            let said = said.map(|label| self.shape(&label));

            let extra = composed.map_or(0, |c| c.text.len());
            let colors = runs(&line, spans, &range, column, extra, &inlays);
            let hinted = inlays.boxes(&line);
            let scale = self.scale;
            let guides = spacing.filter(|_| !shown.continuation).map_or_else(Vec::new, |spacing| spacing.columns(buffer, row));
            let (whitespace, cell) = (self.whitespace, self.column);
            let origin = origin + start;
            canvas.clip(text_area, |canvas| {
                if composed.is_none() {
                    for &level in guides.iter() {
                        let own = active.as_ref().is_some_and(|(column, rows)| *column == level && rows.contains(&row));
                        let color = if own { c().text_ghost } else { c().border };
                        canvas.fill(Rect::new(origin + level as f32 * cell, top, 1.0, self.line_height), color);
                    }
                    for at in brackets.iter().flat_map(|&(open, close)| [open, close]) {
                        if at >= range.start && at < range.end {
                            let from = line.x_of(inlays.after(at - range.start)) / scale;
                            let to = line.x_of(inlays.after(at - range.start) + 1) / scale;
                            let r = Rect::new(origin + from, top + 1.0, to - from, self.line_height - 2.0);
                            canvas.outline(r, 2.0, 1.0, c().active_tab, c().text_faint);
                        }
                    }
                    let first = marks.partition_point(|mark| mark.end <= range.start);
                    for mark in marks[first..].iter().take_while(|mark| mark.start < range.end) {
                        let from = line.x_of(inlays.after(mark.start.saturating_sub(range.start))) / scale;
                        let to = line.x_of(inlays.before(mark.end.min(range.end) - range.start)) / scale;
                        canvas.fill(Rect::new(origin + from, top, to - from, self.line_height), c().highlight());
                    }
                    for selected in selections.iter().filter_map(|s| s.range()) {
                        if selected.start <= range.end && selected.end > range.start {
                            let from = line.x_of(inlays.after(selected.start.saturating_sub(range.start))) / scale;
                            let mut to = line.x_of(inlays.before(selected.end.min(range.end) - range.start)) / scale;
                            // The line break is selected too.
                            if selected.end > range.end && !goes_on && ends {
                                to += self.column * 0.5;
                            }
                            canvas.fill(Rect::new(origin + from, top, to - from, self.line_height), c().selection);
                        }
                    }
                }
                canvas.line_colored(origin, baseline, &line, |x| {
                    match hinted.iter().any(|(a, b)| *a <= x && x < *b) {
                        true => c().text_faint,
                        false => color_at(&colors, x),
                    }
                });
                if folded && ends {
                    let x = origin + line.width / scale + 6.0;
                    let chip = Rect::new(x, top + 2.0, 20.0, self.line_height - 4.0);
                    canvas.outline(chip, 3.0, 1.0, c().surface, c().border);
                    let middle = chip.y + chip.h * 0.5;
                    for dot in [-5.0, 0.0, 5.0] {
                        canvas.circle(x + 10.0 + dot, middle, 1.2, c().text_muted);
                    }
                }
                if whitespace && composed.is_none() {
                    let middle = top + self.line_height * 0.5;
                    for (at, blank) in text.match_indices([' ', '\t']) {
                        let from = origin + line.x_of(inlays.after(at)) / scale;
                        let to = origin + line.x_of(inlays.after(at) + 1) / scale;
                        if blank == " " {
                            canvas.fill(Rect::new((from + to) * 0.5 - 0.75, middle - 0.75, 1.5, 1.5), c().text_faint);
                        } else {
                            canvas.fill(Rect::new(from + 1.0, middle, (to - from - 3.0).max(2.0), 1.0), c().text_faint);
                        }
                    }
                }
                if composed.is_none() {
                    for (found, color) in underlines {
                        if found.start > range.end || found.end < range.start {
                            continue;
                        }
                        let from = line.x_of(inlays.after(found.start.max(range.start) - range.start)) / scale;
                        let to = line.x_of(inlays.before(found.end.min(range.end) - range.start)) / scale;
                        // A short range still shows a wave.
                        squiggle(canvas, origin + from, (to - from).max(SQUIGGLE_STEP * 2.0), baseline + 4.5, *color);
                    }
                }
                if let Some(said) = &said {
                    let end = line.x_of(inlays.after(text.len())) / scale;
                    canvas.line_glyphs(origin + end + cell * 3.0, baseline, said, c().text_ghost);
                }
                if let Some(found) = self.link.as_ref().filter(|_| composed.is_none()) {
                    if found.start < range.end && found.end > range.start {
                        let from = line.x_of(inlays.after(found.start.max(range.start) - range.start)) / scale;
                        let to = line.x_of(inlays.before(found.end.min(range.end) - range.start)) / scale;
                        canvas.fill(Rect::new(origin + from, baseline + 3.0, to - from, 1.0), c().accent);
                    }
                }
                if !focused {
                    return;
                }
                // Where one row ends and the next begins, the caret is on one of them.
                let holds = |selection: &Selection| {
                    let cursor = selection.cursor;
                    cursor >= range.start
                        && cursor <= range.end
                        && map.caret_row(buffer, cursor, selection.wrap_affinity) == at_row
                };
                if let Some(composed) = composed {
                    let typed: usize =
                        composed.text.chars().take(composed.caret).map(char::len_utf8).sum();
                    let from = line.x_of(column) / scale;
                    let to = line.x_of(column + composed.text.len()) / scale;
                    canvas.fill(Rect::new(origin + from, baseline + 3.0, to - from, 1.0), c().text);
                    let x = origin + line.x_of(column + typed) / scale;
                    let caret = Rect::new(x - 0.5, top + 1.0, 2.0, self.line_height - 2.0);
                    canvas.fill(caret, c().text_bright);
                    canvas.text_input(caret);
                    return;
                }
                for (index, selection) in selections.iter().enumerate() {
                    let cursor = selection.cursor;
                    if !holds(selection) {
                        continue;
                    }
                    let mut at = cursor - range.start;
                    // A block sits on a character: after a selection made forwards, on
                    // the last one it took.
                    let forwards = selection.anchor.is_some_and(|anchor| anchor < cursor);
                    if self.shape == CaretShape::Block && forwards {
                        at = text[..at].char_indices().next_back().map_or(0, |(i, _)| i);
                    }
                    let x = origin + line.x_of(inlays.before(at)) / scale;
                    // The character's width, or a column past the end of the line.
                    let wide = text[at..].chars().next().map_or(self.column, |c| {
                        (line.x_of(inlays.before(at) + c.len_utf8()) / scale - line.x_of(inlays.before(at)) / scale).max(2.0)
                    });
                    let caret = match self.shape {
                        CaretShape::Line => Rect::new(x - 0.5, top + 1.0, 2.0, self.line_height - 2.0),
                        CaretShape::Block => Rect::new(x, top + 1.0, wide, self.line_height - 2.0),
                        CaretShape::Underline => Rect::new(x, top + self.line_height - 3.0, wide, 2.0),
                    };
                    carets.push((index, caret));
                    if index == 0 {
                        canvas.text_input(caret);
                    }
                }
            });
        }
        if focused {
            self.draw_carets(canvas, buffer, view, text_area, pane, &carets);
        }
    }

    /// Paints the carets as they show at this moment; the first one leads.
    fn draw_carets(&mut self, canvas: &mut Canvas<'_>, buffer: &TextBuffer, view: View, text_area: Rect, pane: PaneId, carets: &[(usize, Rect)]) {
        // A block covers its character, which has to stay readable.
        let color = if self.shape == CaretShape::Block { c().text_bright.fade(0.45) } else { c().text_bright };
        let Some(&(_, lead)) = carets.iter().find(|(index, _)| *index == 0) else {
            // Out of sight: nothing is left to glide from when it is back.
            self.caret.lose();
            canvas.clip(text_area, |canvas| carets.iter().for_each(|&(_, caret)| canvas.fill(caret, color)));
            return;
        };
        // Where it is in the text, which scrolling does not change.
        let (left, top) = (view.area.x - view.scroll.0, view.area.y - view.scroll.1);
        let within = Within { pane, text: buffer.snapshot_identity(), version: buffer.version() };
        let shown = self.caret.place(canvas, within, Rect::new(lead.x - left, lead.y - top, lead.w, lead.h));
        canvas.clip(text_area, |canvas| {
            // The others blink with the first and stay where they are.
            for &(index, caret) in carets {
                if index != 0 && shown.visible() {
                    canvas.fill(caret, color);
                }
            }
            shown.paint(canvas, left, top, color);
        });
    }
}

/// The coloured stretches of a line, in the shaped line's pixels, sorted.
/// `extra` bytes were inserted at `at` and are plain.
fn runs(line: &Line, spans: &[TokenSpan], range: &Range<usize>, at: usize, extra: usize, inlays: &Inlays) -> Vec<(f32, f32, Color)> {
    let first = spans.partition_point(|span| span.range.end <= range.start);
    let shown = |offset: usize, end: bool| {
        let column = offset.clamp(range.start, range.end) - range.start;
        let past = if end { column > at } else { column >= at };
        let column = if past { column + extra } else { column };
        line.x_of(if end { inlays.before(column) } else { inlays.after(column) })
    };
    let mut out: Vec<_> = spans[first..]
        .iter()
        .take_while(|span| span.range.start < range.end)
        .filter(|span| span.class.is_some())
        .map(|span| {
            let (a, b) = (shown(span.range.start, false), shown(span.range.end, true));
            (a.min(b), a.max(b), syntax(span.class))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn color_at(runs: &[(f32, f32, Color)], x: f32) -> Color {
    let after = runs.partition_point(|run| run.0 <= x);
    // The innermost of the runs holding `x` started last.
    runs[..after].iter().rev().take(8).find(|run| x < run.1).map_or(c().text, |run| run.2)
}

/// Half the period of the wavy underline of a problem.
const SQUIGGLE_STEP: f32 = 2.0;

/// A wavy underline: a straight one reads as a link or a caret.
fn squiggle(canvas: &mut Canvas<'_>, left: f32, width: f32, low: f32, color: Color) {
    let (mut x, mut y) = (left, low);
    let mut up = true;
    while x < left + width {
        let next = (x + SQUIGGLE_STEP).min(left + width);
        let to = if up { low - 2.5 } else { low };
        canvas.line(x, y, next, to, 1.0, color);
        (x, y, up) = (next, to, !up);
    }
}

/// The hints shown inside one row: where each stands, from the row's start,
/// and its text.
#[derive(Default)]
struct Inlays(Vec<(usize, String)>);

impl Inlays {
    /// The row as it is shown.
    fn within(&self, text: &str) -> String {
        let mut shown = text.to_owned();
        for (at, hint) in self.0.iter().rev() {
            if text.is_char_boundary(*at) {
                shown.insert_str(*at, hint);
            }
        }
        shown
    }

    /// Where a place of the text is shown, ahead of a hint standing there.
    fn before(&self, at: usize) -> usize {
        at + self.0.iter().take_while(|hint| hint.0 < at).map(|hint| hint.1.len()).sum::<usize>()
    }

    /// Where the character at a place of the text is shown, past its hint.
    fn after(&self, at: usize) -> usize {
        at + self.0.iter().take_while(|hint| hint.0 <= at).map(|hint| hint.1.len()).sum::<usize>()
    }

    /// The place in the text of a place in the shown row.
    fn source(&self, shown: usize) -> usize {
        let mut added = 0;
        for (at, hint) in &self.0 {
            let from = at + added;
            if shown <= from {
                break;
            }
            if shown < from + hint.len() {
                return *at;
            }
            added += hint.len();
        }
        shown - added
    }

    /// The stretches of the shaped row the hints take.
    fn boxes(&self, line: &Line) -> Vec<(f32, f32)> {
        let mut added = 0;
        self.0
            .iter()
            .map(|(at, hint)| {
                let from = at + added;
                added += hint.len();
                (line.x_of(from), line.x_of(from + hint.len()))
            })
            .collect()
    }
}
