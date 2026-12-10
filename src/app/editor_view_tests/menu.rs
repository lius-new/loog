use super::*;

#[test]
fn editor_menu_executes_its_intent_and_keeps_editor_focus() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::Arc;
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 500.0, 300.0);
    let app = ApplicationContext::empty(Default::default());
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state(document("hello")));
        let git = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let scene = state.get();
        let mut root = group(viewport).child(render(
            PaneId::new(1),
            viewport,
            state.clone(),
            git,
            id,
            focus.clone(),
        ));
        if let Some(pos) = scene.editor.menu {
            root = root.child(crate::app::editor_view::menu(
                viewport, viewport, pos, state, focus,
            ));
        }
        root
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let mut click = |point, button| {
        for input in [
            InputEvent::PointerDown {
                pointer: PointerData::mouse(point),
                button,
            },
            InputEvent::PointerUp {
                pointer: PointerData::mouse(point),
                button,
            },
        ] {
            let events = session.handle_input(input);
            session.dispatch_output(events, &app, &lgui::window::WindowId::new("menu-test"));
            session.render_view(&view, viewport, UiScale::ONE);
        }
    };
    click(Point::new(100.0, 10.0), PointerButton::Right);
    assert_eq!(state.get().editor.menu, Some((100.0, 10.0)));
    // The final row is Select All; menu rows retain focus and emit a core command.
    click(
        Point::new(120.0, 10.0 + 4.0 + 5.0 * 28.0 + 14.0),
        PointerButton::Left,
    );
    let value = state.get();
    assert!(value.editor.menu.is_none());
    assert_eq!(
        value.workspace.active_editor().unwrap().selected_text(),
        Some("hello")
    );
    assert!(value.editor.focused);
}

/// A server's diagnostics are drawn as underlines in the real editor view, from the
/// server process to the scene tree.
#[test]
fn diagnostics_from_a_server_are_underlined_in_the_editor() {
    use lgui::{
        core::{InputEvent, Point, PointerData, UiScale},
        session::UiSession,
    };
    let LanguageHarness {
        mut session,
        view,
        context,
        state,
        tasks,
        runtime,
        rect,
    } = LanguageHarness::new("fn a() {}\nsecond line\n", &["--diagnostics"]);
    // Make the services see the document, then wait for the server's answer.
    state.update(|app| app.editor.syntax_revision = app.editor.syntax_revision.wrapping_add(1));
    // The underline is a wave stroked in the error colour.
    let squiggle = |session: &UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.path.is_some()
                    && node
                        .path_style
                        .stroke
                        .is_some_and(|stroke| stroke.color == theme::c().error)
            })
            .map(|node| node.paint_bounds)
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let underline = loop {
        tasks.run_all();
        session.render_view(&view, rect, UiScale::ONE);
        if let Some(bounds) = squiggle(&session) {
            break bounds;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no underline was drawn; infos {:?}; services {}; docs {:?}",
            runtime
                .language_services()
                .map(|s| s.capability_sources(None)),
            runtime.language_services().is_some(),
            state
                .get()
                .workspace
                .documents
                .values()
                .map(|d| (
                    d.is_text(),
                    d.meta.local_path().unwrap().to_path_buf(),
                    d.meta.lang.name().to_owned()
                ))
                .collect::<Vec<_>>()
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    // The scrollbar's ruler marks the line inside the track.
    assert!(
        session.tree().nodes().iter().any(|node| {
            node.style == lgui::prelude::VisualStyle::filled(theme::c().error)
                && node.layout_rect.left > rect.right - crate::ui::editor::view::SCROLLBAR_SIZE
                && node.layout_rect.right <= rect.right
        }),
        "no ruler mark for the error"
    );
    // The pointer over the underlined text opens its message.
    let has_message = |session: &UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("fake error"))
    };
    assert!(!has_message(&session));
    let over = Point::new(
        (underline.left + underline.right) / 2.0,
        underline.top - 4.0,
    );
    let send = |session: &mut UiSession, input| {
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("diagnostic-test"),
        );
        session.render_view(&view, rect, UiScale::ONE);
    };
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(over)),
    );
    assert!(has_message(&session), "no hover card over the underline");
    assert!(
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some("fake")),
        "the card names the reporting tool"
    );
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(Point::new(700.0, 300.0))),
    );
    assert!(
        !has_message(&session),
        "the card stays after the pointer left"
    );
}
