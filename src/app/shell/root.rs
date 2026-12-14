//! The root element and the pointer handlers that sit on it.

use super::*;

pub(super) fn root_with_keys(core: &Core, focus: &Focuses, arr: &Arrangement) -> Element {
    let state = core.state.clone();
    let layout_map_store = core.layout_map_store.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let vp = core.vp;
    let terminal_focus = focus.terminal_focus.clone();
    let content_area = arr.r.content_area;
    let key_env = arr.m.key_env.clone();
    let layout_view = arr.m.layout_view.clone();
    let layout_anchor = arr.m.layout_anchor;
    let mut root = crate::ui::layout_visibility::attach(
        window_root(vp),
        vp,
        layout_anchor,
        layout_view.clone(),
    );
    root = layout_map::attach(
        root,
        state.clone(),
        layout_map_store.clone(),
        terminal_tabs.clone(),
        content_area,
        terminal_focus.clone(),
    );
    for kind in [UiEventKind::KeyDown, UiEventKind::KeyUp] {
        let modifiers_state = state.clone();
        root = root.on_event_capture(kind, move |_, payload| {
            if let UiEventPayload::Keyboard { event } = payload {
                modifiers_state.try_update(|app| {
                    let mut modifiers = event.modifiers;
                    // Winit can report the modifier transition after the key event itself.
                    if event.key == lgui::core::LogicalKey::Named(lgui::core::NamedKey::Shift) {
                        modifiers.set(
                            lgui::core::KeyModifiers::SHIFT,
                            event.state == lgui::core::KeyState::Down,
                        );
                    }
                    if event.key == lgui::core::LogicalKey::Named(lgui::core::NamedKey::Control) {
                        modifiers.set(
                            lgui::core::KeyModifiers::CONTROL,
                            event.state == lgui::core::KeyState::Down,
                        );
                    }
                    let changed = app.editor.modifiers != modifiers;
                    app.editor.modifiers = modifiers;
                    changed
                });
            }
        });
    }
    // Every bound key resolves here, in the capture phase, before the focused
    // element sees it (see `key_actions`).
    root = key_actions::attach(root, key_env.clone());
    root
}

