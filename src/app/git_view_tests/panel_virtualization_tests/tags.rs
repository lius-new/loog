use super::*;

#[test]
fn tag_hover_card_shows_metadata_and_stays_inside_the_viewport() {
    use crate::ui::git::{
        commands::{Binding, Command, Frame},
        state::GitPanelState,
        tag_card,
    };
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;
    let viewport = UiRect::new(0.0, 0.0, 900.0, 600.0);
    let drawer = UiRect::new(600.0, 0.0, 900.0, 300.0);
    let panel_rect = UiRect::new(600.0, 300.0, 900.0, 600.0);
    let tag = TagInfo {
        name: "releases/v2.0".into(),
        commit: Some("abc0123456789".into()),
    };
    let repository = RepositorySnapshot {
        id: RepositoryId(1),
        worktree_root: "repo".into(),
        git_dir: "repo/.git".into(),
        common_dir: "repo/.git".into(),
        head: HeadState::Branch("main".into()),
        head_oid: Some("abc0123456789".into()),
        upstream: None,
        ahead: 0,
        behind: 0,
        files: Default::default(),
        ignored: Default::default(),
        repository_state: RepositoryState::Normal,
        operation_step: None,
        stashes: Default::default(),
        worktrees: Default::default(),
        tags: Arc::new(vec![tag.clone()]),
        features: Default::default(),
        generation: 0,
    };
    let details = TagDetails {
        target: "abc0123456789".into(),
        target_kind: "commit".into(),
        annotation: Some(TagAnnotation {
            tagger: "Release Author".into(),
            email: "release@example.com".into(),
            date: "2026-10-15 13:00".into(),
            message: "Release editor improvements\n包含标签面板和提交轨道。".into(),
        }),
        commit: Some(CommitDetails {
            author: "Commit Author".into(),
            author_email: "dev@example.com".into(),
            date: "2026-10-15 12:00".into(),
            message: "Improve Git drawer".into(),
            files_changed: 3,
            insertions: 21,
            deletions: 4,
        }),
    };
    let exposed = Arc::new(Mutex::new(None::<State<GitPanelState>>));
    let output = exposed.clone();
    let source_tag = tag.clone();
    let view: AppView = Arc::new(move |cx| {
        let viewport = cx.viewport();
        let state = cx.state_with(|| {
            let mut app = GitPanelState::default();
            app.ui.select_panel_tab(TAGS);
            app
        });
        *output.lock().unwrap() = Some(state.clone());
        let store = cx.state_with(|| GitStoreSnapshot {
            active_repository: Some(repository.id),
            repositories: Arc::new([(repository.id, repository.clone())].into_iter().collect()),
            ..Default::default()
        });
        let target = state.clone();
        let tag = source_tag.clone();
        let details = details.clone();
        let binding = Binding::new(state.clone().into(), Frame::default, move |command| {
            if let Command::HoverTag { root, name, anchor } = command {
                assert_eq!(root, PathBuf::from("repo"));
                assert_eq!(name, tag.name);
                target.update(|app| {
                    app.ui.tag_card = Some(TagCard {
                        repository: root,
                        tag: tag.clone(),
                        anchor,
                        details: Ok(details.clone()),
                    })
                });
            }
            true
        });
        let mut root = panel(viewport, VisualStyle::filled(theme::c().bg)).child(render(
            drawer,
            binding.clone(),
            store.clone().into(),
            cx.focus_handle(UiId::new("tag-hover-editor")),
            cx.focus_handle(UiId::new("tag-hover-commit")),
            UiId::new("tag-hover-commit"),
        ));
        root = root.child(crate::ui::git::workbench::render(
            panel_rect,
            binding.clone(),
            store.clone().into(),
            cx.focus_handle(UiId::new("tag-hover-editor")),
        ));
        if let Some(card) = tag_card::render(viewport, &state.get(), &repository) {
            root = root.child(card);
        }
        root
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    assert!(state.get().ui.tag_card.is_none());
    let row = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some("Tag: releases/v2.0")
        })
        .unwrap();
    let rect = session.tree().hit_for_id(&row.id).unwrap().rect;
    session.dispatch_input(
        InputEvent::PointerMove(PointerData::mouse(Point::new(
            rect.left + 40.0,
            rect.top + ROW_H / 2.0,
        ))),
        &context,
        &lgui::window::WindowId::new("tag-hover-test"),
    );
    session.render_view(&view, viewport, UiScale::ONE);
    for expected in [
        "releases/v2.0",
        "Annotated tag",
        "Release Author",
        "Commit Author",
        "Improve Git drawer",
    ] {
        assert!(
            session
                .tree()
                .nodes()
                .iter()
                .any(|node| node.text.as_deref() == Some(expected)),
            "Missing {expected}"
        );
    }
    let card_bounds = |session: &UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some("Tag details")
            })
            .unwrap()
            .layout_rect
    };
    let bounds = card_bounds(&session);
    assert!(
        bounds.left >= viewport.left
            && bounds.right <= viewport.right
            && bounds.top >= viewport.top
            && bounds.bottom <= viewport.bottom
    );
    save_drawer_preview(&session, &context, viewport, "git-tag-hover-annotated");
    state.update(|app| {
        let details = app.ui.tag_card.as_mut().unwrap().details.as_mut().unwrap();
        details.annotation = None;
        details.commit.as_mut().unwrap().message =
            "A long commit message with many lines.\n".repeat(60);
    });
    session.render_view(&view, UiRect::new(0.0, 0.0, 900.0, 280.0), UiScale::ONE);
    assert!(card_bounds(&session).bottom <= 280.0);
    assert!(
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("Lightweight tag"))
    );
    state.update(|app| ScrollRegion::Details.set_scroll(app, 10.0));
    assert!(state.get().ui.tag_card.is_none());
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(!session.tree().nodes().iter().any(|node| {
        node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some("Tag details")
    }));
}

