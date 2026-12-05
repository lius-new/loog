//! Composes Source Control projections, frame inputs and cross-feature commands.
use crate::app::context::AppContext;
use crate::app::state::{FileDragSource, FileDragState};
use crate::features::git::actions::StashMode;
use crate::features::git::{DiffRequest, GitStoreSnapshot};
use crate::features::keymap::action::Action;
use crate::ui::components::state_access::StateAccess;
use crate::ui::git::commands::{Binding, Command, Frame};
use lgui::prelude::State;

pub(crate) fn binding(state: &AppContext, store: &State<GitStoreSnapshot>) -> Binding {
    let reader = state.clone();
    let dispatch_state = state.clone();
    let store = store.clone();
    Binding::new(
        StateAccess::project(state.model(), |app| &app.git, |app| &mut app.git),
        move || {
            let app = reader.get();
            Frame {
                resizing: app.source_control.resizing,
                resizable: app.layout.application_layout.is_none(),
                terminal_focused: app.terminal.ui.terminal_focused,
                active_diff: app.workspace.active_diff().map(|d| DiffRequest {
                    repository_root: d.repository_root.clone(),
                    path: d.path.clone(),
                    target: d.target,
                }),
                active_diff_focus: app.workspace.active_diff_focus().cloned(),
                active_file: app.workspace.active_git_path(),
                commit_changes: commit_changes_shown(&app),
            }
        },
        move |command| run(&dispatch_state, &store, command),
    )
}

/// The commit whose changes the left panel lists, if any: the one in the
/// diff tab on screen. The repository's own changes win whenever a diff of
/// them is on screen too, and with several commits on screen the focused
/// pane's is listed.
fn commit_changes_shown(
    app: &crate::app::state::AppState,
) -> Option<crate::ui::git::commands::CommitChangesView> {
    use crate::features::git::{ChangeKind, DiffTarget};
    let shown = app
        .workspace
        .pane_ids()
        .into_iter()
        .filter_map(|pane| Some((pane, app.workspace.diff(pane)?)))
        .collect::<Vec<_>>();
    if shown
        .iter()
        .any(|(_, diff)| diff.target != DiffTarget::Commit)
    {
        return None;
    }
    let active = app.workspace.active_pane();
    let (pane, diff) = shown
        .iter()
        .find(|(pane, _)| *pane == active)
        .or(shown.first())?;
    let revision = diff.revision.clone()?;
    // How a file's diff reads: only added lines make it new, only removed ones
    // make it deleted.
    let kind = |document: &crate::features::git::diff_document::DiffDocument| match (
        document.additions(),
        document.deletions(),
    ) {
        (added, 0) if added > 0 => ChangeKind::Added,
        (0, removed) if removed > 0 => ChangeKind::Deleted,
        _ => ChangeKind::Modified,
    };
    let files = match &diff.sections {
        Some(sections) => sections
            .iter()
            .map(|section| (section.document.path.clone(), kind(&section.document)))
            .collect(),
        None => vec![(diff.path.clone(), kind(diff))],
    };
    Some(crate::ui::git::commands::CommitChangesView {
        pane: *pane,
        root: diff.repository_root.clone(),
        revision,
        files,
    })
}

pub(crate) fn run(state: &AppContext, store: &State<GitStoreSnapshot>, command: Command) -> bool {
    let command = match run_history(state, store, command) {
        Ok(handled) => return handled,
        Err(command) => command,
    };
    let command = match run_tags(state, store, command) {
        Ok(handled) => return handled,
        Err(command) => command,
    };
    let command = match run_changes(state, store, command) {
        Ok(handled) => return handled,
        Err(command) => command,
    };
    let command = match run_branches(state, store, command) {
        Ok(handled) => return handled,
        Err(command) => command,
    };
    let command = match run_panel(state, store, command) {
        Ok(handled) => return handled,
        Err(command) => command,
    };
    // Add a new command to exactly one of the groups above.
    let _ = command;
    unreachable!("every git command belongs to a group")
}

