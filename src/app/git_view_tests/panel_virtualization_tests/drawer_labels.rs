use super::*;

#[test]
fn drawer_labels_keep_side_colors_and_replace_status_with_hover_actions() {
    use crate::ui::git::commands::{Binding, Frame};
    use crate::ui::git::state::GitPanelState;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;

    let context = ApplicationContext::empty(Default::default());
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    // The same path is added in the index and deleted in the working tree.
    let split = FileState {
        index: ChangeKind::Added,
        worktree: ChangeKind::Deleted,
        ..Default::default()
    };
    let cases = vec![
        (
            "src/new.rs",
            split.clone(),
            STAGED,
            "A",
            theme::c().git.added_text,
            false,
        ),
        (
            "src/new.rs",
            split,
            UNSTAGED,
            "D",
            theme::c().git.deleted,
            true,
        ),
        (
            "src/modified.rs",
            FileState {
                worktree: ChangeKind::Modified,
                ..Default::default()
            },
            UNSTAGED,
            "M",
            theme::c().git.modified,
            false,
        ),
        (
            "src/untracked.rs",
            FileState {
                worktree: ChangeKind::Untracked,
                ..Default::default()
            },
            UNTRACKED,
            "?",
            theme::c().git.added_text,
            false,
        ),
        (
            "src/conflict.rs",
            FileState {
                worktree: ChangeKind::Deleted,
                conflict: Some(ConflictKind::DeletedByUs),
                ..Default::default()
            },
            CONFLICTS,
            "U",
            theme::c().error_text,
            false,
        ),
    ];
    for (width, nested, hovered, active) in [
        (288.0, false, false, false),
        (288.0, false, true, true),
        (160.0, true, true, true),
    ] {
        let viewport = UiRect::new(0.0, 0.0, width, cases.len() as f32 * CHANGE_ROW_H);
        let fixtures = cases.clone();
        let view: AppView = Arc::new(move |cx| {
            let state = cx.state_with(GitPanelState::default);
            let store = cx.state_with(GitStoreSnapshot::default);
            let binding = Binding::new(state.into(), Frame::default, |_| true);
            let mut root = panel(viewport, VisualStyle::filled(theme::c().sidebar));
            for (index, (path, file, section, _, _, _)) in fixtures.iter().enumerate() {
                let top = index as f32 * CHANGE_ROW_H;
                root = root.child(file_row(
                    UiRect::new(0.0, top, width, top + CHANGE_ROW_H),
                    crate::ui::git::panel::FileSpec {
                        path: path.into(),
                        depth: usize::from(nested),
                        file_state: file.clone(),
                        section: *section,
                        target: if *section == STAGED {
                            DiffTarget::HeadToIndex
                        } else {
                            DiffTarget::IndexToWorktree
                        },
                        active,
                        hovered,
                        selected: false,
                        check: crate::features::git::commit_selection::CheckState::Unchecked,
                        order: Default::default(),
                        repository_root: "loog".into(),
                    },
                    binding.clone(),
                    store.clone().into(),
                    cx.focus_handle(UiId::new("git-label-editor")),
                ));
            }
            root
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        for (index, (path, _, _, indicator, color, deleted)) in cases.iter().enumerate() {
            let top = index as f32 * CHANGE_ROW_H;
            let nodes = session
                .tree()
                .nodes()
                .iter()
                .filter(|node| {
                    node.layout_rect.top >= top && node.layout_rect.bottom <= top + CHANGE_ROW_H
                })
                .collect::<Vec<_>>();
            let filename = std::path::Path::new(path)
                .file_name()
                .unwrap()
                .to_str()
                .unwrap();
            let name = nodes
                .iter()
                .find(|node| node.text.as_deref() == Some(filename))
                .unwrap();
            assert_eq!(name.text_style.unwrap().color, *color);
            let status = nodes
                .iter()
                .find(|node| node.text.as_deref() == Some(*indicator));
            assert_eq!(status.is_some(), !hovered, "{path}: status hides on hover");
            if let Some(status) = status {
                assert_eq!(status.text_style.unwrap().color, *color);
            }
            let strikes = nodes
                .iter()
                .filter(|node| node.style.fill == Some(*color) && node.layout_rect.height() == 1.0)
                .collect::<Vec<_>>();
            assert_eq!(strikes.len(), usize::from(*deleted), "{path}");
            if let Some(strike) = strikes.first() {
                assert_eq!(strike.layout_rect.left, name.layout_rect.left);
                assert_eq!(strike.layout_rect.right, name.layout_rect.right - TEXT_PAD);
            }
            for folder in nodes
                .iter()
                .filter(|node| node.text.as_deref() == Some("src"))
            {
                assert_eq!(folder.text_style.unwrap().color, theme::c().text_ghost);
            }
            // Hover actions replace the status, leaving the checkbox accessible.
            let checkbox = nodes
                .iter()
                .find(|node| {
                    node.semantics
                        .as_ref()
                        .is_some_and(|s| s.role == SemanticRole::CheckBox)
                })
                .unwrap();
            for button in nodes.iter().filter(|node| {
                node.semantics
                    .as_ref()
                    .is_some_and(|s| s.role == SemanticRole::Button)
            }) {
                assert!(button.layout_rect.right <= checkbox.layout_rect.left);
            }
        }
        save_drawer_preview(
            &session,
            &context,
            viewport,
            &format!("git-change-labels-{width}-{hovered}"),
        );
    }
}

#[test]
fn changes_trees_restore_pixel_aligned_guides_over_pinned_folders() {
    use crate::ui::git::commands::{Binding, CommitChangesView, Frame};
    use crate::ui::git::state::GitPanelState;
    use lgui::application::AppView;
    use lgui::session::UiSession;

    for historical in [false, true] {
        let mut small_tree_nodes = None;
        for (factor, file_count) in [(1.0, 80), (1.25, 80), (1.5, 80), (2.0, 80), (1.0, 10_000)] {
            let scale = UiScale::new(factor);
            let viewport = UiRect::new(10.3, 7.2, 298.3, 267.2);
            let (id, mut snapshot, _) = drawer_fixture();
            let mut paths = vec![
                PathBuf::from("root/root.rs"),
                "root/a/a.rs".into(),
                "root/a/b/b.rs".into(),
            ];
            paths.extend(
                (0..file_count).map(|index| PathBuf::from(format!("root/a/b/c/file{index:05}.rs"))),
            );
            Arc::make_mut(&mut snapshot.repositories)
                .get_mut(&id)
                .unwrap()
                .files = Arc::new(
                paths
                    .iter()
                    .map(|path| {
                        (
                            path.clone(),
                            FileState {
                                worktree: ChangeKind::Modified,
                                ..Default::default()
                            },
                        )
                    })
                    .collect(),
            );
            let prepared = Arc::make_mut(&mut snapshot.presentation)
                .repositories
                .get_mut(&id)
                .unwrap();
            prepared.sections = Default::default();
            prepared.sections[UNSTAGED as usize] = paths.clone();
            prepared.dirty_count = paths.len();
            let files = paths
                .into_iter()
                .map(|path| (path, ChangeKind::Modified))
                .collect::<Vec<_>>();
            let view: AppView = Arc::new(move |cx| {
                let state = cx.state_with(|| {
                    let mut state = GitPanelState::default();
                    state.ui.tree_view = true;
                    state.ui.scroll = 240.3;
                    state.ui.commit_view_scroll = 240.3;
                    state
                });
                let fixture = snapshot.clone();
                let store = cx.state_with(move || fixture);
                let files = files.clone();
                let binding = Binding::new(
                    state.into(),
                    move || Frame {
                        commit_changes: historical.then(|| CommitChangesView {
                            pane: crate::domain::identity::PaneId::new(1),
                            root: "loog".into(),
                            revision: "abc1234def".into(),
                            files: files.clone(),
                        }),
                        ..Default::default()
                    },
                    |_| true,
                );
                render(
                    viewport,
                    binding,
                    store.into(),
                    cx.focus_handle(UiId::new("guide-test-editor")),
                    cx.focus_handle(UiId::new("guide-test-message")),
                    UiId::new("guide-test-message"),
                )
            });
            let mut session = UiSession::new();
            session.render_view(&view, viewport, scale);
            let mut clip_top = 0.0_f32;
            for (depth, label) in ["root folder", "a folder", "b folder", "c folder"]
                .into_iter()
                .enumerate()
            {
                let folder = session
                    .tree()
                    .nodes()
                    .iter()
                    .find(|node| {
                        node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(label)
                    })
                    .expect("pinned folder");
                if depth == 0 {
                    clip_top = (folder.layout_rect.top * factor).ceil();
                }
                let background = session
                    .tree()
                    .node(folder.parent.as_ref().unwrap())
                    .unwrap();
                assert_eq!(background.style.fill, Some(theme::c().sidebar));
                let guides = background
                    .children
                    .iter()
                    .filter_map(|id| session.tree().node(id))
                    .filter(|node| node.style.fill == Some(theme::c().border))
                    .collect::<Vec<_>>();
                // Top-level folders are children of the Changes section (depth one).
                assert_eq!(
                    guides.len(),
                    depth + 1,
                    "{label}: restore every ancestor guide, historical={historical}, scale={factor}"
                );
                for (level, guide) in guides.iter().enumerate() {
                    let physical = scale.physical_ui_rect(guide.layout_rect);
                    let expected_x =
                        scale.physical_value(viewport.left + 14.0 + level as f32 * 14.0) as f32;
                    assert!((physical.left - expected_x).abs() < 0.001);
                    assert!(
                        (physical.right - expected_x - 1.0).abs() < 0.001,
                        "one physical pixel wide"
                    );
                    assert!(
                        (physical.top - (folder.layout_rect.top * factor).floor().max(clip_top))
                            .abs()
                            < 0.001
                    );
                    assert!(
                        (physical.bottom - (folder.layout_rect.bottom * factor).ceil()).abs()
                            < 0.001,
                        "cover the pinned background edges without subtracting scroll twice"
                    );
                }
            }
            // Increasing offscreen files must not increase the projected UI tree.
            let nodes = session.tree().nodes().len();
            assert!(
                nodes < 500,
                "only visible rows and pinned ancestors are drawn: {nodes}"
            );
            if file_count == 10_000 {
                assert_eq!(
                    Some(nodes),
                    small_tree_nodes,
                    "guide rendering stays bounded by the viewport"
                );
            } else if factor == 1.0 {
                small_tree_nodes = Some(nodes);
            }
        }
    }
}

#[test]
fn commit_changes_hover_follows_rows_in_list_and_tree_after_scrolling() {
    use crate::ui::git::commands::{Binding, CommitChangesView, Frame};
    use crate::ui::git::state::GitPanelState;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    for grouped in [false, true] {
        let viewport = UiRect::new(0.0, 0.0, 288.0, 220.0);
        let exposed = Arc::new(Mutex::new(None));
        let output = exposed.clone();
        let view: AppView = Arc::new(move |cx| {
            let state = cx.state_with(|| {
                let mut state = GitPanelState::default();
                state.ui.tree_view = grouped;
                state
            });
            *output.lock().unwrap() = Some(state.clone());
            let store = cx.state_with(GitStoreSnapshot::default);
            let binding = Binding::new(
                state.into(),
                || Frame {
                    commit_changes: Some(CommitChangesView {
                        pane: crate::domain::identity::PaneId::new(1),
                        root: "repo".into(),
                        revision: "abc1234def".into(),
                        files: (0..40)
                            .map(|index| {
                                (
                                    format!("src/file{index:02}.rs").into(),
                                    ChangeKind::Modified,
                                )
                            })
                            .collect(),
                    }),
                    ..Default::default()
                },
                |_| true,
            );
            render(
                viewport,
                binding,
                store.into(),
                cx.focus_handle(UiId::new("commit-hover-editor")),
                cx.focus_handle(UiId::new("commit-hover-message")),
                UiId::new("commit-hover-message"),
            )
        });
        let context = ApplicationContext::empty(Default::default());
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let send = |session: &mut UiSession, point| {
            session.dispatch_input(
                InputEvent::PointerMove(PointerData::mouse(point)),
                &context,
                &lgui::window::WindowId::new("commit-hover-test"),
            );
            session.runtime().run_effects();
            let updates = session.apply_pending_updates();
            assert!(
                !updates.dirty_ids.is_empty() || updates.frame_requested,
                "changing the hovered row must request a frame, grouped={grouped}"
            );
            session.render_view(&view, viewport, UiScale::ONE);
        };
        let assert_hover = |session: &UiSession, expected: Option<&str>| {
            let mut highlighted = session
                .tree()
                .nodes()
                .iter()
                .filter(|node| {
                    node.style.fill == Some(theme::c().surface)
                        && node.semantics.as_ref().is_some_and(|s| {
                            matches!(
                                s.role,
                                SemanticRole::Button
                                    | SemanticRole::ListItem
                                    | SemanticRole::TreeItem
                            )
                        })
                })
                .filter_map(|node| node.semantics.as_ref().and_then(|s| s.name.as_deref()))
                .collect::<Vec<_>>();
            highlighted.sort_unstable();
            highlighted.dedup();
            assert_eq!(
                highlighted,
                expected.into_iter().collect::<Vec<_>>(),
                "grouped={grouped}"
            );
        };
        for label in [
            "Show src/file00.rs",
            "Show src/file01.rs",
            "Show src/file00.rs",
            "Show src/file02.rs",
        ] {
            let point = center(named(&session, label).unwrap());
            send(&mut session, point);
            assert_hover(&session, Some(label));
        }
        if grouped {
            let point = center(named(&session, "src folder").unwrap());
            send(&mut session, point);
            assert_hover(&session, Some("src folder"));
        }
        send(&mut session, Point::new(100.0, 16.0));
        assert_hover(&session, None);
        let state = exposed.lock().unwrap().clone().unwrap();
        state.update(|state| state.ui.commit_view_scroll = 6.0 * CHANGE_ROW_H);
        session.render_view(&view, viewport, UiScale::ONE);
        for label in [
            "Show src/file06.rs",
            "Show src/file07.rs",
            "Show src/file06.rs",
        ] {
            let point = center(named(&session, label).unwrap());
            assert!(viewport.contains(point));
            send(&mut session, point);
            assert_hover(&session, Some(label));
        }
        if grouped {
            let pinned_y = named(&session, "Commit changes").unwrap().bottom + CHANGE_ROW_H / 2.0;
            send(&mut session, Point::new(100.0, pinned_y));
            assert_hover(&session, Some("src folder"));
        }
        send(&mut session, Point::new(100.0, 16.0));
        assert_hover(&session, None);
    }
}

#[test]
fn a_commit_on_screen_turns_the_panel_into_its_read_only_file_list() {
    use crate::ui::git::commands::{Binding, Command, CommitChangesView, Frame};
    use crate::ui::git::state::GitPanelState;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let viewport = UiRect::new(0.0, 0.0, 288.0, 300.0);
    let (_, snapshot, _) = drawer_fixture();
    let recorded = Arc::new(Mutex::new(Vec::<String>::new()));
    let output = recorded.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = cx.state_with(GitPanelState::default);
        let fixture = snapshot.clone();
        let store = cx.state_with(move || fixture);
        let requests = output.clone();
        let shown = CommitChangesView {
            pane: crate::domain::identity::PaneId::new(1),
            root: "repo".into(),
            revision: "abc1234def".into(),
            files: vec![
                ("src/a.rs".into(), ChangeKind::Modified),
                ("src/ui/b.rs".into(), ChangeKind::Added),
            ],
        };
        let binding = Binding::new(
            state.into(),
            move || Frame {
                commit_changes: Some(shown.clone()),
                ..Default::default()
            },
            move |command| {
                if let Command::FocusCommitFile { path, .. } = command {
                    requests.lock().unwrap().push(path.display().to_string());
                }
                true
            },
        );
        render(
            viewport,
            binding,
            store.into(),
            cx.focus_handle(UiId::new("commit-view-editor")),
            cx.focus_handle(UiId::new("commit-view-commit")),
            UiId::new("commit-view-commit"),
        )
    });
    let context = ApplicationContext::empty(Default::default());
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    save_drawer_preview(&session, &context, viewport, "git-commit-view");
    // Only browsing: no commit box, no checkboxes, no discard.
    assert!(named(&session, "Commit message").is_none());
    assert!(named(&session, "Commit changes").is_some());
    let texts = text_nodes(&session);
    assert!(texts.iter().any(|value| value.starts_with("abc1234")));
    let labels = session
        .tree()
        .nodes()
        .iter()
        .filter_map(|node| node.semantics.as_ref().and_then(|s| s.name.clone()))
        .collect::<Vec<_>>();
    assert!(
        !labels.iter().any(
            |label| label.contains("commit") && label.contains("Include")
                || label.contains("Discard")
        ),
        "{labels:?}"
    );
    // A click on a file asks for its section of the diff.
    let point = center(named(&session, "Show src/a.rs").expect("file row"));
    for event in [
        InputEvent::PointerDown {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        },
        InputEvent::PointerUp {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        },
    ] {
        session.dispatch_input(
            event,
            &context,
            &lgui::window::WindowId::new("commit-view-test"),
        );
    }
    assert_eq!(*recorded.lock().unwrap(), ["src/a.rs".to_owned()]);
}