#[test]
fn branch_and_commit_actions_create_tags_and_tag_menu_deletes_through_the_dialogs() {
    use crate::ui::components::state_access::StateAccess;
    use crate::ui::git::{
        commands::{Binding, Command, Frame},
        confirm, menu,
    };
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;
    let viewport = UiRect::new(0.0, 0.0, 640.0, 480.0);
    let requests = Arc::new(Mutex::new(Vec::<(String, PathBuf, String)>::new()));
    let captured = requests.clone();
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.git.ui.select_panel_tab(TAGS);
            app.git.model.set_history(GitHistory {
                repository: "repo".into(),
                head: Some("abc00000".into()),
                commits: Ok(vec![CommitSummary {
                    oid: "fed00000".into(),
                    parents: Vec::new(),
                    author: "Author".into(),
                    author_email: "author@example.com".into(),
                    timestamp: 0,
                    subject: "Earlier change".into(),
                    decorations: Vec::new(),
                }]),
            });
            app
        }));
        let store = cx.state_with(|| {
            let repository = RepositorySnapshot {
                id: RepositoryId(1),
                worktree_root: "repo".into(),
                git_dir: "repo/.git".into(),
                common_dir: "repo/.git".into(),
                head: HeadState::Branch("main".into()),
                head_oid: Some("abc00000".into()),
                upstream: None,
                ahead: 0,
                behind: 0,
                files: Default::default(),
                ignored: Default::default(),
                repository_state: RepositoryState::Normal,
                operation_step: None,
                stashes: Default::default(),
                worktrees: Default::default(),
                tags: Arc::new(vec![TagInfo {
                    name: "v1.0".into(),
                    commit: Some("abc00000".into()),
                }]),
                features: Default::default(),
                generation: 0,
            };
            GitStoreSnapshot {
                repositories: Arc::new([(repository.id, repository)].into_iter().collect()),
                active_repository: Some(RepositoryId(1)),
                ..Default::default()
            }
        });
        *output.lock().unwrap() = Some(state.clone());
        let dispatch_state = state.clone();
        let dispatch_store = store.clone();
        let captured = captured.clone();
        let binding = Binding::new(
            StateAccess::project(state.model(), |app| &app.git, |app| &mut app.git),
            Frame::default,
            move |command| match command {
                Command::CreateTag { root, name, target } => {
                    assert_eq!(
                        target,
                        if name == "releases/previous" {
                            "fed00000"
                        } else {
                            "def00000"
                        },
                        "Use the selected source commit instead of HEAD"
                    );
                    captured.lock().unwrap().push(("create".into(), root, name));
                    true
                }
                Command::DeleteTag { root, name } => {
                    captured.lock().unwrap().push(("delete".into(), root, name));
                    true
                }
                Command::OpenCommitChanges { .. } => {
                    panic!("Right-click must not open commit changes")
                }
                Command::Checkout { .. } => panic!("Creating a tag must not switch branches"),
                command => crate::app::git_view::run(&dispatch_state, &dispatch_store, command),
            },
        );
        let focus = cx.focus_handle(UiId::new("tag-menu-editor"));
        let input_focus = cx.focus_handle(UiId::new(confirm::TAG_INPUT_ID));
        let create_open =
            state.get().git.ui.confirm.as_ref().is_some_and(|confirm| {
                matches!(confirm.action, GitConfirmAction::CreateTag { .. })
            });
        let mounted = input_focus.clone();
        cx.use_effect(create_open, move || {
            if create_open {
                mounted.focus();
            }
        });
        let mut root = render(
            UiRect::new(0.0, 0.0, viewport.right, viewport.height() / 2.0),
            binding.clone(),
            store.clone().into(),
            focus.clone(),
            cx.focus_handle(UiId::new("tag-menu-commit")),
            UiId::new("tag-menu-commit"),
        )
        .child(crate::ui::git::workbench::render(
            UiRect::new(
                0.0,
                viewport.height() / 2.0,
                viewport.right,
                viewport.bottom,
            ),
            binding.clone(),
            store.clone().into(),
            focus.clone(),
        ));
        if let Some(picker) = state.get().git.ui.branch_picker {
            root = root.child(crate::ui::git::branch_picker::render(
                viewport,
                crate::ui::git::branch_picker::Placement {
                    edge: 24.0,
                    above: false,
                },
                &picker,
                state.get().git.ui.branch_picker_input.text(),
                binding.clone(),
                store.clone().into(),
                crate::ui::git::branch_picker::PickerField {
                    focus: cx.focus_handle(UiId::new("tag-test-branch-input")),
                    id: UiId::new("tag-test-branch-input"),
                },
            ));
        }
        if let Some(menu) = state.get().git.ui.menu {
            root = root.child(menu::render(
                viewport,
                &menu,
                binding.clone(),
                store.clone().into(),
                focus,
            ));
        }
        if let Some(confirm) = state.get().git.ui.confirm {
            root = root.child(confirm::render(
                viewport,
                &confirm,
                binding,
                store.clone().into(),
                UiId::new("tag-menu-dialog"),
                input_focus,
            ));
        }
        root
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let rect = |session: &UiSession, name: &str| {
        let node = session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name)
                    || node.text.as_deref() == Some(name)
            })
            .unwrap_or_else(|| panic!("Missing {name}"));
        session.tree().hit_for_id(&node.id).unwrap().rect
    };
    let send = |session: &mut UiSession, input| {
        session.dispatch_input(
            input,
            &context,
            &lgui::window::WindowId::new("tag-menu-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let click = |session: &mut UiSession, name: &str, button| {
        let rect = rect(session, name);
        let point =
            PointerData::mouse(Point::new(rect.left + 12.0, (rect.top + rect.bottom) / 2.0));
        send(
            session,
            InputEvent::PointerDown {
                pointer: point,
                button,
            },
        );
        send(
            session,
            InputEvent::PointerUp {
                pointer: point,
                button,
            },
        );
    };
    assert!(
        !session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("New Tag")),
        "Tag creation belongs to the branch picker"
    );
    state.update(|app| {
        app.git.ui.branch_picker = Some(crate::ui::git::branch_picker::BranchPicker {
            repository: "repo".into(),
            repository_name: "repo".into(),
            anchor_x: 8.0,
            listing: BranchListing::Ready {
                branches: vec![BranchInfo {
                    name: "feature/release".into(),
                    remote: false,
                    current: false,
                    oid: "def00000".into(),
                    upstream: None,
                    worktree_path: None,
                }]
                .into(),
                worktrees: Arc::from([]),
            },
            collapsed_worktrees: Default::default(),
            selected: 0,
            scroll: 0.0,
            query: String::new(),
            sequence: 1,
            restore_terminal: false,
            non_primary_press: false,
        });
    });
    session.render_view(&view, viewport, UiScale::ONE);
    save_drawer_preview(&session, &context, viewport, "git-branch-new-tag-action");
    click(&mut session, "feature/release", PointerButton::Right);
    assert!(state.get().git.ui.branch_picker.is_some());
    click(&mut session, "New Tag", PointerButton::Right);
    assert!(state.get().git.ui.branch_picker.is_some());
    assert!(state.get().git.ui.confirm.is_none());
    click(&mut session, "New Tag", PointerButton::Left);
    assert!(!state.get().git.ui.collapsed_sections.contains(&TAGS));
    assert!(state.get().git.ui.branch_picker.is_none());
    assert!(
        matches!(
            state.get().git.ui.confirm.map(|confirm| confirm.action),
            Some(GitConfirmAction::CreateTag { .. })
        ),
        "The branch action must open its dialog"
    );
    assert!(
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("feature/release (def00000)"))
    );
    let focus_input = |session: &mut UiSession| {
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
                &lgui::window::WindowId::new("tag-menu-test"),
            );
        }
        session.render_view(&view, viewport, UiScale::ONE);
    };
    focus_input(&mut session);
    assert!(
        state.get().git.ui.tag_input.focused,
        "Focused node: {:?}",
        session.runtime().interaction_state().focused
    );
    // Invalid names keep the form open and never issue a write request.
    send(&mut session, InputEvent::TextInput("bad name".into()));
    click(&mut session, "Create", PointerButton::Left);
    assert!(state.get().git.ui.confirm.is_some());
    assert!(requests.lock().unwrap().is_empty());
    state.update(|app| app.git.ui.tag_input.set_text("releases/v2.0"));
    session.render_view(&view, viewport, UiScale::ONE);
    save_drawer_preview(&session, &context, viewport, "git-tag-create-dialog");
    click(&mut session, "Create", PointerButton::Left);
    assert!(state.get().git.ui.confirm.is_none());
    assert_eq!(
        *requests.lock().unwrap(),
        vec![("create".into(), "repo".into(), "releases/v2.0".into())]
    );
    state.update(|app| app.git.ui.select_panel_tab(HISTORY));
    session.render_view(&view, viewport, UiScale::ONE);
    click(&mut session, "Earlier change", PointerButton::Right);
    assert!(
        matches!(state.get().git.ui.menu.unwrap().target, GitMenuTarget::HistoryCommit { oid, .. } if oid == "fed00000")
    );
    save_drawer_preview(&session, &context, viewport, "git-commit-new-tag-menu");
    click(&mut session, "New Tag…", PointerButton::Left);
    assert!(
        matches!(state.get().git.ui.confirm.unwrap().action, GitConfirmAction::CreateTag { branch: None, target, .. } if target == "fed00000")
    );
    assert!(
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("Commit"))
    );
    assert!(
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("fed00000"))
    );
    focus_input(&mut session);
    send(
        &mut session,
        InputEvent::TextInput("releases/previous".into()),
    );
    save_drawer_preview(&session, &context, viewport, "git-commit-new-tag-dialog");
    click(&mut session, "Create", PointerButton::Left);
    assert!(state.get().git.ui.confirm.is_none());
    assert_eq!(
        requests.lock().unwrap().last().unwrap(),
        &("create".into(), "repo".into(), "releases/previous".into())
    );
    assert_eq!(requests.lock().unwrap().len(), 2);
    state.update(|app| app.git.ui.select_panel_tab(TAGS));
    session.render_view(&view, viewport, UiScale::ONE);
    click(&mut session, "Tag: v1.0", PointerButton::Right);
    assert!(
        matches!(state.get().git.ui.menu.unwrap().target, GitMenuTarget::Tags { name, .. } if name == "v1.0")
    );
    let entries = menu::entries(
        &state.get().git.ui.menu.unwrap().target,
        &state.get().git,
        &GitStoreSnapshot::default(),
    );
    assert_eq!(entries.len(), 3);
    assert!(
        matches!(&entries[0], menu::Entry::Item { label, .. } if label == "Push Tag to Remote…")
    );
    assert!(matches!(&entries[2], menu::Entry::Item { label, .. } if label == "Delete Tag…"));
    save_drawer_preview(&session, &context, viewport, "git-tag-context-menu");
    click(&mut session, "Delete Tag…", PointerButton::Left);
    click(&mut session, "Cancel", PointerButton::Left);
    assert_eq!(requests.lock().unwrap().len(), 2);
    click(&mut session, "Tag: v1.0", PointerButton::Right);
    click(&mut session, "Delete Tag…", PointerButton::Left);
    save_drawer_preview(&session, &context, viewport, "git-tag-delete-dialog");
    click(&mut session, "Delete", PointerButton::Left);
    assert_eq!(
        requests.lock().unwrap().last().unwrap(),
        &("delete".into(), "repo".into(), "v1.0".into())
    );
}

