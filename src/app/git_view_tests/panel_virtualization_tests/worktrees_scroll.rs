use super::*;

#[test]
fn worktree_delete_button_only_requests_confirmation() {
    use crate::ui::git::confirm::GitConfirmAction;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 300.0, 100.0);
    let source = PathBuf::from("worktree-ui-test-source");
    let target = PathBuf::from("worktree-ui-test-linked");
    let repository = RepositorySnapshot {
        id: crate::features::git::RepositoryId(1),
        worktree_root: source.clone(),
        git_dir: source.join(".git"),
        common_dir: source.join(".git"),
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
    let worktree = WorktreeInfo {
        path: target.clone(),
        oid: "abc".into(),
        branch: Some("feature/x".into()),
        bare: false,
        detached: false,
        locked: None,
    };
    let view: AppView = Arc::new(move |cx| {
        let source = repository.worktree_root.clone();
        let state = AppContext::detached(cx.state_with(move || {
            let mut app = AppState::new();
            app.explorer.model.restore(vec![source], Vec::new());
            app
        }));
        let store = cx.state_with(GitStoreSnapshot::default);
        *output.lock().unwrap() = Some(state.clone());
        panel(viewport, VisualStyle::default()).child(worktree_row(
            UiRect::new(0.0, 0.0, 300.0, ROW_H * 2.0),
            &worktree,
            &repository,
            false,
            true,
            true,
            crate::app::git_view::binding(&state, &store),
            store.clone().into(),
        ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let context = ApplicationContext::empty(Default::default());
    let point = Point::new(282.0, ROW_H);
    for input in [
        InputEvent::PointerDown {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        },
        InputEvent::PointerUp {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        },
    ] {
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("worktree-actions-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
    }
    let app = state.get();
    assert_eq!(app.explorer.model.roots(), std::slice::from_ref(&source));
    assert!(!app.git.model.has_pinned_repository());
    assert!(app.chrome.toast.is_none()); // The click did not also open the row.
    let confirm = app.git.ui.confirm.unwrap();
    assert!(confirm.destructive);
    assert_eq!(
        confirm.action,
        GitConfirmAction::RemoveWorktree {
            repository: source,
            path: target,
            force: false
        }
    );
}

#[test]
fn scrollbar_is_separate_from_resize_handle_and_drags_outside_its_strip() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    for region in [
        ScrollRegion::Changes,
        ScrollRegion::Details,
        ScrollRegion::CommitSummary,
    ] {
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, 300.0, 300.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(AppState::new));
            let store = cx.state(GitStoreSnapshot::default());
            *output.lock().unwrap() = Some(state.clone());
            let scroll = region.scroll(&state.get().git);
            panel(viewport, VisualStyle::default())
                .child(git_vertical_scrollbar(
                    viewport,
                    1200.0,
                    scroll,
                    crate::app::git_view::binding(&state, &store),
                    region,
                ))
                .child(git_resize_handle(
                    viewport,
                    crate::app::git_view::binding(&state, &store),
                    false,
                ))
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        // Grab the thumb near the right edge without entering the resize strip.
        let point = Point::new(viewport.right - 10.0, 12.0);
        assert_eq!(session.tree().cursor_at(point), None);
        assert_eq!(
            session
                .tree()
                .cursor_at(Point::new(viewport.right - 4.0, 12.0)),
            Some(CursorIcon::ResizeHorizontal)
        );
        let context = ApplicationContext::empty(Default::default());
        let mut send = |input| {
            let events = session.handle_input(input);
            session.dispatch_output(
                events,
                &context,
                &lgui::window::WindowId::new("git-drawer-scrollbar-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        };
        send(InputEvent::PointerDown {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        });
        assert!(region.drag(&state.get().git).0);
        assert!(!state.get().source_control.resizing);
        let outside = PointerData::mouse(Point::new(30.0, 260.0));
        send(InputEvent::PointerMove(outside));
        assert!(region.scroll(&state.get().git) > 0.0);
        let other = match region {
            ScrollRegion::Changes => ScrollRegion::Details,
            ScrollRegion::Details
            | ScrollRegion::Navigator
            | ScrollRegion::CommitFiles
            | ScrollRegion::CommitSummary
            | ScrollRegion::CommitChanges => ScrollRegion::Changes,
        };
        assert_eq!(other.scroll(&state.get().git), 0.0);
        send(InputEvent::PointerUp {
            pointer: outside,
            button: PointerButton::Left,
        });
        assert!(!region.drag(&state.get().git).0);
        let released = region.scroll(&state.get().git);
        send(InputEvent::PointerMove(PointerData::mouse(point)));
        assert_eq!(region.scroll(&state.get().git), released);
    }
}

#[test]
fn a_hundred_thousand_changes_only_build_the_viewport_rows() {
    let first = visible_rows(0.0, 0.0, 480.0, 100_000);
    let middle = visible_rows(0.0, 50_000.0 * ROW_H, 50_000.0 * ROW_H + 480.0, 100_000);
    let viewport_rows = (480.0 / ROW_H).ceil() as usize + 2;
    assert!(first.len() <= viewport_rows);
    assert!(middle.len() <= viewport_rows);
    assert!(middle.start > 100); // Entries after the old 100-file cap are reachable.
    let end = visible_rows(0.0, 100_000.0 * ROW_H, 100_000.0 * ROW_H + 480.0, 100_000);
    assert_eq!(end.end, 100_000);
}
