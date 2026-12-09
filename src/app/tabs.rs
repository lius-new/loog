//! Tab commands and cross-pane transactions; UI retains geometry and painting.
use crate::app::context::AppContext;
use crate::app::state::{AppState, TabContextMenuState, TabDragState, TabDrop};
use crate::domain::identity::{PaneId, ViewId};
#[cfg(test)]
use crate::domain::pane_layout::Direction;
use crate::ui::chrome::tabs_binding::{Binding, Command, EditorFrame, Frame, Pending, Snapshot};
use crate::ui::tab_layout;
use crate::ui::tab_layout::TabLayoutResult;
use crate::ui::tabs::*;
#[cfg(test)]
use crate::ui::theme;
use lgui::core::{Point, Signal, UiEventKind, UiEventPayload, UiFocusHandle};
use lgui::prelude::{Element, UiRect};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
/// The load the tab strip shows as a tab of its own. A quick preview load that
/// takes over the pane's preview tab shows nothing: its tab would appear for a
/// frame and vanish when the preview is replaced. A slow one still shows.
pub(crate) fn visible_pending(app: &AppState) -> Option<Pending> {
    let p = app.editor.pending_file.as_ref()?;
    if !p.indicator
        && app
            .workspace
            .core
            .replaces_clean_preview(p.pane, p.mode)
    {
        return None;
    }
    Some(Pending {
        pane: p.pane,
        path: p.path.clone(),
        indicator: p.indicator,
        generation: p.generation,
    })
}
pub fn frame(app: &AppState) -> Frame<'_> {
    Frame {
        workspace: &app.workspace.core,
        editor: EditorFrame {
            tabs: &app.editor.tabs,
            pending_file: visible_pending(app),
        },
    }
}
pub fn binding(state: &AppContext) -> Binding {
    let reader = state.clone();
    let writer = state.clone();
    Binding::new(
        move || {
            let app = reader.get();
            let pending = visible_pending(&app);
            Snapshot {
                core: app.workspace.core,
                tabs: app.editor.tabs,
                pending,
            }
        },
        move |command| run(&writer, command),
    )
}
pub fn run(state: &AppContext, command: Command) {
    if let Command::Close(pane, id) = command {
        crate::app::workspace_commands::request_close_tab(state, pane, id);
        return;
    }
    state.update(|app| match command {
        Command::Wheel(pane, step, max) => {
            let next = (tab_scroll_x(app, pane) - step).clamp(0.0, max);
            set_tab_scroll_x(app, pane, next);
        }
        Command::Press(pane, id, index, point, grab) => {
            if !app
                .workspace
                .pane(pane)
                .is_some_and(|pane| pane.items().contains(&id))
            {
                return;
            }
            crate::app::file_loading::cancel(app);
            let clicks = app.editor.tab_click_count(id, point.x, point.y);
            app.workspace.activate(pane, id);
            // The shared surface can retain native focus across this switch,
            // so its new view will not receive another focus event.
            app.editor.focused = true;
            app.editor.tabs.tab_context_menu = None;
            if clicks > 1 {
                app.workspace.promote_preview(pane, id);
                app.editor.tabs.tab_drag = None;
            } else {
                app.editor.tabs.tab_drag = Some(TabDragState::new(pane, id, index, point, grab));
            }
        }
        Command::Menu(pane, id, position) => {
            if !app
                .workspace
                .pane(pane)
                .is_some_and(|pane| pane.items().contains(&id))
            {
                return;
            }
            app.editor.tabs.tab_drag = None;
            app.editor.menu = None;
            app.explorer.ui.menu = None;
            app.explorer.ui.menu_target = None;
            app.explorer.ui.menu_hover = None;
            app.editor.tabs.tab_context_menu = Some(TabContextMenuState {
                position,
                pane,
                target: id,
                hovered: None,
            });
        }
        Command::CancelPending(generation) => {
            if app
                .editor
                .pending_file
                .as_ref()
                .is_some_and(|p| p.generation == generation)
            {
                crate::app::file_loading::cancel(app);
            }
        }
        Command::StripPress(pane, point) => {
            if app.workspace.pane(pane).is_none()
                || app.editor.strip_click_count(pane, point.x, point.y) < 2
            {
                return;
            }
            // A double click on empty strip space opens an untitled buffer in
            // that pane, like the same gesture in other editors.
            crate::app::file_loading::cancel(app);
            app.workspace.activate_pane(pane);
            app.workspace.open_untitled();
            app.editor.focused = true;
            app.editor.tabs.tab_context_menu = None;
            app.editor.tabs.tab_drag = None;
        }
        Command::Close(..) => {}
    });
}

