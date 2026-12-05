//! One session's pane: pointer, press and wheel input over its screen.
use super::*;

#[allow(clippy::too_many_arguments)]
/// What a session surface's input handlers share.
pub(super) struct Pane {
    pub(super) state: Binding,
    pub(super) tabs: Sessions,
    pub(super) focus: UiFocusHandle,
    pub(super) application: FrameRequest,
    pub(super) session_id: u64,
    pub(super) content: UiRect,
    pub(super) rows: u16,
    pub(super) cols: u16,
}

/// Click, hover, press, drag and release on a session's text.
pub(super) fn attach_session_pointer(mut terminal: Element, p: &Pane) -> Element {
    let Pane {
        session_id,
        content,
        ..
    } = *p;
    let (screen_rows, screen_cols) = (p.rows, p.cols);
    let terminal_tabs = p.tabs.clone();
    let terminal_focus = p.focus.clone();
    let state = p.state.clone();
    let application = p.application.clone();
    let focus_on_click = terminal_focus.clone();
    let click_tabs = terminal_tabs.clone();
    let click_state = state.clone();
    terminal = terminal.on_click(move || {
        commands::select(&click_state, &click_tabs, session_id);
        focus_on_click.focus();
    });

    // lgui wheel payloads contain the delta only. Retain the latest pointer
    // cell in the session controller across redraws for application reports.
    let mouse_tabs = terminal_tabs.clone();
    let mouse_state = state.clone();
    let mouse_application = application.clone();
    terminal = terminal.on_pointer_move(move |_cx, pointer| {
        let (row, col) = mouse_cell_at(content, pointer.point, screen_rows, screen_cols);
        commands::mouse_position(&mouse_tabs, session_id, row, col);
        // Underline the link under the pointer while Ctrl (Cmd) is held.
        let modifiers = mouse_state.get().modifiers;
        let hover = (modifiers.ctrl() || modifiers.meta()).then_some((row, col));
        if commands::link_hover(&mouse_tabs, session_id, hover) {
            mouse_application.request_frame();
        }
    });
    terminal = attach_session_press(terminal, p);
    let drag_tabs = terminal_tabs.clone();
    let drag_state = state.clone();
    let drag_application = application.clone();
    terminal = terminal.on_pointer_drag(move |cx, pointer| {
        if drag_state.get().ui.selecting_terminal {
            let (row, col) = cell_at(content, pointer.point, screen_rows, screen_cols);
            commands::extend_selection(&drag_tabs, session_id, row, col);
            let point = pointer.point;
            drag_state
                .ui
                .try_update(|app| match app.selection_drag.as_mut() {
                    Some(drag) if drag.point != point => {
                        drag.point = point;
                        true
                    }
                    _ => false,
                });
            drag_application.request_frame();
            cx.stop_propagation();
        }
    });
    let select_up_state = state.clone();
    terminal = terminal.on_pointer_up(move |_cx, _pointer| {
        select_up_state.ui.try_update(|app| {
            app.selection_drag = None;
            std::mem::take(&mut app.selecting_terminal)
        });
    });
    terminal
}

/// Pressing in the text: link opening, selection start and the right-click copy or paste.
pub(super) fn attach_session_press(mut terminal: Element, p: &Pane) -> Element {
    let Pane {
        session_id,
        content,
        ..
    } = *p;
    let (screen_rows, screen_cols) = (p.rows, p.cols);
    let terminal_tabs = p.tabs.clone();
    let terminal_focus = p.focus.clone();
    let state = p.state.clone();
    let application = p.application.clone();
    let select_input_tabs = terminal_tabs.clone();
    let select_tabs = terminal_tabs.clone();
    let select_focus = terminal_focus.clone();
    let select_state = state.clone();
    let select_application = application.clone();
    terminal = terminal.on_pointer_down_with_button(move |cx, pointer, button| {
        if !content.contains(pointer.point) {
            return;
        }
        if !commands::select(&select_state, &select_tabs, session_id) {
            return;
        }
        select_focus.focus();
        let (row, col) = cell_at(content, pointer.point, screen_rows, screen_cols);
        match button {
            PointerButton::Left => {
                let (cell_row, cell) =
                    mouse_cell_at(content, pointer.point, screen_rows, screen_cols);
                let modifiers = select_state.get().modifiers;
                // Ctrl-click (Cmd on macOS) opens a link; elsewhere it selects.
                if (modifiers.ctrl() || modifiers.meta())
                    && commands::open_link(&select_input_tabs, session_id, cell_row, cell)
                {
                    cx.stop_propagation();
                    return;
                }
                let extend = select_state.get().modifiers.shift();
                commands::press_selection(&select_input_tabs, session_id, row, col, cell, extend);
                select_state.ui.update(|app| {
                    app.selecting_terminal = true;
                    app.selection_drag = Some(SelectionDrag {
                        session: session_id,
                        content,
                        point: pointer.point,
                        rows: screen_rows,
                        cols: screen_cols,
                    });
                });
            }
            // Right click copies a selection, or pastes when there is none.
            PointerButton::Right => {
                let clipboard = cx.application().clipboard();
                let result = commands::clipboard(
                    &select_input_tabs,
                    session_id,
                    commands::ClipboardShortcut::CopyOrPaste,
                    clipboard.as_ref(),
                );
                commands::report_clipboard_error(&select_state, result);
            }
            _ => return,
        }
        select_application.request_frame();
    });

    terminal
}

