//! Worktree opening, creation and removal.

use super::*;

/// Open means add the worktree and select its repository in our single window.
pub fn open_worktree(state: &AppContext, store: &State<GitStoreSnapshot>, path: PathBuf) -> bool {
    if !crate::infrastructure::git::repo_fs::is_dir(&path) {
        state.update(|app| {
            app.show_error(format!(
                "Worktree is no longer available: {}",
                path.display()
            ))
        });
        return false;
    }
    let path = crate::infrastructure::git::repo_fs::canonical(path);
    // An environment has no workspace folder to add a worktree to; Source Control scans it.
    if crate::infrastructure::git::remote::is_remote(&path) {
        state.update(|app| app.git.model.add_environment_worktree(path.clone()));
    } else {
        state.update(|app| crate::app::explorer::add_folder(app, path.clone()));
    }
    select_repository(state, store, path);
    state
        .services()
        .map(|runtime| runtime.git_poll_control())
        .unwrap_or_default()
        .request_refresh();
    true
}

pub fn add_worktree_folder(state: &AppContext, path: PathBuf) {
    if !crate::infrastructure::git::repo_fs::is_dir(&path) {
        state.update(|app| {
            app.show_error(format!(
                "Worktree is no longer available: {}",
                path.display()
            ))
        });
        return;
    }
    if crate::infrastructure::git::remote::is_remote(&path) {
        state.update(|app| app.git.model.add_environment_worktree(path));
    } else {
        state.update(|app| crate::app::explorer::add_folder(app, path));
    }
    state
        .services()
        .map(|runtime| runtime.git_poll_control())
        .unwrap_or_default()
        .request_refresh();
}

pub(super) fn default_worktree_path(repository: &Path, checkout: &Checkout) -> PathBuf {
    let branch = match checkout {
        Checkout::Track(remote) => remote
            .split_once('/')
            .map_or(remote.as_str(), |(_, name)| name),
        _ => checkout.target(),
    };
    let suffix = branch
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect::<String>();
    let name = repository.file_name().unwrap_or_default().to_string_lossy();
    repository
        .parent()
        .unwrap_or(repository)
        .join(format!("{name}-{suffix}"))
}

pub(super) fn create_worktree_message(path: &Path, checkout: &Checkout) -> String {
    format!(
        "Check out {} and add it to the workspace:\n{}",
        checkout.target(),
        crate::ui::display_path(path)
    )
}

pub fn request_create_worktree(state: &AppContext, repository: PathBuf, checkout: Checkout) {
    let path = default_worktree_path(&repository, &checkout);
    state.update(move |app| {
        app.git.ui.branch_picker = None;
        app.git.ui.confirm = Some(GitConfirm {
            title: "New Worktree".into(),
            message: create_worktree_message(&path, &checkout),
            confirm_label: "Create",
            destructive: false,
            action: GitConfirmAction::CreateWorktree {
                repository,
                path,
                checkout,
            },
            restore_terminal: app.terminal.ui.terminal_focused,
        });
    });
}

pub fn choose_worktree_location(state: &AppContext) {
    use lgui::dialogs::{FileDialogOptions, system_file_dialogs};
    let Some(confirm) = state.get().git.ui.confirm else {
        return;
    };
    let GitConfirmAction::CreateWorktree { path, .. } = confirm.action else {
        return;
    };
    let mut options = FileDialogOptions::new().title("Choose Parent Folder for Worktree");
    if let Some(parent) = path.parent() {
        options = options.directory(parent);
    }
    let Some(parent) = system_file_dialogs().pick_folder(&options) else {
        return;
    };
    let Some(name) = path.file_name() else {
        return;
    };
    let path = parent.join(name);
    state.update(move |app| {
        if let Some(confirm) = app.git.ui.confirm.as_mut()
            && let GitConfirmAction::CreateWorktree {
                path: target,
                checkout,
                ..
            } = &mut confirm.action
        {
            *target = path;
            confirm.message = create_worktree_message(target, checkout);
        }
    });
}

pub(super) fn create_worktree_with(
    backend: &CliGitBackend,
    root: &Path,
    path: &Path,
    checkout: &Checkout,
) -> GitResult<()> {
    match checkout {
        Checkout::Switch(branch) => backend.add_worktree(root, path, Some(branch), false),
        Checkout::Create(branch) => backend.add_worktree(root, path, Some(branch), true),
        Checkout::Track(remote) => backend.add_tracking_worktree(root, path, remote),
        Checkout::OpenWorktree { .. } => Err(GitError::new(
            GitErrorKind::Other,
            "This branch already has a worktree. Open it instead.",
        )),
    }
}

