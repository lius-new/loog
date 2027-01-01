//! Source Control in the sidebar, and the diff shown over the panes.

use super::super::git::{tree_rows, ChangeRow};
use super::super::icons;
use super::super::kit::text_top;
use super::controls::{link, quiet};
use super::git_ops::{PreviewKind, PreviewOption};
use super::history_detail::wrap;
use super::*;
use crate::features::git::types::RepositoryState;
use crate::features::explorer::ports::FileOpsPort;
use crate::features::git::actions::SyncPlan;
use crate::features::git::commit_selection::{CheckState, CommitChoice};
use crate::features::git::diff_document::ChangeBlock;
use crate::features::git::error::GitErrorKind;
use crate::features::git::DiffRequest;
use crate::features::git::diff_document::{short_oid, DiffDocument, DiffSection};
use crate::domain::identity::ViewId;
use std::sync::Arc;
use crate::features::git::types::PullMode;
use crate::features::git::{ChangeGroup, ChangeKind, ConflictSide, DiffTarget, GitError, GitResult, HeadState};
use crate::features::git::types::comparable_path;
use crate::infrastructure::git::CliGitBackend;
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::explorer_filesystem::ExplorerFilesystem;
use crate::ui::palette::{Choice, Item};
use loog_render::{Key, Modifiers};
use loog_ui::effects::ScrollFade;
use crate::domain::action::ActionRef;
use loog_ui::display::{fold_progress, folding_within, opened, virtual_list};
use loog_ui::forms::{icon_button, ButtonStyle, Joined, Variant};
use loog_ui::icons::Icon;
use loog_ui::kit::{disclosure_of, hot, Mark};

/// The header of the list of changes, and a row of it.
const HEADER_H: f32 = 26.0;
const CHANGE_H: f32 = 24.0;
/// How far each folder level is indented.
const INDENT: f32 = 14.0;
/// A button at the end of a row.
const BUTTON_W: f32 = 20.0;
/// The commit composer while idle, and while its message has the keys.
const IDLE_H: f32 = 77.0;
const OPEN_H: f32 = 141.0;
/// The composer while an operation is unfinished.
const OPERATION_H: f32 = 42.0;
/// The line that says why a command failed.
const NOTE_H: f32 = 20.0;

/// What a button on a changed file's row does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChangeAct {
    OpenFile,
    Discard,
    /// Resolve a conflict with the checked-out side.
    KeepCurrent,
    /// Resolve a conflict with the side being merged in.
    TakeIncoming,
    Resolve,
}

impl ChangeAct {
    fn of(group: ChangeGroup) -> &'static [ChangeAct] {
        match group {
            ChangeGroup::Conflicts => &[Self::OpenFile, Self::KeepCurrent, Self::TakeIncoming, Self::Resolve],
            _ => &[Self::OpenFile, Self::Discard],
        }
    }

    fn icon(self) -> icondata::Icon {
        match self {
            Self::OpenFile => icondata::VsGoToFile,
            Self::Discard => icondata::VsDiscard,
            Self::KeepCurrent => icondata::VsArrowLeft,
            Self::TakeIncoming => icondata::VsArrowRight,
            Self::Resolve => icondata::VsAdd,
        }
    }

    fn name(self, group: ChangeGroup) -> &'static str {
        match self {
            Self::OpenFile => tr("Open File"),
            Self::Discard if group == ChangeGroup::Untracked => tr("Delete File"),
            Self::Discard => tr("Discard Changes"),
            Self::KeepCurrent => tr("Keep Current (Ours)"),
            Self::TakeIncoming => tr("Take Incoming (Theirs)"),
            Self::Resolve => tr("Mark as Resolved"),
        }
    }
}

/// What the menus of Source Control ask for.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum GitAct {
    /// Do this in the repository at this root, which the menu, the question or
    /// the diff that asks for it was about.
    In(PathBuf, Box<GitAct>),
    Diff(PathBuf),
    /// Ask before discarding these files.
    Discard(Vec<PathBuf>),
    ConfirmDiscard(Vec<PathBuf>),
    Resolve(PathBuf, ConflictSide),
    /// Take one block of changes back out of a file.
    DiscardBlock(PathBuf, ChangeBlock),
    MarkResolved(PathBuf),
    ToggleAmend,
    ToggleSignoff,
    ToggleSkipHooks,
    /// Puts this in the commit box.
    UseMessage(String),
    /// Shows Git for another repository of the workspace.
    ShowRepository(PathBuf),
    /// Arranges a rebase of the commits from this one.
    OpenTodo(String),
    TodoAction(usize, crate::features::git::types::RebaseAction),
    CommitAndPush,
    Undo,
    StashAll,
    /// Give up the operation in progress.
    Abort,
    /// A row that only says something.
    Nothing,
    CommitChanges(String),
    Revert(String),
    SwitchBranch(String, bool),
    /// Apply a stash, removing it when popped.
    ApplyStash(String, bool),
    AskDropStash(String, String),
    DropStash(String),
    AskDeleteTag(String),
    DeleteTag(String),
    PushTag(String, String),
    OpenWorktree(PathBuf),
    AskRemoveWorktree(PathBuf),
    RemoveWorktree(PathBuf),
    /// A new branch, from this start or from HEAD, switched to.
    CreateBranch(String, Option<String>),
    /// A folder for this branch beside the repository, the branch made when new.
    CreateWorktree(String, bool),
    AskDeleteBranch(String),
    /// With `true`, though commits would be left behind.
    DeleteBranch(String, bool),
    AskDeleteRemoteBranch(String),
    DeleteRemoteBranch(String),
    ShowHistory(String),
    /// Opens a changed file with who wrote each line beside it.
    Blame(PathBuf),
    /// Opens a changed file with its commits below.
    FileHistory(PathBuf),
    /// Writes this new file into `.gitignore`.
    Ignore(PathBuf),
    Pull(PullMode),
    Push,
    PushTags,
    AskForcePush,
    ForcePush,
    /// To what was checked out before.
    SwitchBack,
    /// Says what an operation on this revision will do, before doing it.
    Preview(PreviewKind, String),
    PreviewOption(PreviewOption),
    /// Does what the dialog previewed.
    Perform,
    /// The changes of `a..b`, `a...b`, or `a..` against the working tree.
    Compare(String),
    Checkout(String),
    /// Takes back this operation and those after it.
    UndoOperation(u64),
    PullAside,
    PullThenPush,
    /// Opens the preview again after its changes were looked at.
    PreviewBack,
    /// Shows what the previewed operation would change.
    PreviewChanges,
    /// Offers the versions one side of a comparison can be; true for the
    /// newer side. At the point given.
    PickSide(String, bool, f32, f32),
    /// Picks the commit this names in the history.
    ShowCommit(String),
    StashTicked,
    FetchRemote(String),
    AskRemoveRemote(String),
    RemoveRemote(String),
}

impl Shell {
    pub(super) fn open_source_control(&mut self) {
        self.git_open = true;
        self.focus = Focus::Commit;
        self.git.refresh();
    }

    /// The repositories of the workspace, to go to one of them.
    pub(super) fn open_repositories(&mut self) {
        let shown = self.git.repository().map(|r| r.worktree_root.clone());
        let items = self
            .git
            .repositories()
            .into_iter()
            .map(|repository| Item {
                title: file_name(&repository.worktree_root),
                detail: repository.worktree_root.display().to_string(),
                shortcut: String::new(),
                category: if shown.as_ref() == Some(&repository.worktree_root) {
                    tr("Current").into()
                } else {
                    String::new()
                },
                choice: Choice::Repository(repository.worktree_root.clone()),
            })
            .collect();
        self.palette = Some(Palette::new(items, tr("Switch to a repository")));
    }

    /// The log of a branch, in the panel below.
    pub(super) fn show_history_of(&mut self, name: String) {
        let current = self.branch().as_deref() == Some(name.as_str());
        self.history.show_branch((!current).then_some(name));
        self.show_dock(super::dock::Dock::Commits);
    }

    pub(super) fn switch_branch(&mut self, name: String, remote: bool) {
        let done = tr_with("Switched to {name}", &[("name", &name)]);
        self.git.run(self.waker.clone(), done, move |backend, root| {
            if remote {
                backend.switch_tracking(root, &name)
            } else {
                backend.switch(root, &name)
            }
        });
    }

    pub(super) fn branch(&self) -> Option<String> {
        Some(match &self.git.repository()?.head {
            HeadState::Branch(name) | HeadState::Unborn(name) => name.clone(),
            HeadState::Detached(oid) => oid.chars().take(8).collect(),
        })
    }

    /// What there is to exchange with the remote, to show beside the branch:
    /// each with its icon, how many commits it moves and its name.
    pub(super) fn sync_offers(&self) -> Vec<(Sync, icondata::Icon, usize, &'static str)> {
        let Some(repository) = self.git.repository() else { return Vec::new() };
        let Some(plan) = crate::features::git::actions::sync_plan(repository) else { return Vec::new() };
        let mut offers = Vec::new();
        match plan {
            SyncPlan::Publish => offers.push((Sync::Push, icondata::VsCloudUpload, 0, tr("Publish branch"))),
            SyncPlan::Fetch => offers.push((Sync::Fetch, icondata::VsSync, 0, tr("Fetch"))),
            _ => {
                if repository.behind > 0 {
                    offers.push((Sync::Pull, icondata::VsArrowDown, repository.behind as usize, tr("Pull changes")));
                }
                if repository.ahead > 0 {
                    offers.push((Sync::Push, icondata::VsArrowUp, repository.ahead as usize, tr("Push changes")));
                }
            }
        }
        offers
    }

    pub(super) fn commit(&mut self) {
        // Mid-operation the button finishes it, and so does its shortcut.
        if let Some(operation) = self.git.operation() {
            if operation.continue_label.is_some() {
                self.continue_operation();
            }
            return;
        }
        self.git.commit(self.waker.clone(), false);
    }

    pub(super) fn continue_operation(&mut self) {
        let Some(repository) = self.git.repository() else { return };
        let state = repository.repository_state;
        let Some(operation) = self.git.operation() else { return };
        let conflicted = self.git.entries.iter().any(|e| e.group == ChangeGroup::Conflicts);
        if operation.continue_label.is_none() {
            return self.git_act(GitAct::Abort);
        }
        if conflicted {
            self.git.error = Some(tr("Resolve the conflicts first").into());
            return;
        }
        self.git.run(self.waker.clone(), tr("Continued").into(), move |git, root| {
            git.continue_operation(root, state)
        });
    }