#[test]
fn drawer_filter_staging_and_multiline_commit_match_the_reference() {
    use crate::ui::git::commands::{Binding, Command, Frame};
    use crate::ui::git::state::GitPanelState;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let viewport = UiRect::new(0.0, 0.0, 288.0, 650.0);
    let (id, mut snapshot, _) = drawer_fixture();
    let paths = ["src/ui/panel.rs", "src/ui/state.rs", "docs/git.md"].map(PathBuf::from);
    let repo = Arc::make_mut(&mut snapshot.repositories)
        .get_mut(&id)
        .unwrap();
    repo.files = Arc::new(
        paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                (
                    path.clone(),
                    FileState {
                        index: if index == 1 {
                            ChangeKind::Modified
                        } else {
                            ChangeKind::Unmodified
                        },
                        worktree: if index == 1 {
                            ChangeKind::Unmodified
                        } else {
                            ChangeKind::Modified
                        },
                        ..Default::default()
                    },
                )
            })
            .collect(),
    );
    let prepared = Arc::make_mut(&mut snapshot.presentation)
        .repositories
        .get_mut(&id)
        .unwrap();
    prepared.sections = Default::default();
    prepared.sections[STAGED as usize] = vec![paths[1].clone()];
    prepared.sections[UNSTAGED as usize] = vec![paths[0].clone(), paths[2].clone()];
    prepared.dirty_count = 3;
    let exposed = Arc::new(Mutex::new(None));
    let output = exposed.clone();
    let commands = Arc::new(Mutex::new(Vec::<String>::new()));
    let captured = commands.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = cx.state_with(GitPanelState::default);
        let viewport = cx.viewport();
        let fixture = snapshot.clone();
        let store = cx.state_with(move || fixture);
        *output.lock().unwrap() = Some((state.clone(), store.clone()));
        let requests = captured.clone();
        let binding = Binding::new(state.clone().into(), Frame::default, move |command| {
            let request = match command {
                Command::StagePaths { paths } => format!("stage:{}", paths[0].display()),
                Command::UnstagePaths { paths } => format!("unstage:{}", paths[0].display()),
                Command::Commit => "commit".into(),
                Command::CommitAndPush => "commit-push".into(),
                Command::PressChange { .. } => "drag".into(),
                _ => return true,
            };
            requests.lock().unwrap().push(request);
            true
        });
        let focus = cx.focus_handle(UiId::new("drawer-test-editor"));
        let mut root = render(
            viewport,
            binding.clone(),
            store.clone().into(),
            focus.clone(),
            cx.focus_handle(UiId::new("drawer-test-commit")),
            UiId::new("drawer-test-commit"),
        );
        if let Some(menu) = state.get().ui.menu {
            root = root.child(crate::ui::git::menu::render(
                viewport,
                &menu,
                binding,
                store.into(),
                focus,
            ));
        }
        root
    });
    let context = ApplicationContext::empty(Default::default());
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, store) = exposed.lock().unwrap().clone().unwrap();
    let input_before = named(&session, "Commit message").unwrap();
    assert!(input_before.height() < 40.0);
    let send = |session: &mut UiSession, event| {
        session.dispatch_input(
            event,
            &context,
            &lgui::window::WindowId::new("drawer-design-test"),
        );
        session.runtime().run_effects();
        let updates = session.apply_pending_updates();
        let handlers = updates
            .focus_events
            .iter()
            .flat_map(|event| session.tree().handler_events(event))
            .collect::<Vec<_>>();
        for event in handlers {
            dispatch_event_handlers(
                &event,
                &context,
                &lgui::window::WindowId::new("drawer-design-test"),
            );
        }
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let activate = |session: &mut UiSession, name: &str| {
        let point = center(named(session, name).unwrap_or_else(|| panic!("Missing {name}")));
        for event in [
            InputEvent::PointerDown {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
        ] {
            send(session, event);
        }
    };
    // The boxes choose what is committed and run no Git command.
    activate(&mut session, "Leave out of commit src/ui/panel.rs");
    assert!(commands.lock().unwrap().is_empty());
    assert_eq!(
        state
            .get()
            .ui
            .commit_selection
            .choice(std::path::Path::new("src/ui/panel.rs"), false),
        crate::features::git::commit_selection::CommitChoice::Excluded
    );
    activate(&mut session, "Include in commit src/ui/panel.rs");
    assert!(
        state
            .get()
            .ui
            .commit_selection
            .targets([(std::path::Path::new("src/ui/panel.rs"), false)].into_iter())
            .whole
            == [PathBuf::from("src/ui/panel.rs")]
    );
    // The header's controls act on their own and never collapse the section.
    let grouped = state.get().ui.tree_view;
    activate(
        &mut session,
        if grouped {
            "View as List"
        } else {
            "Group by Folder"
        },
    );
    assert_ne!(state.get().ui.tree_view, grouped);
    assert!(
        !state
            .get()
            .ui
            .collapsed_sections
            .contains(&crate::ui::git::panel::CHANGES)
    );
    activate(&mut session, "Changes");
    assert!(
        state
            .get()
            .ui
            .collapsed_sections
            .contains(&crate::ui::git::panel::CHANGES)
    );
    activate(&mut session, "Changes");
    assert!(
        !state
            .get()
            .ui
            .collapsed_sections
            .contains(&crate::ui::git::panel::CHANGES)
    );
    activate(&mut session, "Commit message");
    send(
        &mut session,
        InputEvent::TextInput("feat: Git drawer".into()),
    );
    send(
        &mut session,
        InputEvent::Keyboard(KeyboardEvent {
            key: LogicalKey::Named(NamedKey::Enter),
            state: KeyState::Down,
            ..Default::default()
        }),
    );
    send(&mut session, InputEvent::TextInput("正文说明".into()));
    assert!(named(&session, "Commit message").unwrap().height() >= 50.0);
    assert_eq!(
        state.get().ui.commit_input.text(),
        "feat: Git drawer\n正文说明"
    );
    assert!(
        !commands
            .lock()
            .unwrap()
            .iter()
            .any(|command| command == "commit")
    );
    let input_node = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some("Commit message")
        })
        .unwrap();
    assert!(input_node.semantics.as_ref().unwrap().state.multiline);
    save_drawer_preview(&session, &context, viewport, "git-drawer-aligned");
    activate(&mut session, "Commit changes");
    assert_eq!(commands.lock().unwrap().last().unwrap(), "commit");
    activate(&mut session, "Commit options");
    activate(&mut session, "Commit and Push");
    assert_eq!(commands.lock().unwrap().last().unwrap(), "commit-push");
    state.update(|app| {
        app.ui.menu = None;
        app.ui.commit_input.clear();
        // An empty message with focus keeps the box and its disabled button.
        app.ui.commit_input.focused = true;
    });
    session.render_view(&view, viewport, UiScale::ONE);
    let button = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some("Commit changes")
        })
        .unwrap();
    assert!(button.semantics.as_ref().unwrap().state.disabled);
    let before = commands.lock().unwrap().len();
    activate(&mut session, "Commit changes");
    assert_eq!(commands.lock().unwrap().len(), before);
    state.update(|app| app.ui.commit_amend = true);
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(crate::ui::git::drawer::commit_reason(&state.get(), &store.get()).is_none());
    save_drawer_preview(&session, &context, viewport, "git-drawer-amend");
    let narrow = UiRect::new(0.0, 0.0, 160.0, 650.0);
    session.render_view(&view, narrow, UiScale::ONE);
    assert!(named(&session, "Commit options").unwrap().right <= narrow.right);
    assert!(named(&session, "Commit message").unwrap().right <= narrow.right);
    save_drawer_preview(&session, &context, narrow, "git-drawer-narrow");
}
