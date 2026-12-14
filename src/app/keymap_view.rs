//! Keymap view composition; UI does not discover configuration paths.
use crate::app::context::AppContext;
use crate::app::state::MainSurface;
use crate::domain::identity::PaneId;
use crate::features::keymap::bindings;
use crate::features::keymap::edit;
use crate::features::keymap::keymap_file;
use crate::features::keymap::keystroke::Keystroke;
use crate::features::keymap::recorder::Recorder;
use crate::infrastructure::keymap_filesystem;
use crate::ui::components::state_access::StateAccess;
use crate::ui::keymap_binding::{Binding, Command, Editing, Frame};
use lgui::core::{UiFocusHandle, UiId};
use lgui::prelude::{Element, UiRect};
use std::time::Instant;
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
    match command {
        Command::OpenUserFile => {
            crate::app::key_actions::open_user_keymap(state);
        }
        Command::Unbind(row) => write_user_keymap(state, |text| edit::unbind(text, &row)),
        Command::Reset(row) => write_user_keymap(state, |text| {
            // The user's bindings may be in the row's context, and the built-in
            // ones they switched off in the contexts those are bound in.
            let defaults = keymap_file::defaults();
            let mut contexts = vec![row.context.clone()];
            for binding in defaults.iter().filter(|b| b.action == row.action) {
                let context = binding.context_label();
                if !contexts.contains(&context) {
                    contexts.push(context);
                }
            }
            contexts.iter().try_fold(text.to_owned(), |text, context| {
                edit::reset(&text, row.action, context, defaults)
            })
        }),
        command => state.update(|app| apply(app, pane, command)),
    }
}
fn apply(app: &mut crate::app::state::AppState, pane: PaneId, command: Command) {
    match command {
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
        Command::ToggleRecording => {
            let ui = &mut app.keymap_ui;
            ui.recording = !ui.recording;
            ui.recorder.clear();
            ui.editing = None;
            // The text field gives up the keyboard so nothing else reads the keys.
            ui.search.focused = false;
        }
        Command::Edit(row) => {
            let ui = &mut app.keymap_ui;
            ui.recording = false;
            ui.recorder.clear();
            ui.search.focused = false;
            ui.editing = Some(Editing {
                row,
                recorder: Recorder::default(),
            });
        }
        Command::OpenUserFile | Command::Unbind(_) | Command::Reset(_) => {}
    }
}
/// Change `keymap.json` and load the result at once; the file watcher would
/// pick the change up too, but later.
fn write_user_keymap(state: &AppContext, change: impl FnOnce(&str) -> Result<String, String>) {
    match keymap_filesystem::edit_user(change) {
        Ok(()) => crate::app::key_actions::reload_user_keymap(state),
        Err(error) => state.update(move |app| {
            app.show_error(format!("Could not change keymap.json: {error}"));
        }),
    }
}
/// Takes a keystroke for the Keymap page while it records one: for the search
/// box, or for the row being edited. Returns whether it was taken, so that the
/// keymap does not also run it.
pub fn record_key(state: &AppContext, key: &Keystroke) -> bool {
    let mut taken = false;
    let mut finished = None;
    state.try_update(|app| {
        if app.main_surface() != MainSurface::Keymap {
            return false;
        }
        let plain = key.modifiers.is_empty();
        let escape = plain && key.key == "escape";
        let enter = plain && key.key == "enter";
        let ui = &mut app.keymap_ui;
        if let Some(editing) = ui.editing.as_mut() {
            taken = true;
            if escape {
                ui.editing = None;
            } else if enter {
                finished = ui.editing.take().filter(|e| !e.recorder.is_empty());
            } else {
                editing.recorder.push(key.clone(), Instant::now());
            }
            return true;
        }
        if ui.recording {
            taken = true;
            if escape {
                ui.recording = false;
                ui.recorder.clear();
            } else {
                ui.recorder.push(key.clone(), Instant::now());
            }
            return true;
        }
        false
    });
    if let Some(editing) = finished {
        write_user_keymap(state, |text| {
            edit::rebind(text, &editing.row, editing.recorder.keys())
        });
    }
    taken
}
pub fn render(
    pane: PaneId,
    rect: UiRect,
    state: AppContext,
    surface_id: UiId,
    id: UiId,
    focus: UiFocusHandle,
) -> Element {
    crate::ui::keymap_page::render(rect, binding(&state, pane), surface_id, id, focus)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::AppState;

    fn key(text: &str) -> Keystroke {
        Keystroke::parse(text).unwrap()
    }

    fn keymap_page() -> AppContext {
        let state = crate::app::test_support::live(AppState::new());
        state.update(|app| {
            app.workspace.open_keymap();
        });
        state
    }

    #[test]
    fn keystrokes_run_normally_until_something_records_them() {
        let state = keymap_page();
        assert!(!record_key(&state, &key("secondary-d")));
        assert!(state.get().keymap_ui.recorder.is_empty());
    }

    #[test]
    fn a_recording_search_box_takes_every_keystroke_and_escape_ends_it() {
        let state = keymap_page();
        run(&state, Command::ToggleRecording);
        assert!(record_key(&state, &key("secondary-shift-d")));
        assert!(record_key(&state, &key("f5")));
        assert_eq!(state.get().keymap_ui.recorder.keys().len(), 2);
        assert!(record_key(&state, &key("escape")));
        let app = state.get();
        assert!(!app.keymap_ui.recording && app.keymap_ui.recorder.is_empty());
        assert!(!record_key(&state, &key("secondary-d")));
    }

    #[test]
    fn editing_a_row_takes_keystrokes_and_escape_cancels_without_writing() {
        let state = keymap_page();
        let row = edit::Row {
            action: crate::features::keymap::action::Action::SelectAll,
            context: "Editor".to_owned(),
            keys: Vec::new(),
            source: crate::features::keymap::bindings::BindingSource::Default,
        };
        run(&state, Command::Edit(row));
        assert!(record_key(&state, &key("secondary-alt-a")));
        assert!(state.get().keymap_ui.editing.is_some());
        assert!(record_key(&state, &key("escape")));
        assert!(state.get().keymap_ui.editing.is_none());
    }

    #[test]
    fn other_pages_are_left_alone() {
        let state = crate::app::test_support::live(AppState::new());
        state.update(|app| {
            app.keymap_ui.recording = true;
        });
        assert!(!record_key(&state, &key("secondary-d")));
    }
}
