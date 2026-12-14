//! What the shell shares between its stages: handles, focus targets and where everything is.

use super::*;
use crate::domain::identity::PaneId;
use lgui::core::UiFocusHandle;
use lgui::prelude::State;

#[derive(Clone)]
pub(super) struct Core {
    pub(super) runtime: Arc<crate::app::runtime::AppRuntime>,
    pub(super) state: crate::app::context::AppContext,
    pub(super) git_store: State<GitStoreSnapshot>,
    pub(super) layout_map_store: crate::app::layout_map::MapStore,
    pub(super) layout_visibility_drag: crate::app::layout_visibility::DragStore,
    pub(super) explorer_hover: lgui::core::Signal<Option<String>>,
    pub(super) tab_drag_x: lgui::core::Signal<f32>,
    pub(super) git_poll_control: crate::infrastructure::git::PollControl,
    pub(super) terminal_tabs: crate::app::terminal_binding::TerminalStore,
    pub(super) terminal_cursor_blink: State<bool>,
    pub(super) terminal_cursor_visible: bool,
    pub(super) terminal_tab_snapshot: crate::app::terminal_binding::TerminalTabs,
    pub(super) active_terminal_id: Option<u64>,
    pub(super) terminal_controller:
        Option<crate::infrastructure::terminal::runtime::TerminalHandle>,
    pub(super) application_context: lgui::application::ApplicationContext,
    pub(super) application: Arc<ApplicationHandle>,
    pub(super) window_manager: lgui::window::WindowManager,
    pub(super) vp: UiRect,
    pub(super) w: f32,
    pub(super) h: f32,
}

#[derive(Clone)]
pub(super) struct Focuses {
    pub(super) main_surface_id: UiId,
    pub(super) editor_focus: UiFocusHandle,
    pub(super) terminal_id: UiId,
    pub(super) terminal_focus: UiFocusHandle,
    pub(super) clone_input_id: UiId,
    pub(super) clone_input_focus: UiFocusHandle,
    pub(super) explorer_create_input_id: UiId,
    pub(super) explorer_create_input_focus: UiFocusHandle,
    pub(super) commit_input_id: UiId,
    pub(super) commit_input_focus: UiFocusHandle,
    pub(super) branch_picker_input_id: UiId,
    pub(super) branch_picker_input_focus: UiFocusHandle,
    pub(super) palette_input_id: UiId,
    pub(super) palette_input_focus: UiFocusHandle,
    pub(super) stash_switch_id: UiId,
    pub(super) stash_switch_focus: UiFocusHandle,
    pub(super) git_confirm_id: UiId,
    pub(super) git_confirm_focus: UiFocusHandle,
    pub(super) close_dialog_id: UiId,
    pub(super) close_dialog_focus: UiFocusHandle,
    pub(super) overwrite_dialog_id: UiId,
    pub(super) overwrite_dialog_focus: UiFocusHandle,
    pub(super) trust_dialog_id: UiId,
    pub(super) trust_dialog_focus: UiFocusHandle,
    pub(super) link_dialog_id: UiId,
    pub(super) link_dialog_focus: UiFocusHandle,
    pub(super) highlight_menu_input_id: UiId,
    pub(super) highlight_menu_input_focus: UiFocusHandle,
    pub(super) keymap_search_id: UiId,
    pub(super) keymap_search_focus: UiFocusHandle,
    pub(super) extensions_search_id: UiId,
    pub(super) extensions_search_focus: UiFocusHandle,
    pub(super) search_query_id: UiId,
    pub(super) search_query_focus: UiFocusHandle,
    pub(super) search_include_id: UiId,
    pub(super) search_include_focus: UiFocusHandle,
    pub(super) search_exclude_id: UiId,
    pub(super) search_exclude_focus: UiFocusHandle,
    pub(super) search_replace_id: UiId,
    pub(super) search_replace_focus: UiFocusHandle,
    pub(super) search_results_id: UiId,
    pub(super) search_results_focus: UiFocusHandle,
    pub(super) git_tag_input_focus: UiFocusHandle,
    pub(super) history_query_focus: UiFocusHandle,
    pub(super) explorer_tree_focus: UiFocusHandle,
}