pub(super) fn track_hovers(
    mut root: Element,
    core: &Core,
    arr: &Arrangement,
    s: &AppState,
) -> Element {
    let state = core.state.clone();
    let explorer_hover = core.explorer_hover.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let terminal_tab_snapshot = core.terminal_tab_snapshot.clone();
    let application = core.application.clone();
    let show_drawer = arr.r.show_drawer;
    let application_snapshot = arr.r.application_snapshot.clone();
    let default_terminal_region = arr.r.default_terminal_region;
    let dock_rect = arr.r.dock_rect;
    let fallback_commits_rect = arr.r.fallback_commits_rect;
    let explorer_tree_rect = arr.r.explorer_tree_rect;
    let outline_rect = arr.r.outline_rect;
    // Each visible terminal split reveals its own scrollbar on pointer entry.
    let terminal_hover_sessions = application_snapshot
        .regions
        .iter()
        .flat_map(|(region, content, rect)| {
            if s.dock_other_visible() && Some(*region) == default_terminal_region {
                return Vec::new();
            }
            let Content::Terminal { tabs, active } = content else {
                return Vec::new();
            };
            let sessions = terminal_tab_snapshot
                .region_view(tabs, *active)
                .active_group();
            let weights = sessions
                .iter()
                .map(|session| session.width_weight)
                .collect::<Vec<_>>();
            let rects = crate::ui::terminal::view::weighted_pane_rects((*rect).into(), &weights);
            sessions
                .into_iter()
                .zip(rects)
                .map(|(session, rect)| (session.id, rect))
                .collect::<Vec<_>>()
        })
        .collect();
    root = crate::ui::terminal::view::track_hover(
        root,
        terminal::binding(&state, &terminal_tabs, &application).0,
        terminal_hover_sessions,
    );

    // Output and Problems fade their scrollbar when the pointer leaves the list.
    root = crate::app::log_panel::track_hover(
        root,
        &state,
        s.log_panel_visible()
            .and(dock_rect.or(fallback_commits_rect))
            .map(|dock| UiRect::new(dock.left, dock.top + theme::TABS_H, dock.right, dock.bottom)),
    );

    // Track the whole drawer at the root so moving into sibling regions or
    // overlays hides its scrollbar immediately.
    let st_hover = state.clone();
    let st_hover_row = explorer_hover.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let pointer = in_window(ctx, pointer);
            let hovered = show_drawer && explorer_tree_rect.contains(pointer.point);
            if !hovered {
                st_hover_row.set(None);
            }
            st_hover.try_update(move |app| {
                let changed = app.explorer.ui.hovered != hovered;
                app.explorer.ui.hovered = hovered;
                changed
            });
        }
    });

    // The attention line stays on its notification while the pointer is over it.
    let line_rect = s.attention_line_visible().then(|| {
        UiRect::new(
            0.0,
            core.h - theme::STATUS_H - crate::ui::notifications::LINE_H,
            core.w,
            core.h - theme::STATUS_H,
        )
    });
    let st_line_hover = state.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let pointer = in_window(ctx, pointer);
            let inside = line_rect.is_some_and(|rect| rect.contains(pointer.point));
            st_line_hover.try_update(move |app| {
                let changed = app.chrome.notification_ui.line_hovered != inside;
                app.chrome.notification_ui.line_hovered = inside;
                changed
            });
        }
    });

    // The Outline section shows its scrollbar on the same terms.
    let outline_drawer = show_drawer && s.drawer.outline_open;
    let st_outline_hover = state.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let pointer = in_window(ctx, pointer);
            let inside = outline_drawer && outline_rect.contains(pointer.point);
            st_outline_hover.try_update(move |app| {
                let ui = &mut app.editor.language.outline;
                let changed = ui.pointer_inside != inside || (!inside && ui.hovered.is_some());
                ui.pointer_inside = inside;
                if !inside {
                    ui.hovered = None;
                }
                changed
            });
        }
    });
    root
}

pub(super) fn track_git_and_editor_hover(
    mut root: Element,
    core: &Core,
    arr: &Arrangement,
) -> Element {
    let state = core.state.clone();
    let source_control_left = arr.r.source_control_left;
    let git_panel_rect = arr.r.git_panel_rect;
    let source_control_rect = arr.r.source_control_rect;
    let bodies = arr.p.bodies.clone();
    // Keep Source Control's overlay scrollbar behavior aligned with Explorer:
    // it is visible while the pointer is inside the drawer or while its thumb
    // is being dragged.
    let st_git_hover = state.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let pointer = in_window(ctx, pointer);
            let hovered = (source_control_left && source_control_rect.contains(pointer.point))
                || git_panel_rect.is_some_and(|rect| rect.contains(pointer.point));
            st_git_hover.try_update(move |app| {
                let mut changed = app.git.ui.hovered != hovered;
                app.git.ui.hovered = hovered;
                if !hovered && app.git.ui.scroll_hover.take().is_some() {
                    changed = true;
                }
                // Leaving the drawer drops its row hover; the drawer only
                // tracks moves inside itself.
                if !hovered && app.git.ui.hover.is_some() {
                    app.git.ui.hover = None;
                    app.git.ui.clear_hover_cards();
                    changed = true;
                }
                changed
            });
        }
    });

    let st_editor_hover = state.clone();
    let hover_bodies = bodies.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let pointer = in_window(ctx, pointer);
            let hovered = hover_bodies
                .iter()
                .find(|(_, rect)| rect.contains(pointer.point))
                .map(|(pane, _)| *pane);
            st_editor_hover.try_update(move |app| {
                let mut changed = app.editor.editor_hovered != hovered
                    || (hovered.is_none()
                        && (app.chrome.welcome_hover.is_some()
                            || app.chrome.workspace_home_hover.is_some()));
                app.editor.editor_hovered = hovered;
                // A pane's gutter only sees moves inside it; drop its hover
                // once the pointer leaves the pane.
                if app
                    .editor
                    .editor_gutter_hover
                    .is_some_and(|(pane, _)| Some(pane) != hovered)
                {
                    app.editor.editor_gutter_hover = None;
                    changed = true;
                }
                if app
                    .editor
                    .editor_diagnostic_hover
                    .as_ref()
                    .is_some_and(|(pane, _)| Some(*pane) != hovered)
                {
                    app.editor.editor_diagnostic_hover = None;
                    changed = true;
                }
                // The code card belongs to the pane it opened in; the pane never sees this move.
                changed |= crate::app::language_ui::hover::leave(app, hovered);
                if hovered.is_none() {
                    app.chrome.welcome_hover = None;
                    app.chrome.workspace_home_hover = None;
                }
                changed
            });
        }
    });
    root
}

