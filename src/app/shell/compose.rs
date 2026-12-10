//! The shell's layers, back to front.

use super::*;
use crate::domain::identity::PaneId;

pub(super) fn titlebar(mut root: Element, core: &Core, arr: &Arrangement) -> Element {
    let state = core.state.clone();
    let titlebar_rect = arr.r.titlebar_rect;
    root = root.child({
        let state = state.clone();
        component(titlebar_rect, move |_cx, &titlebar_rect| {
            crate::app::chrome::title(titlebar_rect, state.clone())
        })
    });
    root
}

pub(super) fn docks(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let application = core.application.clone();
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let commit_input_id = focus.commit_input_id.clone();
    let commit_input_focus = focus.commit_input_focus.clone();
    let history_query_focus = focus.history_query_focus.clone();
    let source_control_left = arr.r.source_control_left;
    let editor_region = arr.r.editor_region;
    let editor_visible = arr.r.editor_visible;
    let editor_area = arr.r.editor_area;
    let fallback_commits_rect = arr.r.fallback_commits_rect;
    let source_control_rect = arr.r.source_control_rect;
    if editor_visible {
        for sash in s.workspace.layout().sashes(editor_area.into()) {
            root = root.child(crate::app::pane_chrome::render(sash, state.clone()));
        }
    }
    if let Some(rect) = fallback_commits_rect {
        if let Some(tab) = s.log_panel_visible() {
            root = root.child(crate::app::log_panel::render(
                rect,
                tab,
                state.clone(),
                crate::app::terminal_view::DockHost {
                    terminal_tabs: terminal_tabs.clone(),
                    editor_focus: editor_focus.clone(),
                    terminal_focus: terminal_focus.clone(),
                    application: application.clone(),
                },
                None,
                editor_region.height(),
                editor_area,
            ));
        } else {
            let (state, terminal_tabs, git_store, application) = (
                state.clone(),
                terminal_tabs.clone(),
                git_store.clone(),
                application.clone(),
            );
            let (editor_focus, terminal_focus, history_query_focus) = (
                editor_focus.clone(),
                terminal_focus.clone(),
                history_query_focus.clone(),
            );
            let max_height = editor_region.height();
            root = root.child(local_space_component(rect, move |_cx, local| {
                terminal::render_commits(
                    local,
                    state,
                    terminal::DockHost {
                        terminal_tabs,
                        editor_focus,
                        terminal_focus,
                        application,
                    },
                    git_store,
                    None,
                    max_height,
                    history_query_focus,
                )
            }));
        }
    }
    if source_control_left {
        let (state, git_store, editor_focus) =
            (state.clone(), git_store.clone(), editor_focus.clone());
        root = root.child(local_space_component(
            source_control_rect,
            move |_cx, local| {
                git_panel::render(
                    local,
                    crate::app::git_view::binding(&state, &git_store),
                    git_store.into(),
                    editor_focus,
                    commit_input_focus,
                    commit_input_id,
                )
            },
        ));
    }
    root
}

