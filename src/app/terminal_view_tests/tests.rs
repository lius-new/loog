use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::app::terminal_binding::TerminalTabs;
use crate::app::terminal_runtime::TerminalDisplay;
use crate::app::terminal_view::{Seat, TabsHost, render, render_terminal_tabs, session_rects};
use crate::features::terminal::{ShellKind, TerminalRun};
use crate::ui::terminal::keys::key_bytes;
use crate::ui::terminal::view::*;
use crate::ui::{fonts, theme};
use lgui::ApplicationHandle;
use lgui::core::{EventPolicy, Point, PointerButton, UiElement, UiId};
use lgui::core::{KeyState, KeyboardEvent, LogicalKey, NamedKey};
use lgui::prelude::{Element, UiRect, VisualStyle, group};
use std::sync::Arc;
mod cursor_and_more;
mod keys;
mod panes;
mod rendering;
mod search;
mod shell_menu;
mod tab_menu;
mod tab_strip;

/// The center of the control with this accessible name, so tests follow the
/// header's layout instead of hard-coding where a button sits.
fn named_point(session: &lgui::session::UiSession, name: &str) -> Point {
    let node = session
        .tree()
        .nodes()
        .iter()
        .find(|n| n.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
        .unwrap_or_else(|| panic!("missing control {name}"));
    Point::new(
        (node.layout_rect.left + node.layout_rect.right) * 0.5,
        (node.layout_rect.top + node.layout_rect.bottom) * 0.5,
    )
}

/// Renders the whole terminal for tab-strip tests and hands back the handles.
fn strip_harness(
    width: f32,
    sessions: usize,
) -> (
    lgui::session::UiSession,
    lgui::application::AppView,
    AppContext,
    crate::app::terminal_binding::TerminalStore,
    UiRect,
) {
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Mutex;
    let viewport = UiRect::new(0.0, 0.0, width, 200.0);
    let application = Arc::new(ApplicationHandle::new(|task| task(), || {}));
    let exposed = Arc::new(Mutex::new(None));
    let output = exposed.clone();
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.terminal.ui.terminal_focused = true;
            app
        }));
        let tabs = crate::app::terminal_binding::test_store(cx, Some(state.clone()), || {
            let mut tabs = TerminalTabs::new();
            for _ in 1..sessions {
                tabs.add(ShellKind::Bash);
            }
            tabs
        });
        *output.lock().unwrap() = Some((state.clone(), tabs.clone()));
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id.clone());
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id);
        let controller = tabs.get().active().unwrap().controller.clone();
        group(viewport)
            .child(render(
                viewport,
                state.clone(),
                Seat {
                    editor_focus: editor_focus.clone(),
                    terminal_focus: focus.clone(),
                    terminal_id: id,
                    terminal_tabs: tabs.clone(),
                    application: application.clone(),
                    cursor_blink_visible: true,
                },
                controller,
                viewport.height(),
            ))
            .child(crate::app::terminal_view::menu(
                viewport,
                state,
                tabs,
                application.clone(),
                focus,
                editor_focus,
            ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs) = exposed.lock().unwrap().clone().unwrap();
    (session, view, state, tabs, viewport)
}

fn tab_rects(session: &lgui::session::UiSession, ids: &[u64]) -> Vec<UiRect> {
    ids.iter()
        .map(|id| {
            session
                .tree()
                .node(&UiId::owned(format!("terminal-tab-select-{id}")))
                .unwrap_or_else(|| panic!("no tab {id}"))
                .hit_rect
        })
        .collect()
}

/// The center of the control with this accessible name, if there is one.
fn named_try(session: &lgui::session::UiSession, name: &str) -> Option<Point> {
    session
        .tree()
        .nodes()
        .iter()
        .find(|n| n.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
        .map(|n| {
            Point::new(
                (n.layout_rect.left + n.layout_rect.right) * 0.5,
                (n.layout_rect.top + n.layout_rect.bottom) * 0.5,
            )
        })
}

fn key(key: LogicalKey, modifiers: lgui::core::KeyModifiers) -> KeyboardEvent {
    KeyboardEvent {
        state: KeyState::Down,
        key,
        modifiers,
        ..Default::default()
    }
}
