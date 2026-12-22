//! The commit composer: message input, options and the primary action buttons.

use super::*;
use crate::features::localization::tr;
use crate::ui::components::button::{self, Kind};

pub(crate) fn commit_input(
    rect: UiRect,
    state: Binding,
    focus: UiFocusHandle,
    id: UiId,
) -> Element {
    let app = state.get();
    let placeholder = if app.ui.commit_amend {
        tr("Amend message (empty keeps it)")
    } else {
        tr("Write a commit message…")
    };
    crate::ui::components::input::render_portable(
        rect,
        id,
        focus,
        InputBinding::new_access(
            state.panel.clone(),
            commit_input_state,
            commit_input_state_mut,
        ),
        AccessInputOptions {
            label: tr("Commit message"),
            placeholder,
            style: InputStyle {
                text: theme::sans(theme::c().text, 12.0),
                placeholder: theme::sans(theme::c().text_ghost, 12.0),
                caret: theme::c().text,
                selection: theme::c().accent,
            },
            on_submit: None,
            on_cancel: None,
            on_blur: None,
        },
        // Center the idle line; focus or content restores multiline editing immediately.
        commit_expanded(&app.ui),
    )
}

pub(crate) fn commit_input_state(app: &GitPanelState) -> &InputState {
    &app.ui.commit_input
}

pub(crate) fn commit_input_state_mut(app: &mut GitPanelState) -> &mut InputState {
    &mut app.ui.commit_input
}

/// Opens the commit options menu: amend, sign-off and undo.
pub(crate) fn commit_options_button(rect: UiRect, state: Binding, enabled: bool) -> Element {
    let app = state.get();
    let open = app
        .ui
        .menu
        .as_ref()
        .is_some_and(|menu| menu.target == GitMenuTarget::Submit);
    // Amend and sign-off stay visible while the menu is closed.
    let click_state = state.clone();
    let style = if open {
        VisualStyle::filled(theme::c().active_line)
    } else {
        VisualStyle::filled(theme::c().accent).alpha(if enabled { 255 } else { DISABLED_ALPHA })
    };
    let chevron = crate::ui::drawer::drawer_icon(
        "git-commit-options-icon",
        "chevron-down",
        theme::icon_rect(rect),
        if enabled {
            theme::c().on_accent
        } else {
            theme::c().text_soft
        },
    );
    button::face(rect, "Commit options", style, style, [chevron], move |_| {
        click_state.update(|app| {
            app.ui.menu = Some(GitMenu {
                pos: (rect.left, rect.top),
                target: GitMenuTarget::Submit,
                hover: None,
            });
        });
    })
    .key("git-commit-options")
}

pub(crate) fn commit_button(rect: UiRect, state: Binding, store: Snapshot) -> Element {
    let app = state.get();
    let reason = crate::ui::git::drawer::commit_reason(&app, &store.get());
    let amend = app.ui.commit_amend;
    let click_state = state.clone();
    primary_button(
        rect,
        &state,
        PrimaryButton {
            key: "git-commit-button",
            label: if amend { tr("Amend") } else { tr("Commit") },
            name: if amend {
                tr("Amend last commit")
            } else {
                tr("Commit changes")
            },
            reason,
        },
        move || {
            click_state.dispatch(Command::Commit);
        },
    )
}

/// The button that finishes an operation in progress: Continue, or End for a
/// bisect.
pub(crate) fn operation_button(
    rect: UiRect,
    state: Binding,
    label: &'static str,
    continues: bool,
    reason: Option<&'static str>,
) -> Element {
    let tracked = state.clone();
    primary_button(
        rect,
        &tracked,
        PrimaryButton {
            key: "git-operation-button",
            label,
            name: label,
            reason,
        },
        move || {
            state.dispatch(if continues {
                Command::ContinueOperation
            } else {
                Command::RequestAbort
            });
        },
    )
}

pub(crate) struct PrimaryButton {
    pub(super) key: &'static str,
    pub(super) label: &'static str,
    pub(super) name: &'static str,
    /// Why it cannot be used now; `None` when it can.
    pub(super) reason: Option<&'static str>,
}

pub(super) fn primary_button(
    rect: UiRect,
    state: &Binding,
    button: PrimaryButton,
    on_click: impl Fn() + Send + Sync + 'static,
) -> Element {
    let PrimaryButton {
        key,
        label,
        name,
        reason,
    } = button;
    let mut control = button::text(rect, label, Kind::Primary)
        .key(key)
        .name(name)
        .enabled(reason.is_none())
        .size(12.0)
        .square();
    if let Some(reason) = reason {
        control = control.description(reason);
    }
    // Hovering it also dismisses whatever hover card is open.
    crate::ui::git::hover::track(control.on_click(move |_| on_click()), state, key.to_owned())
}

/// Change-section indices in `RepositoryPresentation::sections`, plus stable
/// identifiers used by `git_collapsed_sections` for the bottom detail sections.
pub const CONFLICTS: u8 = 0;
pub const STAGED: u8 = 1;
pub const UNSTAGED: u8 = 2;
pub const UNTRACKED: u8 = 3;
/// Listed after the change sections; its rows come from the snapshot.
pub const STASHES: u8 = 4;
/// The recent commits, last in the drawer.
pub const HISTORY: u8 = 5;
pub const WORKTREES: u8 = 6;
pub const TAGS: u8 = 7;
/// The single section holding every change in the drawer.
pub const CHANGES: u8 = 8;
