//! Modal repository URL prompt used by the Explorer empty state.

use std::sync::Arc;

use lgui::core::{CursorIcon, EventPolicy, UiFocusHandle, UiId};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};

use crate::ui::components::input::{
    self, AccessInputOptions, InputBinding, InputState, InputStyle,
};
use crate::ui::git::commands::{Binding, Command};
use crate::ui::git::state::GitPanelState;
use crate::ui::theme;

pub(crate) const CARD_W: f32 = 480.0;
pub(crate) const CARD_H: f32 = 188.0;

pub fn render(
    viewport: UiRect,
    state: Binding,
    input_focus: UiFocusHandle,
    input_id: UiId,
) -> Element {
    let snapshot = state.get();
    let cx = viewport.left + viewport.width() / 2.0;
    let top = viewport.top + (viewport.height() - CARD_H) * 0.34;
    let card = UiRect::new(cx - CARD_W / 2.0, top, cx + CARD_W / 2.0, top + CARD_H);
    let input_rect = UiRect::new(
        card.left + 20.0,
        card.top + 65.0,
        card.right - 20.0,
        card.top + 99.0,
    );

    let mut root = panel(viewport, VisualStyle::filled(theme::c().bg).alpha(214))
        .event_policy(EventPolicy::INTERACTIVE)
        .child(theme::bordered(
            card,
            theme::c().sidebar,
            theme::c().border,
            8.0,
            1.0,
        ))
        .child(heading(card))
        .child(subtitle(card))
        .child(close_button(card, &state, snapshot.model.cloning()));

    root = root.child(url_input(input_rect, &snapshot, &state, input_focus, input_id));
    if let Some(error) = snapshot.ui.clone_error_shown() {
        root = root.child(text(
            UiRect::new(
                card.left + 20.0,
                card.top + 103.0,
                card.right - 20.0,
                card.top + 121.0,
            ),
            error.to_owned(),
            theme::sans(theme::c().error, theme::SMALL),
        ));
    }
    root.child(cancel_button(card, &state, snapshot.model.cloning()))
        .child(clone_button(card, state, &snapshot))
}

fn heading(card: UiRect) -> Element {
    text(
        UiRect::new(
            card.left + 20.0,
            card.top + 17.0,
            card.right - 48.0,
            card.top + 40.0,
        ),
        "Clone Repository",
        theme::sans_semibold(theme::c().text_bright, 15.0),
    )
    .into()
}

fn subtitle(card: UiRect) -> Element {
    text(
        UiRect::new(
            card.left + 20.0,
            card.top + 40.0,
            card.right - 20.0,
            card.top + 58.0,
        ),
        "Enter a Git repository URL, then choose its destination folder.",
        theme::sans(theme::c().text_dim, theme::SMALL),
    )
    .into()
}

/// Closes the dialog unless a clone is running.
fn dismiss(state: &Binding) {
    state.update(|app| {
        if !app.model.cloning() {
            app.ui.clone_visible = false;
            app.ui.clone_input.focused = false;
            app.ui.clone_error = None;
        }
    });
}

fn blocked_cursor(cloning: bool) -> CursorIcon {
    if cloning {
        CursorIcon::NotAllowed
    } else {
        CursorIcon::Pointer
    }
}

fn close_button(card: UiRect, state: &Binding, cloning: bool) -> Element {
    let close_state = state.clone();
    panel(
        UiRect::new(
            card.right - 38.0,
            card.top + 8.0,
            card.right - 8.0,
            card.top + 38.0,
        ),
        VisualStyle::default().radius(4.0),
    )
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(blocked_cursor(cloning))
    .on_click(move || dismiss(&close_state))
    .child(crate::ui::drawer::drawer_icon(
        "clone-dialog.close",
        "close",
        theme::icon_rect(UiRect::new(
            card.right - 29.0,
            card.top + 17.0,
            card.right - 17.0,
            card.top + 29.0,
        )),
        theme::c().text_dim,
    ))
}

