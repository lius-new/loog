//! A modal dialog: the scrim over the window, the card on it, its title, and the
//! rule that no key gets past it.
//!
//! What Enter and Escape do is the application's: the dialog owns keyboard focus
//! while it is open and the keymap turns them into `dialog::` actions.

use lgui::core::{
    EventPolicy, KeyboardEvent, SemanticRole, Semantics, UiElement, UiEventContext, UiId,
};
use lgui::prelude::{Element, UiRect, VisualStyle, text};

use crate::ui::theme;

/// How dark the window behind the card is.
const SCRIM: u8 = 214;
const RADIUS: f32 = 8.0;
/// The card sits above the middle: this share of the spare height is over it.
const ABOVE: f32 = 0.36;
/// How close to the window's sides a narrow window lets the card come.
const SIDE_MARGIN: f32 = 16.0;
/// The space between the card's edge and its content.
pub(crate) const INSET: f32 = 22.0;

/// Where a card of this size goes in `viewport`.
pub(crate) fn card_rect(viewport: UiRect, width: f32, height: f32) -> UiRect {
    let width = width.min((viewport.width() - SIDE_MARGIN * 2.0).max(0.0));
    let left = viewport.left + (viewport.width() - width) / 2.0;
    let top = viewport.top + (viewport.height() - height).max(0.0) * ABOVE;
    UiRect::new(left, top, left + width, top + height)
}

/// A strip of the card inside its margins, `top` and `bottom` measured from the
/// card's top edge.
pub(crate) fn line(card: UiRect, top: f32, bottom: f32) -> UiRect {
    UiRect::new(
        card.left + INSET,
        card.top + top,
        card.right - INSET,
        card.top + bottom,
    )
}

/// The heading at the top of the card.
pub(crate) fn title(card: UiRect, label: impl Into<String>) -> Element {
    text(
        line(card, 20.0, 42.0),
        label.into(),
        theme::sans_semibold(theme::c().text_bright, 15.0),
    )
    .into()
}

/// The scrim and the empty card. `id` is the node the application focuses; every
/// key that reaches the dialog stops there.
pub(crate) fn frame(viewport: UiRect, id: UiId, name: impl Into<String>, card: UiRect) -> Element {
    frame_handling(viewport, id, name, card, |_, _| {})
}

/// A [`frame`] that looks at each key before stopping it.
pub(crate) fn frame_handling(
    viewport: UiRect,
    id: UiId,
    name: impl Into<String>,
    card: UiRect,
    on_key: impl Fn(&mut UiEventContext, &KeyboardEvent) + Send + Sync + 'static,
) -> Element {
    let scrim = VisualStyle::filled(theme::c().bg).alpha(SCRIM);
    Element::new(move |cx| UiElement::panel(id.clone(), viewport, scrim).children(cx.children))
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics(Semantics::new(SemanticRole::Dialog).name(name.into()))
        .on_key_down(move |cx, event| {
            on_key(cx, &event);
            cx.prevent_default();
            cx.stop_propagation();
        })
        .child(theme::bordered(
            card,
            theme::c().sidebar,
            theme::c().border,
            RADIUS,
            1.0,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_sits_above_the_middle_and_stays_inside_a_narrow_window() {
        let wide = card_rect(UiRect::new(0.0, 0.0, 1000.0, 800.0), 500.0, 200.0);
        assert_eq!((wide.left, wide.right), (250.0, 750.0));
        assert!((wide.top - 216.0).abs() < 0.01);
        assert!((wide.height() - 200.0).abs() < 0.01);
        let narrow = card_rect(UiRect::new(0.0, 0.0, 300.0, 100.0), 500.0, 200.0);
        assert_eq!(narrow, UiRect::new(16.0, 0.0, 284.0, 200.0));
    }
}