fn pane_items(app: &AppState, pane: PaneId) -> &[ViewId] {
    app.workspace
        .pane(pane)
        .map(|pane| pane.items())
        .unwrap_or(&[])
}

fn pane_active(app: &AppState, pane: PaneId) -> Option<ViewId> {
    crate::ui::tabs::pane_active(&frame(app), pane)
}

fn natural_tab_widths(app: &AppState, pane: PaneId) -> Vec<f32> {
    crate::ui::tabs::natural_tab_widths(&frame(app), pane)
}

fn tab_layout(rect: UiRect, app: &AppState, pane: PaneId, reveal_active: bool) -> TabLayoutResult {
    crate::ui::tabs::tab_layout(rect, &frame(app), pane, reveal_active)
}

pub fn tab_scroll_x(app: &AppState, pane: PaneId) -> f32 {
    crate::ui::tabs::tab_scroll_x(&frame(app), pane)
}

pub fn active_visible_scroll(rect: UiRect, app: &AppState, pane: PaneId) -> f32 {
    crate::ui::tabs::active_visible_scroll(rect, &frame(app), pane)
}

/// Where a file dragged from the Explorer would open: a tab strip inserts it,
/// a pane surface opens it there or splits that pane near an edge.
pub fn file_drop_target(
    app: &AppState,
    regions: &[PaneRegion],
    pointer_x: f32,
    pointer_y: f32,
) -> Option<TabDrop> {
    crate::ui::tabs::file_drop_target(&frame(app), regions, pointer_x, pointer_y)
}

pub fn render_tooltip(
    viewport: UiRect,
    strips: &[(PaneId, UiRect)],
    app: &AppState,
    allowed: bool,
) -> Element {
    crate::ui::tabs::render_tooltip(viewport, strips, &frame(app), allowed)
}

pub(crate) fn render_dragged_tab(app: &AppState, pointer_x: Signal<f32>) -> Option<Element> {
    crate::ui::tabs::render_dragged_tab(&frame(app), pointer_x)
}
fn set_tab_scroll_x(app: &mut AppState, pane: PaneId, value: f32) -> bool {
    if (tab_scroll_x(app, pane) - value).abs() <= f32::EPSILON {
        return false;
    }
    app.editor.tabs.tab_scroll.insert(pane, value);
    true
}

pub(crate) fn track_pointer(
    root: Element,
    state: &AppContext,
    regions: &[PaneRegion],
    motion: Signal<f32>,
) -> Element {
    let regions: Arc<[PaneRegion]> = regions.into();
    let hover_regions = regions.clone();
    let hover = state.model();
    let drag = state.model();
    let release = state.clone();
    // The pointer route owns its measured widths. Scrolling only changes the
    // offset, and a new route is installed when the application rebuilds.
    let layouts = Mutex::new(DragLayouts::new());
    // Transient tab input does not need document service or extension sync.
    // The release still uses the full application transaction.
    root.on_event_capture(UiEventKind::PointerMove, move |_, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            hover.try_update(|app| {
                update_hover(app, &hover_regions, pointer.point.x, pointer.point.y)
            });
        }
    })
    .on_event_capture(UiEventKind::PointerDrag, move |_, payload| {
        if let UiEventPayload::PointerDrag { pointer } = payload {
            drag.try_update(|app| {
                update_drag(
                    app,
                    &regions,
                    &mut layouts.lock().expect("tab drag layout cache"),
                    pointer.point,
                    Some(&motion),
                )
            });
        }
    })
    .on_event_capture(UiEventKind::PointerUp, move |_, _| {
        release.try_update(finish_pointer_interaction);
    })
}

