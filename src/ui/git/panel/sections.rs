//! Section headers and the worktree, stash and operation rows.

use super::*;
use crate::features::localization::{tr, tr_with};
use crate::ui::components::item;

/// A collapsible section title with right-hand buttons.
pub(crate) fn section_header(
    rect: UiRect,
    filter: u8,
    title: &'static str,
    collapsed: bool,
    buttons: Vec<RowButton>,
    count: usize,
    state: Binding,
) -> Element {
    let buttons_state = state.clone();
    let visual_title = match filter {
        CONFLICTS => tr("Conflicts"),
        STAGED => tr("Staged"),
        UNSTAGED => tr("Unstaged"),
        UNTRACKED => tr("Untracked"),
        _ => title,
    };
    let title_width = crate::ui::components::text::SingleLineText::new(
        visual_title,
        UiRect::new(0.0, 0.0, 1000.0, rect.height()),
        theme::sans(theme::c().text_muted, 11.0),
    )
    .width();
    let count_left = rect.left + 31.0 + title_width;
    let chevron_id = match filter {
        CONFLICTS => "git-section-conflicts-chevron",
        STAGED => "git-section-staged-chevron",
        UNSTAGED => "git-section-unstaged-chevron",
        UNTRACKED => "git-section-untracked-chevron",
        STASHES => "git-section-stashes-chevron",
        WORKTREES => "git-section-worktrees-chevron",
        TAGS => "git-section-tags-chevron",
        _ => "git-section-history-chevron",
    };
    let section = panel(rect, VisualStyle::filled(theme::c().sidebar))
        .key(format!("git-section-{filter}"))
        .semantics({
            let mut semantics = Semantics::new(SemanticRole::Button).name(title);
            semantics.state.expanded = Some(!collapsed);
            semantics
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || {
            state.update(move |app| {
                if filter == TAGS && app.ui.menu.is_some() {
                    return;
                }
                if !app.ui.collapsed_sections.insert(filter) {
                    app.ui.collapsed_sections.remove(&filter);
                }
                if filter >= STASHES {
                    app.ui.details_scroll = 0.0;
                    app.ui.clear_hover_cards();
                }
            });
        })
        .child(crate::ui::drawer::drawer_icon(
            chevron_id,
            if collapsed {
                "chevron-right"
            } else {
                "chevron-down"
            },
            theme::icon_rect(UiRect::new(
                rect.left + 9.0,
                rect.top + 5.0,
                rect.left + 21.0,
                rect.top + 17.0,
            )),
            theme::c().text_ghost,
        ))
        .child(text(
            UiRect::new(rect.left + 25.0, rect.top, rect.right - 12.0, rect.bottom),
            visual_title,
            theme::sans(theme::c().text_muted, 11.0),
        ))
        .child(text(
            UiRect::new(count_left, rect.top, count_left + 42.0, rect.bottom),
            count.to_string(),
            theme::sans(theme::c().text_ghost, 10.0),
        ));
    if buttons.is_empty() {
        section
    } else {
        row_buttons(section, rect, rect.right - 12.0, buttons, &buttons_state)
    }
}

/// The hover buttons of a worktree row: open, add, and delete when allowed.
pub(super) fn worktree_buttons(
    worktree: &WorktreeInfo,
    repository: &RepositorySnapshot,
    main: bool,
    current: bool,
    state: &Binding,
) -> Vec<RowButton> {
    let mut buttons = Vec::new();
    let open_state = state.clone();
    let path = worktree.path.clone();
    buttons.push(RowButton {
        key: format!("worktree-open-{}", path.display()),
        icon: "worktree-open",
        name: tr("Open Worktree (Add and Select)"),
        on_click: Box::new(move || {
            open_state.dispatch(Command::OpenWorktree { path: path.clone() });
        }),
    });
    let add_state = state.clone();
    let path = worktree.path.clone();
    buttons.push(RowButton {
        key: format!("worktree-add-{}", path.display()),
        icon: "plus",
        name: tr("Add Worktree to Workspace"),
        on_click: Box::new(move || {
            add_state.dispatch(Command::AddWorktreeFolder { path: path.clone() });
        }),
    });
    if !main && !current && worktree.locked.is_none() {
        let source = repository.worktree_root.clone();
        let path = worktree.path.clone();
        let delete_state = state.clone();
        buttons.push(RowButton {
            key: format!("worktree-delete-{}", path.display()),
            icon: "trash",
            name: tr("Delete Worktree"),
            on_click: Box::new(move || {
                delete_state.dispatch(Command::RequestRemoveWorktree {
                    repository: source.clone(),
                    path: path.clone(),
                    force: false,
                });
            }),
        });
    }
    buttons
}

/// The second line of a worktree row: its branch and what is special about it.
pub(super) fn worktree_detail(worktree: &WorktreeInfo, current: bool) -> String {
    let mut detail = worktree.branch.clone().unwrap_or_else(|| {
        if worktree.bare {
            tr("Bare repository").into()
        } else {
            tr_with(
                "Detached HEAD · {oid}",
                &[("oid", &worktree.oid.chars().take(8).collect::<String>())],
            )
        }
    });
    if current {
        detail.insert_str(0, &format!("{} · ", tr("Current")));
    }
    if let Some(reason) = &worktree.locked {
        detail.insert_str(0, &format!("{} · ", tr("Locked")));
        if !reason.is_empty() {
            detail.push_str(&format!(": {reason}"));
        }
    }
    detail
}

pub(crate) fn worktree_row(
    rect: UiRect,
    worktree: &WorktreeInfo,
    repository: &RepositorySnapshot,
    main: bool,
    hovered: bool,
    enabled: bool,
    state: Binding,
) -> Element {
    let current = worktree.path == repository.worktree_root;
    let buttons = if hovered && enabled && !worktree.bare {
        worktree_buttons(worktree, repository, main, current, &state)
    } else {
        Vec::new()
    };
    let label_right = rect.right - BUTTON_W * buttons.len() as f32 - 12.0;
    let detail = worktree_detail(worktree, current);
    let name = crate::ui::tabs::ellipsize(
        &repository_name(&worktree.path),
        (label_right - rect.left - 26.0).max(0.0),
        theme::UI_SIZE,
        400,
    );
    let detail_label = crate::ui::tabs::ellipsize(
        &detail,
        (label_right - rect.left - 26.0).max(0.0),
        theme::SMALL,
        400,
    );
    let open_state = state.clone();
    let path = worktree.path.clone();
    let bare = worktree.bare;
    let mut row = panel(
        rect,
        if hovered {
            VisualStyle::filled(theme::c().active_line)
        } else {
            VisualStyle::default()
        },
    )
    .key(format!("git-worktree-{}", worktree.path.display()))
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(Semantics::new(SemanticRole::Button).name(format!(
        "{} · {detail}",
        crate::ui::display_path(&worktree.path)
    )))
    .cursor(if bare {
        CursorIcon::Default
    } else {
        CursorIcon::Pointer
    })
    .on_click(move || {
        if !bare {
            open_state.dispatch(Command::OpenWorktree { path: path.clone() });
        }
    })
    .child(text(
        UiRect::new(rect.left + 20.0, rect.top, label_right, rect.top + ROW_H),
        name,
        theme::mono(
            if current {
                theme::c().accent
            } else {
                theme::c().text
            },
            theme::UI_SIZE,
        ),
    ))
    .child(text(
        UiRect::new(rect.left + 20.0, rect.top + ROW_H, label_right, rect.bottom),
        detail_label,
        theme::mono(theme::c().text_dim, theme::SMALL),
    ));
    row = row_buttons(row, rect, rect.right - 8.0, buttons, &state);
    row
}

/// A stash: its message, and apply, pop and drop while hovered.
pub(crate) fn stash_row(
    rect: UiRect,
    stash: &StashInfo,
    hovered: bool,
    state: Binding,
    _store: Snapshot,
) -> Element {
    let trailing_w = if hovered { BUTTON_W * 3.0 + 12.0 } else { 64.0 };
    let mut row = panel(
        rect,
        if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        },
    )
    .key(format!("git-stash-{}", stash.oid))
    .semantics(item::semantics(
        item::Kind::List,
        stash.message.to_string(),
        false,
    ))
    .child(crate::ui::drawer::drawer_icon(
        "git-stash-row-icon",
        "git-stash",
        UiRect::new(
            rect.left + 11.0,
            rect.top + (rect.height() - 12.0) / 2.0,
            rect.left + 23.0,
            rect.top + (rect.height() + 12.0) / 2.0,
        ),
        theme::c().text_ghost,
    ))
    .child(
        clip(
            UiRect::new(
                rect.left + 30.0,
                rect.top,
                rect.right - trailing_w,
                rect.bottom,
            ),
            0.0,
            0.0,
        )
        .child(text(
            UiRect::new(rect.left + 30.0, rect.top, rect.left + 2000.0, rect.bottom),
            stash.message.clone(),
            theme::mono(
                if hovered {
                    theme::c().text
                } else {
                    theme::c().text_dim
                },
                theme::SMALL,
            ),
        )),
    );
    if !hovered {
        return row.child(text(
            UiRect::new(rect.right - 62.0, rect.top, rect.right - 12.0, rect.bottom),
            format!("stash@{{{}}}", stash.index),
            theme::mono_right(theme::c().text_ghost, 9.0),
        ));
    }
    let buttons = [
        ("git-stash-apply", tr("Apply Stash"), StashAction::Apply),
        ("git-stash-pop", tr("Pop Stash"), StashAction::Pop),
        ("trash", tr("Drop Stash"), StashAction::Drop),
    ]
    .into_iter()
    .map(|(icon, name, action)| {
        let action_state = state.clone();

        let oid = stash.oid.clone();
        RowButton {
            key: format!("git-stash-{}-{action:?}", stash.oid),
            icon,
            name,
            on_click: Box::new(move || match action {
                StashAction::Apply => {
                    action_state.dispatch(Command::ApplyStash {
                        oid: oid.clone(),
                        pop: false,
                    });
                }
                StashAction::Pop => {
                    action_state.dispatch(Command::ApplyStash {
                        oid: oid.clone(),
                        pop: true,
                    });
                }
                StashAction::Drop => {
                    action_state.dispatch(Command::RequestDropStash { oid: oid.clone() });
                }
            }),
        }
    })
    .collect();
    row = row_buttons(row, rect, rect.right - 8.0, buttons, &state);
    row
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum StashAction {
    Apply,
    Pop,
    Drop,
}

/// The title bar label for an operation in progress, with its progress.
pub(crate) fn operation_label(repository: &RepositorySnapshot) -> Option<String> {
    let label = match repository.repository_state {
        RepositoryState::MergeInProgress => tr("MERGING"),
        RepositoryState::RebaseInProgress => tr("REBASING"),
        RepositoryState::CherryPickInProgress => tr("CHERRY-PICKING"),
        RepositoryState::RevertInProgress => tr("REVERTING"),
        RepositoryState::Bisecting => tr("BISECTING"),
        RepositoryState::Normal | RepositoryState::DetachedHead | RepositoryState::UnbornBranch => {
            return None;
        }
    };
    Some(match repository.operation_step {
        Some((step, total)) => format!("{label} {step}/{total}"),
        None => label.to_owned(),
    })
}

pub(crate) const BUTTON_W: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowAction {
    OpenFile,
    Stage,
    Unstage,
    Discard,
    /// Resolve a conflict with the checked-out side (`--ours`).
    KeepCurrent,
    /// Resolve a conflict with the side being merged in (`--theirs`).
    TakeIncoming,
}
