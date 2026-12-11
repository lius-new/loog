//! Composes terminal frames and semantic UI commands without exposing resources.
use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::app::terminal_binding::{TerminalStore, TerminalTabs};
use crate::app::terminal_runtime::TerminalDisplay;
use crate::features::terminal::SessionId;
use crate::infrastructure::terminal::runtime::TerminalHandle;
use crate::ui::terminal::{
    bindings::{self, Binding, Command, FrameRequest, Outcome, SessionFrame, Sessions, View},
    view,
};
use lgui::ApplicationHandle;
use lgui::core::{UiElement, UiFocusHandle, UiId};
use lgui::prelude::{Element, UiRect, component};
use std::sync::Arc;

fn session_frame(tab: crate::app::terminal_binding::TerminalTab) -> SessionFrame {
    let short_label = tab.controller.short_label();
    let title = crate::app::terminal_binding::display_title(
        &short_label,
        tab.title.as_deref(),
        tab.purpose.as_deref(),
        tab.running_program.as_deref(),
    );
    SessionFrame {
        id: tab.id,
        group_id: tab.group_id,
        width_weight: tab.width_weight,
        shell: tab.controller.shell(),
        short_label,
        title,
        cwd: tab.working_directory(),
        resource_directory: tab.resource_directory_label(),
        title_override: tab.title,
        purpose: tab.purpose,
        activity: tab.controller.command_activity(),
        running_program: tab.running_program,
    }
}
pub(crate) fn project(tabs: TerminalTabs) -> View {
    let mut live = tabs.frame_metadata();
    let directories: std::collections::HashMap<_, _> = tabs
        .tabs()
        .iter()
        .map(|tab| (tab.id, tab.resource_directory_label()))
        .collect();
    let values = tabs
        .model()
        .tabs()
        .iter()
        .map(|tab| {
            let (short_label, cwd, activity) = live.remove(&tab.id()).unwrap_or_else(|| {
                (
                    tab.shell().short_label().to_owned(),
                    None,
                    Default::default(),
                )
            });
            let custom = tab.title();
            let purpose = tab.purpose();
            let running_program = tab.running_program();
            let title = crate::app::terminal_binding::display_title(
                &short_label,
                custom.as_deref(),
                purpose.as_deref(),
                running_program.as_deref(),
            );
            SessionFrame {
                id: tab.id(),
                group_id: tab.group_id(),
                width_weight: tab.width_weight(),
                shell: tab.shell(),
                short_label,
                title,
                cwd: cwd.or_else(|| tab.cwd()),
                resource_directory: directories.get(&tab.id()).cloned().flatten(),
                title_override: custom,
                purpose,
                running_program,
                activity,
            }
        })
        .collect();
    View::new(tabs.into_model(), values)
}
pub(crate) fn binding(
    state: &AppContext,
    tabs: &TerminalStore,
    application: &Arc<ApplicationHandle>,
) -> (Binding, Sessions, FrameRequest) {
    let frame = state.clone();
    let command_state = state.clone();
    let command_tabs = tabs.clone();
    let command_application = application.clone();
    let state_binding = Binding::new(
        crate::ui::components::state_access::StateAccess::project(
            state.model(),
            |app| &app.terminal.ui,
            |app| &mut app.terminal.ui,
        ),
        move || {
            let app = frame.get();
            bindings::Frame {
                workspace_roots: app.explorer.model.roots().to_vec(),
                ui: app.terminal.ui,
                chrome: bindings::Chrome {
                    resizing_terminal: app.terminal_chrome.resizing_terminal,
                    terminal_h: app.terminal_chrome.terminal_h,
                },
                modifiers: app.editor.modifiers,
                shell_options: app.preferences.values().shell_options.clone(),
                regions: app
                    .layout
                    .application_layout
                    .as_ref()
                    .map(|layout| {
                        layout
                            .leaves()
                            .into_iter()
                            .filter_map(|(region, _)| layout.terminal_view(region))
                            .map(|(ids, _)| ids)
                            .collect()
                    })
                    .unwrap_or_default(),
                default_region: app
                    .layout
                    .application_layout
                    .as_ref()
                    .and_then(|layout| layout.default_terminal_region()),
                maximized: app
                    .layout
                    .application_layout
                    .as_ref()
                    .is_some_and(|layout| {
                        layout
                            .default_terminal_region()
                            .is_some_and(|region| layout.is_maximized(region))
                    }),
            }
        },
        move |command| run(&command_state, &command_tabs, &command_application, command),
    );
    let reader = tabs.clone();
    let screens = tabs.clone();
    let command_state = state.clone();
    let command_tabs = tabs.clone();
    let command_application = application.clone();
    let clips = tabs.clone();
    let sessions = Sessions::new(
        move || project(reader.get()),
        move |id| {
            let current = screens.get();
            let Some(tab) = current.tabs().into_iter().find(|tab| tab.id == id) else {
                return TerminalHandle::detached(
                    id,
                    crate::features::terminal::ShellKind::default(),
                )
                .snapshot();
            };
            tab.controller.snapshot()
        },
        move |command| run(&command_state, &command_tabs, &command_application, command),
        move |id, shortcut, clipboard| {
            let shortcut = match shortcut {
                bindings::ClipboardShortcut::Copy => super::terminal::ClipboardShortcut::Copy,
                bindings::ClipboardShortcut::CopyOrInterrupt => {
                    super::terminal::ClipboardShortcut::CopyOrInterrupt
                }
                bindings::ClipboardShortcut::Paste => super::terminal::ClipboardShortcut::Paste,
                bindings::ClipboardShortcut::CopyOrPaste => {
                    super::terminal::ClipboardShortcut::CopyOrPaste
                }
            };
            super::terminal::clipboard(&clips, id, shortcut, clipboard)
        },
    );
    let requested = application.clone();
    (
        state_binding,
        sessions,
        FrameRequest::new(move || requested.request_frame()),
    )
}
fn open_menu(
    app: &mut AppState,
    target: SessionId,
    position: (f32, f32),
    kind: crate::ui::terminal::state::TerminalTabMenuKind,
) {
    app.editor.menu = None;
    app.explorer.ui.menu = None;
    app.explorer.ui.menu_target = None;
    app.editor.tabs.tab_context_menu = None;
    app.terminal.ui.terminal_shell_menu = false;
    app.terminal.ui.terminal_menu_hover = None;
    app.terminal.ui.terminal_tab_context_menu =
        Some(crate::ui::terminal::state::TerminalTabContextMenuState {
            target,
            position,
            kind,
        });
}
pub(crate) fn run(
    state: &AppContext,
    tabs: &TerminalStore,
    application: &Arc<ApplicationHandle>,
    command: Command,
) -> Outcome {
    use super::terminal as commands;
    let mut result = Outcome {
        applied: true,
        created: None,
    };
    match command {
        Command::SelectPanel(panel) => {
            commands::select_panel(state, tabs, panel);
        }
        Command::ChooseWorkspace(root) => {
            result.created = commands::choose_workspace(state, tabs, root);
            result.applied = result.created.is_some();
        }
        Command::Select(id) => result.applied = commands::select(state, tabs, id),
        Command::New { target, shell } => {
            result.created = commands::new_from_target(state, tabs, target, shell);
            result.applied = result.created.is_some();
        }
        Command::Split(id) => {
            result.created = commands::split(state, tabs, id);
            result.applied = result.created.is_some();
        }
        Command::Close { target, action } => {
            result.applied = commands::close(state, tabs, target, action, application)
        }
        Command::Menu { target, action } => {
            result.applied = commands::menu_action(state, tabs, target, action, application)
        }
        Command::Purpose { target, purpose } => {
            commands::purpose(state, tabs, target, purpose.as_deref())
        }
        Command::ShellMenu(id) => result.applied = commands::shell_menu(state, tabs, id),
        Command::BeginRename(id) => result.applied = commands::begin_rename(state, tabs, id),
        Command::CommitRename => commands::commit_rename(state, tabs),
        Command::CancelRename => commands::cancel_rename(state),
        Command::ClearOutput(id) => result.applied = commands::clear_output(state, tabs, id),
        Command::ToggleMaximize => result.applied = commands::toggle_maximize(state),
        Command::CollapsePanel => result.applied = commands::collapse_panel(state, tabs),
        Command::ToggleSearch(id) => result.applied = commands::toggle_search(state, tabs, id),
        Command::Search => commands::run_search(state, tabs),
        Command::SearchStep(delta) => commands::search_step(state, tabs, delta),
        Command::CloseSearch => commands::close_search(state, tabs),
        other => return run_input(state, tabs, other),
    }
    result
}

