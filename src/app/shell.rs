//! Application shell: composes legacy state and independently owned runtime.
//! Transaction boundaries remain in Workspace; feature migration follows R1.
use crate::ui::git::{
    branch_picker, clone as clone_repository, confirm as git_confirm, menu as git_menu,
    panel as git_panel, stash_switch,
};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use lgui::ApplicationHandle;
use lgui::core::{UiElement, UiEventKind, UiEventPayload, UiId};
use lgui::prelude::{
    Element, RenderCx, UiRect, VisualStyle, component, group, local_space_component,
};
use lgui::services::ServicesContextExt;
use lgui::window::{WindowFocusChanged, WindowPointerLeft};

use crate::app::key_actions::{self, KeyEnv, TerminalEnv};
use crate::app::state::{AppState, CloseContinuation, CloseRequest, MainSurface, TabDrop};
use crate::app::terminal_effects;
use crate::app::window as window_geometry;
use crate::app::workspace_session as workspace_persistence;
use crate::app::{layout_map, terminal_view as terminal};
use crate::domain::application_layout::{ApplicationLayout, Content};
use crate::features::git::GitStoreSnapshot;
use crate::infrastructure::settings_filesystem as settings_persistence;
use crate::ui::editor::view as editor_view;
use crate::ui::terminal::menu as terminal_tab_context_menu;
use crate::ui::theme;
use crate::ui::{tabs, toast};

mod arrangement;
mod compose;
mod effects;
mod root;
use self::{arrangement::*, compose::*, effects::*, root::*};

pub fn app(cx: &mut RenderCx<'_, '_>) -> Element {
    // Pure caret composition frames keep the app's layout, text and hooks cached.
    component(cx.viewport(), |cx, _| {
        super::perf::stage("shell.render_app", || render_app(cx))
    })
}

fn render_app(cx: &mut RenderCx<'_, '_>) -> Element {
    lap("start");
    let core = Core::new(cx);
    install_startup(cx, &core);
    install_services(cx, &core);
    start_programs(cx, &core);
    let scan_notifications = notifications(cx, &core);
    let focus = Focuses::new(cx);
    launch_channel(cx, &core, &focus);
    window_focus_events(cx, &core);
    pointer_leave_events(cx, &core);
    close_events(cx, &core);
    // Snapshot toggles for this frame.
    // The attention line is drawn over the bottom of the content, not out of it: the
    // panels must not move when a notification comes and goes.
    let content_area = UiRect::new(
        0.0,
        theme::TITLEBAR_H,
        core.w.max(1.0),
        (core.h - theme::STATUS_H).max(theme::TITLEBAR_H + 1.0),
    );
    sync_layout(&core, content_area);
    let s = core.state.get();
    let arr = Arrangement::compute(&core, &focus, &s, content_area);
    install_effects(cx, &core, &focus, &arr, &s, scan_notifications);
    let mut root = root_with_keys(&core, &focus, &arr);
    root = track_hovers(root, &core, &arr, &s);
    root = track_git_and_editor_hover(root, &core, &arr);
    root = track_presses(root, &core, &focus, &arr);
    root = track_drags(root, &core, &arr);
    root = compose_layers(root, cx, &core, &focus, &arr, &s);
    finish(root, &core, &focus, &arr, &s)
}
/// The tab strip across the top of a pane. A pane without one has an empty strip.
fn pane_strip_rect(pane: UiRect, drawn: bool) -> UiRect {
    let height = if drawn { theme::TABS_H } else { 0.0 };
    UiRect::new(pane.left, pane.top, pane.right, pane.top + height)
}

/// A pane's surface below its tab strip.
fn pane_body_rect(pane: UiRect, strip_drawn: bool) -> UiRect {
    let top = pane_strip_rect(pane, strip_drawn).bottom;
    UiRect::new(pane.left, top, pane.right, pane.bottom)
}