fn update_hover(
    app: &mut AppState,
    regions: &[PaneRegion],
    pointer_x: f32,
    pointer_y: f32,
) -> bool {
    if app
        .editor
        .tabs
        .tab_drag
        .as_ref()
        .is_some_and(|drag| drag.active)
    {
        return false;
    }

    let hovered = regions
        .iter()
        .find(|region| point_inside(region.strip, pointer_x, pointer_y))
        .and_then(|region| {
            let (pane, rect) = (region.pane, region.strip);
            let layout = tab_layout(rect, app, pane, false);
            if pointer_x > rect.left + layout.viewport_width {
                return None;
            }
            let content_x = pointer_x - rect.left + layout.scroll_x;
            layout
                .items
                .iter()
                .find(|item| content_x >= item.left && content_x <= item.right)
                .and_then(|item| pane_items(app, pane).get(item.index).copied())
                .map(|id| (pane, id))
        });
    if app.editor.tabs.tab_hovered != hovered {
        app.editor.tabs.tab_hovered = hovered;
        return true;
    }
    false
}

type DragLayouts = HashMap<PaneId, TabLayoutResult>;

/// Pointer-only updates move the composited tab through its signal. The app
/// model changes at activation, on a new drop target, or when the strip scrolls.
fn update_drag(
    app: &mut AppState,
    regions: &[PaneRegion],
    layouts: &mut DragLayouts,
    pointer: Point,
    motion: Option<&Signal<f32>>,
) -> bool {
    let Some(mut drag) = app.editor.tabs.tab_drag.take() else {
        return false;
    };
    let mut changed = false;
    if !drag.active
        && (pointer.x - drag.origin.x).hypot(pointer.y - drag.origin.y) >= DRAG_THRESHOLD
        && let Some(region) = regions.iter().find(|region| region.pane == drag.pane)
    {
        layouts.clear();
        let layout = layouts
            .entry(drag.pane)
            .or_insert_with(|| tab_layout(region.strip, app, drag.pane, false));
        if let Some(item) = layout.items.get(drag.source_index) {
            drag.preview_width = item.width.min(layout.viewport_width);
            drag.active = true;
            app.editor.tabs.tab_hovered = None;
            changed = true;
        }
    }
    if drag.active {
        let drop = drag_drop_target(app, regions, layouts, &mut drag, pointer, &mut changed);
        if drag.drop != drop {
            drag.drop = drop;
            changed = true;
        }
        if drag.floating
            && let Some(motion) = motion
        {
            motion.set(pointer.x);
        }
    }
    app.editor.tabs.tab_drag = Some(drag);
    changed
}

/// Resolve where an active tab drag would land, auto-scrolling the strip
/// under the pointer near its edges.
fn drag_drop_target(
    app: &mut AppState,
    regions: &[PaneRegion],
    layouts: &mut DragLayouts,
    drag: &mut TabDragState,
    pointer: Point,
    changed: &mut bool,
) -> Option<TabDrop> {
    let (pointer_x, pointer_y) = (pointer.x, pointer.y);
    let hit_strip = regions.iter().find(|region| region.strip.contains(pointer));
    let floating = hit_strip.is_some_and(|region| region.pane == drag.pane);
    if drag.floating != floating {
        drag.floating = floating;
        *changed = true;
    }

    // The existing drop tolerance still applies just outside the source
    // strip. Only the feedback switches at the strip's actual boundary.
    let target_strip = hit_strip.or_else(|| {
        regions.iter().find(|region| {
            region.pane == drag.pane
                && UiRect::new(
                    region.strip.left,
                    region.strip.top - DRAG_REORDER_SLACK,
                    region.strip.right,
                    region.strip.bottom + DRAG_REORDER_SLACK,
                )
                .contains(pointer)
        })
    });
    if let Some(region) = target_strip {
        let (pane, rect) = (region.pane, region.strip);
        let layout = layouts
            .entry(pane)
            .or_insert_with(|| tab_layout(rect, app, pane, false));
        let viewport_right = rect.left + layout.viewport_width;
        let scroll = tab_scroll_x(app, pane).clamp(0.0, layout.max_scroll_x);
        let next = if pointer_x <= rect.left + DRAG_EDGE_W {
            (scroll - DRAG_SCROLL_STEP).max(0.0)
        } else if pointer_x >= viewport_right - DRAG_EDGE_W {
            (scroll + DRAG_SCROLL_STEP).min(layout.max_scroll_x)
        } else {
            scroll
        };
        if set_tab_scroll_x(app, pane, next) {
            *changed = true;
        }
        let content_x = pointer_x - rect.left + next;
        if pane == drag.pane {
            let tabs = pane_items(app, pane);
            let count = tabs.len().min(layout.items.len());
            if tabs.get(drag.source_index) != Some(&drag.source) {
                drag.source_index = tabs.iter().position(|id| *id == drag.source)?;
            }
            let slot_at =
                |x| tab_layout::reorder_slot(&layout.items[..count], drag.source_index, x);
            let target = if drag.floating {
                let center_x = content_x + (0.5 - drag.grab.x) * drag.preview_width;
                crate::ui::components::tab_motion::reorder_slot(
                    drag.target_index,
                    center_x,
                    slot_at,
                )
            } else {
                slot_at(content_x)
            };
            if let Some(target_index) = target.filter(|index| *index != drag.target_index) {
                drag.target_index = target_index;
                *changed = true;
            }
            return None;
        }
        return Some(TabDrop::Insert {
            pane,
            index: insertion_index(layout, content_x),
        });
    }
    regions
        .iter()
        .find(|region| point_inside(region.body, pointer_x, pointer_y))
        .map(|region| TabDrop::Pane {
            pane: region.pane,
            split: drop_zone(region.body, pointer_x, pointer_y),
        })
}

