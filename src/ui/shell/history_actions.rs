//! What can be done from the history: the menus of a commit and of a ref, and
//! the branches, tags, stashes and worktrees they change.

use std::path::{Path, PathBuf};

use super::files::Naming;
use super::branch_hub::BranchRows;
use super::git_panel::GitAct;
use super::history::RefKind;
use super::menus::{context_menu, MenuItem};
use super::*;
use crate::domain::notification_center::Severity;
use crate::features::git::{DiffRequest, DiffTarget, GitError, GitResult};
use crate::features::git::error::GitErrorKind;
use crate::features::git::types::{ResetMode, Undo};
use crate::ui::git::moving_head;
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::git::{self, CliGitBackend};

impl Shell {
    pub(super) fn ref_menu(&mut self, x: f32, y: f32, index: usize) {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        let Some((kind, name, revision, current)) = self.history.ref_at(index) else { return };
        let act = |label: &str, act: GitAct| MenuItem::new(label, Command::Git(self.in_shown(act)));
        let rows = match kind {
            RefKind::Branch | RefKind::Remote => {
                let merged = git::service().is_ok_and(|service| service.backend().is_ancestor(&root, &revision, "HEAD"));
                let worktree = self.worktree_of(&root, &name);
                self.branch_rows(BranchRows { name, remote: kind == RefKind::Remote, current, merged, worktree })
            }
            RefKind::Tag => {
                let remotes = git::service().and_then(|service| service.backend().remotes(&root));
                let rows: Vec<MenuItem> = match remotes {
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
                let mut all = vec![
                    act(tr("Show Commit"), GitAct::ShowCommit(name.clone())),
                    act(tr("Check Out"), GitAct::Checkout(name.clone())),
                    MenuItem::new(tr("New Branch from Here…"), Command::Name(Naming::BranchAt(name.clone()))),
                ];
                let here = self.branch().unwrap_or_else(|| "HEAD".into());
                let words = tr_with("Compare with {name}", &[("name", &here)]);
                all.push(act(&words, GitAct::Compare(format!("{name}..{here}"))));
                all.extend(rows.into_iter().enumerate().map(|(at, row)| if at == 0 { row.ruled() } else { row }));
                all.push(act(tr("Delete Tag…"), GitAct::AskDeleteTag(name.clone())).ruled());
                all
            }
            RefKind::Stash => vec![
                act(tr("Show Files"), GitAct::ShowCommit(revision.clone())),
                act(tr("Apply Stash"), GitAct::ApplyStash(revision.clone(), false)).ruled(),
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
    pub(super) fn removable_worktree(&self, path: &Path) -> bool {
        self.git.repository().is_some_and(|repository| {
            repository.worktrees.iter().skip(1).any(|w| w.path == path && !w.bare && w.locked.is_none())
        })
    }

    /// Whether open files would be changed under their unsaved edits.
    pub(super) fn unsaved_in_repository(&mut self, refusal: &'static str) -> bool {
        let dirty = self
            .git
            .repository()
            .is_some_and(|r| self.workspace.core.has_dirty_paths_under(&r.worktree_root));
        if dirty {
            self.tell(Severity::Warning, tr(refusal));
        }
        dirty
    }

    pub(super) fn ask(&mut self, title: &str, message: String, label: &'static str, act: GitAct) {
        let act = self.in_shown(act);
        self.dialog = Some(Dialog {
            title: title.to_owned(),
            message,
            parts: Vec::new(),
            link: None,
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
                    self.git.run_undoable(waker, done, move |git, root| {
                        moving_head(git, root, ResetMode::Keep, None, || git.revert(root, &oid))
                    });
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
                self.git.run_undoable(waker, tr("Dropped the stash").into(), move |git, root| {
                    let index = stash_index(git, root, &oid)?;
                    let message = git.stash_list(root)?.get(index).map(|stash| stash.message.clone()).unwrap_or_default();
                    git.stash_drop(root, index)?;
                    Ok(Some(Undo::Stash { commit: oid, message }))
                });
            }
            GitAct::AskDeleteTag(name) => {
                let message = tr_with("Delete the local tag \"{name}\"?", &[("name", &name)]);
                self.ask(tr("Delete Tag?"), message, tr("Delete"), GitAct::DeleteTag(name));
            }
            GitAct::DeleteTag(name) => {
                self.dialog = None;
                let done = tr_with("Deleted the tag {name}", &[("name", &name)]);
                self.git.run_undoable(waker, done, move |git, root| {
                    let object = git.object_of(root, &format!("refs/tags/{name}"))?;
                    git.delete_tag(root, &name)?;
                    Ok(Some(Undo::Tag { name, object }))
                });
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
                let made = name.clone();
                self.git.run_undoable(waker, done, move |git, root| {
                    git.create_branch(root, &name, None)?;
                    Ok(Some(Undo::Switch { created: Some(made) }))
                })
            }
            Naming::Tag(target) => {
                let done = tr_with("Created the tag {name}", &[("name", &name)]);
                self.git.run(waker, done, move |git, root| git.create_tag(root, &name, target.as_deref()))
            }
            Naming::BranchAt(start) => {
                self.prompt = None;
                return self.git_act(GitAct::CreateBranch(name, Some(start)));
            }
            Naming::RenameBranch(old) => {
                let done = tr_with("Renamed {old} to {name}", &[("old", &old), ("name", &name)]);
                self.git.run(waker, done, move |git, root| git.rename_branch(root, &old, &name))
            }
            // The address is asked for once there is a name.
            Naming::AddRemote => return self.prompt_name(Naming::AddRemoteUrl(name)),
            Naming::AddRemoteUrl(remote) => {
                let done = tr_with("Added {name}", &[("name", &remote)]);
                self.git.run(waker, done, move |git, root| git.add_remote(root, &remote, &name))
            }
            Naming::RemoteUrl(remote) => {
                let done = tr_with("Changed the address of {name}", &[("name", &remote)]);
                self.git.run(waker, done, move |git, root| git.set_remote_url(root, &remote, &name))
            }
            Naming::RemoteName(old) => {
                let done = tr_with("Renamed {old} to {name}", &[("old", &old), ("name", &name)]);
                self.git.run(waker, done, move |git, root| git.rename_remote(root, &old, &name))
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