/// The URL field: the shared single-line input inside a one-pixel frame.
///
/// Editing, selection, caret blinking and text measurement all come from
/// [`input::render_access`]; only the frame colour and Enter/Esc are local.
fn url_input(
    input_rect: UiRect,
    snapshot: &crate::ui::git::state::GitPanelState,
    state: &Binding,
    input_focus: UiFocusHandle,
    input_id: UiId,
) -> Element {
    let frame = if snapshot.ui.clone_error_shown().is_some() {
        theme::c().error
    } else if snapshot.ui.clone_input.focused {
        theme::c().accent
    } else {
        theme::c().border
    };
    let submit_state = state.clone();
    let cancel_state = state.clone();
    let field = UiRect::new(
        input_rect.left + 4.0,
        input_rect.top + 1.0,
        input_rect.right - 4.0,
        input_rect.bottom - 1.0,
    );
    lgui::prelude::group(input_rect)
        .child(theme::bordered(
            input_rect,
            theme::c().bg,
            frame,
            4.0,
            1.0,
        ))
        .child(
            input::render_access(
                field,
                input_id,
                input_focus,
                InputBinding::new_access(state.panel.clone(), clone_input, clone_input_mut),
                AccessInputOptions {
                    label: "Repository URL",
                    placeholder: "https://github.com/owner/repository.git",
                    style: InputStyle {
                        text: theme::mono(theme::c().text, theme::UI_SIZE),
                        placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                        caret: theme::c().text,
                        selection: theme::c().selection,
                    },
                    on_submit: Some(Arc::new(move || {
                        submit_state.dispatch(Command::CloneRepository);
                    })),
                    on_cancel: Some(Arc::new(move || dismiss(&cancel_state))),
                    on_blur: None,
                },
            )
            .cursor(if snapshot.model.cloning() {
                CursorIcon::NotAllowed
            } else {
                CursorIcon::Text
            }),
        )
}

fn clone_input(app: &GitPanelState) -> &InputState {
    &app.ui.clone_input
}

fn clone_input_mut(app: &mut GitPanelState) -> &mut InputState {
    &mut app.ui.clone_input
}

fn cancel_button(card: UiRect, state: &Binding, cloning: bool) -> Element {
    let cancel_rect = UiRect::new(
        card.right - 190.0,
        card.bottom - 43.0,
        card.right - 112.0,
        card.bottom - 13.0,
    );
    let cancel_state = state.clone();
    theme::bordered(cancel_rect, theme::c().sidebar, theme::c().border, 4.0, 1.0)
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(blocked_cursor(cloning))
        .on_click(move || dismiss(&cancel_state))
        .child(text(
            cancel_rect,
            "Cancel",
            centered(theme::sans(theme::c().text_soft, theme::UI_SIZE)),
        ))
}

fn clone_button(
    card: UiRect,
    state: Binding,
    snapshot: &crate::ui::git::state::GitPanelState,
) -> Element {
    let clone_rect = UiRect::new(
        card.right - 104.0,
        card.bottom - 43.0,
        card.right - 20.0,
        card.bottom - 13.0,
    );
    let can_clone = !snapshot.model.cloning() && !snapshot.ui.clone_input.text().trim().is_empty();
    panel(
        clone_rect,
        VisualStyle::filled(if can_clone {
            theme::c().accent
        } else {
            theme::c().text_ghost
        })
        .radius(4.0),
    )
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(if can_clone {
        CursorIcon::Pointer
    } else {
        CursorIcon::NotAllowed
    })
    .on_click(move || {
        if can_clone {
            state.dispatch(Command::CloneRepository);
        }
    })
    .child(text(
        clone_rect,
        if snapshot.model.cloning() {
            "Cloning..."
        } else {
            "Clone"
        },
        centered(theme::sans_semibold(theme::c().text_bright, theme::UI_SIZE)),
    ))
}

pub(crate) fn centered(mut style: lgui::prelude::TextStyle) -> lgui::prelude::TextStyle {
    style.align = lgui::prelude::TextAlign::Center;
    style
}
