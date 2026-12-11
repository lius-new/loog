//! Marks drawn over code: conflicts, squiggles, links and anchors.

use super::*;
use crate::features::localization::{tr, tr_with};

/// The one-based lines of `regions` inside `visible` (zero-based), each with
/// its part of the conflict.
pub(super) fn conflict_lines(
    regions: &[ConflictRegion],
    visible: &Range<usize>,
) -> Vec<(usize, ConflictPart)> {
    let mut lines = Vec::new();
    for region in regions {
        for line in region.lines() {
            if visible.contains(&(line - 1))
                && let Some(part) = region.part_of(line)
            {
                lines.push((line, part));
            }
        }
    }
    lines
}

/// What each action bar offers, in order.
pub(super) const CONFLICT_ACTIONS: [(Resolution, &str); 3] = [
    (Resolution::Current, "Accept Current"),
    (Resolution::Incoming, "Accept Incoming"),
    (Resolution::Both, "Accept Both"),
];
pub(super) const CONFLICT_ACTION_GAP: f32 = 4.0;

/// The buttons that keep one side of each conflict, on its opening line at the
/// right edge where the marker text rarely reaches.
pub(super) struct ConflictFrame {
    pub rect: UiRect,
    pub code_top: f32,
    pub scroll_y: f32,
}

pub(super) fn conflict_actions(
    projection: &loog_editor_core::text::DisplayMap,
    buffer: &TextBuffer,
    regions: &[ConflictRegion],
    visible: &Range<usize>,
    frame: ConflictFrame,
    pane: PaneId,
    state: &Binding,
) -> Element {
    let ConflictFrame {
        rect,
        code_top,
        scroll_y,
    } = frame;
    let mut bar = group(rect);
    let widths: Vec<f32> = CONFLICT_ACTIONS
        .iter()
        .map(|(_, label)| action_button::width(tr(label)))
        .collect();
    for region in regions {
        if !visible.contains(&(region.start - 1)) {
            continue;
        }
        let line_h = fonts::editor().line_h;
        let top = code_top
            + projection.row_of(buffer, buffer.line_start(region.start - 1)) as f32 * line_h
            - scroll_y
            + 2.0;
        let mut right = rect.right - SCROLLBAR_SIZE - 8.0;
        for ((resolution, label), width) in CONFLICT_ACTIONS.iter().zip(&widths).rev() {
            let st = state.clone();
            let region = region.clone();
            let resolution = *resolution;
            bar = bar.child(action_button::render(
                UiRect::new(right - width, top, right, top + line_h - 4.0),
                format!("conflict-{}-{}-{label}", pane.get(), region.start),
                tr(label),
                tr_with(
                    "{action} for the conflict at line {line}",
                    &[
                        ("action", tr(label)),
                        ("line", &region.start.to_string()),
                    ],
                ),
                move || {
                    st.send(Event::ResolveConflict {
                        region: region.clone(),
                        resolution,
                    })
                },
            ));
            right -= width + CONFLICT_ACTION_GAP;
        }
    }
    bar
}

pub(super) fn conflict_decoration(part: ConflictPart) -> gutter::GutterDecoration {
    match part {
        ConflictPart::Current => gutter::GutterDecoration::ConflictCurrent,
        ConflictPart::Incoming => gutter::GutterDecoration::ConflictIncoming,
        ConflictPart::Marker => gutter::GutterDecoration::ConflictMarker,
    }
}

pub(super) fn conflict_row_color(part: ConflictPart) -> Color {
    match part {
        ConflictPart::Current => theme::c().diff.add_bg,
        ConflictPart::Incoming => theme::c().conflict.incoming_bg,
        ConflictPart::Marker => theme::c().conflict.marker_bg,
    }
}

pub(super) fn severity_colour(severity: Severity) -> Color {
    match severity {
        Severity::Error => theme::c().error,
        Severity::Warning => theme::c().warning,
        Severity::Information | Severity::Hint => theme::c().accent,
    }
}

