//! Source Control menus: a changed file's context menu, a history commit's
//! context menu, and the commit options menu beside the commit button.

use std::path::PathBuf;

use lgui::core::{
    CursorIcon, EventPolicy, SemanticRole, Semantics, UiEventContext, UiEventKind, UiFocusHandle,
};
use lgui::prelude::{Color, Element, ShadowStyle, UiRect, VisualStyle, panel, text};

use crate::features::localization::{tr, tr_dynamic, tr_with};
use lgui::services::ServicesContextExt;

use crate::features::git::actions::{Checkout, StashMode};
use crate::features::git::operation::operation_text;
use crate::features::git::{ConflictSide, DiffRequest, DiffTarget, GitStoreSnapshot};
use crate::ui::git::commands::{Binding, Command, Snapshot};
use crate::ui::git::panel::{CONFLICTS, STAGED, UNSTAGED, UNTRACKED};
use crate::ui::git::state::GitPanelState;
use crate::ui::theme;

pub(crate) const MENU_W: f32 = 220.0;
pub(crate) const PAD: f32 = 4.0;
pub(crate) const ITEM_H: f32 = 22.0;
pub(crate) const SEP_H: f32 = 5.0;
pub(crate) const CHECK_W: f32 = 22.0;

#[derive(Clone, Debug, PartialEq)]
pub enum GitMenuTarget {
    /// A changed file, relative to `repository`, in drawer section `section`.
    File {
        repository: PathBuf,
        path: PathBuf,
        section: u8,
    },
    Commit,
    Submit,
    /// A commit in the history list.
    HistoryCommit {
        repository: PathBuf,
        oid: String,
    },
    Tags {
        repository: PathBuf,
        name: String,
    },
    Branch {
        repository: PathBuf,
        /// None when the branch is already current.
        checkout: Option<Checkout>,
    },
    TagPushRemotes {
        repository: PathBuf,
        name: String,
        request: u64,
        remotes: Option<Result<Vec<String>, String>>,
    },
    /// The workspace's repositories, to choose the active one.
    Repositories,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GitMenu {
    /// Where the menu opens; it flips to stay inside the window.
    pub pos: (f32, f32),
    pub target: GitMenuTarget,
    pub hover: Option<usize>,
}

impl GitMenu {
    pub(crate) fn finish_tag_remotes(
        &mut self,
        request: u64,
        result: Result<Vec<String>, String>,
    ) -> bool {
        if let GitMenuTarget::TagPushRemotes {
            request: current,
            remotes,
            ..
        } = &mut self.target
            && *current == request
        {
            *remotes = Some(result);
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuAction {
    OpenChanges,
    OpenFile,
    Stage,
    Unstage,
    Discard,
    CopyPath,
    CopyRelativePath,
    Reveal,
    ToggleAmend,
    ToggleSignoff,
    UndoCommit,
    StashAll,
    CommitAndPush,
    /// Give up the merge, rebase, cherry-pick or revert in progress, or end a bisect.
    AbortOperation,
    KeepCurrent,
    TakeIncoming,
    /// Make the `n`th repository, in snapshot order, active.
    SelectRepository(usize),
    OpenCommitChanges,
    RevertCommit,
    CopyLoogLink,
    CreateTag,
    DeleteTag,
    ChooseTagRemote,
    PushTag(usize),
    SwitchBranch,
    OpenWorktree,
    AddWorktree,
    RemoveWorktree,
}

pub(crate) enum Entry {
    Item {
        label: String,
        /// `Some` for a checkable item.
        checked: Option<bool>,
        action: MenuAction,
    },
    Separator,
    Message(String),
}

pub(crate) fn item(label: &str, action: MenuAction) -> Entry {
    Entry::Item {
        label: tr_dynamic(label),
        checked: None,
        action,
    }
}

/// The selected files when `(section, path)` is one of several.
fn batch_items(
    app: &GitPanelState,
    section: u8,
    path: &std::path::Path,
) -> Option<Vec<(u8, PathBuf)>> {
    let selection = &app.ui.selection;
    (selection.len() > 1 && selection.contains(&(section, path.to_path_buf())))
        .then(|| selection.iter().cloned().collect())
}

pub(crate) fn entries(
    target: &GitMenuTarget,
    app: &GitPanelState,
    git: &GitStoreSnapshot,
) -> Vec<Entry> {
    match target {
        GitMenuTarget::File { section, path, .. } if batch_items(app, *section, path).is_some() => {
            batch_file_entries(&batch_items(app, *section, path).unwrap_or_default())
        }
        GitMenuTarget::File { section, .. } => file_entries(*section),
        // The commit message is unused mid-operation, so the button's menu
        // offers the way out instead of commit options.
        GitMenuTarget::Submit
            if git.active().is_some_and(|repository| {
                operation_text(repository.repository_state).is_some()
            }) =>
        {
            let wording = git
                .active()
                .and_then(|repository| operation_text(repository.repository_state));
            vec![item(
                wording.map_or("Abort", |wording| wording.abort_label),
                MenuAction::AbortOperation,
            )]
        }
        GitMenuTarget::Submit => {
            let mut actions = vec![
                if crate::ui::git::drawer::commit_reason(app, git).is_none() {
                    item("Commit and Push", MenuAction::CommitAndPush)
                } else {
                    Entry::Message(tr_dynamic("Commit and Push"))
                },
                Entry::Separator,
            ];
            actions.extend(entries(&GitMenuTarget::Commit, app, git));
            actions
        }
        GitMenuTarget::Commit => commit_options_entries(app),
        GitMenuTarget::HistoryCommit { .. } => vec![
            item("Open Commit Changes", MenuAction::OpenCommitChanges),
            item("New Tag…", MenuAction::CreateTag),
            Entry::Separator,
            item("Revert Commit", MenuAction::RevertCommit),
        ],
        GitMenuTarget::Tags { .. } => vec![
            item("Push Tag to Remote…", MenuAction::ChooseTagRemote),
            Entry::Separator,
            item("Delete Tag…", MenuAction::DeleteTag),
        ],
        GitMenuTarget::Branch {
            repository,
            checkout,
        } => branch_entries(repository, checkout.as_ref(), git),
        GitMenuTarget::TagPushRemotes { remotes, .. } => tag_remote_entries(remotes.as_ref()),
        GitMenuTarget::Repositories => repository_entries(git),
    }
}

/// A multi-selection offers only what applies to every file.
fn batch_file_entries(items: &[(u8, PathBuf)]) -> Vec<Entry> {
    let mut entries = Vec::new();
    if items
        .iter()
        .any(|(section, _)| matches!(*section, UNSTAGED | UNTRACKED))
    {
        entries.push(item("Discard Changes", MenuAction::Discard));
    }
    entries
}

fn file_entries(section: u8) -> Vec<Entry> {
    let mut entries = vec![
        item("Open Changes", MenuAction::OpenChanges),
        item("Open File", MenuAction::OpenFile),
        Entry::Separator,
    ];
    match section {
        STAGED => {}
        CONFLICTS => entries.extend([
            item("Keep Current (Ours)", MenuAction::KeepCurrent),
            item("Take Incoming (Theirs)", MenuAction::TakeIncoming),
            item("Mark as Resolved", MenuAction::Stage),
        ]),
        _ => {
            entries.push(item(
                if section == UNTRACKED {
                    "Delete File"
                } else {
                    "Discard Changes"
                },
                MenuAction::Discard,
            ));
        }
    }
    entries.extend([
        Entry::Separator,
        item("Copy Path", MenuAction::CopyPath),
        item("Copy Relative Path", MenuAction::CopyRelativePath),
        item("Reveal in File Explorer", MenuAction::Reveal),
    ]);
    entries
}

fn commit_options_entries(app: &GitPanelState) -> Vec<Entry> {
    vec![
        Entry::Item {
            label: tr("Amend Last Commit").into(),
            checked: Some(app.ui.commit_amend),
            action: MenuAction::ToggleAmend,
        },
        Entry::Item {
            label: tr("Sign Off").into(),
            checked: Some(app.ui.commit_signoff),
            action: MenuAction::ToggleSignoff,
        },
        Entry::Separator,
        item("Undo Last Commit", MenuAction::UndoCommit),
        item("Stash All Changes", MenuAction::StashAll),
    ]
}

fn branch_entries(
    repository: &std::path::Path,
    checkout: Option<&Checkout>,
    git: &GitStoreSnapshot,
) -> Vec<Entry> {
    match checkout {
        None => vec![Entry::Message(tr("Switch Branch (Current Branch)").into())],
        Some(Checkout::OpenWorktree { path, .. }) => {
            let mut entries = vec![
                Entry::Message(tr("Switch Branch (Checked Out in Worktree)").into()),
                Entry::Separator,
                item("Open Worktree", MenuAction::OpenWorktree),
                item("Add to Workspace", MenuAction::AddWorktree),
            ];
            let removable = git
                .repositories
                .values()
                .find(|snapshot| snapshot.worktree_root == *repository)
                .is_some_and(|snapshot| {
                    snapshot.worktrees.iter().skip(1).any(|worktree| {
                        worktree.path == *path && !worktree.bare && worktree.locked.is_none()
                    })
                });
            if removable {
                entries.extend([
                    Entry::Separator,
                    item("Delete Worktree…", MenuAction::RemoveWorktree),
                ]);
            }
            entries
        }
        Some(_) => vec![item("Switch Branch", MenuAction::SwitchBranch)],
    }
}

fn tag_remote_entries(remotes: Option<&Result<Vec<String>, String>>) -> Vec<Entry> {
    match remotes {
        None => vec![Entry::Message(tr("Loading remotes…").into())],
        Some(Err(error)) => vec![Entry::Message(error.clone())],
        Some(Ok(remotes)) if remotes.is_empty() => {
            vec![Entry::Message(tr("No remotes configured.").into())]
        }
        Some(Ok(remotes)) => remotes
            .iter()
            .enumerate()
            .map(|(index, remote)| {
                item(
                    &tr_with("Push to {remote}", &[("remote", remote)]),
                    MenuAction::PushTag(index),
                )
            })
            .collect(),
    }
}

fn repository_entries(git: &GitStoreSnapshot) -> Vec<Entry> {
    let active = git.active().map(|repository| repository.id);
    git.repositories
        .values()
        .enumerate()
        .map(|(index, repository)| Entry::Item {
            label: crate::ui::display_path(&repository.worktree_root),
            checked: Some(Some(repository.id) == active),
            action: MenuAction::SelectRepository(index),
        })
        .collect()
}

pub(crate) fn perform(
    action: MenuAction,
    target: &GitMenuTarget,
    cx: &mut UiEventContext,
    state: &Binding,
    store: &Snapshot,
    editor_focus: &UiFocusHandle,
    pos: (f32, f32),
) {
    match target {
        GitMenuTarget::File {
            repository,
            path,
            section,
        } => {
            if let Some(items) = batch_items(&state.get(), *section, path) {
                perform_batch(action, &items, state);
            } else {
                perform_file(action, repository, path, *section, cx, state, editor_focus);
            }
        }
        GitMenuTarget::Branch {
            repository,
            checkout,
        } => perform_branch(action, repository, checkout.as_ref(), state),
        GitMenuTarget::Tags { repository, name } => {
            perform_tag(action, repository, name, pos, state)
        }
        GitMenuTarget::TagPushRemotes {
            repository,
            name,
            remotes: Some(Ok(remotes)),
            ..
        } => {
            if let MenuAction::PushTag(index) = action
                && let Some(remote) = remotes.get(index)
            {
                state.dispatch(Command::PushTag {
                    root: repository.clone(),
                    name: name.clone(),
                    remote: remote.clone(),
                });
            }
        }
        GitMenuTarget::HistoryCommit { repository, oid } => {
            perform_history_commit(action, repository, oid, state, editor_focus)
        }
        _ => perform_general(action, state, store),
    }
}

/// An action on several selected files at once.
fn perform_batch(action: MenuAction, items: &[(u8, PathBuf)], state: &Binding) {
    let in_sections = |wanted: &dyn Fn(u8) -> bool| {
        items
            .iter()
            .filter(|(section, _)| wanted(*section))
            .map(|(_, path)| path.clone())
            .collect::<Vec<_>>()
    };
    match action {
        MenuAction::Stage => {
            state.dispatch(Command::StagePaths {
                paths: in_sections(&|section| section != STAGED),
            });
        }
        MenuAction::Unstage => {
            state.dispatch(Command::UnstagePaths {
                paths: in_sections(&|section| section == STAGED),
            });
        }
        MenuAction::Discard => {
            state.dispatch(Command::RequestDiscard {
                tracked: in_sections(&|section| section == UNSTAGED),
                untracked: in_sections(&|section| section == UNTRACKED),
            });
        }
        _ => return,
    }
    state.update(|app| {
        app.ui.selection.clear();
        app.ui.selection_anchor = None;
    });
}

/// An action on one changed file.
fn perform_file(
    action: MenuAction,
    repository: &std::path::Path,
    path: &PathBuf,
    section: u8,
    cx: &mut UiEventContext,
    state: &Binding,
    editor_focus: &UiFocusHandle,
) {
    let absolute = repository.join(path);
    let paths = vec![path.clone()];
    match action {
        MenuAction::OpenChanges => {
            state.dispatch(Command::OpenDiff {
                request: DiffRequest {
                    repository_root: repository.to_path_buf(),
                    path: path.clone(),
                    target: match section {
                        UNTRACKED => DiffTarget::IndexToWorktree,
                        _ => DiffTarget::HeadToWorktree,
                    },
                },
                untracked: section == UNTRACKED,
            });
            editor_focus.focus();
        }
        MenuAction::OpenFile => {
            if state.dispatch(Command::OpenFile { path: absolute }) {
                editor_focus.focus();
            }
        }
        MenuAction::Stage => {
            state.dispatch(Command::StagePaths { paths });
        }
        MenuAction::Unstage => {
            state.dispatch(Command::UnstagePaths { paths });
        }
        MenuAction::Discard => {
            let (tracked, untracked) = if section == UNTRACKED {
                (Vec::new(), paths)
            } else {
                (paths, Vec::new())
            };
            state.dispatch(Command::RequestDiscard { tracked, untracked });
        }
        MenuAction::CopyPath | MenuAction::CopyRelativePath => {
            state.dispatch(Command::CopyPath {
                path: absolute,
                relative: action == MenuAction::CopyRelativePath,
                clipboard: cx.application().clipboard(),
            });
        }
        MenuAction::Reveal => {
            state.dispatch(Command::Reveal { path: absolute });
        }
        MenuAction::KeepCurrent | MenuAction::TakeIncoming => {
            let side = if action == MenuAction::KeepCurrent {
                ConflictSide::Ours
            } else {
                ConflictSide::Theirs
            };
            state.dispatch(Command::ResolveConflict {
                path: path.clone(),
                side,
            });
        }
        // Every other action belongs to another kind of menu.
        _ => {}
    }
}

fn perform_branch(
    action: MenuAction,
    repository: &std::path::Path,
    checkout: Option<&Checkout>,
    state: &Binding,
) {
    match (action, checkout) {
        (MenuAction::SwitchBranch, Some(checkout @ (Checkout::Switch(_) | Checkout::Track(_)))) => {
            state.dispatch(Command::Checkout {
                root: repository.to_path_buf(),
                checkout: checkout.clone(),
                mode: StashMode::Refuse,
            });
        }
        (MenuAction::OpenWorktree, Some(Checkout::OpenWorktree { path, .. })) => {
            state.dispatch(Command::OpenWorktree { path: path.clone() });
        }
        (MenuAction::AddWorktree, Some(Checkout::OpenWorktree { path, .. })) => {
            state.dispatch(Command::AddWorktreeFolder { path: path.clone() });
        }
        (MenuAction::RemoveWorktree, Some(Checkout::OpenWorktree { path, .. })) => {
            state.dispatch(Command::RequestRemoveWorktree {
                repository: repository.to_path_buf(),
                path: path.clone(),
                force: false,
            });
        }
        _ => {}
    }
}

fn perform_tag(
    action: MenuAction,
    repository: &std::path::Path,
    name: &str,
    pos: (f32, f32),
    state: &Binding,
) {
    match action {
        MenuAction::ChooseTagRemote => {
            state.dispatch(Command::RequestPushTag {
                root: repository.to_path_buf(),
                name: name.to_owned(),
                pos,
            });
        }
        MenuAction::DeleteTag => {
            state.dispatch(Command::RequestDeleteTag {
                root: repository.to_path_buf(),
                name: name.to_owned(),
            });
        }
        _ => {}
    }
}

fn perform_history_commit(
    action: MenuAction,
    repository: &std::path::Path,
    oid: &str,
    state: &Binding,
    editor_focus: &UiFocusHandle,
) {
    let (root, oid) = (repository.to_path_buf(), oid.to_owned());
    match action {
        MenuAction::CreateTag => {
            state.dispatch(Command::RequestCreateTag {
                root,
                branch: None,
                target: oid,
            });
        }
        MenuAction::OpenCommitChanges => {
            state.dispatch(Command::OpenCommitChanges {
                root,
                oid,
                focus: None,
            });
            editor_focus.focus();
        }
        MenuAction::RevertCommit => {
            state.dispatch(Command::RevertCommit { root, oid });
        }
        MenuAction::CopyLoogLink => {
            state.dispatch(Command::CopyCommitLink { root, oid });
        }
        _ => {}
    }
}

/// The actions of the commit button's menus and the repository list.
fn perform_general(action: MenuAction, state: &Binding, store: &Snapshot) {
    match action {
        MenuAction::ToggleAmend => state.update(|app| app.ui.commit_amend = !app.ui.commit_amend),
        MenuAction::ToggleSignoff => {
            state.update(|app| app.ui.commit_signoff = !app.ui.commit_signoff)
        }
        MenuAction::UndoCommit => {
            state.dispatch(Command::UndoLastCommit);
        }
        MenuAction::StashAll => {
            state.dispatch(Command::StashAll);
        }
        MenuAction::CommitAndPush => {
            state.dispatch(Command::CommitAndPush);
        }
        MenuAction::AbortOperation => {
            state.dispatch(Command::RequestAbort);
        }
        MenuAction::SelectRepository(index) => {
            let root = store
                .get()
                .repositories
                .values()
                .nth(index)
                .map(|repository| repository.worktree_root.clone());
            if let Some(root) = root {
                state.dispatch(Command::SelectRepository { root });
            }
        }
        _ => {}
    }
}

pub(crate) fn measure(s: &str) -> f32 {
    crate::ui::tabs::measure(s, theme::UI_SIZE, 400)
}

/// The menu's card: as wide as its longest label, kept inside the viewport.
fn menu_card(viewport: UiRect, pos: (f32, f32), entries: &[Entry], label_left: f32) -> UiRect {
    let menu_w = entries
        .iter()
        .map(|entry| match entry {
            Entry::Item { label, .. } | Entry::Message(label) => label_left + measure(label) + 24.0,
            Entry::Separator => 0.0,
        })
        .fold(MENU_W, f32::max);
    let menu_h = PAD * 2.0
        + entries
            .iter()
            .map(|entry| match entry {
                Entry::Item { .. } | Entry::Message(_) => ITEM_H,
                Entry::Separator => SEP_H,
            })
            .sum::<f32>();
    let (x, y) = pos;
    let x = if x + menu_w <= viewport.right {
        x
    } else {
        x - menu_w
    };
    let y = if y + menu_h <= viewport.bottom {
        y
    } else {
        y - menu_h
    };
    let x = x.clamp(viewport.left, (viewport.right - menu_w).max(viewport.left));
    let y = y.clamp(viewport.top, (viewport.bottom - menu_h).max(viewport.top));
    UiRect::new(x, y, x + menu_w, y + menu_h)
}

/// One clickable line of the menu.
struct MenuItem {
    index: usize,
    label: String,
    checked: Option<bool>,
    action: MenuAction,
    hovered: bool,
    label_left: f32,
}

impl MenuItem {
    fn render(
        self,
        rect: UiRect,
        menu: &GitMenu,
        state: &Binding,
        store: &Snapshot,
        editor_focus: &UiFocusHandle,
    ) -> Element {
        let Self {
            index: idx,
            label,
            checked,
            action,
            hovered,
            label_left,
        } = self;
        let hover_state = state.clone();
        let click_state = state.clone();
        let click_store = store.clone();
        let click_focus = editor_focus.clone();
        let target = menu.target.clone();
        let pos = menu.pos;
        let mut row = panel(
            rect,
            if hovered {
                VisualStyle::filled(theme::c().selection)
            } else {
                VisualStyle::default()
            },
        )
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics(Semantics::new(SemanticRole::MenuItem).name(label.clone()))
        .cursor(CursorIcon::Pointer)
        .on_event(UiEventKind::PointerMove, move |_cx, _payload| {
            hover_state.try_update(move |app| {
                let Some(menu) = app.ui.menu.as_mut() else {
                    return false;
                };
                let changed = menu.hover != Some(idx);
                menu.hover = Some(idx);
                changed
            });
        })
        .on_click(move |cx: &mut UiEventContext| {
            click_state.update(|app| app.ui.menu = None);
            perform(
                action,
                &target,
                cx,
                &click_state,
                &click_store,
                &click_focus,
                pos,
            );
        });
        let color = if hovered {
            theme::c().text_bright
        } else {
            theme::c().text_soft
        };
        if checked == Some(true) {
            row = row.child(crate::ui::drawer::drawer_icon(
                "git-menu.check",
                "check",
                UiRect::new(
                    rect.left + 10.0,
                    rect.top + 4.0,
                    rect.left + 24.0,
                    rect.top + 18.0,
                ),
                color,
            ));
        }
        row = row.child(text(
            UiRect::new(
                rect.left + label_left,
                rect.top,
                rect.right - 10.0,
                rect.bottom,
            ),
            label,
            theme::mono(color, theme::UI_SIZE),
        ));
        row
    }
}

pub fn render(
    viewport: UiRect,
    menu: &GitMenu,
    state: Binding,
    store: Snapshot,
    editor_focus: UiFocusHandle,
) -> Element {
    let app = state.get();
    let entries = entries(&menu.target, &app, &store.get());
    let checkable = entries.iter().any(|entry| {
        matches!(
            entry,
            Entry::Item {
                checked: Some(_),
                ..
            }
        )
    });
    let label_left = 10.0 + if checkable { CHECK_W } else { 0.0 };
    let card = menu_card(viewport, menu.pos, &entries, label_left);

    let close_state = state.clone();
    let overlay = panel(viewport, VisualStyle::default())
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down_with_button(move |_cx, pointer, _button| {
            if !card.contains(pointer.point) {
                close_state.update(|app| app.ui.menu = None);
            }
        });
    let clear_state = state.clone();
    let mut surface = theme::bordered(card, theme::c().surface, theme::c().border, 6.0, 1.0)
        .shadow(
            ShadowStyle::new(Color::BLACK)
                .alpha(theme::c().shadow_alpha)
                .offset(0.0, 2.0)
                .blur(3.0),
        )
        .event_policy(EventPolicy::INTERACTIVE)
        .on_event_capture(UiEventKind::PointerMove, move |_cx, _payload| {
            clear_state.try_update(|app| {
                let Some(menu) = app.ui.menu.as_mut() else {
                    return false;
                };
                menu.hover.take().is_some()
            });
        });

    let mut y = card.top + PAD;
    let mut index = 0usize;
    for entry in entries {
        if let Entry::Message(message) = &entry {
            surface = surface.child(text(
                UiRect::new(card.left + 10.0, y, card.right - 10.0, y + ITEM_H),
                message.clone(),
                theme::mono(theme::c().text_dim, theme::UI_SIZE),
            ));
            y += ITEM_H;
            continue;
        }
        let Entry::Item {
            label,
            checked,
            action,
        } = entry
        else {
            let line_y = y + (SEP_H - 1.0) / 2.0;
            surface = surface.child(panel(
                UiRect::new(card.left + 10.0, line_y, card.right - 10.0, line_y + 1.0),
                VisualStyle::filled(theme::c().border),
            ));
            y += SEP_H;
            continue;
        };
        let rect = UiRect::new(card.left + 1.0, y, card.right - 1.0, y + ITEM_H);
        let item = MenuItem {
            index,
            label,
            checked,
            action,
            hovered: menu.hover == Some(index),
            label_left,
        };
        let row = item.render(rect, menu, &state, &store, &editor_focus);
        surface = surface.child(row);
        y += ITEM_H;
        index += 1;
    }
    overlay.child(surface)
}
