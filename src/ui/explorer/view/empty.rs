//! The empty explorer: open-folder and clone entry points.
use super::*;
use crate::features::localization::tr;

/// The primary "Open Folder" button of the empty state.
pub(super) fn open_folder_button(rect: UiRect, commands: &Commands) -> Element {
    let btn_rect = UiRect::new(
        rect.left + 14.0,
        rect.top + 164.0,
        rect.right - 14.0,
        rect.top + 198.0,
    );
    let open = commands.clone();
    theme::bordered(btn_rect, theme::c().surface, theme::c().border, 4.0, 1.0)
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || open.dispatch(Command::ChooseFolder))
        .child(drawer_icon(
            "sidebar.empty.open-folder",
            crate::ui::file_icons::FOLDER_OPEN_ICON,
            UiRect::new(
                btn_rect.left + 12.0,
                btn_rect.top + 10.0,
                btn_rect.left + 26.0,
                btn_rect.top + 24.0,
            ),
            theme::c().accent,
        ))
        .child(text(
            UiRect::new(
                btn_rect.left + 34.0,
                btn_rect.top,
                btn_rect.right - 12.0,
                btn_rect.bottom,
            ),
            tr("Open Folder"),
            theme::sans_semibold(theme::c().text, theme::UI_SIZE),
        ))
}

/// The quiet "Clone Repository..." row under it.
pub(super) fn clone_button(rect: UiRect, commands: &Commands) -> Element {
    let clone_rect = UiRect::new(
        rect.left + 14.0,
        rect.top + 202.0,
        rect.right - 14.0,
        rect.top + 232.0,
    );
    let clone = commands.clone();
    panel(clone_rect, VisualStyle::default().radius(4.0))
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || clone.dispatch(Command::CloneRepository))
        .child(drawer_icon(
            "sidebar.empty.clone",
            "git-branch",
            UiRect::new(
                clone_rect.left + 12.0,
                clone_rect.top + 8.0,
                clone_rect.left + 26.0,
                clone_rect.top + 22.0,
            ),
            theme::c().text_faint,
        ))
        .child(text(
            UiRect::new(
                clone_rect.left + 34.0,
                clone_rect.top,
                clone_rect.right - 92.0,
                clone_rect.bottom,
            ),
            tr("Clone Repository..."),
            theme::sans(theme::c().text_muted, theme::UI_SIZE),
        ))
        .child(text(
            UiRect::new(
                clone_rect.right - 86.0,
                clone_rect.top,
                clone_rect.right - 12.0,
                clone_rect.bottom,
            ),
            "Ctrl+Shift+G",
            theme::mono_right(theme::c().text_faint, 9.0),
        ))
}

/// Empty state from the Explorer mockup, without its recent-workspace and
/// bottom workspace-switching sections.
pub(super) fn empty_state(rect: UiRect, commands: &Commands) -> Vec<Element> {
    let cx = (rect.left + rect.right) / 2.0;
    let icon_rect = UiRect::new(cx - 24.0, rect.top + 28.0, cx + 24.0, rect.top + 76.0);
    let icon = theme::bordered(icon_rect, theme::c().surface, theme::c().border, 10.0, 1.0).child(
        drawer_icon(
            "sidebar.empty.folder",
            crate::ui::file_icons::FOLDER_ICON,
            UiRect::new(
                icon_rect.left + 12.0,
                icon_rect.top + 12.0,
                icon_rect.right - 12.0,
                icon_rect.bottom - 12.0,
            ),
            theme::c().text_dim,
        ),
    );

    let mut centered_title = theme::sans_semibold(theme::c().text, theme::UI_SIZE);
    centered_title.align = TextAlign::Center;
    let title = text(
        UiRect::new(
            rect.left + 14.0,
            rect.top + 88.0,
            rect.right - 14.0,
            rect.top + 108.0,
        ),
        tr("No Folder Opened"),
        centered_title,
    );

    let mut centered_desc = theme::sans(theme::c().text_dim, theme::SMALL);
    centered_desc.align = TextAlign::Center;
    let desc_line_one = text(
        UiRect::new(
            rect.left + 14.0,
            rect.top + 111.0,
            rect.right - 14.0,
            rect.top + 128.0,
        ),
        tr("Open a directory to explore files,"),
        centered_desc,
    );
    let desc_line_two = text(
        UiRect::new(
            rect.left + 14.0,
            rect.top + 127.0,
            rect.right - 14.0,
            rect.top + 144.0,
        ),
        tr("track changes, and start editing."),
        centered_desc,
    );

    let btn = open_folder_button(rect, commands);
    let clone_btn = clone_button(rect, commands);

    vec![
        icon,
        title.into(),
        desc_line_one.into(),
        desc_line_two.into(),
        btn,
        clone_btn,
    ]
}
