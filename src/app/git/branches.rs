//! Loading and fetching branches and checking them out.

use super::*;

/// Read `repository`'s branches for the history's branch list.
pub fn load_history_branches(state: &AppContext, repository: PathBuf) {
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    let worker_state = state.clone();
    let _ = thread::Builder::new()
        .name("loog-git-history-branches".into())
        .spawn(move || {
            let Ok(branches) = crate::infrastructure::git::service()
                .and_then(|service| service.backend().branches(&repository))
            else {
                return;
            };
            application.post(move || {
                worker_state.update(move |app| {
                    app.git.ui.history_branches = Some((repository, branches));
                });
            });
        });
}

/// List `repository`'s branches into the open branch picker opened as
/// `sequence`. Read-only, so it runs beside any write operation.
pub fn load_branches(state: &AppContext, repository: PathBuf, sequence: u64) {
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    let worker_state = state.clone();
    let spawned = thread::Builder::new()
        .name("loog-git-branches".into())
        .spawn(move || {
            let result = crate::infrastructure::git::service().and_then(|service| {
                let branches = service.backend().branches(&repository)?;
                let worktrees = service.backend().worktrees(&repository)?;
                Ok((branches, worktrees))
            });
            application.post(move || {
                worker_state.update(move |app| {
                    if let Some(picker) = app
                        .git
                        .ui
                        .branch_picker
                        .as_mut()
                        .filter(|picker| picker.sequence == sequence)
                    {
                        picker.listing = BranchListing::from_result(result);
                    }
                });
            });
        })
        .is_ok();
    if !spawned {
        state.update(move |app| {
            if let Some(picker) = app.git.ui.branch_picker.as_mut() {
                picker.listing = BranchListing::Failed("Could not start Git worker.".into());
            }
        });
    }
}

/// Fetch every remote, then reload the open branch picker's list.
pub fn fetch_branches(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    let Some(picker) = state.get().git.ui.branch_picker else {
        return false;
    };
    let Some(repository) = store.get().repository_for_path(&picker.repository).cloned() else {
        return false;
    };
    let sequence = picker.sequence;
    run_with(
        state,
        store,
        repository,
        OperationKind::Fetch,
        "Fetching…",
        |service, root| {
            service.write(root, |backend| {
                backend.fetch(root, None, true)?;
                let branches = backend.branches(root)?;
                let worktrees = backend.worktrees(root)?;
                Ok((branches, worktrees))
            })
        },
        move |app, branches| {
            if let Some(picker) = app
                .git
                .ui
                .branch_picker
                .as_mut()
                .filter(|picker| picker.sequence == sequence)
            {
                picker.listing = BranchListing::from_result(Ok(branches));
            }
        },
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckoutOutcome {
    Switched,
    /// Switched; the changes wait in the stash.
    Stashed,
    /// Switched, but reapplying the changes conflicted. The stash is kept.
    CarryConflicted,
    /// Refused: these files have changes the switch would overwrite.
    Blocked(Vec<String>),
}

/// Check out `checkout` with `backend`, handling local changes per `mode`.
/// A switch that fails after stashing restores the stash, so a failure
/// never leaves the changes stashed away.
pub fn checkout_with(
    backend: &CliGitBackend,
    root: &Path,
    checkout: &Checkout,
    mode: StashMode,
) -> GitResult<CheckoutOutcome> {
    let switch = || match checkout {
        Checkout::Switch(name) => backend.switch(root, name),
        Checkout::Create(name) => backend.create_branch(root, name, None),
        Checkout::Track(remote) => backend.switch_tracking(root, remote),
        Checkout::OpenWorktree { .. } => Err(GitError::new(
            GitErrorKind::Other,
            "Open the existing worktree instead of switching branches.",
        )),
    };
    if mode == StashMode::Refuse {
        return match switch() {
            Ok(()) => Ok(CheckoutOutcome::Switched),
            Err(error) if error.kind == GitErrorKind::DirtyWorktree => {
                Ok(CheckoutOutcome::Blocked(overwritten_files(&error)))
            }
            Err(error) => Err(error),
        };
    }
    // `git stash push` succeeds without stashing when there is nothing to
    // stash; only a new top entry is ours to pop.
    let top = |backend: &CliGitBackend| {
        backend
            .stash_list(root)
            .map(|stashes| stashes.first().map(|stash| stash.oid.clone()))
    };
    let before = top(backend)?;
    let message = format!("Loog: before switching to {}", checkout.target());
    backend.stash_push(root, Some(&message), true, false)?;
    let stashed = top(backend)? != before;
    if let Err(error) = switch() {
        if stashed && let Err(restore) = backend.stash_pop(root) {
            return Err(GitError::new(
                GitErrorKind::Other,
                "Could not switch branches; your changes are kept in the stash.",
            )
            .with_detail(format!(
                "{}\n{}",
                error.user_message(),
                restore.user_message()
            )));
        }
        return Err(error);
    }
    if !stashed {
        return Ok(CheckoutOutcome::Switched);
    }
    if mode == StashMode::Keep {
        return Ok(CheckoutOutcome::Stashed);
    }
    Ok(match backend.stash_pop(root) {
        Ok(()) => CheckoutOutcome::Switched,
        Err(_) => CheckoutOutcome::CarryConflicted,
    })
}

/// The files Git lists, tab-indented, as blocking an operation.
pub(super) fn overwritten_files(error: &GitError) -> Vec<String> {
    error
        .detail
        .as_deref()
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix('\t'))
        .map(|path| path.trim().to_owned())
        .filter(|path| !path.is_empty())
        .collect()
}

/// Check out `checkout` in the repository at `root`.
pub fn checkout(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: &Path,
    checkout: Checkout,
    mode: StashMode,
) -> bool {
    if let Checkout::OpenWorktree { path, .. } = checkout {
        return open_worktree(state, store, path);
    }
    let Some(repository) = store.get().repository_for_path(root).cloned() else {
        return false;
    };
    if state
        .get()
        .workspace
        .has_dirty_paths_under(&repository.worktree_root)
    {
        state.update(|app| {
            app.show_toast("Save or discard editor changes before switching branches.")
        });
        return false;
    }
    if store.get().operation.is_some() {
        state.update(|app| app.show_toast("Wait for the running Git operation to finish."));
        return false;
    }
    let target = checkout.target().to_owned();
    let message = match (&checkout, mode) {
        (Checkout::Create(name), _) => format!("Creating {name}…"),
        (_, StashMode::Refuse) => format!("Switching to {target}…"),
        (_, StashMode::Keep | StashMode::Carry) => format!("Stashing and switching to {target}…"),
    };
    let repository_root = repository.worktree_root.clone();
    let blocked_checkout = checkout.clone();
    run_with(
        state,
        store,
        repository,
        OperationKind::Checkout,
        message,
        move |service, root| {
            service.write(root, |backend| {
                checkout_with(backend, root, &checkout, mode)
            })
        },
        move |app, outcome| match outcome {
            CheckoutOutcome::Switched => {}
            CheckoutOutcome::Stashed => {
                app.show_success(format!(
                    "Switched to {target}. Your changes are in the stash."
                ));
            }
            CheckoutOutcome::CarryConflicted => {
                app.show_error(format!(
                    "Switched to {target}, but your changes conflict with it. Resolve the \
                     conflicts; the stash was kept."
                ));
            }
            CheckoutOutcome::Blocked(files) => {
                app.git.ui.stash_switch = Some(StashSwitchRequest {
                    repository: repository_root,
                    checkout: blocked_checkout,
                    files,
                    restore_terminal: app.terminal.ui.terminal_focused,
                });
            }
        },
    )
}
