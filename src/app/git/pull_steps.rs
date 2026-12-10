//! A pull that local changes block, done in two steps the person takes in order: stash
//! the changes, then pull and put them back. Each step is a notification; the second one
//! stays disabled until the first is done.

use super::*;
use crate::app::notifications::{Handler, failure, show_in_output};
use crate::domain::action::ActionRef;
use crate::domain::notification_center::{Raise, Severity};
use crate::features::output::ChannelId;

const OWNER: &str = "app";

fn step_key(root: &Path, step: u8) -> String {
    format!("git-pull-steps:{}:{step}", root.display())
}

/// Offers the two steps for the active repository after a pull that local changes
/// blocked. `text` is the failure already written to Output. False when no repository
/// is active, so the caller reports the failure as usual.
pub fn offer_stash_pull(state: &AppContext, store: &State<GitStoreSnapshot>, text: &str) -> bool {
    let Some(repository) = active_repository(store) else {
        return false;
    };
    let root = repository.worktree_root;
    let channel = ChannelId::new("app:git");
    let (task_state, task_store, task_root) = (state.clone(), store.clone(), root.clone());
    let first: Handler = Arc::new(move || {
        stash_changes(&task_state, &task_store, task_root.clone());
    });
    let text = text.to_owned();
    state.update(move |app| {
        // The second step is raised first: the first is then the newest and comes on top.
        app.notify(
            Raise::new(
                OWNER,
                "Git",
                Severity::Info,
                "Step 2 of 2: pull and restore",
            )
            .key(step_key(&root, 2))
            .summary("Pulls, then puts your changes back.")
            // Nothing runs this yet; it shows disabled until step 1 is done.
            .action(ActionRef::new("git::PullAndRestore", "Pull and restore").default_action()),
        );
        app.notify_with(
            Raise::new(
                OWNER,
                "Git",
                Severity::Warning,
                "Step 1 of 2: stash your changes",
            )
            .key(step_key(&root, 1))
            .summary("Pulling needs a clean working tree.")
            .details(text)
            .action(show_in_output(&channel)),
            vec![("Stash changes".to_owned(), first)],
        );
    });
    true
}

/// Step 1: stash everything, then enable step 2 with the stash it made.
fn stash_changes(state: &AppContext, store: &State<GitStoreSnapshot>, root: PathBuf) {
    let Some(repository) = repository_without_unsaved(state, store, "stashing") else {
        return;
    };
    let (task_state, task_store) = (state.clone(), store.clone());
    run_with(
        state,
        store,
        repository,
        OperationKind::Stash,
        "Stashing…",
        |service, root| {
            service.write(root, |backend| {
                backend.stash_push(root, Some("Loog: before pull"), true, false)?;
                // The stash just made is the newest.
                Ok(backend.stash_list(root)?.into_iter().next().map(|s| s.oid))
            })
        },
        move |app, oid| {
            let Some(oid) = oid else {
                app.show_toast("There was nothing to stash.");
                return;
            };
            app.notify(
                Raise::new(
                    OWNER,
                    "Git",
                    Severity::Success,
                    "Step 1 of 2: changes stashed",
                )
                .key(step_key(&root, 1))
                .summary("Your changes are saved in a stash."),
            );
            let second: Handler = Arc::new({
                let root = root.clone();
                move || pull_and_restore(&task_state, &task_store, root.clone(), oid.clone())
            });
            app.enable_notification_actions(
                OWNER,
                &step_key(&root, 2),
                vec![("Pull and restore".to_owned(), second)],
            );
        },
    );
}

/// Step 2: pull, then pop the stash from step 1. A stash that does not apply cleanly is
/// reported, not lost: Git keeps it.
fn pull_and_restore(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: PathBuf,
    oid: String,
) {
    let Some(repository) = repository_without_unsaved(state, store, "pulling") else {
        return;
    };
    run_with(
        state,
        store,
        repository,
        OperationKind::Pull,
        "Pulling…",
        move |service, root| {
            service.write(root, |backend| {
                backend.pull(root, false)?;
                // The pull is done; what became of the stash is reported separately.
                Ok(stash_index(backend, root, &oid)
                    .and_then(|index| backend.stash_apply(root, index, true)))
            })
        },
        move |app, restored| {
            app.withdraw_notification(OWNER, &step_key(&root, 1));
            app.withdraw_notification(OWNER, &step_key(&root, 2));
            match restored {
                Ok(()) => app.show_success("Pulled and restored your changes."),
                Err(error) => {
                    let text = crate::features::output::source_error(
                        "git",
                        "Git",
                        format!(
                            "Pulled, but your changes did not apply cleanly and are still in the stash. {}",
                            error.user_message()
                        ),
                    );
                    app.notify(failure(
                        "Git",
                        &ChannelId::new("app:git"),
                        "Pulled, but your changes were not restored",
                        &text,
                    ));
                }
            }
        },
    );
}
