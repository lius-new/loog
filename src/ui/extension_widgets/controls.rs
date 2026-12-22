//! A node drawn as one of the application's controls (`loog:ui/controls`).

use super::*;
use crate::features::extensions::ui::{ButtonRole, CheckState, ControlRole as Role};
use crate::ui::components::button::{self, Kind as ButtonKind};
use crate::ui::components::toggle::{self, Check};
use crate::ui::components::{display, divider, loading_indicator};
use lgui::prelude::{Element, UiRect};

/// The width and height a control takes when the extension asks for neither.
pub(super) fn size(role: Role, label: &str) -> (f32, f32) {
    let text = crate::ui::tabs::measure(label, theme::SMALL, 400);
    match role {
        Role::Button(_) => (
            crate::ui::tabs::measure(label, theme::UI_SIZE, 600) + 24.0,
            28.0,
        ),
        Role::Checkbox(_) | Role::Radio(_) => (22.0, 22.0),
        Role::Switch(_) => (32.0, 18.0),
        Role::Badge => (text + 12.0, 18.0),
        Role::KeyCap => ((text + 10.0).max(18.0), 18.0),
        Role::Progress(_) => (120.0, 4.0),
        Role::Spinner => (16.0, 16.0),
        Role::Separator => (120.0, 1.0),
    }
}

pub(super) fn element(node: &Arc<Node>, sink: &Sink, rect: UiRect) -> Element {
    let p = &node.properties;
    let Some(control) = p.control else {
        return lgui::prelude::group(rect);
    };
    let enabled = control.enabled;
    let shown = p.text.clone().unwrap_or_default();
    let name = p.label.clone().unwrap_or_else(|| shown.clone());
    let key = node.origin.public_id().to_string();
    let click = {
        let (sink, origin) = (sink.clone(), node.origin.clone());
        move |cx: &mut UiEventContext| {
            cx.stop_propagation();
            sink(origin.clone(), Payload::Click);
        }
    };
    let colors = theme::c();
    // A drawn control that is only clicked through here.
    let clickable = |element: Element| {
        if !enabled {
            return element;
        }
        element
            .interaction(InteractionRole::Button)
            .cursor(CursorIcon::Pointer)
            .on_click(click.clone())
    };
    match control.role {
        Role::Button(role) => {
            let kind = match role {
                ButtonRole::Primary => ButtonKind::Primary,
                ButtonRole::Destructive => ButtonKind::Destructive,
                ButtonRole::Secondary => ButtonKind::Secondary,
                ButtonRole::Compact => ButtonKind::Compact,
                ButtonRole::Quiet => ButtonKind::Quiet,
            };
            button::text(rect, shown, kind)
                .key(key)
                .name(name)
                .enabled(enabled)
                .on_click(click.clone())
        }
        Role::Checkbox(state) => {
            let state = match state {
                CheckState::Off => Check::Off,
                CheckState::On => Check::On,
                CheckState::Partial => Check::Partial,
            };
            toggle::checkbox(key, rect, name, state)
                .enabled(enabled)
                .on_toggle(click.clone())
        }
        Role::Switch(on) => clickable(toggle::switch(rect, on, name)),
        Role::Radio(on) => clickable(toggle::radio(rect, on, name)),
        Role::Badge => display::chip(rect, shown, colors.text_soft, colors.active_line),
        Role::KeyCap => display::key_cap(rect, shown),
        Role::Progress(done) => display::progress(rect, done, name),
        Role::Spinner => loading_indicator::render(rect, colors.accent, key),
        Role::Separator => divider::middle(rect),
    }
}
