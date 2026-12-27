//! Extensions that ship with Loog.
//!
//! They are the folders in `extensions` beside the executable (staged there by
//! packaging, from the locked packages of the extensions repository), and are loaded like
//! any other package. The user can disable them but not uninstall them.
use crate::infrastructure::language_packs::bundled_extensions_directory;
use std::path::{Path, PathBuf};

/// Whether a package folder is one of the bundled ones.
pub(crate) fn is_bundled(dir: &Path) -> bool {
    match (dir.parent(), bundled_extensions_directory()) {
        (Some(parent), Some(root)) => parent == root,
        _ => false,
    }
}

/// The bundled package folders, in name order.
pub(crate) fn directories() -> Vec<PathBuf> {
    let Some(root) = bundled_extensions_directory() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("manifest.json").is_file())
        .collect();
    found.sort();
    found
}

