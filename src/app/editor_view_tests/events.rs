use super::*;

/// Exercise real lgui hit testing, focus and event dispatch without opening a native window.
#[test]
fn editor_events_route_drag_selection_shortcuts_and_ime_commit() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{ImeEvent, InputEvent, Point, PointerData, UiScale, dispatch_runtime_output};
    use lgui::session::UiSession;
    use std::sync::Arc;
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 500.0, 300.0);
    let app = ApplicationContext::empty(Default::default());
    let view_app = app.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state(document("hello world\nsecond")));
        let git_store = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        // Shortcuts reach the editor through the keymap, as in the app root.
        let env = crate::app::key_actions::KeyEnv {
            state: state.clone(),
            git_store: git_store.clone(),
            application: view_app.clone(),
            editor_focus: focus.clone(),
            editor_rect: viewport,
            terminal: None,
        };
        crate::app::key_actions::attach(
            group(viewport).child(render(
                PaneId::new(1),
                viewport,
                state,
                git_store,
                id,
                focus,
            )),
            env,
        )
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let mut send = |input| {
        let events = session.handle_input(input);
        let mut prevented = false;
        dispatch_runtime_output(
            events,
            &app,
            &lgui::window::WindowId::new("editor-test"),
            |action| session.handle_default_action(action),
            |cx| prevented |= cx.default_prevented(),
        );
        session.render_view(&view, viewport, UiScale::ONE);
        prevented
    };
    let left = fonts::editor().gutter_w() + theme::CODE_PAD;
    let pointer =
        |column: f32| PointerData::mouse(Point::new(left + column * fonts::editor().char_w, 5.0));
    send(InputEvent::PointerDown {
        pointer: pointer(0.0),
        button: PointerButton::Left,
    });
    send(InputEvent::PointerMove(pointer(5.0)));
    send(InputEvent::PointerUp {
        pointer: pointer(5.0),
        button: PointerButton::Left,
    });
    assert_eq!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .selected_text(),
        Some("hello")
    );
    let key = |key, modifiers| {
        InputEvent::Keyboard(KeyboardEvent {
            state: KeyState::Down,
            key,
            modifiers,
            ..Default::default()
        })
    };
    let shortcut = if cfg!(target_os = "macos") {
        KeyModifiers::META
    } else {
        KeyModifiers::CONTROL
    };
    assert!(send(key(
        LogicalKey::Named(lgui::core::NamedKey::Tab),
        KeyModifiers::empty()
    )));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "  hello world\nsecond"
    );
    send(key(LogicalKey::Character("z".into()), shortcut));
    assert_eq!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .selected_text(),
        Some("hello")
    );
    send(InputEvent::Ime(ImeEvent::Preedit {
        text: "nihao".into(),
        cursor: Some(0..5),
    }));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "hello world\nsecond"
    );
    send(InputEvent::Ime(ImeEvent::Commit("你好".into())));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "你好 world\nsecond"
    );
    assert!(state.get().editor.ime.is_none());
    send(key(LogicalKey::Character("z".into()), shortcut));
    assert_eq!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .selected_text(),
        Some("hello")
    );
}

