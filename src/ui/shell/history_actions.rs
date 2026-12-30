//! What can be done from the history: the menus of a commit and of a ref, and
//! the branches, tags, stashes and worktrees they change.

use std::path::{Path, PathBuf};

use super::files::Naming;
use super::git_panel::GitAct;
use super::history::RefKind;
use super::menus::{context_menu, MenuItem};
use super::*;
use crate::domain::notification_center::Severity;
use crate::features::git::{DiffRequest, DiffTarget, GitError, GitResult};
use crate::features::git::error::GitErrorKind;
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::git::{self, CliGitBackend};

impl Shell {
    pub(super) fn log_commit_menu(&mut self, x: f32, y: f32, oid: String) {
        // A link names a folder of this machine, which a remote repository has none of.
        let link = self
            .git
            .repository()
            .filter(|r| crate::features::git::location::decode(&r.worktree_root).is_none())
            .map(|r| crate::features::deeplink::commit_url(&r.worktree_root, &oid));
        let bound = |act: GitAct| Command::Git(self.in_shown(act));
        let mut rows = vec![
            MenuItem::new(tr("Open Commit Changes"), bound(GitAct::CommitChanges(oid.clone()))),
            MenuItem::new(tr("New Tag…"), Command::Name(Naming::Tag(Some(oid.clone())))).ruled(),
            MenuItem::new(tr("Revert Commit"), bound(GitAct::Revert(oid))),
        ];
        if let Some(link) = link {
            rows.push(MenuItem::new(tr("Copy Commit Link"), Command::CopyText(link)).ruled());
        }
        self.popup = Some(context_menu(x, y, rows));
    }

    pub(super) fn ref_menu(&mut self, x: f32, y: f32, index: usize) {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        let Some((kind, name, revision, current)) = self.history.ref_at(index) else { return };
        let act = |label: &str, act: GitAct| MenuItem::new(label, Command::Git(self.in_shown(act)));
        let rows = match kind {
            RefKind::Branch | RefKind::Remote => {
                let remote = kind == RefKind::Remote;
                if current {
                    vec![act(tr("Switch Branch (Current Branch)"), GitAct::Nothing).enabled(false)]
                } else if let Some(path) = self.worktree_of(&root, &name) {
                    let mut rows = vec![
                        act(tr("Switch Branch (Checked Out in Worktree)"), GitAct::Nothing).enabled(false),
                        act(tr("Open Worktree"), GitAct::OpenWorktree(path.clone())).ruled(),
                        act(tr("Add to Workspace"), GitAct::OpenWorktree(path.clone())),
                    ];
                    if self.removable_worktree(&path) {
                        rows.push(act(tr("Delete Worktree…"), GitAct::AskRemoveWorktree(path)).ruled());
                    }
                    rows
                } else {
                    vec![act(tr("Switch Branch"), GitAct::SwitchBranch(name, remote))]
                }
            }
            RefKind::Tag => {
                let remotes = git::service().and_then(|service| service.backend().remotes(&root));
                let mut rows: Vec<MenuItem> = match remotes {
                    Ok(remotes) if remotes.is_empty() => {
                        vec![act(tr("No remotes configured."), GitAct::Nothing).enabled(false)]
                    }
                    Ok(remotes) => remotes
                        .into_iter()
                        .map(|remote| {
                            let label = tr_with("Push to {remote}", &[("remote", &remote.name)]);
                            act(&label, GitAct::PushTag(remote.name, name.clone()))
                        })
                        .collect(),
                    Err(error) => vec![act(&error.user_message(), GitAct::Nothing).enabled(false)],
                };
                rows.push(act(tr("Delete Tag…"), GitAct::AskDeleteTag(name)).ruled());
                rows
            }
            RefKind::Stash => vec![
                act(tr("Apply Stash"), GitAct::ApplyStash(revision.clone(), false)),
                act(tr("Pop Stash"), GitAct::ApplyStash(revision.clone(), true)),
                act(tr("Drop Stash…"), GitAct::AskDropStash(revision, name)).ruled(),
            ],
        };
        self.popup = Some(context_menu(x, y, rows));
    }

    /// Where `branch` is checked out, when that is not here.
    fn worktree_of(&self, root: &Path, branch: &str) -> Option<PathBuf> {
        let worktrees = &self.git.repository()?.worktrees;
        let held = worktrees.iter().find(|w| w.branch.as_deref().is_some_and(|held| held.trim_start_matches("refs/heads/") == branch))?;
        (held.path != root).then(|| held.path.clone())
    }

    /// The main worktree, a bare one and a locked one stay.
    fn removable_worktree(&self, path: &Path) -> bool {
        self.git.repository().is_some_and(|repository| {
            repository.worktrees.iter().skip(1).any(|w| w.path == path && !w.bare && w.locked.is_none())
        })
    }

    /// Whether open files would be changed under their unsaved edits.
    fn unsaved_in_repository(&mut self, refusal: &'static str) -> bool {
        let dirty = self
            .git
            .repository()
            .is_some_and(|r| self.workspace.core.has_dirty_paths_under(&r.worktree_root));
        if dirty {
            self.tell(Severity::Warning, tr(refusal));
        }
        dirty
    }

