//! The bottom panel frame: header, tools, session bodies and the resize handle.
use super::*;
use crate::features::localization::{tr, tr_with};

/// What the panel's parts share: the state, the sessions, focus handles and the
/// tab the header acts on.
pub(super) struct Panel {
    pub(super) state: Binding,
    pub(super) tabs: Sessions,
    pub(super) focus: UiFocusHandle,
    pub(super) editor_focus: UiFocusHandle,
    pub(super) application: FrameRequest,
    pub(super) active: u64,
    pub(super) rect: UiRect,
}

/// Keyboard, text and focus input of the terminal surface.
pub(super) fn attach_terminal_input(
    mut terminal: Element,
    p: &Panel,
    application_cursor: bool,
    win32_input: bool,
) -> Element {
    let state = p.state.clone();
    let terminal_tabs = p.tabs.clone();
    let application = p.application.clone();
    let active_tab_id = p.active;
    let input_tabs = terminal_tabs.clone();
    let input_application = application.clone();
    terminal = terminal.on_input(move |cx, input| {
        if !input.is_empty() {
            commands::write(&input_tabs, active_tab_id, input.as_bytes());
            input_application.request_frame();
            cx.stop_propagation();
        }
    });

    let key_tabs = terminal_tabs.clone();
    let key_application = application.clone();
    let key_state = state.clone();
    terminal = terminal.on_key_down(move |cx, event| {
        if let Some(bytes) = keys::key_bytes_in_mode(event, application_cursor, win32_input) {
            if win32_input {
                key_state
                    .ui
                    .update(|ui| ui.pressed_keys.press(active_tab_id, event));
            }
            if keys::is_modifier(event) {
                commands::protocol_input(&key_tabs, active_tab_id, &bytes);
            } else {
                commands::write(&key_tabs, active_tab_id, &bytes);
            }
            key_application.request_frame();
            cx.prevent_default();
            cx.stop_propagation();
        }
    });

    let release_state = state.clone();
    let release_tabs = terminal_tabs.clone();
    terminal = terminal.on_key_up(move |cx, event| {
        let mut releases = Vec::new();
        release_state.ui.try_update(|ui| {
            releases = ui.pressed_keys.release(event);
            !releases.is_empty()
        });
        for (target, event) in releases {
            if release_tabs.screen(target).win32_input_mode
                && let Some(bytes) = keys::key_bytes_in_mode(&event, application_cursor, true)
            {
                commands::protocol_input(&release_tabs, target, &bytes);
                cx.prevent_default();
                cx.stop_propagation();
            }
        }
    });

    let focus_state = state.clone();
    terminal = terminal.on_focus(move |_cx| {
        focus_state.run(Command::Focus);
    });
    let blur_state = state.clone();
    let blur_tabs = terminal_tabs.clone();
    terminal = terminal.on_blur(move |_cx| {
        let mut releases = Vec::new();
        blur_state.ui.update(|ui| {
            ui.terminal_focused = false;
            releases = ui.pressed_keys.release_all();
        });
        for (target, event) in releases {
            if blur_tabs.screen(target).win32_input_mode
                && let Some(bytes) = keys::key_bytes_in_mode(&event, application_cursor, true)
            {
                commands::protocol_input(&blur_tabs, target, &bytes);
            }
        }
    });

    terminal
}

/// The header's buttons: stop, new tab, shell menu, split, search, more,
/// maximize and collapse, with the rules between them.
pub(super) fn tool_buttons(
    mut terminal: Element,
    p: &Panel,
    tools: &header::Layout,
    header: UiRect,
    session_count: usize,
    shell_menu_open: bool,
) -> Element {
    terminal = run_buttons(terminal, p, tools, session_count, shell_menu_open);
    terminal = search_buttons(terminal, p, tools);
    window_buttons(terminal, p, tools, header)
}