#[test]
fn smooth_caret_keeps_input_and_ime_logical_and_snaps_during_drag_or_context_changes() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{ImeEvent, InputEvent, NamedKey, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Arc;

    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 500.0, 300.0);
    let application = ApplicationContext::empty(Default::default());
    let view_app = application.clone();
    let view: AppView = Arc::new(move |cx| {
        let mut initial = document(&format!("hello world\n{}", "line\n".repeat(40)));
        initial.editor.focused = true;
        let state = AppContext::detached(cx.state(initial));
        let git = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = UiId::new("smooth-editor-test");
        let focus = cx.focus_handle(id.clone());
        let env = crate::app::key_actions::KeyEnv {
            state: state.clone(),
            git_store: git.clone(),
            application: view_app.clone(),
            editor_focus: focus.clone(),
            editor_rect: viewport,
            terminal: None,
        };
        crate::app::key_actions::attach(
            group(viewport).child(render(PaneId::new(1), viewport, state, git, id, focus)),
            env,
        )
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let send = |session: &mut UiSession, input| {
        session.dispatch_input(
            input,
            &application,
            &lgui::window::WindowId::new("smooth-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let caret = |session: &UiSession| {
        let node = session.tree().node(&UiId::new("editor-caret-1")).unwrap();
        let layer = session.tree().node(node.parent.as_ref().unwrap()).unwrap();
        let transform = layer.compositing_layer.unwrap().transform;
        node.layout_rect
            .translate(transform.translation_x(), transform.translation_y())
    };
    // UiSession has no native text service. Use the editor's existing
    // fallback metrics for the painted target, and check IME geometry separately.
    let logical = |state: &AppContext| {
        let app = state.get();
        let buffer = app.workspace.active_editor().unwrap();
        let (line, col) = buffer.line_col();
        let left = viewport.left + fonts::editor().gutter_w() + theme::CODE_PAD;
        let layout = layout_line(
            buffer.line(line),
            left,
            line as f32 * fonts::editor().line_h,
            viewport.right,
        );
        (caret_x(layout.as_ref(), col).unwrap_or(
            left + buffer.display_column(buffer.cursor()) as f32 * fonts::editor().char_w,
        ) - app.workspace.active_scroll().0)
            .round()
    };
    let left = fonts::editor().gutter_w() + theme::CODE_PAD;
    let pointer =
        |column| PointerData::mouse(Point::new(left + column * fonts::editor().char_w, 5.0));
    send(
        &mut session,
        InputEvent::PointerDown {
            pointer: pointer(0.0),
            button: PointerButton::Left,
        },
    );
    send(
        &mut session,
        InputEvent::PointerUp {
            pointer: pointer(0.0),
            button: PointerButton::Left,
        },
    );
    let start = caret(&session);
    send(&mut session, InputEvent::TextInput("中".into()));
    assert!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .text()
            .starts_with("中hello")
    );
    assert_eq!(
        state.get().workspace.active_editor().unwrap().cursor(),
        "中".len()
    );
    // Typing places the caret with the new character; only navigation slides.
    assert!(logical(&state) > start.left);
    assert_eq!(
        caret(&session).left,
        logical(&state),
        "the caret must not trail the character just typed"
    );
    assert_eq!(
        session
            .tree()
            .node(&UiId::new("smooth-editor-test"))
            .unwrap()
            .ime_cursor_rect
            .unwrap()
            .left
            .round(),
        super::ime_cursor_rect(&state.get(), viewport).left.round()
    );
    let displayed = caret(&session);
    send(
        &mut session,
        InputEvent::Keyboard(KeyboardEvent {
            state: KeyState::Down,
            key: LogicalKey::Named(NamedKey::ArrowRight),
            ..Default::default()
        }),
    );
    assert_eq!(
        caret(&session),
        displayed,
        "navigation retargets without jumping"
    );
    session.advance(0.0);
    session.advance(40.0);
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(caret(&session).left > displayed.left && caret(&session).left < logical(&state));
    session.advance(0.0);
    session.advance(80.0);
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(caret(&session).left, logical(&state));

    let before_click = caret(&session);
    send(
        &mut session,
        InputEvent::PointerDown {
            pointer: pointer(8.0),
            button: PointerButton::Left,
        },
    );
    assert_eq!(
        caret(&session),
        before_click,
        "single-click placement should animate"
    );
    send(&mut session, InputEvent::PointerMove(pointer(10.0)));
    assert!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .selection()
            .is_some()
    );
    assert_eq!(
        caret(&session).left,
        logical(&state),
        "drag selection must track immediately"
    );
    send(
        &mut session,
        InputEvent::PointerUp {
            pointer: pointer(10.0),
            button: PointerButton::Left,
        },
    );
    send(&mut session, InputEvent::TextInput("x".into()));
    send(
        &mut session,
        InputEvent::Ime(ImeEvent::Preedit {
            text: "ni".into(),
            cursor: Some(0..0),
        }),
    );
    assert_eq!(
        caret(&session).left,
        logical(&state),
        "composition cancels visual motion"
    );
    send(&mut session, InputEvent::Ime(ImeEvent::Commit("你".into())));
    assert!(state.get().editor.ime.is_none());
    state.update(|app| app.preferences.values_mut().smooth_caret = false);
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(
        caret(&session).left,
        logical(&state),
        "turning off motion snaps an active animation"
    );
    state.update(|app| {
        app.preferences.values_mut().smooth_caret = true;
        app.workspace.active_editor_mut().unwrap().set_cursor(0);
    });
    session.render_view(&view, viewport, UiScale::ONE);
    state.update(|app| app.workspace.set_active_scroll(0.0, 1.0));
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(
        caret(&session).left,
        logical(&state),
        "scrolling snaps even while moving"
    );
    state.update(|app| app.editor.focused = false);
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(session.tree().node(&UiId::new("editor-caret-1")).is_none());
    state.update(|app| {
        app.editor.focused = true;
        app.workspace.active_editor_mut().unwrap().set_cursor(4);
    });
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(
        caret(&session).left,
        logical(&state),
        "focus restoration starts at the logical caret"
    );
    state.update(|app| {
        app.workspace
            .open_path("other.txt".into(), "other file".into());
    });
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(
        caret(&session).left,
        logical(&state),
        "switching files snaps immediately"
    );
}

#[test]
fn conflict_buttons_take_the_pointer_cursor_over_the_code() {
    use crate::features::git::conflict::ConflictRegion;
    use lgui::application::AppView;
    use lgui::core::{Point, UiScale};
    use lgui::session::UiSession;
    use std::sync::Arc;

    let viewport = UiRect::new(0.0, 0.0, 700.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(
            cx.state(document("a\n<<<<<<< x\nL\n=======\nR\n>>>>>>> y\nafter\n")),
        );
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let git_store = cx.state(GitStoreSnapshot {
            conflicts: BTreeMap::from([(
                "editing-test.txt".into(),
                Arc::from(vec![ConflictRegion {
                    start: 2,
                    current: 3..4,
                    separator: 4,
                    incoming: 5..6,
                    end: 6,
                }]),
            )])
            .into(),
            ..Default::default()
        });
        group(viewport).child(render(
            PaneId::new(1),
            viewport,
            state,
            git_store,
            id,
            focus,
        ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);

    // The last button ends 8px left of the scrollbar, on the opening line.
    let line_h = crate::ui::fonts::editor().line_h;
    let button = Point::new(
        viewport.right - crate::ui::editor::view::SCROLLBAR_SIZE - 8.0 - 6.0,
        line_h + 2.0 + line_h / 2.0,
    );
    assert_eq!(
        session.tree().cursor_at(button),
        Some(CursorIcon::Pointer),
        "the text layer must not cover the buttons"
    );
    // Beside the buttons the code keeps its text cursor.
    assert_eq!(
        session.tree().cursor_at(Point::new(150.0, 10.0 * line_h)),
        Some(CursorIcon::Text)
    );
}

#[test]
fn scrollbars_show_only_while_the_editor_is_hovered_or_revealed() {
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Arc;

    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 500.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(
            cx.state(document(&format!("{}\n", "line".repeat(100)).repeat(100))),
        );
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let git_store = cx.state(GitStoreSnapshot::default());
        render(PaneId::new(1), viewport, state, git_store, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    // Thumbs are the only square panels filled with the dim text color.
    let thumbs = |session: &UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .filter(|node| node.style.fill == Some(theme::c().text_dim) && node.style.radius == 0.0)
            .count()
    };

    // Neither hovered nor revealed: no scrollbars.
    state.update(|app| {
        app.editor.focused = false;
        app.editor.editor_hovered = None;
    });
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(thumbs(&session), 0);

    // Keyboard focus alone does not keep them.
    state.update(|app| app.editor.focused = true);
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(thumbs(&session), 0);

    // Scrolling the text away from the pointer, as the caret does, shows them.
    state.update(|app| app.editor.scrollbar_reveal.shown = Some(PaneId::new(1)));
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(thumbs(&session) > 0);
    state.update(|app| app.editor.scrollbar_reveal.shown = None);

    // So does the pointer over the pane, without focus.
    state.update(|app| {
        app.editor.focused = false;
        app.editor.editor_hovered = Some(PaneId::new(1));
    });
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(thumbs(&session) > 0);

    // Leaving hides them again.
    state.update(|app| app.editor.editor_hovered = None);
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(thumbs(&session), 0);
}

#[test]
fn scrollbar_release_survives_editor_child_reordering() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerData, UiEventKind, UiEventPayload, UiScale};
    use lgui::session::UiSession;
    use std::sync::Arc;

    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 500.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = document(&format!("{}\n", "line".repeat(100)).repeat(100));
            // The scrollbars show only for a hovered editor.
            app.editor.focused = true;
            app.editor.editor_hovered = Some(PaneId::new(1));
            app
        }));
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let git_store = cx.state(GitStoreSnapshot::default());

        let drag_state = state.clone();
        let up_state = state.clone();
        group(viewport)
            .on_event_capture(UiEventKind::PointerMove, move |_cx, payload| {
                if let UiEventPayload::PointerMove { pointer } = payload {
                    drag_state.try_update(|app| {
                        drag_scrollbars(app, viewport, pointer.point.x, pointer.point.y)
                    });
                }
            })
            .on_event_capture(UiEventKind::PointerUp, move |_cx, _payload| {
                up_state.try_update(finish_scrollbar_drag);
            })
            .child(render(
                PaneId::new(1),
                viewport,
                state,
                git_store,
                id,
                focus,
            ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let app = ApplicationContext::empty(Default::default());
    let thumb_point = Point::new(viewport.right - 4.0, 10.0);
    let thumb_id = session.tree().hit_test(thumb_point).unwrap().id;
    let idle_style = session.tree().node(&thumb_id).unwrap().style;
    assert_eq!(session.tree().cursor_at(thumb_point), None);
    assert_eq!(
        session
            .tree()
            .cursor_at(Point::new(viewport.right - 1.0, 100.0)),
        None
    );
    assert_eq!(
        session
            .tree()
            .cursor_at(Point::new(150.0, viewport.bottom - 4.0)),
        None
    );
    assert_eq!(
        session
            .tree()
            .cursor_at(Point::new(viewport.right - 4.0, viewport.bottom - 4.0)),
        None
    );
    assert_eq!(
        session.tree().cursor_at(Point::new(150.0, 10.0)),
        Some(CursorIcon::Text)
    );
    let events = session.handle_input(InputEvent::PointerMove(PointerData::mouse(thumb_point)));
    session.dispatch_output(events, &app, &lgui::window::WindowId::new("scrollbar-test"));
    session.render_view(&view, viewport, UiScale::ONE);
    // Scrollbars have two states, so hovering the thumb changes nothing.
    let hover_style = session.tree().node(&thumb_id).unwrap().style;
    assert_eq!(hover_style, idle_style);
    let mut send = |input| {
        let events = session.handle_input(input);
        session.dispatch_output(events, &app, &lgui::window::WindowId::new("scrollbar-test"));
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let pointer = |x, y| PointerData::mouse(Point::new(x, y));

    send(InputEvent::PointerDown {
        pointer: pointer(viewport.right - 4.0, 10.0),
        button: PointerButton::Left,
    });
    send(InputEvent::PointerMove(pointer(100.0, 260.0)));
    assert!(state.get().editor.editor_vertical_scrollbar_dragging);
    assert!(state.get().workspace.active_scroll().1 > 0.0);

    send(InputEvent::PointerUp {
        pointer: pointer(100.0, 260.0),
        button: PointerButton::Left,
    });
    assert!(!state.get().editor.editor_vertical_scrollbar_dragging);
    let released_scroll = state.get().workspace.active_scroll().1;

    send(InputEvent::PointerMove(pointer(100.0, 20.0)));
    assert_eq!(state.get().workspace.active_scroll().1, released_scroll);
}
