use super::*;

#[test]
fn the_submit_menu_offers_only_the_way_out_during_an_operation() {
    use crate::ui::git::menu::{Entry, GitMenuTarget, entries};
    use crate::ui::git::state::GitPanelState;
    let (id, mut snapshot, _) = drawer_fixture();
    let labels = |snapshot: &GitStoreSnapshot| {
        entries(&GitMenuTarget::Submit, &GitPanelState::default(), snapshot)
            .into_iter()
            .map(|entry| match entry {
                Entry::Item { label, .. } => label,
                Entry::Message(message) => message,
                Entry::Separator => "-".to_owned(),
            })
            .collect::<Vec<_>>()
    };
    assert!(labels(&snapshot).contains(&"Commit and Push".to_owned()));
    for (state, expected) in [
        (RepositoryState::RebaseInProgress, "Abort Rebase"),
        (RepositoryState::MergeInProgress, "Abort Merge"),
        (RepositoryState::Bisecting, "End Bisect"),
    ] {
        Arc::make_mut(&mut snapshot.repositories)
            .get_mut(&id)
            .unwrap()
            .repository_state = state;
        assert_eq!(labels(&snapshot), [expected]);
    }
}

#[test]
fn an_unfinished_operation_replaces_the_commit_form_with_its_status() {
    use crate::features::git::ConflictKind;
    use lgui::application::ApplicationContext;
    use lgui::session::UiSession;
    let viewport = UiRect::new(0.0, 0.0, 340.0, 600.0);
    let (id, snapshot, history) = drawer_fixture();
    let exposed = Arc::new(std::sync::Mutex::new(None));
    let view = render_view(viewport, None, snapshot, history, |_| {}, exposed.clone());
    let context = ApplicationContext::empty(Default::default());
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    let (_, store) = {
        session.render_view(&view, viewport, UiScale::ONE);
        exposed.lock().unwrap().clone().unwrap()
    };
    let disabled = |session: &UiSession, name: &str| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.semantics
                    .as_ref()
                    .and_then(|semantics| semantics.name.as_deref())
                    == Some(name)
            })
            .and_then(|node| node.semantics.as_ref())
            .map(|semantics| semantics.state.disabled)
    };
    let conflicted = PathBuf::from("src/file00000.rs");
    store.update(|snapshot| {
        let repository = Arc::make_mut(&mut snapshot.repositories)
            .get_mut(&id)
            .unwrap();
        repository.repository_state = RepositoryState::RebaseInProgress;
        repository.operation_step = Some((1, 2));
        Arc::make_mut(&mut repository.files)
            .get_mut(&conflicted)
            .unwrap()
            .conflict = Some(ConflictKind::BothModified);
    });
    session.render_view(&view, viewport, UiScale::ONE);

    save_drawer_preview(&session, &context, viewport, "git-operation-conflicts");
    // Nothing at the top; the form's place reports the operation.
    let texts = text_nodes(&session);
    assert!(!texts.iter().any(|value| value == "REBASING 1/2"));
    assert!(texts.contains(&"Rebasing 1/2".to_owned()), "{texts:?}");
    assert!(named(&session, "Commit message").is_none());
    assert!(named(&session, "Commit changes").is_none());
    assert!(named(&session, "Amend last commit").is_none());
    // The button is Continue, waiting for the conflict.
    assert_eq!(disabled(&session, "Continue Rebase"), Some(true));

    store.update(|snapshot| {
        let repository = Arc::make_mut(&mut snapshot.repositories)
            .get_mut(&id)
            .unwrap();
        Arc::make_mut(&mut repository.files)
            .get_mut(&conflicted)
            .unwrap()
            .conflict = None;
    });
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(disabled(&session, "Continue Rebase"), Some(false));
    save_drawer_preview(&session, &context, viewport, "git-operation-ready");

    // A bisect is ended, not continued.
    store.update(|snapshot| {
        Arc::make_mut(&mut snapshot.repositories)
            .get_mut(&id)
            .unwrap()
            .repository_state = RepositoryState::Bisecting;
    });
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(disabled(&session, "End Bisect"), Some(false));
    assert!(named(&session, "Continue Rebase").is_none());
}

