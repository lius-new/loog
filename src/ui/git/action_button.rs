//! Compact text actions shared by Git section headers and branch rows.
use crate::ui::components::button::{self, Kind};
use crate::ui::theme;
use lgui::core::PointerButton;
use lgui::prelude::{Element, UiRect};

pub(crate) fn width(label: &str) -> f32 {
    crate::ui::tabs::measure(label, theme::SMALL, 400) + 16.0
}

pub(crate) fn render(
    rect: UiRect,
    key: String,
    label: &'static str,
    name: String,
    on_click: impl Fn() + Send + Sync + 'static,
) -> Element {
    button::text(rect, label, Kind::Compact)
        .key(key)
        .name(name)
        .on_click(move |cx| {
            cx.stop_propagation();
            on_click();
        })
        // A press on the button must not start a drag or selection of its row.
        .on_pointer_down_with_button(|cx, _, button| {
            if button == PointerButton::Left {
                cx.stop_propagation();
            }
        })
}
