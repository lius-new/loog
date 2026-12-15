//! Sticky scroll: the lines that open the blocks around the top of the viewport
//! stay pinned over the code while the blocks scroll beneath.
//!
//! What encloses a line is read from the indentation, like VS Code's default: a
//! block is whatever is indented more than the line before it, so a call that
//! continues over several lines, `control` over `.on_click(...)`, shows its nesting
//! as well as functions and loops do. This module decides which headers are
//! pinned, and where, from that answer.

use loog_editor_core::identity::ViewId;
use loog_editor_core::text::{DisplayMap, TextBuffer};

use super::indent;
use crate::ui::fonts;

/// The share of the editor's height the pinned headers may cover.
const MAX_SHARE: f32 = 0.4;

/// A block of lines with the line that names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Scope {
    /// The source line to pin.
    pub line: usize,
    /// The first source line after the block.
    pub end_line: usize,
}

/// A header held over the code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Slot {
    /// The source line of the header.
    pub line: usize,
    /// Its display row when it is not pinned.
    pub row: usize,
    /// Where it sits below the top of the code: its place in the stack, or
    /// higher while the end of its block pushes it out.
    pub top: f32,
}

/// The blocks around `line`, outermost first.
fn enclosing(buffer: &TextBuffer, view: ViewId, line: usize) -> Vec<Scope> {
    indent::enclosing(buffer, view, line)
        .into_iter()
        .map(|(line, end_line)| Scope { line, end_line })
        .collect()
}

/// How many headers may be pinned in an editor `height` tall: the setting, and no
/// more than leave most of the height to the code.
pub(crate) fn limit(buffer: &TextBuffer, height: f32) -> usize {
    let room = (height * MAX_SHARE / fonts::editor().line_h).floor() as usize;
    buffer.options().sticky_scroll_max_lines.min(room).max(1)
}

/// The headers to hold at `scroll_y`, outermost first, at most `most` of them.
pub(crate) fn slots(
    view: ViewId,
    buffer: &TextBuffer,
    projection: &DisplayMap,
    scroll_y: f32,
    most: usize,
) -> Vec<Slot> {
    layout(
        scroll_y,
        fonts::editor().line_h,
        most,
        buffer,
        projection,
        &|line| enclosing(buffer, view, line),
    )
}

/// The layout of the pinned headers: slot `d` shows the `d`-th scope around the
/// row that scrolls under it, once that scope's own line has scrolled above the
/// slot. A header is pushed up by the end of its block, so the next block's
/// header takes its place instead of both stacking.
fn layout(
    scroll_y: f32,
    line_h: f32,
    most: usize,
    buffer: &TextBuffer,
    projection: &DisplayMap,
    enclosing: &dyn Fn(usize) -> Vec<Scope>,
) -> Vec<Slot> {
    if scroll_y <= 0.0 || projection.is_empty() || line_h <= 0.0 {
        return Vec::new();
    }
    let first = (scroll_y / line_h).floor() as usize;
    let mut found = Vec::new();
    for depth in 0..most {
        let probe = first + depth;
        if probe >= projection.len() {
            break;
        }
        let chain = enclosing(projection.source_line(probe));
        let Some(scope) = chain.get(depth) else {
            break;
        };
        if projection.hidden(buffer, buffer.line_start(scope.line)) {
            break;
        }
        let row = projection.row_of(buffer, buffer.line_start(scope.line));
        let slot = depth as f32 * line_h;
        // A header that has not left the place the slot covers is still there.
        if row as f32 * line_h - scroll_y >= slot {
            break;
        }
        let end = if scope.end_line < buffer.line_count() {
            projection.row_of(buffer, buffer.line_start(scope.end_line))
        } else {
            projection.len()
        };
        let top = slot.min(end as f32 * line_h - scroll_y - line_h);
        if top <= -line_h {
            continue;
        }
        found.push(Slot {
            line: scope.line,
            row,
            top,
        });
    }
    found
}