#[test]
fn tag_push_menu_selects_the_exact_remote_and_tag() {
    use crate::ui::git::{
        commands::{Binding, Command, Frame},
        menu,
        state::GitPanelState,
    };
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;
    let viewport = UiRect::new(0.0, 0.0, 420.0, 260.0);
    let requests = Arc::new(Mutex::new(Vec::<(PathBuf, String, String)>::new()));
    let captured = requests.clone();
    let exposed = Arc::new(Mutex::new(None::<State<GitPanelState>>));
    let output = exposed.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = cx.state_with(|| {
            let mut app = GitPanelState::default();
            app.ui.menu = Some(GitMenu {
                pos: (24.0, 24.0),
                target: GitMenuTarget::Tags {
                    repository: "repo".into(),
                    name: "releases/v1".into(),
                },
                hover: None,
            });
            app
        });
        *output.lock().unwrap() = Some(state.clone());
        let target = state.clone();
        let captured = captured.clone();
        let binding = Binding::new(state.clone().into(), Frame::default, move |command| {
            match command {
                Command::RequestPushTag { root, name, pos } => target.update(|app| {
                    app.ui.menu = Some(GitMenu {
                        pos,
                        target: GitMenuTarget::TagPushRemotes {
                            repository: root,
                            name,
                            request: 7,
                            remotes: None,
                        },
                        hover: None,
                    });
                }),
                Command::PushTag { root, name, remote } => {
                    captured.lock().unwrap().push((root, name, remote))
                }
                _ => panic!("Unexpected tag push menu command"),
            }
            true
        });
        let store = cx.state_with(GitStoreSnapshot::default);
        let mut root = panel(viewport, VisualStyle::filled(theme::c().bg));
        if let Some(menu) = state.get().ui.menu {
            root = root.child(menu::render(
                viewport,
                &menu,
                binding,
                store.into(),
                cx.focus_handle(UiId::new("tag-push-editor")),
            ));
        }
        root
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let click = |session: &mut UiSession, label: &str| {
        let node = session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.text.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("Missing menu entry {label}"));
        let rect = session.tree().hit_for_id(&node.id).unwrap().rect;
        let pointer =
            PointerData::mouse(Point::new(rect.left + 12.0, (rect.top + rect.bottom) / 2.0));
        for input in [
            InputEvent::PointerDown {
                pointer,
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer,
                button: PointerButton::Left,
            },
        ] {
            session.dispatch_input(
                input,
                &context,
                &lgui::window::WindowId::new("tag-push-menu-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        }
    };
    click(&mut session, "Push Tag to Remote…");
    assert!(
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("Loading remotes…"))
    );
    assert!(requests.lock().unwrap().is_empty());
    state.update(|app| {
        let menu = app.ui.menu.as_mut().unwrap();
        assert!(!menu.finish_tag_remotes(6, Ok(vec!["stale".into()])));
        assert!(menu.finish_tag_remotes(7, Ok(vec!["origin".into(), "upstream".into()])));
    });
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("Push to origin"))
    );
    save_drawer_preview(&session, &context, viewport, "git-tag-push-remotes");
    click(&mut session, "Push to upstream");
    assert!(state.get().ui.menu.is_none());
    assert_eq!(
        *requests.lock().unwrap(),
        vec![("repo".into(), "releases/v1".into(), "upstream".into())]
    );
}

