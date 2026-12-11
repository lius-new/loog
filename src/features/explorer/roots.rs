//! Workspace root folders and the most-recently-used folder list.
use std::path::{Path, PathBuf};

use super::ports::DirectoryPort;
use crate::domain::recent::{Owner, RecentEntry, RecentList};

/// Canonical form of a folder; unresolvable paths are kept as given.
pub fn normalized(port: &dyn DirectoryPort, path: PathBuf) -> PathBuf {
    port.canonicalize(&path).unwrap_or(path)
}

/// Existing folders in their first-seen order, normalized and deduplicated.
pub fn existing_unique(port: &dyn DirectoryPort, paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut unique = Vec::new();
    for path in paths {
        if !port.is_dir(&path) {
            continue;
        }
        let path = normalized(port, path);
        if !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}

/// The recent entry the application registers for a local folder: its name and a folder
/// icon. The key is the folder path; the page that draws the entry shows the path.
pub fn folder_entry(path: &Path) -> Option<RecentEntry> {
    let key = path.to_string_lossy();
    let name = path.file_name().map_or_else(
        || key.clone().into_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    RecentEntry::application_folder(&key, &name, None)
}

/// The folder an application entry stands for.
pub fn entry_path(entry: &RecentEntry) -> Option<PathBuf> {
    (entry.owner == Owner::Application).then(|| PathBuf::from(&entry.key))
}

/// Move `path` to the front of the recent list.
pub fn remember(recents: &mut RecentList, path: PathBuf) {
    if let Some(entry) = folder_entry(&path) {
        recents.remember(entry);
    }
}

/// Drop restored roots and the application's recent folders which no longer exist, then
/// make sure every root also appears among the recents. Other owners' entries are kept
/// as they are: only their owner can tell whether they still lead anywhere.
pub fn hydrate(port: &dyn DirectoryPort, roots: &mut Vec<PathBuf>, recents: &mut RecentList) {
    *roots = existing_unique(port, std::mem::take(roots));
    recents.retain(|entry| entry_path(entry).is_none_or(|path| port.is_dir(&path)));
    recents.edit(|entry| {
        if let Some(path) = entry_path(entry)
            && let Some(replacement) = folder_entry(&normalized(port, path))
        {
            entry.key = replacement.key;
            entry.label = replacement.label;
            entry.detail = replacement.detail;
            entry.activate = replacement.activate;
        }
    });
    for root in roots.iter() {
        if let Some(entry) = folder_entry(root)
            && !recents.contains(&entry.id())
        {
            recents.push_back(entry);
        }
    }
}

/// The deepest root containing `path`, so nested roots resolve to the most
/// specific one.
pub fn root_for_path<'a>(roots: &'a [PathBuf], path: &Path) -> Option<&'a PathBuf> {
    roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
}
