//! Opening diffs and change sets in tabs.

use super::*;

pub fn open_diff(state: &AppContext, request: crate::features::git::DiffRequest, untracked: bool) {
    open_diff_to(state, request, untracked, None);
}

pub(crate) fn open_diff_at(
    state: &AppContext,
    request: crate::features::git::DiffRequest,
    untracked: bool,
    drop: TabDrop,
) -> bool {
    open_diff_to(state, request, untracked, Some(drop))
}

pub fn open_changes(
    state: &AppContext,
    file: crate::features::git::DiffRequest,
    untracked: bool,
    snapshot: GitStoreSnapshot,
) {
    super::super::git_diff::open_changes(state, file, untracked, snapshot);
}

pub(super) fn open_diff_to(
    state: &AppContext,
    request: crate::features::git::DiffRequest,
    untracked: bool,
    drop: Option<TabDrop>,
) -> bool {
    let app = state.get();
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return false;
    };
    let roots = super::super::git_poll::scan_roots(&app);
    let active_view = (app.workspace.active_pane(), app.workspace.active());
    let destination_view = drop.map(|drop| {
        let pane = match drop {
            TabDrop::Insert { pane, .. } | TabDrop::Pane { pane, .. } => pane,
        };
        (pane, app.workspace.pane(pane).map(|pane| pane.active()))
    });
    let mut sequence = 0;
    state.update(|app| sequence = app.git.model.begin_diff_open(request.clone()));
    let worker_state = state.clone();
    let spawned = thread::Builder::new()
        .name("loog-git-open-diff".into())
        .spawn(move || {
            let result = crate::infrastructure::git::service().and_then(|service| {
                if request.target == crate::features::git::DiffTarget::Changes {
                    let content = service.refresh_diff(&request, &GitStoreSnapshot::default())?;
                    return Ok(Arc::new(DiffDocument::from_content(request, content)));
                }
                let diff = service.backend().parsed_full_diff(
                    &request.repository_root,
                    request.target,
                    std::slice::from_ref(&request.path),
                )?;
                let document = if diff.files.is_empty()
                    && untracked
                    && request.target != crate::features::git::DiffTarget::HeadToIndex
                {
                    let content = crate::infrastructure::git::service::read_untracked(
                        &request.repository_root.join(&request.path),
                    )?;
                    DiffDocument::from_content(request, content)
                } else {
                    crate::features::git::diff_document::DiffDocument::from_unified(
                        request.repository_root,
                        request.path,
                        request.target,
                        diff,
                    )
                };
                Ok(Arc::new(document))
            });
            application.post(move || {
                let mut result = Some(result);
                worker_state.update(|app| {
                    if !app.git.model.finish_diff_open(sequence) {
                        return;
                    }
                    if super::super::git_poll::scan_roots(app) != roots
                        || (app.workspace.active_pane(), app.workspace.active()) != active_view
                        || destination_view.is_some_and(|(pane, active)| {
                            active.is_none()
                                || app.workspace.pane(pane).map(|pane| pane.active()) != active
                        })
                    {
                        return;
                    }
                    match result.take().unwrap() {
                        Ok(document) => {
                            if let Some(drop) = drop {
                                apply_diff_drop(app, document, drop);
                            } else if document.sections.is_some() {
                                app.workspace.open_prepared_diff(document);
                            } else {
                                app.workspace.open_prepared_file_changes(document);
                            }
                        }
                        Err(error) => {
                            app.report_failure(
                                "git",
                                "Git",
                                "Could not open the diff",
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
    spawned
}

/// Apply a successful read before making any layout changes. A closed
/// destination cancels the drop; no empty split is left on a failed read.
pub(super) fn apply_diff_drop(
    app: &mut AppState,
    document: Arc<DiffDocument>,
    drop: TabDrop,
) -> bool {
    let (pane, index, split) = match drop {
        TabDrop::Insert { pane, index } => (pane, Some(index), None),
        TabDrop::Pane { pane, split } => (pane, None, split),
    };
    if app.workspace.pane(pane).is_none() {
        return false;
    }
    let pane = if let Some(direction) = split {
        let Some(new) = app.workspace.split_empty(pane, direction) else {
            return false;
        };
        new
    } else {
        pane
    };
    let Some(id) = app.workspace.open_prepared_diff_in(pane, document) else {
        return false;
    };
    if let Some(index) = index
        && let Some(position) = app
            .workspace
            .pane(pane)
            .and_then(|pane| pane.items().iter().position(|item| *item == id))
    {
        let target = if position < index { index - 1 } else { index };
        app.workspace.move_tab(pane, id, target);
    }
    app.chrome.toast = None;
    true
}

/// The active repository's change sections: conflicts, staged, unstaged and
/// untracked, as the Source Control drawer lists them.
pub(super) fn sections(
    store: &State<GitStoreSnapshot>,
    repository: &RepositorySnapshot,
) -> [Vec<PathBuf>; 4] {
    store
        .get()
        .presentation
        .repositories
        .get(&repository.id)
        .map(|prepared| prepared.sections.clone())
        .unwrap_or_default()
}

/// Whether any of `paths` (relative to `root`) has unsaved editor changes.
pub(super) fn unsaved(state: &AppContext, root: &Path, paths: &[PathBuf]) -> bool {
    let dirty = state.get().workspace.dirty_git_paths();
    paths
        .iter()
        .any(|path| dirty.iter().any(|dirty| dirty == &root.join(path)))
}

pub(super) fn count_label(paths: &[PathBuf], one: &str) -> String {
    match paths {
        [path] => format!("{one} {}…", file_name(path)),
        _ => format!("{one} {} files…", paths.len()),
    }
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