/// Stop, new tab, shell menu and split.
pub(super) fn run_buttons(
    mut terminal: Element,
    p: &Panel,
    tools: &header::Layout,
    session_count: usize,
    shell_menu_open: bool,
) -> Element {
    let state = p.state.clone();
    let terminal_tabs = p.tabs.clone();
    let terminal_focus = p.focus.clone();
    let application = p.application.clone();
    let active_tab_id = p.active;
    let app_state = state.get();
    let selected_shell = app_state.ui.terminal_shell_selection.and_then(|kind| {
        app_state
            .shell_options
            .iter()
            .find(|option| option.kind == kind && option.available())
    });
    let new_shell = selected_shell.map(|option| option.kind);
    let tool_color = theme::c().text_soft;
    if let Some(stop) = tools.stop {
        let stop_tabs = terminal_tabs.clone();
        let stop_focus = terminal_focus.clone();
        let stop_application = application.clone();
        terminal = terminal.child(header::button(
            "terminal-stop",
            stop,
            "terminal-stop",
            tr("Stop running program"),
            false,
            theme::c().error,
            move || {
                // The same byte a keyboard Ctrl+C sends to the foreground program.
                commands::write(&stop_tabs, active_tab_id, &[0x03]);
                stop_application.request_frame();
                stop_focus.focus();
            },
        ));
    }
    let add_tabs = terminal_tabs.clone();
    let add_state = state.clone();
    let add_focus = terminal_focus.clone();
    // The chosen shell has no visible label any more, so name it for assistive
    // technology and tests.
    let new_name = selected_shell.map_or_else(
        || tr("New terminal").to_owned(),
        |option| tr_with("New terminal: {name}", &[("name", &option.name)]),
    );
    terminal = terminal.child(header::button(
        "terminal-new-tab",
        tools.new,
        "plus",
        new_name,
        false,
        tool_color,
        move || {
            if commands::new_from_target(&add_state, &add_tabs, active_tab_id, new_shell).is_none()
            {
                return;
            }
            add_focus.focus();
        },
    ));
    let menu_tabs = terminal_tabs.clone();
    let menu_state = state.clone();
    let menu_focus = terminal_focus.clone();
    terminal = terminal.child(header::button(
        "terminal-shell-menu",
        tools.shell,
        header::CHEVRON_DOWN_ICON,
        tr("Choose shell"),
        shell_menu_open,
        tool_color,
        move || {
            if !commands::shell_menu(&menu_state, &menu_tabs, active_tab_id) {
                return;
            }
            menu_focus.focus();
        },
    ));
    let split_tabs = terminal_tabs.clone();
    let split_focus = terminal_focus.clone();
    terminal = terminal.child(header::button(
        "terminal-split",
        tools.split,
        "terminal-split",
        tr("Split terminal"),
        session_count > 1,
        tool_color,
        move || {
            if commands::split(&split_tabs, active_tab_id).is_some() {
                split_focus.focus();
            }
        },
    ));
    terminal
}

/// Search and the "more" menu.
pub(super) fn search_buttons(mut terminal: Element, p: &Panel, tools: &header::Layout) -> Element {
    let state = p.state.clone();
    let active_tab_id = p.active;
    let app_state = state.get();
    let tool_color = theme::c().text_soft;
    let menu_target = app_state
        .ui
        .terminal_tab_context_menu
        .as_ref()
        .filter(|menu| menu.target == active_tab_id);
    let more_open = menu_target.is_some_and(|menu| menu.kind == TerminalTabMenuKind::More);

    let find_open = app_state
        .ui
        .terminal_search
        .as_ref()
        .is_some_and(|bar| bar.target == active_tab_id);
    let find_state = state.clone();
    // The magnifier's mass sits toward its handle, leaving more empty space on
    // the left of the box; the box grows on the right while the glyph stays put.
    let search_box = UiRect::new(
        tools.search.left,
        tools.search.top,
        tools.search.right + SEARCH_BOX_EXTRA,
        tools.search.bottom,
    );
    terminal = terminal.child(header::button_in(
        "terminal-search",
        search_box,
        tools.search,
        header::Glyph {
            icon: header::SEARCH_ICON,
            name: tr("Search terminal output").into(),
            active: find_open,
            color: tool_color,
        },
        move || {
            find_state.run(Command::ToggleSearch(active_tab_id));
        },
    ));
    let more_state = state.clone();
    let more_anchor = tools.more;
    terminal = terminal.child(header::button(
        "terminal-more",
        tools.more,
        "terminal-more",
        tr("More terminal actions"),
        more_open,
        tool_color,
        move || {
            more_state.run(Command::OpenMenu {
                target: active_tab_id,
                // The menu aligns its right edge with the button.
                position: (more_anchor.right, more_anchor.bottom + 2.0),
                kind: TerminalTabMenuKind::More,
            });
        },
    ));
    terminal
}

