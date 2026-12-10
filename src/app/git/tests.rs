use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::features::git::{RepositoryFeatures, RepositoryId, RepositoryState, UpstreamState};

fn dropped_diff(path: &str) -> Arc<DiffDocument> {
    Arc::new(DiffDocument::added(
        "repo".into(),
        path.into(),
        crate::features::git::DiffTarget::IndexToWorktree,
        "added\n",
    ))
}

#[test]
fn diff_drop_moves_the_unique_view_in_each_split_direction() {
    use crate::domain::pane_layout::Direction;
    for direction in [
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ] {
        let mut app = AppState::new();
        let keep = app
            .workspace
            .test_open_view("keep.txt".into(), String::new());
        let original = app.workspace.open_prepared_diff(dropped_diff("a.txt"));
        let pane = app.workspace.active_pane();
        assert!(apply_diff_drop(
            &mut app,
            dropped_diff("a.txt"),
            TabDrop::Pane {
                pane,
                split: Some(direction),
            }
        ));
        assert_eq!(app.workspace.pane_ids().len(), 2);
        assert_eq!(app.workspace.pane(pane).unwrap().items(), &[keep]);
        assert_ne!(app.workspace.active_pane(), pane);
        assert_eq!(app.workspace.active(), Some(original));
        assert_eq!(
            app.workspace
                .diff(app.workspace.active_pane())
                .unwrap()
                .path,
            Path::new("a.txt")
        );
        assert_eq!(app.workspace.git_poll_target().diffs.len(), 1);
    }
}

#[test]
fn diff_drop_inserts_and_reuses_the_unique_matching_view() {
    use crate::domain::pane_layout::Direction;
    let mut app = AppState::new();
    let keep = app
        .workspace
        .test_open_view("keep.txt".into(), String::new());
    let original = app.workspace.open_prepared_diff(dropped_diff("a.txt"));
    let source = app.workspace.active_pane();
    let target = app.workspace.split_empty(source, Direction::Right).unwrap();
    app.workspace.activate_pane(target);
    let first = app
        .workspace
        .test_open_view("first.txt".into(), String::new());
    let second = app
        .workspace
        .test_open_view("second.txt".into(), String::new());
    assert!(apply_diff_drop(
        &mut app,
        dropped_diff("a.txt"),
        TabDrop::Insert {
            pane: target,
            index: 1,
        }
    ));
    let diff = app.workspace.active().unwrap();
    assert_eq!(diff, original);
    assert_eq!(
        app.workspace.pane(target).unwrap().items(),
        &[first, diff, second]
    );
    assert_eq!(app.workspace.pane(source).unwrap().items(), &[keep]);
    assert!(apply_diff_drop(
        &mut app,
        dropped_diff("a.txt"),
        TabDrop::Pane {
            pane: target,
            split: None,
        }
    ));
    assert_eq!(app.workspace.active(), Some(diff));
    assert_eq!(app.workspace.pane(target).unwrap().items().len(), 3);
    assert!(apply_diff_drop(
        &mut app,
        dropped_diff("a.txt"),
        TabDrop::Insert {
            pane: target,
            index: 3,
        }
    ));
    assert_eq!(
        app.workspace.pane(target).unwrap().items(),
        &[first, second, diff]
    );
}

#[test]
fn diff_drop_to_a_closed_pane_leaves_the_current_layout_intact() {
    use crate::domain::pane_layout::Direction;
    let mut app = AppState::new();
    let current = app
        .workspace
        .test_open_view("current.txt".into(), "keep".into());
    let source = app.workspace.active_pane();
    let target = app.workspace.split_empty(source, Direction::Right).unwrap();
    app.workspace.close_pane(target);
    assert!(!apply_diff_drop(
        &mut app,
        dropped_diff("a.txt"),
        TabDrop::Pane {
            pane: target,
            split: Some(Direction::Down),
        }
    ));
    assert_eq!(app.workspace.pane_ids(), vec![source]);
    assert_eq!(app.workspace.active(), Some(current));
}

