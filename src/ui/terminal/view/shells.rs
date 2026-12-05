//! The shell picker menu.
use super::*;

pub(crate) fn shell_menu(
    instance_rect: UiRect,
    bounds: UiRect,
    state: Binding,
    focus: UiFocusHandle,
) -> Element {
    let frame = state.get();
    let options = frame.shell_options;
    let space = (bounds.bottom - instance_rect.bottom).max(instance_rect.top - bounds.top);
    let visible = (((space - 12.0) / menu::ITEM_H).floor() as usize)
        .clamp(1, 7)
        .min(options.len().max(1));
    let offset = state
        .get()
        .ui
        .terminal_shell_scroll
        .min(options.len().saturating_sub(visible));
    let height = menu::PAD * 2.0 + menu::ITEM_H * options.len().min(visible).max(1) as f32;
    let top = if instance_rect.bottom + 4.0 + height <= bounds.bottom {
        instance_rect.bottom + 4.0
    } else {
        (instance_rect.top - 4.0 - height).max(bounds.top)
    };
    let width = menu::MENU_W.min(bounds.width().max(0.0));
    let left =
        (instance_rect.right - width).clamp(bounds.left, (bounds.right - width).max(bounds.left));
    let menu_rect = UiRect::new(left, top, left + width, top + height);
    let mut menu = menu::card(menu_rect);
    let scroll_state = state.clone();
    let max_offset = options.len().saturating_sub(visible);
    let dismiss_state = state.clone();
    menu = menu
        .event_policy(EventPolicy::INTERACTIVE)
        // A press anywhere else closes the menu. The chevron button toggles it
        // itself, so it is left out or its press would close and reopen it.
        .on_outside_pointer(move |_, pointer, _| {
            if !instance_rect.contains(pointer.point) {
                dismiss_state
                    .ui
                    .update(|app| app.terminal_shell_menu = false);
            }
        })
        .on_wheel(move |cx, delta| {
            let step = delta.y.abs().ceil().max(1.0) as usize;
            scroll_state.ui.update(|app| {
                app.terminal_shell_scroll = if delta.y > 0.0 {
                    offset.saturating_sub(step)
                } else {
                    offset.saturating_add(step).min(max_offset)
                }
            });
            cx.stop_propagation();
        });
    for (index, option) in options.iter().skip(offset).take(visible).enumerate() {
        menu = menu.child(shell_option_row(menu_rect, index, option, &state, &focus));
    }
    menu::clear_hover_on_move(menu, &state)
}

/// One selectable shell in the picker menu.
pub(super) fn shell_option_row(
    menu_rect: UiRect,
    index: usize,
    option: &crate::features::terminal::profiles::ShellOption,
    state: &Binding,
    focus: &UiFocusHandle,
) -> Element {
    let frame = state.get();
    let shell = option.kind;
    let top = menu_rect.top + menu::PAD + index as f32 * menu::ITEM_H;
    let row = UiRect::new(
        menu_rect.left + 1.0,
        top,
        menu_rect.right - 1.0,
        top + menu::ITEM_H,
    );
    let row_state = state.clone();
    let row_focus = focus.clone();
    let available = option.available();
    let label = ellipsize(
        &format!(
            "{}{}",
            option.name,
            if available { "" } else { " (unavailable)" }
        ),
        (row.width() - 20.0).max(0.0),
        theme::UI_SIZE,
        400,
    );
    let item = menu::menu_row(
        row,
        menu::Row {
            label: &label,
            key: format!("terminal-shell-{shell:?}"),
            enabled: available,
            mark: None,
            current: frame.ui.terminal_shell_selection == Some(shell),
        },
        state,
        frame.ui.terminal_menu_hover.as_deref(),
    );
    let item = if available {
        item.on_click(move || {
            row_state.ui.update(|app| {
                app.terminal_shell_selection = Some(shell);
                app.terminal_shell_menu = false;
            });
            row_focus.focus();
        })
    } else {
        item
    };

    item
}