pub(super) fn drawer(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
) -> Element {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let application = core.application.clone();
    let editor_focus = focus.editor_focus.clone();
    let explorer_create_input_id = focus.explorer_create_input_id.clone();
    let explorer_create_input_focus = focus.explorer_create_input_focus.clone();
    let search_query_id = focus.search_query_id.clone();
    let search_query_focus = focus.search_query_focus.clone();
    let search_include_id = focus.search_include_id.clone();
    let search_include_focus = focus.search_include_focus.clone();
    let search_exclude_id = focus.search_exclude_id.clone();
    let search_exclude_focus = focus.search_exclude_focus.clone();
    let search_replace_id = focus.search_replace_id.clone();
    let search_replace_focus = focus.search_replace_focus.clone();
    let search_results_id = focus.search_results_id.clone();
    let search_results_focus = focus.search_results_focus.clone();
    let show_drawer = arr.r.show_drawer;
    let explorer_rect = arr.r.explorer_rect;
    let explorer_tree_rect = arr.r.explorer_tree_rect;
    let search_rect = arr.r.search_rect;
    let outline_rect = arr.r.outline_rect;
    let code_rect = arr.p.code_rect;
    let explorer_services = arr.m.explorer_services.clone();
    if show_drawer {
        root = root.child({
            let (state, git_store, services) =
                (state.clone(), git_store.clone(), explorer_services.clone());
            let (input_id, input_focus) = (
                explorer_create_input_id.clone(),
                explorer_create_input_focus.clone(),
            );
            component(explorer_tree_rect, move |_cx, &explorer_rect| {
                crate::app::explorer_view::render(
                    explorer_rect,
                    &state,
                    &git_store,
                    &services,
                    crate::ui::explorer::commands::EditInput {
                        id: input_id.clone(),
                        focus: input_focus.clone(),
                    },
                )
            })
        });
        root = root.child(crate::app::search::render(
            search_rect,
            explorer_rect,
            state.clone(),
            application.as_ref().clone(),
            editor_focus.clone(),
            code_rect,
            crate::ui::search::view::Inputs {
                ids: [
                    search_query_id,
                    search_include_id,
                    search_exclude_id,
                    search_replace_id,
                ],
                focus: [
                    search_query_focus,
                    search_include_focus,
                    search_exclude_focus,
                    search_replace_focus,
                ],
                results_id: search_results_id,
                results_focus: search_results_focus,
            },
        ));
        root = root.child(crate::app::outline_view::render(
            outline_rect,
            explorer_rect,
            &state,
            code_rect,
        ));
    }
    root
}

pub(super) fn terminal_regions(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let layout_map_store = core.layout_map_store.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let terminal_cursor_visible = core.terminal_cursor_visible;
    let application = core.application.clone();
    let editor_focus = focus.editor_focus.clone();
    let terminal_id = focus.terminal_id.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let history_query_focus = focus.history_query_focus.clone();
    let application_snapshot = arr.r.application_snapshot.clone();
    let editor_region = arr.r.editor_region;
    let default_terminal_region = arr.r.default_terminal_region;
    for (region, content, rect) in &application_snapshot.regions {
        if !matches!(content, Content::Terminal { .. }) {
            continue;
        }
        if let Some(tab) = s.log_panel_visible()
            && Some(*region) == default_terminal_region
        {
            root = root.child(crate::app::log_panel::render(
                (*rect).into(),
                tab,
                state.clone(),
                crate::app::terminal_view::DockHost {
                    terminal_tabs: terminal_tabs.clone(),
                    editor_focus: editor_focus.clone(),
                    terminal_focus: terminal_focus.clone(),
                    application: application.clone(),
                },
                Some(*region),
                editor_region.height(),
                editor_region,
            ));
            continue;
        }
        if s.git_panel_visible() && Some(*region) == default_terminal_region {
            let (state, terminal_tabs, git_store, application) = (
                state.clone(),
                terminal_tabs.clone(),
                git_store.clone(),
                application.clone(),
            );
            let (editor_focus, terminal_focus, history_query_focus) = (
                editor_focus.clone(),
                terminal_focus.clone(),
                history_query_focus.clone(),
            );
            let (region, max_height) = (*region, editor_region.height());
            root = root.child(local_space_component((*rect).into(), move |_cx, local| {
                terminal::render_commits(
                    local,
                    state,
                    terminal::DockHost {
                        terminal_tabs,
                        editor_focus,
                        terminal_focus,
                        application,
                    },
                    git_store,
                    Some(region),
                    max_height,
                    history_query_focus,
                )
            }));
            continue;
        }
        root = root.child(terminal::render_region(
            (*rect).into(),
            state.clone(),
            layout_map_store.clone(),
            terminal::Seat {
                editor_focus: editor_focus.clone(),
                terminal_focus: terminal_focus.clone(),
                terminal_id: terminal_id.clone(),
                terminal_tabs: terminal_tabs.clone(),
                application: application.clone(),
                cursor_blink_visible: terminal_cursor_visible,
            },
            *region,
        ));
    }
    for divider in &application_snapshot.dividers {
        root = root.child(layout_map::render_divider(divider.clone(), state.clone()));
    }
    root
}

