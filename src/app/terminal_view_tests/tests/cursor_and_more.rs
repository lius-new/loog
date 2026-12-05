//! Cell measurement, the cursor, the more menu and the maximize button.

use super::*;

#[test]
fn measured_cell_width_drives_cursor_runs_hit_testing_and_pty_size() {
    // Simulate a renderer font advance that differs from the old 7.2px.
    let _restore = fonts::override_terminal(fonts::Metrics {
        char_w: 6.25,
        ..fonts::terminal()
    });
    let content = UiRect::new(10.0, 20.0, 2010.0, 100.0);
    let mut parser = vt100::Parser::new(4, 300, 0);
    for count in 1..=200 {
        parser.process(b"x");
        let cursor = terminal_cursor_rect(content, parser.screen().cursor_position(), 4, 300);
        assert_eq!(cursor.left, content.left + count as f32 * 6.25);
        let run = TerminalRun {
            start_col: 0,
            columns: count,
            text: "x".repeat(usize::from(count)),
            style: Default::default(),
        };
        assert_eq!(run_span(content, &run).1 - 2.0, cursor.left);
        assert_eq!(
            cell_at(content, Point::new(cursor.left, content.top), 4, 300),
            (0, count)
        );
    }
    assert_eq!(pty_size(UiRect::new(0.0, 0.0, 400.0, 160.0)).cols, 62);
}

#[test]
fn cursor_remains_visible_while_a_full_line_waits_to_wrap() {
    let width = terminal_cell_width();
    let content = UiRect::new(0.0, 0.0, width * 8.0, terminal_line_h() * 2.0);
    let mut parser = vt100::Parser::new(2, 8, 0);
    parser.process(b"12345678");
    assert_eq!(parser.screen().cursor_position(), (0, 8));
    let cursor = terminal_cursor_rect(content, parser.screen().cursor_position(), 2, 8);
    assert!((cursor.right - content.right).abs() < 0.001);
    assert_eq!(cursor.top, 2.0);
    parser.process(b"9");
    let cursor = terminal_cursor_rect(content, parser.screen().cursor_position(), 2, 8);
    assert_eq!(cursor.left, width);
    assert_eq!(cursor.top, terminal_line_h() + 2.0);
}

