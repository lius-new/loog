//! Stashing, applying and dropping, and applying diff blocks and reverts.

use super::*;

/// Stash every change, untracked files included.
pub fn stash_all(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    let Some(repository) = repository_without_unsaved(state, store, "stashing") else {
        return false;
    };
    if repository.files.is_empty() {
        state.update(|app| app.show_toast("There are no changes to stash."));
        return false;
    }
    run(
        state,
        store,
        repository,
        OperationKind::Stash,
        "Stashing…",
        |service, root| {
            service.write(root, |backend| {
                backend.stash_push(root, None, true, false).map(|_| ())
            })
        },
    )
}

/// The current index of the stash `oid`; indices shift as stashes come and go.
pub(super) fn stash_index(backend: &CliGitBackend, root: &Path, oid: &str) -> GitResult<usize> {
    backend
        .stash_list(root)?
        .into_iter()
        .find(|stash| stash.oid == oid)
        .map(|stash| stash.index)
        .ok_or_else(|| GitError::new(GitErrorKind::Other, "The stash no longer exists."))
}

/// Apply the stash `oid`, removing it when `pop`.
pub fn apply_stash(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    oid: String,
    pop: bool,
) -> bool {
    let doing = if pop {
        "popping a stash"
    } else {
        "applying a stash"
    };
    let Some(repository) = repository_without_unsaved(state, store, doing) else {
        return false;
    };
    run(
        state,
        store,
        repository,
        OperationKind::Stash,
        if pop {
            "Popping stash…"
        } else {
            "Applying stash…"
        },
        move |service, root| {
            service.write(root, |backend| {
                let index = stash_index(backend, root, &oid)?;
                backend.stash_apply(root, index, pop)
            })
        },
    )
}

/// Ask before dropping the stash `oid`.
pub fn request_drop_stash(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    oid: String,
) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    let Some(stash) = repository.stashes.iter().find(|stash| stash.oid == oid) else {
        return false;
    };
    let message = format!("\"{}\" is deleted. This cannot be undone.", stash.message);
    let root = repository.worktree_root;
    state.update(move |app| {
        app.git.ui.confirm = Some(GitConfirm {
            title: "Drop this stash?".into(),
            message,
            confirm_label: "Drop",
            destructive: true,
            action: GitConfirmAction::DropStash {
                repository: root,
                oid,
            },
            restore_terminal: app.terminal.ui.terminal_focused,
        });
    });
    true
}

/// Drop a confirmed stash.
pub fn drop_stash(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: &Path,
    oid: String,
) -> bool {
    let Some(repository) = store.get().repository_for_path(root).cloned() else {
        return false;
    };
    run(
        state,
        store,
        repository,
        OperationKind::Stash,
        "Dropping stash…",
        move |service, root| {
            service.write(root, |backend| {
                let index = stash_index(backend, root, &oid)?;
                backend.stash_drop(root, index)
            })
        },
    )
}

/// Apply `action` to `block` of `path`'s `target` diff. The change is cut
/// from a fresh zero-context diff, so it applies exactly as Git sees it now.
pub fn apply_block(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: &Path,
    path: PathBuf,
    target: crate::features::git::DiffTarget,
    block: ChangeBlock,
    action: BlockAction,
) -> bool {
    let Some(repository) = store.get().repository_for_path(root).cloned() else {
        return false;
    };
    if action == BlockAction::Discard
        && unsaved(
            state,
            &repository.worktree_root,
            std::slice::from_ref(&path),
        )
    {
        state.update(|app| {
            app.show_toast("Save or revert the open editor changes before discarding.")
        });
        return false;
    }
    let (kind, message) = match action {
        BlockAction::Stage => (OperationKind::Stage, "Staging change…"),
        BlockAction::Unstage => (OperationKind::Unstage, "Unstaging change…"),
        BlockAction::Discard => (OperationKind::Restore, "Discarding change…"),
    };
    run(
        state,
        store,
        repository,
        kind,
        message,
        move |service, root| {
            service.write(root, |backend| {
                apply_block_with(backend, root, &path, target, block, action)
            })
        },
    )
}

/// [`apply_block`]'s Git work.
pub(super) fn apply_block_with(
    backend: &CliGitBackend,
    root: &Path,
    path: &Path,
    target: crate::features::git::DiffTarget,
    block: ChangeBlock,
    action: BlockAction,
) -> GitResult<()> {
    let raw = backend.zero_context_diff(root, target, path)?;
    let diff = crate::features::git::diff::split_raw_diff(&raw)?;
    let hunk = diff
        .hunks
        .iter()
        .find(|hunk| {
            (
                hunk.old_start,
                hunk.old_lines,
                hunk.new_start,
                hunk.new_lines,
            ) == (
                block.old_start,
                block.old_lines,
                block.new_start,
                block.new_lines,
            )
        })
        .ok_or_else(|| {
            GitError::new(
                GitErrorKind::Conflict,
                "The change moved since the diff was shown. Try again.",
            )
        })?;
    let patch = diff.patch(hunk).ok_or_else(|| {
        GitError::new(
            GitErrorKind::Unsupported,
            "New, deleted and renamed files are staged as a whole.",
        )
    })?;
    let (to_index, reverse) = match action {
        BlockAction::Stage => (true, false),
        BlockAction::Unstage => (true, true),
        BlockAction::Discard => (false, true),
    };
    backend.apply_zero_context_patch(root, &patch, to_index, reverse)
}

/// Ask before discarding one change block.
pub fn request_discard_block(state: &AppContext, root: PathBuf, path: PathBuf, block: ChangeBlock) {
    let lines = block.new_lines.max(block.old_lines);
    let message = format!(
        "The change to {} line{} in {} will be lost. This cannot be undone.",
        lines,
        if lines == 1 { "" } else { "s" },
        file_name(&path)
    );
    state.update(move |app| {
        app.git.ui.confirm = Some(GitConfirm {
            title: "Discard this change?".into(),
            message,
            confirm_label: "Discard",
            destructive: true,
            action: GitConfirmAction::DiscardBlock {
                repository: root,
                path,
                block,
            },
            restore_terminal: app.terminal.ui.terminal_focused,
        });
    });
}

/// Create a commit that undoes commit `oid`. Conflicts leave a revert in
/// progress for Source Control to continue or abort.
pub fn revert_commit(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: &Path,
    oid: String,
) -> bool {
    let Some(repository) = store.get().repository_for_path(root).cloned() else {
        return false;
    };
    if state
        .get()
        .workspace
        .has_dirty_paths_under(&repository.worktree_root)
    {
        state.update(|app| {
            app.show_toast("Save or revert the open editor changes before reverting.")
        });
        return false;
    }
    let short = crate::features::git::diff_document::short_oid(&oid).to_owned();
    run_with(
        state,
        store,
        repository,
        OperationKind::Other,
        "Reverting commit…",
        move |service, root| service.write(root, |backend| backend.revert(root, &oid)),
        move |app, ()| app.show_success(format!("Reverted commit {short}.")),
    )
}
