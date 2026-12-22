//! A folder row of a grouped change section.

use super::*;
use crate::ui::components::item;

/// A folder of a grouped section, with the section's actions for its files.
/// A folder row of a change list: what it shows and which buttons it offers.
pub(crate) struct FolderSpec<'a> {
    pub filter: u8,
    pub actions: u8,
    pub path: &'a std::path::Path,
    pub label: &'a str,
    pub depth: usize,
    pub expanded: bool,
    pub files: Vec<PathBuf>,
    pub hovered: bool,
    // Drawn pinned over the scrolled rows, so it needs ids of its own.
    pub sticky: bool,
}

pub(crate) fn folder_row(
    rect: UiRect,
    folder: FolderSpec<'_>,
    state: &Binding,
    store: &Snapshot,
) -> Element {
    let FolderSpec {
        filter,
        actions,
        path,
        label,
        depth,
        expanded,
        files,
        hovered,
        sticky,
    } = folder;
    let key = if sticky {
        format!("sticky-folder-{}", path.display())
    } else {
        format!("folder-{}", path.display())
    };
    let left = rect.left + depth as f32 * TREE_INDENT;
    let toggle = state.clone();
    let toggle_key = (filter, path.to_path_buf());
    let mut row = Element::new(move |cx| {
        UiElement::panel(
            cx.id,
            rect,
            if hovered {
                VisualStyle::filled(theme::c().surface)
            } else {
                VisualStyle::default()
            },
        )
        .children(cx.children)
    })
    .key(format!("git-{key}-{filter}"))
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(item::semantics(
        item::Kind::Tree {
            expanded: Some(expanded),
        },
        format!("{label} folder"),
        false,
    ))
    .cursor(CursorIcon::Pointer)
    .on_click(move || {
        let toggle_key = toggle_key.clone();
        toggle.update(move |app| {
            if !app.ui.change_collapsed.remove(&toggle_key) {
                app.ui.change_collapsed.insert(toggle_key);
            }
        });
    })
    .child(crate::ui::drawer::drawer_icon(
        UiId::owned(format!("git-{key}-{filter}-chevron")),
        if expanded {
            "chevron-down"
        } else {
            "chevron-right"
        },
        theme::icon_rect(UiRect::new(
            left + 8.0,
            rect.top + 4.0,
            left + 20.0,
            rect.bottom - 4.0,
        )),
        theme::c().text_faint,
    ))
    .child(
        clip(
            UiRect::new(left + 24.0, rect.top, rect.right - 52.0, rect.bottom),
            0.0,
            0.0,
        )
        .child(text(
            UiRect::new(left + 24.0, rect.top, left + 2000.0, rect.bottom),
            label.to_owned(),
            theme::mono(theme::c().text_muted, theme::SMALL),
        )),
    );
    if hovered {
        let buttons = group_buttons(actions, files, &key, state, store);
        row = row_buttons(row, rect, rect.right - 8.0, buttons, state);
    }
    row
}