pub(super) fn statusbar(
    mut root: Element,
    core: &Core,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let titlebar_rect = arr.r.titlebar_rect;
    let statusbar_rect = arr.r.statusbar_rect;
    root = root.child({
        let (state, git_store) = (state.clone(), git_store.clone());
        component(
            (statusbar_rect, s.git.model.diff_loading().is_some()),
            move |_cx, &(statusbar_rect, diff_loading)| {
                let app = state.get();
                let manage = crate::ui::git::badge::Manage {
                    open: app
                        .chrome
                        .menu
                        .is_some_and(|open| open.kind == crate::app::action_menu::Kind::Manage),
                    attention: crate::app::extensions_view::needs_attention(&state),
                    press: {
                        let state = state.clone();
                        std::sync::Arc::new(move || {
                            state.update(|app| {
                                crate::app::action_menu::toggle(
                                    app,
                                    crate::app::action_menu::Kind::Manage,
                                )
                            })
                        })
                    },
                };
                let leading_state = state.clone();
                let leading_store = git_store.clone();
                crate::app::chrome::status_with(
                    statusbar_rect,
                    state.clone(),
                    Some(move |origin| {
                        crate::ui::git::badge::status_leading(
                            origin,
                            statusbar_rect.height(),
                            statusbar_rect.left + crate::ui::git::badge::LEFT,
                            manage.clone(),
                            crate::app::git_view::binding(&leading_state, &leading_store),
                            leading_store.clone().into(),
                            diff_loading,
                        )
                    }),
                )
            },
        )
    });
    // Content backgrounds can blend onto the same physical pixel row at
    // fractional scales. Paint the title bar rule above them, before popups.
    root = root.child(crate::ui::titlebar::bottom_border(titlebar_rect));
    root
}

pub(super) fn tooltips(mut root: Element, core: &Core, arr: &Arrangement, s: &AppState) -> Element {
    let git_store = core.git_store.clone();
    let vp = core.vp;
    let show_clone_dialog = arr.r.show_clone_dialog;
    let strips = arr.p.strips.clone();
    let layout_view = arr.m.layout_view.clone();
    let layout_anchor = arr.m.layout_anchor;
    let tab_tooltip_allowed = s.explorer.ui.menu.is_none()
        && s.editor.tabs.tab_context_menu.is_none()
        && s.terminal.ui.terminal_tab_context_menu.is_none()
        && s.terminal.ui.terminal_workspace_picker.is_none()
        && s.git.ui.branch_picker.is_none()
        && !s.palette.visible
        && !s.highlight_menu.visible
        && s.git.ui.stash_switch.is_none()
        && s.git.ui.menu.is_none()
        && s.git.ui.confirm.is_none()
        && !show_clone_dialog
        && s.editor.close_request.is_none();
    root = root.child(crate::app::tabs::render_tooltip(
        vp,
        &strips,
        s,
        tab_tooltip_allowed,
    ));
    if s.git_panel_visible()
        && s.explorer.ui.menu.is_none()
        && s.git.ui.menu.is_none()
        && s.git.ui.confirm.is_none()
        && s.git.ui.branch_picker.is_none()
        && s.git.ui.stash_switch.is_none()
        && !show_clone_dialog
        && s.editor.close_request.is_none()
        && let Some(card) = git_panel::render_commit_card(vp, &s.git).or_else(|| {
            git_store
                .get()
                .active()
                .and_then(|repository| crate::ui::git::tag_card::render(vp, &s.git, repository))
        })
    {
        root = root.child(card);
    }

    root = root.child(crate::ui::layout_visibility::render(
        vp,
        layout_anchor,
        layout_view,
    ));
    root
}