/// Maximize, collapse and the rules between the buttons.
pub(super) fn window_buttons(
    mut terminal: Element,
    p: &Panel,
    tools: &header::Layout,
    header: UiRect,
) -> Element {
    let state = p.state.clone();
    let terminal_focus = p.focus.clone();
    let editor_focus = p.editor_focus.clone();
    let app_state = state.get();
    let tool_color = theme::c().text_soft;
    if let Some(maximize) = tools.maximize {
        let maximized = app_state.maximized;
        let maximize_state = state.clone();
        let maximize_focus = terminal_focus.clone();
        terminal = terminal.child(header::button(
            "terminal-maximize",
            maximize,
            if maximized {
                "terminal-restore"
            } else {
                "terminal-maximize"
            },
            if maximized {
                tr("Restore terminal size")
            } else {
                tr("Maximize terminal")
            },
            maximized,
            tool_color,
            move || {
                maximize_state.run(Command::ToggleMaximize);
                maximize_focus.focus();
            },
        ));
    }
    if let Some(collapse) = tools.collapse {
        let collapse_state = state.clone();
        let collapse_editor = editor_focus.clone();
        terminal = terminal.child(header::button(
            "terminal-collapse",
            collapse,
            "terminal-minimize",
            tr("Hide terminal panel"),
            false,
            tool_color,
            move || {
                if collapse_state.run(Command::CollapsePanel).applied {
                    collapse_editor.focus();
                }
            },
        ));
    }
    for center in &tools.rules {
        terminal = terminal.child(header::rule(header, *center));
    }

    terminal
}

/// The drag handles between split sessions. They go after the session
/// surfaces so they win hit testing.
pub(super) fn split_sashes(
    mut terminal: Element,
    p: &Panel,
    sessions: &[TerminalTab],
    body_rects: &[UiRect],
    body: UiRect,
) -> Element {
    let state = p.state.clone();
    let terminal_tabs = p.tabs.clone();
    let rect = p.rect;
    let app_state = state.get();
    // Add handles after all session surfaces so they win hit testing.
    for index in 0..sessions.len().saturating_sub(1) {
        let left_id = sessions[index].id;
        let right_id = sessions[index + 1].id;
        let pair_left = body_rects[index].left - if index > 0 { 1.0 } else { 0.0 };
        let pair_right = body_rects[index + 1].right;
        let minimum = crate::ui::pane_sash::PANE_MIN
            .width
            .min(rect.width() / sessions.len() as f32);
        let remaining = (rect.width() - minimum * sessions.len() as f32).max(0.0);
        let down = state.clone();
        let moving = state.clone();
        let up = state.clone();
        let tabs = terminal_tabs.clone();
        terminal = terminal.child(crate::ui::pane_sash::horizontal(
            format!("terminal-split-{left_id}-{right_id}"),
            body_rects[index].right + 0.5,
            (body.top, body.bottom),
            app_state.ui.terminal_split_drag == Some(left_id),
            move || {
                down.ui
                    .update(|app| app.terminal_split_drag = Some(left_id))
            },
            move |x| {
                if moving.get().ui.terminal_split_drag != Some(left_id) || remaining <= 0.0 {
                    return;
                }
                let position = crate::ui::pane_sash::split_position(pair_left, pair_right, x);
                let pair_extra = (pair_right - pair_left - minimum * 2.0).max(0.0);
                if pair_extra > 0.0 {
                    let fraction =
                        ((position - pair_left - minimum) / pair_extra).clamp(0.001, 0.999);
                    commands::resize_pair(&tabs, left_id, right_id, fraction);
                }
            },
            move || up.ui.update(|app| app.terminal_split_drag = None),
        ));
    }

    terminal
}