/// Peek and commit history commands.
fn run_history(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    command: Command,
) -> Result<bool, Command> {
    Ok(match command {
        Command::ClosePeek => {
            state.update(|app| app.editor.editor_hunk_peek = None);
            true
        }
        Command::NavigatePeek {
            pane,
            path,
            root,
            relative,
            line,
            y,
        } => {
            state.update(|app| {
                let (x, _) = app.workspace.scroll(pane);
                app.workspace.set_scroll(pane, x, y);
            });
            super::git_peek::open_at(state, pane, path, root, relative, line);
            true
        }
        Command::RequestDiscardBlock { root, path, block } => {
            super::git::request_discard_block(state, root, path, block);
            true
        }
        Command::OpenCommitDiff { root, oid, path } => {
            super::git::open_commit_diff(state, root, oid, path);
            true
        }
        Command::HoverCommit { root, oid, anchor } => {
            super::git::hover_commit(state, root, oid, anchor);
            true
        }
        Command::HoverTag { root, name, anchor } => {
            super::git::hover_tag(state, store, root, name, anchor);
            true
        }
        Command::LoadMoreHistory { root } => {
            if store.get().active().is_some_and(|repository| {
                repository.worktree_root == root
                    && state.get().git.model.history().is_some_and(|history| {
                        crate::app::git_poll::history_key(&state.get(), &store.get())
                            .is_some_and(|(_, head)| history.head == head)
                    })
            }) {
                super::git::load_more_history(state, root);
            }
            true
        }
        Command::SelectHistoryStash { root, oid } => {
            select_history_stash(state, root, oid);
            true
        }
        Command::SelectHistoryBranch { root, name } => {
            state.update(|app| {
                app.git.ui.history_stash = None;
                app.git.ui.history_scope = name.map(|name| (root, name));
                app.git.ui.details_scroll = 0.0;
            });
            true
        }
        Command::ToggleCommit { root, oid } => {
            super::git::toggle_commit(state, root, oid);
            true
        }
        Command::OpenCommitChanges { root, oid, focus } => {
            super::git::open_commit_changes(state, root, oid, focus);
            true
        }
        Command::FocusCommitFile { pane, root, path } => {
            state.update(|app| {
                app.workspace.activate_pane(pane);
                let request = DiffRequest {
                    repository_root: root,
                    path,
                    target: crate::features::git::DiffTarget::Commit,
                };
                let split = app.git.ui.split_diff;
                app.workspace.focus_diff_section(&request, split);
            });
            true
        }
        Command::RevertCommit { root, oid } => super::git::revert_commit(state, store, &root, oid),
        Command::CopyCommitLink { root, oid } => {
            super::deeplink::copy_commit_link(state, &root, &oid);
            true
        }
        other => return Err(other),
    })
}

/// Shows a stash's commit in the history details, then marks it selected.
fn select_history_stash(state: &AppContext, root: std::path::PathBuf, oid: String) {
    let shown = state
        .get()
        .git
        .model
        .history_commit()
        .is_some_and(|commit| commit.oid == oid);
    if !shown {
        super::git::toggle_commit(state, root, oid.clone());
    }
    state.update(|app| app.git.ui.history_stash = Some(oid));
}

/// Tag commands.
fn run_tags(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    command: Command,
) -> Result<bool, Command> {
    Ok(match command {
        Command::RequestCreateTag {
            root,
            branch,
            target,
        } => super::git::request_create_tag(state, store, &root, branch, target),
        Command::CreateTag { root, name, target } => {
            super::git::create_tag(state, store, &root, name, target)
        }
        Command::RequestDeleteTag { root, name } => {
            super::git::request_delete_tag(state, store, &root, name)
        }
        Command::DeleteTag { root, name } => super::git::delete_tag(state, store, &root, name),
        Command::RequestPushTag { root, name, pos } => {
            super::git::request_push_tag(state, store, &root, name, pos)
        }
        Command::PushTag { root, name, remote } => {
            super::git::push_tag(state, store, &root, name, remote)
        }
        other => return Err(other),
    })
}

