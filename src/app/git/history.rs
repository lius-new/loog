//! Commit history paging, commit details and the hover cards.

use super::*;

/// Load the newest commits of `root`'s HEAD, which is at `head`, into the
/// Source Control history. Read-only, so it runs beside any operation.
pub fn load_history(state: &AppContext, root: PathBuf, head: Option<String>) {
    load_history_of(state, root, head, None);
}

/// Like [`load_history`], restricted to the commits that touched `path`.
pub fn load_history_of(
    state: &AppContext,
    root: PathBuf,
    head: Option<String>,
    path: Option<PathBuf>,
) {
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    let mut request = None;
    state.try_update(|app| {
        request = app.git.model.begin_history_of(root, head, path);
        if request.is_some() {
            app.git.ui.details_scroll = 0.0;
        }
        request.is_some()
    });
    if let Some(request) = request {
        load_history_page(state, application, request);
    }
}

pub fn load_more_history(state: &AppContext, root: PathBuf) {
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    let mut request = None;
    state.try_update(|app| {
        request = app.git.model.begin_history_page(&root);
        // Bookkeeping only: no loading row, animation, or intermediate frame.
        false
    });
    if let Some(request) = request {
        load_history_page(state, application, request);
    }
}

pub(super) fn load_history_page(
    state: &AppContext,
    application: lgui::ApplicationHandle,
    request: HistoryRequest,
) {
    let worker_state = state.clone();
    let failed_request = request.clone();
    let worker = thread::Builder::new()
        .name("loog-git-history".into())
        .spawn(move || {
            let commits = if request.head.is_none() {
                Ok(Vec::new())
            } else {
                crate::infrastructure::git::service()
                    .and_then(|service| {
                        service.backend().history(
                            &request.repository,
                            request.head.as_deref(),
                            request.path.as_deref(),
                            request.skip,
                            HISTORY_PAGE_SIZE + 1,
                        )
                    })
                    .map_err(|error| error.user_message())
            };
            let repository = request.repository.clone();
            application.post(move || {
                let mut loaded = false;
                worker_state.try_update(|app| {
                    let error = commits.as_ref().err().cloned();
                    if !app.git.model.finish_history_page(&request, commits) {
                        return false;
                    }
                    loaded = request.skip == 0;
                    if request.skip > 0
                        && let Some(error) = error
                    {
                        app.report_failure("git", "Git", "Could not load commits", error);
                    }
                    true
                });
                if loaded {
                    crate::app::deeplink::history_loaded(&worker_state, &repository);
                }
            });
        });
    if let Err(error) = worker {
        state.try_update(|app| {
            let message = format!("Could not load commits: {error}");
            let accepted = app
                .git
                .model
                .finish_history_page(&failed_request, Err(message.clone()));
            if accepted && failed_request.skip > 0 {
                app.report_failure("git", "Git", "Could not load commits", message);
            }
            accepted
        });
    }
}

/// Expand commit `oid` in the history, loading the files it changed.
/// Expanding it again collapses it.
pub fn toggle_commit(state: &AppContext, root: PathBuf, oid: String) {
    let application = state.services().and_then(|runtime| runtime.application());
    let toggled = oid.clone();
    let mut expanded = false;
    state.update(|app| {
        app.git.ui.history_stash = None;
        app.git.ui.history_files_scroll = 0.0;
        app.git.ui.history_summary_scroll = 0.0;
        app.git.ui.summary_scrollbar_dragging = false;
        expanded = app.git.model.toggle_commit(toggled);
    });
    let Some(application) = application.filter(|_| expanded) else {
        return;
    };
    // The detail pane shows the files and the details together, so both are
    // read at once and handed over in one update instead of popping in
    // one after the other.
    let need_details = state.get().git.model.commit_detail(&oid).is_none();
    let worker_state = state.clone();
    let _ = thread::Builder::new()
        .name("loog-git-commit-files".into())
        .spawn(move || {
            let (files, details) = thread::scope(|scope| {
                let details = need_details.then(|| {
                    scope.spawn(|| {
                        crate::infrastructure::git::service()
                            .and_then(|service| service.backend().commit_details(&root, &oid))
                            .map_err(|error| error.user_message())
                    })
                });
                let files = crate::infrastructure::git::service()
                    .and_then(|service| service.backend().commit_files(&root, &oid))
                    .map_err(|error| error.user_message());
                let details = details.map(|handle| {
                    handle
                        .join()
                        .unwrap_or_else(|_| Err("Could not read the commit.".into()))
                });
                (files, details)
            });
            application.post(move || {
                worker_state.update(move |app| {
                    if let Some(details) = details {
                        app.git.model.cache_commit_detail(oid.clone(), details);
                    }
                    app.git.model.set_commit_files(&oid, files);
                });
            });
        });
}

