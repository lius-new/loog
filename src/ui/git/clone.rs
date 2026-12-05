//! Modal repository URL prompt used by the Explorer empty state.

use lgui::core::{
    CursorIcon, EventPolicy, KeyState, LogicalKey, NamedKey, SemanticRole, Semantics, UiElement,
    UiFocusHandle, UiId,
};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};

use crate::ui::git::commands::{Binding, Command};
use crate::ui::theme;

pub(crate) const CARD_W: f32 = 480.0;
pub(crate) const CARD_H: f32 = 188.0;
pub(crate) const INPUT_CHAR_W: f32 = 7.2;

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

    let (input, caret) = url_input(input_rect, &snapshot, &state, input_focus, input_id);
    root = root.child(input);
    let placeholder = snapshot.ui.clone_url.is_empty();
    if snapshot.ui.clone_input_focused && !snapshot.model.cloning() && !placeholder {
        root = root.child(panel(caret, VisualStyle::filled(theme::c().text)));
    }
    if let Some(error) = snapshot.ui.clone_error.as_ref() {
        root = root.child(text(
            UiRect::new(
                card.left + 20.0,
                card.top + 103.0,
                card.right - 20.0,
                card.top + 121.0,
            ),
            error.clone(),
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
            app.ui.clone_input_focused = false;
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
    .into()
}

/// The URL field, and the rect where its caret is drawn.
fn url_input(
    input_rect: UiRect,
    snapshot: &crate::ui::git::state::GitPanelState,
    state: &Binding,
    input_focus: UiFocusHandle,
    input_id: UiId,
) -> (Element, UiRect) {
    let available_chars = ((input_rect.width() - 22.0) / INPUT_CHAR_W).floor() as usize;
    let display_value = visible_tail(&snapshot.ui.clone_url, available_chars);
    let display_len = display_value.chars().count();
    let placeholder = snapshot.ui.clone_url.is_empty();
    let label = if placeholder {
        "https://github.com/owner/repository.git".to_owned()
    } else {
        display_value
    };
    let input_style = match (&snapshot.ui.clone_error, snapshot.ui.clone_input_focused) {
        (Some(_), _) => theme::c().error,
        (None, true) => theme::c().accent,
        (None, false) => theme::c().border,
    };
    let semantics = url_semantics(snapshot);

    let click_focus = input_focus;
    let caret_x =
        (input_rect.left + 10.0 + display_len as f32 * INPUT_CHAR_W).min(input_rect.right - 10.0);
    let ime_rect = UiRect::new(
        caret_x,
        input_rect.top + 8.0,
        caret_x + 1.0,
        input_rect.bottom - 7.0,
    );
    let input = Element::new(move |cx| {
        UiElement::panel(
            input_id,
            input_rect,
            VisualStyle::filled(theme::c().bg).radius(4.0),
        )
        .ime_cursor_rect(ime_rect)
        .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(semantics)
    .cursor(if snapshot.model.cloning() {
        CursorIcon::NotAllowed
    } else {
        CursorIcon::Text
    })
    .on_click(move || click_focus.focus());
    let input = with_url_editing(input, state)
        .child(input_border(input_rect, input_style))
        .child(text(
            UiRect::new(
                input_rect.left + 10.0,
                input_rect.top,
                input_rect.right - 10.0,
                input_rect.bottom,
            ),
            label,
            theme::mono(
                if placeholder {
                    theme::c().text_faint
                } else {
                    theme::c().text
                },
                theme::UI_SIZE,
            ),
        ));
    (input, ime_rect)
}

/// The one-pixel frame around the field, in one layer.
fn input_border(rect: UiRect, color: lgui::prelude::Color) -> Element {
    let side = |left, top, right, bottom| {
        panel(
            UiRect::new(left, top, right, bottom),
            VisualStyle::filled(color),
        )
    };
    lgui::prelude::group(rect)
        .child(side(rect.left, rect.top, rect.right, rect.top + 1.0))
        .child(side(rect.left, rect.bottom - 1.0, rect.right, rect.bottom))
        .child(side(rect.left, rect.top, rect.left + 1.0, rect.bottom))
        .child(side(rect.right - 1.0, rect.top, rect.right, rect.bottom))
        .into()
}

/// Typing, pasting and Backspace edit the URL unless a clone is running.
fn with_url_editing(input: Element, state: &Binding) -> Element {
    let field_state = state.clone();
    let key_state = state.clone();
    let change_state = state.clone();
    let focus_state = state.clone();
    let blur_state = state.clone();
    input
        .on_input(move |cx, input| {
            if !input.is_empty() {
                let input = input.replace(['\r', '\n'], "");
                field_state.update(move |app| {
                    if !app.model.cloning() {
                        app.ui.clone_url.push_str(&input);
                        app.ui.clone_error = None;
                    }
                });
                cx.stop_propagation();
            }
        })
        .on_change(move |_cx, value| {
            let value = value.unwrap_or_default().replace(['\r', '\n'], "");
            change_state.update(move |app| {
                if !app.model.cloning() {
                    app.ui.clone_url = value;
                    app.ui.clone_error = None;
                }
            });
        })
        .on_key_down(move |cx, event| {
            if event.state != KeyState::Down {
                return;
            }
            // Enter and Esc arrive as `dialog::` actions (see `perform`).
            if event.key == LogicalKey::Named(NamedKey::Backspace) {
                key_state.update(|app| {
                    if !app.model.cloning() {
                        app.ui.clone_url.pop();
                        app.ui.clone_error = None;
                    }
                });
                cx.prevent_default();
                cx.stop_propagation();
            }
        })
        .on_focus(move |_cx| focus_state.update(|app| app.ui.clone_input_focused = true))
        .on_blur(move |_cx| blur_state.update(|app| app.ui.clone_input_focused = false))
}

fn url_semantics(snapshot: &crate::ui::git::state::GitPanelState) -> Semantics {
    let mut semantics = Semantics::new(SemanticRole::TextInput)
        .name("Repository URL")
        .value(snapshot.ui.clone_url.clone());
    semantics.state.disabled = snapshot.model.cloning();
    semantics.state.invalid = snapshot.ui.clone_error.is_some();
    semantics.text.character_count = Some(snapshot.ui.clone_url.chars().count());
    semantics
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
        .into()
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
    let can_clone = !snapshot.model.cloning() && !snapshot.ui.clone_url.trim().is_empty();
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
    .into()
}

pub(crate) fn centered(mut style: lgui::prelude::TextStyle) -> lgui::prelude::TextStyle {
    style.align = lgui::prelude::TextAlign::Center;
    style
}

pub(crate) fn visible_tail(value: &str, max_chars: usize) -> String {
    let count = value.chars().count();
    if count <= max_chars {
        return value.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    format!("…{}", value.chars().skip(count - keep).collect::<String>())
}
