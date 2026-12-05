//! The terminal's vertical scrollbar and its drag.
use super::*;

pub(super) const SCROLLBAR_POLICY: EventPolicy = EventPolicy {
    hover: true,
    press: true,
    focus: false,
};

/// Where the thumb sits for the scrollback position: history rows, its geometry,
/// the track length it can travel, and its rect.
pub(super) fn scrollbar_geometry(
    track: UiRect,
    snapshot: &crate::features::terminal::TerminalSnapshot,
) -> (usize, crate::ui::editor::view::ThumbGeometry, f32, UiRect) {
    let history = snapshot.scrollback_rows;
    let rows = usize::from(snapshot.rows);
    // Scroll offsets count rows from the oldest line, as in the editor.
    let scroll = (history - snapshot.scrollback.min(history)) as f32;
    let geometry = thumb_geometry(
        track.top,
        track.height(),
        rows as f32,
        (history + rows) as f32,
        scroll,
    );
    let travel = track.height() - geometry.length;
    // Keep the pressed node alive until release if a program switches screens
    // or clears history during the drag. An empty rect paints no scrollbar.
    let thumb_rect = if history == 0 {
        UiRect::new(track.right, track.top, track.right, track.top)
    } else {
        UiRect::new(
            track.left + scrollbar::INSET,
            geometry.start,
            track.right - scrollbar::INSET,
            geometry.start + geometry.length,
        )
    };
    (history, geometry, travel, thumb_rect)
}

/// Ends the thumb drag when the pointer lifts on this session's scrollbar.
pub(super) fn scrollbar_release(
    state: Binding,
    session: SessionId,
) -> impl Fn(&mut lgui::core::UiEventContext) + Clone {
    move |cx| {
        state.ui.try_update(|ui| {
            if ui
                .terminal_scrollbar_drag
                .is_some_and(|(id, _)| id == session)
            {
                ui.terminal_scrollbar_drag = None;
                true
            } else {
                false
            }
        });
        cx.stop_propagation();
    }
}

pub(super) fn vertical_scrollbar(
    body: UiRect,
    snapshot: &crate::features::terminal::TerminalSnapshot,
    state: Binding,
    tabs: Sessions,
    focus: UiFocusHandle,
    session: SessionId,
    application: FrameRequest,
) -> Element {
    let track = UiRect::new(
        body.right - scrollbar::SIZE,
        body.top,
        body.right,
        body.bottom,
    );
    if track.height() <= 0.0 {
        return group(body);
    }
    let (history, geometry, travel, thumb_rect) = scrollbar_geometry(track, snapshot);
    let scroll_to = {
        let tabs = tabs.clone();
        let application = application.clone();
        move |pointer_y: f32, offset: f32| {
            let from_top =
                scroll_from_thumb(pointer_y - track.top - offset, travel, history as f32);
            tabs.run(Command::Scrollback {
                target: session,
                rows: history.saturating_sub(from_top.round() as usize),
            });
            application.request_frame();
        }
    };
    let drag_scroll_to = scroll_to.clone();
    let press = {
        let state = state.clone();
        let tabs = tabs.clone();
        move |cx: &mut lgui::core::UiEventContext, pointer_y: f32, offset: f32, jump: bool| {
            commands::select(&state, &tabs, session);
            focus.focus();
            state.ui.update(|ui| {
                ui.selecting_terminal = false;
                ui.selection_drag = None;
                ui.terminal_scrollbar_drag = Some((session, offset));
            });
            if jump {
                scroll_to(pointer_y, offset);
            }
            cx.stop_propagation();
        }
    };
    let drag = {
        let state = state.clone();
        let scroll_to = drag_scroll_to;
        move |cx: &mut lgui::core::UiEventContext, pointer_y: f32| {
            if let Some((id, offset)) = state.get().ui.terminal_scrollbar_drag
                && id == session
                && travel > 0.0
            {
                scroll_to(pointer_y, offset);
                cx.stop_propagation();
            }
        }
    };
    let release = scrollbar_release(state, session);
    let policy = SCROLLBAR_POLICY;
    let (track_press, track_drag, track_release) = (press.clone(), drag.clone(), release.clone());
    let track_hit = scrollbar::track(track)
        .key(format!("terminal-scrollbar-track-{session}"))
        .event_policy(policy)
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Left {
                // Jump with the thumb centred on the pointer, then keep dragging.
                track_press(cx, pointer.point.y, geometry.length / 2.0, true);
            }
        })
        .on_pointer_drag(move |cx, pointer| track_drag(cx, pointer.point.y))
        .on_pointer_up(move |cx, _| track_release(cx));
    let thumb = scrollbar::thumb(thumb_rect)
        .key(format!("terminal-scrollbar-thumb-{session}"))
        .event_policy(policy)
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Left {
                press(cx, pointer.point.y, pointer.point.y - geometry.start, false);
            }
        })
        .on_pointer_drag(move |cx, pointer| drag(cx, pointer.point.y))
        .on_pointer_up(move |cx, _| release(cx));
    group(track)
        .key(format!("terminal-scrollbar-{session}"))
        .child(track_hit)
        .child(thumb)
}