    pub(super) fn git_sync(&mut self, what: Sync) {
        let publish = self.git.repository().is_some_and(|r| r.upstream.is_none());
        let branch = self.branch();
        let waker = self.waker.clone();
        self.notices.center.withdraw("app", super::git_ops::WAY_KEY);
        self.git.syncing = Some(what);
        let started = match what {
            Sync::Fetch => self.git.run(waker, tr("Fetched").into(), |git, root| git.fetch(root, None, true)),
            Sync::Pull => return self.git_pull(PullMode::Default),
            Sync::Push => self.git.run(waker, tr("Pushed").into(), move |git, root| {
                let remotes = if publish { git.remotes(root)? } else { Vec::new() };
                let origin = remotes.iter().find(|remote| remote.name == "origin");
                let target = origin.or_else(|| remotes.first()).zip(branch.as_deref());
                git.push(root, target.map(|(remote, branch)| (remote.name.as_str(), branch)), false)
            }),
        };
        if !started {
            self.git.syncing = None;
        }
    }

    /// Pulls the way asked for.
    pub(super) fn git_pull(&mut self, mode: PullMode) {
        self.git.syncing = Some(Sync::Pull);
        if !self.git.run(self.waker.clone(), tr("Pulled").into(), move |git, root| git.pull(root, mode)) {
            self.git.syncing = None;
        }
    }

    /// A command that failed stays on as a notification with its whole cause;
    /// one that reached the remote can be tried again from it.
    pub(super) fn report_git_failure(&mut self) {
        let Some(error) = self.git.failure.take() else { return };
        let syncing = self.git.syncing.take();
        // One with a way round it asks, rather than only telling.
        if syncing.is_some_and(|sync| self.offer_way_round(sync, &error)) {
            return;
        }
        let text = error.user_message();
        let (title, again) = match syncing {
            Some(Sync::Fetch) => ("Fetch failed", Some("fetch")),
            Some(Sync::Pull) => ("Pull failed", Some("pull")),
            Some(Sync::Push) => ("Push failed", Some("push")),
            None => ("Git command failed", None),
        };
        let retry = again.map(|what| ActionRef::new("git::Retry", tr("Retry")).with_args(what.as_bytes().to_vec()));
        self.report_failure("git", "Git", title, text, retry);
    }

    pub(super) fn git_act(&mut self, act: GitAct) {
        let waker = self.waker.clone();
        match act {
            GitAct::In(root, act) => {
                self.choose_repository(&root);
                // A repository that has gone takes its commands with it.
                if self.git.repository().is_some_and(|r| comparable_path(&r.worktree_root) == comparable_path(&root)) {
                    self.git_act(*act);
                } else {
                    self.dialog = None;
                }
            }
            GitAct::Diff(path) => {
                if let Some(entry) = self.entry_of(&path) {
                    self.open_change(entry, None);
                }
            }
            act @ (GitAct::Blame(_) | GitAct::FileHistory(_)) => {
                let (path, blame) = match act {
                    GitAct::Blame(path) => (path, true),
                    GitAct::FileHistory(path) => (path, false),
                    _ => return,
                };
                let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
                self.run(Command::Open(root.join(path)));
                if blame {
                    self.blame_column = true;
                } else {
                    self.history.show_file();
                    self.show_dock(super::dock::Dock::Commits);
                }
            }
            GitAct::Ignore(path) => {
                let done = tr_with("Ignored {path}", &[("path", &path.display().to_string())]);
                self.git.run(waker, done, move |_, root| ignore(root, &path));
            }
            GitAct::Discard(paths) => self.ask_discard(paths),
            GitAct::ConfirmDiscard(paths) => {
                self.dialog = None;
                self.discard(paths);
            }
            GitAct::DiscardBlock(path, block) => {
                self.dialog = None;
                let done = tr_with("Discarded {path}", &[("path", &path.display().to_string())]);
                self.git.run(waker, done, move |git, root| discard_block(git, root, &path, block));
            }
            GitAct::Resolve(path, side) => {
                let done = tr_with("Resolved {path}", &[("path", &path.display().to_string())]);
                self.git.run(waker, done, move |git, root| git.resolve_conflict(root, &path, side));
            }
            GitAct::MarkResolved(path) => {
                let done = tr_with("Resolved {path}", &[("path", &path.display().to_string())]);
                self.git.run(waker, done, move |git, root| git.stage(root, &[path]));
            }
            GitAct::ToggleAmend => self.git.amend = !self.git.amend,
            GitAct::ToggleSignoff => self.git.signoff = !self.git.signoff,
            GitAct::OpenTodo(oid) => self.open_todo(oid),
            GitAct::TodoAction(at, action) => self.set_todo_action(at, action),
            GitAct::ShowRepository(root) => self.choose_repository(&root),
            GitAct::ToggleSkipHooks => self.git.skip_hooks = !self.git.skip_hooks,
            GitAct::UseMessage(text) => {
                self.git.message.set(&text);
                self.focus = Focus::Commit;
            }
            GitAct::CommitAndPush => self.git.commit(waker, true),
            GitAct::Undo => self.git.undo_commit(waker),
            act @ (GitAct::Nothing
            | GitAct::CommitChanges(_)
            | GitAct::Revert(_)
            | GitAct::SwitchBranch(..)
            | GitAct::ApplyStash(..)
            | GitAct::AskDropStash(..)
            | GitAct::DropStash(_)
            | GitAct::AskDeleteTag(_)
            | GitAct::DeleteTag(_)
            | GitAct::PushTag(..)
            | GitAct::OpenWorktree(_)
            | GitAct::AskRemoveWorktree(_)
            | GitAct::RemoveWorktree(_)) => self.history_act(act),
            act @ (GitAct::CreateBranch(..)
            | GitAct::CreateWorktree(..)
            | GitAct::AskDeleteBranch(_)
            | GitAct::DeleteBranch(..)
            | GitAct::AskDeleteRemoteBranch(_)
            | GitAct::DeleteRemoteBranch(_)
            | GitAct::ShowHistory(_)
            | GitAct::Pull(_)
            | GitAct::Push
            | GitAct::PushTags
            | GitAct::AskForcePush
            | GitAct::ForcePush
            | GitAct::SwitchBack
            | GitAct::FetchRemote(_)
            | GitAct::AskRemoveRemote(_)
            | GitAct::RemoveRemote(_)) => self.branch_act(act),
            act @ (GitAct::Preview(..)
            | GitAct::PreviewOption(_)
            | GitAct::Perform
            | GitAct::Compare(_)
            | GitAct::Checkout(_)
            | GitAct::UndoOperation(_)
            | GitAct::PullAside
            | GitAct::PullThenPush
            | GitAct::PreviewBack
            | GitAct::PreviewChanges
            | GitAct::PickSide(..)
            | GitAct::ShowCommit(_)
            | GitAct::StashTicked) => self.commit_act(act),
            GitAct::StashAll => {
                if self.git.entries.is_empty() {
                    self.git.error = Some(tr("There are no changes to stash").into());
                } else if self.unsaved(self.git.entries.iter().map(|e| e.request.path.as_path())) {
                    self.git.error = Some(tr("Save or revert the open editor changes before stashing").into());
                } else if self.git.run(waker, tr("Stashed the changes").into(), |git, root| {
                    git.stash_push(root, None, true, false).map(drop)
                }) {
                    self.git.hide(None);
                }
            }
            GitAct::Abort => {
                let Some(state) = self.git.repository().map(|r| r.repository_state) else { return };
                self.git.run(waker, tr("Aborted").into(), move |git, root| git.abort_operation(root, state));
            }
        }
    }

    fn entry_of(&self, path: &Path) -> Option<usize> {
        self.git.entries.iter().position(|e| e.request.path == path)
    }