#[test]
fn tag_left_click_does_not_open_commit_changes() {
    use crate::ui::git::commands::{Binding, Command, Frame};
    use crate::ui::git::state::GitPanelState;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    let viewport = UiRect::new(0.0, 0.0, 180.0, 80.0);
    let view: AppView = Arc::new(move |cx| {
        let state = cx.state_with(GitPanelState::default);
        let captured = captured.clone();
        let binding = Binding::new(state.into(), Frame::default, move |command| {
            if let Command::OpenCommitChanges { root, oid, focus } = command {
                captured.lock().unwrap().push((root, oid, focus));
            }
            true
        });
        let mut rows = panel(viewport, VisualStyle::default());
        for (index, tag) in [
            TagInfo {
                name: "releases/very-long-release-name".into(),
                commit: Some("resolved-commit".into()),
            },
            TagInfo {
                name: "tree".into(),
                commit: None,
            },
        ]
        .iter()
        .enumerate()
        {
            rows = rows.child(tag_row(
                UiRect::new(
                    0.0,
                    index as f32 * ROW_H,
                    viewport.right,
                    (index + 1) as f32 * ROW_H,
                ),
                tag,
                false,
                std::path::Path::new("repo"),
                &binding,
            ));
        }
        rows
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let tag = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.semantics.as_ref().is_some_and(|semantics| {
                semantics.name.as_deref() == Some("Tag: releases/very-long-release-name")
            })
        })
        .unwrap();
    assert_eq!(tag.semantics.as_ref().unwrap().role, SemanticRole::Label);
    let tree_tag = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.semantics
                .as_ref()
                .is_some_and(|semantics| semantics.name.as_deref() == Some("Tag: tree"))
        })
        .unwrap();
    assert_eq!(
        tree_tag.semantics.as_ref().unwrap().role,
        SemanticRole::Label
    );
    let context = ApplicationContext::empty(Default::default());
    for y in [ROW_H / 2.0, ROW_H * 1.5] {
        let point = PointerData::mouse(Point::new(40.0, y));
        for input in [
            InputEvent::PointerDown {
                pointer: point,
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer: point,
                button: PointerButton::Left,
            },
        ] {
            session.dispatch_input(
                input,
                &context,
                &lgui::window::WindowId::new("tag-row-test"),
            );
        }
    }
    assert!(requests.lock().unwrap().is_empty());
}

