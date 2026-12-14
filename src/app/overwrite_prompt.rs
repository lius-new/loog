//! The question whether to save over changes made to a file on disk.
//!
//! A file with unsaved edits that was changed on disk too is never written without
//! asking: saving would silently drop what the other program wrote. The question is
//! derived from the document, so it ends by itself when the file is reloaded, saved or closed.
use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::domain::document::FileId;
use crate::features::keymap::action::Action;
use lgui::core::{UiFocusHandle, UiId};
use lgui::prelude::{Element, UiRect};
use std::sync::Arc;

/// A save that waits for the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub id: FileId,
    /// Whether the save runs the extensions that change a file before it is written.
    pub participants: bool,
}

/// Whether writing the file would replace what is on disk now: it changed there after
/// the editor read it. A file deleted on disk is recreated, which replaces nothing, and a
/// provided resource has its own conflict handling.
fn would_overwrite(app: &AppState, id: FileId) -> bool {
    app.workspace.has_disk_conflict(id)
        && !app.workspace.is_missing_on_disk(id)
        && app
            .workspace
            .meta(id)
            .is_some_and(|meta| meta.local_path().is_some())
}

/// The save being asked about, while it still would overwrite something.
pub(crate) fn question(app: &AppState) -> Option<Request> {
    app.editor
        .overwrite
        .filter(|request| would_overwrite(app, request.id))
}

/// Ends a question whose file no longer conflicts. Runs after every state change.
pub(crate) fn sync(app: &mut AppState) {
    if app.editor.overwrite.is_some() && question(app).is_none() {
        app.editor.overwrite = None;
    }
}

/// Saves `id`, or asks first when that would overwrite changes made on disk. Returns
/// whether a save was queued or is waiting for the answer.
pub(crate) fn save(state: &AppContext, id: FileId, participants: bool) -> bool {
    if would_overwrite(&state.get(), id) {
        state.update(|app| app.editor.overwrite = Some(Request { id, participants }));
        return true;
    }
    write(state, id, participants)
}

fn write(state: &AppContext, id: FileId, participants: bool) -> bool {
    if participants {
        crate::app::saving::document(state, id, |_, _| {})
    } else {
        crate::app::saving::document_without_participants(state, id, |_, _| {})
    }
}

/// Closes the question and, when `overwrite`, writes the file.
fn answer(state: &AppContext, overwrite: bool) -> bool {
    let Some(request) = question(&state.get()) else {
        return false;
    };
    state.update(|app| app.editor.overwrite = None);
    if overwrite {
        write(state, request.id, request.participants);
    }
    true
}

/// Enter overwrites; Escape leaves the file as it is.
pub fn perform(state: &AppContext, editor_focus: &UiFocusHandle, action: Action) -> bool {
    let overwrite = match action {
        Action::DialogConfirm => true,
        Action::DialogCancel | Action::DialogSecondary => false,
        _ => return false,
    };
    let answered = answer(state, overwrite);
    if answered {
        editor_focus.focus();
    }
    answered
}

pub fn render(rect: UiRect, state: AppContext, id: UiId, focus: UiFocusHandle) -> Element {
    let name = question(&state.get())
        .and_then(|request| {
            state
                .get()
                .workspace
                .meta(request.id)
                .map(|m| m.name.clone())
        })
        .unwrap_or_default();
    let on_answer = state.clone();
    crate::ui::overwrite_prompt::render(
        rect,
        name,
        Arc::new(move |overwrite| {
            answer(&on_answer, overwrite);
        }),
        id,
        focus,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::SavingUi;
    use loog_editor_core::text::EditKind;
    use std::path::PathBuf;

    /// A file edited in the editor ("before mine") whose text on disk was then replaced
    /// by another program ("theirs").
    struct Changed {
        ui: SavingUi,
        root: PathBuf,
        path: PathBuf,
        id: FileId,
    }
    impl Changed {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "loog-overwrite-prompt-{}-{tag}",
                std::process::id()
            ));
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join("file.txt");
            std::fs::write(&path, "before").unwrap();
            let mut app = AppState::new();
            let id = app.workspace.open_path(path.clone(), "before".into());
            let ui = SavingUi::new(app);
            ui.state.update(|app| {
                let mut editor = app.workspace.document_editor_mut(id).unwrap();
                editor.select_to(usize::MAX, false);
                editor.replace_selection(" mine", EditKind::Other).unwrap();
                app.workspace.documents.get_mut(&id).unwrap().disk_conflict = true;
            });
            std::fs::write(&path, "theirs").unwrap();
            Self { ui, root, path, id }
        }
    }
    impl Drop for Changed {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_save_over_changes_made_on_disk_waits_and_cancelling_leaves_the_file_alone() {
        let f = Changed::new("cancel");
        assert!(crate::app::workspace_commands::save_document(
            &f.ui.state,
            f.id
        ));
        assert_eq!(
            question(&f.ui.state.get()),
            Some(Request {
                id: f.id,
                participants: true
            })
        );
        assert_eq!(f.ui.state.get().editor.saving.pending, 0);
        assert_eq!(std::fs::read_to_string(&f.path).unwrap(), "theirs");

        assert!(answer(&f.ui.state, false));
        f.ui.wait();

        assert!(question(&f.ui.state.get()).is_none());
        assert_eq!(std::fs::read_to_string(&f.path).unwrap(), "theirs");
        assert!(f.ui.state.get().workspace.is_dirty(f.id));
    }

    #[test]
    fn overwriting_writes_the_editor_text_and_ends_the_conflict() {
        let f = Changed::new("overwrite");
        assert!(crate::app::workspace_commands::save_document(
            &f.ui.state,
            f.id
        ));
        assert_eq!(std::fs::read_to_string(&f.path).unwrap(), "theirs");

        assert!(answer(&f.ui.state, true));
        f.ui.wait();

        assert!(question(&f.ui.state.get()).is_none());
        assert_eq!(std::fs::read_to_string(&f.path).unwrap(), "before mine");
        let app = f.ui.state.get();
        assert!(!app.workspace.has_disk_conflict(f.id));
        assert!(!app.workspace.is_dirty(f.id));
    }

    #[test]
    fn the_question_ends_when_the_file_no_longer_conflicts() {
        let f = Changed::new("resolved");
        assert!(crate::app::workspace_commands::save_document(
            &f.ui.state,
            f.id
        ));
        assert!(f.ui.state.get().editor.overwrite.is_some());

        f.ui.state.update(|app| {
            app.workspace
                .documents
                .get_mut(&f.id)
                .unwrap()
                .disk_conflict = false;
        });

        assert!(question(&f.ui.state.get()).is_none());
        assert!(f.ui.state.get().editor.overwrite.is_none());
        assert!(!answer(&f.ui.state, true));
        assert_eq!(std::fs::read_to_string(&f.path).unwrap(), "theirs");
    }
}
