//! The overview rulers along the editor's right edge.

use super::*;

/// Git change marks along the editor's right edge, independent of the
/// scrollbar, which draws over them. Lines map to the ruler as they do to
/// the scroll range, so a file that fits shows each mark beside its line.
pub(crate) fn overview_ruler(
    rect: UiRect,
    metrics: ScrollMetrics,
    has_horizontal: bool,
    row_height: f32,
    marks: impl IntoIterator<Item = (usize, usize, Color)>,
) -> Element {
    let corner = if has_horizontal { SCROLLBAR_SIZE } else { 0.0 };
    let lane = UiRect::new(
        rect.right - SCROLLBAR_SIZE + 1.0,
        rect.top,
        rect.right - SCROLLBAR_SIZE + 5.0,
        rect.bottom - corner,
    );
    let scale = lane.height() / metrics.content_h.max(metrics.viewport_h);
    let mut ruler = group(lane);
    let mut last: Option<(f32, f32, Color)> = None;
    let flush = |ruler: Element, (top, bottom, color): (f32, f32, Color)| {
        ruler.child(panel(
            UiRect::new(lane.left, top, lane.right, bottom),
            VisualStyle::filled(color),
        ))
    };
    for (first, lines, color) in marks {
        let top = (lane.top + first as f32 * row_height * scale).min(lane.bottom - MIN_MARK_LENGTH);
        let bottom =
            (lane.top + (first + lines) as f32 * row_height * scale).max(top + MIN_MARK_LENGTH);
        // Marks closer than a pixel draw as one, so huge files stay cheap.
        match &mut last {
            Some((_, end, previous)) if *previous == color && top <= *end + 1.0 => {
                *end = end.max(bottom)
            }
            _ => {
                if let Some(previous) = last.replace((top, bottom, color)) {
                    ruler = flush(ruler, previous);
                }
            }
        }
    }
    if let Some(previous) = last {
        ruler = flush(ruler, previous);
    }
    ruler
}

pub(super) fn displayed_span(
    buffer: &TextBuffer,
    map: &loog_editor_core::text::DisplayMap,
    first: usize,
    lines: usize,
) -> (usize, usize) {
    let start = map.row_of(
        buffer,
        buffer.line_start(first.min(buffer.line_count() - 1)),
    );
    let end = if first + lines < buffer.line_count() {
        map.row_of(buffer, buffer.line_start(first + lines))
    } else {
        map.len()
    };
    (start, end.saturating_sub(start).max(1))
}
pub(crate) fn change_color(change: LineChange) -> Color {
    match change {
        LineChange::Added => theme::c().diff.add_mark,
        LineChange::Modified => theme::c().diff.mod_mark,
        LineChange::Deleted => theme::c().diff.del_mark,
    }
}

/// Diagnostic marks along the editor's right edge, beside the Git lane, so
/// problems off screen can be found from the scrollbar. A line's most serious
/// problem is drawn last, over the others.
pub(super) fn diagnostic_ruler(
    rect: UiRect,
    metrics: ScrollMetrics,
    has_horizontal: bool,
    row_height: f32,
    marks: impl IntoIterator<Item = (usize, Severity)>,
) -> Element {
    let corner = if has_horizontal { SCROLLBAR_SIZE } else { 0.0 };
    let lane = UiRect::new(
        rect.right - 5.0,
        rect.top,
        rect.right - 1.0,
        rect.bottom - corner,
    );
    let scale = lane.height() / metrics.content_h.max(metrics.viewport_h);
    let mut marks: Vec<_> = marks.into_iter().collect();
    marks.sort_by_key(|&(line, severity)| (std::cmp::Reverse(severity), line));
    marks.dedup();
    let mut ruler = group(lane);
    for (line, severity) in marks {
        let top = (lane.top + line as f32 * row_height * scale).min(lane.bottom - MIN_MARK_LENGTH);
        let bottom = (lane.top + (line + 1) as f32 * row_height * scale).max(top + MIN_MARK_LENGTH);
        ruler = ruler.child(panel(
            UiRect::new(lane.left, top, lane.right, bottom),
            VisualStyle::filled(severity_colour(severity)),
        ));
    }
    ruler
}

/// Color of an indent guide: a brighter tone for the active block's guide, a
/// dimmer one for the others, as in the file tree.
pub(super) fn guide_color(active: bool) -> lgui::prelude::Color {
    if active {
        theme::c().text_ghost
    } else {
        theme::c().border
    }
}

/// The block the cursor is in, as a faint band across the overview ruler, under
/// the marks. `first` and `rows` are in displayed rows.
pub(super) fn active_block_ruler(
    rect: UiRect,
    metrics: ScrollMetrics,
    has_horizontal: bool,
    row_height: f32,
    first: usize,
    rows: usize,
) -> Element {
    let corner = if has_horizontal { SCROLLBAR_SIZE } else { 0.0 };
    let lane = UiRect::new(
        rect.right - SCROLLBAR_SIZE + 1.0,
        rect.top,
        rect.right - 1.0,
        rect.bottom - corner,
    );
    let scale = lane.height() / metrics.content_h.max(metrics.viewport_h);
    let top = (lane.top + first as f32 * row_height * scale).min(lane.bottom - MIN_MARK_LENGTH);
    let bottom = (lane.top + (first + rows) as f32 * row_height * scale).max(top + MIN_MARK_LENGTH);
    group(lane).child(panel(
        UiRect::new(lane.left, top, lane.right, bottom.min(lane.bottom)),
        VisualStyle::filled(theme::c().text_ghost).alpha(ACTIVE_BLOCK_RULER_ALPHA),
    ))
}

/// Opacity of the active block's band on the overview ruler.
pub(super) const ACTIVE_BLOCK_RULER_ALPHA: u8 = 110;

/// Where the selected text, or the caret's word, appears elsewhere: a tick per
/// displayed row across the overview ruler, under the Git and diagnostic marks.
/// Ticks closer than a pixel draw as one, so a word that is everywhere stays cheap.
pub(super) fn occurrence_ruler(
    rect: UiRect,
    metrics: ScrollMetrics,
    has_horizontal: bool,
    row_height: f32,
    rows: impl IntoIterator<Item = usize>,
) -> Element {
    let corner = if has_horizontal { SCROLLBAR_SIZE } else { 0.0 };
    let lane = UiRect::new(
        rect.right - SCROLLBAR_SIZE + 1.0,
        rect.top,
        rect.right - 1.0,
        rect.bottom - corner,
    );
    let scale = lane.height() / metrics.content_h.max(metrics.viewport_h);
    let mut ruler = group(lane);
    let style = VisualStyle::filled(theme::c().accent).alpha(OCCURRENCE_RULER_ALPHA);
    let mut last: Option<(f32, f32)> = None;
    for row in rows {
        let top = (lane.top + row as f32 * row_height * scale).min(lane.bottom - MIN_MARK_LENGTH);
        let bottom = top + MIN_MARK_LENGTH;
        match &mut last {
            Some((_, end)) if top <= *end + 1.0 => *end = end.max(bottom),
            _ => {
                if let Some((from, to)) = last.replace((top, bottom)) {
                    ruler = ruler.child(panel(UiRect::new(lane.left, from, lane.right, to), style));
                }
            }
        }
    }
    if let Some((from, to)) = last {
        ruler = ruler.child(panel(UiRect::new(lane.left, from, lane.right, to), style));
    }
    ruler
}

/// Opacity of an occurrence's tick on the overview ruler.
pub(super) const OCCURRENCE_RULER_ALPHA: u8 = 150;