/// How far the pinned headers reach below the top of the code.
pub(crate) fn cover(slots: &[Slot]) -> f32 {
    slots
        .iter()
        .map(|slot| slot.top + fonts::editor().line_h)
        .fold(0.0, f32::max)
}

/// The scroll that puts display row `row` just under the headers pinned for it.
pub(crate) fn scroll_for_row(
    view: ViewId,
    buffer: &TextBuffer,
    projection: &DisplayMap,
    row: usize,
    most: usize,
) -> f32 {
    let line_h = fonts::editor().line_h;
    let above = enclosing(buffer, view, projection.source_line(row))
        .iter()
        .take(most)
        .filter(|scope| {
            projection.row_of(buffer, buffer.line_start(scope.line)) < row
                && !projection.hidden(buffer, buffer.line_start(scope.line))
        })
        .count();
    row.saturating_sub(above) as f32 * line_h
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: f32 = 10.0;

    fn text() -> String {
        (0..40).map(|n| format!("line {n}\n")).collect()
    }

    /// `class` over lines 2..20 with `method` over lines 4..12 inside it.
    fn scopes(line: usize) -> Vec<Scope> {
        let class = Scope {
            line: 2,
            end_line: 20,
        };
        let method = Scope {
            line: 4,
            end_line: 12,
        };
        match line {
            2..=3 | 12..=19 => vec![class],
            4..=11 => vec![class, method],
            _ => Vec::new(),
        }
    }

    fn lay(scroll_y: f32) -> Vec<(usize, f32)> {
        let buffer = TextBuffer::new(&text());
        let projection = DisplayMap::new(&buffer, None, &[]);
        layout(scroll_y, H, 5, &buffer, &projection, &scopes)
            .into_iter()
            .map(|slot| (slot.line, slot.top))
            .collect()
    }

    #[test]
    fn nothing_is_pinned_at_the_top_or_before_a_header_leaves() {
        assert!(lay(0.0).is_empty());
        // Row 2 is the class header and is still the first row on screen.
        assert!(lay(2.0 * H).is_empty());
    }

    #[test]
    fn a_header_pins_once_its_line_scrolls_above_the_top() {
        assert_eq!(lay(3.0 * H), [(2, 0.0)]);
        // Half a row up, the header is partly gone and already held.
        assert_eq!(lay(2.5 * H), [(2, 0.0)]);
    }

    #[test]
    fn nested_headers_stack_in_order() {
        assert_eq!(lay(6.0 * H), [(2, 0.0), (4, H)]);
        // The method header is still clear of the first slot, so it stays put...
        assert_eq!(lay(3.0 * H), [(2, 0.0)]);
        // ...and pins once the class header covers the row it is on.
        assert_eq!(lay(4.0 * H), [(2, 0.0), (4, H)]);
    }

    #[test]
    fn the_end_of_a_block_pushes_its_header_out() {
        // The method ends before row 12; its header leaves as row 12 arrives.
        let at = |rows: f32| lay(rows * H);
        assert_eq!(at(10.0), [(2, 0.0), (4, H)]);
        assert_eq!(at(10.5), [(2, 0.0), (4, 0.5 * H)]);
        assert_eq!(at(11.0), [(2, 0.0)]);
        assert_eq!(at(11.5), [(2, 0.0)]);
    }

    #[test]
    fn the_last_header_leaves_with_the_end_of_the_outer_block() {
        assert_eq!(lay(19.0 * H), [(2, 0.0)]);
        assert_eq!(lay(19.5 * H), [(2, -0.5 * H)]);
        assert!(lay(20.0 * H).is_empty());
    }

    #[test]
    fn cover_reaches_the_lowest_pinned_header() {
        let slots = [
            Slot {
                line: 2,
                row: 2,
                top: 0.0,
            },
            Slot {
                line: 4,
                row: 4,
                top: fonts::editor().line_h,
            },
        ];
        assert_eq!(cover(&slots), 2.0 * fonts::editor().line_h);
        assert_eq!(cover(&[]), 0.0);
    }
}