/// Advance a pressed Explorer file into a drag once the pointer has moved
/// far enough, tracking its drop target.
pub fn update_file_drag(
    app: &mut AppState,
    regions: &[PaneRegion],
    pointer_x: f32,
    pointer_y: f32,
) -> bool {
    if let Some(press) = app.explorer.ui.pressed_resource.as_mut() {
        let dragged = press.dragged
            || (pointer_x - press.point.0).hypot(pointer_y - press.point.1) >= DRAG_THRESHOLD;
        let changed = dragged != press.dragged;
        press.dragged = dragged;
        return changed;
    }
    let Some(drag) = app.editor.tabs.file_drag.as_ref() else {
        return false;
    };
    let moved = (pointer_x - drag.origin.0).hypot(pointer_y - drag.origin.1);
    let active = drag.active || moved >= DRAG_THRESHOLD;
    let drop = if active {
        file_drop_target(app, regions, pointer_x, pointer_y)
    } else {
        None
    };
    let drag = app.editor.tabs.file_drag.as_mut().expect("checked above");
    let changed = drag.active != active
        || drag.drop != drop
        || (active && drag.point != (pointer_x, pointer_y));
    drag.active = active;
    drag.drop = drop;
    drag.point = (pointer_x, pointer_y);
    changed
}

/// Commit a completed tab drag and release all tab pointer state. Holding
/// Ctrl (Alt on macOS) copies a file into the target pane instead of moving.
pub fn finish_pointer_interaction(app: &mut AppState) -> bool {
    let Some(drag) = app.editor.tabs.tab_drag.take() else {
        return false;
    };
    if !drag.active {
        return true;
    }
    let copy = if cfg!(target_os = "macos") {
        app.editor.modifiers.alt()
    } else {
        app.editor.modifiers.ctrl()
    };
    let (from, id) = (drag.pane, drag.source);
    let workspace = &mut app.workspace;
    match drag.drop {
        None => {
            workspace.move_tab(from, id, drag.target_index);
        }
        Some(TabDrop::Insert { pane, index }) => {
            if copy {
                workspace.copy_item(from, id, pane, index);
            } else {
                workspace.move_item(from, id, pane, index);
            }
        }
        Some(TabDrop::Pane { pane, split: None }) => {
            if pane != from {
                if copy {
                    workspace.copy_item(from, id, pane, usize::MAX);
                } else {
                    workspace.move_item(from, id, pane, usize::MAX);
                }
            }
        }
        Some(TabDrop::Pane {
            pane,
            split: Some(direction),
        }) => {
            workspace.split_with_item(from, id, pane, direction, copy);
        }
    }
    true
}

/// Cancel transient pointer state without applying a pending reorder.
pub fn cancel_pointer_interaction(app: &mut AppState) -> bool {
    let changed = app.editor.tabs.tab_drag.is_some()
        || app.editor.tabs.file_drag.is_some()
        || app.editor.tabs.tab_hovered.is_some();
    app.editor.tabs.tab_drag = None;
    app.editor.tabs.file_drag = None;
    app.editor.tabs.tab_hovered = None;
    changed
}
pub fn render(
    pane: PaneId,
    rect: UiRect,
    state: AppContext,
    editor_focus: UiFocusHandle,
) -> Element {
    crate::ui::tabs::render(pane, rect, binding(&state), editor_focus)
}
#[cfg(test)]
mod tests;
