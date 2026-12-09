//! Painting the terminal cells: backgrounds, glyph runs, selection, cursor.
use super::*;

pub(super) fn cell_fill(rect: UiRect, color: Color) -> Element {
    Element::new(move |cx| {
        // Shared cell edges must land on the same physical pixel. Otherwise
        // adjacent antialiased fills blend with the canvas and leave row seams.
        let scale = cx.context.scale();
        let snap = |value| scale.physical_value(value) as f32 / scale.factor();
        UiElement::panel(
            cx.id,
            UiRect::new(
                snap(rect.left),
                snap(rect.top),
                snap(rect.right),
                snap(rect.bottom),
            ),
            VisualStyle::filled(color),
        )
    })
}

pub(crate) fn render_screen(
    content: UiRect,
    snapshot: &crate::features::terminal::TerminalSnapshot,
    focused: bool,
    cursor_blink_visible: bool,
) -> Element {
    let mut screen = group(content);
    for (row, runs) in snapshot.lines.iter().enumerate() {
        let top = content.top + row as f32 * terminal_line_h();
        if top >= content.bottom {
            break;
        }
        for run in runs {
            if let Some(background) = run.style.background {
                let (left, right) = run_span(content, run);
                screen = screen.child(cell_fill(
                    UiRect::new(left, top, right, top + terminal_line_h()),
                    Color(background),
                ));
            }
        }
        // Selection sits above cell backgrounds and below the glyphs.
        for &(_, start_col, end_col) in snapshot
            .selection
            .iter()
            .filter(|(selected_row, ..)| usize::from(*selected_row) == row)
        {
            let left = content.left + f32::from(start_col) * terminal_cell_width();
            let right =
                (content.left + f32::from(end_col) * terminal_cell_width()).min(content.right);
            screen = screen.child(cell_fill(
                UiRect::new(left, top, right, top + terminal_line_h()),
                theme::c().selection,
            ));
        }
        for run in runs {
            let (left, right) = run_span(content, run);
            if !run.text.is_empty() {
                screen = run_text(screen, run, left, right, top);
            }
        }
    }

    if let Some((row, start, end)) = snapshot.link {
        let top = content.top + f32::from(row) * terminal_line_h();
        let left = content.left + f32::from(start) * terminal_cell_width();
        let right = (content.left + f32::from(end) * terminal_cell_width()).min(content.right);
        screen = screen.child(panel(
            UiRect::new(
                left,
                top + terminal_line_h() - 3.0,
                right,
                top + terminal_line_h() - 2.0,
            ),
            VisualStyle::filled(theme::c().text),
        ));
    }

    if cursor_is_drawn(snapshot.cursor_visible, focused, cursor_blink_visible) {
        let cursor = terminal_cursor_rect(content, snapshot.cursor, snapshot.rows, snapshot.cols);
        let cursor_style = if focused {
            VisualStyle::filled(theme::c().text_soft).alpha(0xc8)
        } else {
            VisualStyle::default().stroked(theme::hairline(theme::c().text_dim))
        };
        screen = screen.child(panel(cursor, cursor_style));
    }

    if let Some(message) = snapshot
        .status
        .message()
        .or_else(|| snapshot.notice.clone())
    {
        let top = (content.bottom - terminal_line_h()).max(content.top);
        screen = screen.child(text(
            UiRect::new(content.left, top, content.right, top + terminal_line_h()),
            message,
            theme::mono(theme::c().text_dim, theme::SMALL),
        ));
    }

    clip(content, 0.0, 0.0).child(screen)
}

/// A terminal cell grid shows each character on its own cell: a ligature such
/// as `??` would reshape the characters already drawn when the next one arrives.
pub(super) const NO_LIGATURES: &[lgui::text::TextFeature<'static>] = &[
    lgui::text::TextFeature {
        name: "liga",
        value: 0,
    },
    lgui::text::TextFeature {
        name: "calt",
        value: 0,
    },
];