/// The category switcher and the tab strip. Returns the terminal with the
/// categories added, and the strip, which goes above the session surfaces.
pub(super) fn header_tabs(
    mut terminal: Element,
    p: &Panel,
    region: Option<u64>,
    tab_items: &[TerminalTab],
    tools: &header::Layout,
    owns_panel_tools: bool,
    map: &MapBinding,
) -> (Element, Element) {
    let state = p.state.clone();
    let terminal_tabs = p.tabs.clone();
    let terminal_focus = p.focus.clone();
    let editor_focus = p.editor_focus.clone();
    let application = p.application.clone();
    let active_tab_id = p.active;
    let rect = p.rect;
    let header = header::dock_rect(rect);
    // Categories belong to the shared default dock, rather than detached sessions.
    let mut tab_strip_left = rect.left;
    if owns_panel_tools && header.width() >= 360.0 {
        let gap = if header.width() < PANEL_TOOLS_MIN_W {
            8.0
        } else {
            12.0
        };
        let (category, right) = categories(
            header,
            state.clone(),
            terminal_focus.clone(),
            editor_focus.clone(),
        );
        terminal = terminal
            .child(category)
            .child(header::rule(header, right + gap));
        tab_strip_left = right + gap * 2.0;
    }
    let tab_strip = UiRect::new(
        tab_strip_left,
        header.top,
        (tools.left - 8.0).max(tab_strip_left),
        header.bottom,
    );
    let tab_strip_element = render_terminal_tabs(
        tab_strip,
        header,
        region,
        tab_items,
        active_tab_id,
        StripHost {
            terminal_tabs: terminal_tabs.clone(),
            state: state.clone(),
            map: map.clone(),
            terminal_focus: terminal_focus.clone(),
            editor_focus: editor_focus.clone(),
            application: application.clone(),
        },
    );
    (terminal, tab_strip_element)
}

/// The session surfaces of the active group, and the find bar over the active one.
pub(super) fn session_bodies(
    mut terminal: Element,
    p: &Panel,
    sessions: &[TerminalTab],
    body_rects: &[UiRect],
    active_body: UiRect,
    terminal_focused: bool,
    cursor_blink_visible: bool,
) -> Element {
    let state = p.state.clone();
    let terminal_tabs = p.tabs.clone();
    let terminal_focus = p.focus.clone();
    let application = p.application.clone();
    let active_tab_id = p.active;
    let app_state = state.get();
    for (session, session_rect) in sessions.iter().zip(body_rects.iter().copied()) {
        let active = session.id == active_tab_id;
        let id = UiId::owned(format!("terminal-session-{}", session.id));
        terminal = terminal.child(render_session(
            session_rect,
            state.clone(),
            SessionHost {
                terminal_tabs: terminal_tabs.clone(),
                terminal_focus: terminal_focus.clone(),
                terminal_id: id,
                application: application.clone(),
                cursor_blink_visible,
            },
            session.id,
            session.id,
            terminal_focused && active,
        ));
    }

    if let Some(bar) = app_state
        .ui
        .terminal_search
        .as_ref()
        .filter(|bar| bar.target == active_tab_id)
    {
        terminal = terminal.child(find::render(
            active_body,
            state.clone(),
            bar,
            terminal_focus.clone(),
        ));
    }
    terminal
}

/// Whether this panel owns maximize and collapse, and the header's layout.
/// Only the default bottom region has them. The app always renders regions, so
/// compare with the default one; a plain render (no region) is the default
/// panel too.
pub(super) fn header_tools(
    header: UiRect,
    tab_items: &[TerminalTab],
    active_tab_id: u64,
    region: Option<u64>,
    default_region: Option<u64>,
) -> (bool, header::Layout) {
    let running = tab_items
        .iter()
        .find(|tab| tab.id == active_tab_id)
        .is_some_and(|tab| {
            tab.activity == crate::features::terminal::activity::CommandActivity::Running
        });
    let owns_panel_tools = region.is_none_or(|region| default_region == Some(region));
    let tools = header::layout(
        header,
        header::Spec {
            running,
            // A narrow header gives the room to the tabs instead of the panel group.
            panel: owns_panel_tools && header.width() >= PANEL_TOOLS_MIN_W,
        },
    );
    (owns_panel_tools, tools)
}