/// Staging, discarding, committing and opening changes.
fn run_changes(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    command: Command,
) -> Result<bool, Command> {
    Ok(match command {
        Command::Commit => super::git::commit(state, store),
        Command::CommitAndPush => super::git::commit_and_push(state, store),
        Command::StagePaths { paths } => super::git::stage_paths(state, store, paths),
        Command::StageConflicted { paths } => {
            super::git::stage_conflicted(state, store, paths, true)
        }
        Command::UnstagePaths { paths } => super::git::unstage_paths(state, store, paths),
        Command::RequestDiscard { tracked, untracked } => {
            super::git::request_discard(state, store, tracked, untracked)
        }
        Command::ResolveConflict { path, side } => {
            super::git::resolve_conflict(state, store, path, side)
        }
        Command::DiscardPaths {
            root,
            tracked,
            untracked,
        } => super::git::discard_paths(state, store, &root, tracked, untracked),
        Command::ApplyBlock {
            root,
            path,
            target,
            block,
            action,
        } => super::git::apply_block(state, store, &root, path, target, block, action),
        Command::OpenDiff { request, untracked } => {
            super::git::open_diff(state, request, untracked);
            true
        }
        Command::UndoLastCommit => super::git::undo_last_commit(state, store),
        Command::StashAll => super::git::stash_all(state, store),
        Command::PressChange {
            request,
            untracked,
            point,
            section,
            order,
        } => {
            state.update(|app| {
                app.git.ui.menu = None;
                let ctrl = app.editor.modifiers.ctrl() || app.editor.modifiers.meta();
                let shift = app.editor.modifiers.shift();
                let key = (section, request.path.clone());
                let ui = &mut app.git.ui;
                if ctrl || shift {
                    // Multi-select only changes the selection: no diff opens
                    // and no drag starts.
                    let range = shift
                        .then(|| {
                            let anchor = ui.selection_anchor.as_ref().filter(|a| a.0 == section)?;
                            let from = order.iter().position(|p| *p == anchor.1)?;
                            let to = order.iter().position(|p| *p == request.path)?;
                            Some(from.min(to)..=from.max(to))
                        })
                        .flatten();
                    match range {
                        Some(range) => {
                            if !ctrl {
                                ui.selection.clear();
                            }
                            ui.selection
                                .extend(order[range].iter().map(|p| (section, p.clone())));
                        }
                        None if shift => {
                            ui.selection.insert(key.clone());
                            ui.selection_anchor = Some(key);
                        }
                        None => {
                            if !ui.selection.remove(&key) {
                                ui.selection.insert(key.clone());
                            }
                            ui.selection_anchor = Some(key);
                        }
                    }
                    return;
                }
                ui.selection.clear();
                ui.selection_anchor = Some(key);
                app.editor.tabs.file_drag = Some(FileDragState {
                    path: request.repository_root.join(&request.path),
                    source: FileDragSource::Changes { request, untracked },
                    origin: point,
                    point,
                    active: false,
                    drop: None,
                });
            });
            true
        }
        other => return Err(other),
    })
}