/// Terminal input, pointer, selection and chrome commands.
fn run_input(state: &AppContext, tabs: &TerminalStore, command: Command) -> Outcome {
    use super::terminal as commands;
    let mut result = Outcome {
        applied: true,
        created: None,
    };
    match command {
        Command::Write { target, bytes } => result.applied = commands::write(tabs, target, &bytes),
        Command::ProtocolInput { target, bytes } => {
            result.applied = commands::protocol_input(tabs, target, &bytes)
        }
        Command::ResizePair {
            left,
            right,
            fraction,
        } => commands::resize_pair(tabs, left, right, fraction),
        Command::Mouse { target, row, col } => commands::mouse_position(tabs, target, row, col),
        Command::LinkHover { target, cell } => {
            result.applied = commands::link_hover(tabs, target, cell)
        }
        Command::OpenLink { target, row, cell } => {
            match commands::url_at(tabs, target, row, cell) {
                Some(url) => crate::app::language_ui::open_link(state, url),
                None => result.applied = false,
            }
        }
        Command::PressSelection {
            target,
            row,
            col,
            cell,
            extend,
        } => commands::press_selection(tabs, target, row, col, cell, extend),
        Command::ExtendSelection { target, row, col } => {
            commands::extend_selection(tabs, target, row, col)
        }
        Command::Wheel {
            target,
            delta,
            modifiers,
        } => commands::wheel(tabs, target, delta, modifiers),
        Command::Scrollback { target, rows } => commands::set_scrollback(tabs, target, rows),
        Command::Zoom(steps) => state.update(|app| app.zoom_terminal_steps(steps)),
        Command::Focus => state.update(|app| {
            app.terminal.ui.terminal_focused = true;
            app.editor.focused = false;
        }),
        Command::ResizeStart => state.update(|app| app.terminal_chrome.resizing_terminal = true),
        Command::Resize(height) => state.update(|app| {
            if app.terminal_chrome.resizing_terminal {
                app.terminal_chrome.terminal_h = height;
            }
        }),
        Command::ResizeEnd => state.update(|app| app.terminal_chrome.resizing_terminal = false),
        Command::OpenMenu {
            target,
            position,
            kind,
        } => {
            if tabs.get().tabs().iter().any(|tab| tab.id == target) {
                state.update(|app| open_menu(app, target, position, kind));
            } else {
                result.applied = false;
            }
        }
        Command::ClipboardError(error) => {
            state.update(|app| app.show_error(format!("Clipboard: {error}")))
        }
        Command::SelectPanel(_)
        | Command::ChooseWorkspace(_)
        | Command::Select(_)
        | Command::New { .. }
        | Command::Split(_)
        | Command::Close { .. }
        | Command::Menu { .. }
        | Command::Purpose { .. }
        | Command::ShellMenu(_)
        | Command::BeginRename(_)
        | Command::CommitRename
        | Command::CancelRename
        | Command::ClearOutput(_)
        | Command::ToggleMaximize
        | Command::CollapsePanel
        | Command::ToggleSearch(_)
        | Command::Search
        | Command::SearchStep(_)
        | Command::CloseSearch => unreachable!("handled by run"),
    }
    result
}

