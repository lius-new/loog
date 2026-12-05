//! The Changes header, the changed-file list and sticky folder rows.

use super::*;

/// The collapsible Changes header: label, folder grouping and commit selection.
pub(super) fn changes_header(
    rect: UiRect,
    collapsed: bool,
    info: ChangesInfo,
    state: Binding,
) -> Element {
    let ChangesInfo {
        check,
        files,
        grouped,
    } = info;
    let toggle_state = state.clone();
    let stage_state = state.clone();
    let group_state = state.clone();
    let c = theme::c();
    // The collapse target is its own layer under the controls: a click on a
    // control must not also reach it, so the controls are siblings above it.
    let collapse = panel(rect, VisualStyle::default())
        .key(format!("git-section-{CHANGES}"))
        .semantics({
            let mut semantics = Semantics::new(SemanticRole::Button).name("Changes");
            semantics.state.expanded = Some(!collapsed);
            semantics
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || {
            toggle_state.update(|app| {
                if !app.ui.collapsed_sections.insert(CHANGES) {
                    app.ui.collapsed_sections.remove(&CHANGES);
                }
            });
        });
    let section = panel(rect, VisualStyle::filled(c.sidebar))
        .child(collapse)
        .child(crate::ui::drawer::drawer_icon(
            "git-section-changes-chevron",
            if collapsed {
                "chevron-right"
            } else {
                "chevron-down"
            },
            theme::icon_rect(UiRect::new(
                rect.left + 6.0,
                rect.top + 7.0,
                rect.left + 18.0,
                rect.top + 19.0,
            )),
            c.text_ghost,
        ))
        .child(crate::ui::git::drawer::check_box(
            UiRect::new(rect.right - 26.0, rect.top, rect.right - 6.0, rect.bottom),
            "git-changes-staged".into(),
            if check == CheckState::Checked {
                "Leave all changes out of the commit".into()
            } else {
                "Include all changes in the commit".into()
            },
            check,
            !files.is_empty(),
            move || {
                let all = check != CheckState::Checked;
                let files = files.clone();
                stage_state.update(move |app| {
                    app.ui.commit_selection.set_all(
                        files
                            .iter()
                            .map(|(path, untracked)| (path.as_path(), *untracked)),
                        all,
                    )
                });
            },
        ))
        .child(text(
            UiRect::new(rect.left + 24.0, rect.top, rect.right - 52.0, rect.bottom),
            "Changes",
            theme::sans(c.text_soft, 12.0),
        ));
    // Repository operations live beside the branch in the title bar.
    let toggle = UiRect::new(
        rect.right - 48.0,
        rect.top + 1.0,
        rect.right - 28.0,
        rect.bottom - 1.0,
    );
    section.child(group_toggle(toggle, grouped, &group_state))
}

/// Every changed file of the active repository that a commit may take, with
/// whether it is new to Git. Conflicted files are left out: they are resolved,
/// not chosen.
pub(crate) fn changed_files(git: &crate::features::git::GitStoreSnapshot) -> Vec<(PathBuf, bool)> {
    let Some(repository) = git.active() else {
        return Vec::new();
    };
    let Some(sections) = git
        .presentation
        .repositories
        .get(&repository.id)
        .map(|prepared| &prepared.sections)
    else {
        return Vec::new();
    };
    let conflicts = sections[CONFLICTS as usize]
        .iter()
        .collect::<std::collections::HashSet<_>>();
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    for filter in [UNSTAGED, UNTRACKED, STAGED] {
        for path in &sections[filter as usize] {
            if !conflicts.contains(path) && seen.insert(path) {
                files.push((path.clone(), filter == UNTRACKED));
            }
        }
    }
    files
}

/// The folder rows of a grouped list that stay pinned at the top while their
/// contents scroll: the folders around the first row in sight, outermost first,
/// as `(row index, top)`. The innermost slides up as its folder ends.
pub(super) fn sticky_folders(
    rows: &[OwnedChangeRow],
    rows_top: f32,
    viewport_top: f32,
    scroll: f32,
) -> Vec<(usize, f32)> {
    if scroll <= 0.0 {
        return Vec::new();
    }
    let row_y = |index: usize| rows_top + index as f32 * CHANGE_ROW_H - scroll;
    let mut stack: Vec<usize> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let depth = row.depth();
        while stack.last().is_some_and(|&top| rows[top].depth() >= depth) {
            stack.pop();
        }
        // The first row not hidden under the pinned folders above it.
        if row_y(index) >= viewport_top + stack.len() as f32 * CHANGE_ROW_H - 0.5 {
            break;
        }
        if matches!(row, OwnedChangeRow::Folder { .. }) {
            stack.push(index);
        }
    }
    stack
        .iter()
        .enumerate()
        .map(|(slot, &folder)| {
            let slot_top = viewport_top + slot as f32 * CHANGE_ROW_H;
            let depth = rows[folder].depth();
            let ends = rows
                .iter()
                .enumerate()
                .skip(folder + 1)
                .find(|(_, row)| row.depth() <= depth)
                .map(|(index, _)| row_y(index) - CHANGE_ROW_H);
            (folder, ends.map_or(slot_top, |end| slot_top.min(end)))
        })
        .collect()
}

#[cfg(test)]
mod sticky_tests {
    use super::*;

    fn folder(name: &str, depth: usize) -> OwnedChangeRow {
        OwnedChangeRow::Folder {
            path: name.into(),
            label: name.into(),
            depth,
            expanded: true,
            files: Vec::new(),
        }
    }

    fn file(name: &str, depth: usize) -> OwnedChangeRow {
        OwnedChangeRow::File {
            path: name.into(),
            depth,
        }
    }

    #[test]
    fn folders_around_the_first_visible_row_stay_pinned_and_slide_out() {
        let rows = [
            folder("src", 1),
            folder("ui", 2),
            file("a", 3),
            file("b", 3),
            file("c", 2),
            file("readme", 1),
        ];
        let row = CHANGE_ROW_H;
        // Nothing is pinned until the list scrolls.
        assert!(sticky_folders(&rows, 0.0, 0.0, 0.0).is_empty());
        // Row `b` leads the view, under both folders that hold it.
        let pinned = sticky_folders(&rows, 0.0, 0.0, row);
        assert_eq!(
            pinned.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(pinned[0].1, 0.0);
        // Once the first row in sight is `c`, only `src` still holds it.
        let pinned = sticky_folders(&rows, 0.0, 0.0, 2.0 * row);
        assert_eq!(
            pinned.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [0]
        );
        // A row outside every folder leaves nothing pinned.
        assert!(sticky_folders(&rows, 0.0, 0.0, 4.5 * row).is_empty());
    }
}