#[derive(Clone)]
pub(super) struct Regions {
    pub(super) content_area: UiRect,
    pub(super) session_ids: Vec<u64>,
    pub(super) show_drawer: bool,
    pub(super) show_clone_dialog: bool,
    pub(super) editing_explorer_entry: bool,
    pub(super) titlebar_rect: UiRect,
    pub(super) statusbar_rect: UiRect,
    pub(super) layout_visibility: crate::domain::application_layout::Visibility,
    pub(super) application_snapshot: crate::domain::application_layout::Snapshot,
    pub(super) source_control_left: bool,
    pub(super) editor_region: UiRect,
    pub(super) editor_visible: bool,
    pub(super) default_terminal_region: Option<u64>,
    pub(super) dock_rect: Option<UiRect>,
    pub(super) editor_area: UiRect,
    pub(super) fallback_commits_rect: Option<UiRect>,
    pub(super) git_panel_rect: Option<UiRect>,
    pub(super) navigator: bool,
    pub(super) source_control_rect: UiRect,
    pub(super) explorer_rect: UiRect,
    pub(super) explorer_tree_rect: UiRect,
    pub(super) search_rect: UiRect,
    pub(super) outline_rect: UiRect,
}

#[derive(Clone)]
pub(super) struct Panes {
    pub(super) focused_pane: PaneId,
    pub(super) pane_rects: Vec<(PaneId, UiRect)>,
    pub(super) strips: Vec<(PaneId, UiRect)>,
    pub(super) bodies: Vec<(PaneId, UiRect)>,
    pub(super) regions: Vec<tabs::PaneRegion>,
    pub(super) focused_rect: UiRect,
    pub(super) code_rect: UiRect,
}

#[derive(Clone)]
pub(super) struct Misc {
    pub(super) display_theme: crate::features::settings::theme_id::ThemeId,
    pub(super) settings: crate::infrastructure::settings_filesystem::Settings,
    pub(super) terminal_visible: bool,
    pub(super) active_visible_terminal: Option<u64>,
    pub(super) key_env: KeyEnv,
    pub(super) layout_view: crate::ui::layout_visibility::Binding,
    pub(super) layout_anchor: UiRect,
    pub(super) explorer_services: crate::app::explorer_view::Services,
}

impl Core {
    pub(super) fn new(cx: &mut RenderCx<'_, '_>) -> Self {
        let runtime = cx
            .state_with(|| std::sync::Arc::new(crate::app::runtime::AppRuntime::default()))
            .get();
        let state = crate::app::context::AppContext::detached(cx.state_with(AppState::restored))
            .with_runtime(&runtime);
        let git_store = cx.state_with(GitStoreSnapshot::default);
        // Never updated through `State`, so map changes never re-render the app.
        let terminal_drag_x = cx.signal(0.0_f32);
        let layout_map_store = cx
            .state_with(|| layout_map::MapStore::with_pointer_x(terminal_drag_x))
            .get();
        let layout_drag_pointer = cx.signal(lgui::core::Point::new(0.0, 0.0));
        let layout_visibility_drag = cx
            .state_with(|| crate::app::layout_visibility::DragStore::new(layout_drag_pointer))
            .get();
        // The tree row under the pointer: a signal, so moving between rows re-renders nothing.
        let explorer_hover = cx.signal(None::<String>);
        let tab_drag_x = cx.signal(0.0_f32);
        let git_poll_control = runtime.git_poll_control();
        let terminal_tabs =
            cx.state_with(|| terminal_effects::restored(workspace_persistence::load()));
        let terminal_tabs = terminal_effects::bind(terminal_tabs, &runtime, &state);
        terminal_effects::install_owner(cx, &runtime, &state, &terminal_tabs);
        let terminal_cursor_blink = cx.state(true);
        let terminal_cursor_visible = terminal_cursor_blink.get();
        let terminal_tab_snapshot = terminal_tabs.get();
        let active_terminal_id = terminal_tab_snapshot.active_id();
        let terminal_controller = terminal_tab_snapshot
            .active()
            .map(|tab| tab.controller.clone());
        let application_context = cx.application();
        let application = application_context.resource::<ApplicationHandle>();
        let window_manager = application_context.windows();
        let vp = cx.viewport();
        let (w, h) = (vp.width(), vp.height());
        window_geometry::observe_viewport(w, h);
        Self {
            runtime,
            state,
            git_store,
            layout_map_store,
            layout_visibility_drag,
            explorer_hover,
            tab_drag_x,
            git_poll_control,
            terminal_tabs,
            terminal_cursor_blink,
            terminal_cursor_visible,
            terminal_tab_snapshot,
            active_terminal_id,
            terminal_controller,
            application_context,
            application,
            window_manager,
            vp,
            w,
            h,
        }
    }
}