#[test]
fn the_drawer_keeps_changes_and_the_commit_form_without_bottom_sections() {
    use lgui::application::ApplicationContext;
    use lgui::session::UiSession;
    let viewport = UiRect::new(0.0, 0.0, 340.0, 600.0);
    let (id, mut snapshot, history) = drawer_fixture();
    // A tracked branch can have both incoming and outgoing commits.
    let repository = Arc::make_mut(&mut snapshot.repositories)
        .get_mut(&id)
        .unwrap();
    repository.upstream = Some(crate::features::git::UpstreamState {
        name: "origin/main".into(),
    });
    repository.ahead = 3;
    repository.behind = 2;
    let exposed = Arc::new(std::sync::Mutex::new(None));
    let view = render_view(viewport, None, snapshot, history, |_| {}, exposed.clone());
    let context = ApplicationContext::empty(Default::default());
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    for section in ["COMMITS", "TAGS", "STASHES", "WORKTREES"] {
        assert!(
            named(&session, section).is_none(),
            "{section} belongs to the Git panel"
        );
    }
    assert!(named(&session, "Changes").is_some());
    // Idle, the commit form is one quiet line with no button.
    let idle = named(&session, "Commit message").unwrap();
    assert!(idle.height() < 40.0 && idle.bottom <= viewport.bottom - 8.0);
    assert!(
        text_nodes(&session).contains(&"Write a commit message…".to_owned()),
        "{:?}",
        text_nodes(&session)
    );
    save_drawer_preview(&session, &context, viewport, "git-drawer-idle");
    assert!(named(&session, "Commit changes").is_none());
    // A message opens the box and its button, still at the bottom below a long change list.
    let (state, store) = exposed.lock().unwrap().clone().unwrap();
    state.update(|app| app.git.ui.commit_input.set_text("feat"));
    session.render_view(&view, viewport, UiScale::ONE);
    // The Changes header stays where it is while the rows scroll beneath it.
    let header = named(&session, "Changes").unwrap();
    state.update(|app| app.git.ui.scroll = 400.0);
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(named(&session, "Changes").unwrap(), header);
    state.update(|app| app.git.ui.tree_view = true);
    state.update(|app| app.git.ui.scroll = 300.0);
    session.render_view(&view, viewport, UiScale::ONE);
    save_drawer_preview(&session, &context, viewport, "git-drawer-sticky");
    state.update(|app| app.git.ui.tree_view = false);
    state.update(|app| app.git.ui.scroll = 0.0);
    session.render_view(&view, viewport, UiScale::ONE);
    let input = named(&session, "Commit message").unwrap();
    assert!(input.height() >= 50.0);
    assert_eq!(
        named(&session, "Commit changes").unwrap().bottom,
        viewport.bottom - 14.0
    );
    store.update(|snapshot| {
        Arc::make_mut(&mut snapshot.presentation)
            .repositories
            .get_mut(&id)
            .unwrap()
            .sections[UNSTAGED as usize]
            .clear();
    });
    session.render_view(&view, viewport, UiScale::ONE);
    // Short and empty lists keep the same bottom-anchored composer.
    assert_eq!(named(&session, "Commit message").unwrap(), input);
    assert!(text_nodes(&session).contains(&"Working tree clean.".to_owned()));
    let _ = state;
    save_drawer_preview(&session, &context, viewport, "git-drawer-no-changes");
}

