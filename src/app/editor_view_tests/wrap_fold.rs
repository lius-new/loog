use super::*;

#[test]
fn reading_aids_render_only_when_enabled_and_do_not_modify_source() {
    use lgui::{application::AppView, core::UiScale, session::UiSession};
    use std::sync::Arc;
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let rect = UiRect::new(0.0, 0.0, 800.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let mut initial = document("\t  call([中]);\n");
        initial.preferences.values_mut().editor.show_whitespace = true;
        let id = initial.workspace.active_document().unwrap();
        initial.workspace.documents.get_mut(&id).unwrap().meta.lang =
            crate::domain::language::builtin("rust");
        crate::app::editing::configure_all(&mut initial);
        initial.workspace.active_editor_mut().unwrap().set_cursor(8);
        let state = AppContext::detached(cx.state(initial));
        let git = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = UiId::new("reading-aids-test");
        let focus = cx.focus_handle(id.clone());
        render(PaneId::new(1), rect, state, git, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let count = |session: &UiSession, name: &str| {
        session
            .tree()
            .nodes()
            .iter()
            .filter(|n| {
                n.semantics
                    .as_ref()
                    .is_some_and(|s| s.name.as_deref() == Some(name))
            })
            .count()
    };
    assert_eq!(count(&session, "Matching bracket"), 2);
    assert!(count(&session, "Indent guide") > 0);
    for mark in ["→", "·", "¬"] {
        assert!(
            session
                .tree()
                .nodes()
                .iter()
                .any(|n| n.text.as_deref() == Some(mark)),
            "{mark}"
        );
    }
    let state = exposed.lock().unwrap().clone().unwrap();
    state.update(|app| {
        let settings = &mut app.preferences.values_mut().editor;
        settings.show_whitespace = false;
        settings.match_brackets = false;
        settings.indent_guides = false;
        crate::app::editing::configure_all(app);
    });
    session.render_view(&view, rect, UiScale::ONE);
    assert_eq!(count(&session, "Matching bracket"), 0);
    assert_eq!(count(&session, "Indent guide"), 0);
    assert!(
        !session
            .tree()
            .nodes()
            .iter()
            .any(|n| n.text.as_deref() == Some("¬"))
    );
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        "\t  call([中]);\n"
    );
    assert!(!state.get().workspace.active_editor().unwrap().can_undo());
}

#[test]
fn soft_wrap_keeps_paint_hits_navigation_selection_ime_and_resize_in_agreement() {
    use lgui::{
        application::{AppView, ApplicationContext},
        core::{ImeEvent, InputEvent, NamedKey, Point, PointerData, UiScale},
        session::UiSession,
    };
    use loog_editor_core::text::{Assoc, Selection};
    use std::sync::Arc;
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let bounds = Arc::new(Mutex::new(UiRect::new(0.0, 0.0, 220.0, 300.0)));
    let layout = bounds.clone();
    let application = ApplicationContext::empty(Default::default());
    let environment = application.clone();
    let _fonts = crate::ui::test_support::install_text_environment(&application);
    let source = format!("{}\r\nsecond", "a中😀e\u{301}\t".repeat(30));
    let initial_text = source.clone();
    let view: AppView = Arc::new(move |cx| {
        let rect = *layout.lock().unwrap();
        let mut initial = document(&initial_text);
        initial.editor.focused = true;
        initial.preferences.values_mut().editor.soft_wrap = true;
        initial.preferences.values_mut().smooth_caret = false;
        crate::app::editing::configure_all(&mut initial);
        let state = AppContext::detached(cx.state(initial));
        let git = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = UiId::new("soft-wrap-editor");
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
    let rect = *bounds.lock().unwrap();
    session.render_view(&view, rect, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let send = |session: &mut UiSession, input| {
        session.dispatch_input(
            input,
            &application,
            &lgui::window::WindowId::new("soft-wrap"),
        );
        let viewport = *bounds.lock().unwrap();
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let get_map = || crate::app::editing::active_projection(&state.get(), *bounds.lock().unwrap());
    let map = get_map();
    assert!(map.wrapped());
    assert!(map.len() > 10);
    let left = fonts::editor().gutter_w() + theme::CODE_PAD;
    for row in 0..5 {
        let app = state.get();
        let buffer = app.workspace.active_editor().unwrap();
        let source_row = map.row(&buffer, row);
        let metrics = crate::ui::editor::projection::metrics(rect, left, &buffer, &map);
        assert_eq!(metrics.max_x, 0.0);
        let (x, y) = crate::ui::editor::projection::caret(
            &buffer,
            &map,
            Selection::caret(source_row.range.start),
            left,
            rect.top,
            0.0,
            metrics.viewport_w,
        );
        assert!(x < rect.right);
        drop(app);
        let pointer = PointerData::mouse(Point::new(x + 0.1, y + 4.0));
        send(
            &mut session,
            InputEvent::PointerDown {
                pointer,
                button: PointerButton::Left,
            },
        );
        send(
            &mut session,
            InputEvent::PointerUp {
                pointer,
                button: PointerButton::Left,
            },
        );
        assert_eq!(
            state.get().workspace.active_editor().unwrap().cursor(),
            source_row.range.start,
            "row {row}"
        );
    }
    let key = |key, modifiers| {
        InputEvent::Keyboard(KeyboardEvent {
            state: KeyState::Down,
            key: LogicalKey::Named(key),
            modifiers,
            ..Default::default()
        })
    };
    send(
        &mut session,
        key(NamedKey::ArrowDown, KeyModifiers::empty()),
    );
    let app = state.get();
    let ed = app.workspace.active_editor().unwrap();
    let row = map.caret_row(&ed, ed.cursor(), ed.selection_state().wrap_affinity);
    assert_eq!(row, 5);
    drop(app);
    send(&mut session, key(NamedKey::End, KeyModifiers::empty()));
    let before = state.get().workspace.active_editor().unwrap().cursor();
    assert_eq!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .selection_state()
            .wrap_affinity,
        Assoc::Before
    );
    send(
        &mut session,
        key(NamedKey::ArrowRight, KeyModifiers::empty()),
    );
    assert_eq!(
        state.get().workspace.active_editor().unwrap().cursor(),
        before
    );
    assert_eq!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .selection_state()
            .wrap_affinity,
        Assoc::After
    );
    send(&mut session, key(NamedKey::ArrowDown, KeyModifiers::SHIFT));
    assert!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .selection()
            .is_some()
    );
    send(
        &mut session,
        InputEvent::Ime(ImeEvent::Preedit {
            text: "zhong".into(),
            cursor: Some(0..5),
        }),
    );
    let ime = ime_cursor_rect(&state.get(), rect);
    assert!(ime.top >= rect.top && ime.bottom <= rect.bottom);
    send(
        &mut session,
        InputEvent::Ime(ImeEvent::Commit("中文".into())),
    );
    assert!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .text()
            .contains("中文")
    );
    assert!(
        state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .text()
            .ends_with("\r\nsecond")
    );
    for width in [180.0, 420.0, 220.0] {
        *bounds.lock().unwrap() = UiRect::new(0.0, 0.0, width, 300.0);
        let rect = *bounds.lock().unwrap();
        session.render_view(&view, rect, UiScale::ONE);
        let app = state.get();
        let buffer = app.workspace.active_editor().unwrap();
        let map = get_map();
        let metrics = crate::ui::editor::projection::metrics(rect, left, &buffer, &map);
        let at = map.row(&buffer, 2).range.start;
        let (x, y) = crate::ui::editor::projection::caret(
            &buffer,
            &map,
            Selection::caret(at),
            left,
            0.0,
            0.0,
            metrics.viewport_w,
        );
        assert_eq!(
            crate::ui::editor::projection::hit(
                &buffer,
                &map,
                rect,
                left,
                metrics,
                (0.0, 0.0),
                (x + 0.1, y + 4.0),
            )
            .0,
            at
        );
    }
    let previous = state
        .get()
        .workspace
        .active_editor()
        .unwrap()
        .text()
        .to_owned();
    send(
        &mut session,
        InputEvent::Keyboard(KeyboardEvent {
            state: KeyState::Down,
            key: LogicalKey::Character("z".into()),
            modifiers: KeyModifiers::ALT,
            ..Default::default()
        }),
    );
    assert!(!get_map().wrapped());
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        previous
    );
    state.update(|app| {
        app.workspace.active_editor_mut().unwrap().undo();
    });
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        source
    );
}

