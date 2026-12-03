//! Applying deep links: what a `loog://` URL, a command-line argument or a forwarded
//! launch asked for. Parsing lives in `features::deeplink`; this is the one place
//! that turns a request into a change of the window. See
//! `docs/architecture/deeplinks.md`.

use super::{context::AppContext, state::AppState};
use crate::features::deeplink::{Batch, OpenTarget, Origin, Place, Request, Resource, View};
use lgui::prelude::UiRect;
use std::path::{Path, PathBuf};

/// The most requests applied from one launch.
const MAX_REQUESTS: usize = 16;

#[derive(Clone, Default)]
pub struct State {
    /// What the first launch asked for that needs the window to be ready.
    pending: Batch,
    /// Where to put the caret when this file has finished opening.
    locate: Option<(PathBuf, Place)>,
    /// Scroll the caret into view when the editor next knows its size.
    reveal: bool,
}

/// Start of the process: plain paths open as launch paths always have, with the
/// previous session restored; everything else waits until the window is ready
/// (see [`apply_pending`]).
pub(crate) fn start(app: &mut AppState, batch: Batch) {
    let mut plain = Vec::new();
    let mut rest = Batch {
        origin: batch.origin,
        requests: Vec::new(),
        errors: batch.errors,
    };
    for request in batch.requests {
        match request {
            Request::Open(OpenTarget {
                resource: Resource::Native(path),
                place: None,
                view: None,
                target: None,
            }) => plain.push(path),
            other => rest.requests.push(other),
        }
    }
    crate::app::explorer::open_launch_paths(app, plain, None);
    app.editor.deeplinks.pending = rest;
}

/// Apply what the first launch left for the ready window.
pub(crate) fn apply_pending(state: &AppContext) {
    let mut batch = Batch::default();
    state.update(|app| batch = std::mem::take(&mut app.editor.deeplinks.pending));
    if !batch.is_empty() {
        apply(state, batch);
    }
}

/// Apply a launch, on the UI thread.
pub(crate) fn apply(state: &AppContext, batch: Batch) {
    let origin = batch.origin.unwrap_or(Origin::Cli);
    if let Some(error) = batch.errors.into_iter().next() {
        state.update(|app| app.show_error(error));
    }
    let mut requests = batch.requests;
    if requests.len() > MAX_REQUESTS {
        requests.truncate(MAX_REQUESTS);
        state.update(|app| app.show_toast("Too many links at once; the rest were ignored"));
    }
    for request in requests {
        apply_request(state, origin, request);
    }
}

fn apply_request(state: &AppContext, origin: Origin, request: Request) {
    let _ = origin;
    match request {
        Request::Open(target) => open(state, target),
        Request::Folder(path) => state.update(|app| {
            crate::app::explorer::open_launch_paths(app, vec![path], None);
        }),
        other => {
            let _ = other;
            state.update(|app| app.show_error("This kind of link is not supported yet"));
        }
    }
}

fn open(state: &AppContext, target: OpenTarget) {
    let Resource::Native(path) = &target.resource else {
        state.update(|app| app.show_error("Resource links are not supported yet"));
        return;
    };
    let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
    let Ok(metadata) = std::fs::metadata(&path) else {
        state.update(|app| app.show_error("The linked file does not exist"));
        return;
    };
    let loader = state.services().and_then(|runtime| runtime.file_loader());
    if metadata.is_dir() {
        state.update(|app| {
            crate::app::explorer::open_launch_paths(app, vec![path], loader.as_ref())
        });
        return;
    }
    let want = target.view;
    let mut opened = false;
    state.update(|app| {
        app.editor.deeplinks.locate = target.place.map(|place| (path.clone(), place));
        let existing = app
            .workspace
            .file_id_for_path(&path)
            .filter(|id| app.workspace.open_error(*id).is_none());
        if let Some(id) = existing {
            app.workspace.activate_document(id);
            opened = true;
            if want.is_none() {
                finish_open(app, &path);
            }
        } else if want == Some(View::Text) {
            crate::app::file_loading::request_as_text(app, path.clone(), loader.as_ref());
        } else {
            crate::app::file_loading::request(
                app,
                path.clone(),
                crate::app::workspace::OpenMode::Permanent,
                None,
                loader.as_ref(),
            );
        }
    });
    if opened && let Some(want) = want {
        switch_form(state, &path, want);
    }
}

/// An open file that is shown in the other form than the link asks for is
/// switched, by the same rule as "Open as ...": text with unsaved changes is
/// never replaced.
fn switch_form(state: &AppContext, path: &Path, want: View) {
    let Some(view) = state.get().workspace.active() else {
        return;
    };
    let other = crate::app::file_preview::choice(state, view).map(|choice| choice.to);
    let wants_other = match (want, other) {
        (View::Preview, Some(crate::app::file_preview::Form::Preview)) => true,
        (View::Text, Some(crate::app::file_preview::Form::Text)) => true,
        (View::Preview, None) => {
            state.update(|app| app.show_toast("No extension previews this file"));
            false
        }
        _ => false,
    };
    if wants_other {
        crate::app::file_preview::toggle_source(state, view);
    }
    let path = path.to_path_buf();
    state.update(|app| finish_open(app, &path));
}

