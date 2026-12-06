//! Which control of the history panes is under the pointer.
//!
//! A control that highlights from `interaction_flags` marks the whole owning
//! component dirty on every crossing, which reruns everything inside it. These
//! controls write one key into the Git UI state instead, only when it changes,
//! and draw from that value.

use lgui::core::UiEventKind;
use lgui::prelude::Element;

use crate::ui::git::commands::Binding;

/// Writes the hovered control only when it changes, so moving within one costs nothing.
pub(crate) fn set(state: &Binding, next: Option<String>) {
    state.try_update(move |app| {
        if app.ui.control_hover == next {
            return false;
        }
        app.ui.control_hover = next;
        true
    });
}

/// Highlights `key` while the pointer is over `control`. The move stops here, so
/// the clearing of the surrounding pane only runs for moves over no control.
pub(crate) fn track(control: Element, state: &Binding, key: String) -> Element {
    let state = state.clone();
    control.on_event(UiEventKind::PointerMove, move |cx, _| {
        set(&state, Some(key.clone()));
        cx.stop_propagation();
    })
}

/// Drops the highlight when the pointer moves over the pane but not over a control.
pub(crate) fn clear_on_move(pane: Element, state: &Binding) -> Element {
    let state = state.clone();
    pane.on_event(UiEventKind::PointerMove, move |_, _| set(&state, None))
}

/// Whether `hover` is `key`.
pub(crate) fn is(hover: Option<&str>, key: &str) -> bool {
    hover == Some(key)
}