/// What a terminal view is drawn with: its focus handles and ids, the tab store and the window.
pub(crate) struct Seat {
    pub editor_focus: UiFocusHandle,
    pub terminal_focus: UiFocusHandle,
    pub terminal_id: UiId,
    pub terminal_tabs: TerminalStore,
    pub application: Arc<ApplicationHandle>,
    pub cursor_blink_visible: bool,
}

pub(crate) fn render(
    rect: UiRect,
    state: AppContext,
    seat: Seat,
    controller: TerminalHandle,
    max_height: f32,
) -> Element {
    let Seat {
        editor_focus,
        terminal_focus,
        terminal_id,
        terminal_tabs,
        application,
        cursor_blink_visible,
    } = seat;
    let map = super::layout_map::MapStore::default();
    let map = super::layout_map::binding(&state, &map, &terminal_tabs);
    let (state, tabs, request) = binding(&state, &terminal_tabs, &application);
    view::render_view(
        rect,
        state,
        map,
        view::ViewParts {
            editor_focus,
            terminal_focus,
            terminal_id,
            terminal_tabs: tabs,
            application: request,
            cursor_blink_visible,
        },
        controller.id(),
        max_height,
        None,
    )
}
pub(crate) fn render_region(
    rect: UiRect,
    state: AppContext,
    map: super::layout_map::MapStore,
    seat: Seat,
    region: crate::domain::application_layout::RegionId,
) -> Element {
    let Seat {
        editor_focus,
        terminal_focus,
        terminal_id,
        terminal_tabs,
        application,
        cursor_blink_visible,
    } = seat;
    let app = state.get();
    let (ids, active) = app
        .layout
        .application_layout
        .as_ref()
        .unwrap()
        .terminal_view(region)
        .unwrap();
    let frame = terminal_tabs.get().region_view(&ids, active);
    let Some(controller) = frame.active().map(|t| t.id) else {
        return lgui::prelude::group(rect);
    };
    let primary = terminal_tabs
        .get()
        .active_id()
        .is_some_and(|id| ids.contains(&id));
    let id = if primary {
        terminal_id
    } else {
        UiId::owned(format!("terminal-region-{region}"))
    };
    let map = super::layout_map::binding(&state, &map, &terminal_tabs);
    let (state, tabs, request) = binding(&state, &terminal_tabs, &application);
    view::render_view(
        rect,
        state,
        map,
        view::ViewParts {
            editor_focus,
            terminal_focus,
            terminal_id: id,
            terminal_tabs: tabs,
            application: request,
            cursor_blink_visible,
        },
        controller,
        rect.height(),
        Some((region, project(frame), primary)),
    )
    .key(format!("terminal-region-{region}"))
}