#[test]
fn folding_controls_hide_source_and_keep_wrapped_hits_caret_and_expansion_correct() {
    use lgui::{
        application::{AppView, ApplicationContext},
        core::{InputEvent, Point, PointerData, UiScale},
        session::UiSession,
    };
    use std::sync::Arc;
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let rect = UiRect::new(0.0, 0.0, 240.0, 350.0);
    let application = ApplicationContext::empty(Default::default());
    let source = "fn long_function_name_with_parameters() {\n  hidden();\n}\nnext\n";
    let view: AppView = Arc::new(move |cx| {
        let mut initial = document(source);
        initial.editor.focused = true;
        initial.preferences.values_mut().editor.soft_wrap = true;
        initial.preferences.values_mut().smooth_caret = false;
        crate::app::editing::configure_all(&mut initial);
        let id = initial.workspace.active_document().unwrap();
        let doc = &initial.workspace.documents[&id];
        let stamp = doc.stamp(id);
        let range = 0..doc.buffer.line_start(3);
        crate::app::folding::publish_syntax(
            &mut initial,
            stamp,
            Some(Arc::from(std::slice::from_ref(&range))),
        );
        let state = AppContext::detached(cx.state(initial));
        let git = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = UiId::new("fold-controls-test");
        let focus = cx.focus_handle(id.clone());
        render(PaneId::new(1), rect, state, git, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let send = |session: &mut UiSession, input| {
        session.dispatch_input(
            input,
            &application,
            &lgui::window::WindowId::new("fold-controls"),
        );
        session.render_view(&view, rect, UiScale::ONE);
    };
    let click = |session: &mut UiSession, name: &str| {
        let r = session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
            .unwrap()
            .layout_rect;
        let pointer = PointerData::mouse(Point::new(
            (r.left + r.right) / 2.0,
            (r.top + r.bottom) / 2.0,
        ));
        send(
            session,
            InputEvent::PointerDown {
                pointer,
                button: PointerButton::Left,
            },
        );
        send(
            session,
            InputEvent::PointerUp {
                pointer,
                button: PointerButton::Left,
            },
        );
    };
    click(&mut session, "Fold code at line 1");
    let app = state.get();
    let id = app.workspace.active().unwrap();
    let map = crate::app::editing::projection(&app, id, rect);
    assert!(map.folded());
    assert!(map.wrapped());
    assert!(map.hidden(
        &app.workspace.active_editor().unwrap(),
        source.find("hidden").unwrap()
    ));
    assert!(
        !session
            .tree()
            .nodes()
            .iter()
            .any(|n| n.text.as_deref().is_some_and(|t| t.contains("hidden")))
    );
    drop(app);
    let app = state.get();
    let buffer = app.workspace.active_editor().unwrap();
    let target = source.find("next").unwrap();
    let left = fonts::editor().gutter_w() + theme::CODE_PAD;
    let metrics = crate::ui::editor::projection::metrics(rect, left, &buffer, &map);
    let (x, y) = crate::ui::editor::projection::caret(
        &buffer,
        &map,
        loog_editor_core::text::Selection::caret(target),
        left,
        0.0,
        0.0,
        metrics.viewport_w,
    );
    drop(app);
    let pointer = PointerData::mouse(Point::new(x + 1.0, y + 4.0));
    send(
        &mut session,
        InputEvent::PointerDown {
            pointer,
            button: PointerButton::Left,
        },
    );
    send(
        &mut session,
        InputEvent::PointerUp {
            pointer,
            button: PointerButton::Left,
        },
    );
    assert_eq!(
        state.get().workspace.active_editor().unwrap().line_col().0,
        3
    );
    click(&mut session, "Expand folded lines");
    assert!(!crate::app::editing::active_projection(&state.get(), rect).folded());
    assert_eq!(
        state.get().workspace.active_editor().unwrap().text(),
        source
    );
    assert!(!state.get().workspace.active_editor().unwrap().can_undo());
}

#[test]
fn lsp_folding_fallback_is_versioned_and_late_results_do_not_fold_a_switched_tab() {
    let log = std::env::temp_dir().join(format!(
        "loog-fold-late-{}-{}.jsonl",
        std::process::id(),
        LANGUAGE_CASES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let path = log.to_string_lossy().to_string();
    let mut h = LanguageHarness::configured(
        "fn f() {\n body();\n}\nnext\n",
        &[
            "--features",
            "folding",
            "--defer-feature-replies",
            "--log",
            &path,
        ],
        |app| {
            // The server is asked here without being listed as a provider, so the
            // indentation would fold at once; this test is about the server's answer.
            app.preferences.values_mut().editor.fold_by_indent = false;
        },
    );
    h.until_ready();
    let first = h.state.get().workspace.active().unwrap();
    let count_requests = || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter(|line| {
                serde_json::from_str::<serde_json::Value>(line)
                    .ok()
                    .is_some_and(|v| {
                        v.get("method").and_then(|v| v.as_str())
                            == Some("textDocument/foldingRange")
                    })
            })
            .count()
    };
    let before = count_requests();
    crate::app::folding::command(&h.state, crate::app::folding::FoldAction::Fold, h.rect);
    h.until("the folding request to reach the server", |_| {
        count_requests() > before
    });
    let target = h.state.get().workspace.active_path().unwrap().to_path_buf();
    h.state.update(|app| {
        app.workspace
            .test_open_view("fold-other.txt".into(), "other".into());
    });
    crate::app::test_support::language::saved(
        &h.state,
        target,
        Arc::new("fn f() {\n body();\n}\nnext\n".into()),
    );
    h.until("the folding reply after the save barrier", |h| {
        h.state.try_update(crate::app::folding::tick);
        let app = h.state.get();
        !crate::app::folding::markers(&app, first, &(0..100)).is_empty()
    });
    assert!(!crate::app::editing::projection(&h.state.get(), first, h.rect).folded());
    assert_eq!(
        h.state.get().workspace.active_editor().unwrap().text(),
        "other"
    );
    h.state.update(|app| {
        app.workspace.set_active(first);
    });
    crate::app::folding::command(&h.state, crate::app::folding::FoldAction::Fold, h.rect);
    h.render();
    assert!(crate::app::editing::active_projection(&h.state.get(), h.rect).folded());
    let _ = std::fs::remove_file(log);
}
