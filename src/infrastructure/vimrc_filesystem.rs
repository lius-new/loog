//! `vimrc` file I/O. Parsing is the editing core's; mapping them to key
//! bindings is the application's.
use crate::infrastructure::session_filesystem::config_path;
use std::path::PathBuf;
use std::{fs, io};

pub const FILE_NAME: &str = "vimrc";

/// The example shipped with Loog, written when the file is first opened.
pub const USER_TEMPLATE: &str = include_str!("../../assets/vimrc.example");

pub fn user_path() -> Option<PathBuf> {
    config_path(FILE_NAME)
}

/// The file's text; `Ok(None)` when it does not exist.
pub fn load_user() -> io::Result<Option<String>> {
    let Some(path) = user_path() else {
        return Ok(None);
    };
    match fs::read_to_string(&path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Create the user's vimrc from the example if it does not exist yet.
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