impl Focuses {
    pub(super) fn new(cx: &mut RenderCx<'_, '_>) -> Self {
        let main_surface_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(main_surface_id.clone());
        let terminal_id = cx.use_stable_id();
        let terminal_focus = cx.focus_handle(terminal_id.clone());
        let clone_input_id = cx.use_stable_id();
        let clone_input_focus = cx.focus_handle(clone_input_id.clone());
        let explorer_create_input_id = cx.use_stable_id();
        let explorer_create_input_focus = cx.focus_handle(explorer_create_input_id.clone());
        let commit_input_id = cx.use_stable_id();
        let commit_input_focus = cx.focus_handle(commit_input_id.clone());
        let branch_picker_input_id = cx.use_stable_id();
        let branch_picker_input_focus = cx.focus_handle(branch_picker_input_id.clone());
        let palette_input_id = cx.use_stable_id();
        let palette_input_focus = cx.focus_handle(palette_input_id.clone());
        let stash_switch_id = cx.use_stable_id();
        let stash_switch_focus = cx.focus_handle(stash_switch_id.clone());
        let git_confirm_id = cx.use_stable_id();
        let git_confirm_focus = cx.focus_handle(git_confirm_id.clone());
        let git_tag_input_focus = cx.focus_handle(UiId::new(git_confirm::TAG_INPUT_ID));
        let close_dialog_id = cx.use_stable_id();
        let close_dialog_focus = cx.focus_handle(close_dialog_id.clone());
        let overwrite_dialog_id = cx.use_stable_id();
        let overwrite_dialog_focus = cx.focus_handle(overwrite_dialog_id.clone());
        let trust_dialog_id = cx.use_stable_id();
        let trust_dialog_focus = cx.focus_handle(trust_dialog_id.clone());
        let link_dialog_id = cx.use_stable_id();
        let link_dialog_focus = cx.focus_handle(link_dialog_id.clone());
        let highlight_menu_input_id = cx.use_stable_id();
        let highlight_menu_input_focus = cx.focus_handle(highlight_menu_input_id.clone());
        let keymap_search_id = cx.use_stable_id();
        let keymap_search_focus = cx.focus_handle(keymap_search_id.clone());
        let extensions_search_id = cx.use_stable_id();
        let extensions_search_focus = cx.focus_handle(extensions_search_id.clone());
        let search_query_id = cx.use_stable_id();
        let search_query_focus = cx.focus_handle(search_query_id.clone());
        let search_include_id = cx.use_stable_id();
        let search_include_focus = cx.focus_handle(search_include_id.clone());
        let search_exclude_id = cx.use_stable_id();
        let search_exclude_focus = cx.focus_handle(search_exclude_id.clone());
        let search_replace_id = cx.use_stable_id();
        let search_replace_focus = cx.focus_handle(search_replace_id.clone());
        let search_results_id = cx.use_stable_id();
        let search_results_focus = cx.focus_handle(search_results_id.clone());
        let history_query_focus =
            cx.focus_handle(UiId::new(crate::ui::git::workbench::HISTORY_QUERY_ID));
        let explorer_tree_focus = cx.focus_handle(UiId::new("explorer-tree"));
        Self {
            main_surface_id,
            editor_focus,
            terminal_id,
            terminal_focus,
            clone_input_id,
            clone_input_focus,
            explorer_create_input_id,
            explorer_create_input_focus,
            commit_input_id,
            commit_input_focus,
            branch_picker_input_id,
            branch_picker_input_focus,
            palette_input_id,
            palette_input_focus,
            stash_switch_id,
            stash_switch_focus,
            git_confirm_id,
            git_confirm_focus,
            close_dialog_id,
            close_dialog_focus,
            overwrite_dialog_id,
            overwrite_dialog_focus,
            trust_dialog_id,
            trust_dialog_focus,
            link_dialog_id,
            link_dialog_focus,
            highlight_menu_input_id,
            highlight_menu_input_focus,
            keymap_search_id,
            keymap_search_focus,
            extensions_search_id,
            extensions_search_focus,
            search_query_id,
            search_query_focus,
            search_include_id,
            search_include_focus,
            search_exclude_id,
            search_exclude_focus,
            search_replace_id,
            search_replace_focus,
            search_results_id,
            search_results_focus,
            git_tag_input_focus,
            history_query_focus,
            explorer_tree_focus,
        }
    }
}

/// Where everything is this frame.
#[derive(Clone)]
pub(super) struct Arrangement {
    pub(super) r: Regions,
    pub(super) p: Panes,
    pub(super) m: Misc,
}

impl Arrangement {
    pub(super) fn compute(
        core: &Core,
        focus: &Focuses,
        s: &AppState,
        content_area: UiRect,
    ) -> Self {
        let r = compute_regions(core, s, content_area);
        let p = compute_panes(&r, s);
        let m = compute_misc(core, focus, &r, &p, s);
        Self { r, p, m }
    }
}

