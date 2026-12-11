//! Source Control commands. Each reads the snapshot and root state, runs Git
//! off the UI thread, and applies the result in one root-state update.
use crate::app::context::AppContext;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use lgui::prelude::State;

use crate::app::state::{AppState, TabDrop};
use crate::features::git::actions::{
    BlockAction, BranchListing, Checkout, StashMode, SyncPlan, sync_plan,
};
use crate::features::git::diff_document::{ChangeBlock, DiffDocument};
use crate::features::git::error::GitErrorKind;
use crate::features::git::model::{HISTORY_PAGE_SIZE, HistoryRequest};
use crate::features::git::{
    ConflictSide, GitError, GitResult, GitStoreSnapshot, HeadState, OperationKind, RemoteInfo,
    RepositorySnapshot, RepositoryState,
};
use crate::infrastructure::git::{CliGitBackend, GitService};
use crate::ui::git::confirm::{GitConfirm, GitConfirmAction};
use crate::ui::git::stash_switch::StashSwitchRequest;

mod blame;
pub use self::blame::request_blame;
mod tags;
pub use self::tags::*;
mod history;
pub use self::history::*;
mod worktrees;
pub use self::worktrees::*;

fn active_repository(store: &State<GitStoreSnapshot>) -> Option<RepositorySnapshot> {
    store.get().active().cloned()
}

fn run(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    repository: RepositorySnapshot,
    kind: OperationKind,
    message: impl Into<String>,
    action: impl FnOnce(&GitService, &std::path::Path) -> crate::features::git::GitResult<()>
    + Send
    + 'static,
) -> bool {
    run_with(state, store, repository, kind, message, action, |_, ()| {})
}

/// [`run`], handing the action's result to `on_success` on the UI thread.
fn run_with<T: Send + 'static>(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    repository: RepositorySnapshot,
    kind: OperationKind,
    message: impl Into<String>,
    action: impl FnOnce(&GitService, &std::path::Path) -> crate::features::git::GitResult<T>
    + Send
    + 'static,
    on_success: impl FnOnce(&mut AppState, T) + Send + 'static,
) -> bool {
    if store.get().operation.is_some() {
        return false;
    }
    let Some(tasks) = super::git_tasks::GitTasks::for_state(state, store) else {
        return false;
    };
    let root = repository.worktree_root;
    tasks.run(
        kind,
        message,
        move || crate::infrastructure::git::service().and_then(|service| action(&service, &root)),
        on_success,
    )
}

mod diff_open;
#[cfg(test)]
mod tests;
pub use self::diff_open::*;
mod staging;
pub use self::staging::*;
mod committing;
pub use self::committing::*;
mod stashes;
pub use self::stashes::*;
mod syncing;
pub use self::syncing::*;
mod pull_steps;
pub use self::pull_steps::offer_stash_pull;
mod branches;
pub use self::branches::*;
