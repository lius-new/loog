use super::*;
use crate::app::state::AppState;
use crate::ui::git::panel::*;
use lgui::prelude::State;

#[test]
fn change_rows_drag_to_editor_splits_and_buttons_do_not_arm_file_drags() {
    use crate::app::state::{FileDragSource, TabDrop};
    use crate::app::tabs;
    use crate::domain::pane_layout::Direction;
    use crate::ui::tabs::PaneRegion;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    for section in [STAGED, UNSTAGED, UNTRACKED] {
        let target = if section == STAGED {
            DiffTarget::HeadToIndex
        } else {
            DiffTarget::IndexToWorktree
        };
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, 900.0, 400.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.workspace.open_path("current.txt".into(), "keep".into());
                app
            }));
            *output.lock().unwrap() = Some(state.clone());
            let pane = state.get().workspace.active_pane();
            let store = cx.state_with(GitStoreSnapshot::default);
            let id = cx.use_stable_id();
            let region = PaneRegion {
                pane,
                strip: UiRect::new(0.0, 0.0, 600.0, 30.0),
                body: UiRect::new(0.0, 30.0, 600.0, 400.0),
            };
            let clear = state.clone();
            let moving = state.clone();
            let release = state.clone();
            panel(viewport, VisualStyle::default())
                .on_event_capture(UiEventKind::PointerDown, move |_cx, _payload| {
                    clear.try_update(|app| app.editor.tabs.file_drag.take().is_some());
                })
                .on_event_capture(UiEventKind::PointerDrag, move |_cx, payload| {
                    if let UiEventPayload::PointerDrag { pointer } = payload {
                        moving.try_update(|app| {
                            tabs::update_file_drag(app, &[region], pointer.point.x, pointer.point.y)
                        });
                    }
                })
                .on_event_capture(UiEventKind::PointerUp, move |_cx, _payload| {
                    crate::app::explorer::finish_drawer_file_drag(
                        &release,
                        GitStoreSnapshot::default(),
                    );
                })
                .child(file_row(
                    UiRect::new(600.0, 0.0, 900.0, ROW_H),
                    crate::ui::git::panel::FileSpec {
                        path: "src/a.rs".into(),
                        depth: 0,
                        file_state: FileState::default(),
                        section: section,
                        target: target,
                        active: false,
                        hovered: true,
                        selected: false,
                        check: crate::features::git::commit_selection::CheckState::Unchecked,
                        order: Default::default(),
                        repository_root: "repo".into(),
                    },
                    crate::app::git_view::binding(&state, &store),
                    store.clone().into(),
                    cx.focus_handle(id),
                ))
        });
        let context = ApplicationContext::empty(Default::default());
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        let send = |session: &mut UiSession, input| {
            let events = session.handle_input(input);
            session.dispatch_output(
                events,
                &context,
                &lgui::window::WindowId::new("change-drag-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        };
        let down = |x, y| InputEvent::PointerDown {
            pointer: PointerData::mouse(Point::new(x, y)),
            button: PointerButton::Left,
        };
        send(&mut session, down(650.0, 10.0));
        let drag = state.get().editor.tabs.file_drag.unwrap();
        assert!(!drag.active);
        assert_eq!(
            drag.source,
            FileDragSource::Changes {
                request: crate::features::git::DiffRequest {
                    repository_root: "repo".into(),
                    path: "src/a.rs".into(),
                    target
                },
                untracked: section == UNTRACKED,
            }
        );
        send(
            &mut session,
            InputEvent::PointerMove(PointerData::mouse(Point::new(649.0, 10.0))),
        );
        assert!(!state.get().editor.tabs.file_drag.unwrap().active);
        send(
            &mut session,
            InputEvent::PointerMove(PointerData::mouse(Point::new(590.0, 150.0))),
        );
        let drag = state.get().editor.tabs.file_drag.unwrap();
        assert!(drag.active);
        assert_eq!(
            drag.drop,
            Some(TabDrop::Pane {
                pane: state.get().workspace.active_pane(),
                split: Some(Direction::Right)
            })
        );
        // Release outside the editor cancels the drag without opening Changes.
        send(
            &mut session,
            InputEvent::PointerMove(PointerData::mouse(Point::new(800.0, 100.0))),
        );
        send(
            &mut session,
            InputEvent::PointerUp {
                pointer: PointerData::mouse(Point::new(800.0, 100.0)),
                button: PointerButton::Left,
            },
        );
        assert!(state.get().editor.tabs.file_drag.is_none());
        assert_eq!(state.get().workspace.pane_ids().len(), 1);
        assert_eq!(
            state.get().workspace.active_editor().unwrap().text(),
            "keep"
        );
        let action = session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.semantics
                    .as_ref()
                    .is_some_and(|s| s.role == SemanticRole::Button)
            })
            .unwrap()
            .layout_rect;
        send(
            &mut session,
            down(
                (action.left + action.right) / 2.0,
                (action.top + action.bottom) / 2.0,
            ),
        );
        assert!(
            state.get().editor.tabs.file_drag.is_none(),
            "action buttons must not start a file drag"
        );
    }
}

