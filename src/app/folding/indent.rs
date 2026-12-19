//! Folds read from the indentation of a text, for the documents no syntax tree or server
//! folds: a line whose next line with text is indented deeper opens a block that goes on
//! while the lines are indented deeper than it.
use std::ops::Range;

/// A text of more bytes than this is not scanned.
pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
/// A text of more lines than this is not scanned.
pub(super) const MAX_LINES: usize = 200_000;
/// How many lines go by between two looks at whether the work was cancelled.
const CANCEL_EVERY: usize = 4096;

/// A line that may still turn out to open a block.
struct Open {
    /// Where the line starts.
    start: usize,
    /// How wide its indentation is, in columns.
    width: usize,
    /// Whether a deeper line followed it.
    has_body: bool,
}

/// The blocks the indentation of `text` makes, as the whole lines from a header through the
/// last line of its block, sorted by start and nested, never crossing. `tab_width` is how many
/// columns a tab advances to. `None` when `cancelled` said so.
///
/// A blank line belongs to the block around it, but a block never ends in one. A line that
/// only closes brackets and is indented as the header ends the block it closes, so a folded
/// `{ … }` hides its closing brace as a folded syntax node does.
pub(super) fn ranges(
    text: &str,
    tab_width: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<Vec<Range<usize>>> {
    let tab_width = tab_width.max(1);
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    // Where the last line with text ended, line break included.
    let mut text_end = 0;
    let mut at = 0;
    let mut lines = 0usize;
    while at < bytes.len() {
        lines += 1;
        if lines.is_multiple_of(CANCEL_EVERY) && cancelled() {
            return None;
        }
        let line_end = text[at..].find('\n').map_or(bytes.len(), |i| at + i + 1);
        let mut column = 0;
        let mut body = at;
        while let Some(&byte) = bytes.get(body) {
            match byte {
                b' ' => column += 1,
                b'\t' => column += tab_width - column % tab_width,
                _ => break,
            }
            body += 1;
        }
        let blank = matches!(bytes.get(body), None | Some(b'\n' | b'\r'));
        if blank {
            at = line_end;
            continue;
        }
        let closing = closes_only(&bytes[body..line_end]);
        // The blocks that are deeper than this line end before it.
        while let Some(top) = open.pop_if(|top| top.width > column) {
            if top.has_body {
                found.push(top.start..text_end);
            }
        }
        // One that is as deep ends before it too, unless the line only closes it: the
        // closing line is then the last line of the block, and no block of its own.
        let mut consumed = false;
        if let Some(top) = open.pop_if(|top| top.width == column) {
            if top.has_body {
                found.push(top.start..if closing { line_end } else { text_end });
            }
            consumed = closing;
        }
        // What is left is shallower than this line, which is inside it.
        if let Some(top) = open.last_mut() {
            top.has_body = true;
        }
        if !consumed {
            open.push(Open {
                start: at,
                width: column,
                has_body: false,
            });
        }
        text_end = line_end;
        at = line_end;
    }
    for top in open.drain(..) {
        if top.has_body {
            found.push(top.start..text_end);
        }
    }
    found.sort_unstable_by_key(|range| range.start);
    Some(found)
}

/// Whether the rest of a line, from its first byte that is not blank, is only closing
/// brackets with the separators that follow them.
fn closes_only(rest: &[u8]) -> bool {
    // Only a short line can be one; a long one is code.
    let rest = rest.strip_suffix(b"\n").unwrap_or(rest);
    let rest = rest.strip_suffix(b"\r").unwrap_or(rest);
    let rest = rest.trim_ascii_end();
    rest.len() <= 8
        && rest.iter().any(|byte| b")]}".contains(byte))
        && rest.iter().all(|byte| b")]};,".contains(byte))
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)] // the tests expect one range, not a list of indices
mod tests {
    use super::*;

    fn lines_of(text: &str, found: &[Range<usize>]) -> Vec<(usize, usize)> {
        let line = |offset: usize| text[..offset].matches('\n').count();
        found
            .iter()
            .map(|range| (line(range.start), line(range.end - 1)))
            .collect()
    }

    fn blocks(text: &str) -> Vec<(usize, usize)> {
        let found = ranges(text, 4, &|| false).unwrap();
        lines_of(text, &found)
    }

    #[test]
    fn a_deeper_line_opens_a_block_until_the_indentation_returns() {
        let text = "def a():\n    if x:\n        one()\n\n        two()\n    y()\nz()\n";
        assert_eq!(blocks(text), [(0, 5), (1, 4)]);
    }

    #[test]
    fn a_block_never_ends_in_blank_lines_and_a_line_alone_is_no_block() {
        let text = "a:\n  b\n\n\nc\nd\n";
        assert_eq!(blocks(text), [(0, 1)]);
        assert_eq!(blocks("a\nb\nc\n"), []);
        assert_eq!(blocks(""), []);
        assert_eq!(blocks("\n\n  \n"), []);
    }

    #[test]
    fn closing_brackets_end_the_block_they_close_but_an_else_does_not() {
        let text = "if x {\n    a\n} else {\n    b\n}\nz\n";
        assert_eq!(blocks(text), [(0, 1), (2, 4)]);
        let nested = "f(\n    g(\n        1,\n    ),\n)\n";
        assert_eq!(blocks(nested), [(0, 4), (1, 3)]);
        let ends = "x = [\n    1,\n    2,\n]";
        assert_eq!(blocks(ends), [(0, 3)]);
    }

    #[test]
    fn tabs_advance_to_the_next_tab_stop_and_may_mix_with_spaces() {
        let text = "a\n\tb\n    c\n  \td\ne\n";
        // `\tb` and `    c` are as deep as each other, `  \td` is as deep too (column 4).
        assert_eq!(blocks(text), [(0, 3)]);
        let deeper = "a\n\tb\n\t\tc\n";
        assert_eq!(blocks(deeper), [(0, 2), (1, 2)]);
    }

    #[test]
    fn a_text_without_a_final_break_and_with_crlf_is_read_the_same() {
        let text = "a:\r\n  b\r\n  c";
        let found = ranges(text, 4, &|| false).unwrap();
        assert_eq!(found, [0..text.len()]);
        assert_eq!(blocks("a:\n  b"), [(0, 1)]);
    }

    #[test]
    fn the_blocks_are_sorted_nested_and_end_on_whole_lines() {
        let text = "a:\n  b:\n    c\n  d:\n    e\nf:\n  g\n";
        let found = ranges(text, 4, &|| false).unwrap();
        assert!(found.windows(2).all(|pair| pair[0].start < pair[1].start));
        for range in &found {
            assert!(range.start == 0 || text.as_bytes()[range.start - 1] == b'\n');
            assert!(text.as_bytes()[range.end - 1] == b'\n');
        }
        assert_eq!(lines_of(text, &found), [(0, 4), (1, 2), (3, 4), (5, 6)]);
    }

    #[test]
    fn cancelling_stops_the_scan() {
        let text = "a\n".repeat(CANCEL_EVERY * 2);
        assert!(ranges(&text, 4, &|| true).is_none());
    }
}