/// What a dock panel is drawn with: the terminal sessions, both focus handles and the window.
pub(crate) struct DockHost {
    pub terminal_tabs: TerminalStore,
    pub editor_focus: UiFocusHandle,
    pub terminal_focus: UiFocusHandle,
    pub application: Arc<ApplicationHandle>,
}

pub(crate) fn render_commits(
    rect: UiRect,
    state: AppContext,
    host: DockHost,
    git_store: lgui::prelude::State<crate::features::git::GitStoreSnapshot>,
    region: Option<crate::domain::application_layout::RegionId>,
    max_height: f32,
    query_focus: UiFocusHandle,
) -> Element {
    let local = UiRect::new(0.0, 0.0, rect.width(), rect.height());
    Element::new(move |cx| {
        // Keep the resize handle's overhang without covering the editor with the
        // local-space wrapper's wider hit rectangle.
        UiElement::local_space(cx.id, rect)
            .hit_rect(rect)
            .children(cx.children)
    })
    .child(component(local, move |_, &rect| {
        let DockHost {
            terminal_tabs,
            editor_focus,
            terminal_focus,
            application,
        } = host;
        let body = UiRect::new(
            rect.left,
            rect.top + crate::ui::theme::TABS_H,
            rect.right,
            rect.bottom,
        );
        let git_binding = super::git_view::binding(&state, &git_store);
        let git_snapshot: crate::ui::git::commands::Snapshot = git_store.into();
        let content = crate::ui::git::workbench::render_content(
            body,
            git_binding.clone(),
            git_snapshot.clone(),
            editor_focus.clone(),
        );
        let (binding, _, _) = binding(&state, &terminal_tabs, &application);
        let header = view::commits_header(
            rect,
            binding.clone(),
            terminal_focus,
            editor_focus,
            region.is_some(),
            |free| {
                crate::ui::git::workbench::history_toolbar(
                    free,
                    git_binding,
                    git_snapshot,
                    query_focus,
                )
            },
        );
        let root = lgui::prelude::group(rect)
            .key("bottom-commits-panel")
            .child(content)
            .child(header);
        if region.is_some() {
            root
        } else {
            view::resize_panel(root, rect, binding, max_height)
        }
    }))
}
pub(crate) fn menu(
    viewport: UiRect,
    state: AppContext,
    tabs: TerminalStore,
    application: Arc<ApplicationHandle>,
    terminal_focus: UiFocusHandle,
    editor_focus: UiFocusHandle,
) -> Element {
    let (state, tabs, request) = binding(&state, &tabs, &application);
    crate::ui::terminal::menu::render(viewport, state, tabs, request, terminal_focus, editor_focus)
}

