//! Where the panes and their PTY grids sit inside the terminal body.
use super::*;

#[cfg(test)]
pub(crate) fn pane_rects(rect: UiRect, count: usize) -> Vec<UiRect> {
    weighted_pane_rects(rect, &vec![1.0; count])
}

pub(crate) fn session_rects(rect: UiRect, sessions: &[TerminalTab]) -> Vec<UiRect> {
    weighted_pane_rects(
        rect,
        &sessions
            .iter()
            .map(|session| session.width_weight)
            .collect::<Vec<_>>(),
    )
}

pub(crate) fn weighted_pane_rects(rect: UiRect, weights: &[f32]) -> Vec<UiRect> {
    let count = weights.len();
    if count == 0 {
        return Vec::new();
    }
    let minimum = crate::ui::pane_sash::PANE_MIN
        .width
        .min(rect.width().max(0.0) / count as f32);
    let remaining = (rect.width() - minimum * count as f32).max(0.0);
    let total: f32 = weights.iter().sum();
    let mut left = rect.left;
    (0..count)
        .map(|index| {
            let right = if index + 1 == count {
                rect.right
            } else {
                left + minimum + remaining * weights[index] / total
            };
            let pane = UiRect::new(
                left + if index > 0 { 1.0 } else { 0.0 },
                rect.top + HEADER_H,
                right,
                rect.bottom,
            );
            left = right;
            pane
        })
        .collect()
}

pub(crate) fn pty_size_for_body(rect: UiRect) -> TerminalSize {
    let cell_width = terminal_cell_width();
    let body_w = (rect.width() - BODY_PAD_X - BODY_PAD_RIGHT).max(cell_width);
    let body_h = (rect.height() - BODY_PAD_Y * 2.0).max(terminal_line_h());
    TerminalSize {
        rows: (body_h / terminal_line_h())
            .floor()
            .clamp(1.0, u16::MAX as f32) as u16,
        cols: (body_w / cell_width).floor().clamp(2.0, u16::MAX as f32) as u16,
        pixel_width: cell_width.round().max(1.0) as u16,
        pixel_height: terminal_line_h().round() as u16,
    }
}
