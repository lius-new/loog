//! Replacing search results: composes the pure plan with open documents and the file saver.
//!
//! A document that is open takes the change through its editor, as one undo step, and stays
//! unsaved like any other edit. A file that is not open is rewritten on disk in its own
//! encoding, but only if it still reads as it did when searched.
use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::features::search::replace::{self, CHANGED};
use crate::features::search::{FileMatches, Matcher, SearchSpec};
use loog_editor_core::text::{Edit, EditKind};
use std::path::PathBuf;
use std::sync::Arc;

/// What to replace.
#[derive(Clone)]
pub enum Scope {
    /// One match of a file.
    One(Arc<FileMatches>, usize),
    /// Every match of the current results.
    All,
}

/// What a replacement did, for the one message that reports it.
#[derive(Default)]
struct Outcome {
    replaced: usize,
    files: usize,
    /// Files left alone, with the first reason.
    skipped: usize,
    reason: Option<String>,
}

impl Outcome {
    fn skip(&mut self, reason: impl Into<String>) {
        self.skipped += 1;
        self.reason.get_or_insert_with(|| reason.into());
    }

    fn merge(&mut self, other: Outcome) {
        self.replaced += other.replaced;
        self.files += other.files;
        self.skipped += other.skipped;
        if self.reason.is_none() {
            self.reason = other.reason;
        }
    }

    fn report(&self, app: &mut AppState) {
        let what = format!(
            "Replaced {} {} in {} {}",
            self.replaced,
            if self.replaced == 1 {
                "match"
            } else {
                "matches"
            },
            self.files,
            if self.files == 1 { "file" } else { "files" },
        );
        if self.skipped == 0 {
            if self.replaced > 0 {
                app.show_success(what);
            }
        } else {
            let reason = self.reason.as_deref().unwrap_or(CHANGED);
            app.show_error(format!(
                "{what}; {} not changed: {reason}",
                if self.skipped == 1 {
                    "1 file".to_owned()
                } else {
                    format!("{} files", self.skipped)
                }
            ));
        }
    }
}

/// The files and matches a scope covers.
pub fn targets(app: &AppState, scope: &Scope) -> Vec<(Arc<FileMatches>, Option<usize>)> {
    match scope {
        Scope::One(file, index) => vec![(file.clone(), Some(*index))],
        Scope::All => app
            .search
            .model
            .status()
            .results
            .files
            .iter()
            .map(|file| (file.clone(), None))
            .collect(),
    }
}

/// Whether results can be replaced now: they are final, and there is something to find.
pub fn ready(app: &AppState) -> bool {
    let status = app.search.model.status();
    !status.running && status.error.is_none() && status.results.matches > 0
}

pub fn replace(state: &AppContext, scope: Scope) {
    let app = state.get();
    if !ready(&app) {
        return;
    }
    let spec: SearchSpec = app.search.spec();
    let template = app.search.ui.replace.text().to_owned();
    let matcher = match Matcher::new(&spec) {
        Ok(matcher) => matcher,
        Err(error) => {
            state.update(|app| app.show_error(error));
            return;
        }
    };
    let mut outcome = Outcome::default();
    let mut closed: Vec<(PathBuf, Arc<FileMatches>, Option<usize>)> = Vec::new();
    state.update(|app| {
        for (file, only) in targets(app, &scope) {
            let Some(path) = file.path.local_path().map(std::path::Path::to_path_buf) else {
                outcome.skip("this source cannot be replaced");
                continue;
            };
            if app.workspace.file_id_for_path(&path).is_some() {
                match replace_open(app, &path, &matcher, &file, only, &template) {
                    Ok(count) => {
                        outcome.replaced += count;
                        outcome.files += 1;
                    }
                    Err(error) => outcome.skip(error),
                }
            } else {
                closed.push((path, file, only));
            }
        }
        if closed.is_empty() {
            outcome.report(app);
            app.search.ui.refresh += 1;
        }
    });
    if closed.is_empty() {
        return;
    }
    replace_closed(state, spec, template, closed, outcome);
}

/// Edits an open document in place: one undo step, left unsaved.
fn replace_open(
    app: &mut AppState,
    path: &std::path::Path,
    matcher: &Matcher,
    file: &FileMatches,
    only: Option<usize>,
    template: &str,
) -> Result<usize, String> {
    let id = app
        .workspace
        .file_id_for_path(path)
        .ok_or("the file is no longer open")?;
    if app.workspace.is_file_backed(id) {
        return Err("a file this large is replaced one match at a time".into());
    }
    let text = app
        .workspace
        .documents
        .get(&id)
        .map(|document| document.buffer.text_snapshot())
        .ok_or("the file is no longer open")?;
    let changes = replace::plan(matcher, &text, file, only, template)?;
    let count = changes.len();
    let mut editor = app
        .workspace
        .document_editor_mut(id)
        .ok_or("the file cannot be edited")?;
    let before = editor.selection_state();
    editor
        .edit(
            EditKind::Other,
            changes
                .into_iter()
                .map(|(range, new)| Edit::replace(range, &new))
                .collect(),
            move |changes, _| {
                let mut selection = before;
                selection.transform(changes);
                selection
            },
        )
        .map_err(|error| format!("{error:?}"))?;
    editor.break_undo_group();
    Ok(count)
}

