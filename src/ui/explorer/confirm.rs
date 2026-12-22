//! Confirmation for irreversible file operations, outside the tree layout.
use super::commands::{Command, Commands, EditInput};
use super::state::ExplorerPanelState;
use crate::features::localization::{tr, tr_with};
use crate::ui::components::button::{self, Kind};
use crate::ui::components::dialog;
use crate::ui::components::input::{self, AccessInputOptions, InputBinding, InputStyle};
use crate::ui::components::state_access::StateAccess;
use crate::ui::theme;
use lgui::core::UiId;
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};
use std::sync::Arc;

pub fn visible(panel: &ExplorerPanelState) -> bool {
    super::source::deletion_name(panel).is_some()
}

/// A Cancel or Delete button in the dialog's bottom-right corner.
fn dialog_button(
    card: UiRect,
    (label, offset, action, kind): (&'static str, f32, Command, Kind),
    commands: Commands,
) -> Element {
    let rect = UiRect::new(
        card.right - offset,
        card.bottom - 46.0,
        card.right - offset + 82.0,
        card.bottom - 16.0,
    );
    button::text(rect, label, kind).on_click(move |cx| {
        commands.dispatch(action.clone());
        cx.stop_propagation();
    })
}

pub fn render(
    viewport: UiRect,
    state: StateAccess<ExplorerPanelState>,
    commands: Commands,
    input: EditInput,
) -> Element {
    let snapshot = state.get();
    let Some(name) = super::source::deletion_name(&snapshot) else {
        return panel(viewport, VisualStyle::default());
    };
    let card = dialog::card_rect(viewport, 520.0, 230.0);
    let (left, top) = (card.left, card.top);
    let field = UiRect::new(left + 22.0, top + 107.0, card.right - 22.0, top + 137.0);
    let submit = commands.clone();
    let cancel = commands.clone();
    let mut overlay = dialog::frame(
        viewport,
        UiId::new("explorer-delete-dialog"),
        tr("Delete permanently?"),
        card,
    )
    .child(text(
        UiRect::new(left + 22.0, top + 20.0, card.right - 22.0, top + 44.0),
        tr("Delete permanently?"),
        theme::sans_semibold(theme::c().text_bright, 15.0),
    ))
    .child(text(
        UiRect::new(left + 22.0, top + 52.0, card.right - 22.0, top + 76.0),
        tr_with(
            "Type {name} to confirm. This cannot be undone.",
            &[("name", name)],
        ),
        theme::sans(theme::c().text_muted, theme::UI_SIZE),
    ))
    .child(theme::bordered(
        field,
        theme::c().bg,
        theme::c().border,
        3.0,
        1.0,
    ))
    .child(input::render_access(
        field,
        input.id,
        input.focus,
        InputBinding::new_access(
            state,
            |panel| &panel.ui.create_input,
            |panel| &mut panel.ui.create_input,
        ),
        AccessInputOptions {
            label: tr("Confirm file name"),
            placeholder: "",
            style: InputStyle {
                text: theme::mono(theme::c().text, theme::UI_SIZE),
                placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                caret: theme::c().text,
                selection: theme::c().accent,
            },
            on_submit: Some(Arc::new(move || submit.dispatch(Command::SubmitEdit))),
            on_cancel: Some(Arc::new(move || cancel.dispatch(Command::CancelEdit))),
            on_blur: None,
        },
    ));
    if let Some(error) = snapshot.ui.create_error {
        overlay = overlay.child(text(
            UiRect::new(left + 22.0, top + 141.0, card.right - 22.0, top + 163.0),
            error,
            theme::sans(theme::c().error_text, theme::SMALL),
        ));
    }
    for (label, offset, action, kind) in [
        ("Cancel", 198.0, Command::CancelEdit, Kind::Secondary),
        (
            "Delete",
            104.0,
            Command::SubmitEdit,
            Kind::SecondaryDestructive,
        ),
    ] {
        overlay = overlay.child(dialog_button(
            card,
            (label, offset, action, kind),
            commands.clone(),
        ));
    }
    overlay
}