pub(super) fn log_and_image_menus(
    mut root: Element,
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let vp = core.vp;
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let statusbar_rect = arr.r.statusbar_rect;
    let dock_rect = arr.r.dock_rect;
    let fallback_commits_rect = arr.r.fallback_commits_rect;
    if s.log_panel_visible().is_some() {
        let narrow = dock_rect
            .or(fallback_commits_rect)
            .is_some_and(|rect| rect.width() < 560.0);
        if let Some(menu) = crate::app::log_panel::menu_overlay(vp, &state, narrow) {
            root = root.child(menu);
        }
    }
    let image_menu = s.editor.images.menu.filter(|menu| {
        s.workspace.active() == Some(menu.view)
            && s.workspace
                .view(menu.view)
                .is_some_and(|v| v.presentation == crate::domain::view::Presentation::Image)
    });
    let image_focus = cx.focus_handle(UiId::new(crate::ui::image_preview::FOCUS_ID));
    crate::ui::hold_focus(
        cx,
        image_menu.map(|_| s.terminal.ui.terminal_focused),
        image_focus,
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    if let Some(menu) = image_menu
        && let Some(frame) = crate::app::image_preview::frame(s, menu.view)
    {
        let (zoom, background) = crate::ui::image_preview::status_anchors(statusbar_rect, &frame);
        root = root.child(crate::ui::image_preview::menu(
            vp,
            if menu.kind == crate::ui::image_preview::MenuKind::Zoom {
                zoom
            } else {
                background
            },
            menu.kind,
            menu.selected,
            menu.hovered,
            frame.position,
            crate::app::image_preview::send(&state, menu.view),
        ));
    }
    root
}

pub(super) fn chrome_menus(
    mut root: Element,
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let vp = core.vp;
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let titlebar_rect = arr.r.titlebar_rect;
    let statusbar_rect = arr.r.statusbar_rect;
    let code_rect = arr.p.code_rect;
    let explorer_services = arr.m.explorer_services.clone();
    let chrome_menu_focus = cx.focus_handle(UiId::new(crate::ui::action_menu::FOCUS_ID));
    crate::ui::hold_focus(
        cx,
        s.chrome
            .menu
            .map(|open| open.restore_terminal)
            .or(s
                .chrome
                .path_menu
                .as_ref()
                .map(|menu| menu.restore_terminal))
            .or(s
                .chrome
                .path_context
                .as_ref()
                .map(|menu| menu.restore_terminal)),
        chrome_menu_focus,
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    if let Some(open) = s.chrome.menu {
        use crate::app::action_menu::Kind;
        use crate::ui::action_menu::Placement;
        let (anchor, placement) = match open.kind {
            // The project button's left edge, under the title bar.
            Kind::Project => (
                UiRect::new(
                    titlebar_rect.left + 6.0,
                    titlebar_rect.top,
                    titlebar_rect.left + 6.0,
                    titlebar_rect.bottom,
                ),
                Placement::Below,
            ),
            // The manage button, above the status bar.
            Kind::Manage => (
                UiRect::new(
                    statusbar_rect.left + crate::ui::git::badge::LEFT,
                    statusbar_rect.top,
                    statusbar_rect.left
                        + crate::ui::git::badge::LEFT
                        + crate::ui::git::badge::MANAGE_W,
                    statusbar_rect.bottom,
                ),
                Placement::Above,
            ),
        };
        let menu_state = state.clone();
        root = root.child(crate::ui::action_menu::render(
            vp,
            anchor,
            placement,
            crate::app::action_menu::items(&state, s, open.kind),
            open.selected,
            std::sync::Arc::new(move |event| crate::app::action_menu::run(&menu_state, event)),
        ));
    }
    // The lists a part of the title bar's path opened, side by side.
    if let Some(menu) = &s.chrome.path_menu {
        let menu_state = state.clone();
        root = root.child(crate::ui::action_menu::render_cascade(
            vp,
            menu.anchor,
            menu.levels(vp),
            std::sync::Arc::new(move |event| {
                crate::app::path_menu::run(&menu_state, event, vp, code_rect)
            }),
        ));
    }
    // The actions the right button opened on a part of the title bar's path.
    if let Some(menu) = &s.chrome.path_context {
        let (menu_state, services) = (state.clone(), explorer_services.clone());
        root = root.child(crate::ui::action_menu::render(
            vp,
            menu.anchor,
            crate::ui::action_menu::Placement::Below,
            menu.items(),
            menu.selected,
            std::sync::Arc::new(move |event| {
                crate::app::path_context::run(&menu_state, &services, event, code_rect)
            }),
        ));
    }
    root
}

pub(super) fn editing_menus(
    mut root: Element,
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let vp = core.vp;
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let statusbar_rect = arr.r.statusbar_rect;
    let editing_focus = cx.focus_handle(UiId::new(crate::ui::editing_menu::FOCUS_ID));
    crate::ui::hold_focus(
        cx,
        s.editor
            .editing
            .menu
            .filter(|(view, _)| s.workspace.active() == Some(*view))
            .map(|_| s.terminal.ui.terminal_focused),
        editing_focus.clone(),
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    if let Some((view, kind)) = s.editor.editing.menu
        && s.workspace.active() == Some(view)
    {
        let ending = kind == crate::app::editing::Menu::Ending;
        let status = crate::app::chrome::status_binding(&state).frame();
        if let Some(anchor) = crate::ui::statusbar::editing_anchor(statusbar_rect, &status, ending)
        {
            let labels = if ending {
                vec![
                    "LF",
                    "CRLF",
                    "User editor defaults…",
                    "Project editor defaults…",
                ]
            } else {
                vec![
                    "Indent: 2 spaces",
                    "Indent: 4 spaces",
                    "Indent: Tabs",
                    "Tab width: 2",
                    "Tab width: 4",
                    "Tab width: 8",
                    "User editor defaults…",
                    "Project editor defaults…",
                ]
            };
            let menu_state = state.clone();
            root = root.child(crate::ui::editing_menu::render(
                vp,
                anchor,
                if ending {
                    "statusbar.line-ending"
                } else {
                    "statusbar.indentation"
                },
                labels.into_iter().map(str::to_owned).collect(),
                s.editor.editing.selected,
                std::sync::Arc::new(move |event| {
                    crate::app::editing::menu_event(&menu_state, event)
                }),
            ));
        }
    }
    let encoding_focus = cx.focus_handle(UiId::new(crate::ui::encoding_picker::FOCUS_ID));
    crate::ui::hold_focus(
        cx,
        s.chrome
            .encoding
            .as_ref()
            .map(|_| s.terminal.ui.terminal_focused),
        encoding_focus.clone(),
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    if s.chrome.encoding.is_some() {
        let status = crate::app::chrome::status_binding(&state).frame();
        root = root.child(crate::ui::encoding_picker::render(
            vp,
            crate::ui::statusbar::encoding_anchor(statusbar_rect, &status),
            crate::app::encoding::binding(&state),
        ));
    }
    root
}

pub(super) fn context_menus(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let application = core.application.clone();
    let vp = core.vp;
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let branch_picker_input_id = focus.branch_picker_input_id.clone();
    let branch_picker_input_focus = focus.branch_picker_input_focus.clone();
    let stash_switch_id = focus.stash_switch_id.clone();
    let git_confirm_id = focus.git_confirm_id.clone();
    let git_tag_input_focus = focus.git_tag_input_focus.clone();
    let statusbar_rect = arr.r.statusbar_rect;
    let code_rect = arr.p.code_rect;
    let explorer_services = arr.m.explorer_services.clone();
    if let Some(pos) = s.editor.menu {
        root = root.child(crate::app::editor_view::menu(
            vp,
            code_rect,
            pos,
            state.clone(),
            editor_focus.clone(),
        ));
    }
    if let Some(pos) = s.explorer.ui.menu {
        root = root.child(crate::app::explorer_view::render_menu(
            vp,
            pos,
            &state,
            &explorer_services,
        ));
    }
    if s.editor.tabs.tab_context_menu.is_some() {
        root = root.child(crate::app::tab_menu::render(vp, state.clone()));
    }
    if s.terminal.ui.terminal_tab_context_menu.is_some()
        || s.terminal.ui.terminal_workspace_picker.is_some()
    {
        root = root.child(crate::app::terminal_view::menu(
            vp,
            state.clone(),
            terminal_tabs.clone(),
            application.clone(),
            terminal_focus.clone(),
            editor_focus.clone(),
        ));
    }
    if let Some(picker) = &s.git.ui.branch_picker {
        root = root.child(branch_picker::render(
            vp,
            crate::ui::git::branch_picker::Placement {
                edge: statusbar_rect.top,
                above: true,
            },
            picker,
            s.git.ui.branch_picker_input.text(),
            crate::app::git_view::binding(&state, &git_store),
            git_store.clone().into(),
            crate::ui::git::branch_picker::PickerField {
                focus: branch_picker_input_focus.clone(),
                id: branch_picker_input_id.clone(),
            },
        ));
    }
    if let Some(request) = &s.git.ui.stash_switch {
        root = root.child(stash_switch::render(
            vp,
            request,
            crate::app::git_view::binding(&state, &git_store),
            git_store.clone().into(),
            stash_switch_id.clone(),
        ));
    }
    if let Some(menu) = &s.git.ui.menu {
        root = root.child(git_menu::render(
            vp,
            menu,
            crate::app::git_view::binding(&state, &git_store),
            git_store.clone().into(),
            editor_focus.clone(),
        ));
    }
    if let Some(confirm) = &s.git.ui.confirm {
        root = root.child(git_confirm::render(
            vp,
            confirm,
            crate::app::git_view::binding(&state, &git_store),
            git_store.clone().into(),
            git_confirm_id.clone(),
            git_tag_input_focus.clone(),
        ));
    }
    root
}

pub(super) fn dialogs(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let application_context = core.application_context.clone();
    let vp = core.vp;
    let editor_focus = focus.editor_focus.clone();
    let clone_input_id = focus.clone_input_id.clone();
    let clone_input_focus = focus.clone_input_focus.clone();
    let explorer_create_input_id = focus.explorer_create_input_id.clone();
    let explorer_create_input_focus = focus.explorer_create_input_focus.clone();
    let close_dialog_id = focus.close_dialog_id.clone();
    let trust_dialog_id = focus.trust_dialog_id.clone();
    let show_clone_dialog = arr.r.show_clone_dialog;
    let explorer_services = arr.m.explorer_services.clone();
    if show_clone_dialog {
        root = root.child(clone_repository::render(
            vp,
            crate::app::git_view::binding(&state, &git_store),
            clone_input_focus,
            clone_input_id,
        ));
    }
    if s.editor.close_request.is_some() {
        root = root.child(crate::app::close_dialog::render(
            vp,
            state.clone(),
            close_dialog_id,
            editor_focus.clone(),
            application_context.windows(),
        ));
    }
    if crate::ui::explorer::confirm::visible(&s.explorer) {
        root = root.child(crate::app::explorer_view::render_confirmation(
            vp,
            &state,
            &explorer_services,
            crate::ui::explorer::commands::EditInput {
                id: explorer_create_input_id,
                focus: explorer_create_input_focus,
            },
        ));
    }
    if crate::app::trust_prompt::question(s).is_some() {
        root = root.child(crate::app::trust_prompt::render(
            vp,
            state.clone(),
            trust_dialog_id,
            editor_focus.clone(),
        ));
    }
    root
}

pub(super) fn prompts(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let vp = core.vp;
    let editor_focus = focus.editor_focus.clone();
    let palette_input_id = focus.palette_input_id.clone();
    let palette_input_focus = focus.palette_input_focus.clone();
    let link_dialog_id = focus.link_dialog_id.clone();
    let highlight_menu_input_id = focus.highlight_menu_input_id.clone();
    let highlight_menu_input_focus = focus.highlight_menu_input_focus.clone();
    let key_env = arr.m.key_env.clone();
    if let Some(prompt) =
        crate::app::deeplink::prompt_element(vp, &state, link_dialog_id, editor_focus.clone())
    {
        root = root.child(prompt);
    }
    if s.highlight_menu.visible {
        root = root.child(crate::ui::highlight_menu::render(
            vp,
            crate::app::highlight_menu::binding(&state),
            highlight_menu_input_focus.clone(),
            highlight_menu_input_id.clone(),
        ));
    }
    if s.language_services_menu.visible {
        root = root.child(crate::ui::language_services_menu::render(
            vp,
            crate::app::language_services_menu::binding(&state),
        ));
    }
    if s.palette.visible {
        root = root.child(crate::ui::palette::render(
            vp,
            crate::app::palette::binding(&state, key_env.clone()),
            palette_input_focus.clone(),
            palette_input_id.clone(),
        ));
    }
    {
        let send: crate::ui::notifications::Send = {
            let state = state.clone();
            std::sync::Arc::new(move |command| {
                // A handler runs after the update, so it may update the state itself.
                let mut handlers = Vec::new();
                state.try_update(|app| {
                    handlers = app.notification_command(command);
                    true
                });
                for handler in handlers {
                    handler();
                }
            })
        };
        if let Some(frame) = s.notification_line_frame() {
            root = root.child(crate::ui::notifications::line(
                vp,
                vp.bottom - theme::STATUS_H,
                frame,
                send.clone(),
            ));
        }
        if s.notification_bell_visible() {
            root = root.child(crate::ui::notifications::bell(
                vp,
                s.notification_bell_frame(),
                send.clone(),
            ));
        }
        if let Some(frame) = s.notification_popover_frame() {
            root = root.child(crate::ui::notifications::popover(vp, frame, send));
        }
    }
    let lift = if s.notification_line_frame().is_some() {
        crate::ui::notifications::LINE_H
    } else {
        0.0
    };
    root = root.child(toast::render(
        vp,
        lift,
        crate::app::presentation::toast(&state),
        crate::app::presentation::dismiss_toast(state.clone()),
    ));
    root
}

pub(super) fn drag_feedback(
    mut root: Element,
    core: &Core,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let tab_drag_x = core.tab_drag_x.clone();
    let vp = core.vp;
    let regions = arr.p.regions.clone();
    // Keep the overlays in a fixed child slot so adding a preview only damages
    // the feedback itself, even when window-wide overlays follow it.
    let mut drag_feedback = group(UiRect::default()).key("drag-feedback");
    let file_drop = s
        .editor
        .tabs
        .file_drag
        .as_ref()
        .filter(|drag| drag.active)
        .and_then(|drag| drag.drop);
    if let Some(TabDrop::Pane { pane, split }) = s
        .editor
        .tabs
        .tab_drag
        .as_ref()
        .filter(|drag| drag.active)
        .and_then(|drag| drag.drop)
        .or(file_drop)
        && let Some(region) = regions.iter().find(|region| region.pane == pane)
    {
        drag_feedback = drag_feedback.child(lgui::prelude::panel(
            tabs::drop_preview(region.body, split),
            VisualStyle::filled(theme::c().accent).alpha(40),
        ));
    }

    // The dragged drawer file's name follows the pointer.
    if let Some(drag) = s.editor.tabs.file_drag.as_ref().filter(|drag| drag.active) {
        let name = drag.path.file_name().map_or_else(
            || drag.path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let width = tabs::measure(&name, theme::SMALL, 400) + 20.0;
        let left = (drag.point.0 + 12.0).min(vp.right - width - 4.0);
        let top = (drag.point.1 + 8.0).min(vp.bottom - 28.0);
        let label = UiRect::new(left, top, left + width, top + 24.0);
        drag_feedback = drag_feedback.child(
            theme::bordered(label, theme::c().surface, theme::c().border, 4.0, 1.0).child(
                lgui::prelude::text(
                    UiRect::new(
                        label.left + 9.0,
                        label.top + 4.0,
                        label.right - 9.0,
                        label.bottom - 3.0,
                    ),
                    name,
                    theme::mono(theme::c().text_soft, theme::SMALL),
                ),
            ),
        );
    }

    if let Some(tab) = crate::app::tabs::render_dragged_tab(s, tab_drag_x) {
        drag_feedback = drag_feedback.child(tab);
    }
    root = root.child(drag_feedback);
    root
}

pub(super) fn finish(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let layout_map_store = core.layout_map_store.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let vp = core.vp;
    let terminal_focus = focus.terminal_focus.clone();
    let content_area = arr.r.content_area;
    root = root.child(crate::ui::extension_widgets::overlays(vp));
    if let Some(layer) = crate::app::file_preview::status_layer(vp, s, state.clone()) {
        root = root.child(layer);
    }
    let ui_state = state.clone();
    let extension_layer = crate::ui::extension_widgets::layer(
        vp,
        s.extension_widgets.roots_for(
            s.workspace
                .active()
                .and_then(|view| s.workspace.view_meta(view))
                .map(|meta| meta.context_key())
                .as_deref(),
        ),
        Arc::new(move |origin, payload| {
            if let Some(host) = ui_state.services().and_then(|runtime| runtime.extensions()) {
                host.ui_event(&ui_state.get(), origin, payload);
            }
        }),
    );
    lgui::core::context_provider(
        theme::widget_theme(),
        root.child(extension_layer).child(layout_map::render(
            content_area,
            state.clone(),
            layout_map_store.clone(),
            terminal_tabs.clone(),
            terminal_focus.clone(),
        )),
    )
}

pub(super) fn pane_surface(
    core: &Core,
    focus: &Focuses,
    s: &AppState,
    pane: PaneId,
    body: UiRect,
    surface_id: UiId,
) -> Element {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let application_context = core.application_context.clone();
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let keymap_search_id = focus.keymap_search_id.clone();
    let keymap_search_focus = focus.keymap_search_focus.clone();
    let extensions_search_id = focus.extensions_search_id.clone();
    let extensions_search_focus = focus.extensions_search_focus.clone();
    match s.pane_surface(pane) {
        MainSurface::Settings => crate::app::settings::render(body, state.clone()),
        MainSurface::Keymap => crate::app::keymap_view::render(
            body,
            state.clone(),
            keymap_search_id.clone(),
            keymap_search_focus.clone(),
        ),
        MainSurface::Extensions => crate::app::extensions_view::render(
            pane,
            body,
            state.clone(),
            extensions_search_id.clone(),
            extensions_search_focus.clone(),
        ),
        MainSurface::Diff => crate::app::diff_view::render(
            pane,
            body,
            state.clone(),
            crate::app::git_view::binding(&state, &git_store),
            surface_id,
            editor_focus.clone(),
            crate::app::editor_view::binding(state.clone(), git_store.clone(), pane, body),
        ),
        MainSurface::Markdown => crate::app::markdown_view::render(
            pane,
            body,
            state.clone(),
            surface_id,
            editor_focus.clone(),
            application_context.clipboard(),
        ),
        MainSurface::Image => crate::app::image_preview::render(
            pane,
            body,
            state.clone(),
            surface_id,
            editor_focus.clone(),
        ),
        MainSurface::FilePreview => crate::app::file_preview::render(
            pane,
            body,
            state.clone(),
            surface_id,
            editor_focus.clone(),
        ),
        MainSurface::Editor => {
            let editor = editor_view::render(
                pane,
                body,
                crate::app::editor_view::binding(state.clone(), git_store.clone(), pane, body),
                surface_id,
                editor_focus.clone(),
            );
            if s.editor.find.open && s.workspace.active_pane() == pane {
                // A sibling of the editor, not its child: the editor takes the keyboard on any
                // focus, press or key that reaches it from below, and so would act on what is
                // typed or dragged in the box.
                lgui::prelude::panel(body, VisualStyle::default())
                    .child(editor)
                    .child(crate::app::editor_find::render(
                        body,
                        state.clone(),
                        editor_focus.clone(),
                    ))
            } else {
                editor
            }
        }
        MainSurface::Empty => {
            if let Some(error) = s.workspace.pane_open_error(pane) {
                let activate = state.clone();
                let focus = editor_focus.clone();
                crate::ui::file_error::render(body, error, surface_id)
                    .event_policy(lgui::core::EventPolicy::INTERACTIVE)
                    .on_click(move || {
                        activate.update(|app| {
                            app.workspace.activate_pane(pane);
                        });
                        focus.focus();
                    })
            } else {
                Element::new(move |_cx| {
                    UiElement::panel(surface_id, body, VisualStyle::filled(theme::c().bg))
                })
            }
        }
        MainSurface::WorkspaceHome => crate::app::chrome::workspace_home(
            body,
            state.clone(),
            surface_id,
            editor_focus.clone(),
            terminal_focus.clone(),
            terminal_tabs.clone(),
        ),
        MainSurface::Welcome => {
            crate::app::chrome::welcome(body, state.clone(), surface_id, editor_focus.clone())
        }
    }
}

/// The title bar, panes, docks, drawer, status bar and every menu and dialog,
/// back to front.
pub(super) fn compose_layers(
    mut root: Element,
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    root = titlebar(root, core, arr);
    root = panes(root, core, focus, arr, s);
    root = docks(root, core, focus, arr, s);
    root = drawer(root, core, focus, arr);
    root = terminal_regions(root, core, focus, arr, s);
    root = statusbar(root, core, arr, s);
    root = tooltips(root, core, arr, s);
    root = log_and_image_menus(root, cx, core, focus, arr, s);
    root = chrome_menus(root, cx, core, focus, arr, s);
    root = editing_menus(root, cx, core, focus, arr, s);
    root = context_menus(root, core, focus, arr, s);
    root = dialogs(root, core, focus, arr, s);
    root = prompts(root, core, focus, arr, s);
    drag_feedback(root, core, arr, s)
}