/// Draws one run's glyphs (as one string or pinned per cell) and its underline.
pub(super) fn run_text(
    mut screen: Element,
    run: &TerminalRun,
    left: f32,
    right: f32,
    top: f32,
) -> Element {
    let run_rect = UiRect::new(left, top, right, top + terminal_line_h());
    let foreground = run.style.foreground.map(Color).unwrap_or(theme::c().text);
    let mut style = if run.style.bold {
        fonts::terminal().bold(foreground)
    } else {
        fonts::terminal().style(foreground)
    };
    if run.style.dim {
        style = style.alpha(0x90);
    }
    style = style.features(NO_LIGATURES);
    // Keep a terminal run on one row even when shaping/rounding
    // makes its natural width slightly exceed the allocated cells.
    let measured = crate::ui::components::text::SingleLineText::new(
        run.text.clone(),
        UiRect::new(left, top, left + 100_000.0, top + terminal_line_h()),
        style,
    );
    if run_drifts_from_grid(measured.width(), run.columns, terminal_cell_width()) {
        // The font's glyphs do not advance by exactly one cell
        // (proportional face, fallback glyphs, hinting), so shaping
        // the run as one string would slide it away from the cursor
        // and from every later run. Pin each cell to its column.
        style.align = TextAlign::Center;
        let cell_width = terminal_cell_width();
        let mut cells = clip(run_rect, 0.0, 0.0);
        for (offset, columns, grapheme) in run_cells(run) {
            if grapheme.trim().is_empty() {
                continue;
            }
            let cell_left = left + f32::from(offset) * cell_width;
            let cell_right = cell_left + f32::from(columns) * cell_width;
            // Centered text in a roomy box stays centered on the cell
            // even when the glyph is wider than the cell.
            let room = cell_width * 2.0;
            cells = cells.child(text(
                UiRect::new(
                    cell_left - room,
                    top,
                    cell_right + room,
                    top + terminal_line_h(),
                ),
                grapheme.to_owned(),
                style,
            ));
        }
        screen = screen.child(cells);
    } else {
        let text_rect = UiRect::new(
            left,
            top,
            left + measured.width().max(right - left) + 2.0,
            top + terminal_line_h(),
        );
        screen =
            screen.child(clip(run_rect, 0.0, 0.0).child(text(text_rect, run.text.clone(), style)));
    }
    if run.style.underline {
        screen = screen.child(panel(
            UiRect::new(
                left,
                top + terminal_line_h() - 3.0,
                right,
                top + terminal_line_h() - 2.0,
            ),
            VisualStyle::filled(foreground),
        ));
    }
    screen
}

/// Drift, in pixels, a run may accumulate over its whole width before it is
/// drawn cell by cell instead of as one shaped string.
pub(super) const GRID_DRIFT_TOLERANCE: f32 = 0.5;

/// Whether shaping a run as one string lands its glyphs off the cell grid.
/// Monospace faces measure exactly `columns * cell_width`; anything else
/// (proportional fonts, fallback glyphs) does not.
pub(crate) fn run_drifts_from_grid(natural_width: f32, columns: u16, cell_width: f32) -> bool {
    (natural_width - f32::from(columns) * cell_width).abs() > GRID_DRIFT_TOLERANCE
}

/// The grid cells of a run as `(column offset, columns, grapheme)`. Wide
/// characters are alone in their run, so one grapheme spans the run's columns;
/// otherwise every grapheme is one cell.
pub(crate) fn run_cells(run: &TerminalRun) -> Vec<(u16, u16, &str)> {
    let graphemes: Vec<&str> = run.text.graphemes(true).collect();
    if graphemes.len() == 1 {
        return vec![(0, run.columns.max(1), graphemes[0])];
    }
    graphemes
        .into_iter()
        .enumerate()
        .map(|(index, grapheme)| (index as u16, 1, grapheme))
        .collect()
}

pub(crate) fn run_span(content: UiRect, run: &TerminalRun) -> (f32, f32) {
    let cell_width = terminal_cell_width();
    let left = content.left + f32::from(run.start_col) * cell_width;
    let right = (left + f32::from(run.columns) * cell_width + 2.0).min(content.right + 2.0);
    (left, right)
}

/// Maps a pointer to the nearest cell boundary, clamped to the screen.
pub(crate) fn cell_at(content: UiRect, point: Point, rows: u16, cols: u16) -> (u16, u16) {
    let row = ((point.y - content.top) / terminal_line_h())
        .floor()
        .clamp(0.0, f32::from(rows.saturating_sub(1)));
    let col = ((point.x - content.left) / terminal_cell_width())
        .round()
        .clamp(0.0, f32::from(cols));
    (row as u16, col as u16)
}

/// History rows to scroll per tick while a selection drag rests outside the
/// screen: positive reveals older output, negative newer. Zero inside.
pub(crate) fn selection_scroll_rows(content: UiRect, y: f32) -> i32 {
    let line = terminal_line_h();
    let past = if y < content.top {
        content.top - y
    } else if y > content.bottom {
        -(y - content.bottom)
    } else {
        return 0;
    };
    let rows = ((past.abs() / line).ceil() as i32).clamp(1, 8);
    if past < 0.0 { -rows } else { rows }
}

pub(crate) fn mouse_cell_at(content: UiRect, point: Point, rows: u16, cols: u16) -> (u16, u16) {
    let row = ((point.y - content.top) / terminal_line_h())
        .floor()
        .clamp(0.0, f32::from(rows.saturating_sub(1)));
    let col = ((point.x - content.left) / terminal_cell_width())
        .floor()
        .clamp(0.0, f32::from(cols.saturating_sub(1)));
    (row as u16, col as u16)
}

pub(crate) fn cursor_is_drawn(pty_visible: bool, focused: bool, blink_visible: bool) -> bool {
    pty_visible && (!focused || blink_visible)
}