/// Worktrees, branches, stashes, operations and sync.
fn run_branches(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    command: Command,
) -> Result<bool, Command> {
    Ok(match command {
        Command::OpenWorktree { path } => super::git::open_worktree(state, store, path),
        Command::AddWorktreeFolder { path } => {
            super::git::add_worktree_folder(state, path);
            true
        }
        Command::RequestRemoveWorktree {
            repository,
            path,
            force,
        } => {
            super::git::request_remove_worktree(state, repository, path, force);
            true
        }
        Command::LoadBranches {
            repository,
            sequence,
        } => {
            super::git::load_branches(state, repository, sequence);
            true
        }
        Command::Checkout {
            root,
            checkout,
            mode,
        } => super::git::checkout(state, store, &root, checkout, mode),
        Command::FetchBranches => super::git::fetch_branches(state, store),
        Command::RequestCreateWorktree {
            repository,
            checkout,
        } => {
            super::git::request_create_worktree(state, repository, checkout);
            true
        }
        Command::CreateWorktree {
            root,
            path,
            checkout,
        } => super::git::create_worktree(state, store, &root, path, checkout),
        Command::RemoveWorktree { root, path, force } => {
            super::git::remove_worktree(state, store, &root, path, force)
        }
        Command::ChooseWorktreeLocation => {
            super::git::choose_worktree_location(state);
            true
        }
        Command::ApplyStash { oid, pop } => super::git::apply_stash(state, store, oid, pop),
        Command::RequestDropStash { oid } => super::git::request_drop_stash(state, store, oid),
        Command::DropStash { root, oid } => super::git::drop_stash(state, store, &root, oid),
        Command::RequestAbort => super::git::request_abort(state, store),
        Command::ContinueOperation => super::git::continue_operation(state, store),
        Command::AbortOperation { root, operation } => {
            super::git::abort_operation(state, store, &root, operation)
        }
        Command::SelectRepository { root } => {
            super::git::select_repository(state, store, root);
            true
        }
        Command::Sync => super::git::sync(state, store),
        Command::Pull => super::git::pull(state, store),
        Command::Push => super::git::push(state, store),
        Command::CloneRepository => super::git_clone::clone_repository(state),
        other => return Err(other),
    })
}

/// The drawer's width and visibility, and file commands.
fn run_panel(
    state: &AppContext,
    _store: &State<GitStoreSnapshot>,
    command: Command,
) -> Result<bool, Command> {
    Ok(match command {
        Command::ResizeStart => {
            state.update(|app| app.source_control.resizing = true);
            true
        }
        Command::Resize { width } => {
            state.update(|app| {
                if app.source_control.resizing {
                    app.source_control.width = width.clamp(
                        crate::ui::theme::SIDEBAR_MIN_W,
                        crate::ui::theme::SIDEBAR_MAX_W,
                    )
                }
            });
            true
        }
        Command::ResizeEnd => {
            state.update(|app| app.source_control.resizing = false);
            true
        }
        Command::ShowSourceControl => {
            state.update(|app| app.source_control.visible = true);
            true
        }
        Command::OpenFile { path } => {
            // A file of an environment opens by its provider.
            if let Some((environment, provider)) = crate::features::git::location::resolve(&path) {
                return Ok(
                    loog_workspace_api::ResourceRef::provided(environment, provider)
                        .is_ok_and(|resource| super::environment_git::open_file(state, resource)),
                );
            }
            let mut focus = false;
            state.update(|app| {
                focus = super::explorer::open_tree_file(
                    app,
                    path,
                    2,
                    state.services().and_then(|r| r.file_loader()).as_ref(),
                )
            });
            focus
        }
        Command::CopyPath {
            path,
            relative,
            clipboard,
        } => {
            if crate::features::git::location::decode(&path).is_some() {
                match super::environment_git::copy_text(state, &path, relative) {
                    Some(text) => match clipboard.write_text(&text) {
                        Ok(()) => state.update(|app| app.show_success("Copied path.")),
                        Err(error) => {
                            state.update(move |app| app.show_error(format!("Clipboard: {error}")))
                        }
                    },
                    None => state.update(|app| app.show_toast("Path is outside the workspace.")),
                }
                return Ok(true);
            }
            super::explorer::copy_path(state, clipboard.as_ref(), &path, relative);
            true
        }
        Command::Reveal { path } => {
            if crate::features::git::location::decode(&path).is_some() {
                state.update(|app| app.show_toast("Reveal is only available for local files."));
                return Ok(true);
            }
            super::explorer::reveal_item(
                state,
                &crate::features::explorer::ExplorerContextTarget {
                    path,
                    kind: crate::features::explorer::ExplorerTargetKind::File,
                },
            );
            true
        }
        other => return Err(other),
    })
}
pub(crate) fn perform_confirm(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    action: Action,
) -> bool {
    match action {
        Action::DialogConfirm => crate::ui::git::confirm::resolve(&binding(state, store), true),
        Action::DialogCancel => crate::ui::git::confirm::resolve(&binding(state, store), false),
        _ => return false,
    }
    true
}
pub(crate) fn perform_stash_switch(
    state: &AppContext,
    store: &State<GitStoreSnapshot>,
    action: Action,
) -> bool {
    let mode = match action {
        Action::DialogConfirm => Some(StashMode::Keep),
        Action::DialogSecondary => Some(StashMode::Carry),
        Action::DialogCancel => None,
        _ => return false,
    };
    crate::ui::git::stash_switch::resolve(&binding(state, store), mode);
    true
}
pub(crate) fn perform_clone(state: &AppContext, action: Action) -> bool {
    match action {
        Action::DialogConfirm => {
            super::git_clone::clone_repository(state);
        }
        Action::DialogCancel => state.update(|app| {
            if !app.git.model.cloning() {
                app.git.ui.clone_visible = false;
                app.git.ui.clone_input_focused = false;
                app.git.ui.clone_error = None;
            }
        }),
        _ => return false,
    }
    true
}

