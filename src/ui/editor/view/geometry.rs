//! Scroll metrics, visible lines and thumb geometry.

use super::*;

/// Keep long-line shaping bounded horizontally as well as vertically.
pub(crate) fn line_window(
    buffer: &TextBuffer,
    line: usize,
    scroll_x: f32,
    width: f32,
) -> Range<usize> {
    let char_w = fonts::editor().char_w.max(1.0);
    let left = (scroll_x / char_w).floor() as usize;
    let right = ((scroll_x + width) / char_w).ceil() as usize;
    // Stable column bands let small scrolls reuse the same shaped fragment.
    // Bounds depend on the viewport, never on file size or a byte threshold.
    let left = left.saturating_sub(16) / 32 * 32;
    let right = right.saturating_add(16).div_ceil(32) * 32;
    buffer
        .display_column_range(line, left, right)
        .unwrap_or_else(|| {
            let end = buffer.line_end(line);
            end..end
        })
}

pub(crate) fn document_caret(
    buffer: &TextBuffer,
    line: usize,
    column: usize,
    left: f32,
    top: f32,
    right: f32,
    viewport: (f32, f32),
) -> f32 {
    let _tabs = TabScope::new(buffer.options().tab_width);
    let offset = buffer.offset_at_char_column(line, column);
    let visual = buffer.display_column(offset);
    let mut range = line_window(buffer, line, viewport.0, viewport.1);
    // Revealing an off-screen caret still uses a bounded fragment. On-screen
    // geometry uses exactly the same fragment as paint and pointer hit testing.
    if offset < range.start || offset > range.end {
        range = line_window(
            buffer,
            line,
            (visual as f32 * fonts::editor().char_w - viewport.1 / 2.0).max(0.0),
            viewport.1,
        );
    }
    let initial = buffer.display_column(range.start);
    let origin = left + initial as f32 * fonts::editor().char_w;
    let drawn = crate::ui::editor::hints::drawn(buffer.snapshot_identity());
    let line_hints = drawn
        .as_ref()
        .map(|hints| crate::ui::editor::hints::in_window(hints, buffer.text(), range.clone()))
        .unwrap_or_default();
    let layout = layout_line_hinted(
        &buffer.slice(range.clone()),
        &line_hints,
        origin,
        top,
        right,
        initial,
    );
    caret_x(
        layout.as_ref(),
        buffer.slice(range.start..offset).chars().count(),
    )
    .unwrap_or(left + visual as f32 * fonts::editor().char_w)
}

pub(crate) fn scroll_metrics(rect: UiRect, code_left: f32, buffer: &TextBuffer) -> ScrollMetrics {
    let mut viewport_w = (rect.right - code_left).max(1.0);
    let mut viewport_h = rect.height().max(1.0);
    let natural_w =
        buffer.max_line_display_width() as f32 * fonts::editor().char_w + TRAILING_CODE_SPACE;
    let content_h =
        (buffer.line_count() as f32 * fonts::editor().line_h).max(fonts::editor().line_h);
    // A scrollbar may make the other axis overflow; reserve both before revealing the caret.
    for _ in 0..2 {
        viewport_w = (rect.right
            - code_left
            - if content_h > viewport_h {
                SCROLLBAR_SIZE
            } else {
                0.0
            })
        .max(1.0);
        viewport_h = (rect.height()
            - if natural_w > viewport_w {
                SCROLLBAR_SIZE
            } else {
                0.0
            })
        .max(1.0);
    }
    let content_w = natural_w.max(viewport_w);
    ScrollMetrics {
        viewport_w,
        viewport_h,
        content_w,
        content_h,
        max_x: (content_w - viewport_w).max(0.0),
        max_y: (content_h - viewport_h).max(0.0),
    }
}

pub(crate) fn visual_columns(line: &str) -> usize {
    line.graphemes(true).fold(0, |column, g| {
        column
            + if g == "\t" {
                tab_size() - column % tab_size()
            } else {
                UnicodeWidthStr::width(g)
            }
    })
}

pub(crate) fn visible_line_range(
    scroll_y: f32,
    viewport_h: f32,
    line_count: usize,
) -> Range<usize> {
    let first = ((scroll_y / fonts::editor().line_h).floor() as usize).saturating_sub(1);
    let last =
        (((scroll_y + viewport_h) / fonts::editor().line_h).ceil() as usize + 1).min(line_count);
    first.min(last)..last
}

pub(crate) fn thumb_geometry(
    track_start: f32,
    track_length: f32,
    viewport_length: f32,
    content_length: f32,
    scroll: f32,
) -> ThumbGeometry {
    let length = (track_length * viewport_length / content_length.max(1.0))
        .max(MIN_THUMB_LENGTH)
        .min(track_length);
    let travel = (track_length - length).max(0.0);
    let max_scroll = (content_length - viewport_length).max(0.0);
    let position = if max_scroll > 0.0 {
        travel * (scroll.clamp(0.0, max_scroll) / max_scroll)
    } else {
        0.0
    };
    ThumbGeometry {
        start: track_start + position,
        length,
    }
}

pub(crate) fn scroll_from_thumb(thumb_start: f32, travel: f32, max_scroll: f32) -> f32 {
    if travel <= 0.0 {
        0.0
    } else {
        (thumb_start / travel * max_scroll).clamp(0.0, max_scroll)
    }
}