pub fn create_worktree(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: &Path,
    path: PathBuf,
    checkout: Checkout,
) -> bool {
    if store.get().operation.is_some() {
        state.update(|app| app.show_toast("Wait for the running Git operation to finish."));
        return false;
    }
    let Some(repository) = store.get().repository_for_path(root).cloned() else {
        return false;
    };
    let created = path.clone();
    run_with(
        state,
        store,
        repository,
        OperationKind::Worktree,
        "Creating worktree…",
        move |service, root| {
            service.write(root, |backend| {
                create_worktree_with(backend, root, &path, &checkout)
            })
        },
        move |app, ()| {
            let path = crate::infrastructure::git::repo_fs::canonical(created);
            if crate::infrastructure::git::remote::is_remote(&path) {
                app.git.model.add_environment_worktree(path.clone());
            } else {
                crate::app::explorer::add_folder(app, path.clone());
            }
            let active_path = app.workspace.active_git_path();
            app.git.model.pin_repository(path, active_path);
            app.git.ui.reset_scroll();
            app.show_success("Created worktree and added it to the workspace.");
        },
    )
}

pub(super) fn worktree_removal_confirmation(
    repository: PathBuf,
    path: PathBuf,
    force: bool,
    restore_terminal: bool,
) -> GitConfirm {
    GitConfirm {
        title: if force {
            "Force Delete Worktree"
        } else {
            "Delete Worktree"
        }
        .into(),
        message: if force {
            format!(
                "This worktree has modified or untracked files. Permanently delete them?\n{}",
                crate::ui::display_path(&path)
            )
        } else {
            format!(
                "Delete this worktree from disk? Its branch will be kept.\n{}",
                crate::ui::display_path(&path)
            )
        },
        confirm_label: if force { "Force Delete" } else { "Delete" },
        destructive: true,
        action: GitConfirmAction::RemoveWorktree {
            repository,
            path,
            force,
        },
        restore_terminal,
    }
}

pub fn request_remove_worktree(
    state: &AppContext,
    repository: PathBuf,
    path: PathBuf,
    force: bool,
) {
    state.update(move |app| {
        app.git.ui.confirm = Some(worktree_removal_confirmation(
            repository,
            path,
            force,
            app.terminal.ui.terminal_focused,
        ));
    });
}

/// Re-read metadata before removal so an external lock or a stale UI cannot
/// turn the wrong worktree into a deletion target.
pub(super) fn remove_worktree_with(
    backend: &CliGitBackend,
    root: &Path,
    path: &Path,
    force: bool,
) -> GitResult<bool> {
    let worktrees = backend.worktrees(root)?;
    let worktree = worktrees
        .iter()
        .find(|worktree| worktree.path == path)
        .ok_or_else(|| {
            GitError::new(
                GitErrorKind::Other,
                "This worktree is no longer registered.",
            )
        })?;
    if path == root
        || worktrees.first().is_some_and(|main| main.path == path)
        || worktree.bare
        || worktree.locked.is_some()
    {
        return Err(GitError::new(
            GitErrorKind::Other,
            "The current, main, or locked worktree cannot be deleted.",
        ));
    }
    match backend.remove_worktree(root, path, force) {
        Ok(()) => Ok(true),
        Err(error) if !force && error.kind == GitErrorKind::DirtyWorktree => Ok(false),
        Err(error) => Err(error),
    }
}

pub fn remove_worktree(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: &Path,
    path: PathBuf,
    force: bool,
) -> bool {
    if store.get().operation.is_some() {
        state.update(|app| app.show_toast("Wait for the running Git operation to finish."));
        return false;
    }
    let Some(repository) = store.get().repository_for_path(root).cloned() else {
        return false;
    };
    if state
        .get()
        .workspace
        .dirty_git_paths()
        .iter()
        .any(|dirty| dirty.starts_with(&path))
    {
        state.update(|app| {
            app.show_toast("Save or discard editor changes before deleting this worktree.")
        });
        return false;
    }
    let source = repository.worktree_root.clone();
    let target = path.clone();
    run_with(
        state,
        store,
        repository,
        OperationKind::Worktree,
        "Deleting worktree…",
        move |service, root| {
            service.write(root, |backend| {
                remove_worktree_with(backend, root, &path, force)
            })
        },
        move |app, removed| {
            if removed {
                crate::app::explorer::forget_worktree(app, &target);
                app.git.model.forget_environment_worktree(&target);
                app.show_success("Deleted worktree. Its branch was kept.");
            } else {
                app.git.ui.confirm = Some(worktree_removal_confirmation(
                    source,
                    target,
                    true,
                    app.terminal.ui.terminal_focused,
                ));
            }
        },
    )
}