pub(crate) fn confirm_branch(state: &AppContext, store: &State<GitStoreSnapshot>) -> bool {
    crate::ui::git::branch_picker::confirm(&binding(state, store), &store.clone().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::AppState;
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::prelude::{UiRect, panel};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_left_panel_follows_the_commit_diff_only_while_it_is_the_tab_on_screen() {
        use crate::features::git::diff::parse_unified;
        use crate::features::git::diff_document::DiffDocument;
        use crate::features::git::{ChangeDiff, ChangeGroup, ChangeKind, DiffContent, DiffTarget};

        let mut app = AppState::new();
        assert!(commit_changes_shown(&app).is_none());
        let root = std::path::PathBuf::from("repo");
        let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n one\n-two\n+three\n";
        app.workspace.open_diff(DiffDocument::commit_changes(
            root.clone(),
            "abc1234def".into(),
            DiffContent::Changes(vec![ChangeDiff {
                path: "a.txt".into(),
                target: DiffTarget::Commit,
                group: ChangeGroup::Commit,
                content: Ok(DiffContent::Unified(parse_unified(patch).unwrap())),
            }]),
        ));
        // The commit's tab is on screen: its files are listed.
        let shown = commit_changes_shown(&app).expect("the commit tab is showing");
        assert_eq!(shown.revision, "abc1234def");
        assert_eq!(
            shown.files,
            [(std::path::PathBuf::from("a.txt"), ChangeKind::Modified)]
        );
        // A diff of the repository's own changes takes the tab, so the panel goes back.
        app.workspace.open_diff(DiffDocument::added(
            root.clone(),
            "b.txt".into(),
            DiffTarget::HeadToWorktree,
            "x\n",
        ));
        assert!(commit_changes_shown(&app).is_none());
        // Focusing the commit's tab again brings its list back.
        let id = app
            .workspace
            .commit_changes_id(&root, "abc1234def")
            .expect("the commit tab is open");
        let pane = app.workspace.pane_of(id).unwrap();
        app.workspace.activate(pane, id);
        assert!(commit_changes_shown(&app).is_some());
    }

    fn live() -> (AppContext, State<GitStoreSnapshot>, UiSession) {
        let exposed = Arc::new(Mutex::new(None));
        let output = exposed.clone();
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.workspace
                    .open_path("keep.rs".into(), "unsaved 中文".into());
                app
            }));
            let store = cx.state(GitStoreSnapshot::default());
            *output.lock().unwrap() = Some((state, store));
            panel(UiRect::new(0.0, 0.0, 10.0, 10.0), Default::default())
        });
        let mut session = UiSession::new();
        session.render_view(&view, UiRect::new(0.0, 0.0, 10.0, 10.0), UiScale::ONE);
        let (state, store) = exposed.lock().unwrap().take().unwrap();
        (state, store, session)
    }
    #[test]
    fn the_commit_shortcut_does_not_commit_while_an_operation_has_conflicts() {
        use crate::features::git::{
            ChangeKind, ConflictKind, FileState, RepositoryId, RepositorySnapshot, RepositoryState,
        };
        let (state, store, _session) = live();
        let id = RepositoryId(1);
        let repository = RepositorySnapshot {
            id,
            worktree_root: "repo".into(),
            git_dir: "repo/.git".into(),
            common_dir: "repo/.git".into(),
            head: crate::features::git::HeadState::Branch("main".into()),
            upstream: None,
            ahead: 0,
            behind: 0,
            files: Arc::new(
                [(
                    "a.txt".into(),
                    FileState {
                        worktree: ChangeKind::Unmerged,
                        conflict: Some(ConflictKind::BothModified),
                        ..Default::default()
                    },
                )]
                .into(),
            ),
            ignored: Default::default(),
            repository_state: RepositoryState::RebaseInProgress,
            operation_step: Some((1, 1)),
            head_oid: None,
            stashes: Default::default(),
            tags: Default::default(),
            worktrees: Default::default(),
            features: Default::default(),
            generation: 0,
        };
        store.update(|snapshot| {
            Arc::make_mut(&mut snapshot.repositories).insert(id, repository);
            snapshot.active_repository = Some(id);
        });
        assert!(!crate::app::git::commit(&state, &store));
        // It says why, instead of asking for a commit message.
        let toast = state.get().chrome.toast.map(|toast| toast.message);
        assert_eq!(
            toast.as_deref(),
            Some("Resolve and stage the conflicted files first.")
        );
    }

    #[test]
    fn projected_form_edits_preserve_workspace_chrome_and_snapshot() {
        let (state, store, _session) = live();
        let view = binding(&state, &store);
        let width = state.get().source_control.width;
        view.update(|git| git.ui.commit_input.set_text("提交 🙂"));
        assert_eq!(state.get().git.ui.commit_input.text(), "提交 🙂");
        assert_eq!(
            state.get().workspace.active_editor().unwrap().text(),
            "unsaved 中文"
        );
        assert_eq!(state.get().source_control.width, width);
        assert_eq!(store.get().generation, 0);
    }
    #[test]
    fn change_press_arms_the_editor_drag_with_its_comparison_identity() {
        let (state, store, _session) = live();
        let request = DiffRequest {
            repository_root: "repo".into(),
            path: "f.rs".into(),
            target: crate::features::git::DiffTarget::HeadToIndex,
        };
        binding(&state, &store).dispatch(Command::PressChange {
            request: request.clone(),
            untracked: false,
            point: (13.0, 29.0),
            section: 0,
            order: Default::default(),
        });
        let app = state.get();
        let drag = app.editor.tabs.file_drag.as_ref().unwrap();
        assert_eq!(drag.path, std::path::Path::new("repo/f.rs"));
        assert_eq!(drag.origin, (13.0, 29.0));
        assert!(!drag.active);
        assert!(
            matches!(&drag.source,FileDragSource::Changes{request:actual,untracked:false} if *actual==request)
        );
        assert_eq!(
            app.workspace.active_editor().unwrap().text(),
            "unsaved 中文"
        );
    }
    #[test]
    fn drawer_resize_requires_a_drag_and_clamps_the_width() {
        let (state, store, _session) = live();
        let view = binding(&state, &store);
        let original = state.get().source_control.width;
        view.dispatch(Command::Resize { width: 100_000.0 });
        assert_eq!(state.get().source_control.width, original);
        view.dispatch(Command::ResizeStart);
        view.dispatch(Command::Resize { width: 100_000.0 });
        assert_eq!(
            state.get().source_control.width,
            crate::ui::theme::SIDEBAR_MAX_W
        );
        view.dispatch(Command::ResizeEnd);
        view.dispatch(Command::Resize { width: 0.0 });
        assert_eq!(
            state.get().source_control.width,
            crate::ui::theme::SIDEBAR_MAX_W
        );
        assert!(!state.get().source_control.resizing);
    }
}