    fn ask(&mut self, title: &str, message: String, label: &'static str, act: GitAct) {
        let act = self.in_shown(act);
        self.dialog = Some(Dialog {
            title: title.to_owned(),
            message,
            buttons: vec![(tr("Cancel"), Command::Dismiss), (label, Command::Git(act))],
            selected: 0,
        });
    }

    /// The operations of the history's menus.
    pub(super) fn history_act(&mut self, act: GitAct) {
        let waker = self.waker.clone();
        match act {
            GitAct::CommitChanges(oid) => {
                let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
                let request = DiffRequest { repository_root: root, path: PathBuf::new(), target: DiffTarget::Commit };
                self.open_diff(request, Some(oid), None, None);
            }
            GitAct::Revert(oid) => {
                if !self.unsaved_in_repository("Save or revert the open editor changes before reverting") {
                    let done = tr("Reverted the commit").into();
                    self.git.run(waker, done, move |git, root| git.revert(root, &oid));
                }
            }
            GitAct::SwitchBranch(name, remote) => self.switch_branch(name, remote),
            GitAct::ApplyStash(oid, pop) => {
                if !self.unsaved_in_repository("Save or revert the open editor changes before applying a stash") {
                    let done = if pop { tr("Popped the stash") } else { tr("Applied the stash") }.into();
                    self.git.run(waker, done, move |git, root| {
                        let index = stash_index(git, root, &oid)?;
                        git.stash_apply(root, index, pop)
                    });
                }
            }
            GitAct::AskDropStash(oid, message) => {
                let message = tr_with("\"{message}\" is deleted. This cannot be undone.", &[("message", &message)]);
                self.ask(tr("Drop this stash?"), message, tr("Drop"), GitAct::DropStash(oid));
            }
            GitAct::DropStash(oid) => {
                self.dialog = None;
                self.git.run(waker, tr("Dropped the stash").into(), move |git, root| {
                    let index = stash_index(git, root, &oid)?;
                    git.stash_drop(root, index)
                });
            }
            GitAct::AskDeleteTag(name) => {
                let message = tr_with("Delete the local tag \"{name}\"?", &[("name", &name)]);
                self.ask(tr("Delete Tag?"), message, tr("Delete"), GitAct::DeleteTag(name));
            }
            GitAct::DeleteTag(name) => {
                self.dialog = None;
                let done = tr_with("Deleted the tag {name}", &[("name", &name)]);
                self.git.run(waker, done, move |git, root| git.delete_tag(root, &name));
            }
            GitAct::PushTag(remote, name) => {
                let done = tr_with("Pushed the tag {name} to {remote}", &[("name", &name), ("remote", &remote)]);
                self.git.run(waker, done, move |git, root| git.push_tag(root, &remote, &name));
            }
            // Opening a worktree adds it to the workspace.
            GitAct::OpenWorktree(path) => {
                if path.is_dir() {
                    self.add_folder(path);
                    self.git.refresh();
                } else {
                    let message = tr_with("Worktree is no longer available: {path}", &[("path", &path.display().to_string())]);
                    self.tell(Severity::Error, message);
                }
            }
            GitAct::AskRemoveWorktree(path) => {
                let message = tr_with(
                    "The folder {path} is removed. Uncommitted changes in it make Git refuse.",
                    &[("path", &path.display().to_string())],
                );
                self.ask(tr("Delete Worktree?"), message, tr("Delete"), GitAct::RemoveWorktree(path));
            }
            GitAct::RemoveWorktree(path) => {
                self.dialog = None;
                self.git.run(waker, tr("Deleted the worktree").into(), move |git, root| {
                    git.remove_worktree(root, &path, false)
                });
            }
            _ => {}
        }
    }

    /// Takes the name typed for a new branch or tag.
    pub(super) fn accept_ref_name(&mut self, naming: Naming, name: String) {
        let waker = self.waker.clone();
        let started = match naming {
            Naming::Branch => {
                if self.unsaved_in_repository("Save or revert the open editor changes before switching branches") {
                    return;
                }
                let done = tr_with("Switched to {name}", &[("name", &name)]);
                self.git.run(waker, done, move |git, root| git.create_branch(root, &name, None))
            }
            Naming::Tag(target) => {
                let done = tr_with("Created the tag {name}", &[("name", &name)]);
                self.git.run(waker, done, move |git, root| git.create_tag(root, &name, target.as_deref()))
            }
            _ => return,
        };
        if started {
            self.prompt = None;
        }
    }
}

/// The current index of the stash `oid`; indices shift as stashes come and go.
fn stash_index(git: &CliGitBackend, root: &Path, oid: &str) -> GitResult<usize> {
    git.stash_list(root)?
        .into_iter()
        .find(|stash| stash.oid == oid)
        .map(|stash| stash.index)
        .ok_or_else(|| GitError::new(GitErrorKind::Other, "The stash no longer exists."))
}
