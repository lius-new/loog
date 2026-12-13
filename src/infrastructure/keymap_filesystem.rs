//! Keymap file I/O; parsing, templates and defaults are pure feature data.
pub use crate::features::keymap::keymap_file::*;
use crate::infrastructure::session_filesystem::config_path;
use std::path::PathBuf;
use std::{fs, io};
pub fn user_path() -> Option<PathBuf> {
    config_path(FILE_NAME)
}

pub fn load_user() -> UserKeymap {
    let Some(path) = user_path() else {
        return UserKeymap::Missing;
    };
    match fs::read_to_string(&path) {
        Ok(content) => match parse(&content, BindingSource::User) {
            Ok(outcome) => UserKeymap::Loaded(outcome),
            Err(error) => UserKeymap::Invalid(error),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => UserKeymap::Missing,
        Err(error) => UserKeymap::Invalid(error.to_string()),
    }
}

/// Change `keymap.json` with `change`, which gets the current text (the
/// template when there is no file yet) and returns the new text. Nothing is
/// written when the text does not change.
pub fn edit_user(change: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let path = user_path()
        .ok_or_else(|| "could not determine the user configuration directory".to_owned())?;
    let existing = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.to_string()),
    };
    let current = existing.as_deref().unwrap_or(USER_TEMPLATE);
    let edited = change(current)?;
    if existing.as_deref() == Some(edited.as_str()) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(&path, edited).map_err(|error| error.to_string())
}

/// Create the user keymap from the template if it does not exist yet.
pub fn ensure_user_file() -> io::Result<PathBuf> {
    let path = user_path().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "could not determine the user configuration directory",
        )
    })?;
    if !path.exists() {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, USER_TEMPLATE)?;
    }
    Ok(path)
}

use crate::features::keymap::bindings::BindingSource;
