//! The tab context menu.

use super::*;

#[test]
fn tab_context_menu_targets_inactive_tabs_and_blocks_shell_input_until_dismissed() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, UiScale};
    use lgui::session::UiSession;
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    let exposed = Arc::new(Mutex::new(
        None::<(AppContext, crate::app::terminal_binding::TerminalStore)>,
    ));
    let output = exposed.clone();
    let writes = Arc::new(AtomicUsize::new(0));
    let received = writes.clone();
    let application = Arc::new(ApplicationHandle::new(|task| task(), || {}));
    let viewport = UiRect::new(0.0, 0.0, 600.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.terminal_chrome.show_terminal = true;
            app
        }));
        let tabs = crate::app::terminal_binding::test_store(cx, Some(state.clone()), || {
            let mut tabs = TerminalTabs::new();
            tabs.add(ShellKind::Cmd);
            tabs.add(ShellKind::Bash);
            tabs
        });
        *output.lock().unwrap() = Some((state.clone(), tabs.clone()));
        let terminal_id = cx.use_stable_id();
        let terminal_focus = cx.focus_handle(terminal_id.clone());
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id.clone());
        crate::ui::terminal::menu::restore_focus_on_dismiss(
            cx,
            state.get().terminal.ui.terminal_tab_context_menu.is_some(),
            state.get().terminal_chrome.show_terminal,
            terminal_focus.clone(),
            editor_focus.clone(),
        );
        let received = received.clone();
        let terminal = Element::new(move |cx| {
            UiElement::panel(
                terminal_id,
                UiRect::new(0.0, 40.0, 600.0, 200.0),
                VisualStyle::default(),
            )
            .auto_focus()
            .children(cx.children)
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .on_input(move |_, _| {
            received.fetch_add(1, Ordering::AcqRel);
        });
        let editor = Element::new(move |cx| {
            UiElement::panel(
                editor_id,
                UiRect::new(0.0, 200.0, 600.0, 300.0),
                VisualStyle::default(),
            )
            .children(cx.children)
        })
        .event_policy(EventPolicy::INTERACTIVE);
        let snapshot = tabs.get();
        let mut root = group(viewport).child(editor);
        if state.get().terminal_chrome.show_terminal {
            root = root.child(terminal);
        }
        if let Some(active_id) = snapshot.active_id() {
            root = root.child(render_terminal_tabs(
                UiRect::new(0.0, 0.0, 600.0, 34.0),
                &snapshot.tabs(),
                active_id,
                TabsHost {
                    tabs: tabs.clone(),
                    state: state.clone(),
                    map: crate::app::layout_map::MapStore::default(),
                    terminal_focus: terminal_focus.clone(),
                    editor_focus: editor_focus.clone(),
                    application: application.clone(),
                },
            ));
        }
        if state.get().terminal.ui.terminal_tab_context_menu.is_some() {
            root = root.child(crate::app::terminal_view::menu(
                viewport,
                state,
                tabs,
                application.clone(),
                terminal_focus,
                editor_focus,
            ));
        }
        root
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs) = exposed.lock().unwrap().clone().unwrap();
    let context = ApplicationContext::empty(Default::default());
    let mut send = |input| {
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("terminal-menu-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let point = lgui::core::PointerData::mouse(Point::new(30.0, 10.0));
    send(InputEvent::PointerDown {
        pointer: point,
        button: PointerButton::Right,
    });
    send(InputEvent::PointerUp {
        pointer: point,
        button: PointerButton::Right,
    });
    assert_eq!(
        state
            .get()
            .terminal
            .ui
            .terminal_tab_context_menu
            .unwrap()
            .target,
        1
    );
    assert_eq!(tabs.get().active_id(), Some(3));
    send(InputEvent::TextInput("must not reach shell".into()));
    assert_eq!(writes.load(Ordering::Acquire), 0);
    send(InputEvent::Keyboard(key(
        LogicalKey::Named(NamedKey::Escape),
        Default::default(),
    )));
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    send(InputEvent::TextInput("shell input restored".into()));
    assert_eq!(writes.load(Ordering::Acquire), 1);

    send(InputEvent::PointerDown {
        pointer: point,
        button: PointerButton::Right,
    });
    send(InputEvent::PointerUp {
        pointer: point,
        button: PointerButton::Right,
    });
    let others = lgui::core::PointerData::mouse(Point::new(45.0, 97.0));
    send(InputEvent::PointerDown {
        pointer: others,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: others,
        button: PointerButton::Left,
    });
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    assert_eq!(tabs.get().tabs().len(), 1);
    assert_eq!(tabs.get().active_id(), Some(1));
    send(InputEvent::PointerDown {
        pointer: point,
        button: PointerButton::Right,
    });
    send(InputEvent::PointerUp {
        pointer: point,
        button: PointerButton::Right,
    });
    let outside = lgui::core::PointerData::mouse(Point::new(500.0, 250.0));
    send(InputEvent::PointerDown {
        pointer: outside,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: outside,
        button: PointerButton::Left,
    });
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    send(InputEvent::TextInput(
        "outside dismissal restores input".into(),
    ));
    assert_eq!(writes.load(Ordering::Acquire), 2);

    // Single click selects a terminal; double click opens its purpose menu.
    let label = lgui::core::PointerData::mouse(Point::new(30.0, 10.0));
    send(InputEvent::PointerDown {
        pointer: label,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: label,
        button: PointerButton::Left,
    });
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    // Double-clicking a tab no longer opens the purpose panel.
    send(InputEvent::PointerDown {
        pointer: label,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: label,
        button: PointerButton::Left,
    });
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    // The header's more menu reaches the same panel; that path is covered by
    // `more_menu_renames_by_hand_and_reaches_the_purpose_panel`.
    state.update(|app| {
        app.terminal.ui.terminal_tab_context_menu =
            Some(crate::ui::terminal::state::TerminalTabContextMenuState {
                position: (30.0, 28.0),
                target: 1,
                kind: crate::ui::terminal::state::TerminalTabMenuKind::Purpose,
            })
    });
    send(InputEvent::PointerMove(lgui::core::PointerData::mouse(
        Point::new(60.0, 40.0),
    )));
    let purpose_menu = state.get().terminal.ui.terminal_tab_context_menu.unwrap();
    assert_eq!(
        purpose_menu.kind,
        crate::ui::terminal::state::TerminalTabMenuKind::Purpose
    );
    assert_eq!(purpose_menu.target, 1);
    let origin = purpose_menu.position;
    let testing = lgui::core::PointerData::mouse(Point::new(origin.0 + 20.0, origin.1 + 59.0));
    send(InputEvent::PointerDown {
        pointer: testing,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: testing,
        button: PointerButton::Left,
    });
    assert_eq!(
        tabs.get().tabs()[0].label(),
        format!("{} · Testing", ShellKind::default().short_label())
    );
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    send(InputEvent::TextInput(
        "typing resumes after purpose selection".into(),
    ));
    assert_eq!(writes.load(Ordering::Acquire), 3);

    // The general preset replaces free-form purpose entry.
    state.update(|app| {
        app.terminal.ui.terminal_tab_context_menu =
            Some(crate::ui::terminal::state::TerminalTabContextMenuState {
                position: (20.0, 40.0),
                target: 1,
                kind: crate::ui::terminal::state::TerminalTabMenuKind::Purpose,
            })
    });
    send(InputEvent::PointerMove(lgui::core::PointerData::mouse(
        Point::new(40.0, 165.0),
    )));
    let other = lgui::core::PointerData::mouse(Point::new(40.0, 165.0));
    send(InputEvent::TextInput(
        "must not rename or reach shell".into(),
    ));
    assert_eq!(writes.load(Ordering::Acquire), 3);
    send(InputEvent::PointerDown {
        pointer: other,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: other,
        button: PointerButton::Left,
    });
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    assert_eq!(
        tabs.get().tabs()[0].label(),
        format!("{} · Other", ShellKind::default().short_label())
    );

    tabs.update(|tabs| tabs.update_programs(&[(1, Some("node".into()))]));
    state.update(|app| {
        app.terminal.ui.terminal_tab_context_menu =
            Some(crate::ui::terminal::state::TerminalTabContextMenuState {
                position: (20.0, 40.0),
                target: 1,
                kind: crate::ui::terminal::state::TerminalTabMenuKind::Purpose,
            })
    });
    let automatic = lgui::core::PointerData::mouse(Point::new(40.0, 191.0));
    send(InputEvent::PointerMove(automatic));
    send(InputEvent::PointerDown {
        pointer: automatic,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: automatic,
        button: PointerButton::Left,
    });
    assert_eq!(tabs.get().tabs()[0].label(), "node");
    tabs.update(|tabs| tabs.update_programs(&[(1, None)]));

    send(InputEvent::PointerDown {
        pointer: point,
        button: PointerButton::Right,
    });
    send(InputEvent::PointerUp {
        pointer: point,
        button: PointerButton::Right,
    });
    let split = lgui::core::PointerData::mouse(Point::new(45.0, 47.0));
    send(InputEvent::PointerDown {
        pointer: split,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: split,
        button: PointerButton::Left,
    });
    assert_eq!(tabs.get().active_group().len(), 2);
    assert_eq!(tabs.get().saved_groups(), vec![0, 0]);

    send(InputEvent::PointerDown {
        pointer: point,
        button: PointerButton::Right,
    });
    send(InputEvent::PointerUp {
        pointer: point,
        button: PointerButton::Right,
    });
    let new = lgui::core::PointerData::mouse(Point::new(45.0, 25.0));
    send(InputEvent::PointerDown {
        pointer: new,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: new,
        button: PointerButton::Left,
    });
    assert_eq!(tabs.get().tabs().len(), 3);
    assert_eq!(tabs.get().active_id(), Some(5));
    assert_eq!(tabs.get().saved_groups(), vec![0, 0, 1]);
    assert_eq!(
        tabs.get().active().unwrap().controller.shell(),
        ShellKind::default()
    );

    send(InputEvent::PointerDown {
        pointer: point,
        button: PointerButton::Right,
    });
    send(InputEvent::PointerUp {
        pointer: point,
        button: PointerButton::Right,
    });
    let all = lgui::core::PointerData::mouse(Point::new(45.0, 140.0));
    send(InputEvent::PointerDown {
        pointer: all,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: all,
        button: PointerButton::Left,
    });
    assert!(tabs.get().is_empty());
    assert!(!state.get().terminal_chrome.show_terminal);
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
}
