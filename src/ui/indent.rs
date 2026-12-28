//! Where the indent guides of the text stand, and which one is of the block
//! the caret is in.

use std::ops::RangeInclusive;

use loog_editor_core::text::TextBuffer;

/// How far a blank line looks for the text it sits between.
const NEIGHBOR_LINES: usize = 64;
/// How far the block the caret is in is followed each way.
const BLOCK_LINES: usize = 500;

/// A level is a tab, or this many spaces.
#[derive(Clone, Copy)]
pub(crate) struct Spacing {
    pub(crate) tab: usize,
    pub(crate) spaces: usize,
}

impl Spacing {
    /// The columns each level of `blanks` starts and ends at. A tab is one
    /// level, however many columns it spans.
    fn units(self, blanks: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
        let (mut at, mut column) = (0, 0);
        std::iter::from_fn(move || {
            let rest = &blanks.as_bytes()[at..];
            let start = column;
            if *rest.first()? == b'\t' {
                at += 1;
                column += self.tab - column % self.tab;
            } else {
                let spaces = rest.iter().take(self.spaces).take_while(|&&b| b == b' ').count();
                at += spaces;
                column += spaces;
            }
            Some((start, column))
        })
    }

    /// The columns of the guides on `line`. A blank line has those the nearest
    /// lines of text above and below it share.
    pub(crate) fn columns(self, buffer: &TextBuffer, line: usize) -> Vec<usize> {
        let of = |blanks: &str| self.units(blanks).map(|unit| unit.0).collect::<Vec<_>>();
        if let Some(blanks) = blanks(buffer, line) {
            return of(&blanks);
        }
        let above = (0..line).rev().take(NEIGHBOR_LINES).find_map(|line| blanks(buffer, line));
        let below = (line + 1..buffer.line_count()).take(NEIGHBOR_LINES).find_map(|line| blanks(buffer, line));
        let Some((above, below)) = above.zip(below) else { return Vec::new() };
        let below = of(&below);
        let mut columns = of(&above);
        columns.retain(|column| below.contains(column));
        columns
    }

    /// The guide of the block the caret's line is in, or opens: its column and
    /// the lines it runs beside.
    pub(crate) fn active(self, buffer: &TextBuffer, caret: usize) -> Option<(usize, RangeInclusive<usize>)> {
        let opened = blanks(buffer, caret).and_then(|own| {
            let width = self.units(&own).last().map_or(0, |unit| unit.1);
            let next = (caret + 1..buffer.line_count()).take(NEIGHBOR_LINES).find_map(|line| blanks(buffer, line))?;
            // A line that opens a block has the first guide inside it.
            let column = self.units(&next).find(|unit| unit.0 >= width).map(|unit| unit.0);
            column
        });
        let column = opened.or_else(|| self.columns(buffer, caret).last().copied())?;
        let carries = |line| self.columns(buffer, line).contains(&column);
        let first = if carries(caret) { caret } else { caret + 1 };
        if first >= buffer.line_count() || !carries(first) {
            return None;
        }
        let (mut start, mut end) = (first, first);
        while start > 0 && first - start < BLOCK_LINES && carries(start - 1) {
            start -= 1;
        }
        while end + 1 < buffer.line_count() && end - first < BLOCK_LINES && carries(end + 1) {
            end += 1;
        }
        Some((column, start..=end))
    }
}

/// What `line` starts with before its text; `None` for a blank line.
fn blanks(buffer: &TextBuffer, line: usize) -> Option<String> {
    let text = buffer.line_text(line);
    let end = text.bytes().take(4096).take_while(|b| matches!(b, b' ' | b'\t')).count();
    let blank = text.as_bytes().get(end).is_none_or(|&b| b == b'\n' || b == b'\r');
    (!blank).then(|| text[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_join_over_blank_lines_and_follow_the_caret() {
        let buffer = TextBuffer::new("fn a() {\n    if b {\n\n        c();\n    }\n}\n");
        let spacing = Spacing { tab: 4, spaces: 4 };
        assert_eq!(spacing.columns(&buffer, 3), [0, 4]);
        assert_eq!(spacing.columns(&buffer, 2), [0]);
        assert_eq!(spacing.columns(&buffer, 0), [] as [usize; 0]);
        // On the line opening a block, and inside it.
        assert_eq!(spacing.active(&buffer, 0), Some((0, 1..=4)));
        assert_eq!(spacing.active(&buffer, 3), Some((4, 3..=3)));
    }
}