#[test]
fn commit_card_messages_wrap_at_spaces_or_between_cjk_characters() {
    let width = crate::ui::tabs::measure("aaaa bbbb", theme::UI_SIZE, 400);
    assert_eq!(
        wrap_text("aaaa bbbb cccc\n\ndddd", width),
        ["aaaa bbbb", "cccc", "", "dddd"]
    );
    let cjk = "提交信息悬停卡片显示完整内容";
    let lines = wrap_text(cjk, width);
    assert!(lines.len() > 1);
    assert_eq!(lines.concat(), cjk);
    assert!(
        lines
            .iter()
            .all(|line| crate::ui::tabs::measure(line, theme::UI_SIZE, 400) <= width)
    );
    let long = "x".repeat(40);
    assert_eq!(wrap_text(&long, width).concat(), long);
}

#[test]
fn grouping_lists_a_folder_tree_with_folders_before_files() {
    let files = [
        "README.md",
        "src/a.rs",
        "src/ui/b.rs",
        "src/c.rs",
        "docs/x/y/z.md",
    ]
    .map(PathBuf::from);
    let describe = |rows: Vec<ChangeRow>| {
        rows.into_iter()
            .map(|row| match row {
                ChangeRow::Folder {
                    label,
                    depth,
                    expanded,
                    files,
                    ..
                } => format!(
                    "{}{} {label}/ {}",
                    "  ".repeat(depth),
                    if expanded { 'v' } else { '>' },
                    files.len()
                ),
                ChangeRow::File { path, depth } => {
                    format!("{}{}", "  ".repeat(depth), path.display())
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(describe(change_rows(&files, false, &|_| false)).len(), 5);
    assert_eq!(
        describe(change_rows(&files, true, &|_| false)),
        [
            "  v docs/x/y/ 1",
            "    docs/x/y/z.md",
            "  v src/ 3",
            "    v ui/ 1",
            "      src/ui/b.rs",
            "    src/a.rs",
            "    src/c.rs",
            "  README.md"
        ]
    );
    // A folded folder keeps its row and file count but hides what is below.
    assert_eq!(
        describe(change_rows(&files, true, &|path| path == std::path::Path::new("src"))),
        [
            "  v docs/x/y/ 1",
            "    docs/x/y/z.md",
            "  > src/ 3",
            "  README.md"
        ]
    );
}

#[test]
fn paths_lead_with_the_file_name() {
    assert_eq!(
        split_path(std::path::Path::new("src/api/client.ts")),
        ("client.ts".to_owned(), Some("src/api".to_owned()))
    );
    assert_eq!(
        split_path(std::path::Path::new("README.md")),
        ("README.md".to_owned(), None)
    );
}

#[test]
fn history_rows_show_state_and_the_expanded_commit_files() {
    let commit = |oid: &str| CommitSummary {
        oid: oid.into(),
        parents: Vec::new(),
        author: "a".into(),
        author_email: "a@b".into(),
        timestamp: 0,
        subject: oid.into(),
        decorations: Vec::new(),
    };
    assert_eq!(
        history_rows(None, None),
        [HistoryRow::Message("Loading commits…".into())]
    );
    let history = GitHistory {
        repository: PathBuf::from("repo"),
        head: Some("b".into()),
        commits: Ok(vec![commit("b"), commit("a")]),
    };
    let expanded = ExpandedCommit {
        oid: "b".into(),
        files: Some(Ok(vec![(ChangeKind::Modified, PathBuf::from("f"))])),
    };
    assert_eq!(
        history_rows(Some(&history), Some(&expanded)),
        [
            HistoryRow::Commit(commit("b"), true),
            HistoryRow::File {
                oid: "b".into(),
                kind: ChangeKind::Modified,
                path: PathBuf::from("f"),
            },
            HistoryRow::Commit(commit("a"), false),
        ]
    );
}

#[test]
fn history_search_matches_every_word_and_draws_without_lanes() {
    let commit = |oid: &str, subject: &str, author: &str| CommitSummary {
        oid: oid.into(),
        parents: vec!["p".into()],
        author: author.into(),
        author_email: "a@b".into(),
        timestamp: 0,
        subject: subject.into(),
        decorations: Vec::new(),
    };
    let history = GitHistory {
        repository: PathBuf::from("repo"),
        head: Some("b".into()),
        commits: Ok(vec![
            commit("bee1", "fix terminal tabs", "Ana"),
            commit("aaa2", "perf text batches", "Bo"),
        ]),
    };
    let rows = history_rows_matching(Some(&history), None, "TERMINAL ana", true);
    assert_eq!(rows.len(), 1);
    assert!(matches!(&rows[0], HistoryRow::Commit(c, false) if c.parents.is_empty()));
    let chained = history_rows_matching(Some(&history), None, "", true);
    assert!(matches!(&chained[0], HistoryRow::Commit(c, _) if c.parents == ["aaa2".to_owned()]));
    assert!(matches!(&chained[1], HistoryRow::Commit(c, _) if c.parents.is_empty()));
    assert_eq!(
        history_rows_matching(Some(&history), None, "aaa", false).len(),
        1
    );
    assert_eq!(
        history_rows_matching(Some(&history), None, "nothing", false),
        [HistoryRow::Message("No commits match.".into())]
    );
}

#[test]
fn the_banner_names_the_operation_and_rebase_progress() {
    let mut repository = RepositorySnapshot {
        id: crate::features::git::RepositoryId(1),
        worktree_root: PathBuf::from("repo"),
        git_dir: PathBuf::from("repo/.git"),
        common_dir: PathBuf::from("repo/.git"),
        head: crate::features::git::HeadState::Branch("main".into()),
        upstream: None,
        ahead: 0,
        behind: 0,
        files: Default::default(),
        ignored: Default::default(),
        repository_state: RepositoryState::Normal,
        operation_step: None,
        head_oid: None,
        stashes: Default::default(),
        tags: Default::default(),
        worktrees: Default::default(),
        features: Default::default(),
        generation: 0,
    };
    assert_eq!(operation_label(&repository), None);
    repository.repository_state = RepositoryState::MergeInProgress;
    assert_eq!(operation_label(&repository).as_deref(), Some("MERGING"));
    repository.repository_state = RepositoryState::RebaseInProgress;
    repository.operation_step = Some((2, 5));
    assert_eq!(
        operation_label(&repository).as_deref(),
        Some("REBASING 2/5")
    );
}

#[test]
fn each_section_offers_its_actions() {
    // Nothing stages from the list: the checkboxes choose what is committed.
    assert!(section_actions(STAGED).is_empty());
    assert_eq!(section_actions(UNSTAGED), [RowAction::Discard]);
    assert!(section_actions(CONFLICTS).is_empty());
    assert_eq!(
        file_actions(CONFLICTS),
        [
            RowAction::OpenFile,
            RowAction::KeepCurrent,
            RowAction::TakeIncoming,
            RowAction::Stage
        ]
    );
    assert_eq!(RowAction::Stage.file_name(CONFLICTS), "Mark as Resolved");
    assert_eq!(RowAction::Discard.file_name(UNTRACKED), "Delete File");
    assert_eq!(
        RowAction::Discard.section_name(UNSTAGED),
        "Discard All Changes"
    );
}