/// A file named by a link is open and shown: put the caret where the link says.
pub(crate) fn finish_open(app: &mut AppState, path: &Path) {
    let Some((located, place)) = app.editor.deeplinks.locate.clone() else {
        return;
    };
    if located != path {
        return;
    }
    app.editor.deeplinks.locate = None;
    place_caret(app, &place);
}

fn place_caret(app: &mut AppState, place: &Place) {
    let Some(mut editor) = app.workspace.active_editor_mut() else {
        return;
    };
    let (start, end) = {
        let buffer = editor.buffer();
        let last = buffer.line_count().saturating_sub(1);
        let offset = |line: usize, column: usize| {
            buffer.offset_at_char_column(line.saturating_sub(1).min(last), column.saturating_sub(1))
        };
        let start = offset(place.line, place.column.unwrap_or(1));
        let end = (place.end_line.is_some() || place.end_column.is_some()).then(|| {
            offset(
                place.end_line.unwrap_or(place.line),
                place.end_column.unwrap_or(usize::MAX),
            )
        });
        (start, end)
    };
    match end {
        Some(end) if end > start => editor.select_range(start..end),
        _ => editor.set_cursor(start),
    }
    app.editor.deeplinks.reveal = true;
}

/// Called as the editor is drawn, when its size is known.
pub(crate) fn reveal(state: &AppContext, pane: crate::domain::identity::PaneId, rect: UiRect) {
    if !state.get().editor.deeplinks.reveal {
        return;
    }
    state.try_update(|app| {
        if app.workspace.active_pane() != pane || !app.editor.deeplinks.reveal {
            return false;
        }
        app.editor.deeplinks.reveal = false;
        crate::app::editor::reveal_cursor(app, rect);
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with(path: &Path, text: &str) -> AppState {
        let mut app = AppState::new();
        app.workspace.open_path(path.to_path_buf(), text.to_owned());
        app
    }

    fn cursor(app: &AppState) -> (usize, usize) {
        app.workspace.active_editor().unwrap().line_col()
    }

    #[test]
    fn a_link_with_a_place_puts_the_caret_there_when_the_file_is_open() {
        let path = PathBuf::from("placed.txt");
        let mut app = app_with(&path, "one\ntwo words\nthree\n");
        app.editor.deeplinks.locate = Some((
            path.clone(),
            Place {
                line: 2,
                column: Some(5),
                ..Place::default()
            },
        ));
        finish_open(&mut app, &path);
        assert_eq!(cursor(&app), (1, 4));
        assert!(app.editor.deeplinks.reveal);
        assert!(app.editor.deeplinks.locate.is_none());
    }

    #[test]
    fn a_place_beyond_the_text_is_clamped() {
        let path = PathBuf::from("clamped.txt");
        let mut app = app_with(&path, "ab\ncd");
        app.editor.deeplinks.locate = Some((
            path.clone(),
            Place {
                line: 99,
                column: Some(99),
                ..Place::default()
            },
        ));
        finish_open(&mut app, &path);
        assert_eq!(cursor(&app), (1, 2));
    }

    #[test]
    fn an_end_makes_a_selection_and_a_missing_end_column_reaches_the_line_end() {
        let path = PathBuf::from("selected.txt");
        let mut app = app_with(&path, "alpha beta\ngamma\n");
        app.editor.deeplinks.locate = Some((
            path.clone(),
            Place {
                line: 1,
                column: Some(7),
                end_line: Some(2),
                end_column: Some(3),
            },
        ));
        finish_open(&mut app, &path);
        assert_eq!(
            app.workspace.active_editor().unwrap().selected_text(),
            Some("beta\nga")
        );

        app.editor.deeplinks.locate = Some((
            path.clone(),
            Place {
                line: 1,
                column: Some(7),
                end_line: Some(1),
                end_column: None,
            },
        ));
        finish_open(&mut app, &path);
        assert_eq!(
            app.workspace.active_editor().unwrap().selected_text(),
            Some("beta")
        );
    }

    #[test]
    fn a_place_for_another_file_is_kept_until_that_file_opens() {
        let path = PathBuf::from("current.txt");
        let mut app = app_with(&path, "x\ny\nz\n");
        app.editor.deeplinks.locate = Some((
            PathBuf::from("later.txt"),
            Place {
                line: 3,
                ..Place::default()
            },
        ));
        finish_open(&mut app, &path);
        assert_eq!(cursor(&app), (0, 0));
        assert!(app.editor.deeplinks.locate.is_some());
        assert!(!app.editor.deeplinks.reveal);
    }

    #[test]
    fn at_start_plain_paths_open_and_the_rest_waits_for_the_window() {
        use crate::features::deeplink::{Page, SearchQuery};
        let mut app = AppState::new();
        let batch = Batch {
            origin: Some(Origin::Url),
            requests: vec![
                Request::Open(OpenTarget::native("a.txt")),
                Request::Page {
                    page: Page::Settings,
                    query: None,
                    install: None,
                },
                Request::Open(OpenTarget {
                    place: Some(Place {
                        line: 2,
                        ..Place::default()
                    }),
                    ..OpenTarget::native("b.txt")
                }),
                Request::Search(SearchQuery::default()),
            ],
            errors: vec!["bad".into()],
        };
        start(&mut app, batch);
        let pending = &app.editor.deeplinks.pending;
        assert_eq!(pending.requests.len(), 3);
        assert_eq!(pending.errors, ["bad"]);
        assert_eq!(pending.origin, Some(Origin::Url));
    }
}