/// `spans` (which start at byte `start`) with the part inside `range` in `tint`.
pub(super) fn tint_range(
    spans: Vec<(String, Color)>,
    start: usize,
    range: &Range<usize>,
    tint: Color,
) -> Vec<(String, Color)> {
    let mut out = Vec::with_capacity(spans.len() + 2);
    let mut at = start;
    for (text, color) in spans {
        let end = at + text.len();
        if end <= range.start || at >= range.end {
            out.push((text, color));
        } else {
            let from = range.start.saturating_sub(at).min(text.len());
            let to = (range.end - at).min(text.len());
            if text.is_char_boundary(from) && text.is_char_boundary(to) {
                for (part, colour) in [
                    (&text[..from], color),
                    (&text[from..to], tint),
                    (&text[to..], color),
                ] {
                    if !part.is_empty() {
                        out.push((part.to_owned(), colour));
                    }
                }
            } else {
                out.push((text, color));
            }
        }
        at = end;
    }
    out
}

/// Half the period and the height of a diagnostic's wavy underline.
pub(super) const SQUIGGLE_STEP: f32 = 2.0;
pub(super) const SQUIGGLE_HEIGHT: f32 = 2.5;

/// A wavy underline along the bottom of `r`, the way VS Code and IntelliJ mark
/// a problem; a straight bar reads as a link or a cursor. It is at least one
/// period wide so a one-character range still shows a wave.
pub(super) fn squiggle(r: UiRect, colour: Color) -> Element {
    let right = r.right.max(r.left + 2.0 * SQUIGGLE_STEP);
    let low = r.bottom - 1.0;
    let high = low - SQUIGGLE_HEIGHT;
    let mut commands = vec![UiPathCommand::MoveTo(Point::new(r.left, low))];
    let mut x = r.left;
    let mut up = true;
    while x < right {
        x = (x + SQUIGGLE_STEP).min(right);
        commands.push(UiPathCommand::LineTo(Point::new(
            x,
            if up { high } else { low },
        )));
        up = !up;
    }
    path(
        UiRect::new(r.left, high - 1.0, right, low + 1.0),
        UiPath::new(commands),
        PathStyle {
            fill: None,
            fill_alpha: 0,
            stroke: Some(Stroke::new(colour, 1.0, 255)),
        },
    )
}

/// Where the text `range` starts, on screen: the part of it on its first line.
pub(crate) fn anchor_rect(
    buffer: &TextBuffer,
    range: &Range<usize>,
    (code_left, code_top, layout_right): (f32, f32, f32),
    (scroll_x, scroll_y): (f32, f32),
    viewport_w: f32,
) -> Option<UiRect> {
    let map = loog_editor_core::text::DisplayMap::new(buffer, None, &[]);
    anchor_rect_in(
        buffer,
        &map,
        range,
        (code_left, code_top, layout_right),
        (scroll_x, scroll_y),
        viewport_w,
    )
}

pub(crate) fn anchor_rect_in(
    buffer: &TextBuffer,
    map: &loog_editor_core::text::DisplayMap,
    range: &Range<usize>,
    (code_left, code_top, _layout_right): (f32, f32, f32),
    (scroll_x, scroll_y): (f32, f32),
    viewport_w: f32,
) -> Option<UiRect> {
    if range.start > buffer.len()
        || !buffer.text().is_char_boundary(range.start)
        || map.hidden(buffer, range.start)
    {
        return None;
    }
    let row = map.row(buffer, map.row_of(buffer, range.start));
    let end = range.end.min(row.range.end).max(range.start);
    let (x0, y) = projection::caret(
        buffer,
        map,
        loog_editor_core::text::Selection::caret(range.start),
        code_left,
        code_top,
        scroll_x,
        viewport_w,
    );
    let x1 = projection::caret(
        buffer,
        map,
        loog_editor_core::text::Selection {
            cursor: end,
            wrap_affinity: loog_editor_core::text::Assoc::Before,
            ..Default::default()
        },
        code_left,
        code_top,
        scroll_x,
        viewport_w,
    )
    .0;
    let left = x0 - scroll_x;
    let top = y - scroll_y;
    Some(UiRect::new(
        left,
        top,
        (x1 - scroll_x).max(left + 2.0),
        top + fonts::editor().line_h,
    ))
}
