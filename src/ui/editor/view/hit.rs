//! Mapping a pointer position or a caret to text, and back.

use super::*;

pub(crate) fn caret_x(layout: Option<&LineLayout>, char_index: usize) -> Option<f32> {
    let layout = layout?;
    let index = *layout
        .source_to_display
        .get(char_index)
        .or_else(|| layout.source_to_display.last())?;
    layout
        .layout
        .caret_rect(index)
        .map(|rect| rect.left + layout.origin.0)
}
pub(crate) fn hit_column(layout: &LineLayout, x: f32, y: f32) -> usize {
    let index = layout
        .layout
        .hit_test(x - layout.origin.0, y - layout.origin.1)
        .index;
    layout
        .source_to_display
        .iter()
        .enumerate()
        .min_by_key(|(_, i)| i.abs_diff(index))
        .map_or(0, |(i, _)| i)
}
/// Display columns before the `chars`-th character, with tabs at four columns.
pub(crate) fn display_columns(line: &str, chars: usize) -> usize {
    line.chars().take(chars).fold(0, |column, ch| {
        column
            + if ch == '\t' {
                tab_size() - column % tab_size()
            } else {
                UnicodeWidthChar::width(ch).unwrap_or(0)
            }
    })
}
pub(crate) fn fallback_hit_column(line: &str, x: f32) -> usize {
    let mut column = 0;
    let mut chars = 0;
    for g in line.graphemes(true) {
        let width = if g == "\t" {
            tab_size() - column % tab_size()
        } else {
            UnicodeWidthStr::width(g)
        };
        if x < (column as f32 + width as f32 / 2.0) * fonts::editor().char_w {
            return chars;
        }
        column += width;
        chars += g.chars().count();
    }
    chars
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cursor_offset_from_point(
    buffer: &TextBuffer,
    rect: UiRect,
    code_left: f32,
    metrics: ScrollMetrics,
    scroll_x: f32,
    scroll_y: f32,
    point_x: f32,
    point_y: f32,
) -> usize {
    let _tabs = TabScope::new(buffer.options().tab_width);
    let line = line_index_from_point(point_y, rect.top, scroll_y, buffer.line_count());
    let content_x = point_x + scroll_x;
    let range = line_window(buffer, line, scroll_x, metrics.viewport_w);
    let initial = buffer.display_column(range.start);
    let left = code_left + initial as f32 * fonts::editor().char_w;
    let line_text = &buffer.slice(range.clone());
    let content_y = point_y + scroll_y;
    let line_top = rect.top + line as f32 * fonts::editor().line_h;
    let drawn = crate::ui::editor::hints::drawn(buffer.snapshot_identity());
    let line_hints = drawn
        .as_ref()
        .map(|hints| crate::ui::editor::hints::in_window(hints, buffer.text(), range.clone()))
        .unwrap_or_default();
    let char_index = layout_line_hinted(
        line_text,
        &line_hints,
        left,
        line_top,
        code_left + metrics.content_w,
        initial,
    )
    .map(|layout| hit_column(&layout, content_x, content_y))
    .unwrap_or_else(|| fallback_hit_column(line_text, content_x - left));
    buffer.grapheme_floor(
        range.start
            + line_text
                .char_indices()
                .nth(char_index)
                .map(|(offset, _)| offset)
                .unwrap_or(line_text.len()),
    )
}

pub(crate) fn line_index_from_point(
    point_y: f32,
    viewport_top: f32,
    scroll_y: f32,
    line_count: usize,
) -> usize {
    if line_count == 0 {
        return 0;
    }
    (((point_y - viewport_top + scroll_y) / fonts::editor().line_h)
        .floor()
        .max(0.0) as usize)
        .min(line_count - 1)
}

pub(crate) fn ime_cursor_rect(app: &ViewState, rect: UiRect) -> UiRect {
    let Some(document) = &app.document else {
        return rect;
    };
    let buffer = document.editor();
    let (sx, sy) = document.scroll;
    let left =
        rect.left + fonts::editor().gutter_w_for_lines(buffer.line_count()) + theme::CODE_PAD;
    let metrics = projection::metrics(rect, left, &buffer, &document.projection);
    let (mut x, top) = projection::caret(
        &buffer,
        &document.projection,
        document.selection,
        left,
        rect.top,
        sx,
        metrics.viewport_w,
    );
    x -= sx;
    let top = top - sy;
    let pane = app.pane;
    if let Some(session) = app.preedit_for(pane, document.id) {
        let index = session
            .cursor
            .as_ref()
            .map_or(session.text.len(), |r| r.start)
            .min(session.text.len());
        let prefix = session.text.get(..index).unwrap_or("");
        x += layout_line(prefix, 0.0, 0.0, 100000.0).map_or(0.0, |l| l.width);
    }
    let x = x.clamp(left, rect.right.max(left));
    let top = top.clamp(
        rect.top,
        (rect.bottom - fonts::editor().line_h).max(rect.top),
    );
    UiRect::new(x, top, x + 2.0, top + fonts::editor().line_h)
}

/// Lines in one page of an editor of this size, for page movements.
pub(crate) fn page_lines(rect: UiRect) -> usize {
    (rect.height() / fonts::editor().line_h).floor().max(1.0) as usize
}