    /// Whether an open document holds unsaved changes to one of `paths`.
    pub(super) fn unsaved<'a>(&self, paths: impl Iterator<Item = &'a Path>) -> bool {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return false };
        let dirty: Vec<PathBuf> = self
            .workspace
            .core
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .filter_map(|d| d.meta.local_path())
            .map(Path::to_path_buf)
            .collect();
        let mut paths = paths.map(|path| root.join(path));
        !dirty.is_empty() && paths.any(|path| dirty.iter().any(|open| open == &path))
    }

    /// Asks before throwing changes away.
    fn ask_discard(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if self.unsaved(paths.iter().map(PathBuf::as_path)) {
            self.git.error = Some(tr("Save or revert the open editor changes before discarding").into());
            return;
        }
        let untracked = paths
            .iter()
            .filter(|path| {
                self.entry_of(path).is_some_and(|at| self.git.entries[at].group == ChangeGroup::Untracked)
            })
            .count();
        let title = match paths.as_slice() {
            [path] if untracked == 0 => tr_with("Discard changes to {name}?", &[("name", &file_name(path))]),
            [path] => tr_with("Delete {name}?", &[("name", &file_name(path))]),
            _ => tr_with("Discard changes to {count} files?", &[("count", &paths.len().to_string())]),
        };
        let remote = self
            .git
            .repository()
            .is_some_and(|r| crate::infrastructure::git::remote::is_remote(&r.worktree_root));
        let message = if untracked == 0 {
            tr("Your changes will be lost. This cannot be undone.")
        } else if untracked == paths.len() && !remote {
            tr("Untracked files are moved to the trash.")
        } else if untracked == paths.len() {
            tr("Untracked files are deleted. This cannot be undone.")
        } else if !remote {
            tr("Changes to tracked files will be lost; untracked files are moved to the trash.")
        } else {
            tr("Changes to tracked files will be lost and untracked files are deleted. This cannot be undone.")
        };
        let confirm = if untracked == 0 { tr("Discard") } else { tr("Discard and Delete") };
        self.dialog = Some(Dialog {
            title,
            message: message.into(),
            parts: Vec::new(),
            link: None,
            buttons: vec![
                (tr("Cancel"), Command::Dismiss),
                (confirm, Command::Git(self.in_shown(GitAct::ConfirmDiscard(paths)))),
            ],
            selected: 0,
        });
    }

    fn discard(&mut self, paths: Vec<PathBuf>) {
        let (untracked, tracked): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| {
            self.entry_of(path).is_some_and(|at| self.git.entries[at].group == ChangeGroup::Untracked)
        });
        let count = untracked.len() + tracked.len();
        let done = tr_with("Discarded {count} files", &[("count", &count.to_string())]);
        let gone = tracked.iter().chain(&untracked).cloned().collect();
        let started = self.git.run(self.waker.clone(), done, move |git, root| {
            if !tracked.is_empty() {
                git.restore_worktree(root, &tracked)?;
            }
            if untracked.is_empty() {
                return Ok(());
            }
            // Only a repository on this machine has a trash to move files to.
            if crate::infrastructure::git::remote::is_remote(root) {
                return git.clean_untracked(root, &untracked);
            }
            for path in &untracked {
                ExplorerFilesystem.move_to_trash(&root.join(path)).map_err(|message| {
                    GitError::new(GitErrorKind::Io, message)
                })?;
            }
            Ok(())
        });
        if started {
            self.git.hide(Some(gone));
        }
    }

    /// `act` bound to the repository shown now, for a menu or a question that
    /// may be answered after another is shown.
    pub(super) fn in_shown(&self, act: GitAct) -> GitAct {
        match self.git.repository() {
            Some(repository) => GitAct::In(repository.worktree_root.clone(), Box::new(act)),
            None => act,
        }
    }

    /// Shows the repository at `root` in Source Control and the history.
    pub(super) fn choose_repository(&mut self, root: &Path) {
        if self.git.choose(root) {
            self.history.leave();
        }
    }

    /// Keeps the shown repository that of the tab in front, when that changes:
    /// choosing one in the list holds until another tab is gone to.
    pub(super) fn follow_repository(&mut self) {
        let Some(view) = self.workspace.pane(self.workspace.active_pane()).and_then(|pane| pane.active()) else { return };
        let path = match self.workspace.diff_tab(view) {
            Some(document) => Some(document.repository_root.clone()),
            None => self.workspace.active_path().map(Path::to_path_buf),
        };
        let root = path.and_then(|path| self.git.root_of(&path));
        let front = Some((view, root));
        if self.git.followed_front == front {
            return;
        }
        if let Some((_, Some(root))) = &front {
            self.choose_repository(&root.clone());
        }
        self.git.followed_front = front;
    }
    pub(super) fn show_diff(&mut self, entry: usize) {
        let Some(path) = self.git.entries.get(entry).map(|e| e.request.path.clone()) else { return };
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        self.git.selected = Some(entry);
        let request = DiffRequest { repository_root: root, path: PathBuf::new(), target: DiffTarget::Changes };
        self.open_diff(request, None, Some(path), None);
    }

    /// This file's changes alone, in a tab of their own.
    pub(super) fn open_change(&mut self, entry: usize, pane: Option<PaneId>) {
        let Some(request) = self.git.entries.get(entry).map(|e| e.request.clone()) else { return };
        self.git.selected = Some(entry);
        self.open_diff(request, None, None, pane);
    }

    /// Picks files as a list does, and shows the diff of the one clicked.
    pub(super) fn press_change(&mut self, entry: usize, ctrl: bool, shift: bool) {
        let Some(path) = self.git.entries.get(entry).map(|e| e.request.path.clone()) else { return };
        if ctrl {
            if self.git.picked.is_empty() {
                let first = self.git.anchor.clone().filter(|anchor| *anchor != path);
                self.git.picked.extend(first);
            }
            if !self.git.picked.remove(&path) {
                self.git.picked.insert(path.clone());
            }
            self.git.anchor = Some(path);
            return;
        }
        // A conflicted file is settled with both sides beside it.
        if !shift && self.git.entries[entry].group == ChangeGroup::Conflicts {
            self.git.picked.clear();
            self.git.anchor = Some(path.clone());
            self.git.selected = Some(entry);
            return self.open_merge(path);
        }
        if shift {
            // The range runs over the files as they are listed.
            let listed: Vec<PathBuf> = self
                .git
                .rows
                .iter()
                .filter_map(|row| match row {
                    ChangeRow::File { entry, .. } => Some(self.git.entries.get(*entry)?.request.path.clone()),
                    ChangeRow::Folder { .. } => None,
                })
                .collect();
            let from = self.git.anchor.as_ref().and_then(|a| listed.iter().position(|p| p == a));
            let to = listed.iter().position(|p| *p == path);
            if let (Some(from), Some(to)) = (from, to) {
                self.git.picked = listed[from.min(to)..=from.max(to)].iter().cloned().collect();
                return;
            }
        }
        self.git.picked.clear();
        self.git.anchor = Some(path);
        // Let go where it is pressed, it opens; moved, it is taken to a pane.
        let (x, y) = self.pointer;
        self.pick_up(Drag::Change(entry), x, y, 1, None);
    }

    pub(super) fn act_on_change(&mut self, entry: usize, act: ChangeAct) {
        let Some(path) = self.git.entries.get(entry).map(|e| e.request.path.clone()) else { return };
        match act {
            ChangeAct::OpenFile => {
                let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
                self.run(Command::Open(root.join(path)));
            }
            ChangeAct::Discard => self.git_act(GitAct::Discard(vec![path])),
            ChangeAct::KeepCurrent => self.git_act(GitAct::Resolve(path, ConflictSide::Ours)),
            ChangeAct::TakeIncoming => self.git_act(GitAct::Resolve(path, ConflictSide::Theirs)),
            ChangeAct::Resolve => self.git_act(GitAct::MarkResolved(path)),
        }
    }

    pub(super) fn tick_change(&mut self, entry: usize) {
        let Some(change) = self.git.entries.get(entry) else { return };
        if change.group == ChangeGroup::Conflicts {
            return;
        }
        let (path, untracked) = (change.request.path.clone(), change.group == ChangeGroup::Untracked);
        self.git.choices.toggle_file(path, untracked);
    }

    /// The header's box takes every change, or none once all are taken.
    pub(super) fn tick_all(&mut self) {
        let all = self.ticked() != CheckState::Checked;
        let files: Vec<(PathBuf, bool)> =
            self.git.takeable().map(|(path, untracked)| (path.to_path_buf(), untracked)).collect();
        self.git.choices.set_all(files.iter().map(|(path, untracked)| (path.as_path(), *untracked)), all);
    }

    /// How much of the list the next commit takes.
    fn ticked(&self) -> CheckState {
        let (mut files, mut taken, mut partly) = (0, 0, false);
        for (path, untracked) in self.git.takeable() {
            files += 1;
            match self.git.choices.choice(path, untracked).check_state() {
                CheckState::Checked => taken += 1,
                CheckState::Partial => partly = true,
                CheckState::Unchecked => {}
            }
        }
        match taken {
            0 if !partly => CheckState::Unchecked,
            n if n == files => CheckState::Checked,
            _ => CheckState::Partial,
        }
    }

    pub(super) fn fold_changes(&mut self) {
        self.git.shut = !self.git.shut;
        self.git.turning = Some((None, self.git.shut));
    }

    pub(super) fn fold_folder(&mut self, row: usize) {
        let Some(ChangeRow::Folder { path, .. }) = self.git.rows.get(row) else { return };
        let path = path.clone();
        let shutting = !self.git.closed.remove(&path);
        if shutting {
            self.git.closed.insert(path.clone());
        }
        self.git.turning = Some((Some(path), shutting));
    }

    pub(super) fn discard_folder(&mut self, row: usize) {
        let Some(ChangeRow::Folder { inside, .. }) = self.git.rows.get(row) else { return };
        let paths = inside
            .iter()
            .filter_map(|&at| self.git.entries.get(at))
            .filter(|e| e.group != ChangeGroup::Conflicts)
            .map(|e| e.request.path.clone())
            .collect();
        self.git_act(GitAct::Discard(paths));
    }

    /// The menu of a changed file.
    pub(super) fn change_menu(&mut self, x: f32, y: f32, entry: usize) {
        let Some(change) = self.git.entries.get(entry) else { return };
        let (path, group) = (change.request.path.clone(), change.group);
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        // Right-clicking outside what is picked starts over.
        if !self.git.picked.contains(&path) {
            self.git.picked.clear();
            self.git.anchor = Some(path.clone());
        }
        let git = |label: &'static str, act: GitAct| MenuItem::new(tr(label), Command::Git(self.in_shown(act)));
        let rows = if self.git.picked.len() > 1 {
            vec![git("Discard Changes", GitAct::Discard(self.git.picked.iter().cloned().collect()))]
        } else {
            let whole = root.join(&path);
            let there = whole.exists();
            let untracked = group == ChangeGroup::Untracked;
            let mut rows = vec![
                git("Open Changes", GitAct::Diff(path.clone())),
                MenuItem::new(tr("Open File"), Command::Open(whole.clone())).enabled(there),
                git("Blame", GitAct::Blame(path.clone())).enabled(there && !untracked),
                git("File History", GitAct::FileHistory(path.clone())).enabled(there && !untracked),
            ];
            match group {
                ChangeGroup::Conflicts => rows.extend([
                    git("Keep Current (Ours)", GitAct::Resolve(path.clone(), ConflictSide::Ours)).ruled(),
                    git("Take Incoming (Theirs)", GitAct::Resolve(path.clone(), ConflictSide::Theirs)),
                    git("Mark as Resolved", GitAct::MarkResolved(path.clone())),
                ]),
                ChangeGroup::Untracked => rows.extend([
                    git("Delete File…", GitAct::Discard(vec![path.clone()])).ruled(),
                    git("Add to .gitignore", GitAct::Ignore(path.clone()))
                        .enabled(!crate::infrastructure::git::remote::is_remote(&root)),
                ]),
                _ => rows.push(git("Discard Changes…", GitAct::Discard(vec![path.clone()])).ruled()),
            }
            rows.extend([
                MenuItem::new(tr("Copy Path"), Command::CopyText(whole.display().to_string())).ruled(),
                MenuItem::new(tr("Copy Relative Path"), Command::CopyText(path.display().to_string())),
                MenuItem::new(tr("Reveal in File Explorer"), Command::Reveal(whole)),
            ]);
            rows
        };
        self.popup = Some(super::menus::context_menu(x, y, rows));
    }

    /// The menu beside the commit button, standing on `below`.
    pub(super) fn commit_menu(&mut self, below: Rect) {
        let git = |label: &'static str, act: GitAct| MenuItem::new(tr(label), Command::Git(self.in_shown(act)));
        let rows = match self.git.operation() {
            // The message is unused mid-operation, so the menu offers the way out.
            Some(operation) => vec![git(operation.abort_label, GitAct::Abort)],
            None => vec![
                git("Commit and Push", GitAct::CommitAndPush).enabled(self.git.blocked().is_none()),
                git("Amend Last Commit", GitAct::ToggleAmend).checked(self.git.amend).ruled(),
                git("Sign Off", GitAct::ToggleSignoff).checked(self.git.signoff),
                git("Skip Hooks (--no-verify)", GitAct::ToggleSkipHooks).checked(self.git.skip_hooks),
                git("Stash Ticked Changes", GitAct::StashTicked).ruled(),
                git("Stash Everything", GitAct::StashAll),
                git("Undo Last Commit", GitAct::Undo),
            ],
        };
        let mut popup = super::menus::list_menu(below.x + below.w - 288.0, 0.0, rows);
        popup.above = Some(below.y - 4.0);
        self.popup = Some(popup);
    }

    /// The user's recent messages and the repository's template, to start from.
    /// Opens at once with what has been read ahead, and reads it again for the
    /// next time; with nothing read yet, opens when it arrives.
    pub(super) fn message_menu(&mut self, below: Rect) {
        self.git.starts_wanted = Some(below);
        self.open_wanted_messages();
        self.git.read_starts();
    }

    pub(super) fn open_wanted_messages(&mut self) {
        let Some(below) = self.git.starts_wanted else { return };
        let (recent, template) = match self.git.starts() {
            None => return,
            Some(Ok(starts)) => (starts.recent.clone(), starts.template.clone()),
            Some(Err(error)) => {
                let error = error.user_message();
                self.git.starts_wanted = None;
                return self.tell(crate::domain::notification_center::Severity::Error, error);
            }
        };
        self.git.starts_wanted = None;
        // Something else has been opened while they were read.
        if self.covered() {
            return;
        }
        let mut rows: Vec<MenuItem> = recent
            .into_iter()
            .map(|message| {
                let subject = message.lines().next().unwrap_or_default();
                let label = match subject.char_indices().nth(40) {
                    Some((at, _)) => format!("{}…", &subject[..at]),
                    None => subject.to_owned(),
                };
                MenuItem::new(label, Command::Git(self.in_shown(GitAct::UseMessage(message))))
            })
            .collect();
        if let Some(template) = template {
            let item = self.git_item("Use Commit Template", GitAct::UseMessage(template));
            rows.push(if rows.is_empty() { item } else { item.ruled() });
        }
        if rows.is_empty() {
            return self.tell(crate::domain::notification_center::Severity::Info, tr("No earlier messages in this repository"));
        }
        let mut popup = super::menus::list_menu(below.x + below.w - 288.0, 0.0, rows);
        popup.above = Some(below.y - 4.0);
        self.popup = Some(popup);
    }

    pub(super) fn commit_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let edit = &mut self.git.message.edit;
        let (text, caret) = (edit.text(), edit.caret());
        let start = text[..caret].rfind('\n').map_or(0, |at| at + 1);
        let end = text[caret..].find('\n').map_or(text.len(), |at| caret + at);
        let column = text[start..caret].chars().count();
        let along = |from: usize, to: usize| {
            text[from..to].char_indices().nth(column).map_or(to, |(at, _)| from + at)
        };
        let target = match key {
            Key::Home if !mods.ctrl => Some(start),
            Key::End if !mods.ctrl => Some(end),
            Key::Up if start > 0 => {
                let above = text[..start - 1].rfind('\n').map_or(0, |at| at + 1);
                Some(along(above, start - 1))
            }
            Key::Down if end < text.len() => {
                let below = text[end + 1..].find('\n').map_or(text.len(), |at| end + 1 + at);
                Some(along(end + 1, below))
            }
            _ => None,
        };
        if let Some(to) = target {
            edit.press(to, 1, mods.shift);
            return true;
        }
        match key {
            Key::Enter if mods.ctrl => self.commit(),
            Key::Enter => self.git.message.edit.insert("\n"),
            Key::Escape => self.focus = Focus::Text,
            _ => return false,
        }
        true
    }

    /// The drawer: the changes of the next commit, and below them its message.
    pub(super) fn draw_git(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::GitArea);
        // While only commits are read, the list is what the one in front touched.
        if let Some((_, document)) = self.shown_commit() {
            return self.draw_commit_files(canvas, area, &document);
        }
        if self.git.repository().is_none() {
            let note = match (&self.git.error, self.explorer.root(), &self.git.snapshot) {
                (Some(error), _, _) => error.as_str(),
                (None, None, _) => tr("Open a folder first"),
                (None, Some(_), None) => tr("Detecting Git and scanning repositories…"),
                (None, Some(_), Some(_)) => tr("Open a Git repository to use Source Control."),
            };
            canvas.text_fit(area.x + 14.0, area.y + 18.0, area.w - 28.0, UI_SIZE, c().text_dim, note);
            return;
        }
        let height = if self.git.operation().is_some() {
            OPERATION_H
        } else {
            let open = self.focus == Focus::Commit;
            let p = opened(&mut self.controls.ui, loog_ui::core::id("git composer"), open);
            IDLE_H + (OPEN_H - IDLE_H) * p
        };
        let top = (area.y + area.h - height).max(area.y);
        let note = self.git.error.clone();
        let note_h = if note.is_some() { NOTE_H } else { 0.0 };
        let under = self.draw_target(canvas, Rect::new(area.x, area.y + 4.0, area.w, (top - note_h - area.y - 4.0).max(0.0)));
        let under = self.draw_staged_note(canvas, Rect::new(area.x, under, area.w, (top - note_h - under).max(0.0)));
        let list = Rect::new(area.x, under, area.w, (top - note_h - under).max(0.0));
        self.draw_changes(canvas, list);
        if let Some(note) = note {
            canvas.text_fit(area.x + 12.0, top - NOTE_H + 3.0, area.w - 24.0, 12.0, c().error, &note);
        }
        self.draw_composer(canvas, Rect::new(area.x, top, area.w, height));
    }

    /// What the next commit goes to: the repository where there are several,
    /// the branch, and how far it is from its remote. Returns where what
    /// follows starts.
    fn draw_target(&mut self, canvas: &mut Canvas<'_>, area: Rect) -> f32 {
        let repositories = self.git.repositories().len();
        let Some(repository) = self.git.repository() else { return area.y };
        let name = file_name(&repository.worktree_root);
        let detached = match &repository.head {
            HeadState::Detached(oid) => Some(oid.chars().take(7).collect::<String>()),
            _ => None,
        };
        let title: String = match (repository.repository_state, &repository.head) {
            (RepositoryState::MergeInProgress, _) => tr("Merge in progress").into(),
            (RepositoryState::RebaseInProgress, _) => tr("Rebase in progress").into(),
            (RepositoryState::CherryPickInProgress, _) => tr("Cherry-pick in progress").into(),
            (RepositoryState::RevertInProgress, _) => tr("Revert in progress").into(),
            (RepositoryState::Bisecting, _) => tr("Bisect in progress").into(),
            (_, HeadState::Detached(_)) => tr("Commit to detached HEAD").into(),
            (_, HeadState::Branch(branch) | HeadState::Unborn(branch)) => {
                tr_with("Commit to {name}", &[("name", branch)])
            }
        };
        let idle = self.git.operation().is_none();
        let far: Vec<(String, Color)> = match (&repository.upstream, &detached) {
            (Some(upstream), _) => {
                let behind = repository.behind.to_string();
                let pull = if repository.behind > 0 { c().warning } else { c().text_dim };
                vec![
                    (upstream.name.clone(), c().text_dim),
                    (tr_with("{count} to push", &[("count", &repository.ahead.to_string())]), c().text_dim),
                    (tr_with("{count} to pull", &[("count", &behind)]), pull),
                ]
            }
            (None, Some(oid)) => vec![(tr_with("at {oid}", &[("oid", oid)]), c().text_dim)],
            (None, None) => vec![(tr("Not published yet").into(), c().text_dim)],
        };

        let mut y = area.y + 3.0;
        if repositories > 1 {
            let row = Rect::new(area.x + 4.0, y, (area.w - 8.0).max(0.0), 22.0);
            self.styled_control(canvas, row, "", quiet(), Hit::Repositories);
            let middle = row.y + row.h * 0.5;
            let count = tr_with("{count} repositories", &[("count", &repositories.to_string())]);
            let count_w = canvas.text_width(11.0, &count);
            let room = (row.w - count_w - 56.0).max(0.0);
            let name_w = canvas.text_width(UI_SIZE, &name).min(room).ceil();
            icons::draw(canvas, icondata::VsFolder, row.x + 12.0, middle, 13.0, c().text_muted);
            canvas.text_fit(row.x + 24.0, text_top(row, UI_SIZE), name_w, UI_SIZE, c().text_muted, &name);
            icons::draw(canvas, icondata::VsChevronDown, row.x + 34.0 + name_w, middle, 12.0, c().text_muted);
            canvas.text(row.x + row.w - 6.0 - count_w, text_top(row, 11.0), 11.0, c().text_faint, &count);
            y += row.h + 2.0;
        }
        let line = Rect::new(area.x + 10.0, y, (area.w - 20.0).max(0.0), 22.0);
        icons::draw(canvas, icondata::LuGitBranch, line.x + 6.0, line.y + line.h * 0.5, 13.0, c().text_muted);
        canvas.text_fit(line.x + 18.0, text_top(line, UI_SIZE), (line.w - 18.0).max(0.0), UI_SIZE, c().text_bright, &title);
        let line = Rect::new(line.x, line.y + line.h, line.w, 18.0);
        let mut x = line.x;
        for (words, color) in far {
            canvas.text_fit(x, text_top(line, 12.0), (line.x + line.w - x).max(0.0), 12.0, color, &words);
            x += canvas.text_width(12.0, &words) + 10.0;
        }
        let end = line.y + line.h + 7.0;
        loog_ui::display::rule(canvas, Rect::new(area.x, end, area.w, 1.0), c().border);
        let under = Rect::new(area.x, end + 1.0, area.w, (area.y + area.h - end - 1.0).max(0.0));
        match detached {
            Some(_) if idle => {
                let words = tr("Commits made here belong to no branch.");
                self.draw_note(canvas, under, words, Some((tr("Create a branch"), Hit::BranchHere)))
            }
            _ => under.y,
        }
    }

    /// Says why only some files are ticked: the boxes show what is staged.
    /// Returns where the list starts.
    fn draw_staged_note(&mut self, canvas: &mut Canvas<'_>, area: Rect) -> f32 {
        let partial = self.git.takeable().any(|(path, untracked)| {
            self.git.choices.choice(path, untracked).check_state() == CheckState::Partial
        });
        // Mid-operation, Git may hold uncommitted edits until it ends.
        if self.git.operation().is_some() {
            let held = self.git.repository().is_some_and(|repository| {
                ["MERGE_AUTOSTASH", "rebase-merge/autostash", "rebase-apply/autostash"]
                    .iter()
                    .any(|name| repository.git_dir.join(name).exists())
            });
            if !held {
                return area.y;
            }
            let words = tr("Your uncommitted changes are set aside and come back when this ends.");
            return self.draw_note(canvas, area, words, None);
        }
        if !self.git.choices.mirrors_index() || !partial {
            return area.y;
        }
        let words = tr("Ticks match what is already staged.");
        self.draw_note(canvas, area, words, Some((tr("Tick everything"), Hit::ChangesTick)))
    }

    /// A few words with what to do about them, over a rule. Returns where what
    /// follows starts.
    fn draw_note(&mut self, canvas: &mut Canvas<'_>, area: Rect, words: &str, action: Option<(&str, Hit)>) -> f32 {
        const LINE: f32 = 18.0;
        let wide = (area.w - 20.0).max(0.0);
        let lines = wrap(canvas, words, wide);
        let action_w = action.as_ref().map_or(0.0, |(action, _)| canvas.text_width(UI_SIZE, action) + 8.0);
        let last = lines.last().map_or(0.0, |line| canvas.text_width(12.0, line));
        let beside = action.is_none() || last + 2.0 + action_w <= wide;
        let height = (lines.len() + usize::from(!beside)) as f32 * LINE + 13.0;
        if area.h < height + CHANGE_H * 3.0 {
            return area.y;
        }
        for (at, line) in lines.iter().enumerate() {
            let r = Rect::new(area.x + 10.0, area.y + 6.0 + at as f32 * LINE, wide, LINE);
            canvas.text(r.x, text_top(r, 12.0), 12.0, c().text_muted, line);
        }
        if let Some((action, hit)) = action {
            let (x, row) = if beside { (last + 2.0, lines.len().saturating_sub(1)) } else { (0.0, lines.len()) };
            let spot = Rect::new(area.x + 10.0 + x, area.y + 6.0 + row as f32 * LINE, action_w, LINE);
            self.styled_control(canvas, spot, action, link(), hit);
        }
        loog_ui::display::rule(canvas, Rect::new(area.x, area.y + height - 1.0, area.w, 1.0), c().border);
        area.y + height
    }

    /// Starts a branch where HEAD is, to keep what is committed there.
    pub(super) fn branch_here(&mut self) {
        let Some(HeadState::Detached(oid)) = self.git.repository().map(|r| r.head.clone()) else { return };
        self.prompt_name(super::files::Naming::BranchAt(oid));
    }

    /// The changed lines of a file, where Git has counted them.
    fn lines_changed(&self, path: &Path) -> Option<u32> {
        let stat = self.git.repository()?.files.get(path)?.stat.as_ref()?;
        Some(stat.additions + stat.deletions)
    }

    /// What the next commit takes, in files and lines.
    fn commit_summary(&self) -> String {
        let (mut files, mut lines, mut counted) = (0, 0, true);
        for entry in self.git.entries.iter().filter(|e| e.group != ChangeGroup::Conflicts) {
            match self.git.choice(entry) {
                CommitChoice::Blocks(blocks) if !blocks.is_empty() => {
                    files += 1;
                    lines += blocks.iter().map(|b| (b.old_lines + b.new_lines) as u32).sum::<u32>();
                }
                CommitChoice::Included => {
                    files += 1;
                    match self.lines_changed(&entry.request.path) {
                        Some(more) => lines += more,
                        None => counted = false,
                    }
                }
                _ => {}
            }
        }
        let many = if files == 1 { "{count} file" } else { "{count} files" };
        let mut summary = tr_with(many, &[("count", &files.to_string())]);
        if counted {
            let many = if lines == 1 { "{count} line" } else { "{count} lines" };
            summary = format!("{summary}, {}", tr_with(many, &[("count", &lines.to_string())]));
        }
        summary
    }

    /// The commit whose files the drawer lists: only when every diff in sight
    /// is a commit's, the one of the pane in front first.
    pub(super) fn shown_commit(&self) -> Option<(ViewId, Arc<DiffDocument>)> {
        let active = self.workspace.active_pane();
        let mut panes = self.workspace.core.layout().leaves();
        panes.sort_by_key(|pane| *pane != active);
        let shown: Vec<(ViewId, Arc<DiffDocument>)> = panes
            .into_iter()
            .filter_map(|pane| {
                let view = self.workspace.pane(pane)?.active()?;
                Some((view, self.workspace.diff_tab(view)?))
            })
            .collect();
        // A comparison of two versions is not a commit: the next one stays.
        let commit = |document: &DiffDocument| document.revision.as_deref().is_some_and(|r| !r.contains(".."));
        if !shown.iter().all(|(_, document)| commit(document)) {
            return None;
        }
        shown.into_iter().next()
    }

    /// The files of a commit, to go to in its diff. Nothing here is chosen,
    /// written or discarded.
    fn draw_commit_files(&mut self, canvas: &mut Canvas<'_>, area: Rect, document: &DiffDocument) {
        let files = document.sections.as_deref().unwrap_or_default();
        let header = Rect::new(area.x, area.y + 4.0, area.w, HEADER_H);
        let revision = document.revision.as_deref().unwrap_or_default();
        let mut title = short_oid(revision).to_owned();
        if let Some(subject) = self.history.subject(revision) {
            title.push_str("  ");
            title.push_str(subject);
        }
        canvas.text_fit(header.x + 12.0, text_top(header, 12.0), header.w - 48.0, 12.0, c().text_muted, &title);
        let toggle = Rect::new(header.x + header.w - 26.0, header.y + 3.0, BUTTON_W, header.h - 6.0);
        let (icon, name) = if self.git.tree {
            (icondata::VsListFlat, tr("View as List"))
        } else {
            (icondata::VsListTree, tr("Group by Folder"))
        };
        icon_button(canvas, &mut self.controls.ui, loog_ui::core::id("git group"), toggle, name, false, |canvas, x, y, ink| {
            icons::draw(canvas, icon, x, y, 14.0, ink.fade(0.75));
        });
        self.hits.push(toggle, Hit::ChangesTree);
        let body = Rect::new(area.x, header.y + header.h + 2.0, area.w, (area.y + area.h - header.y - header.h - 2.0).max(0.0));

        let turning = self.git.commit.turning.clone().map(|(path, shutting, turn)| {
            let name = loog_ui::core::id(&format!("commit fold {turn}"));
            (path, shutting, fold_progress(&mut self.controls.ui, name, shutting))
        });
        let turning = match turning {
            Some((_, shutting, p)) if p == if shutting { 0.0 } else { 1.0 } => {
                self.git.commit.turning = None;
                None
            }
            turning => turning,
        };
        let rows = if self.git.tree {
            let closed = &self.git.commit.closed;
            let folding = turning.as_ref().map(|(path, ..)| path.as_path());
            let paths = files.iter().map(|file| file.document.path.as_path());
            tree_rows(paths, &|path| folding == Some(path) || !closed.contains(path))
        } else {
            (0..files.len()).map(|entry| ChangeRow::File { entry, depth: 0 }).collect()
        };
        let block = turning.as_ref().and_then(|(path, _, p)| {
            let at = rows.iter().position(|row| matches!(row, ChangeRow::Folder { path: p, .. } if p == path))?;
            let ChangeRow::Folder { depth, .. } = rows[at] else { return None };
            let under = |row: &&ChangeRow| match row {
                ChangeRow::Folder { depth: d, .. } | ChangeRow::File { depth: d, .. } => *d > depth,
            };
            Some((at + 1, rows[at + 1..].iter().take_while(under).count(), *p))
        });
        let marks: Vec<Option<Mark>> = rows
            .iter()
            .map(|row| match row {
                ChangeRow::File { entry, .. } => {
                    let selected = self.git.commit.selected.as_deref() == Some(&*files[*entry].document.path);
                    selected.then_some(Mark::Selected)
                }
                ChangeRow::Folder { .. } => None,
            })
            .collect();
        self.set_change_guides(&rows, &marks, body);
        let mut scroll = self.git.commit.scroll;
        let scrolled = scroll;
        let length = rows.len() as f32 * CHANGE_H;
        let fade = self.controls.ui.edge_fade(ScrollFade::BOTH, scrolled, length, body.h);
        let mut shown = Vec::new();
        let mut draw = |canvas: &mut Canvas<'_>, below: f32| {
            let o = loog_ui::display::List {
                area: Rect::new(body.x, body.y, body.w, body.h + below),
                rows: loog_ui::display::Heights::Even(rows.len(), CHANGE_H),
                shape: loog_ui::display::Shape::Edge,
                scrollbar: false,
            };
            let mark = |at: usize| marks[at];
            let name = loog_ui::core::id("commit files");
            let mut ui = std::mem::take(&mut self.controls.ui);
            shown = virtual_list(canvas, &mut ui, name, o, &mut scroll, mark, |canvas, ui, place| {
                self.draw_commit_row(canvas, ui, &rows[place.index], files, place.at, place.index);
            });
            self.controls.ui = ui;
        };
        canvas.clip_fade(body, fade, |canvas| match block {
            Some((first, inside, p)) => {
                let top = body.y + first as f32 * CHANGE_H - scrolled;
                folding_within(canvas, body, top, inside as f32 * CHANGE_H, p, draw);
            }
            None => draw(canvas, 0.0),
        });
        if block.is_none() {
            scroll = self.controls.bar(canvas, "bar commit files", body, length, scroll);
        }
        self.git.commit.scroll = scroll;
        for place in &shown {
            let hit = match rows[place.index] {
                ChangeRow::Folder { .. } => Hit::CommitFolder(place.index),
                ChangeRow::File { .. } => Hit::CommitFile(place.index),
            };
            self.hits.push(place.seen, hit);
        }
        if block.is_none() {
            let list = loog_ui::core::id("commit files");
            for place in &shown {
                let path = match &rows[place.index] {
                    ChangeRow::Folder { path, .. } => path.clone(),
                    ChangeRow::File { entry, .. } => PathBuf::from(&*files[*entry].document.path),
                };
                self.change_tip(canvas, loog_ui::core::part(list, place.index), place.at, place.seen, &path);
            }
        }
        self.git.commit.rows = rows;
    }

    fn draw_commit_row(
        &self,
        canvas: &mut Canvas<'_>,
        ui: &mut loog_ui::core::Ui,
        row: &ChangeRow,
        files: &[DiffSection],
        r: Rect,
        index: usize,
    ) {
        let middle = r.y + r.h * 0.5;
        match row {
            ChangeRow::Folder { label, depth, open, path, .. } => {
                let left = r.x + *depth as f32 * INDENT;
                self.draw_guides(canvas, r, *depth, index);
                let arrow = Rect::new(left + 6.0, middle - 8.0, 16.0, 16.0);
                let name = loog_ui::core::id(&format!("commit folder {}", path.display()));
                let shutting = self.git.commit.closed.contains(path);
                disclosure_of(canvas, ui, name, arrow, 12.0, c().text_faint, *open && !shutting);
                canvas.text_fit(left + 24.0, text_top(r, 12.0), r.x + r.w - left - 32.0, 12.0, c().text_muted, label);
            }
            ChangeRow::File { entry, depth } => {
                let document = &files[*entry].document;
                let name = file_name(&document.path);
                let indent = *depth as f32 * INDENT;
                if self.git.tree {
                    self.draw_guides(canvas, r, *depth, index);
                }
                // Only added lines make a file new, only removed ones deleted.
                let kind = match (document.additions(), document.deletions()) {
                    (added, 0) if added > 0 => ChangeKind::Added,
                    (0, removed) if removed > 0 => ChangeKind::Deleted,
                    _ => ChangeKind::Modified,
                };
                let color = change_color(kind);
                icons::file(canvas, &name, r.x + 18.0 + indent, middle, 15.0, c().text_muted);
                let left = r.x + 32.0 + indent;
                let room = (r.x + r.w - 28.0 - left).max(0.0);
                canvas.text_fit(left, text_top(r, 12.0), room, 12.0, color, &name);
                let taken = canvas.text_width(12.0, &name).min(room);
                if *depth == 0 && room > taken + 6.0 {
                    let folder = document.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                    canvas.text_fit(left + taken + 6.0, text_top(r, 10.0), room - taken - 6.0, 10.0, c().text_faint, &folder);
                }
                canvas.text(r.x + r.w - 20.0, text_top(r, 11.0), 11.0, color, kind.indicator());
            }
        }
    }

    /// Brings the file of a row into view in the commit's diff.
    pub(super) fn press_commit_file(&mut self, row: usize) {
        let Some(&ChangeRow::File { entry, .. }) = self.git.commit.rows.get(row) else { return };
        let Some((view, document)) = self.shown_commit() else { return };
        let Some(file) = document.sections.as_ref().and_then(|files| files.get(entry)) else { return };
        let path = file.document.path.clone();
        self.git.commit.selected = Some(path.clone());
        self.workspace.show_tab(view);
        self.git.views.entry(view).or_default().reveal = Some(path);
        self.reveal_file(view);
    }

    pub(super) fn fold_commit_folder(&mut self, row: usize) {
        let Some(ChangeRow::Folder { path, .. }) = self.git.commit.rows.get(row) else { return };
        let path = path.clone();
        let list = &mut self.git.commit;
        let shutting = list.closed.insert(path.clone());
        if !shutting {
            list.closed.remove(&path);
        }
        list.turns = list.turns.wrapping_add(1);
        list.turning = Some((path, shutting, list.turns));
    }

    fn draw_changes(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        if self.git.entries.is_empty() {
            self.git.rows.clear();
            canvas.text(area.x + 16.0, area.y + 8.0, 11.0, c().text_faint, tr("Working tree clean."));
            return;
        }
        let header = Rect::new(area.x, area.y, area.w, HEADER_H.min(area.h));
        self.draw_changes_header(canvas, header);
        let body = Rect::new(area.x, header.y + header.h + 2.0, area.w, (area.h - HEADER_H - 2.0).max(0.0));

        // What is opening or shutting shows part of the way.
        let turning = self.git.turning.clone().map(|(path, shutting)| {
            let name = loog_ui::core::id(&format!("git fold {shutting} {path:?}"));
            (path, shutting, fold_progress(&mut self.controls.ui, name, shutting))
        });
        let turning = match turning {
            Some((_, shutting, p)) if p == if shutting { 0.0 } else { 1.0 } => {
                self.git.turning = None;
                None
            }
            turning => turning,
        };
        let whole = turning.as_ref().is_some_and(|(path, ..)| path.is_none());
        let folder = turning.as_ref().and_then(|(path, ..)| path.as_deref());
        let rows = if self.git.shut && !whole { Vec::new() } else { self.git.listed(folder) };
        // Where the turning rows are, and how many.
        let block = turning.as_ref().and_then(|(path, _, p)| {
            let Some(path) = path else { return Some((0, rows.len(), *p)) };
            let at = rows.iter().position(|row| matches!(row, ChangeRow::Folder { path: p, .. } if p == path))?;
            let ChangeRow::Folder { depth, .. } = rows[at] else { return None };
            let under = |row: &ChangeRow| match row {
                ChangeRow::Folder { depth: d, .. } | ChangeRow::File { depth: d, .. } => *d > depth,
            };
            Some((at + 1, rows[at + 1..].iter().take_while(|row| under(row)).count(), *p))
        });

        let in_front = self.diff_shown().and_then(|view| self.workspace.diff_tab(view));
        let marks: Vec<Option<Mark>> = rows
            .iter()
            .map(|row| match row {
                ChangeRow::File { entry, .. } => {
                    let change = &self.git.entries[*entry];
                    let shown = in_front.as_ref().is_some_and(|held| {
                        if held.sections.is_some() {
                            held.target == DiffTarget::Changes && self.git.selected == Some(*entry)
                        } else {
                            held.request() == change.request
                        }
                    });
                    (shown || self.git.picked.contains(&change.request.path)).then_some(Mark::Selected)
                }
                ChangeRow::Folder { .. } => None,
            })
            .collect();
        self.set_change_guides(&rows, &marks, body);
        let mut scroll = self.git.scroll;
        let scrolled = self.git.scroll;
        let length = rows.len() as f32 * CHANGE_H;
        // The folders held at the top hide what passes under them: the fade
        // starts below them.
        let held = if turning.is_none() { self.pinned_folders(&rows).len() as f32 * CHANGE_H } else { 0.0 };
        let under = Rect::new(body.x, body.y + held, body.w, (body.h - held).max(0.0));
        let fade = self.controls.ui.edge_fade(ScrollFade::BOTH, scrolled, length, body.h);
        let mut shown = Vec::new();
        let mut draw = |canvas: &mut Canvas<'_>, below: f32| {
            let o = loog_ui::display::List {
                area: Rect::new(body.x, body.y, body.w, body.h + below),
                rows: loog_ui::display::Heights::Even(rows.len(), CHANGE_H),
                shape: loog_ui::display::Shape::Edge,
                scrollbar: false,
            };
            let mark = |at: usize| marks[at];
            let name = loog_ui::core::id("git changes");
            let mut ui = std::mem::take(&mut self.controls.ui);
            shown = virtual_list(canvas, &mut ui, name, o, &mut scroll, mark, |canvas, ui, place| {
                self.draw_change_row(canvas, ui, &rows[place.index], place.at, place.glow, place.index);
            });
            self.controls.ui = ui;
        };
        canvas.clip_fade(under, fade, |canvas| match block {
            Some((first, inside, p)) => {
                let top = body.y + first as f32 * CHANGE_H - scrolled;
                folding_within(canvas, body, top, inside as f32 * CHANGE_H, p, draw);
            }
            None => draw(canvas, 0.0),
        });
        self.git.scroll = scroll;
        for place in &shown {
            let mut seen = place.seen;
            let mut at = place.at;
            // What follows rows part of the way has moved up.
            if let Some((first, inside, p)) = block {
                if place.index >= first + inside {
                    let up = inside as f32 * CHANGE_H * (1.0 - p);
                    seen.y -= up;
                    at.y -= up;
                } else if place.index >= first {
                    continue;
                }
            }
            self.change_hits(&rows[place.index], place.index, at, seen);
            if block.is_none() {
                let list = loog_ui::core::id("git changes");
                self.change_row_tip(canvas, loog_ui::core::part(list, place.index), &rows[place.index], at, seen);
            }
        }
        if turning.is_none() {
            self.draw_pinned(canvas, &rows, body);
        }
        // Over the pinned folders, to be taken hold of along the whole list.
        if block.is_none() {
            self.git.scroll = self.controls.bar(canvas, "bar changes", body, length, self.git.scroll);
        }
        self.git.rows = rows;
    }

    /// The folders scrolled past the top, which stay there over what they hold.
    fn pinned_folders(&self, rows: &[ChangeRow]) -> Vec<usize> {
        if !self.git.tree || self.git.scroll <= 0.0 {
            return Vec::new();
        }
        let first = (self.git.scroll / CHANGE_H).floor() as usize;
        let mut pinned: Vec<usize> = Vec::new();
        loop {
            // The folders over the first row the pinned ones leave in sight.
            let Some(under) = rows.get(first + pinned.len()) else { break };
            let mut depth = match under {
                ChangeRow::Folder { depth, .. } | ChangeRow::File { depth, .. } => *depth,
            };
            let mut over: Vec<usize> = Vec::new();
            for at in (0..first + pinned.len()).rev() {
                if let ChangeRow::Folder { depth: d, .. } = rows[at] {
                    if d < depth {
                        depth = d;
                        over.push(at);
                    }
                }
            }
            over.reverse();
            if over.len() <= pinned.len() {
                break;
            }
            pinned = over;
        }
        pinned
    }

    fn draw_pinned(&mut self, canvas: &mut Canvas<'_>, rows: &[ChangeRow], body: Rect) {
        let pinned = self.pinned_folders(rows);
        for (level, &index) in pinned.iter().enumerate() {
            let at = Rect::new(body.x, body.y + level as f32 * CHANGE_H, body.w, CHANGE_H);
            canvas.fill(at, c().sidebar);
            let mut ui = std::mem::take(&mut self.controls.ui);
            let look = loog_ui::kit::hot_row(&mut ui, loog_ui::kit::place_id(at, 31), "", at);
            loog_ui::kit::row_fill(canvas, &ui, at, ui.theme.radius, look, None);
            self.draw_change_row(canvas, &mut ui, &rows[index], at, look.glow, index);
            self.controls.ui = ui;
            self.change_hits(&rows[index], index, at, at);
            self.change_row_tip(canvas, loog_ui::kit::place_id(at, 31), &rows[index], at, at);
        }
    }

    fn change_row_tip(&mut self, canvas: &mut Canvas<'_>, target: u64, row: &ChangeRow, at: Rect, seen: Rect) {
        let path = match row {
            ChangeRow::Folder { path, .. } => path.clone(),
            ChangeRow::File { entry, .. } => match self.git.entries.get(*entry) {
                Some(change) => PathBuf::from(&change.request.path),
                None => return,
            },
        };
        self.change_tip(canvas, target, at, seen, &path);
    }

    /// Where in the repository a resting row leads.
    fn change_tip(&mut self, canvas: &mut Canvas<'_>, target: u64, at: Rect, seen: Rect, path: &Path) {
        if self.covered() || self.controls.ui.holding() {
            return;
        }
        let Some(repository) = self.git.repository() else { return };
        let full = repository.worktree_root.join(path);
        super::draw::rest_path(canvas, &mut self.controls.ui, target, at, seen, &full);
    }

    fn draw_changes_header(&mut self, canvas: &mut Canvas<'_>, r: Rect) {
        self.hits.push(r, Hit::ChangesHeader);
        let middle = r.y + r.h * 0.5;
        let ui = &mut self.controls.ui;
        let arrow = Rect::new(r.x + 4.0, middle - 8.0, 16.0, 16.0);
        disclosure_of(canvas, ui, loog_ui::core::id("git changes arrow"), arrow, 13.0, c().text_faint, !self.git.shut);
        // A list of nothing but conflicts says so.
        let conflicts = self.git.entries.iter().all(|e| e.group == ChangeGroup::Conflicts);
        let title = if conflicts { tr("Conflicts") } else { tr("Changes") };
        canvas.text(r.x + 24.0, text_top(r, UI_SIZE), UI_SIZE, c().text_muted, title);
        let after = r.x + 30.0 + canvas.text_width(UI_SIZE, title);
        canvas.text(after, text_top(r, UI_SIZE), UI_SIZE, c().text_muted, &self.git.entries.len().to_string());
        let toggle = Rect::new(r.x + r.w - 48.0, r.y + 3.0, BUTTON_W, r.h - 6.0);
        let (icon, name) = if self.git.tree {
            (icondata::VsListFlat, tr("View as List"))
        } else {
            (icondata::VsListTree, tr("Group by Folder"))
        };
        icon_button(canvas, ui, loog_ui::core::id("git group"), toggle, name, false, |canvas, x, y, ink| {
            icons::draw(canvas, icon, x, y, 14.0, ink.fade(0.75));
        });
        self.hits.push(toggle, Hit::ChangesTree);
        // Finishing an operation takes all of the index, whatever is ticked.
        if self.git.operation().is_some() {
            return;
        }
        let ticked = self.ticked();
        let spot = Rect::new(r.x + r.w - 26.0, r.y, 20.0, r.h);
        let name = if ticked == CheckState::Checked {
            tr("Leave all changes out of the commit")
        } else {
            tr("Include all changes in the commit")
        };
        let mut ui = std::mem::take(&mut self.controls.ui);
        tick(canvas, &mut ui, loog_ui::core::id("git tick all"), spot, name, ticked, true);
        self.controls.ui = ui;
        self.controls.named(loog_ui::core::id("git tick all"), Hit::ChangesTick);
        self.hits.push(spot, Hit::ChangesTick);
    }

    fn draw_change_row(
        &self,
        canvas: &mut Canvas<'_>,
        ui: &mut loog_ui::core::Ui,
        row: &ChangeRow,
        r: Rect,
        glow: f32,
        index: usize,
    ) {
        let middle = r.y + r.h * 0.5;
        match row {
            ChangeRow::Folder { label, depth, open, path, .. } => {
                let left = r.x + *depth as f32 * INDENT;
                self.draw_guides(canvas, r, *depth, index);
                let arrow = Rect::new(left + 6.0, middle - 8.0, 16.0, 16.0);
                let name = loog_ui::core::id(&format!("git folder {}", path.display()));
                disclosure_of(canvas, ui, name, arrow, 12.0, c().text_faint, *open);
                canvas.text_fit(left + 24.0, text_top(r, 12.0), r.x + r.w - left - 52.0, 12.0, c().text_muted, label);
                if glow > 0.0 {
                    let spot = Rect::new(r.x + r.w - 28.0, r.y + 2.0, BUTTON_W, r.h - 4.0);
                    let name = loog_ui::kit::place_id(spot, 32);
                    loog_ui::forms::mark_button(canvas, ui, name, spot, tr("Discard All Changes"), false, |canvas, x, y, ink| {
                        icons::draw(canvas, icondata::VsDiscard, x, y, 13.0, ink.fade(glow));
                    });
                }
            }
            ChangeRow::File { entry, depth } => {
                let Some(change) = self.git.entries.get(*entry) else { return };
                let path = &change.request.path;
                let name = file_name(path);
                let indent = *depth as f32 * INDENT;
                if self.git.tree {
                    self.draw_guides(canvas, r, *depth, index);
                }
                let (kind, letter) = self.kind_of(change);
                let color = change_color(kind);
                icons::file(canvas, &name, r.x + 18.0 + indent, middle, 15.0, c().text_muted);
                let actions = ChangeAct::of(change.group);
                // How many of its lines are taken, when not all of them are.
                let part = match self.git.choice(change) {
                    CommitChoice::Blocks(blocks) if !blocks.is_empty() => self.lines_changed(path).map(|all| {
                        let taken: u32 = blocks.iter().map(|b| (b.old_lines + b.new_lines) as u32).sum();
                        format!("{taken}/{all}")
                    }),
                    _ => None,
                };
                let part_w = part.as_ref().map_or(0.0, |part| canvas.text_width(11.0, part) + 7.0);
                let trailing = part_w + if glow > 0.0 { BUTTON_W * actions.len() as f32 + 46.0 } else { 44.0 };
                let left = r.x + 32.0 + indent;
                let room = (r.x + r.w - trailing - left).max(0.0);
                let y = text_top(r, 12.0);
                canvas.text_fit(left, y, room, 12.0, color, &name);
                let taken = canvas.text_width(12.0, &name).min(room);
                if kind == ChangeKind::Deleted {
                    canvas.fill(Rect::new(left, middle, taken, 1.0), color);
                }
                // A renamed file says what it was; grouped rows sit under
                // their folder already.
                let original = self.git.repository().and_then(|r| r.files.get(path)?.original_path.as_deref());
                let beside = match original {
                    Some(original) => tr_with("was {name}", &[("name", &file_name(original))]),
                    None if *depth == 0 => path.parent().map(|p| p.display().to_string()).unwrap_or_default(),
                    None => String::new(),
                };
                if room > taken + 6.0 {
                    let at = left + taken + 6.0;
                    canvas.text_fit(at, text_top(r, 11.0), room - taken - 6.0, 11.0, c().text_faint, &beside);
                }
                if let Some(part) = &part {
                    let at = r.x + r.w - 38.0 - part_w - if glow > 0.0 { BUTTON_W * actions.len() as f32 + 4.0 } else { 0.0 };
                    canvas.text(at, text_top(r, 11.0), 11.0, c().text_dim, part);
                }
                canvas.text(r.x + r.w - 38.0, text_top(r, 11.0), 11.0, color, letter);
                if glow > 0.0 {
                    let from = r.x + r.w - 42.0 - BUTTON_W * actions.len() as f32;
                    for (at, act) in actions.iter().enumerate() {
                        let spot = Rect::new(from + at as f32 * BUTTON_W, r.y + 2.0, BUTTON_W, r.h - 4.0);
                        let name = loog_ui::kit::place_id(spot, 33);
                        let icon = act.icon();
                        loog_ui::forms::mark_button(canvas, ui, name, spot, act.name(change.group), false, |canvas, x, y, ink| {
                            icons::draw(canvas, icon, x, y, 13.0, ink.fade(glow));
                        });
                    }
                }
                if self.git.operation().is_some() {
                    return;
                }
                let spot = Rect::new(r.x + r.w - 26.0, r.y, 20.0, r.h);
                let choice = self.git.choice(change).check_state();
                let takeable = change.group != ChangeGroup::Conflicts;
                let name = if choice == CheckState::Checked {
                    tr("Leave out of commit")
                } else {
                    tr("Include in commit")
                };
                let id = tick_id(path);
                tick(canvas, ui, id, spot, name, choice, takeable);
            }
        }
    }

    /// One line under each folder a grouped row is inside.
    fn draw_guides(&self, canvas: &mut Canvas<'_>, r: Rect, depth: usize, row: usize) {
        loog_ui::thread::guides(canvas, r, depth, INDENT, |level| self.change_guides.color(row, level));
    }

    /// The guides of a list of changes, shown as the file tree's are, with
    /// `marks` telling the row in front.
    fn set_change_guides(&mut self, rows: &[ChangeRow], marks: &[Option<Mark>], area: Rect) {
        let depth = |row: usize| match &rows[row] {
            ChangeRow::Folder { depth, .. } | ChangeRow::File { depth, .. } => *depth,
        };
        let current = marks.iter().position(Option::is_some).map(|at| (at, false));
        let covered = self.covered();
        let pointed = super::sticky::guides_pointed(&mut self.controls.ui, "change guides", area, covered);
        self.change_guides = super::sticky::Guides::new(pointed, rows.len(), depth, current, |folder| folder);
    }

    fn change_hits(&mut self, row: &ChangeRow, index: usize, at: Rect, seen: Rect) {
        let (top, height, right) = (seen.y, seen.h, at.x + at.w);
        match row {
            ChangeRow::Folder { .. } => {
                self.hits.push(seen, Hit::Folder(index));
                self.hits.push(Rect::new(right - 28.0, top, BUTTON_W, height), Hit::FolderDiscard(index));
            }
            ChangeRow::File { entry, .. } => {
                let entry = *entry;
                let Some(change) = self.git.entries.get(entry) else { return };
                self.hits.push(seen, Hit::Change(entry));
                let actions = ChangeAct::of(change.group);
                let from = right - 42.0 - BUTTON_W * actions.len() as f32;
                for (place, act) in actions.iter().enumerate() {
                    let spot = Rect::new(from + place as f32 * BUTTON_W, top, BUTTON_W, height);
                    self.hits.push(spot, Hit::ChangeAct(entry, *act));
                }
                if self.git.operation().is_some() {
                    return;
                }
                // The box takes its own press, so that it gives under it.
                self.controls.named(tick_id(&change.request.path), Hit::ChangeTick(entry));
                self.hits.push(Rect::new(right - 26.0, top, 20.0, height), Hit::ChangeTick(entry));
            }
        }
    }

    /// How a change shows: its kind and the letter for it.
    fn kind_of(&self, change: &crate::features::git::ChangeEntry) -> (ChangeKind, &'static str) {
        if change.group == ChangeGroup::Conflicts {
            return (ChangeKind::Unmerged, ChangeKind::Unmerged.indicator());
        }
        if change.group == ChangeGroup::Untracked {
            return (ChangeKind::Untracked, "U");
        }
        let state = self.git.repository().and_then(|r| r.files.get(&change.request.path));
        let kind = state.map_or(ChangeKind::Unmodified, |file| match file.worktree {
            ChangeKind::Unmodified => file.display_kind(),
            kind => kind,
        });
        (kind, kind.indicator())
    }

    /// The message of the next commit and its button, at the drawer's foot.
    fn draw_composer(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::GitArea);
        let row = Rect::new(area.x + 10.0, area.y + area.h - 34.0, (area.w - 20.0).max(0.0), 24.0);
        // Mid-operation the message is Git's: it is finished or given up.
        if let Some(operation) = self.git.operation() {
            let conflicted = self.git.entries.iter().any(|e| e.group == ChangeGroup::Conflicts);
            let ready = !self.git.busy && !(operation.continue_label.is_some() && conflicted);
            let variant = if ready { Variant::Default } else { Variant::Secondary };
            let Some(finish) = operation.continue_label else {
                return self.control(canvas, row, tr(operation.abort_label), variant, Hit::Continue);
            };
            let give_up = tr("Abort");
            let wide = canvas.text_width(UI_SIZE, give_up) + 24.0;
            let main = Rect::new(row.x, row.y, (row.w - wide - 6.0).max(0.0), row.h);
            let style = ButtonStyle { variant, disabled: !ready, ..Default::default() };
            self.styled_control(canvas, main, tr(finish), style, Hit::Continue);
            let rest = Rect::new(row.x + row.w - wide, row.y, wide, row.h);
            self.control(canvas, rest, give_up, Variant::Secondary, Hit::AbortOperation);
            return;
        }
        // The box keeps one line until its message has the keys.
        let field = Rect::new(row.x, area.y + 8.0, row.w, (area.h - 49.0).max(0.0));
        let focused = self.focus == Focus::Commit;
        let entry = loog_ui::forms::Entry::default();
        let id = loog_ui::core::id("git message");
        loog_ui::forms::field_frame(canvas, &mut self.controls.ui, id, field, entry, focused);
        self.hits.push(field, Hit::CommitField);
        let placeholder = if self.git.amend {
            tr("Amend message (empty keeps it)")
        } else {
            tr("Write a commit message…")
        };
        self.git.message.draw_lines(canvas, &mut self.controls.ui, field, placeholder, focused);

        let button = Rect::new(row.x + row.w - 92.0, row.y, 92.0, row.h);
        let label = if self.git.amend { tr("Amend") } else { tr("Commit") };
        let ready = self.git.blocked().is_none();
        self.draw_split_button(canvas, button, label, ready, Hit::Commit);
        let past = Rect::new(button.x - 30.0, row.y, 24.0, row.h);
        let id = self.controls.name(Hit::CommitHistory);
        let name = tr("Recent messages and template");
        icon_button(canvas, &mut self.controls.ui, id, past, name, false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsHistory, x, y, 13.0, ink.fade(0.75));
        });
        self.hits.push(past, Hit::CommitHistory);
        let summary = self.commit_summary();
        canvas.text_fit(row.x, text_top(row, 12.0), (past.x - row.x - 6.0).max(0.0), 12.0, c().text_dim, &summary);
    }

    /// A button with the options of committing beside it.
    fn draw_split_button(&mut self, canvas: &mut Canvas<'_>, r: Rect, label: &str, ready: bool, hit: Hit) {
        let main = Rect::new(r.x, r.y, r.w - 24.0, r.h);
        let options = Rect::new(r.x + r.w - 24.0, r.y, 24.0, r.h);
        let variant = if ready { Variant::Default } else { Variant::Secondary };
        let joined = |joined| ButtonStyle { variant, joined, ..Default::default() };
        self.styled_control(canvas, main, label, joined(Joined::First), hit);
        self.styled_control(canvas, options, "", joined(Joined::Last), Hit::CommitOptions);
        let theme = self.controls.ui.theme;
        let ink = if ready { theme.primary_foreground } else { theme.foreground };
        let (x, y) = options.center();
        icons::draw(canvas, icondata::VsChevronDown, x, y, 12.0, ink);
        if hit == Hit::Commit {
            if let Some(reason) = self.git.blocked() {
                let id = self.controls.name(hit);
                loog_ui::surfaces::tooltip(canvas, &mut self.controls.ui, id, main, loog_ui::overlay::Side::Top, reason, "");
            }
        }
    }

}