#[test]
fn diff_drop_async_reads_preserve_comparison_and_ignore_failed_or_stale_destinations() {
    use crate::domain::pane_layout::Direction;
    use crate::features::git::diff_document::DiffRowKind;
    use crate::features::git::{DiffRequest, DiffTarget};
    use lgui::application::{AppView, ApplicationHandle};
    use lgui::core::UiScale;
    use lgui::prelude::{UiRect, VisualStyle, panel};
    use lgui::session::UiSession;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    let (root, backend) = crate::infrastructure::git::backend::tests::required_repository();
    std::fs::write(root.join("file.txt"), "base\n").unwrap();
    backend.stage(&root, &["file.txt".into()]).unwrap();
    backend.commit(&root, "base", false, false).unwrap();
    std::fs::write(root.join("file.txt"), "staged\n").unwrap();
    backend.stage(&root, &["file.txt".into()]).unwrap();
    std::fs::write(root.join("file.txt"), "working\n").unwrap();
    std::fs::write(root.join("new.txt"), "untracked\n").unwrap();

    for scenario in [
        "staged",
        "working",
        "untracked",
        "failed",
        "closed",
        "navigated",
    ] {
        let tasks = Arc::new(Mutex::new(Vec::new()));
        let queue = tasks.clone();
        let application =
            ApplicationHandle::new(move |task| queue.lock().unwrap().push(task), || {});
        let runtime = Arc::new(crate::app::runtime::AppRuntime::default());
        runtime.set_application(application);
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let roots = vec![root.clone()];
        let viewport = UiRect::new(0.0, 0.0, 600.0, 400.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.explorer.model.restore(roots.clone(), Vec::new());
                app.workspace
                    .test_open_view("current.txt".into(), "keep".into());
                app
            }))
            .with_runtime(&runtime);
            *output.lock().unwrap() = Some(state);
            panel(viewport, VisualStyle::default())
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        let mut target = state.get().workspace.active_pane();
        if scenario == "closed" {
            state.update(|app| {
                target = app.workspace.split_empty(target, Direction::Right).unwrap()
            });
        }
        let request = DiffRequest {
            repository_root: if scenario == "failed" {
                root.join("missing")
            } else {
                root.clone()
            },
            path: if scenario == "untracked" {
                "new.txt".into()
            } else {
                "file.txt".into()
            },
            target: if scenario == "staged" {
                DiffTarget::HeadToIndex
            } else {
                DiffTarget::IndexToWorktree
            },
        };
        assert!(open_diff_at(
            &state,
            request.clone(),
            scenario == "untracked",
            TabDrop::Pane {
                pane: target,
                split: Some(Direction::Right),
            }
        ));
        if scenario == "closed" {
            state.update(|app| app.workspace.close_pane(target));
        } else if scenario == "navigated" {
            state.update(|app| {
                app.workspace
                    .test_open_view("another.txt".into(), "another".into());
            });
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let completion = tasks.lock().unwrap().pop();
            if let Some(completion) = completion {
                completion();
            }
            // Language timers can post before the diff worker's completion.
            if state.get().git.model.diff_loading().is_none() {
                break;
            }
            assert!(Instant::now() < deadline, "diff worker did not respond");
            std::thread::sleep(Duration::from_millis(5));
        }
        let app = state.get();
        assert!(app.git.model.diff_loading().is_none());
        if matches!(scenario, "failed" | "closed" | "navigated") {
            assert_eq!(app.workspace.pane_ids().len(), 1);
            assert!(app.workspace.diff(app.workspace.active_pane()).is_none());
            assert_eq!(
                app.workspace.active_editor().unwrap().text(),
                if scenario == "navigated" {
                    "another"
                } else {
                    "keep"
                }
            );
        } else {
            assert_eq!(app.workspace.pane_ids().len(), 2);
            let diff = app.workspace.diff(app.workspace.active_pane()).unwrap();
            assert_eq!(diff.request(), request);
            assert!(
                diff.rows
                    .iter()
                    .any(|row| row.kind == DiffRowKind::Addition && &*row.text == scenario)
            );
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn worktree_defaults_are_siblings_with_safe_branch_names() {
    assert_eq!(
        default_worktree_path(
            Path::new("projects/loog"),
            &Checkout::Create("feature/x".into())
        ),
        PathBuf::from("projects/loog-feature-x")
    );
    assert_eq!(
        default_worktree_path(
            Path::new("projects/loog"),
            &Checkout::Track("origin/feature/x".into())
        ),
        PathBuf::from("projects/loog-feature-x")
    );
}

#[test]
fn real_repository_manages_worktrees_without_switching_the_source() {
    use crate::infrastructure::git::backend::GitBackend;
    use crate::infrastructure::git::command::GitCommand;
    let (root, backend) = crate::infrastructure::git::backend::tests::repository()
        .expect("Git runtime for worktree integration test");
    let root = std::fs::canonicalize(root).unwrap();
    std::fs::write(root.join("file.txt"), "base\n").unwrap();
    backend.stage(&root, &[PathBuf::from("file.txt")]).unwrap();
    backend.commit(&root, "base", false, false).unwrap();
    let path = root.join("topic worktree");
    let checkout = Checkout::Create("feature/topic".into());
    create_worktree_with(&backend, &root, &path, &checkout).unwrap();
    let path = std::fs::canonicalize(path).unwrap();
    let branches = backend.branches(&root).unwrap();
    assert!(
        branches
            .iter()
            .any(|branch| branch.current && branch.name == "main")
    );
    assert_eq!(
        branches
            .iter()
            .find(|branch| branch.name == "feature/topic")
            .unwrap()
            .worktree_path
            .as_ref(),
        Some(&path)
    );
    let discovered = backend.discover(std::slice::from_ref(&root)).unwrap();
    let source = discovered
        .iter()
        .find(|repo| repo.worktree_root == root)
        .unwrap();
    let snapshot = backend.status(source, RepositoryId(1), 1).unwrap();
    assert_eq!(snapshot.worktrees.len(), 2);
    // External tools can override Git's single-checkout guard. Listing
    // must preserve both directories even though worktreepath is singular.
    let duplicate = root.join("topic review worktree");
    backend
        .runner()
        .run(
            GitCommand::new().cwd(&root).args([
                std::ffi::OsString::from("worktree"),
                "add".into(),
                "--force".into(),
                "--".into(),
                crate::features::git::types::comparable_path(&duplicate)
                    .as_os_str()
                    .to_owned(),
                "feature/topic".into(),
            ]),
        )
        .unwrap();
    assert_eq!(
        backend
            .worktrees(&root)
            .unwrap()
            .iter()
            .filter(|worktree| worktree.branch.as_deref() == Some("feature/topic"))
            .count(),
        2
    );
    let duplicate = std::fs::canonicalize(duplicate).unwrap();
    assert!(remove_worktree_with(&backend, &root, &duplicate, false).unwrap());
    assert!(remove_worktree_with(&backend, &root, &root, true).is_err());
    assert!(remove_worktree_with(&backend, &path, &root, true).is_err());
    assert!(remove_worktree_with(&backend, &path, &path, true).is_err());

    backend
        .runner()
        .run(
            GitCommand::new().cwd(&root).args([
                std::ffi::OsString::from("worktree"),
                "lock".into(),
                "--reason".into(),
                "in use".into(),
                crate::features::git::types::comparable_path(&path)
                    .as_os_str()
                    .to_owned(),
            ]),
        )
        .unwrap();
    assert_eq!(
        backend.worktrees(&root).unwrap()[1].locked.as_deref(),
        Some("in use")
    );
    assert!(remove_worktree_with(&backend, &root, &path, true).is_err());
    backend
        .runner()
        .run(
            GitCommand::new().cwd(&root).args([
                std::ffi::OsString::from("worktree"),
                "unlock".into(),
                crate::features::git::types::comparable_path(&path)
                    .as_os_str()
                    .to_owned(),
            ]),
        )
        .unwrap();

    std::fs::write(path.join("file.txt"), "modified\n").unwrap();
    std::fs::write(path.join("untracked.txt"), "untracked\n").unwrap();
    assert!(!remove_worktree_with(&backend, &root, &path, false).unwrap());
    assert!(path.join("untracked.txt").is_file());
    assert!(remove_worktree_with(&backend, &root, &path, true).unwrap());
    assert!(!path.exists());
    let branches = backend.branches(&root).unwrap();
    assert!(
        branches
            .iter()
            .any(|branch| branch.name == "feature/topic" && branch.worktree_path.is_none())
    );
    // The kept branch can be checked out in another worktree and removed cleanly.
    create_worktree_with(
        &backend,
        &root,
        &path,
        &Checkout::Switch("feature/topic".into()),
    )
    .unwrap();
    assert!(remove_worktree_with(&backend, &root, &path, false).unwrap());

    backend
        .runner()
        .run(
            GitCommand::new()
                .cwd(&root)
                .args(["config", "remote.origin.url", "."]),
        )
        .unwrap();
    backend
        .runner()
        .run(GitCommand::new().cwd(&root).args([
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/origin/*",
        ]))
        .unwrap();
    backend
        .runner()
        .run(GitCommand::new().cwd(&root).args([
            "update-ref",
            "refs/remotes/origin/release/1.0",
            "HEAD",
        ]))
        .unwrap();
    let remote_path = root.join("remote worktree");
    create_worktree_with(
        &backend,
        &root,
        &remote_path,
        &Checkout::Track("origin/release/1.0".into()),
    )
    .unwrap();
    let tracking = backend
        .branches(&root)
        .unwrap()
        .into_iter()
        .find(|branch| branch.name == "release/1.0")
        .unwrap();
    assert_eq!(tracking.upstream.as_deref(), Some("origin/release/1.0"));
    assert!(
        backend
            .branches(&root)
            .unwrap()
            .iter()
            .any(|branch| branch.name == "main" && branch.current)
    );
    let remote_path = std::fs::canonicalize(remote_path).unwrap();
    assert!(remove_worktree_with(&backend, &root, &remote_path, false).unwrap());
    std::fs::remove_dir_all(root).unwrap();
}

fn repository(head: HeadState, upstream: bool, ahead: u32, behind: u32) -> RepositorySnapshot {
    RepositorySnapshot {
        id: RepositoryId(1),
        worktree_root: PathBuf::from("repo"),
        git_dir: PathBuf::from("repo/.git"),
        common_dir: PathBuf::from("repo/.git"),
        head,
        upstream: upstream.then(|| UpstreamState {
            name: "origin/main".into(),
        }),
        ahead,
        behind,
        files: Arc::new(BTreeMap::new()),
        ignored: Arc::new(BTreeSet::new()),
        repository_state: RepositoryState::Normal,
        operation_step: None,
        head_oid: None,
        stashes: Default::default(),
        tags: Default::default(),
        worktrees: Default::default(),
        features: RepositoryFeatures::default(),
        generation: 0,
    }
}

#[test]
fn tag_hover_rejects_stale_rows_repositories_and_closed_sections() {
    use crate::ui::git::panel::{GitHover, TAGS};
    let mut repository = repository(HeadState::Branch("main".into()), false, 0, 0);
    let root = repository.worktree_root.clone();
    let tag = crate::features::git::TagInfo {
        name: "v1.0".into(),
        commit: Some("abc".into()),
    };
    repository.tags = Arc::new(vec![tag.clone()]);
    let mut store = GitStoreSnapshot {
        active_repository: Some(repository.id),
        repositories: Arc::new([(repository.id, repository)].into_iter().collect()),
        ..Default::default()
    };
    let mut app = AppState::new();
    app.git.ui.hover = Some(GitHover::Tag(tag.name.clone()));
    app.git.ui.collapsed_sections.remove(&TAGS);
    assert!(tag_hover_current(&app, &store, &root, &tag, 0));
    app.git.ui.clear_hover_cards();
    assert!(!tag_hover_current(&app, &store, &root, &tag, 0));
    assert!(tag_hover_current(&app, &store, &root, &tag, 1));
    app.git.ui.collapsed_sections.insert(TAGS);
    assert!(!tag_hover_current(&app, &store, &root, &tag, 1));
    app.git.ui.collapsed_sections.remove(&TAGS);
    assert!(!tag_hover_current(
        &app,
        &store,
        Path::new("other"),
        &tag,
        1
    ));
    store.active_repository = None;
    store.repositories = Arc::default();
    assert!(!tag_hover_current(&app, &store, &root, &tag, 1));
}

#[test]
fn sync_plan_follows_the_upstream_state() {
    let branch = || HeadState::Branch("main".into());
    assert_eq!(
        sync_plan(&repository(branch(), false, 0, 0)),
        Some(SyncPlan::Publish)
    );
    assert_eq!(
        sync_plan(&repository(branch(), true, 0, 0)),
        Some(SyncPlan::Fetch)
    );
    assert_eq!(
        sync_plan(&repository(branch(), true, 2, 0)),
        Some(SyncPlan::Push)
    );
    assert_eq!(
        sync_plan(&repository(branch(), true, 0, 3)),
        Some(SyncPlan::Pull { then_push: false })
    );
    assert_eq!(
        sync_plan(&repository(branch(), true, 2, 3)),
        Some(SyncPlan::Pull { then_push: true })
    );
    assert_eq!(
        sync_plan(&repository(HeadState::Detached("abc".into()), false, 0, 0)),
        None
    );
    assert_eq!(
        sync_plan(&repository(HeadState::Unborn("main".into()), false, 0, 0)),
        None
    );
}

#[test]
fn publishes_to_origin_or_the_first_remote() {
    let remote = |name: &str| RemoteInfo {
        name: name.into(),
        fetch_url: None,
        push_url: None,
    };
    assert_eq!(publish_remote(&[]), None);
    assert_eq!(
        publish_remote(&[remote("fork"), remote("origin")]),
        Some("origin")
    );
    assert_eq!(
        publish_remote(&[remote("fork"), remote("upstream")]),
        Some("fork")
    );
}

#[test]
fn lists_the_files_git_says_would_be_overwritten() {
    let error = GitError::from_stderr(
        b"error: Your local changes to the following files would be overwritten by checkout:\n\
\tsrc/main.rs\n\tREADME.md\nPlease commit your changes or stash them before you switch branches.\nAborting\n",
        Some(1),
    );
    assert_eq!(error.kind, GitErrorKind::DirtyWorktree);
    assert_eq!(overwritten_files(&error), ["src/main.rs", "README.md"]);
}

#[test]
fn a_rebase_pull_blocked_by_unstaged_changes_is_a_dirty_worktree() {
    let error = GitError::from_stderr(
        b"error: cannot pull with rebase: You have unstaged changes.\nerror: Please commit or stash them.\n",
        Some(1),
    );
    assert_eq!(error.kind, GitErrorKind::DirtyWorktree);
}

#[test]
fn real_repository_stages_unstages_and_discards_single_changes() {
    use crate::features::git::DiffTarget;
    let Some((root, backend)) = crate::infrastructure::git::backend::tests::repository() else {
        return;
    };
    let path = PathBuf::from("lines.txt");
    let file = root.join(&path);
    // CRLF content must survive patches cut from it, so keep it CRLF in
    // the index whatever the machine's `core.autocrlf`.
    backend
        .runner()
        .run(
            crate::infrastructure::git::command::GitCommand::new()
                .cwd(&root)
                .args(["config", "core.autocrlf", "false"]),
        )
        .unwrap();
    std::fs::write(&file, "a\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng\r\nh\r\n").unwrap();
    backend.stage(&root, std::slice::from_ref(&path)).unwrap();
    backend.commit(&root, "lines", false, false).unwrap();
    // Change b, insert after d, delete g: three separate blocks.
    std::fs::write(&file, "a\r\nB\r\nc\r\nd\r\nd2\r\ne\r\nf\r\nh\r\n").unwrap();
    let document = |target| {
        DiffDocument::from_unified(
            root.clone(),
            path.clone(),
            target,
            backend
                .parsed_full_diff(&root, target, std::slice::from_ref(&path))
                .unwrap(),
        )
    };
    let staged = |backend: &CliGitBackend| {
        backend
            .diff(&root, DiffTarget::HeadToIndex, std::slice::from_ref(&path))
            .unwrap()
    };
    let worktree = document(DiffTarget::IndexToWorktree);
    assert_eq!(worktree.blocks.len(), 3);

    // Stage the insertion only.
    apply_block_with(
        &backend,
        &root,
        &path,
        DiffTarget::IndexToWorktree,
        worktree.blocks[1],
        BlockAction::Stage,
    )
    .unwrap();
    let cached = staged(&backend);
    assert!(cached.contains("\n+d2\r\n"), "{cached:?}");
    assert!(
        !cached.contains("\n+B") && !cached.contains("\n-g"),
        "{cached:?}"
    );

    // A block that no longer matches is refused.
    assert_eq!(
        apply_block_with(
            &backend,
            &root,
            &path,
            DiffTarget::IndexToWorktree,
            worktree.blocks[1],
            BlockAction::Stage,
        )
        .unwrap_err()
        .kind,
        GitErrorKind::Conflict
    );

    // Unstage it again from the index's own diff.
    let index = document(DiffTarget::HeadToIndex);
    apply_block_with(
        &backend,
        &root,
        &path,
        DiffTarget::HeadToIndex,
        index.blocks[0],
        BlockAction::Unstage,
    )
    .unwrap();
    assert!(staged(&backend).is_empty());

    // Discard the first change from the worktree; the others stay.
    apply_block_with(
        &backend,
        &root,
        &path,
        DiffTarget::IndexToWorktree,
        worktree.blocks[0],
        BlockAction::Discard,
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "a\r\nb\r\nc\r\nd\r\nd2\r\ne\r\nf\r\nh\r\n"
    );

    // History lists the commit's files and its diff.
    let head = backend.history(&root, None, None, 0, 1).unwrap()[0]
        .oid
        .clone();
    assert_eq!(
        backend.commit_files(&root, &head).unwrap(),
        [(crate::features::git::ChangeKind::Added, path.clone())]
    );
    let shown = backend.commit_full_diff(&root, &head, &path).unwrap();
    assert_eq!(shown.files[0].hunks[0].new_lines, 8);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn real_repository_switches_with_stashed_changes() {
    let Some((root, backend)) = crate::infrastructure::git::backend::tests::repository() else {
        return;
    };
    let file = root.join("file.txt");
    let commit = |message: &str| {
        backend.stage(&root, &[PathBuf::from("file.txt")]).unwrap();
        backend.commit(&root, message, false, false).unwrap();
    };
    let current = || {
        backend
            .branches(&root)
            .unwrap()
            .into_iter()
            .find(|branch| branch.current)
            .map(|branch| branch.name)
            .unwrap()
    };
    std::fs::write(&file, "base\n").unwrap();
    commit("base");
    backend.create_branch(&root, "other", None).unwrap();
    std::fs::write(&file, "other\n").unwrap();
    commit("other");
    backend.switch(&root, "main").unwrap();
    let other = Checkout::Switch("other".into());
    let main = Checkout::Switch("main".into());

    // Nothing to stash: the stash modes just switch.
    assert_eq!(
        checkout_with(&backend, &root, &other, StashMode::Carry).unwrap(),
        CheckoutOutcome::Switched
    );
    assert!(backend.stash_list(&root).unwrap().is_empty());
    backend.switch(&root, "main").unwrap();

    // A change the switch would overwrite blocks it.
    std::fs::write(&file, "local\n").unwrap();
    assert_eq!(
        checkout_with(&backend, &root, &other, StashMode::Refuse).unwrap(),
        CheckoutOutcome::Blocked(vec!["file.txt".into()])
    );
    assert_eq!(current(), "main");

    // Keep: switched, the change waits in the stash.
    assert_eq!(
        checkout_with(&backend, &root, &other, StashMode::Keep).unwrap(),
        CheckoutOutcome::Stashed
    );
    assert_eq!(current(), "other");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "other\n");
    assert_eq!(backend.stash_list(&root).unwrap().len(), 1);

    // Carry: back on main the stashed change reapplies cleanly.
    backend.stash_drop(&root, 0).unwrap();
    backend.switch(&root, "main").unwrap();
    std::fs::write(root.join("new.txt"), "untracked\n").unwrap();
    assert_eq!(
        checkout_with(&backend, &root, &other, StashMode::Carry).unwrap(),
        CheckoutOutcome::Switched
    );
    assert_eq!(current(), "other");
    assert_eq!(
        std::fs::read_to_string(root.join("new.txt")).unwrap(),
        "untracked\n"
    );
    assert!(backend.stash_list(&root).unwrap().is_empty());

    // Carry onto a branch the change conflicts with keeps the stash.
    std::fs::write(&file, "conflicting\n").unwrap();
    assert_eq!(
        checkout_with(&backend, &root, &main, StashMode::Carry).unwrap(),
        CheckoutOutcome::CarryConflicted
    );
    assert_eq!(current(), "main");
    assert_eq!(backend.stash_list(&root).unwrap().len(), 1);

    // A failed switch restores what it stashed.
    backend
        .runner()
        .run(
            crate::infrastructure::git::command::GitCommand::new()
                .cwd(&root)
                .args(["reset", "--hard"]),
        )
        .unwrap();
    backend.stash_drop(&root, 0).unwrap();
    std::fs::write(&file, "kept\n").unwrap();
    let missing = Checkout::Switch("missing".into());
    assert!(checkout_with(&backend, &root, &missing, StashMode::Keep).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept\n");
    assert!(backend.stash_list(&root).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(root);
}
