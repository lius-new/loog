//! What the component modules share.

use std::sync::Arc;

use lgui::core::{
    CursorIcon, EventPolicy, SemanticRole, Semantics, TextStyle, UiElement, UiEventContext,
};
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, text};

use crate::ui::theme;

/// What a component tells its caller.
pub(crate) type On<T> = Arc<dyn Fn(T) + Send + Sync>;

pub(crate) const RADIUS: f32 = 4.0;
pub(crate) const ROW: f32 = 26.0;

pub(crate) fn centered(mut style: TextStyle) -> TextStyle {
    style.align = TextAlign::Center;
    style
}

pub(crate) fn label_text(rect: UiRect, value: impl Into<String>) -> Element {
    text(
        rect,
        value.into(),
        theme::sans(theme::c().text_soft, theme::UI_SIZE),
    )
    .into()
}

pub(crate) fn muted_text(rect: UiRect, value: impl Into<String>) -> Element {
    text(
        rect,
        value.into(),
        theme::sans(theme::c().text_dim, theme::SMALL + 1.0),
    )
    .into()
}

/// A container that only says what it is.
pub(crate) fn region(rect: UiRect, role: SemanticRole, name: impl Into<String>) -> Element {
    Element::new(move |cx| {
        UiElement::panel(cx.id, rect, VisualStyle::default()).children(cx.children)
    })
    .semantics(Semantics::new(role).name(name.into()))
}

/// A filled area that takes a click, and Enter or Space once focused.
pub(crate) fn hit(
    element: Element,
    on_click: impl Fn(&mut UiEventContext) + Send + Sync + 'static,
) -> Element {
    element
        .event_policy(EventPolicy::INTERACTIVE)
        .interaction(lgui::core::InteractionRole::Button)
        .cursor(CursorIcon::Pointer)
        .on_click(on_click)
}

pub(crate) fn icon(rect: UiRect, key: &'static str, color: lgui::prelude::Color) -> Element {
    let slot = theme::icon_rect(rect);
    Element::new(move |cx| {
        UiElement::icon(cx.id, slot, key).icon_style(lgui::core::IconStyle::new(color))
    })
}