pub(super) fn track_presses(
    mut root: Element,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
) -> Element {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let tab_drag_x = core.tab_drag_x.clone();
    let editor_focus = focus.editor_focus.clone();
    let pane_rects = arr.p.pane_rects.clone();
    let regions = arr.p.regions.clone();
    // Pressing anywhere in a pane focuses it before the pressed element reacts,
    // so surface handlers can keep acting on the active pane. Open overlays
    // keep focus where it is: their actions target the pane they opened for.
    let st_pane_focus = state.clone();
    let focus_panes = pane_rects.clone();
    root = root.on_event_capture(UiEventKind::PointerDown, move |ctx, payload| {
        if let UiEventPayload::PointerDown { pointer, .. } = payload
            && let pointer = in_window(ctx, pointer)
            && let Some(pane) = focus_panes
                .iter()
                .find(|(_, rect)| rect.contains(pointer.point))
                .map(|(pane, _)| *pane)
        {
            st_pane_focus.try_update(move |app| {
                let overlay = app.layout.visibility_popup.is_some()
                    || app.editor.menu.is_some()
                    || app.explorer.ui.menu.is_some()
                    || app.editor.tabs.tab_context_menu.is_some()
                    || app.terminal.ui.terminal_tab_context_menu.is_some()
                    || app.terminal.ui.terminal_workspace_picker.is_some()
                    || app.git.ui.branch_picker.is_some()
                    || app.palette.visible
                    || app.highlight_menu.visible
                    || app.git.ui.stash_switch.is_some()
                    || app.git.ui.menu.is_some()
                    || app.git.ui.confirm.is_some()
                    || app.editor.close_request.is_some()
                    || app.editor.overwrite.is_some()
                    || app.git.ui.clone_visible;
                !overlay && app.workspace.activate_pane(pane)
            });
        }
    });

    root = crate::app::tabs::track_pointer(root, &state, &regions, tab_drag_x.clone());
    // A press starts a new selection in the Output list, or leaves the old one behind.
    let st_output_selection = state.clone();
    root = root.on_event_capture(UiEventKind::PointerDown, move |_ctx, _payload| {
        st_output_selection.try_update(|app| app.log_panel.selection.take().is_some());
    });

    // A release that never arrived must not drop a stale file on the next
    // click; a file row press records a fresh drag after this runs.
    let st_stale_file_drag = state.clone();
    root = root.on_event_capture(UiEventKind::PointerDown, move |_ctx, _payload| {
        st_stale_file_drag.try_update(|app| {
            let local = app.editor.tabs.file_drag.take().is_some();
            let provided = app.explorer.ui.pressed_resource.take().is_some();
            local || provided
        });
    });
    // A drawer file press becomes a drag into the editor once it moves;
    // its release either opens it like a click or drops it on a pane.
    let st_file_drag = state.clone();
    let file_drag_regions = regions.clone();
    root = root.on_event_capture(UiEventKind::PointerDrag, move |ctx, payload| {
        if let UiEventPayload::PointerDrag { pointer } = payload {
            let pointer = in_window(ctx, pointer);
            st_file_drag.try_update(|app| {
                crate::app::tabs::update_file_drag(
                    app,
                    &file_drag_regions,
                    pointer.point.x,
                    pointer.point.y,
                )
            });
        }
    });
    let st_file_drop = state.clone();
    let file_drop_store = git_store.clone();
    let file_drop_focus = editor_focus.clone();
    root = root.on_event_capture(UiEventKind::PointerUp, move |_ctx, _payload| {
        if crate::app::explorer::finish_drawer_file_drag(&st_file_drop, file_drop_store.get()) {
            file_drop_focus.focus();
        }
    });
    root
}

