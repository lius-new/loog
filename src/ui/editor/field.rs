//! The one-line filter at the top of a list over the code: its text, the
//! selection behind it and the caret. Both list layouts draw it this way.
use crate::ui::palette::mix;
use crate::ui::{tabs, theme};
use lgui::core::clip;
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};
use std::ops::Range;

/// Where the caret is in the text and what is selected, in bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FieldView {
    pub cursor: usize,
    pub selection: Option<Range<usize>>,
}

const SIZE: f32 = theme::UI_SIZE;

/// The width of `text` in the field's font. The empty text is measured as no
/// width at all; the text system reports a huge negative number for it, which
/// would put a selection or the caret off screen when it starts at the left edge.
fn width(text: &str) -> f32 {
    if text.is_empty() {
        0.0
    } else {
        tabs::measure_sans(text, SIZE, 400)
    }
}

/// What to draw in `rect` (the area the text may use). `hint` stands in for
/// empty text; the caret shows while the field `focused`. When the text is
/// longer than the area it scrolls so the caret stays in view.
pub(crate) fn render(
    rect: UiRect,
    query: &str,
    hint: &str,
    view: &FieldView,
    focused: bool,
) -> Element {
    let c = theme::c();
    let mut area = clip(rect, 0.0, 0.0);
    let cursor = view.cursor.min(query.len());
    let before = query.get(..cursor).unwrap_or(query);
    let caret_x = width(before);
    // Keep the caret inside the area, with a little room after it.
    let scroll = (caret_x - (rect.width() - 8.0)).max(0.0);
    let left = rect.left - scroll;
    let edge = if focused && query.is_empty() {
        4.0
    } else {
        0.0
    };
    if query.is_empty() {
        return area
            .child(text(
                UiRect::new(left + edge, rect.top, rect.right, rect.bottom),
                hint.to_owned(),
                theme::sans(c.text_faint, SIZE),
            ))
            .child(caret(rect, left, focused));
    }
    if let Some(range) = view
        .selection
        .as_ref()
        .filter(|range| range.end <= query.len())
    {
        let from = left + width(&query[..range.start]);
        let to = left + width(&query[..range.end]);
        area = area.child(panel(
            UiRect::new(from, rect.top + 6.0, to, rect.bottom - 6.0),
            VisualStyle::filled(mix(c.surface, c.accent, 0.4)),
        ));
    }
    area.child(text(
        UiRect::new(left, rect.top, left + width(query) + 4.0, rect.bottom),
        query.to_owned(),
        theme::sans(c.text_bright, SIZE),
    ))
    .child(caret(rect, left + caret_x, focused))
}

/// The bar at `x`, when the field has the keys.
fn caret(rect: UiRect, x: f32, focused: bool) -> Element {
    let bar = if focused {
        UiRect::new(x, rect.top + 8.0, x + 1.5, rect.bottom - 8.0)
    } else {
        UiRect::new(x, rect.top, x, rect.top)
    };
    panel(bar, VisualStyle::filled(theme::c().accent)).into()
}
