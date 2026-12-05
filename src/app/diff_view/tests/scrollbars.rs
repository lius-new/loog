//! Scrollbar dragging and change navigation.

use super::*;

#[test]
fn inline_scrollbars_drag_and_release_outside_the_track() {
    scrollbars_drag_and_release(false);
}

#[test]
fn split_scrollbars_drag_and_release_outside_the_track() {
    scrollbars_drag_and_release(true);
}

pub(super) fn scrollbars_drag_and_release(split: bool) {
    use crate::features::git::DiffTarget;
    use crate::features::git::diff_document::DiffDocument;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{
        InputEvent, Point, PointerButton, PointerData, UiEventKind, UiEventPayload, UiScale,
    };
    use lgui::prelude::group;
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 500.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            // The scrollbars show only for a hovered editor.
            app.editor.focused = true;
            app.editor.editor_hovered = Some(PaneId::new(1));
            app.git.ui.split_diff = split;
            app.workspace.open_diff(DiffDocument::added(
                "test-repo".into(),
                "long.txt".into(),
                DiffTarget::HeadToWorktree,
                &format!("{}\n", "x".repeat(200)).repeat(100),
            ));
            app
        }));
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id);
        let drag_state = state.clone();
        let up_state = state.clone();
        group(viewport)
            .on_event_capture(UiEventKind::PointerMove, move |_, payload| {
                if let UiEventPayload::PointerMove { pointer } = payload {
                    drag_state.try_update(|app| {
                        drag_scrollbars(app, viewport, pointer.point.x, pointer.point.y)
                    });
                }
            })
            .on_event_capture(UiEventKind::PointerUp, move |_, _| {
                up_state.try_update(crate::app::editor::finish_scrollbar_drag);
            })
            .child(render(
                PaneId::new(1),
                viewport,
                state,
                cx.state(crate::features::git::GitStoreSnapshot::default()),
                focus,
            ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let context = ApplicationContext::empty(Default::default());
    let mut send = |input| {
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("diff-scrollbar-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let pointer = |x, y| PointerData::mouse(Point::new(x, y));
    let body_top = TOOLBAR_H;

    if split {
        let body = UiRect::new(0.0, TOOLBAR_H, viewport.right, viewport.bottom);
        let sash = crate::ui::diff_split::Columns::new(body, 0.5).gutter.left;
        send(InputEvent::PointerDown {
            pointer: pointer(sash, 80.0),
            button: PointerButton::Left,
        });
        assert_eq!(state.get().editor.diff_split.drag, Some(PaneId::new(1)));
        send(InputEvent::PointerMove(pointer(900.0, 80.0)));
        assert!(state.get().editor.diff_split.ratio > 0.5);
        assert!(
            (split_middle(body, state.get().editor.diff_split.ratio) - (body.right - 200.0)).abs()
                < 0.01
        );
        send(InputEvent::PointerUp {
            pointer: pointer(900.0, 80.0),
            button: PointerButton::Left,
        });
        assert_eq!(state.get().editor.diff_split.drag, None);
        let ratio = state.get().editor.diff_split.ratio;
        send(InputEvent::PointerMove(pointer(20.0, 80.0)));
        assert_eq!(state.get().editor.diff_split.ratio, ratio);
    }

    // Grab the thumb, then move away from its strip and beyond the viewport.
    send(InputEvent::PointerDown {
        pointer: pointer(496.0, body_top + 4.0),
        button: PointerButton::Left,
    });
    assert!(state.get().editor.editor_vertical_scrollbar_dragging);
    send(InputEvent::PointerMove(pointer(30.0, 500.0)));
    let bottom = state.get().workspace.active_scroll().1;
    assert!(bottom > 0.0);
    send(InputEvent::PointerUp {
        pointer: pointer(30.0, 500.0),
        button: PointerButton::Left,
    });
    assert!(!state.get().editor.editor_vertical_scrollbar_dragging);
    send(InputEvent::PointerMove(pointer(30.0, body_top)));
    assert_eq!(state.get().workspace.active_scroll().1, bottom);

    // Clicking the track jumps toward the pointer and starts a new drag.
    send(InputEvent::PointerDown {
        pointer: pointer(499.0, body_top + 40.0),
        button: PointerButton::Left,
    });
    assert!(state.get().workspace.active_scroll().1 < bottom);
    send(InputEvent::PointerUp {
        pointer: pointer(499.0, body_top + 40.0),
        button: PointerButton::Left,
    });

    let left = code_left(viewport, split);
    send(InputEvent::PointerDown {
        pointer: pointer(left + 4.0, 296.0),
        button: PointerButton::Left,
    });
    assert!(state.get().editor.editor_horizontal_scrollbar_dragging);
    send(InputEvent::PointerMove(pointer(900.0, 100.0)));
    let right = state.get().workspace.active_scroll().0;
    assert!(right > 0.0);
    send(InputEvent::PointerUp {
        pointer: pointer(900.0, 100.0),
        button: PointerButton::Left,
    });
    assert!(!state.get().editor.editor_horizontal_scrollbar_dragging);
    send(InputEvent::PointerMove(pointer(left, 100.0)));
    assert_eq!(state.get().workspace.active_scroll().0, right);
    send(InputEvent::PointerDown {
        pointer: pointer(left + 30.0, 299.0),
        button: PointerButton::Left,
    });
    assert!(state.get().workspace.active_scroll().0 < right);
    send(InputEvent::PointerUp {
        pointer: pointer(left + 30.0, 299.0),
        button: PointerButton::Left,
    });
}

#[test]
fn change_counter_tracks_the_nearest_change_above_the_viewport() {
    let starts = vec![3, 10, 20];
    assert_eq!(current_change_number(&starts, 0), Some(1));
    assert_eq!(current_change_number(&starts, 10), Some(2));
    assert_eq!(current_change_number(&starts, 19), Some(2));
    assert_eq!(current_change_number(&[], 19), None);
}

#[test]
fn change_navigation_wraps_in_both_directions() {
    let mut app = AppState::new();
    app.workspace.open_path("a.txt".into(), "text".into());
    navigate_change(&mut app, &[2, 8], true);
    assert_eq!(app.workspace.active_scroll().1, 2.0 * row_h());
    app.workspace.set_active_scroll(0.0, 8.0 * row_h());
    navigate_change(&mut app, &[2, 8], true);
    assert_eq!(app.workspace.active_scroll().1, 2.0 * row_h());
    navigate_change(&mut app, &[2, 8], false);
    assert_eq!(app.workspace.active_scroll().1, 8.0 * row_h());
}
