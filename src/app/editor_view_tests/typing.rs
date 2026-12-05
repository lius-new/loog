use super::*;

#[test]
fn typed_delimiters_and_ime_commits_take_distinct_paths_through_editor_events() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{ImeEvent, InputEvent, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Arc;
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let rect = UiRect::new(0.0, 0.0, 600.0, 300.0);
    let application = ApplicationContext::empty(Default::default());
    let view: AppView = Arc::new(move |cx| {
        let mut initial = document("");
        initial.editor.focused = true;
        let state = AppContext::detached(cx.state(initial));
        let git = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = UiId::new("pair-editor-test");
        let focus = cx.focus_handle(id.clone());
        render(PaneId::new(1), rect, state, git, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let mut send = |input| {
        session.dispatch_input(
            input,
            &application,
            &lgui::window::WindowId::new("pair-test"),
        );
        session.render_view(&view, rect, UiScale::ONE);
    };
    let pointer = PointerData::mouse(Point::new(
        fonts::editor().gutter_w() + theme::CODE_PAD + 1.0,
        5.0,
    ));
    send(InputEvent::PointerDown {
        pointer,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer,
        button: PointerButton::Left,
    });
    send(InputEvent::Ime(ImeEvent::Commit("{".into())));
    assert_eq!(state.get().workspace.active_editor().unwrap().text(), "{}");
    send(InputEvent::Ime(ImeEvent::Preedit {
        text: "中文".into(),
        cursor: None,
    }));
    send(InputEvent::Ime(ImeEvent::Commit("中文()".into())));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "{中文()}"
    );
    send(InputEvent::Ime(ImeEvent::Commit("}".into())));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "{中文()}"
    );
    assert_eq!(
        state.get().workspace.active_editor().unwrap().cursor(),
        "{中文()}".len()
    );
}

#[test]
fn document_tab_width_changes_paint_geometry_hits_and_ime_columns_together() {
    use loog_editor_core::text::EditingOptions;
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let rect = UiRect::new(0.0, 0.0, 800.0, 300.0);
    let left = fonts::editor().gutter_w() + theme::CODE_PAD;
    let mut positions = Vec::new();
    for width in [2, 4, 8] {
        let mut buffer = TextBuffer::new("\t中文\te\u{301}😀");
        buffer.configure(EditingOptions {
            tab_width: width,
            ..Default::default()
        });
        let metrics = scroll_metrics(rect, left, &buffer);
        let x = document_caret(
            &buffer,
            0,
            1,
            left,
            0.0,
            rect.right,
            (0.0, metrics.viewport_w),
        );
        positions.push(x);
        assert_eq!(
            cursor_offset_from_point(&buffer, rect, left, metrics, (0.0, 0.0), (x + 0.01, 5.0),),
            1
        );
        for column in [1, 2, 3, 4, 6] {
            let at = buffer.offset_at_char_column(0, column);
            let x = document_caret(
                &buffer,
                0,
                column,
                left,
                0.0,
                rect.right,
                (0.0, metrics.viewport_w),
            );
            assert_eq!(
                cursor_offset_from_point(&buffer, rect, left, metrics, (0.0, 0.0), (x + 0.01, 5.0),),
                buffer.grapheme_floor(at)
            );
        }
    }
    assert!(positions[0] < positions[1] && positions[1] < positions[2]);
}

#[test]
fn line_shortcuts_dispatch_through_real_source_editor_and_undo_in_order() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, NamedKey, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Arc;
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let rect = UiRect::new(0.0, 0.0, 600.0, 300.0);
    let application = ApplicationContext::empty(Default::default());
    let environment = application.clone();
    let view: AppView = Arc::new(move |cx| {
        let mut initial = document("one\ntwo\n");
        initial.editor.focused = true;
        let id = initial.workspace.active_document().unwrap();
        initial.workspace.documents.get_mut(&id).unwrap().meta.lang =
            crate::domain::language::builtin("rust");
        let state = AppContext::detached(cx.state(initial));
        let git = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = UiId::new("line-shortcut-test");
        let focus = cx.focus_handle(id.clone());
        let env = crate::app::key_actions::KeyEnv {
            state: state.clone(),
            git_store: git.clone(),
            application: environment.clone(),
            editor_focus: focus.clone(),
            editor_rect: rect,
            terminal: None,
        };
        crate::app::key_actions::attach(
            group(rect).child(render(PaneId::new(1), rect, state, git, id, focus)),
            env,
        )
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let mut send = |input| {
        session.dispatch_input(
            input,
            &application,
            &lgui::window::WindowId::new("line-shortcuts"),
        );
        session.render_view(&view, rect, UiScale::ONE);
    };
    let pointer = PointerData::mouse(Point::new(
        fonts::editor().gutter_w() + theme::CODE_PAD + 1.0,
        fonts::editor().line_h + 5.0,
    ));
    send(InputEvent::PointerDown {
        pointer,
        button: PointerButton::Left,
    });
    send(InputEvent::PointerUp {
        pointer,
        button: PointerButton::Left,
    });
    let key = |key, modifiers| {
        InputEvent::Keyboard(KeyboardEvent {
            state: KeyState::Down,
            key,
            modifiers,
            ..Default::default()
        })
    };
    send(key(LogicalKey::Named(NamedKey::ArrowUp), KeyModifiers::ALT));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "two\none\n"
    );
    send(key(
        LogicalKey::Named(NamedKey::ArrowDown),
        KeyModifiers::ALT | KeyModifiers::SHIFT,
    ));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "two\ntwo\none\n"
    );
    let secondary = if cfg!(target_os = "macos") {
        KeyModifiers::META
    } else {
        KeyModifiers::CONTROL
    };
    send(key(LogicalKey::Character("/".into()), secondary));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "two\n// two\none\n"
    );
    send(key(
        LogicalKey::Character("k".into()),
        secondary | KeyModifiers::SHIFT,
    ));
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "two\none\n"
    );
    for expected in [
        "two\n// two\none\n",
        "two\ntwo\none\n",
        "two\none\n",
        "one\ntwo\n",
    ] {
        send(key(LogicalKey::Character("z".into()), secondary));
        assert_eq!(
            state.get().workspace.active_editor().unwrap().text(),
            expected
        );
    }
}