/// Rewrites files that are not open, on the file saver's worker, then reports and searches again.
fn replace_closed(
    state: &AppContext,
    spec: SearchSpec,
    template: String,
    files: Vec<(PathBuf, Arc<FileMatches>, Option<usize>)>,
    mut outcome: Outcome,
) {
    let Some(runtime) = state.services() else {
        state.update(|app| app.show_error("File saver is not available"));
        return;
    };
    let Some(application) = runtime.application() else {
        state.update(|app| app.show_error("File saver is not available"));
        return;
    };
    let done = state.clone();
    state.update(|app| app.editor.saving.pending += 1);
    let task = Box::new(move || {
        let matcher = Matcher::new(&spec);
        let mut disk = Outcome::default();
        for (path, file, only) in &files {
            match matcher
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|matcher| rewrite(matcher, path, file, *only, &template))
            {
                Ok(count) => {
                    disk.replaced += count;
                    disk.files += 1;
                }
                Err(error) => disk.skip(error),
            }
        }
        application.post(move || {
            done.update(|app| {
                app.editor.saving.pending -= 1;
                outcome.merge(disk);
                outcome.report(app);
                app.search.ui.refresh += 1;
            });
        });
    });
    if let Err(error) = runtime.save(task) {
        state.update(|app| {
            app.editor.saving.pending -= 1;
            app.show_error(error);
            app.search.ui.refresh += 1;
        });
    }
}

/// One closed file: read, check it still is what was searched, replace, write in its encoding.
fn rewrite(
    matcher: &Matcher,
    path: &std::path::Path,
    file: &FileMatches,
    only: Option<usize>,
    template: &str,
) -> Result<usize, String> {
    use crate::infrastructure::document_filesystem as disk;
    let (decoded, _) =
        disk::read_encoded(path, None, crate::features::search::MAX_FILE_BYTES as u64)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    let changes = replace::plan(matcher, &decoded.text, file, only, template)?;
    let text = replace::apply(&decoded.text, &changes);
    disk::write_encoded(path, &text, decoded.format)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(changes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::search::hash;
    use std::sync::atomic::AtomicBool;

    fn found(path: &std::path::Path, text: &str, query: &str) -> (Matcher, FileMatches) {
        let matcher = Matcher::new(&SearchSpec {
            query: query.into(),
            include: String::new(),
            exclude: String::new(),
            case_sensitive: true,
            whole_word: false,
            regex: false,
            include_hidden: false,
            include_ignored: false,
        })
        .unwrap();
        let file = FileMatches {
            path: loog_workspace_api::ResourceRef::local(path),
            root: PathBuf::new().into(),
            provider: None,
            matches: matcher.matches(text, &AtomicBool::new(false), 100),
            content_hash: hash(text),
        };
        (matcher, file)
    }

    #[test]
    fn an_open_document_takes_the_replacement_as_one_undo_step() {
        let path = PathBuf::from("project/open.txt");
        let text = "old one\nold two\n";
        let mut app = AppState::new();
        app.workspace.open_path(path.clone(), text.into());
        let (matcher, file) = found(&path, text, "old");
        let count = replace_open(&mut app, &path, &matcher, &file, None, "new").unwrap();
        assert_eq!(count, 2);
        let id = app.workspace.file_id_for_path(&path).unwrap();
        assert_eq!(
            app.workspace.documents[&id].buffer.text(),
            "new one\nnew two\n"
        );
        assert!(app.workspace.is_dirty(id));
        app.workspace.document_editor_mut(id).unwrap().undo();
        assert_eq!(app.workspace.documents[&id].buffer.text(), text);
    }

    #[test]
    fn an_open_document_edited_since_the_search_is_left_alone() {
        let path = PathBuf::from("project/edited.txt");
        let mut app = AppState::new();
        app.workspace.open_path(path.clone(), "old\n".into());
        let (matcher, file) = found(&path, "old\n", "old");
        let id = app.workspace.file_id_for_path(&path).unwrap();
        app.workspace
            .document_editor_mut(id)
            .unwrap()
            .replace(0..0, "x", loog_editor_core::text::EditKind::Other)
            .unwrap();
        assert!(replace_open(&mut app, &path, &matcher, &file, None, "new").is_err());
        assert_eq!(app.workspace.documents[&id].buffer.text(), "xold\n");
    }

    #[test]
    fn a_closed_file_is_rewritten_with_its_line_endings_and_refused_when_changed() {
        let path = std::env::temp_dir().join(format!("loog-replace-{}.txt", std::process::id()));
        let text = "old a\r\nold b\r\n";
        std::fs::write(&path, text).unwrap();
        let (matcher, file) = found(&path, text, "old");
        assert_eq!(rewrite(&matcher, &path, &file, Some(1), "new"), Ok(1));
        assert_eq!(std::fs::read(&path).unwrap(), b"old a\r\nnew b\r\n");
        // The file no longer is what was searched, so replacing every match is refused.
        assert!(rewrite(&matcher, &path, &file, None, "new").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old a\r\nnew b\r\n");
        std::fs::remove_file(&path).ok();
    }
}