/// The active session's body and where its cursor is, for the input method.
pub(super) fn active_geometry(
    sessions: &[TerminalTab],
    body_rects: &[UiRect],
    body: UiRect,
    active_tab_id: u64,
    snapshot: &TerminalSnapshot,
) -> (UiRect, UiRect) {
    let active_index = sessions
        .iter()
        .position(|session| session.id == active_tab_id)
        .unwrap_or(0);
    let active_body = body_rects.get(active_index).copied().unwrap_or(body);
    let active_content = UiRect::new(
        active_body.left + BODY_PAD_X,
        active_body.top + BODY_PAD_Y,
        active_body.right - BODY_PAD_RIGHT,
        active_body.bottom - BODY_PAD_Y,
    );
    let cursor_rect = terminal_cursor_rect(
        active_content,
        snapshot.cursor,
        snapshot.rows,
        snapshot.cols,
    );
    (active_body, cursor_rect)
}

/// The active tab id, all tabs and the active split group of this panel's view.
pub(super) fn active_tabs(
    region_view: Option<&(u64, TerminalTabs, bool)>,
    terminal_tabs: &Sessions,
) -> (u64, Vec<TerminalTab>, Vec<TerminalTab>) {
    let snapshot = region_view
        .map(|v| v.1.clone())
        .unwrap_or_else(|| terminal_tabs.get());
    let active_tab_id = snapshot
        .active_id()
        .expect("a visible terminal panel must have an active tab");
    (
        active_tab_id,
        snapshot.tabs().to_vec(),
        snapshot.active_group(),
    )
}

/// What a terminal view is drawn with: its focus handles and id, the sessions and the window.
pub(crate) struct ViewParts {
    pub editor_focus: UiFocusHandle,
    pub terminal_focus: UiFocusHandle,
    pub terminal_id: UiId,
    pub terminal_tabs: Sessions,
    pub application: FrameRequest,
    pub cursor_blink_visible: bool,
}

pub(crate) fn render_view(
    rect: UiRect,
    state: Binding,
    map: MapBinding,
    parts: ViewParts,
    controller: SessionId,
    max_height: f32,
    region_view: Option<(u64, TerminalTabs, bool)>,
) -> Element {
    let ViewParts {
        editor_focus,
        terminal_focus,
        terminal_id,
        terminal_tabs,
        application,
        cursor_blink_visible,
    } = parts;
    let _scope = header::Scope::enter(region_view.as_ref().map(|view| view.0));
    let app_state = state.get();
    let primary = region_view.as_ref().is_none_or(|v| v.2);
    let terminal_focused = app_state.ui.terminal_focused && primary;
    let shell_menu_open = app_state.ui.terminal_shell_menu && primary;
    let snapshot = terminal_tabs.screen(controller);
    let (active_tab_id, tab_items, sessions) = active_tabs(region_view.as_ref(), &terminal_tabs);
    let header = header::dock_rect(rect);
    let body = UiRect::new(rect.left, header.bottom, rect.right, rect.bottom);
    let body_rects = session_rects(rect, &sessions);
    let (active_body, cursor_rect) =
        active_geometry(&sessions, &body_rects, body, active_tab_id, &snapshot);
    let panel_ctx = Panel {
        state: state.clone(),
        tabs: terminal_tabs.clone(),
        focus: terminal_focus.clone(),
        editor_focus: editor_focus.clone(),
        application: application.clone(),
        active: active_tab_id,
        rect,
    };
    let mut terminal = terminal_surface(terminal_id, rect, cursor_rect);
    terminal = attach_terminal_input(
        terminal,
        &panel_ctx,
        snapshot.application_cursor,
        snapshot.win32_input_mode,
    );
    terminal = terminal.child(panel(header, VisualStyle::filled(theme::c().sidebar)));
    let (owns_panel_tools, tools) = header_tools(
        header,
        &tab_items,
        active_tab_id,
        region_view.as_ref().map(|view| view.0),
        app_state.default_region,
    );
    terminal = tool_buttons(
        terminal,
        &panel_ctx,
        &tools,
        header,
        sessions.len(),
        shell_menu_open,
    );
    let tab_strip_element;
    (terminal, tab_strip_element) = header_tabs(
        terminal,
        &panel_ctx,
        region_view.as_ref().map(|view| view.0),
        &tab_items,
        &tools,
        owns_panel_tools,
        &map,
    );
    terminal = session_bodies(
        terminal,
        &panel_ctx,
        &sessions,
        &body_rects,
        active_body,
        terminal_focused,
        cursor_blink_visible,
    );
    terminal = split_sashes(
        terminal.child(tab_strip_element),
        &panel_ctx,
        &sessions,
        &body_rects,
        body,
    );
    if shell_menu_open {
        terminal = terminal.child(shell_menu(
            tools.shell,
            rect,
            state.clone(),
            terminal_focus.clone(),
        ));
    }
    if region_view.is_some() {
        return terminal;
    }
    resize_panel(terminal, rect, state, max_height)
}