pub(super) fn window_root(rect: UiRect) -> Element {
    // Antialiased fractional pane edges leave translucent pixels between surfaces.
    // Back them with an opaque fill: software presentation copies premultiplied RGB
    // without alpha, which would otherwise turn those pixels into dark seams.
    // Keep the fill on a separate node so hovering the event root does not
    // damage the entire background.
    group(rect)
        .paint_bounds(UiRect::default())
        .child(lgui::prelude::panel(
            rect,
            VisualStyle::filled(theme::c().bg),
        ))
}

fn lap(name: &'static str) {
    #[cfg(debug_assertions)]
    super::bench::lap(name);
    #[cfg(not(debug_assertions))]
    let _ = name;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::context::AppContext;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{PhysicalRect, UiScale};
    use lgui::prelude::panel;
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;
    use std::sync::Arc;

    #[test]
    fn a_pane_without_a_tab_strip_gives_its_whole_height_to_the_surface() {
        let pane = UiRect::new(0.0, 40.0, 600.0, 400.0);
        let with = (pane_strip_rect(pane, true), pane_body_rect(pane, true));
        assert_eq!(with.0.height(), theme::TABS_H);
        assert_eq!(with.1.top, pane.top + theme::TABS_H);
        let without = (pane_strip_rect(pane, false), pane_body_rect(pane, false));
        assert_eq!(without.0.height(), 0.0, "no strip");
        assert_eq!(without.1, pane, "the surface starts at the pane's top edge");
    }

    #[test]
    fn fractional_history_boundary_stays_opaque() {
        let viewport = UiRect::new(0.0, 0.0, 160.0, 128.0);
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        for factor in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let scale = UiScale::new(factor);
            for fraction in [0.0, 0.25, 0.5, 0.75] {
                let top = (40.0 + fraction) / factor;
                for expanded in [false, true] {
                    let view: AppView = Arc::new(move |cx| {
                        let state = AppContext::detached(cx.state_with(|| {
                            let mut app = AppState::new();
                            app.git.ui.panel_open = expanded;
                            app
                        }));
                        let store = cx.state_with(GitStoreSnapshot::default);
                        let editor = UiRect::new(0.0, 0.0, viewport.right, top);
                        let history = UiRect::new(0.0, top, viewport.right, viewport.bottom);
                        window_root(viewport)
                            .child(panel(editor, VisualStyle::filled(theme::c().bg)))
                            .child(crate::ui::git::workbench::render(
                                history,
                                crate::app::git_view::binding(&state, &store),
                                store.into(),
                                cx.focus_handle(UiId::new("seam-test-editor")),
                            ))
                    });
                    let mut session = UiSession::new();
                    session.render_view(&view, viewport, scale);
                    let physical = scale.physical_rect(viewport);
                    let boundary = PhysicalRect::new(0, 38, physical.right, 44);
                    let mut surface = crate::ui::test_support::TestSurface::new(1024 * 1024);
                    // Check a full frame and a repaint of just the shared edge.
                    for full_redraw in [true, false] {
                        let dirty = [boundary];
                        let frame = FrameInfo::new(
                            physical,
                            &dirty,
                            scale,
                            FrameReason::SceneChange,
                            full_redraw,
                        );
                        lgui::assets::backend::with_render_resources(
                            &context,
                            lgui::RenderResources::new(),
                            || {
                                surface.draw(
                                    &session.tree().scene().project_to_physical(scale),
                                    &frame,
                                )
                            },
                        )
                        .unwrap();
                        let x = physical.width() as usize / 2;
                        for y in 38..44 {
                            let offset = (y * physical.width() as usize + x) * 4;
                            let pixel = &surface.pixels()[offset..offset + 4];
                            assert_eq!(
                                pixel[3], 255,
                                "transparent seam: scale={factor}, fraction={fraction}, expanded={expanded}, full={full_redraw}, y={y}, BGRA={pixel:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
