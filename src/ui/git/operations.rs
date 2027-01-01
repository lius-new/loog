//! What has been done to the repositories, and how each is taken back.

use super::*;
use crate::features::git::error::{GitError, GitErrorKind};
use crate::features::git::types::{HeadPosition, ResetMode, Undo};

/// The most operations remembered.
const KEPT: usize = 50;

#[derive(Clone, Debug)]
pub(crate) struct Operation {
    pub(crate) id: u64,
    /// What it did.
    pub(crate) title: String,
    /// The repository it changed.
    pub(crate) root: PathBuf,
    /// `None` for what cannot be taken back, such as a push.
    pub(crate) undo: Option<Undo>,
    /// Whether it changed a remote, which is why it stays.
    pub(crate) remote: bool,
}

/// Runs `action` and says how to move HEAD back afterwards, when it moved.
/// `edits` is a snapshot of uncommitted edits the action drops.
pub(crate) fn moving_head(
    git: &CliGitBackend,
    root: &Path,
    mode: ResetMode,
    edits: Option<String>,
    action: impl FnOnce() -> GitResult<()>,
) -> GitResult<Option<Undo>> {
    // With no commit yet there is nowhere to go back to.
    let before = git.head_position(root).ok();
    action()?;
    let Some(before) = before else { return Ok(None) };
    let to = git.head_position(root)?;
    let moved = before.commit != to.commit || edits.is_some();
    Ok(moved.then(|| Undo::Head { from: before.commit, to, mode, edits }))
}

/// Takes an operation back, unless the repository has moved on since.
fn take_back(git: &CliGitBackend, root: &Path, undo: Undo) -> GitResult<()> {
    let refuse = |why: &str| Err(GitError::new(GitErrorKind::Conflict, why));
    match undo {
        Undo::Head { from, to, mode, edits } => {
            let now: HeadPosition = git.head_position(root)?;
            if now != to {
                return refuse(tr("The repository has moved on since, so this can no longer be undone."));
            }
            if mode == ResetMode::Hard && git.stash_snapshot(root)?.is_some() {
                return refuse(tr("There are uncommitted changes now. Commit or stash them first."));
            }
            git.reset(root, &from, mode)?;
            if let Some(edits) = edits {
                git.apply_snapshot(root, &edits)?;
            }
            Ok(())
        }
        Undo::Switch { created } => {
            git.switch_previous(root)?;
            // Kept if it has commits of its own by now.
            if let Some(name) = created {
                let _ = git.delete_branch(root, &name, false);
            }
            Ok(())
        }
        Undo::Branch { name, commit } => git.branch_at(root, &name, &commit),
        Undo::Tag { name, object } => git.point_tag_at(root, &name, &object),
        Undo::Stash { commit, message } => git.stash_store(root, &commit, &message),
    }
}

impl Git {
    /// Remembers an operation that ran, newest first.
    pub(super) fn remember(&mut self, title: String, root: PathBuf, undo: Option<Undo>, remote: bool) {
        self.made += 1;
        if undo.is_some() {
            self.offer = Some(self.made);
        }
        self.operations.insert(0, Operation { id: self.made, title, root, undo, remote });
        self.operations.truncate(KEPT);
    }

    /// Takes back the operation `id`, and with it every later one on that
    /// repository, which were made on top of it.
    pub(crate) fn undo(&mut self, waker: Option<Waker>, id: u64) -> bool {
        let Some(at) = self.operations.iter().position(|one| one.id == id) else { return false };
        let root = self.operations[at].root.clone();
        if self.repository().is_none_or(|shown| shown.worktree_root != root) {
            return false;
        }
        let steps: Vec<Undo> = self.operations[..=at]
            .iter()
            .filter(|one| one.root == root)
            .filter_map(|one| one.undo.clone())
            .collect();
        if steps.is_empty() {
            return false;
        }
        let done = tr_with("Undid: {what}", &[("what", &self.operations[at].title)]);
        let started = self.run(waker, done, move |git, root| steps.into_iter().try_for_each(|undo| take_back(git, root, undo)));
        if started {
            self.undoing = Some((root, id));
        }
        started
    }

    /// Forgets what an undo that succeeded took back.
    pub(super) fn forget_undone(&mut self) {
        let Some((root, id)) = self.undoing.take() else { return };
        self.operations.retain(|one| one.root != root || one.id < id);
    }
}
