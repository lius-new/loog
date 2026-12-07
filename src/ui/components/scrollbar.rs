//! Shared overlay scrollbar colors and dimensions for editors and drawers.

use lgui::core::{CursorIcon, UiElement};
use lgui::prelude::{Element, UiRect, VisualStyle};

use crate::ui::theme;

pub const SIZE: f32 = 12.0;
pub const INSET: f32 = 2.0;
pub const MIN_THUMB_LENGTH: f32 = 28.0;

/// The track stays transparent, even on hover, so it never covers content.
pub fn track(rect: UiRect) -> Element {
    Element::new(move |cx| {
        UiElement::panel(cx.id, rect, VisualStyle::default()).children(cx.children)
    })
    .cursor(CursorIcon::Default)
}

/// Idle thumb opacity: a faint block over the content, as in VS Code.
const THUMB_ALPHA: u8 = 0x50;
/// Thumb opacity while it is pressed or dragged. Hovering changes nothing.
const THUMB_PRESSED_ALPHA: u8 = 0xa0;

/// A scrollbar thumb with two states: idle and pressed.
pub fn thumb(rect: UiRect) -> Element {
    thumb_with_radius(rect, 2.0)
}

/// How thick the thumb of a scrollbar inside a card is. A card's code is small,
/// and a 12 px bar under one line of it reads as a second, heavier line.
pub const SLIM_THICKNESS: f32 = 4.0;
/// Opacity of a slim thumb the pointer is over.
const THUMB_HOVER_ALPHA: u8 = 0x78;

/// A thumb with three states: idle, hovered and pressed. `dragging` keeps it in
/// the pressed state for as long as its owner is dragging it, wherever the
/// pointer has moved to.
pub fn slim_thumb(rect: UiRect, dragging: bool) -> Element {
    Element::new(move |cx| {
        let flags = cx.context.interaction_flags(&cx.id);
        let alpha = if dragging || flags.pressed {
            THUMB_PRESSED_ALPHA
        } else if flags.hovered {
            THUMB_HOVER_ALPHA
        } else {
            THUMB_ALPHA
        };
        let style = VisualStyle::filled(theme::c().text_dim)
            .alpha(alpha)
            .radius(SLIM_THICKNESS / 2.0);
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .cursor(CursorIcon::Default)
}

/// The same two-state thumb with square corners, for the editor.
pub fn square_thumb(rect: UiRect) -> Element {
    thumb_with_radius(rect, 0.0)
}

/// A thumb that stays mounted while hidden, so it leaves in one repaint.
pub fn thumb_shown(rect: UiRect, shown: bool) -> Element {
    thumb_with_radius_shown(rect, 2.0, shown)
}

fn thumb_with_radius(rect: UiRect, radius: f32) -> Element {
    thumb_with_radius_shown(rect, radius, true)
}

fn thumb_with_radius_shown(rect: UiRect, radius: f32, shown: bool) -> Element {
    Element::new(move |cx| {
        let alpha = if !shown {
            0
        } else if cx.context.interaction_flags(&cx.id).pressed {
            THUMB_PRESSED_ALPHA
        } else {
            THUMB_ALPHA
        };
        let style = VisualStyle::filled(theme::c().text_dim)
            .alpha(alpha)
            .radius(radius);
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .cursor(CursorIcon::Default)
}
