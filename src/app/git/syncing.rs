//! Selecting a repository, undoing a commit, and sync, pull and push.

use super::*;

/// Make the repository at `root` active in Source Control until the
/// active file changes.
pub fn select_repository(state: &AppContext, store: &State<GitStoreSnapshot>, root: PathBuf) {
    let pinned = root.clone();
    state.update(move |app| {
        let active_path = app.workspace.active_git_path();
        app.git.model.pin_repository(pinned, active_path);
        app.git.ui.reset_scroll();
    });
    store.update(move |snapshot| snapshot.pin_active(Some(&root)));
}

/// Undo the last commit, keeping its changes staged, and offer its message
/// for the next commit.
pub fn undo_last_commit(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    run_with(
        state,
        store,
        repository,
        OperationKind::Other,
        "Undoing last commit…",
        |service, root| service.write(root, |backend| backend.undo_commit(root)),
        |app, message| {
            if app.git.ui.commit_input.text().trim().is_empty() {
                // The input is single-line: keep the subject.
                app.git
                    .ui
                    .commit_input
                    .set_text(message.lines().next().unwrap_or_default());
            }
            app.show_success("Undid the last commit. Its changes are staged.");
        },
    )
}

/// Run the active repository's [`SyncPlan`].
pub fn sync(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    run_plan(state, store, |plan| plan)
}

/// Pull only, whatever else the sync button would also do.
pub fn pull(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    run_plan(state, store, |_| SyncPlan::Pull { then_push: false })
}

/// Push only, or publish a branch that has no upstream yet.
pub fn push(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    run_plan(state, store, |plan| {
        if plan == SyncPlan::Publish {
            plan
        } else {
            SyncPlan::Push
        }
    })
}

pub(super) fn run_plan(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    choose: fn(SyncPlan) -> SyncPlan,
) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    let (Some(plan), HeadState::Branch(branch)) =
        (sync_plan(&repository).map(choose), repository.head.clone())
    else {
        return false;
    };
    if matches!(plan, SyncPlan::Pull { .. })
        && state
            .get()
            .workspace
            .has_dirty_paths_under(&repository.worktree_root)
    {
        state.update(|app| app.show_toast("Save or discard editor changes before pulling."));
        return false;
    }
    let (kind, message) = match plan {
        SyncPlan::Publish => (OperationKind::Push, format!("Publishing {branch}…")),
        SyncPlan::Fetch => (OperationKind::Fetch, "Fetching…".to_owned()),
        SyncPlan::Pull { then_push: true } => (OperationKind::Pull, "Syncing…".to_owned()),
        SyncPlan::Pull { then_push: false } => (OperationKind::Pull, "Pulling…".to_owned()),
        SyncPlan::Push => (OperationKind::Push, "Pushing…".to_owned()),
    };
    run(
        state,
        store,
        repository,
        kind,
        message,
        move |service, root| {
            service.write(root, |backend| match plan {
                SyncPlan::Publish => {
                    let remotes = backend.remotes(root)?;
                    let remote = publish_remote(&remotes).ok_or_else(|| {
                        GitError::new(
                            GitErrorKind::Other,
                            "Add a remote before publishing this branch.",
                        )
                    })?;
                    backend.push(root, Some((remote, &branch)), false)
                }
                SyncPlan::Fetch => backend.fetch(root, None, true),
                SyncPlan::Pull { then_push } => {
                    // Plain `git pull` honors the user's pull.rebase setting.
                    backend.pull(root, false)?;
                    if then_push {
                        backend.push(root, None, false)?;
                    }
                    Ok(())
                }
                SyncPlan::Push => backend.push(root, None, false),
            })
        },
    )
}

/// The remote a new branch is published to: `origin`, else the first one.
pub(super) fn publish_remote(remotes: &[RemoteInfo]) -> Option<&str> {
    remotes
        .iter()
        .find(|remote| remote.name == "origin")
        .or_else(|| remotes.first())
        .map(|remote| remote.name.as_str())
}