pub(super) fn track_drags(mut root: Element, core: &Core, arr: &Arrangement) -> Element {
    let state = core.state.clone();
    let code_rect = arr.p.code_rect;
    // Keep editor scrollbar drags alive while the pointer is anywhere in the
    // window. Relying only on the narrow thumb/track as the drag source makes
    // the interaction fragile once the pointer leaves that hit region.
    let st_editor_scrollbar_drag = state.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let pointer = in_window(ctx, pointer);
            st_editor_scrollbar_drag.try_update(|app| {
                if app.editor.images.drag.is_some() {
                    return crate::app::image_preview::drag(app, pointer.point.x, pointer.point.y);
                }
                if app.main_surface() == MainSurface::Diff {
                    crate::app::diff_view::drag_scrollbars(
                        app,
                        code_rect,
                        pointer.point.x,
                        pointer.point.y,
                    )
                } else {
                    crate::app::editor::drag_scrollbars(
                        app,
                        code_rect,
                        pointer.point.x,
                        pointer.point.y,
                    )
                }
            });
        }
    });
    // A press that began in a file preview goes on after the pointer leaves it, even
    // out of the window, so dragging a scrollbar or a selection does not stop at an edge.
    // A plain move is only reported over an element that takes hover, while a drag is
    // reported for as long as the press lasts, wherever the pointer is.
    let st_preview_move = state.clone();
    root = root.on_event_capture(UiEventKind::PointerDrag, move |ctx, payload| {
        if let UiEventPayload::PointerDrag { pointer } = payload {
            let pointer = in_window(ctx, pointer);
            crate::app::file_preview::follow_press(
                &st_preview_move,
                pointer.point.x,
                pointer.point.y,
                false,
            );
        }
    });
    let st_preview_up = state.clone();
    root = root.on_event_capture(UiEventKind::PointerUp, move |ctx, payload| {
        // Whatever the button, the press ends; where the pointer is comes from the last move.
        let (x, y) = match payload {
            UiEventPayload::PointerUp { pointer, .. } => {
                let point = ctx.window_point(pointer.point);
                (point.x, point.y)
            }
            _ => return,
        };
        crate::app::file_preview::follow_press(&st_preview_up, x, y, true);
    });
    let st_editor_scrollbar_up = state.clone();
    root = root.on_event_capture(UiEventKind::PointerUp, move |_ctx, _payload| {
        st_editor_scrollbar_up.try_update(|app| {
            let image = app.editor.images.drag.take().is_some();
            crate::app::editor::finish_scrollbar_drag(app) || image
        });
    });
    root
}

/// The pointer in window space. The tree hands every handler on the way to the element under the
/// pointer that element's local-space point, so inside a scrolled list a handler on the root would
/// read list coordinates; the window-level handlers here compare against window rectangles.
fn in_window(
    ctx: &lgui::core::UiEventContext,
    pointer: &lgui::core::PointerData,
) -> lgui::core::PointerData {
    let mut pointer = *pointer;
    pointer.point = ctx.window_point(pointer.point);
    pointer
}