/// Wheel: zoom, scrollback and mouse reports.
pub(super) fn attach_session_wheel(mut terminal: Element, p: &Pane) -> Element {
    let Pane { session_id, .. } = *p;
    let terminal_tabs = p.tabs.clone();
    let state = p.state.clone();
    let application = p.application.clone();
    let wheel_tabs = terminal_tabs.clone();
    let wheel_application = application.clone();
    let wheel_state = state.clone();
    terminal = terminal.on_wheel(move |cx, delta| {
        // Zoom wins over scrollback and over mouse reports to the program.
        if crate::ui::wheel_zoom::is_zoom(delta) {
            let steps = crate::ui::wheel_zoom::steps(delta);
            if steps != 0 {
                wheel_state.run(Command::Zoom(steps));
            }
            cx.stop_propagation();
            return;
        }
        let lines = match delta.unit {
            WheelUnit::Lines => delta.y,
            WheelUnit::Pixels => delta.y / (terminal_line_h() * 3.0),
        };
        if lines.is_finite() && lines != 0.0 {
            commands::wheel(
                &wheel_tabs,
                session_id,
                lines,
                keys::modifiers(wheel_state.get().modifiers),
            );
            wheel_application.request_frame();
            cx.stop_propagation();
        }
    });
    terminal
}

/// What one session's surface is drawn with: the sessions, its focus handle and id, and the window.
pub(crate) struct SessionHost {
    pub terminal_tabs: Sessions,
    pub terminal_focus: UiFocusHandle,
    pub terminal_id: UiId,
    pub application: FrameRequest,
    pub cursor_blink_visible: bool,
}

pub(crate) fn render_session(
    body: UiRect,
    state: Binding,
    host: SessionHost,
    controller: SessionId,
    session_id: u64,
    focused: bool,
) -> Element {
    let SessionHost {
        terminal_tabs,
        terminal_focus,
        terminal_id,
        application,
        cursor_blink_visible,
    } = host;
    let rect = body;
    let snapshot = terminal_tabs.screen(controller);
    let content = UiRect::new(
        body.left + BODY_PAD_X,
        body.top + BODY_PAD_Y,
        body.right - BODY_PAD_RIGHT,
        body.bottom - BODY_PAD_Y,
    );
    let cursor_rect = terminal_cursor_rect(content, snapshot.cursor, snapshot.rows, snapshot.cols);
    let mut semantics = Semantics::new(SemanticRole::TextInput)
        .name(format!("{} terminal", snapshot.shell_name))
        .description("Interactive integrated terminal");
    semantics.state.multiline = true;

    let mut terminal = Element::new(move |cx| {
        UiElement::panel(terminal_id, rect, VisualStyle::filled(theme::c().bg))
            .ime_cursor_rect(cursor_rect)
            .children(cx.children)
    })
    .event_policy(EventPolicy {
        hover: true,
        press: true,
        focus: false,
    })
    .semantics(semantics);

    let pane = Pane {
        state: state.clone(),
        tabs: terminal_tabs.clone(),
        focus: terminal_focus.clone(),
        application: application.clone(),
        session_id,
        content,
        rows: snapshot.rows,
        cols: snapshot.cols,
    };
    terminal = attach_session_pointer(terminal, &pane);
    terminal = attach_session_wheel(terminal, &pane);

    // Default cursors inherit in lgui, so keep the text cursor off the
    // scrollbar's ancestors and apply it only to the screen content.
    // A hand over a Ctrl-hovered link shows that a click opens it.
    let screen_cursor = if snapshot.link.is_some() {
        CursorIcon::Pointer
    } else {
        CursorIcon::Text
    };
    terminal = terminal.child(
        render_screen(content, &snapshot, focused, cursor_blink_visible).cursor(screen_cursor),
    );
    let ui = state.get().ui;
    let emphasized = ui.hovered_terminal == Some(session_id)
        || ui
            .terminal_scrollbar_drag
            .is_some_and(|(id, _)| id == session_id);
    // Like the file drawer and the editor, the scrollbar shows only while the
    // pointer is over the pane, the terminal has keyboard focus, or its thumb
    // is dragged. It overlays the text, so hiding it does not move it.
    if (emphasized || focused) && (snapshot.scrollback_rows > 0 || emphasized) {
        terminal = terminal.child(vertical_scrollbar(
            body,
            &snapshot,
            state,
            terminal_tabs,
            terminal_focus,
            session_id,
            application,
        ));
    }
    terminal
}
