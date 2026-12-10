//! Committing, pushing and continuing or aborting an operation.

use super::*;

/// Commit the changes ticked in the Changes list; amending needs none.
pub fn commit(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    // Mid-operation the commit button is Continue, and so is its shortcut.
    if let Some(repository) = active_repository(store)
        && let Some(wording) =
            crate::features::git::operation::operation_text(repository.repository_state)
    {
        if wording.continue_label.is_none() {
            return false;
        }
        let conflicted = repository
            .files
            .values()
            .any(|file| file.conflict.is_some());
        if conflicted {
            state.update(|app| app.show_toast("Resolve and stage the conflicted files first."));
            return false;
        }
        return continue_operation(state, store);
    }
    request_commit(state, store, false)
}

pub fn commit_and_push(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    if crate::ui::git::drawer::commit_reason(&state.get().git, &store.get()).is_some() {
        return false;
    }
    request_commit(state, store, true)
}

pub(super) fn request_commit(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    push: bool,
) -> bool {
    let app = state.get();
    let message = app.git.ui.commit_input.text().trim().to_owned();
    let amend = app.git.ui.commit_amend;
    drop(app);
    if message.is_empty() && !amend {
        state.update(|app| app.show_toast("Enter a commit message."));
        return false;
    }
    let Some(repository) = active_repository(store) else {
        return false;
    };
    let [conflicts, ..] = sections(store, &repository);
    if !conflicts.is_empty() {
        state.update(|app| app.show_toast("Resolve and stage the conflicted files first."));
        return false;
    }
    let app = state.get();
    let files = crate::ui::git::panel::changed_files(&store.get());
    let targets = app.git.ui.commit_selection.targets(
        files
            .iter()
            .map(|(path, untracked)| (path.as_path(), *untracked)),
    );
    drop(app);
    if targets.is_empty() && !amend {
        state.update(|app| app.show_toast("Select the changes to commit."));
        return false;
    }
    commit_paths(state, store, repository, message, targets, push)
}

/// Add the chosen files and blocks, and commit just them, with the drawer's options.
pub(super) fn commit_paths(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    repository: RepositorySnapshot,
    message: String,
    targets: crate::features::git::commit_selection::CommitTargets,
    push: bool,
) -> bool {
    let app = state.get();
    let amend = app.git.ui.commit_amend;
    let signoff = app.git.ui.commit_signoff;
    let publish = repository.upstream.is_none();
    let branch = match &repository.head {
        HeadState::Branch(name) => Some(name.clone()),
        _ => None,
    };
    drop(app);
    run_with(
        state,
        store,
        repository,
        OperationKind::Commit,
        if amend {
            "Amending…"
        } else {
            "Committing…"
        },
        move |service, root| {
            service.write(root, |backend| {
                backend.commit_selection(
                    root,
                    &targets.whole,
                    &targets.blocks,
                    &message,
                    amend,
                    signoff,
                )?;
                // A rejected push must not turn a successful local commit into
                // a failed commit or leave its message ready for duplication.
                let push_error = if push {
                    let result = if publish {
                        backend.remotes(root).and_then(|remotes| {
                            let remote = publish_remote(&remotes).ok_or_else(|| {
                                GitError::new(
                                    GitErrorKind::Other,
                                    "Add a remote before publishing this branch.",
                                )
                            })?;
                            let branch = branch.as_deref().ok_or_else(|| {
                                GitError::new(
                                    GitErrorKind::Other,
                                    "Check out a branch before pushing.",
                                )
                            })?;
                            backend.push(root, Some((remote, branch)), false)
                        })
                    } else {
                        backend.push(root, None, false)
                    };
                    result.err().map(|error| error.user_message())
                } else {
                    None
                };
                Ok(push_error)
            })
        },
        |app, push_error| {
            app.git.ui.commit_amend = false;
            app.git.ui.commit_selection.clear();
            if let Some(error) = push_error {
                app.show_error(crate::features::output::source_error(
                    "git",
                    "Git",
                    format!("Committed locally, but push failed: {error}"),
                ));
            }
        },
    )
}

/// The active repository, unless an open editor buffer under it has unsaved
/// changes that an operation rewriting the worktree could conflict with.
pub(super) fn repository_without_unsaved(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    doing: &str,
) -> Option<RepositorySnapshot> {
    let repository = active_repository(store)?;
    if state
        .get()
        .workspace
        .has_dirty_paths_under(&repository.worktree_root)
    {
        let message = format!("Save or revert the open editor changes before {doing}.");
        state.update(move |app| app.show_toast(message));
        return None;
    }
    Some(repository)
}

/// Continue the merge, rebase, cherry-pick or revert in progress.
pub fn continue_operation(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    let Some(repository) = repository_without_unsaved(state, store, "continuing") else {
        return false;
    };
    let operation = repository.repository_state;
    run(
        state,
        store,
        repository,
        OperationKind::Other,
        "Continuing…",
        move |service, root| {
            service.write(root, |backend| backend.continue_operation(root, operation))
        },
    )
}

/// Ask before aborting the operation in progress, which discards its work.
pub fn request_abort(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    let Some(repository) = repository_without_unsaved(state, store, "aborting") else {
        return false;
    };
    let operation = repository.repository_state;
    let (title, message) = match operation {
        RepositoryState::MergeInProgress => (
            "Abort the merge?",
            "The branch returns to where it was before the merge.",
        ),
        RepositoryState::RebaseInProgress => (
            "Abort the rebase?",
            "The branch returns to where it was before the rebase.",
        ),
        RepositoryState::CherryPickInProgress => (
            "Abort the cherry-pick?",
            "The branch returns to where it was before the cherry-pick.",
        ),
        RepositoryState::RevertInProgress => (
            "Abort the revert?",
            "The branch returns to where it was before the revert.",
        ),
        RepositoryState::Bisecting => (
            "End the bisect?",
            "Git checks out the branch you started bisecting from.",
        ),
        _ => return false,
    };
    let root = repository.worktree_root;
    state.update(move |app| {
        app.git.ui.confirm = Some(GitConfirm {
            title: title.into(),
            message: format!("{message} Conflict resolutions made so far are lost."),
            confirm_label: if operation == RepositoryState::Bisecting {
                "End Bisect"
            } else {
                "Abort"
            },
            destructive: true,
            action: GitConfirmAction::AbortOperation {
                repository: root,
                operation,
            },
            restore_terminal: app.terminal.ui.terminal_focused,
        });
    });
    true
}

/// Abort a confirmed operation in progress.
pub fn abort_operation(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: &Path,
    operation: RepositoryState,
) -> bool {
    let Some(repository) = store.get().repository_for_path(root).cloned() else {
        return false;
    };
    run(
        state,
        store,
        repository,
        OperationKind::Other,
        "Aborting…",
        move |service, root| {
            service.write(root, |backend| backend.abort_operation(root, operation))
        },
    )
}

/// Resolve a conflicted file with one side's version and stage it.
pub fn resolve_conflict(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    path: PathBuf,
    side: ConflictSide,
) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    if unsaved(
        state,
        &repository.worktree_root,
        std::slice::from_ref(&path),
    ) {
        state.update(|app| {
            app.show_toast("Save or revert the open editor changes before resolving.")
        });
        return false;
    }
    let message = count_label(std::slice::from_ref(&path), "Resolving");
    run(
        state,
        store,
        repository,
        OperationKind::Other,
        message,
        move |service, root| {
            service.write(root, |backend| backend.resolve_conflict(root, &path, side))
        },
    )
}
