//! Scrollbars, workspace picker and split panes.

use super::*;

#[test]
fn scrollbars_follow_pane_hover_and_drag_history_outside_the_pane() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let exposed = Arc::new(Mutex::new(None));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 600.0, 320.0);
    let terminal_rect = UiRect::new(0.0, 0.0, 600.0, 260.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(AppState::new));
        let tabs = crate::app::terminal_binding::test_store(cx, Some(state.clone()), || {
            let mut tabs = TerminalTabs::new();
            tabs.split(1);
            tabs
        });
        *output.lock().unwrap() = Some((state.clone(), tabs.clone()));
        let id = UiId::new("scrollbar-terminal-input");
        let focus = cx.focus_handle(id.clone());
        let editor_focus = cx.focus_handle(UiId::new("scrollbar-editor-input"));
        let application = Arc::new(ApplicationHandle::new(|task| task(), || {}));
        let values = tabs.get().active_group();
        let regions = values
            .iter()
            .zip(session_rects(terminal_rect, &values))
            .map(|(tab, rect)| (tab.id, rect))
            .collect();
        let binding = crate::app::terminal_view::binding(&state, &tabs, &application).0;
        track_hover(
            group(viewport).child(render(
                terminal_rect,
                state,
                Seat {
                    editor_focus,
                    terminal_focus: focus,
                    terminal_id: id,
                    terminal_tabs: tabs.clone(),
                    application,
                    cursor_blink_visible: true,
                },
                tabs.get().active().unwrap().controller,
                260.0,
            )),
            binding,
            regions,
        )
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs) = exposed.lock().unwrap().clone().unwrap();
    let values = tabs.get().tabs();
    let left = values[0].controller.test_controller();
    let right = values[1].controller.test_controller();
    let thumb = |session: &UiSession, id| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                let rect = node.layout_rect;
                node.style.fill.is_some()
                    && (rect.right - (id as f32 * 300.0 - 2.0)).abs() < 0.01
                    && (rect.width() - 8.0).abs() < 0.01
            })
            .map(|node| node.layout_rect)
    };
    let context = ApplicationContext::empty(Default::default());
    let send = |session: &mut UiSession, input| {
        session.dispatch_input(
            input,
            &context,
            &lgui::window::WindowId::new("terminal-scrollbar-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let inside = PointerData::mouse(Point::new(80.0, 90.0));
    send(&mut session, InputEvent::PointerMove(inside));
    assert!(
        thumb(&session, 1).is_none(),
        "empty history has no scrollbar"
    );
    for controller in [&left, &right] {
        controller
            .test_parser()
            .process("output\r\n".repeat(100).as_bytes());
    }
    tabs.notify();
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(thumb(&session, 1).is_some());
    // Only the hovered pane shows its scrollbar.
    assert!(thumb(&session, 2).is_none());
    let bottom = thumb(&session, 1).unwrap();
    assert_eq!(
        session
            .tree()
            .cursor_at(Point::new(bottom.left + 3.0, bottom.top + 4.0)),
        None
    );
    assert_eq!(
        session.tree().cursor_at(inside.point),
        Some(lgui::core::CursorIcon::Text)
    );
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(Point::new(450.0, 90.0))),
    );
    assert!(thumb(&session, 1).is_none());
    assert!(thumb(&session, 2).is_some());
    send(&mut session, InputEvent::PointerMove(inside));
    left.scroll(20);
    tabs.notify();
    session.render_view(&view, viewport, UiScale::ONE);
    let scrolled = thumb(&session, 1).unwrap();
    assert!(scrolled.top < bottom.top);
    let start = PointerData::mouse(Point::new(
        (scrolled.left + scrolled.right) * 0.5,
        scrolled.top + 4.0,
    ));
    send(
        &mut session,
        InputEvent::PointerDown {
            pointer: start,
            button: PointerButton::Left,
        },
    );
    assert!(state.get().terminal.ui.terminal_scrollbar_drag.is_some());
    assert!(!state.get().terminal.ui.selecting_terminal);
    let above = PointerData::mouse(Point::new(350.0, 0.0));
    send(&mut session, InputEvent::PointerMove(above));
    {
        let parser = left.test_parser();
        assert_eq!(
            parser.screen().scrollback(),
            parser.screen().scrollback_rows()
        );
    }
    assert!(
        thumb(&session, 1).is_some(),
        "drag keeps thumb visible outside pane"
    );
    assert_eq!(right.test_parser().screen().scrollback(), 0);
    let below = PointerData::mouse(Point::new(350.0, 310.0));
    send(&mut session, InputEvent::PointerMove(below));
    assert_eq!(left.test_parser().screen().scrollback(), 0);
    send(
        &mut session,
        InputEvent::PointerUp {
            pointer: below,
            button: PointerButton::Left,
        },
    );
    assert!(state.get().terminal.ui.terminal_scrollbar_drag.is_none());
    // Released outside the pane: nothing is hovered or dragged any more.
    assert!(thumb(&session, 1).is_none());
    // Keyboard focus shows it without the pointer.
    state.update(|app| app.terminal.ui.terminal_focused = true);
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(thumb(&session, 1).is_some());
    state.update(|app| app.terminal.ui.terminal_focused = false);
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(thumb(&session, 1).is_none());
    assert!(
        left.test_selection().is_none(),
        "drag must not start text selection"
    );
    send(&mut session, InputEvent::PointerMove(inside));
    assert!(thumb(&session, 1).is_some());
    left.test_parser().process(b"\x1b[?1049h");
    tabs.notify();
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(
        thumb(&session, 1).is_none(),
        "alternate screen has no history scrollbar"
    );
    left.test_parser().process(b"\x1b[?1049l");
    tabs.notify();
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(thumb(&session, 1).is_some());

    let restored = thumb(&session, 1).unwrap();
    send(
        &mut session,
        InputEvent::PointerDown {
            pointer: PointerData::mouse(Point::new(restored.left + 3.0, restored.top + 4.0)),
            button: PointerButton::Left,
        },
    );
    assert!(state.get().terminal.ui.terminal_scrollbar_drag.is_some());
    left.test_parser().process(b"\x1b[?1049h");
    tabs.notify();
    session.render_view(&view, viewport, UiScale::ONE);
    send(
        &mut session,
        InputEvent::PointerUp {
            pointer: below,
            button: PointerButton::Left,
        },
    );
    assert!(state.get().terminal.ui.terminal_scrollbar_drag.is_none());
}