pub(super) fn compute_regions(core: &Core, s: &AppState, content_area: UiRect) -> Regions {
    let terminal_tab_snapshot = core.terminal_tab_snapshot.clone();
    let w = core.w;
    let h = core.h;
    let show_drawer = s.drawer.visible;
    let session_ids = terminal_tab_snapshot
        .tabs()
        .iter()
        .map(|t| t.id)
        .collect::<Vec<_>>();
    let show_clone_dialog = s.git.ui.clone_visible;
    let editing_explorer_entry = s.explorer.model.create_request().is_some()
        || s.explorer.model.rename_request().is_some()
        || s.explorer.resources.edit.is_some();
    // ---- Region layout ------------------------------------------------
    let titlebar_rect = UiRect::new(0.0, 0.0, w, theme::TITLEBAR_H);
    let statusbar_rect = UiRect::new(0.0, h - theme::STATUS_H, w, h);
    let application_layout = s.layout.application_layout.as_ref().unwrap();
    let layout_visibility = layout_map::visibility(s);
    let application_snapshot = application_layout.snapshot(content_area.into(), layout_visibility);
    let source_control_left = s.source_control.visible;
    // Each pane is a tab strip above its surface; the focused pane's rects
    // drive the editor-wide handlers (selection auto-scroll, menus, keys).
    let editor_region = application_layout
        .content_rect(&application_snapshot, &Content::Editor)
        .map(UiRect::from);
    let editor_visible = editor_region.is_some();
    let editor_region = editor_region.unwrap_or(content_area);
    let default_terminal_region = application_layout.default_terminal_region();
    let dock_rect = application_snapshot
        .regions
        .iter()
        .find(|(region, _, _)| Some(*region) == default_terminal_region)
        .map(|(_, _, rect)| UiRect::from(*rect));
    // History uses the same dock as terminals. With no sessions, reserve it
    // below the editor without manufacturing or starting a shell.
    let (editor_area, fallback_commits_rect) = if s.dock_other_visible() && dock_rect.is_none() {
        crate::ui::git::workbench::split(editor_region, true, Some(s.terminal_chrome.terminal_h))
    } else {
        (editor_region, None)
    };
    let git_panel_rect = s
        .git_panel_visible()
        .then(|| dock_rect.or(fallback_commits_rect))
        .flatten();
    // The navigator replaces the stash, worktree and tag tabs, so the log is the
    // one tab left and must be what loads.
    let navigator = git_panel_rect
        .is_some_and(|rect| rect.width() >= crate::ui::git::workbench::BRANCHES_MIN_W);
    let source_control_rect = application_layout
        .content_rect(&application_snapshot, &Content::Git)
        .map(UiRect::from)
        .unwrap_or_default();
    let explorer_rect = application_layout
        .content_rect(&application_snapshot, &Content::Files)
        .map(UiRect::from)
        .unwrap_or_default();
    // The drawer stacks the file tree over the Search and Outline sections.
    let crate::app::drawer_layout::Stack {
        tree: explorer_tree_rect,
        search: search_rect,
        outline: outline_rect,
    } = crate::app::drawer_layout::stack(explorer_rect, &s.drawer);
    Regions {
        content_area,
        session_ids,
        show_drawer,
        show_clone_dialog,
        editing_explorer_entry,
        titlebar_rect,
        statusbar_rect,
        layout_visibility,
        application_snapshot,
        source_control_left,
        editor_region,
        editor_visible,
        default_terminal_region,
        dock_rect,
        editor_area,
        fallback_commits_rect,
        git_panel_rect,
        navigator,
        source_control_rect,
        explorer_rect,
        explorer_tree_rect,
        search_rect,
        outline_rect,
    }
}

