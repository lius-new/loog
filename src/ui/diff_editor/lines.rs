//! Inline and split line rendering with gutters and block checks.
use super::*;

pub(super) fn take_button_rect(right: &mut f32, top: f32, width: f32) -> UiRect {
    let rect = UiRect::new(*right - width, top, *right, top + BUTTON_H);
    *right -= width + BUTTON_GAP;
    rect
}

pub(super) fn toolbar_button(rect: UiRect, label: &'static str, active: bool) -> Element {
    let mut style = theme::mono(
        if active {
            theme::c().text
        } else {
            theme::c().text_dim
        },
        theme::SMALL,
    );
    style.align = TextAlign::Center;
    panel(
        rect,
        if active {
            VisualStyle::filled(theme::c().active_line).radius(3.0)
        } else {
            VisualStyle::default().radius(3.0)
        },
    )
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .child(text(rect, label, style))
}

pub(crate) fn render_inline(
    rect: UiRect,
    rows: &crate::features::git::diff_rows::DiffRows,
    scroll_x: f32,
    scroll_y: f32,
) -> Element {
    let text_left = rect.left + NUMBER_W * 2.0 + MARKER_W;
    let text_viewport = UiRect::new(text_left, rect.top, rect.right, rect.bottom);
    let start = (scroll_y / row_h()).floor() as usize;
    let end = (((scroll_y + rect.height()) / row_h()).ceil() as usize + 1).min(rows.len());
    let mut body = clip(rect, 0.0, 0.0);

    // Only the rows on screen are read from the diff.
    let start = start.min(end);
    for (index, row) in (start..).zip(rows.range(start..end)) {
        let top = rect.top + index as f32 * row_h() - scroll_y;
        let row_rect = UiRect::new(rect.left, top, rect.right, top + row_h());
        let (background, foreground, marker) = match row.kind {
            DiffRowKind::Context => (None, theme::c().text_soft, ""),
            DiffRowKind::Addition => (Some(theme::c().diff.add_bg), theme::c().diff.add_fg, "+"),
            DiffRowKind::Deletion => (Some(theme::c().diff.del_bg), theme::c().diff.del_fg, "−"),
            DiffRowKind::Hunk => (Some(theme::c().surface), theme::c().text_dim, ""),
        };
        if let Some(background) = background {
            body = body.child(row_background(row_rect, background));
        }
        if row.kind == DiffRowKind::Hunk {
            body = body.child(text(
                UiRect::new(rect.left + 10.0, top, rect.right - 10.0, top + row_h()),
                row.text.to_string(),
                theme::mono(theme::c().text_dim, theme::SMALL),
            ));
            continue;
        }

        body = body
            .child(line_number(
                rect.left,
                top,
                row.old_line,
                theme::c().text_faint,
            ))
            .child(line_number(
                rect.left + NUMBER_W,
                top,
                row.new_line,
                theme::c().text_faint,
            ))
            .child(text(
                UiRect::new(rect.left + NUMBER_W * 2.0, top, text_left, top + row_h()),
                marker,
                fonts::editor().style(foreground),
            ))
            .child(code_line(
                text_viewport,
                text_left + theme::CODE_PAD - scroll_x,
                top,
                &row.text,
                foreground,
            ));
    }

    body.child(vertical_rule(rect.left + NUMBER_W, rect))
        .child(vertical_rule(text_left, rect))
}

#[cfg(test)]
pub(crate) fn render_split(
    rect: UiRect,
    document: &DiffDocument,
    scroll_x: f32,
    scroll_y: f32,
    ratio: f32,
) -> Element {
    super::super::diff_split::render_document(rect, document, scroll_x, scroll_y, ratio)
}

pub(in crate::ui) fn row_background(rect: UiRect, color: lgui::core::Color) -> Element {
    Element::new(move |cx| {
        let scale = cx.context.scale();
        // Adjacent fills must share a physical pixel edge, or antialiasing
        // exposes the surface beneath them as a horizontal seam.
        let rect = scale.logical_rect(scale.physical_rect(rect));
        UiElement::panel(cx.id, rect, VisualStyle::filled(color))
    })
}

pub(in crate::ui) fn line_number(
    left: f32,
    top: f32,
    number: Option<usize>,
    color: Color,
) -> Element {
    text(
        UiRect::new(left, top, left + NUMBER_W - 8.0, top + row_h()),
        number.map(|line| line.to_string()).unwrap_or_default(),
        theme::mono_right(color, theme::SMALL),
    )
    .into()
}

pub(in crate::ui) fn code_line(
    viewport: UiRect,
    left: f32,
    top: f32,
    value: &str,
    color: lgui::core::Color,
) -> Element {
    let (display, _, columns) = editor_view::expand_tabs(value, 0);
    let width = (columns as f32 * fonts::editor().char_w + 16.0).max(viewport.width());
    clip(viewport, 0.0, 0.0).child(text(
        UiRect::new(left, top, left + width, top + row_h()),
        display,
        fonts::editor().style(color),
    ))
}

pub(super) fn vertical_rule(x: f32, rect: UiRect) -> Element {
    panel(
        UiRect::new(x - 1.0, rect.top, x, rect.bottom),
        VisualStyle::filled(theme::c().border),
    )
}

pub(crate) fn current_change_number(starts: &[usize], current_line: usize) -> Option<usize> {
    if starts.is_empty() {
        return None;
    }
    Some(
        starts
            .iter()
            .rposition(|start| *start <= current_line)
            .map_or(1, |index| index + 1),
    )
}

/// The box that chooses a change block for the next commit. It is built the
/// way the Discard and revert buttons beside it are, a one pixel border round a
/// face, on the very same rect, so it is exactly their height (and, in the
/// split view, their width). Chosen, the face is the accent colour.
pub(crate) fn block_check(
    rect: UiRect,
    key: String,
    taken: bool,
    action: impl Fn() + Send + Sync + 'static,
) -> Element {
    let c = theme::c();
    let mut semantics =
        Semantics::new(SemanticRole::CheckBox).name("Include this change in the commit");
    semantics.state.checked = Some(taken);
    let mut button = theme::bordered(
        rect,
        if taken { c.accent } else { c.bg },
        c.border,
        3.0,
        1.0,
    )
    .key(key)
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(semantics)
    .cursor(CursorIcon::Pointer)
    .on_click(move |cx: &mut lgui::core::UiEventContext| {
        action();
        cx.stop_propagation();
    });
    if taken {
        let icon_rect = UiRect::new(
            rect.left + 3.0,
            rect.top + 3.0,
            rect.right - 3.0,
            rect.bottom - 3.0,
        );
        // Different file sections and panes can reuse the same local block key.
        // Keep the tick's ID scoped to its checkbox instead of sharing a raw ID.
        button = button.child(Element::new(move |cx| {
            UiElement::icon(cx.id, icon_rect, "check").icon_style(IconStyle::new(c.on_accent))
        }));
    }
    button
}
