//! Staging, unstaging, conflict staging and discarding paths.

use super::*;

pub fn stage_paths(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    paths: Vec<PathBuf>,
) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    if paths.is_empty() {
        return false;
    }
    if paths.iter().any(|path| {
        repository
            .files
            .get(path)
            .is_some_and(|file| file.conflict.is_some())
    }) {
        return stage_conflicted(state, store, paths, false);
    }
    let message = count_label(&paths, "Staging");
    run(
        state,
        store,
        repository,
        OperationKind::Stage,
        message,
        move |service, root| service.write(root, |backend| backend.stage(root, &paths)),
    )
}

/// What marking unmerged files resolved came to.
pub(super) enum Resolved {
    Staged,
    /// Git still finds conflict markers in these files; nothing was staged.
    Markers(std::collections::BTreeMap<PathBuf, usize>),
}

/// Mark unmerged `paths` resolved. Git decides whether markers are left, with
/// `git diff --check`; unless `confirmed`, leftovers ask first. The check
/// reads the file on disk, so unsaved edits must be saved before.
pub fn stage_conflicted(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    paths: Vec<PathBuf>,
    confirmed: bool,
) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    if unsaved(state, &repository.worktree_root, &paths) {
        state.update(|app| app.show_toast("Save the file before marking it resolved."));
        return false;
    }
    let message = count_label(&paths, "Marking resolved");
    let asked = paths.clone();
    run_with(
        state,
        store,
        repository,
        OperationKind::Stage,
        message,
        move |service, root| {
            service.write(root, |backend| {
                if !confirmed {
                    let left = backend.leftover_conflict_markers(root, &paths)?;
                    if !left.is_empty() {
                        return Ok(Resolved::Markers(left));
                    }
                }
                backend.stage(root, &paths)?;
                Ok(Resolved::Staged)
            })
        },
        move |app, resolved| {
            let Resolved::Markers(left) = resolved else {
                return;
            };
            let lines: usize = left.values().sum();
            let message = match left.keys().collect::<Vec<_>>().as_slice() {
                [path] => format!(
                    "{} still has {lines} conflict marker line{}.",
                    file_name(path),
                    if lines == 1 { "" } else { "s" }
                ),
                files => format!("{} files still have conflict markers.", files.len()),
            };
            app.git.ui.confirm = Some(GitConfirm {
                title: "Mark as resolved?".into(),
                message,
                confirm_label: "Mark Resolved",
                destructive: false,
                action: GitConfirmAction::StageConflicted { paths: asked },
                restore_terminal: app.terminal.ui.terminal_focused,
            });
        },
    )
}

pub fn unstage_paths(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    paths: Vec<PathBuf>,
) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    if paths.is_empty() {
        return false;
    }
    let message = count_label(&paths, "Unstaging");
    run(
        state,
        store,
        repository,
        OperationKind::Unstage,
        message,
        move |service, root| service.write(root, |backend| backend.unstage(root, &paths)),
    )
}

/// Ask before discarding: worktree changes to `tracked` files are lost and
/// `untracked` files go to the system trash.
pub fn request_discard(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    tracked: Vec<PathBuf>,
    untracked: Vec<PathBuf>,
) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    let root = repository.worktree_root;
    let all = tracked
        .iter()
        .chain(&untracked)
        .cloned()
        .collect::<Vec<_>>();
    if all.is_empty() {
        return false;
    }
    if unsaved(state, &root, &all) {
        state.update(|app| {
            app.show_toast("Save or revert the open editor changes before discarding.")
        });
        return false;
    }
    let title = match all.as_slice() {
        [path] if untracked.is_empty() => format!("Discard changes to {}?", file_name(path)),
        [path] => format!("Delete {}?", file_name(path)),
        _ => format!("Discard changes to {} files?", all.len()),
    };
    // An environment has no trash to move files to: they are deleted for good.
    let remote = crate::infrastructure::git::remote::is_remote(&root);
    let message = match (tracked.is_empty(), untracked.is_empty(), remote) {
        (false, true, _) => "Your changes will be lost. This cannot be undone.",
        (true, false, false) => "Untracked files are moved to the trash.",
        (true, false, true) => "Untracked files are deleted. This cannot be undone.",
        (_, _, false) => {
            "Changes to tracked files will be lost; untracked files are moved to the trash."
        }
        (_, _, true) => {
            "Changes to tracked files will be lost and untracked files are deleted. This cannot be undone."
        }
    };
    state.update(move |app| {
        app.git.ui.confirm = Some(GitConfirm {
            title,
            message: message.to_owned(),
            confirm_label: if untracked.is_empty() {
                "Discard"
            } else {
                "Discard and Delete"
            },
            destructive: true,
            action: GitConfirmAction::Discard {
                repository: root,
                tracked,
                untracked,
            },
            restore_terminal: app.terminal.ui.terminal_focused,
        });
    });
    true
}

/// Discard confirmed changes: restore `tracked` files from the index and
/// move `untracked` files to the trash.
pub fn discard_paths(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: &Path,
    tracked: Vec<PathBuf>,
    untracked: Vec<PathBuf>,
) -> bool {
    let Some(repository) = store.get().repository_for_path(root).cloned() else {
        return false;
    };
    let all = tracked
        .iter()
        .chain(&untracked)
        .cloned()
        .collect::<Vec<_>>();
    let message = count_label(&all, "Discarding");
    run_with(
        state,
        store,
        repository,
        OperationKind::Restore,
        message,
        move |service, root| {
            service.write(root, |backend| {
                if !tracked.is_empty() {
                    backend.restore_worktree(root, &tracked)?;
                }
                if crate::infrastructure::git::remote::is_remote(root) {
                    if !untracked.is_empty() {
                        backend.clean_untracked(root, &untracked)?;
                    }
                    return Ok(Vec::new());
                }
                let mut deleted = Vec::new();
                for path in &untracked {
                    let path = root.join(path);
                    match crate::app::explorer::move_path_to_trash(&path) {
                        Ok(true) => deleted.push(path),
                        Ok(false) => {}
                        Err(error) => return Err(GitError::new(GitErrorKind::Io, error)),
                    }
                }
                Ok(deleted)
            })
        },
        |app, deleted| {
            for path in deleted {
                crate::app::explorer::apply_deleted_path_state(app, &path);
            }
        },
    )
}