/// Open `path`'s diff in commit `oid`.
pub fn open_commit_diff(state: &AppContext, root: PathBuf, oid: String, path: PathBuf) {
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    let worker_state = state.clone();
    let _ = thread::Builder::new()
        .name("loog-git-commit-diff".into())
        .spawn(move || {
            let result = crate::infrastructure::git::service().and_then(|service| {
                let diff = service.backend().commit_full_diff(&root, &oid, &path)?;
                Ok(Arc::new(DiffDocument::commit(root, path, oid, diff)))
            });
            application.post(move || {
                let mut result = Some(result);
                worker_state.update(|app| match result.take().unwrap() {
                    Ok(document) => {
                        app.workspace.open_prepared_diff(document);
                    }
                    Err(error) => {
                        app.report_failure(
                            "git",
                            "Git",
                            "Could not open the diff",
                            error.user_message(),
                        );
                    }
                });
                crate::infrastructure::ui_dispatch::retire(result);
            });
        });
}

/// Open every file of commit `oid` in one tab, scrolled to `focus` if given.
pub fn open_commit_changes(state: &AppContext, root: PathBuf, oid: String, focus: Option<PathBuf>) {
    if let Some(path) = focus {
        crate::app::git_diff::open_commit_file(state, root, oid, path);
        return;
    }
    let mut revealed = false;
    state.update(|app| {
        if let Some(id) = app.workspace.commit_changes_id(&root, &oid)
            && let Some(pane) = app.workspace.pane_of(id)
        {
            app.workspace.activate(pane, id);
            // Invalidate a slower open still in flight.
            app.git.model.cancel_diff_open();
            revealed = true;
        }
    });
    if revealed {
        return;
    }
    let app = state.get();
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    drop(app);
    let loading = crate::features::git::DiffRequest {
        repository_root: root.clone(),
        path: PathBuf::new(),
        target: crate::features::git::DiffTarget::Commit,
    };
    let mut sequence = 0;
    state.update(|app| sequence = app.git.model.begin_diff_open(loading));
    let worker_state = state.clone();
    let spawned = thread::Builder::new()
        .name("loog-git-commit-changes".into())
        .spawn(move || {
            let result = crate::infrastructure::git::service().and_then(|service| {
                let content = service.commit_changes(&root, &oid)?;
                Ok(Arc::new(DiffDocument::commit_changes(root, oid, content)))
            });
            application.post(move || {
                let mut result = Some(result);
                worker_state.update(|app| {
                    if !app.git.model.finish_diff_open(sequence) {
                        return;
                    }
                    match result.take().unwrap() {
                        Ok(document) => {
                            app.workspace.open_prepared_commit_changes(document);
                        }
                        Err(error) => {
                            app.report_failure(
                                "git",
                                "Git",
                                "Could not open the commit",
                                error.user_message(),
                            );
                        }
                    }
                });
                crate::infrastructure::ui_dispatch::retire(result);
            });
        })
        .is_ok();
    if !spawned {
        state.update(|app| {
            app.git.model.abandon_diff_open();
            app.show_error("Could not start Git diff worker.");
        });
    }
}