pub(crate) fn resize_panel(
    mut terminal: Element,
    rect: UiRect,
    state: Binding,
    max_height: f32,
) -> Element {
    let resizing = state.get().chrome.resizing_terminal;
    let handle = UiRect::new(
        rect.left,
        rect.top - RESIZE_HIT_H / 2.0,
        rect.right,
        rect.top + RESIZE_HIT_H / 2.0,
    );
    let panel_bottom = rect.bottom;
    let resize_down = state.clone();
    let resize_drag = state.clone();
    let resize_up = state;
    terminal = terminal.child(
        crate::ui::components::resize_handle::render(
            "terminal-resize-handle",
            handle,
            UiRect::new(rect.left, rect.top, rect.right, rect.top + 1.0),
            CursorIcon::ResizeVertical,
            resizing,
        )
        .on_pointer_down_with_button(move |_cx, _pointer, button| {
            if button == PointerButton::Left {
                resize_down.run(Command::ResizeStart);
            }
        })
        .on_pointer_drag(move |_cx, pointer| {
            resize_drag.run(Command::Resize(resized_height(
                panel_bottom,
                pointer.point.y,
                max_height,
            )));
        })
        .on_pointer_up(move |_cx, _pointer| {
            resize_up.run(Command::ResizeEnd);
        }),
    );

    terminal
}

pub(crate) fn categories(
    header: UiRect,
    state: Binding,
    terminal_focus: UiFocusHandle,
    editor_focus: UiFocusHandle,
) -> (Element, f32) {
    let selected = state.get().ui.panel_tab;
    header::category(
        header,
        selected,
        std::sync::Arc::new(move |panel| {
            if state.get().ui.panel_tab != panel {
                state.run(Command::SelectPanel(panel));
            }
            if panel == crate::ui::terminal::state::PanelTab::Terminal {
                terminal_focus.focus();
            } else {
                editor_focus.focus();
            }
        }),
    )
}

/// Common dock header while its content is the existing commit history.
pub(crate) fn commits_header(
    rect: UiRect,
    state: Binding,
    terminal_focus: UiFocusHandle,
    editor_focus: UiFocusHandle,
    can_maximize: bool,
    toolbar: impl FnOnce(UiRect) -> Element,
) -> Element {
    let header = header::dock_rect(rect);
    let (category, right) = categories(header, state.clone(), terminal_focus, editor_focus.clone());
    let tools = header::layout(
        header,
        header::Spec {
            running: false,
            panel: true,
        },
    );
    let mut root = panel(header, VisualStyle::filled(theme::c().sidebar))
        .key("commits-panel-header")
        .child(category)
        .child(header::rule(header, right + 12.0))
        .child(toolbar(UiRect::new(
            right + 24.0,
            header.top,
            (tools.left - 8.0).max(right + 24.0),
            header.bottom,
        )));
    if can_maximize {
        let maximized = state.get().maximized;
        let maximize = state.clone();
        root = root.child(header::button(
            "commits-maximize",
            tools.maximize.unwrap(),
            if maximized {
                "terminal-restore"
            } else {
                "terminal-maximize"
            },
            if maximized {
                tr("Restore panel size")
            } else {
                tr("Maximize panel")
            },
            false,
            theme::c().text_soft,
            move || {
                maximize.run(Command::ToggleMaximize);
            },
        ));
    }
    let collapse = state;
    root.child(header::button(
        "commits-collapse",
        tools.collapse.unwrap(),
        "terminal-minimize",
        tr("Hide bottom panel"),
        false,
        theme::c().text_soft,
        move || {
            if collapse.run(Command::CollapsePanel).applied {
                editor_focus.focus();
            }
        },
    ))
    .child(tab_header_rule(header))
}