#[test]
fn mouse_coordinates_use_cells_instead_of_selection_boundaries() {
    let content = UiRect::new(12.0, 6.0, 500.0, 400.0);
    let point = Point::new(
        content.left + terminal_cell_width() * 3.75,
        content.top + terminal_line_h() * 2.5,
    );
    assert_eq!(mouse_cell_at(content, point, 10, 20), (2, 3));
    assert_eq!(cell_at(content, point, 10, 20), (2, 4));
    assert_eq!(
        mouse_cell_at(content, Point::new(-10.0, -10.0), 10, 20),
        (0, 0)
    );
    assert_eq!(
        mouse_cell_at(content, Point::new(1000.0, 1000.0), 10, 20),
        (9, 19)
    );
}

#[test]
fn workspace_picker_supports_cancel_keyboard_choice_and_first_terminal() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, UiScale};
    use lgui::session::UiSession;
    use std::sync::Mutex;
    let exposed = Arc::new(Mutex::new(None));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 600.0, 400.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.explorer
                .model
                .restore(vec!["project-a".into(), "project-b".into()], vec![]);
            app.workspace
                .open_path("outside-project.txt".into(), String::new());
            app.editor.focused = true;
            app
        }));
        let tabs = crate::app::terminal_binding::test_store(cx, Some(state.clone()), || {
            TerminalTabs::restored(vec![], None)
        });
        let terminal_id = cx.use_stable_id();
        let terminal_focus = cx.focus_handle(terminal_id);
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id);
        *output.lock().unwrap() = Some((
            state.clone(),
            tabs.clone(),
            terminal_focus.clone(),
            editor_focus.clone(),
        ));
        let env = crate::app::key_actions::KeyEnv {
            state: state.clone(),
            git_store: cx.state_with(crate::features::git::GitStoreSnapshot::default),
            application: ApplicationContext::empty(Default::default()),
            editor_focus: editor_focus.clone(),
            editor_rect: viewport,
            terminal: None,
        };
        let menu = crate::app::terminal_view::menu(
            viewport,
            state,
            tabs,
            Arc::new(ApplicationHandle::new(|task| task(), || {})),
            terminal_focus,
            editor_focus,
        );
        crate::app::key_actions::attach(menu, env)
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs, terminal_focus, editor_focus) = exposed.lock().unwrap().clone().unwrap();
    let pending = || {
        state.update(|app| app.terminal_chrome.show_terminal = false);
        crate::app::terminal::toggle_panel(&state, &tabs, &editor_focus, &terminal_focus);
    };
    let context = ApplicationContext::empty(Default::default());
    fn press(
        session: &mut UiSession,
        context: &ApplicationContext,
        view: &AppView,
        viewport: UiRect,
        named: NamedKey,
    ) {
        let events = session.handle_input(InputEvent::Keyboard(key(
            LogicalKey::Named(named),
            Default::default(),
        )));
        session.dispatch_output(
            events,
            context,
            &lgui::window::WindowId::new("workspace-picker-test"),
        );
        session.render_view(view, viewport, UiScale::ONE);
    }
    pending();
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(
        session
            .tree()
            .nodes()
            .iter()
            .any(|n| n.text.as_deref() == Some("project-b"))
    );
    press(&mut session, &context, &view, viewport, NamedKey::Escape);
    assert!(state.get().terminal.ui.terminal_workspace_picker.is_none());
    assert!(tabs.get().is_empty());
    pending();
    session.render_view(&view, viewport, UiScale::ONE);
    press(&mut session, &context, &view, viewport, NamedKey::ArrowDown);
    press(&mut session, &context, &view, viewport, NamedKey::Enter);
    assert_eq!(tabs.get().tabs().len(), 1);
    assert_eq!(tabs.get().active().unwrap().cwd, Some("project-b".into()));
    assert_eq!(
        state.get().terminal.ui.terminal_workspace_root,
        Some("project-b".into())
    );
    assert!(state.get().terminal.ui.terminal_workspace_picker.is_none());
}