#[cfg(test)]
pub(crate) fn session_rects(
    rect: UiRect,
    tabs: &[crate::app::terminal_binding::TerminalTab],
) -> Vec<UiRect> {
    view::session_rects(
        rect,
        &tabs.iter().cloned().map(session_frame).collect::<Vec<_>>(),
    )
}
#[cfg(test)]
pub(crate) struct TabsHost {
    pub tabs: TerminalStore,
    pub state: AppContext,
    pub map: super::layout_map::MapStore,
    pub terminal_focus: UiFocusHandle,
    pub editor_focus: UiFocusHandle,
    pub application: Arc<ApplicationHandle>,
}

#[cfg(test)]
pub(crate) fn render_terminal_tabs(
    rect: UiRect,
    values: &[crate::app::terminal_binding::TerminalTab],
    active: u64,
    host: TabsHost,
) -> Element {
    let TabsHost {
        tabs,
        state,
        map,
        terminal_focus,
        editor_focus,
        application,
    } = host;
    let values = values
        .iter()
        .cloned()
        .map(session_frame)
        .collect::<Vec<_>>();
    let map = super::layout_map::binding(&state, &map, &tabs);
    let (state, tabs, request) = binding(&state, &tabs, &application);
    view::render_terminal_tabs(
        rect,
        rect,
        None,
        &values,
        active,
        view::StripHost {
            terminal_tabs: tabs,
            state,
            map,
            terminal_focus,
            editor_focus,
            application: request,
        },
    )
}
#[cfg(test)]
mod ownership_tests {
    use super::*;
    use crate::app::runtime::AppRuntime;
    use crate::features::terminal::{ShellKind, TerminalStatus};
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Mutex;
    #[test]
    fn retained_terminal_ports_and_frame_values_do_not_keep_runtime_or_sessions_alive() {
        let owner = Arc::new(AppRuntime::default());
        let weak = Arc::downgrade(&owner);
        let captured = weak.clone();
        let exposed = Arc::new(Mutex::new(None));
        let output = exposed.clone();
        let view: AppView = Arc::new(move |cx| {
            let runtime = captured.upgrade().unwrap();
            let state = AppContext::detached(cx.state_with(AppState::new)).with_runtime(&runtime);
            let model = cx.state_with(|| {
                crate::features::terminal::model::TerminalModel::restored(
                    vec![ShellKind::Cmd],
                    None,
                )
            });
            let tabs = TerminalStore::new(model, runtime.terminals());
            let application = Arc::new(ApplicationHandle::new(|task| task(), || {}));
            let ports = binding(&state, &tabs, &application);
            let values = ports.1.get();
            *output.lock().unwrap() = Some((ports, values));
            lgui::prelude::panel(cx.viewport(), lgui::prelude::VisualStyle::default())
        });
        let mut session = UiSession::new();
        session.render_view(&view, UiRect::new(0.0, 0.0, 200.0, 100.0), UiScale::ONE);
        assert_eq!(Arc::strong_count(&owner), 1);
        let (ports, values) = exposed.lock().unwrap().take().unwrap();
        drop(owner);
        assert!(weak.upgrade().is_none());
        assert_eq!(values.active_id(), Some(1));
        assert_eq!(values.active().unwrap().shell, ShellKind::Cmd);
        assert!(matches!(ports.1.screen(1).status, TerminalStatus::Stopped));
        assert_eq!(ports.1.get().active_id(), Some(1));
    }
}