pub(super) fn compute_panes(layout: &Regions, s: &AppState) -> Panes {
    let editor_visible = layout.editor_visible;
    let editor_area = layout.editor_area;
    let focused_pane = s.workspace.active_pane();
    let pane_rects: Vec<_> = if editor_visible {
        s.workspace
            .layout()
            .layout(editor_area.into())
            .into_iter()
            .map(|(pane, rect)| (pane, UiRect::from(rect)))
            .collect()
    } else {
        vec![]
    };
    // A pane that shows only the welcome page or the workspace home has no tabs, so it gets no
    // strip either: its surface starts right under the title bar.
    let strip_drawn = |pane| {
        !matches!(
            s.pane_surface(pane),
            MainSurface::Welcome | MainSurface::WorkspaceHome
        )
    };
    let strips = pane_rects
        .iter()
        .map(|(pane, rect)| (*pane, pane_strip_rect(*rect, strip_drawn(*pane))))
        .collect::<Vec<_>>();
    let bodies = pane_rects
        .iter()
        .map(|(pane, rect)| (*pane, pane_body_rect(*rect, strip_drawn(*pane))))
        .collect::<Vec<_>>();
    let regions = pane_rects
        .iter()
        .map(|(pane, rect)| tabs::PaneRegion {
            pane: *pane,
            strip: pane_strip_rect(*rect, strip_drawn(*pane)),
            body: pane_body_rect(*rect, strip_drawn(*pane)),
        })
        .collect::<Vec<_>>();
    let focused_rect = pane_rects
        .iter()
        .find(|(pane, _)| *pane == focused_pane)
        .map_or(editor_area, |(_, rect)| *rect);
    let code_rect = pane_body_rect(focused_rect, strip_drawn(focused_pane));
    Panes {
        focused_pane,
        pane_rects,
        strips,
        bodies,
        regions,
        focused_rect,
        code_rect,
    }
}

pub(super) fn compute_misc(
    core: &Core,
    focus: &Focuses,
    layout: &Regions,
    panes: &Panes,
    s: &AppState,
) -> Misc {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let layout_visibility_drag = core.layout_visibility_drag.clone();
    let explorer_hover = core.explorer_hover.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let active_terminal_id = core.active_terminal_id;
    let terminal_controller = core.terminal_controller.clone();
    let application_context = core.application_context.clone();
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let explorer_tree_focus = focus.explorer_tree_focus.clone();
    let content_area = layout.content_area;
    let titlebar_rect = layout.titlebar_rect;
    let layout_visibility = layout.layout_visibility;
    let default_terminal_region = layout.default_terminal_region;
    let code_rect = panes.code_rect;
    let application_layout = s.layout.application_layout.as_ref().unwrap();
    let display_theme = crate::app::palette::display_theme(s);
    let settings = s.settings();
    let active_visible_terminal = active_terminal_id.filter(|id| {
        application_layout.terminal_visible(*id, layout_visibility)
            && (!s.dock_other_visible()
                || application_layout.terminal_region(*id) != default_terminal_region)
    });
    let terminal_visible = active_visible_terminal.is_some();
    let key_env = KeyEnv {
        state: state.clone(),
        git_store: git_store.clone(),
        application: application_context.clone(),
        editor_focus: editor_focus.clone(),
        editor_rect: code_rect,
        terminal: Some(TerminalEnv {
            tabs: terminal_tabs.clone(),
            focus: terminal_focus.clone(),
            controller: terminal_controller.clone(),
        }),
    };
    let layout_view = crate::app::layout_visibility::binding(
        &state,
        &terminal_tabs,
        &layout_visibility_drag,
        content_area,
        (
            editor_focus.clone(),
            terminal_focus.clone(),
            terminal_tabs.clone(),
        ),
    );
    let layout_anchor = crate::ui::titlebar::layout_toggle_rect(titlebar_rect);
    let explorer_services = crate::app::explorer_view::Services {
        application: application_context.clone(),
        editor_focus: editor_focus.clone(),
        terminal_tabs: terminal_tabs.clone(),
        hover: explorer_hover.clone(),
        tree_focus: explorer_tree_focus,
    };
    Misc {
        display_theme,
        settings,
        terminal_visible,
        active_visible_terminal,
        key_env,
        layout_view,
        layout_anchor,
        explorer_services,
    }
}

pub(super) fn panes(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let main_surface_id = focus.main_surface_id.clone();
    let editor_focus = focus.editor_focus.clone();
    let focused_pane = arr.p.focused_pane;
    let strips = arr.p.strips.clone();
    let bodies = arr.p.bodies.clone();
    for (&(pane, strip), &(_, body)) in strips.iter().zip(bodies.iter()) {
        // Only the focused pane's surface carries the focusable id, so
        // keyboard and IME input always reach the focused pane.
        let surface_id = if pane == focused_pane {
            main_surface_id.clone()
        } else {
            UiId::owned(format!("pane-surface-{}", pane.get()))
        };
        root = root.child(pane_surface(core, focus, s, pane, body, surface_id));
        // The surface's fractional top edge must not paint over the tab border. A pane with no
        // strip has no tab border to protect.
        if strip.height() > 0.0 {
            root = root.child({
                let (state, editor_focus) = (state.clone(), editor_focus.clone());
                component((pane, strip), move |_cx, &(pane, strip)| {
                    crate::app::tabs::render(pane, strip, state.clone(), editor_focus.clone())
                })
            });
        }
    }
    root
}
