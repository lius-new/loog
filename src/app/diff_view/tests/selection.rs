//! Selecting code across changes and copying it.

use super::*;

#[test]
fn dragging_across_changes_selects_code_and_copy_uses_the_clipboard() {
    use crate::ui::fonts;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};
    for split in [false, true] {
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, 900.0, 600.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.git.ui.split_diff = split;
                app.workspace.open_diff(sample_overview(0));
                app
            }));
            *output.lock().unwrap() = Some(state.clone());
            let store = cx.state_with(GitStoreSnapshot::default);
            let id = cx.use_stable_id();
            let focus = cx.focus_handle(id.clone());
            let pane = state.get().workspace.active_pane();
            super::super::render(
                pane,
                viewport,
                state.clone(),
                crate::app::git_view::binding(&state, &store),
                id,
                focus,
                crate::app::editor_view::binding(state.clone(), store.clone(), pane, viewport),
            )
        });
        let context = ApplicationContext::empty(Default::default());
        let _text = crate::ui::test_support::install_text_environment(&context);
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        assert!(!state.get().editor.focused, "nothing has focus yet");
        let find = |session: &UiSession, label: &str| {
            session
                .tree()
                .nodes()
                .iter()
                .find(|node| node.text.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("missing {label}"))
                .layout_rect
        };
        let char_w = fonts::editor().char_w;
        let start = find(&session, "    open_changes(repository, file);");
        let end = find(&session, "    show_all_changes();");
        let down = Point::new(
            start.left + 3.0 * char_w + 1.0,
            (start.top + start.bottom) / 2.0,
        );
        let drag = Point::new(end.left + 10.0 * char_w + 1.0, (end.top + end.bottom) / 2.0);
        for input in [
            InputEvent::PointerDown {
                pointer: PointerData::mouse(down),
                button: PointerButton::Left,
            },
            InputEvent::PointerMove(PointerData::mouse(drag)),
            InputEvent::PointerUp {
                pointer: PointerData::mouse(drag),
                button: PointerButton::Left,
            },
        ] {
            let events = session.handle_input(input);
            session.dispatch_output(
                events,
                &context,
                &lgui::window::WindowId::new("changes-select-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        }
        let selection = state.get().editor.diff_selection.expect("a selection");
        assert!(!selection.dragging && !selection.is_empty());

        let clipboard = Arc::new(TestClipboard::default());
        assert!(key_action(&state, Action::Copy, clipboard.clone()));
        let copied = clipboard.0.lock().unwrap().clone().unwrap();
        let expected = if split {
            " open_changes(repository, file);\n}\nfn on_click() {\n    show_a"
        } else {
            " open_changes(repository, file);\n}\nfn on_click() {\n    show_file_diff();\n    show_a"
        };
        assert_eq!(copied, expected, "split={split}");

        assert!(key_action(&state, Action::Cancel, clipboard.clone()));
        assert!(state.get().editor.diff_selection.is_none());
        assert!(!key_action(&state, Action::Copy, clipboard.clone()));
    }
}
