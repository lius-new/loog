//! Searching terminal output.

use super::*;

#[test]
fn search_finds_output_selects_matches_and_keeps_keys_out_of_the_shell() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let viewport = UiRect::new(0.0, 0.0, 700.0, 300.0);
    let application = Arc::new(ApplicationHandle::new(|task| task(), || {}));
    let exposed = Arc::new(Mutex::new(
        None::<(AppContext, crate::app::terminal_binding::TerminalStore)>,
    ));
    let output = exposed.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(AppState::new));
        let tabs =
            crate::app::terminal_binding::test_store(cx, Some(state.clone()), TerminalTabs::new);
        *output.lock().unwrap() = Some((state.clone(), tabs.clone()));
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id);
        let controller = tabs.get().active().unwrap().controller.clone();
        group(viewport).child(render(
            viewport,
            state,
            Seat {
                editor_focus,
                terminal_focus: focus,
                terminal_id: id,
                terminal_tabs: tabs,
                application: application.clone(),
                cursor_blink_visible: true,
            },
            controller,
            viewport.height(),
        ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs) = exposed.lock().unwrap().clone().unwrap();
    let controller = tabs.get().active().unwrap().controller.test_controller();
    controller
        .test_parser()
        .process(b"build ERROR one\r\nok\r\nerror two\r\nfine\r\nthe last Error");
    let context = ApplicationContext::empty(Default::default());
    let step = |session: &mut UiSession, input| {
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("terminal-search-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let click = |session: &mut UiSession, name: &str| {
        let point = named_point(session, name);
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
            step(session, event);
        }
    };
    let write_count =
        |controller: &crate::infrastructure::terminal::session::TerminalController| {
            controller.test_writes().len()
        };

    // The header button opens the box; nothing is searched for yet.
    click(&mut session, "Search terminal output");
    let bar = state.get().terminal.ui.terminal_search.unwrap();
    assert_eq!(bar.target, tabs.get().active_id().unwrap());
    assert!(named_point(&session, "Find in terminal output").x > 0.0);
    assert_eq!(bar.status.total, 0);

    // Typing in the box searches, selects the last match and counts them.
    let before = write_count(&controller);
    state.update(|app| {
        app.terminal
            .ui
            .terminal_search
            .as_mut()
            .unwrap()
            .input
            .set_text("error");
    });
    session.render_view(&view, viewport, UiScale::ONE);
    session.runtime().run_effects();
    session.render_view(&view, viewport, UiScale::ONE);
    let status = state.get().terminal.ui.terminal_search.unwrap().status;
    assert_eq!((status.current, status.total), (3, 3));
    assert_eq!(controller.selected_text().as_deref(), Some("Error"));

    // The buttons step through matches, wrapping around.
    click(&mut session, "Previous match");
    assert_eq!(controller.selected_text().as_deref(), Some("error"));
    click(&mut session, "Next match");
    click(&mut session, "Next match");
    let status = state.get().terminal.ui.terminal_search.unwrap().status;
    assert_eq!(status.current, 1);
    assert_eq!(controller.selected_text().as_deref(), Some("ERROR"));
    // Enter in the box means next, and none of this reaches the shell.
    click(&mut session, "Find in terminal output");
    step(
        &mut session,
        InputEvent::Keyboard(key(LogicalKey::Named(NamedKey::Enter), Default::default())),
    );
    assert_eq!(
        state
            .get()
            .terminal
            .ui
            .terminal_search
            .unwrap()
            .status
            .current,
        2
    );
    assert_eq!(write_count(&controller), before);

    // Closing drops the highlight and the box; the button toggles it too.
    click(&mut session, "Close search");
    assert!(state.get().terminal.ui.terminal_search.is_none());
    assert!(controller.selected_text().is_none());
    click(&mut session, "Search terminal output");
    assert!(state.get().terminal.ui.terminal_search.is_some());
    click(&mut session, "Search terminal output");
    assert!(state.get().terminal.ui.terminal_search.is_none());

    // Escape inside the box closes it as well.
    click(&mut session, "Search terminal output");
    click(&mut session, "Find in terminal output");
    step(
        &mut session,
        InputEvent::Keyboard(key(LogicalKey::Named(NamedKey::Escape), Default::default())),
    );
    assert!(state.get().terminal.ui.terminal_search.is_none());
}