#[test]
fn history_loads_at_the_bottom_without_a_loading_row_or_scroll_jump() {
    use crate::features::git::model::HistoryRequest;
    use crate::ui::git::commands::{Binding, Command, Frame};
    use crate::ui::git::state::GitPanelState;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    fn page(start: usize, end: usize) -> Vec<CommitSummary> {
        (start..end)
            .map(|index| CommitSummary {
                oid: format!("commit-{index}"),
                parents: Vec::new(),
                author: "author".into(),
                author_email: "author@example.com".into(),
                timestamp: 0,
                subject: format!("Commit {index}"),
                decorations: Vec::new(),
            })
            .collect()
    }

    for drag_scrollbar in [false, true] {
        let viewport = UiRect::new(0.0, 0.0, 300.0, 180.0);
        let requests = Arc::new(Mutex::new(Vec::<HistoryRequest>::new()));
        let captured = requests.clone();
        let exposed = Arc::new(Mutex::new(None::<State<GitPanelState>>));
        let output = exposed.clone();
        let view: AppView = Arc::new(move |cx| {
            let state = cx.state_with(|| {
                let mut app = GitPanelState::default();
                app.ui.hovered = true;
                app.ui.scroll_hover = Some(ScrollRegion::Details);
                app.ui.collapsed_sections.remove(&HISTORY);
                let request = app
                    .model
                    .begin_history("repo".into(), Some("head".into()))
                    .unwrap();
                app.model.finish_history_page(&request, Ok(page(0, 51)));
                app
            });
            *output.lock().unwrap() = Some(state.clone());
            let target = state.clone();
            let captured = captured.clone();
            let binding = Binding::new(state.clone().into(), Frame::default, move |command| {
                if let Command::LoadMoreHistory { root } = command {
                    target.try_update(|app| {
                        if let Some(request) = app.model.begin_history_page(&root) {
                            captured.lock().unwrap().push(request);
                        }
                        false
                    });
                }
                true
            });
            let app = state.get();
            let commits = app.model.history().unwrap().commits.as_ref().unwrap();
            let content = commits
                .iter()
                .enumerate()
                .map(|(index, commit)| {
                    Element::from(lgui::prelude::text(
                        UiRect::new(0.0, index as f32 * ROW_H, 280.0, (index + 1) as f32 * ROW_H),
                        commit.subject.clone(),
                        theme::mono(theme::c().text, theme::SMALL),
                    ))
                    .key(commit.oid.clone())
                })
                .collect();
            let bottom = commits.len() as f32 * ROW_H;
            scroll_region(
                viewport,
                content,
                bottom,
                app.ui.details_scroll,
                bottom - viewport.height(),
                binding,
                ScrollRegion::Details,
            )
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        let context = ApplicationContext::empty(Default::default());
        let send = |session: &mut UiSession, input| {
            session.dispatch_input(
                input,
                &context,
                &lgui::window::WindowId::new("history-pagination-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        };
        let wheel = |y| InputEvent::Wheel {
            point: Point::new(100.0, 100.0),
            delta: WheelDelta::pixels(0.0, y),
        };
        send(&mut session, wheel(-20.0));
        assert!(requests.lock().unwrap().is_empty());
        if drag_scrollbar {
            let point = PointerData::mouse(Point::new(viewport.right - 6.0, 12.0));
            send(
                &mut session,
                InputEvent::PointerDown {
                    pointer: point,
                    button: PointerButton::Left,
                },
            );
            let bottom = PointerData::mouse(Point::new(viewport.right - 6.0, 175.0));
            send(&mut session, InputEvent::PointerMove(bottom));
            send(
                &mut session,
                InputEvent::PointerUp {
                    pointer: bottom,
                    button: PointerButton::Left,
                },
            );
        } else {
            send(&mut session, wheel(-10_000.0));
        }
        assert_eq!(requests.lock().unwrap().len(), 1);
        let scroll = state.get().ui.details_scroll;
        let last_rect = |session: &UiSession| {
            let node = session
                .tree()
                .nodes()
                .iter()
                .find(|node| node.text.as_deref() == Some("Commit 49"))
                .unwrap();
            session.tree().hit_for_id(&node.id).unwrap().rect
        };
        let before = last_rect(&session);
        let node_count = session.tree().nodes().len();
        send(&mut session, wheel(-10_000.0));
        assert_eq!(requests.lock().unwrap().len(), 1);
        assert_eq!(session.tree().nodes().len(), node_count);
        let request = requests.lock().unwrap()[0].clone();
        state.update(|app| {
            app.model.finish_history_page(&request, Ok(page(50, 101)));
        });
        session.render_view(&view, viewport, UiScale::ONE);
        assert_eq!(state.get().ui.details_scroll, scroll);
        assert_eq!(last_rect(&session), before);
        state.update(|app| {
            app.ui.collapsed_sections.insert(HISTORY);
        });
        send(&mut session, wheel(-10_000.0));
        assert_eq!(requests.lock().unwrap().len(), 1);
        state.update(|app| {
            app.ui.collapsed_sections.remove(&HISTORY);
        });
        send(&mut session, wheel(-10_000.0));
        assert_eq!(requests.lock().unwrap().len(), 2);
        let request = requests.lock().unwrap()[1].clone();
        state.update(|app| {
            app.model.finish_history_page(&request, Ok(page(100, 103)));
        });
        send(&mut session, wheel(-10_000.0));
        assert_eq!(requests.lock().unwrap().len(), 2);
        assert_eq!(
            state
                .get()
                .model
                .history()
                .unwrap()
                .commits
                .as_ref()
                .unwrap()
                .len(),
            103
        );
        assert!(!session.tree().nodes().iter().any(|node| {
            node.text
                .as_deref()
                .is_some_and(|label| label.contains("Loading"))
        }));
    }
}
