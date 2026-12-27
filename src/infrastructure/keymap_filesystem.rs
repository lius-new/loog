//! Keymap file I/O; parsing, templates and the layers are pure feature data.
use crate::features::keys::focus_path::VOCABULARY;
pub use crate::features::keys::load::{FILE_NAME, Loaded, USER_TEMPLATE};
use crate::features::keys::load::{Origin, load};
use crate::infrastructure::session_filesystem::config_path;
use std::path::PathBuf;
use std::{fs, io};

/// What `keymap.json` held.
pub enum UserKeymap {
    /// There is no file.
    Missing,
    Loaded(Loaded),
    /// The file cannot be used as a whole, or cannot be read.
    Invalid(String),
}

pub fn user_path() -> Option<PathBuf> {
    config_path(FILE_NAME)
}

pub fn load_user() -> UserKeymap {
    user_path().map_or(UserKeymap::Missing, |path| load_at(&path))
}

pub fn load_at(path: &std::path::Path) -> UserKeymap {
    match fs::read_to_string(path) {
        Ok(content) => match load(&content, Origin::User, &VOCABULARY) {
            Ok(loaded) => UserKeymap::Loaded(loaded),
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
    edit_at(&path, change)
}

pub fn edit_at(
    path: &std::path::Path,
    change: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(), String> {
    let existing = match fs::read_to_string(path) {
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
    fs::write(path, edited).map_err(|error| error.to_string())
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
