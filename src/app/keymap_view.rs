//! Keymap view composition; UI does not discover configuration paths.
use crate::app::context::AppContext;
use crate::domain::identity::PaneId;
use crate::features::keymap::bindings;
use crate::ui::components::state_access::StateAccess;
use crate::ui::keymap_binding::{Binding, Command, Frame};
use lgui::core::{UiFocusHandle, UiId};
use lgui::prelude::{Element, UiRect};
pub fn binding(state: &AppContext, pane: PaneId) -> Binding {
    let reader = state.clone();
    let writer = state.clone();
    Binding::new(
        StateAccess::project(
            state.model(),
            |app| &app.keymap_ui,
            |app| &mut app.keymap_ui,
        ),
        move || {
            let app = reader.get();
            Frame {
                keymap: bindings::current(),
                scroll: app.workspace.scroll(pane),
                location: crate::infrastructure::keymap_filesystem::user_path()
                    .map(|path| {
                        format!(
                            "Customize bindings in {}; saved changes apply immediately.",
                            path.display()
                        )
                    })
                    .unwrap_or_else(|| {
                        "Customize bindings in keymap.json; saved changes apply immediately."
                            .to_owned()
                    }),
            }
        },
        move |command| run_in(&writer, pane, command),
    )
}
pub fn run(state: &AppContext, command: Command) {
    let pane = state.get().workspace.active_pane();
    run_in(state, pane, command);
}
/// A page's scroll belongs to the pane that shows it, not to the focused pane.
fn run_in(state: &AppContext, pane: PaneId, command: Command) {
    if matches!(command, Command::OpenUserFile) {
        crate::app::key_actions::open_user_keymap(state);
        return;
    }
    state.update(|app| match command {
        Command::Scroll { delta, max } => {
            let (x, y) = app.workspace.scroll(pane);
            app.workspace
                .set_scroll(pane, x, (y - delta).clamp(0.0, max));
        }
        Command::ScrollTo { offset } => {
            let (x, _) = app.workspace.scroll(pane);
            app.workspace.set_scroll(pane, x, offset.max(0.0));
        }
        Command::ClearSearch => app.keymap_ui.search.clear(),
        Command::OpenUserFile => {}
    });
}
pub fn render(
    pane: PaneId,
    rect: UiRect,
    state: AppContext,
    id: UiId,
    focus: UiFocusHandle,
) -> Element {
    crate::ui::keymap_page::render(rect, binding(&state, pane), id, focus)
}