#[test]
fn more_menu_renames_by_hand_and_reaches_the_purpose_panel() {
    use crate::ui::terminal::state::TerminalTabMenuKind;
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
    let view_application = application.clone();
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
        group(viewport)
            .child(render(
                viewport,
                state.clone(),
                Seat {
                    editor_focus: editor_focus.clone(),
                    terminal_focus: focus.clone(),
                    terminal_id: id,
                    terminal_tabs: tabs.clone(),
                    application: view_application.clone(),
                    cursor_blink_visible: true,
                },
                controller,
                viewport.height(),
            ))
            .child(crate::app::terminal_view::menu(
                viewport,
                state,
                tabs,
                view_application.clone(),
                focus,
                editor_focus,
            ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs) = exposed.lock().unwrap().clone().unwrap();
    let context = ApplicationContext::empty(Default::default());
    let send = |session: &mut UiSession, input| {
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("terminal-more-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let click = |session: &mut UiSession, point: Point| {
        send(
            session,
            InputEvent::PointerDown {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
        );
        send(
            session,
            InputEvent::PointerUp {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
        );
    };
    let text_point = |session: &UiSession, label: &str| {
        let node = session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.text.as_deref().is_some_and(|t| t.trim_start() == label))
            .unwrap_or_else(|| panic!("missing label {label}"));
        Point::new(
            (node.layout_rect.left + node.layout_rect.right) * 0.5,
            (node.layout_rect.top + node.layout_rect.bottom) * 0.5,
        )
    };
    let click_named = |session: &mut UiSession, name: &str| {
        let point = named_point(session, name);
        click(session, point);
    };
    let click_text = |session: &mut UiSession, label: &str| {
        let point = text_point(session, label);
        click(session, point);
    };
    let shell = ShellKind::default().short_label();
    let target = tabs.get().active_id().unwrap();

    // Only the primary button switches the panel tab; a right-click does nothing.
    {
        use crate::ui::terminal::state::PanelTab;
        let commits = named_point(&session, "Commits");
        for (button, expected) in [
            (PointerButton::Right, PanelTab::Terminal),
            (PointerButton::Left, PanelTab::Commits),
        ] {
            send(
                &mut session,
                InputEvent::PointerDown {
                    pointer: PointerData::mouse(commits),
                    button,
                },
            );
            send(
                &mut session,
                InputEvent::PointerUp {
                    pointer: PointerData::mouse(commits),
                    button,
                },
            );
            assert_eq!(
                state.get().terminal.ui.panel_tab,
                expected,
                "{button:?} on Commits"
            );
        }
        state.update(|app| app.terminal.ui.panel_tab = PanelTab::Terminal);
        session.render_view(&view, viewport, UiScale::ONE);
    }

    // More opens beneath its button, right-aligned to it.
    let more = named_point(&session, "More terminal actions");
    click(&mut session, more);
    let menu = state.get().terminal.ui.terminal_tab_context_menu.unwrap();
    assert_eq!(
        (menu.kind, menu.target),
        (TerminalTabMenuKind::More, target)
    );

    // Rows follow the pointer through one small hover value, not interaction flags.
    let hovered = |state: &AppContext| state.get().terminal.ui.terminal_menu_hover;
    let move_to = |session: &mut UiSession, point: Point| {
        send(session, InputEvent::PointerMove(PointerData::mouse(point)));
    };
    assert_eq!(hovered(&state), None);
    let rename = text_point(&session, "Rename Session");
    for label in ["Rename Session", "Clear Output"] {
        let height = session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.text.as_deref().is_some_and(|t| t.trim_start() == label))
            .and_then(|n| n.text_style.as_ref())
            .map(|style| style.height);
        assert_eq!(height, Some(theme::UI_SIZE), "{label}");
    }
    move_to(&mut session, rename);
    assert_eq!(hovered(&state).as_deref(), Some("terminal-more-rename"));
    let purpose = named_point(&session, "Choose purpose");
    move_to(&mut session, purpose);
    assert_eq!(hovered(&state).as_deref(), Some("terminal-purpose-button"));
    let clear = text_point(&session, "Clear Output");
    move_to(&mut session, clear);
    assert_eq!(hovered(&state).as_deref(), Some("Clear Output"));
    // Over the menu's backdrop nothing is highlighted.
    move_to(&mut session, Point::new(5.0, 290.0));
    assert_eq!(hovered(&state), None);
    // The tab's own menu: a usable row is highlighted, a disabled one is not.
    state.update(|app| {
        app.terminal.ui.terminal_tab_context_menu =
            Some(crate::ui::terminal::state::TerminalTabContextMenuState {
                target,
                position: (100.0, 100.0),
                kind: TerminalTabMenuKind::Actions,
            });
    });
    session.render_view(&view, viewport, UiScale::ONE);
    let split = text_point(&session, "Split Horizontally");
    move_to(&mut session, split);
    assert_eq!(hovered(&state).as_deref(), Some("Split Horizontally"));
    let others = text_point(&session, "Close Others");
    move_to(&mut session, others);
    assert_eq!(hovered(&state), None);
    state.update(|app| {
        app.terminal.ui.terminal_tab_context_menu =
            Some(crate::ui::terminal::state::TerminalTabContextMenuState {
                target,
                position: (700.0, 28.0),
                kind: TerminalTabMenuKind::More,
            });
    });
    session.render_view(&view, viewport, UiScale::ONE);

    // The icon at the end of "Rename Session" opens the purpose presets.
    let purpose_button = named_point(&session, "Choose purpose");
    click(&mut session, purpose_button);
    let menu = state.get().terminal.ui.terminal_tab_context_menu.unwrap();
    assert_eq!(menu.kind, TerminalTabMenuKind::Purpose);
    let testing = text_point(&session, "Testing");
    click(&mut session, testing);
    assert_eq!(tabs.get().tabs()[0].label(), format!("{shell} · Testing"));
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());

    // The label itself renames by hand, starting from the current name.
    click_named(&mut session, "More terminal actions");
    click_text(&mut session, "Rename Session");
    let editor = state.get().terminal.ui.terminal_rename.unwrap();
    assert_eq!(editor.target, target);
    assert_eq!(editor.input.text(), shell);
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    // The field sits inside the tab, in the header row, with no popover.
    let field = named_point(&session, "Session name");
    assert!(
        field.y < 28.0,
        "the field is in the tab strip, not below it"
    );
    state.update(|app| {
        app.terminal
            .ui
            .terminal_rename
            .as_mut()
            .unwrap()
            .input
            .set_text("  API server ");
    });
    session.render_view(&view, viewport, UiScale::ONE);
    send(
        &mut session,
        InputEvent::Keyboard(key(LogicalKey::Named(NamedKey::Enter), Default::default())),
    );
    assert!(state.get().terminal.ui.terminal_rename.is_none());
    // The typed name replaces the shell label; the purpose still follows it.
    assert_eq!(tabs.get().tabs()[0].label(), "API server · Testing");
    assert_eq!(tabs.get().tabs()[0].title.as_deref(), Some("API server"));

    // Escape abandons a rename without changing the name.
    click_named(&mut session, "More terminal actions");
    click_text(&mut session, "Rename Session");
    state.update(|app| {
        app.terminal
            .ui
            .terminal_rename
            .as_mut()
            .unwrap()
            .input
            .set_text("discarded");
    });
    session.render_view(&view, viewport, UiScale::ONE);
    send(
        &mut session,
        InputEvent::Keyboard(key(LogicalKey::Named(NamedKey::Escape), Default::default())),
    );
    assert!(state.get().terminal.ui.terminal_rename.is_none());
    assert_eq!(tabs.get().tabs()[0].title.as_deref(), Some("API server"));

    // A blank name restores the automatic one.
    click_named(&mut session, "More terminal actions");
    click_text(&mut session, "Rename Session");
    state.update(|app| {
        app.terminal
            .ui
            .terminal_rename
            .as_mut()
            .unwrap()
            .input
            .set_text("   ");
    });
    session.render_view(&view, viewport, UiScale::ONE);
    send(
        &mut session,
        InputEvent::Keyboard(key(LogicalKey::Named(NamedKey::Enter), Default::default())),
    );
    assert_eq!(tabs.get().tabs()[0].title, None);
    assert_eq!(tabs.get().tabs()[0].label(), format!("{shell} · Testing"));

    // Clear Output closes the menu and leaves the session alive.
    click_named(&mut session, "More terminal actions");
    click_text(&mut session, "Clear Output");
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    assert_eq!(tabs.get().tabs().len(), 1);
}

#[test]
fn maximize_button_fills_the_default_region_and_restores_it() {
    use crate::domain::application_layout::ApplicationLayout;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let viewport = UiRect::new(0.0, 0.0, 700.0, 400.0);
    let application = Arc::new(ApplicationHandle::new(|task| task(), || {}));
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            let mut layout = ApplicationLayout::initial(viewport.into(), 40.0, 40.0, 200.0);
            layout.attach(1);
            app.layout.application_layout = Some(layout);
            app.terminal_chrome.show_terminal = true;
            app
        }));
        let tabs =
            crate::app::terminal_binding::test_store(cx, Some(state.clone()), TerminalTabs::new);
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id);
        let region = state
            .get()
            .layout
            .application_layout
            .as_ref()
            .unwrap()
            .default_terminal_region()
            .unwrap();
        group(viewport).child(crate::app::terminal_view::render_region(
            UiRect::new(0.0, 200.0, 700.0, 400.0),
            state,
            crate::app::layout_map::MapStore::default(),
            crate::app::terminal_view::Seat {
                editor_focus,
                terminal_focus: focus,
                terminal_id: id,
                terminal_tabs: tabs,
                application: application.clone(),
                cursor_blink_visible: true,
            },
            region,
        ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let context = ApplicationContext::empty(Default::default());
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
            let events = session.handle_input(event);
            session.dispatch_output(
                events,
                &context,
                &lgui::window::WindowId::new("terminal-maximize-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        }
    };
    let maximized = |state: &AppContext| {
        let app = state.get();
        let layout = app.layout.application_layout.as_ref().unwrap();
        layout.is_maximized(layout.default_terminal_region().unwrap())
    };
    assert!(!maximized(&state));
    click(&mut session, "Maximize terminal");
    assert!(maximized(&state));
    // The same button now restores the previous split.
    click(&mut session, "Restore terminal size");
    assert!(!maximized(&state));
    click(&mut session, "Maximize terminal");
    assert!(maximized(&state));

    // Split keeps one header and adds a side-by-side group to its strip.
    let terminal_regions = |state: &AppContext| {
        let app = state.get();
        app.layout
            .application_layout
            .as_ref()
            .unwrap()
            .leaves()
            .iter()
            .filter(|(_, content)| {
                matches!(
                    content,
                    crate::domain::application_layout::Content::Terminal { .. }
                )
            })
            .count()
    };
    assert_eq!(terminal_regions(&state), 1);
    click(&mut session, "Split terminal");
    assert_eq!(terminal_regions(&state), 1);
    assert!(maximized(&state));
    let tree = session.tree();
    assert!(tree.node(&UiId::new("terminal-session-1")).is_some());
    assert!(tree.node(&UiId::new("terminal-session-2")).is_some());
    assert!(tree.node(&UiId::new("terminal-tab-link-1")).is_some());
    // The new split is the selected tab, drawn as a filled rounded block.
    assert_eq!(
        tree.node(&UiId::new("terminal-tab-background-2"))
            .unwrap()
            .style
            .fill,
        Some(theme::c().active_tab)
    );

    // The collapse icon at the end hides the panel, like the app's own toggle.
    assert!(state.get().default_terminal_open());
    click(&mut session, "Hide terminal panel");
    assert!(!state.get().default_terminal_open());
}
