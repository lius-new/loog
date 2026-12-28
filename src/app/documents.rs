//! Reading files into the workspace and writing them back.

use crate::features::localization::{tr, tr_with};
use super::workspace::{OpenMode, PreparedTextFile, Workspace};
use crate::domain::identity::FileId;
use crate::infrastructure::document_filesystem as disk;
use loog_editor_core::text::TextBuffer;
use std::{path::PathBuf, sync::Arc};

/// Opens `path` in the active pane. A path that does not exist is a new file; a
/// file that cannot be read gets a tab that says why.
pub(crate) fn open(workspace: &mut Workspace, path: PathBuf, mode: OpenMode) -> FileId {
    if let Some(id) = workspace.file_id_for_path(&path) {
        if workspace.open_error(id).is_none() {
            return workspace.core.attach_text_tab(id, mode);
        }
    }
    workspace.open_prepared_text(prepare(&path), mode)
}

/// Reads `path`; one that cannot be read is opened as a tab that says why.
pub(crate) fn prepare(path: &std::path::Path) -> PreparedTextFile {
    read(path).unwrap_or_else(|error| failed(path, &error.to_string()))
}

pub(crate) fn failed(path: &std::path::Path, error: &str) -> PreparedTextFile {
    let words = tr_with("Cannot open {path}: {error}", &[("path", &path.display().to_string()), ("error", error)]);
    PreparedTextFile::failed(path.to_path_buf(), words)
}

pub(crate) fn read(path: &std::path::Path) -> std::io::Result<PreparedTextFile> {
    if !path.try_exists()? {
        return Ok(PreparedTextFile::new(path.to_owned(), String::new()));
    }
    let options = crate::infrastructure::editorconfig::load(path);
    Ok(if disk::opens_in_place(path) {
        let (text, state) = disk::open_large(path)?;
        let buffer = TextBuffer::from_source(Arc::new(text));
        PreparedTextFile::file_backed(path.to_owned(), buffer, state).read_only()
    } else {
        let (decoded, state) = disk::read_encoded(path, None, disk::MAX_EDITABLE_FILE_BYTES)?;
        PreparedTextFile::with_encoding(path.to_owned(), decoded, state).with_file_options(options)
    })
}

pub(crate) enum Saved {
    Written,
    /// Someone else changed the file; saving again with `overwrite` replaces it.
    ChangedOnDisk,
    /// The document has no file yet.
    Unnamed,
    Failed(String),
}

pub(crate) fn save(workspace: &mut Workspace, id: FileId, overwrite: bool) -> Saved {
    let Some(document) = workspace.core.documents.get(&id).filter(|d| d.is_text()) else {
        return Saved::Failed(tr("This tab has nothing to save").into());
    };
    let Some(path) = document.meta.local_path().map(std::path::Path::to_path_buf) else {
        return Saved::Unnamed;
    };
    if document.meta.read_only {
        return Saved::Failed(tr("This file was opened read-only").into());
    }
    if !overwrite {
        if let Ok(now) = std::fs::metadata(&path) {
            let known = &document.disk_state;
            if now.len() != known.size || now.modified().ok() != known.modified_time {
                return Saved::ChangedOnDisk;
            }
        }
    }
    match disk::write_encoded(&path, document.buffer.text(), document.format()) {
        Ok(()) => {
            workspace.mark_saved(id);
            Saved::Written
        }
        Err(error) => Saved::Failed(tr_with("Could not save: {error}", &[("error", &error.to_string())])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Replaces the first three bytes.
    fn type_over(workspace: &mut Workspace, pane: crate::domain::identity::PaneId, text: &str) {
        let mut editor = workspace.editor_mut(pane).unwrap();
        editor.set_selection(loog_editor_core::text::Selection::spanning(0, 3));
        loog_editor_core::normal::paste(&mut editor, text);
    }

    #[test]
    fn saving_keeps_line_endings_and_notices_other_writers() {
        let path = std::env::temp_dir().join(format!("loog-doc-{}.txt", std::process::id()));
        std::fs::write(&path, b"one\r\ntwo\r\n").unwrap();
        let mut workspace = Workspace::new();
        let id = open(&mut workspace, path.clone(), OpenMode::Permanent);
        let pane = workspace.active_pane();
        assert!(!workspace.core.documents[&id].is_dirty());
        type_over(&mut workspace, pane, "ONE");
        assert!(workspace.core.documents[&id].is_dirty());
        assert!(matches!(save(&mut workspace, id, false), Saved::Written));
        assert_eq!(std::fs::read(&path).unwrap(), b"ONE\r\ntwo\r\n");
        assert!(!workspace.core.documents[&id].is_dirty());

        std::fs::write(&path, b"someone else wrote this").unwrap();
        type_over(&mut workspace, pane, "two");
        assert!(matches!(save(&mut workspace, id, false), Saved::ChangedOnDisk));
        assert!(matches!(save(&mut workspace, id, true), Saved::Written));
        assert_eq!(std::fs::read(&path).unwrap(), b"two\r\ntwo\r\n");
        std::fs::remove_file(path).unwrap();
    }
}
