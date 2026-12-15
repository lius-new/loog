//! Source offsets and displayed rows share one mapping for wrap and folds.
use super::{Assoc, TextBuffer};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayRow {
    pub line: usize,
    pub range: Range<usize>,
    /// Source display column at the start, for tabs on wrapped rows.
    pub column: usize,
    pub continuation: bool,
}

#[derive(Clone, Debug)]
pub struct DisplayMap {
    /// None is a zero-allocation linear fallback, including large documents.
    rows: Option<Vec<DisplayRow>>,
    count: usize,
    wrapped: bool,
    folded: bool,
    visible_folds: Vec<(usize, usize)>,
    /// Without wrapping, folds are the only thing that moves a row away from its
    /// source line, so they are kept as a short sorted list instead of one entry
    /// per row. That makes the map independent of the size of the document.
    skips: Vec<Skip>,
}
/// One collapsed fold of an unwrapped map.
#[derive(Clone, Copy, Debug)]
struct Skip {
    /// The line that stays visible and carries the fold.
    line: usize,
    /// How many lines below it are hidden.
    hidden: usize,
    /// How many lines are hidden by the folds before this one.
    before: usize,
}
impl Skip {
    fn row(&self) -> usize {
        self.line - self.before
    }
}
/// Wrapping needs one entry per displayed row, so it is only done for documents
/// up to this size; folds have no such bound.
const MAX_BYTES: usize = 1024 * 1024;
const MAX_ROWS: usize = 100_000;
/// Cells Unicode gives a wide character.
const WIDE_CELLS: f32 = 2.0;
/// The end of the row that starts at `text.start` in column `column` and holds
/// `budget` cells, where each wide grapheme costs `wide_cells` cells.
fn fit_row(
    buffer: &TextBuffer,
    text: Range<usize>,
    column: usize,
    budget: f32,
    wide_cells: f32,
) -> usize {
    let tab = buffer.options().tab_width;
    let (mut x, mut used, mut end) = (column, 0.0_f32, text.start);
    let slice = buffer.slice(text.clone());
    for (at, grapheme) in slice.grapheme_indices(true) {
        let width = super::lines::grapheme_width_with_tab_width(grapheme, x, tab);
        let cost = if width == 2 && grapheme != "\t" {
            wide_cells
        } else {
            width as f32
        };
        if used + cost > budget + 1e-3 {
            break;
        }
        used += cost;
        x += width;
        end = text.start + at + grapheme.len();
    }
    end
}
impl DisplayMap {
    /// The single display-row movement rule used by ordinary and Vim input.
    pub fn navigate(
        &self,
        buffer: &TextBuffer,
        state: super::Selection,
        movement: crate::normal::Movement,
        extend: bool,
    ) -> super::Selection {
        use crate::normal::Movement;

        let row = self.caret_row(buffer, state.cursor, state.wrap_affinity);
        let source = self.row(buffer, row);
        if state.range().is_none() {
            let flip = match movement {
                Movement::Left
                    if state.wrap_affinity == Assoc::After
                        && source.continuation
                        && state.cursor == source.range.start =>
                {
                    Some(Assoc::Before)
                }
                Movement::Right if state.wrap_affinity == Assoc::Before => Some(Assoc::After),
                _ => None,
            };
            if let Some(affinity) = flip {
                return crate::text::Selection {
                    wrap_affinity: affinity,
                    ..state
                };
            }
        }
        let vertical = match movement {
            Movement::Up => Some(row.saturating_sub(1)),
            Movement::Down => Some((row + 1).min(self.len() - 1)),
            Movement::PageUp(n) => Some(row.saturating_sub(n)),
            Movement::PageDown(n) => Some((row + n).min(self.len() - 1)),
            _ => None,
        };
        let mut after = if let Some(target) = vertical {
            let column = state.preferred_column.unwrap_or_else(|| {
                buffer
                    .display_column(state.cursor)
                    .saturating_sub(source.column)
            });
            let at = self.offset_at(buffer, target, column);
            crate::text::Selection {
                cursor: at,
                anchor: extend.then(|| state.anchor.unwrap_or(state.cursor)),
                wrap_affinity: self.affinity_at(buffer, target, at),
                preferred_column: Some(column),
            }
        } else if matches!(movement, Movement::Home | Movement::End) {
            let at = if movement == Movement::Home {
                source.range.start
            } else {
                source.range.end
            };
            crate::text::Selection {
                cursor: at,
                anchor: extend.then(|| state.anchor.unwrap_or(state.cursor)),
                wrap_affinity: self.affinity_at(buffer, row, at),
                preferred_column: None,
            }
        } else {
            crate::normal::navigated(buffer, state, movement, extend)
        };
        if matches!(movement, Movement::Left | Movement::Right) {
            after.wrap_affinity = if movement == Movement::Right {
                Assoc::Before
            } else {
                Assoc::After
            };
        }
        after
    }
    /// Logical Vim j/k steps skip folds while retaining source-line columns.
    pub fn adjacent_line(
        &self,
        buffer: &TextBuffer,
        cursor: usize,
        down: bool,
        count: usize,
    ) -> usize {
        let line = buffer.line_of(cursor);
        let last = buffer.line_count() - 1;
        if !self.folded {
            return if down {
                line.saturating_add(count).min(last)
            } else {
                line.saturating_sub(count)
            };
        }
        let mut row = self.row_of(buffer, buffer.line_start(line));
        for _ in 0..count.min(buffer.line_count()) {
            let current = self.source_line(row);
            if down {
                while row + 1 < self.len() && self.source_line(row + 1) == current {
                    row += 1;
                }
                if row + 1 == self.len() {
                    break;
                }
                row += 1;
            } else {
                while row > 0 && self.source_line(row - 1) == current {
                    row -= 1;
                }
                if row == 0 {
                    break;
                }
                row -= 1;
            }
        }
        self.source_line(row)
    }
    pub fn new(buffer: &TextBuffer, columns: Option<usize>, folds: &[Range<usize>]) -> Self {
        Self::with_wide_cells(buffer, columns, WIDE_CELLS, folds)
    }
    /// Like [`new`](Self::new), for a font whose wide characters (CJK, full-width
    /// punctuation, emoji) are drawn `wide_cells` cells wide instead of the 2
    /// that Unicode assigns. Rows then fill the line as drawn rather than as
    /// counted; the columns used for movement and tab stops are unchanged.
    pub fn with_wide_cells(
        buffer: &TextBuffer,
        columns: Option<usize>,
        wide_cells: f32,
        folds: &[Range<usize>],
    ) -> Self {
        let exact = !wide_cells.is_finite() || (wide_cells - WIDE_CELLS).abs() < 1e-3;
        let linear = || Self {
            rows: None,
            count: buffer.line_count(),
            wrapped: false,
            folded: false,
            visible_folds: Vec::new(),
            skips: Vec::new(),
        };
        if columns.is_none() && folds.is_empty() {
            return linear();
        }
        let mut folds = folds
            .iter()
            .filter(|r| r.start < r.end && r.end <= buffer.len())
            .cloned()
            .collect::<Vec<_>>();
        folds.sort_by_key(|r| r.start);
        let mut hidden = std::collections::BTreeMap::<usize, usize>::new();
        for fold in &folds {
            let first = buffer.line_of(fold.start);
            let last = buffer.line_of(fold.end.saturating_sub(1));
            hidden
                .entry(first)
                .and_modify(|end| *end = (*end).max(last))
                .or_insert(last);
        }
        let wrap = columns
            .filter(|_| buffer.len() <= MAX_BYTES && buffer.line_count() <= MAX_ROWS)
            .map(|c| c.max(4));
        let Some(columns) = wrap else {
            // Too large to wrap, or not wrapping: only the folds change the rows.
            return if folds.is_empty() {
                linear()
            } else {
                Self::sparse(buffer, &hidden)
            };
        };
        let mut rows = Vec::new();
        let mut visible_folds = Vec::new();
        let mut line = 0;
        while line < buffer.line_count() {
            let range = buffer.line_range(line);
            let mut at = range.start;
            let mut column = 0;
            loop {
                let candidate = if exact {
                    buffer.offset_at_display_column(line, column + columns)
                } else {
                    fit_row(buffer, at..range.end, column, columns as f32, wide_cells)
                }
                .min(range.end);
                let end = if candidate <= at && at < range.end {
                    buffer.next_grapheme(at).min(range.end)
                } else {
                    candidate
                };
                rows.push(DisplayRow {
                    line,
                    range: at..end,
                    column,
                    continuation: at != range.start,
                });
                if rows.len() > MAX_ROWS {
                    return if folds.is_empty() {
                        linear()
                    } else {
                        Self::sparse(buffer, &hidden)
                    };
                }
                if end >= range.end {
                    break;
                }
                at = end;
                column = buffer.display_column(at);
            }
            let folded = hidden.get(&line).copied();
            if let Some(end) = folded.filter(|&end| end > line) {
                visible_folds.push((line, end - line));
            }
            line = folded.map_or(line + 1, |end| end.max(line) + 1);
        }
        Self {
            count: rows.len(),
            rows: Some(rows),
            wrapped: true,
            folded: !folds.is_empty(),
            visible_folds,
            skips: Vec::new(),
        }
    }
    /// An unwrapped map of `hidden` folds (first line to last line), however large
    /// the document. A fold that starts inside another one is not shown.
    fn sparse(buffer: &TextBuffer, hidden: &std::collections::BTreeMap<usize, usize>) -> Self {
        let mut skips: Vec<Skip> = Vec::new();
        let mut total = 0;
        let mut covered = None;
        for (&first, &last) in hidden {
            if last <= first || covered.is_some_and(|end| first <= end) {
                continue;
            }
            skips.push(Skip {
                line: first,
                hidden: last - first,
                before: total,
            });
            total += last - first;
            covered = Some(last);
        }
        Self {
            rows: None,
            count: buffer.line_count().saturating_sub(total).max(1),
            wrapped: false,
            folded: !hidden.is_empty(),
            visible_folds: skips.iter().map(|s| (s.line, s.hidden)).collect(),
            skips,
        }
    }
    /// The source line a displayed row of an unwrapped map shows.
    fn line_of_row(&self, row: usize) -> usize {
        let before = self.skips.partition_point(|s| s.row() < row);
        let hidden = before
            .checked_sub(1)
            .map_or(0, |i| self.skips[i].before + self.skips[i].hidden);
        row + hidden
    }
    /// The displayed row of a source line of an unwrapped map; a hidden line
    /// belongs to the row of the line that carries its fold.
    fn row_of_line(&self, line: usize) -> usize {
        let before = self.skips.partition_point(|s| s.line < line);
        match before.checked_sub(1).map(|i| self.skips[i]) {
            Some(skip) if line <= skip.line + skip.hidden => skip.row(),
            Some(skip) => line - skip.before - skip.hidden,
            None => line,
        }
    }
    pub fn caret_row(&self, buffer: &TextBuffer, offset: usize, affinity: Assoc) -> usize {
        let row = self.row_of(buffer, offset);
        if row > 0 && affinity == Assoc::Before {
            let current = self.row(buffer, row);
            if current.continuation && current.range.start == offset {
                return row - 1;
            }
        }
        row
    }
    pub fn affinity_at(&self, buffer: &TextBuffer, row: usize, offset: usize) -> Assoc {
        if row + 1 < self.len() {
            let next = self.row(buffer, row + 1);
            if next.continuation && next.range.start == offset {
                return Assoc::Before;
            }
        }
        Assoc::After
    }
    pub fn source_line(&self, row: usize) -> usize {
        let row = row.min(self.count.saturating_sub(1));
        self.rows
            .as_ref()
            .map_or_else(|| self.line_of_row(row), |rows| rows[row].line)
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn folded(&self) -> bool {
        self.folded
    }
    pub fn wrapped(&self) -> bool {
        self.wrapped
    }
    /// Each displayed fold's starting line and the number of lines it hides.
    pub fn visible_folds(&self) -> &[(usize, usize)] {
        &self.visible_folds
    }
    pub fn row(&self, buffer: &TextBuffer, row: usize) -> DisplayRow {
        let row = row.min(self.count.saturating_sub(1));
        self.rows
            .as_ref()
            .map(|rows| rows[row].clone())
            .unwrap_or_else(|| {
                let line = self.line_of_row(row);
                DisplayRow {
                    line,
                    range: buffer.line_range(line),
                    column: 0,
                    continuation: false,
                }
            })
    }
    pub fn row_of(&self, buffer: &TextBuffer, offset: usize) -> usize {
        self.rows
            .as_ref()
            .map(|rows| {
                rows.partition_point(|r| r.range.start <= offset)
                    .saturating_sub(1)
            })
            .unwrap_or_else(|| self.row_of_line(buffer.line_of(offset)))
    }
    pub fn hidden(&self, buffer: &TextBuffer, offset: usize) -> bool {
        self.row(buffer, self.row_of(buffer, offset)).line != buffer.line_of(offset)
    }
    pub fn offset_at(&self, buffer: &TextBuffer, row: usize, column: usize) -> usize {
        let row = self.row(buffer, row);
        buffer
            .offset_at_display_column(row.line, row.column + column)
            .clamp(row.range.start, row.range.end)
    }
    pub fn column_of(&self, buffer: &TextBuffer, offset: usize) -> usize {
        let row = self.row(buffer, self.row_of(buffer, offset));
        buffer
            .display_column(offset.min(row.range.end))
            .saturating_sub(row.column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_characters_fill_a_row_by_the_width_they_are_drawn_with() {
        let text = TextBuffer::new(&"中".repeat(10));
        let rows = |map: &DisplayMap| map.len();
        // 10 columns hold five characters at two cells each.
        assert_eq!(rows(&DisplayMap::new(&text, Some(10), &[])), 2);
        assert_eq!(
            rows(&DisplayMap::with_wide_cells(&text, Some(10), 2.0, &[])),
            2
        );
        // Drawn 1.6 cells wide, six characters fit where five were counted.
        let map = DisplayMap::with_wide_cells(&text, Some(10), 1.6, &[]);
        assert_eq!(map.row(&text, 0).range, 0..18);
        assert_eq!(map.len(), 2);
        // Drawn one cell wide, all ten characters fit one row.
        let map = DisplayMap::with_wide_cells(&text, Some(10), 1.0, &[]);
        assert_eq!(map.row(&text, 0).range, 0..30);
        assert_eq!(map.len(), 1);
        // Narrow text and tab stops count as before.
        let mixed = TextBuffer::new("ab\tcd中ef");
        let exact = DisplayMap::new(&mixed, Some(6), &[]);
        let same = DisplayMap::with_wide_cells(&mixed, Some(6), 2.0, &[]);
        assert_eq!(exact.len(), same.len());
        let ascii = TextBuffer::new(&"a".repeat(25));
        assert_eq!(
            DisplayMap::with_wide_cells(&ascii, Some(10), 1.5, &[]).len(),
            3
        );
    }
    #[test]
    fn wraps_use_graphemes_and_original_tab_stops_and_fold_mapping_is_reversible() {
        let text = TextBuffer::new("a😀😀\t中文e\u{301}\r\n{\r\n hidden\r\n}\r\nlast");
        let start = text.line_start(1);
        let end = text.line_start(4);
        let folded_range = start..end;
        let display = DisplayMap::new(&text, Some(4), std::slice::from_ref(&folded_range));
        assert!(display.wrapped());
        assert_eq!(display.visible_folds(), &[(1, 2)]);
        for row in 0..display.len() {
            let r = display.row(&text, row);
            assert!(text.is_grapheme_boundary(r.range.start));
            assert!(text.is_grapheme_boundary(r.range.end));
            assert_eq!(display.row_of(&text, r.range.start), row);
        }
        assert!(display.hidden(&text, text.line_start(2)));
        assert!(!display.hidden(&text, text.line_start(4)));
        let expanded = DisplayMap::new(&text, Some(4), &[]);
        assert!(expanded.visible_folds().is_empty());
        assert!(!expanded.hidden(&text, text.line_start(2)));
        assert!(expanded.len() > display.len());
    }
    #[test]
    fn empty_eof_long_lines_and_large_file_fallbacks_are_bounded() {
        for source in ["", "abc\n", "a😀b😀c😀", "\t\t\t\n"] {
            let text = TextBuffer::new(source);
            let map = DisplayMap::new(&text, Some(4), &[]);
            assert!(!map.is_empty());
            assert!(map.row_of(&text, text.len()) < map.len());
            for at in 0..=text.len() {
                if text.is_grapheme_boundary(at) {
                    let row = map.row_of(&text, at);
                    if !map.hidden(&text, at) {
                        let col = map.column_of(&text, at);
                        assert_eq!(map.offset_at(&text, row, col), at);
                    }
                }
            }
        }
        let text = TextBuffer::new(" ".repeat(MAX_BYTES + 1));
        let map = DisplayMap::new(&text, Some(4), &[]);
        assert_eq!(map.len(), 1);
        assert!(!map.wrapped());
    }
    fn lines(count: usize) -> TextBuffer {
        TextBuffer::new(
            (0..count)
                .map(|n| format!("line {n}\n"))
                .collect::<String>(),
        )
    }
    fn line_range(text: &TextBuffer, first: usize, last: usize) -> Range<usize> {
        text.line_start(first)..text.line_start(last + 1)
    }
    #[test]
    fn unwrapped_folds_map_rows_like_the_wrapped_map_does() {
        let text = lines(40);
        // Nested, repeated, overlapping and single-line folds, in any order.
        let folds = [
            line_range(&text, 30, 38),
            line_range(&text, 2, 9),
            line_range(&text, 4, 6),
            line_range(&text, 2, 5),
            line_range(&text, 8, 12),
            line_range(&text, 20, 20),
            line_range(&text, 14, 16),
            line_range(&text, 17, 19),
        ];
        // Lines are short, so a wide wrap column shows the same rows.
        let dense = DisplayMap::new(&text, Some(1000), &folds);
        let sparse = DisplayMap::new(&text, None, &folds);
        assert!(dense.wrapped() && !sparse.wrapped());
        assert_eq!(sparse.len(), dense.len());
        assert_eq!(sparse.folded(), dense.folded());
        assert_eq!(sparse.visible_folds(), dense.visible_folds());
        for row in 0..dense.len() {
            assert_eq!(sparse.source_line(row), dense.source_line(row), "row {row}");
            assert_eq!(sparse.row(&text, row), dense.row(&text, row), "row {row}");
        }
        for at in 0..=text.len() {
            assert_eq!(sparse.row_of(&text, at), dense.row_of(&text, at), "{at}");
            assert_eq!(sparse.hidden(&text, at), dense.hidden(&text, at), "{at}");
        }
    }
    #[test]
    fn folds_work_in_documents_far_beyond_the_wrap_limits() {
        let count = MAX_ROWS * 3;
        let text = lines(count);
        assert!(text.line_count() > MAX_ROWS);
        let first_fold = line_range(&text, 10, 19);
        let last_fold = line_range(&text, count - 100, count - 1);
        let folds = [last_fold, first_fold];
        // Wrapping is not available here, but the folds still are.
        for columns in [None, Some(80)] {
            let map = DisplayMap::new(&text, columns, &folds);
            assert!(map.folded() && !map.wrapped());
            // The text ends with a newline, so there is one more, empty, line.
            assert_eq!(map.len(), text.line_count() - 9 - 99);
            assert_eq!(map.visible_folds(), &[(10, 9), (count - 100, 99)]);
            assert_eq!(map.source_line(10), 10);
            assert_eq!(map.source_line(11), 20);
            assert_eq!(map.source_line(map.len() - 2), count - 100);
            assert_eq!(map.source_line(map.len() - 1), count);
            assert_eq!(map.row_of(&text, text.line_start(25)), 16);
            assert_eq!(
                map.row_of(&text, text.line_start(count - 50)),
                map.len() - 2
            );
            assert!(map.hidden(&text, text.line_start(15)));
            assert!(!map.hidden(&text, text.line_start(20)));
            assert_eq!(map.row(&text, 11).range, text.line_range(20));
            assert_eq!(map.adjacent_line(&text, text.line_start(10), true, 1), 20);
            assert_eq!(map.adjacent_line(&text, text.line_start(20), false, 1), 10);
        }
        assert_eq!(
            DisplayMap::new(&text, Some(80), &[]).len(),
            text.line_count()
        );
    }
}
