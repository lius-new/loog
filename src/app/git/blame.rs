//! Inline blame: reads the blame of the file being edited off the UI thread.

use super::*;
use crate::features::git::blame::BlameKey;

/// Reads the blame of `relative`, a file of the repository at `root`, unless
/// `key` is already read or being read. Safe to ask on every redraw: the first
/// ask starts the read, later ones find it claimed and change nothing, and the
/// result redraws the editor.
pub fn request_blame(state: &AppContext, key: BlameKey, root: PathBuf, relative: PathBuf) {
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        return;
    };
    let worker_state = state.clone();
    // Asking happens while the editor is being drawn, which must not write state: the
    // claim is made right after the draw.
    application.post(move || {
        if !worker_state.try_update(|app| app.git.model.begin_blame(&key)) {
            return;
        }
        let Some(application) = worker_state
            .services()
            .and_then(|runtime| runtime.application())
        else {
            return;
        };
        let spawned = thread::Builder::new()
            .name("loog-git-blame".into())
            .spawn({
                let worker_state = worker_state.clone();
                let key = key.clone();
                move || {
                    // A file Git cannot blame (untracked, or not in a repository yet) is
                    // stored as no lines so that it is not asked again.
                    let lines = crate::infrastructure::git::service()
                        .and_then(|service| service.backend().blame(&root, &relative))
                        .unwrap_or_default();
                    application.post(move || {
                        worker_state.update(move |app| app.git.model.finish_blame(key, lines));
                    });
                }
            })
            .is_ok();
        if !spawned {
            worker_state.update(move |app| app.git.model.finish_blame(key, Vec::new()));
        }
    });
}