/// Adds the file at `path`, and only it, to the repository's `.gitignore`.
fn ignore(root: &Path, path: &Path) -> GitResult<()> {
    let file = root.join(".gitignore");
    let failed = |error: std::io::Error| GitError::new(GitErrorKind::Io, error.to_string());
    let mut text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(failed(error)),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push('/');
    for c in path.to_string_lossy().replace('\\', "/").chars() {
        if matches!(c, '*' | '?' | '[') {
            text.push('\\');
        }
        text.push(c);
    }
    text.push('\n');
    std::fs::write(&file, text).map_err(failed)
}

/// Takes one block of a file's changes back out of the working tree.
fn discard_block(git: &CliGitBackend, root: &Path, path: &Path, block: ChangeBlock) -> GitResult<()> {
    let raw = git.zero_context_diff(root, DiffTarget::HeadToWorktree, path)?;
    let diff = crate::features::git::diff::split_raw_diff(&raw)?;
    let wanted = (block.old_start, block.old_lines, block.new_start, block.new_lines);
    let hunk = diff
        .hunks
        .iter()
        .find(|h| (h.old_start, h.old_lines, h.new_start, h.new_lines) == wanted)
        .ok_or_else(|| {
            GitError::new(GitErrorKind::Conflict, "The change moved since the diff was shown. Try again.")
        })?;
    let patch = diff.patch(hunk).ok_or_else(|| {
        GitError::new(GitErrorKind::Unsupported, "New, deleted and renamed files are discarded as a whole.")
    })?;
    git.apply_zero_context_patch(root, &patch, false, true)
}