#[test]
fn repository_actions_live_only_in_the_status_bar_and_keep_their_commands() {
    use crate::ui::git::commands::{Binding, Command, Frame};
    use crate::ui::git::state::GitPanelState;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let context = ApplicationContext::empty(Default::default());
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    for (tracking, ahead, behind, busy, expected) in [
        (false, 0, 0, false, vec![("Publish branch", "push", None)]),
        (true, 0, 0, false, vec![]),
        (true, 3, 0, false, vec![("Push changes", "push", Some("3"))]),
        (true, 0, 2, false, vec![("Pull changes", "pull", Some("2"))]),
        (
            true,
            12,
            34,
            false,
            vec![
                ("Pull changes", "pull", Some("34")),
                ("Push changes", "push", Some("12")),
            ],
        ),
        (
            true,
            12,
            34,
            true,
            vec![
                ("Pull changes", "pull", Some("34")),
                ("Push changes", "push", Some("12")),
            ],
        ),
    ] {
        let (id, mut snapshot, _) = drawer_fixture();
        let repository = Arc::make_mut(&mut snapshot.repositories)
            .get_mut(&id)
            .unwrap();
        repository.upstream = tracking.then(|| UpstreamState {
            name: "origin/main".into(),
        });
        repository.ahead = ahead;
        repository.behind = behind;
        if busy {
            snapshot.operation = Some(OperationState {
                kind: OperationKind::Fetch,
                started_at: std::time::SystemTime::now(),
                progress: None,
                cancellable: false,
                message: "Fetching…".into(),
            });
        }
        let commands = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let captured = commands.clone();
        let viewport = UiRect::new(0.0, 0.0, 700.0, 400.0);
        let title = UiRect::new(0.0, 0.0, 700.0, 34.0);
        let drawer = UiRect::new(0.0, 34.0, 288.0, 400.0);
        let view: AppView = Arc::new(move |cx| {
            let state = cx.state_with(GitPanelState::default);
            let fixture = snapshot.clone();
            let store = cx.state_with(move || fixture);
            let recorded = captured.clone();
            let binding = Binding::new(state.into(), Frame::default, move |command| {
                recorded.lock().unwrap().push(match command {
                    Command::Sync => "sync",
                    Command::Pull => "pull",
                    Command::Push => "push",
                    _ => "unexpected",
                });
                true
            });
            let bar = panel(title, VisualStyle::filled(theme::c().sidebar)).child(
                crate::ui::git::badge::status_leading(
                    (0.0, 0.0),
                    title.height(),
                    0.0,
                    crate::ui::git::badge::Manage {
                        open: false,
                        attention: false,
                        press: Arc::new(|| {}),
                    },
                    binding.clone(),
                    store.clone().into(),
                    false,
                ),
            );
            group(viewport).child(bar).child(render(
                drawer,
                binding,
                store.into(),
                cx.focus_handle(UiId::new("remote-test-editor")),
                cx.focus_handle(UiId::new("remote-test-commit")),
                UiId::new("remote-test-commit"),
            ))
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let remote_names = [
            "Publish branch",
            "Fetch from remote",
            "Pull changes",
            "Push changes",
            "Publish Branch",
            "Pull and push changes",
            "Pull Changes",
            "Push Changes",
        ];
        let remote_buttons = session
            .tree()
            .nodes()
            .iter()
            .filter(|node| {
                node.semantics
                    .as_ref()
                    .and_then(|s| s.name.as_deref())
                    .is_some_and(|name| remote_names.contains(&name))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            remote_buttons.len(),
            expected.len(),
            "each operation has one entry"
        );
        let mut previous_right = 0.0;
        let mut points = Vec::new();
        for (name, _, count) in &expected {
            let button = remote_buttons
                .iter()
                .find(|node| node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(*name))
                .unwrap();
            assert!(
                button.layout_rect.top >= title.top && button.layout_rect.bottom <= title.bottom,
                "{name} belongs in the status bar"
            );
            assert!(
                button.layout_rect.left >= previous_right,
                "actions must not overlap"
            );
            previous_right = button.layout_rect.right;
            assert_eq!(button.semantics.as_ref().unwrap().state.disabled, busy);
            if let Some(count) = count {
                assert!(
                    button
                        .children
                        .iter()
                        .filter_map(|id| session.tree().node(id))
                        .any(|node| node.text.as_deref() == Some(*count)),
                    "{name}: keep commit count"
                );
            }
            points.push(center(button.layout_rect));
        }
        for point in points {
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
                    &lgui::window::WindowId::new("remote-actions-test"),
                );
            }
        }
        let expected_commands = if busy {
            vec![]
        } else {
            expected
                .iter()
                .map(|(_, command, _)| *command)
                .collect::<Vec<_>>()
        };
        assert_eq!(*commands.lock().unwrap(), expected_commands);
        save_drawer_preview(
            &session,
            &context,
            viewport,
            &format!("git-status-actions-{tracking}-{ahead}-{behind}-{busy}"),
        );
    }
}