/// How long the pointer rests on a history commit before its card shows.
pub(super) const COMMIT_CARD_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// Show commit `oid`'s hover card beside `anchor`, its row on screen, once
/// the pointer has rested there.
pub fn hover_commit(state: &AppContext, root: PathBuf, oid: String, anchor: lgui::prelude::UiRect) {
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    let hovered = crate::ui::git::panel::GitHover::Commit(oid.clone());
    // Each new hover starts its own wait: a timer left over from an earlier hover of the same
    // commit must not show the card early.
    let sequence = state.get().git.ui.hover_sequence;
    let worker_state = state.clone();
    let _ = thread::Builder::new()
        .name("loog-git-commit-card".into())
        .spawn(move || {
            thread::sleep(COMMIT_CARD_DELAY);
            let app = worker_state.get();
            if app.git.ui.hover_sequence != sequence || app.git.ui.hover.as_ref() != Some(&hovered)
            {
                return;
            }
            let cached = app.git.model.commit_detail(&oid).cloned();
            drop(app);
            let details = cached.unwrap_or_else(|| {
                crate::infrastructure::git::service()
                    .and_then(|service| service.backend().commit_details(&root, &oid))
                    .map_err(|error| error.user_message())
            });
            application.post(move || {
                worker_state.update(move |app| {
                    app.git
                        .model
                        .cache_commit_detail(oid.clone(), details.clone());
                    if app.git.ui.hover_sequence == sequence
                        && app.git.ui.hover.as_ref() == Some(&hovered)
                    {
                        app.git.ui.commit_card = Some(crate::ui::git::panel::CommitCard {
                            oid,
                            anchor,
                            details,
                        });
                    }
                });
            });
        });
}

/// Load tag metadata after the same dwell delay used by history commits.
pub fn hover_tag(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    root: PathBuf,
    name: String,
    anchor: lgui::prelude::UiRect,
) {
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    let snapshot = store.get();
    let Some(tag) = snapshot
        .active()
        .filter(|repository| repository.worktree_root == root)
        .and_then(|repository| repository.tags.iter().find(|tag| tag.name == name))
        .cloned()
    else {
        return;
    };
    let sequence = state.get().git.ui.hover_sequence;
    let worker_state = state.clone();
    let store = store.clone();
    let _ = thread::Builder::new()
        .name("loog-git-tag-card".into())
        .spawn(move || {
            thread::sleep(COMMIT_CARD_DELAY);
            if !tag_hover_current(&worker_state.get(), &store.get(), &root, &tag, sequence) {
                return;
            }
            let details = crate::infrastructure::git::service()
                .and_then(|service| service.backend().tag_details(&root, &name))
                .map_err(|error| error.user_message());
            application.post(move || {
                worker_state.try_update(|app| {
                    if !tag_hover_current(app, &store.get(), &root, &tag, sequence) {
                        return false;
                    }
                    app.git.ui.tag_card = Some(crate::ui::git::panel::TagCard {
                        repository: root,
                        tag,
                        anchor,
                        details,
                    });
                    true
                });
            });
        });
}

pub(super) fn tag_hover_current(
    app: &AppState,
    store: &GitStoreSnapshot,
    root: &Path,
    tag: &crate::features::git::TagInfo,
    sequence: u64,
) -> bool {
    app.git.ui.hover_sequence == sequence
        && app.git.ui.hover.as_ref()
            == Some(&crate::ui::git::panel::GitHover::Tag(tag.name.clone()))
        && !app
            .git
            .ui
            .collapsed_sections
            .contains(&crate::ui::git::panel::TAGS)
        && app.git.ui.menu.is_none()
        && app.git.ui.confirm.is_none()
        && store.active().is_some_and(|repository| {
            repository.worktree_root == root && repository.tags.contains(tag)
        })
}