/// The ink of a change's name and letter.
fn change_color(kind: ChangeKind) -> Color {
    match kind {
        ChangeKind::Added | ChangeKind::Untracked | ChangeKind::Copied => Color::rgb(0x4ade80),
        ChangeKind::Deleted | ChangeKind::Unmerged => c().error,
        ChangeKind::Unmodified => c().text,
        ChangeKind::Modified | ChangeKind::Renamed | ChangeKind::TypeChanged => c().warning,
    }
}

/// The name the box of a change goes by.
fn tick_id(path: &Path) -> loog_ui::core::Id {
    loog_ui::core::id(&format!("git tick {}", path.display()))
}

/// The library's box, ticked, empty or partly ticked.
pub(super) fn tick(
    canvas: &mut Canvas<'_>,
    ui: &mut loog_ui::core::Ui,
    id: loog_ui::core::Id,
    spot: Rect,
    name: &'static str,
    state: CheckState,
    enabled: bool,
) {
    let look = hot(ui, id, name, spot);
    tick_face(canvas, ui, id, spot, state, enabled, look);
}

/// [`tick`] as it looks, for a box that is not always on screen: whoever shows
/// it adds its control and hands over how that looks.
pub(super) fn tick_face(
    canvas: &mut Canvas<'_>,
    ui: &mut loog_ui::core::Ui,
    id: loog_ui::core::Id,
    spot: Rect,
    state: CheckState,
    enabled: bool,
    look: loog_ui::core::Look,
) {
    let on = state != CheckState::Unchecked;
    let v = ui.ease(id, loog_ui::motion::channel::VALUE, f32::from(u8::from(on)), loog_ui::motion::MOVE);
    let mark = if state == CheckState::Partial { Icon::Minus } else { Icon::Check };
    let (x, y) = spot.center();
    // The size a check box has in the library, less in a row too low for it.
    let side = (spot.h - 2.0).min(16.0);
    canvas.opacity(if enabled { 1.0 } else { 0.4 }, |canvas| {
        let b = Rect::new(x - side * 0.5, y - side * 0.5, side, side);
        loog_ui::forms::check_box(canvas, ui, b, v, mark, look, false);
    });
}