#[test]
fn resizing_adjacent_panes_preserves_other_widths_and_fits_narrow_windows() {
    let mut tabs = TerminalTabs::new();
    let first = tabs.active_id().unwrap();
    let second = tabs.split(first).unwrap();
    tabs.split(second);
    let bounds = UiRect::new(20.0, 0.0, 1020.0, 300.0);
    let before = session_rects(bounds, &tabs.active_group());
    tabs.resize_pair(first, second, 0.8);
    let after = session_rects(bounds, &tabs.active_group());
    assert!(after[0].width() > before[0].width());
    assert!(after[1].width() < before[1].width());
    assert!((after[2].left - before[2].left).abs() < 0.001);
    assert!((after[2].width() - before[2].width()).abs() < 0.001);
    assert!(after.iter().all(|pane| pane.width() >= 199.0));
    let narrow = session_rects(UiRect::new(0.0, 0.0, 90.0, 300.0), &tabs.active_group());
    assert_eq!(narrow.last().unwrap().right, 90.0);
    assert!(narrow.iter().all(|pane| pane.width() >= 29.0));
}

#[test]
fn split_panes_select_independently_preserve_drag_selection_and_route_input() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Mutex;

    let exposed = Arc::new(Mutex::new(
        None::<(AppContext, crate::app::terminal_binding::TerminalStore)>,
    ));
    let output = exposed.clone();
    let application = Arc::new(ApplicationHandle::new(|task| task(), || {}));
    // Wide enough that the tab names are not squeezed by the dock's own tools,
    // whatever the platform's fonts measure.
    let viewport = UiRect::new(0.0, 0.0, 720.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.terminal.ui.terminal_focused = true;
            app
        }));
        let tabs = crate::app::terminal_binding::test_store(cx, Some(state.clone()), || {
            let mut tabs = TerminalTabs::new();
            tabs.split(1);
            tabs
        });
        *output.lock().unwrap() = Some((state.clone(), tabs.clone()));
        let id = UiId::new("split-terminal-input");
        let focus = cx.focus_handle(id.clone());
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id.clone());
        let controller = tabs.get().active().unwrap().controller.clone();
        group(viewport)
            .child(
                Element::new(move |cx| {
                    UiElement::panel(
                        editor_id,
                        UiRect::new(0.0, 260.0, 720.0, 300.0),
                        VisualStyle::default(),
                    )
                    .children(cx.children)
                })
                .event_policy(EventPolicy::INTERACTIVE),
            )
            .child(render(
                UiRect::new(0.0, 0.0, 720.0, 260.0),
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
                260.0,
            ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs) = exposed.lock().unwrap().clone().unwrap();
    // Each tab is a rounded block shorter than the strip: the selected one in the
    // strong fill, the other faintly. There is no group background or per-tab
    // separator.
    let active = tabs.get().active_id().unwrap();
    for id in [1, 2] {
        let tab = session
            .tree()
            .node(&UiId::owned(format!("terminal-tab-{id}")))
            .unwrap();
        assert_eq!(tab.style.radius, 0.0);
        assert_eq!(tab.style.fill, None);
        assert!(
            session
                .tree()
                .node(&UiId::owned(format!("terminal-tab-separator-{id}")))
                .is_none()
        );
        let background = session
            .tree()
            .node(&UiId::owned(format!("terminal-tab-background-{id}")))
            .expect("every tab has a block");
        assert_eq!(background.style.radius, TAB_BLOCK_RADIUS);
        assert_eq!(
            background.style.fill,
            Some(if id == active {
                theme::c().active_tab
            } else {
                theme::c().active_line
            })
        );
        // The block is snapped to whole pixels; the tab is not.
        assert!((background.layout_rect.left - tab.layout_rect.left).abs() <= 0.5);
        assert!((background.layout_rect.right - tab.layout_rect.right).abs() <= 0.5);
        // Centred in the strip and shorter than it; an odd-height strip puts the
        // extra pixel on one side.
        assert!(background.layout_rect.height() <= TAB_BLOCK_H + 1.0);
        assert!(background.layout_rect.height() < tab.layout_rect.height());
        assert!(
            ((background.layout_rect.top - tab.layout_rect.top)
                - (tab.layout_rect.bottom - background.layout_rect.bottom))
                .abs()
                <= 1.0
        );
    }
    assert!(
        session
            .tree()
            .node(&UiId::new("terminal-tab-group-1"))
            .is_none(),
        "no background joins a split group"
    );
    // A line across the gap joins the two members, at the blocks' middle.
    let first = session.tree().node(&UiId::new("terminal-tab-1")).unwrap();
    let second = session.tree().node(&UiId::new("terminal-tab-2")).unwrap();
    let link = session
        .tree()
        .node(&UiId::new("terminal-tab-link-1"))
        .expect("split members are joined by a line");
    assert_eq!(link.style.fill, Some(theme::c().text_faint));
    // The line is snapped to whole pixels, the tabs are not.
    assert!((link.layout_rect.left - first.layout_rect.right).abs() <= 0.5);
    assert!((link.layout_rect.right - second.layout_rect.left).abs() <= 0.5);
    assert_eq!(link.layout_rect.height(), 1.0);
    let middle = (first.layout_rect.top + first.layout_rect.bottom) / 2.0;
    assert!((link.layout_rect.top - middle).abs() <= 1.0);
    assert!(
        session
            .tree()
            .node(&UiId::new("terminal-tab-link-2"))
            .is_none(),
        "the last member joins nothing"
    );
    assert_eq!(
        session
            .tree()
            .node(&UiId::new("split-terminal-input"))
            .unwrap()
            .ime_cursor_rect
            .unwrap()
            .left,
        // The second pane starts at half the width, plus the body's padding.
        720.0 / 2.0 + 13.0
    );
    assert_eq!(
        session
            .tree()
            .nodes()
            .iter()
            .filter(|node| node.text.as_deref() == Some(ShellKind::default().short_label()))
            .count(),
        2 // The two tab labels; the header has no shell selector label.
    );
    let context = ApplicationContext::empty(Default::default());
    // Both close controls stay visible without moving as the pointer crosses tabs.
    {
        let snapshot = tabs.get();
        let active = snapshot.active_id().unwrap();
        let inactive = snapshot
            .tabs()
            .iter()
            .find(|tab| tab.id != active)
            .unwrap()
            .id;
        let active_close = UiId::owned(format!("terminal-tab-close-{active}"));
        let inactive_close = UiId::owned(format!("terminal-tab-close-{inactive}"));
        let active_bounds = session.tree().node(&active_close).unwrap().hit_rect;
        let inactive_bounds = session.tree().node(&inactive_close).unwrap().hit_rect;

        let select = session
            .tree()
            .node(&UiId::owned(format!("terminal-tab-select-{inactive}")))
            .unwrap()
            .hit_rect;
        session.handle_input(InputEvent::PointerMove(lgui::core::PointerData::mouse(
            Point::new(
                (select.left + select.right) / 2.0,
                (select.top + select.bottom) / 2.0,
            ),
        )));
        session.render_view(&view, viewport, UiScale::ONE);
        let close_bounds = session.tree().node(&inactive_close).unwrap().hit_rect;
        session.handle_input(InputEvent::PointerMove(lgui::core::PointerData::mouse(
            Point::new((close_bounds.left + close_bounds.right) / 2.0, 10.0),
        )));
        session.render_view(&view, viewport, UiScale::ONE);
        assert!(session.tree().node(&inactive_close).is_some());

        session.handle_input(InputEvent::PointerMove(lgui::core::PointerData::mouse(
            Point::new(400.0, 240.0),
        )));
        session.render_view(&view, viewport, UiScale::ONE);
        assert_eq!(
            session.tree().node(&inactive_close).unwrap().hit_rect,
            inactive_bounds
        );
        assert_eq!(
            session.tree().node(&active_close).unwrap().hit_rect,
            active_bounds
        );
    }
    let add_point = named_point(&session, "New terminal");
    let mut send = |input| {
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("terminal-split-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
        session
            .tree()
            .node(&UiId::new("split-terminal-input"))
            .unwrap()
            .ime_cursor_rect
            .unwrap()
    };
    // The divider sits at half the width; dragging it moves it 50px to the right.
    let divider = PointerData::mouse(Point::new(360.5, 80.0));
    send(InputEvent::PointerDown {
        pointer: divider,
        button: PointerButton::Left,
    });
    assert_eq!(state.get().terminal.ui.terminal_split_drag, Some(1));
    let moved = PointerData::mouse(Point::new(410.0, 80.0));
    send(InputEvent::PointerMove(moved));
    assert_eq!(tabs.get().active_id(), Some(2));
    let layout = session_rects(
        UiRect::new(0.0, 0.0, 720.0, 260.0),
        &tabs.get().active_group(),
    );
    assert_eq!(layout[0].right, 410.0);
    assert!(pty_size_for_body(layout[0]).cols > pty_size_for_body(layout[1]).cols);
    send(InputEvent::PointerUp {
        pointer: moved,
        button: PointerButton::Left,
    });
    assert_eq!(state.get().terminal.ui.terminal_split_drag, None);
    let weights = tabs
        .get()
        .active_group()
        .iter()
        .map(|tab| tab.width_weight)
        .collect::<Vec<_>>();
    send(InputEvent::PointerMove(divider));
    assert_eq!(
        tabs.get()
            .active_group()
            .iter()
            .map(|tab| tab.width_weight)
            .collect::<Vec<_>>(),
        weights
    );

    let start = PointerData::mouse(Point::new(50.0, 80.0));
    let caret = send(InputEvent::PointerDown {
        pointer: start,
        button: PointerButton::Left,
    });
    assert_eq!(tabs.get().active_id(), Some(1));
    assert_eq!(caret.left, 12.0);
    let end = PointerData::mouse(Point::new(85.0, 80.0));
    send(InputEvent::PointerMove(end));
    send(InputEvent::PointerUp {
        pointer: end,
        button: PointerButton::Left,
    });
    assert!(!state.get().terminal.ui.selecting_terminal);
    let snapshot = tabs.get();
    let left = snapshot.tabs()[0].controller.clone();
    let right = snapshot.tabs()[1].controller.clone();
    assert!(!left.snapshot().selection.is_empty());
    assert!(right.snapshot().selection.is_empty());
    right.begin_selection(0, 0);
    right.extend_selection(0, 2);
    send(InputEvent::TextInput("left terminal input".into()));
    assert!(left.snapshot().selection.is_empty());
    assert!(!right.snapshot().selection.is_empty());

    let add = PointerData::mouse(add_point);
    send(InputEvent::PointerDown {
        pointer: add,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer: add,
        button: PointerButton::Left,
    });
    assert_eq!(tabs.get().tabs().len(), 3);
    assert_eq!(tabs.get().active_group().len(), 1);
    assert_eq!(tabs.get().saved_groups(), vec![0, 0, 1]);
    let panes = pane_rects(UiRect::new(0.0, 0.0, 720.0, 260.0), 2);
    assert_eq!(panes.len(), 2);
    assert_eq!(panes[0].right + 1.0, panes[1].left);
    assert!(pty_size_for_body(panes[0]).cols < pty_size(UiRect::new(0.0, 0.0, 720.0, 260.0)).cols);
}
