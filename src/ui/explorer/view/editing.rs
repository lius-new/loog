//! Inline create and rename rows.
use super::*;
use crate::features::localization::tr;

pub(super) fn edit_border(panel: &ExplorerPanelState) -> Color {
    if panel.ui.create_error.is_some() {
        theme::c().error
    } else if panel.ui.create_input.focused {
        theme::c().accent
    } else {
        theme::c().border
    }
}

/// The shared create/rename text field; submit and cancel go to the app.
pub(super) fn edit_field(tree: &TreeContext<'_>, rect: UiRect, label: &'static str) -> Element {
    let submit = tree.commands.clone();
    let cancel = tree.commands.clone();
    let blur = tree.commands.clone();
    input::render_access(
        rect,
        tree.input.id.clone(),
        tree.input.focus.clone(),
        InputBinding::new_access(
            tree.state.clone(),
            |panel| &panel.ui.create_input,
            |panel| &mut panel.ui.create_input,
        ),
        AccessInputOptions {
            label,
            placeholder: "",
            style: InputStyle {
                text: theme::mono(theme::c().text, theme::UI_SIZE),
                placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                caret: theme::c().text,
                selection: theme::c().accent,
            },
            on_submit: Some(std::sync::Arc::new(move || {
                submit.dispatch(Command::SubmitEdit)
            })),
            on_cancel: Some(std::sync::Arc::new(move || {
                cancel.dispatch(Command::CancelEdit)
            })),
            on_blur: Some(std::sync::Arc::new(move || {
                blur.dispatch(Command::CancelEdit)
            })),
        },
    )
}

pub(super) fn create_row(
    tree: &TreeContext<'_>,
    y: f32,
    indent: f32,
    kind: ExplorerCreateKind,
) -> Element {
    let rect = tree.rect;
    let border = edit_border(tree.panel);
    let icon = if kind == ExplorerCreateKind::Folder {
        crate::ui::file_icons::CHEVRON_RIGHT_ICON
    } else {
        crate::ui::file_icons::DEFAULT_FILE_ICON
    };
    let input_rect = UiRect::new(
        indent + TREE_LABEL_OFFSET,
        y + 2.0,
        rect.right - 8.0,
        y + CREATE_ROW_H - 2.0,
    );
    let field_rect = UiRect::new(
        input_rect.left + 1.0,
        input_rect.top + 1.0,
        input_rect.right - 1.0,
        input_rect.bottom - 1.0,
    );
    let input = edit_field(
        tree,
        field_rect,
        if kind == ExplorerCreateKind::Folder {
            tr("New folder name")
        } else {
            tr("New file name")
        },
    );

    panel(
        UiRect::new(rect.left, y, rect.right, y + CREATE_ROW_H),
        VisualStyle::filled(theme::c().surface),
    )
    .child(precompiled(
        UiElement::icon(
            UiId::owned("tree-create-icon"),
            UiRect::new(
                indent,
                y + 6.0,
                indent + TREE_ICON_SIZE,
                y + 6.0 + TREE_ICON_SIZE,
            ),
            icon,
        )
        .icon_style(IconStyle::new(theme::c().text_muted)),
    ))
    .child(theme::bordered(input_rect, theme::c().bg, border, 3.0, 1.0))
    .child(input)
}

pub(super) fn rename_row(
    tree: &TreeContext<'_>,
    y: f32,
    indent: f32,
    entry: &Entry,
    is_expanded: bool,
) -> Element {
    let rect = tree.rect;
    let border = edit_border(tree.panel);
    let input_rect = UiRect::new(
        indent + TREE_LABEL_OFFSET,
        y + 2.0,
        rect.right - 8.0,
        y + ROW_H - 2.0,
    );
    let field_rect = UiRect::new(
        input_rect.left + 1.0,
        input_rect.top + 1.0,
        input_rect.right - 1.0,
        input_rect.bottom - 1.0,
    );
    let (label, icon) = if !entry.directory {
        (
            tr("Rename file"),
            crate::ui::file_icons::icon_for_file(&entry.name),
        )
    } else {
        (
            tr("Rename folder"),
            if is_expanded {
                crate::ui::file_icons::CHEVRON_DOWN_ICON
            } else {
                crate::ui::file_icons::CHEVRON_RIGHT_ICON
            },
        )
    };
    let input = edit_field(tree, field_rect, label);
    panel(
        UiRect::new(rect.left, y, rect.right, y + ROW_H),
        VisualStyle::filled(theme::c().surface),
    )
    .child(precompiled(
        UiElement::icon(
            UiId::owned("tree-rename-icon"),
            UiRect::new(
                indent,
                y + 2.0,
                indent + TREE_ICON_SIZE,
                y + 2.0 + TREE_ICON_SIZE,
            ),
            icon,
        )
        .icon_style(IconStyle::new(theme::c().text_muted)),
    ))
    .child(theme::bordered(input_rect, theme::c().bg, border, 3.0, 1.0))
    .child(input)
}

/// Explorer label color: git changes and ignored paths override `default`,
/// using the same precedence as Zed's project panel.
pub(super) fn tree_label_color(decoration: Decoration, default: Color) -> Color {
    let colors = theme::c().git;
    match decoration.tone {
        Some(GitTone::Conflict) => theme::c().error_text,
        Some(GitTone::Deleted) => colors.deleted,
        Some(GitTone::Modified) => colors.modified,
        Some(GitTone::Added) => colors.added_text,
        Some(GitTone::Ignored) => colors.ignored,
        None => default,
    }
}
