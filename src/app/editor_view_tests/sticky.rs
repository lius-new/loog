use super::*;

/// A class over the whole text with a method of thirty lines in it, by indentation.
fn nested() -> String {
    let mut text = String::from("class A {\n  fn m() {\n");
    for n in 0..28 {
        text.push_str(&format!("    body {n};\n"));
    }
    text.push_str("  }\n  other;\n}\n");
    text
}

#[test]
fn pinned_headers_are_drawn_over_the_code_and_a_click_moves_to_them() {
    use crate::ui::editor_binding::Binding;
    use lgui::{
        application::{AppView, ApplicationContext},
        core::{InputEvent, Point, PointerData, UiScale},
        session::UiSession,
    };
    let application = ApplicationContext::empty(Default::default());
    let _text = crate::ui::test_support::install_text_environment(&application);
    let rect = UiRect::new(0.0, 0.0, 640.0, 300.0);
    let line_h = fonts::editor().line_h;
    let scale = UiScale::new(1.0);
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let view: AppView = Arc::new(move |cx| {
        let mut initial = document(&nested());
        initial.editor.focused = true;
        initial.preferences.values_mut().smooth_caret = false;
        initial.workspace.set_active_scroll(0.0, 10.0 * line_h);
        let state = AppContext::detached(cx.state(initial));
        *output.lock().unwrap() = Some(state.clone());
        let git = cx.state(GitStoreSnapshot::default());
        let base = crate::app::editor_view::binding(state.clone(), git, PaneId::new(1), rect);
        let binding = Binding::new(
            move || {
                crate::app::editor_view::snapshot(
                    state.get(),
                    GitStoreSnapshot::default(),
                    PaneId::new(1),
                    rect,
                )
            },
            move |event| base.send(event),
            |_| None,
        );
        let id = UiId::new("sticky-test");
        let focus = cx.focus_handle(id.clone());
        crate::ui::editor::view::render(PaneId::new(1), rect, binding, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, scale);
    let named = |session: &UiSession, name: &str| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
            .map(|n| n.layout_rect)
    };
    // The class header holds the first slot and the method header the second.
    let class = named(&session, "Go to line 1").expect("class header is pinned");
    let method = named(&session, "Go to line 2").expect("method header is pinned");
    assert_eq!((class.top, class.bottom), (0.0, line_h));
    assert_eq!((method.top, method.bottom), (line_h, 2.0 * line_h));
    assert!(named(&session, "Go to line 3").is_none());

    let at = Point::new(300.0, method.top + line_h / 2.0);
    let pointer = PointerData::mouse(at);
    for input in [
        InputEvent::PointerMove(pointer),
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
            &application,
            &lgui::window::WindowId::new("sticky-test"),
        );
        session.render_view(&view, rect, scale);
    }
    let state = exposed.lock().unwrap().clone().unwrap().get();
    // The caret is on the method's line, which sits under the class header.
    assert_eq!(state.workspace.active_editor().unwrap().line_col().0, 1);
    assert_eq!(state.workspace.active_scroll().1, 0.0);
    assert!(
        named(&session, "Go to line 1").is_none(),
        "nothing is pinned at the top"
    );
}
