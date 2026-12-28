//! The recent list: what was opened, kept in the session file between runs.
//!
//! Entries are opaque. A local folder is opened by the application; an entry
//! an extension registered is opened by that extension.

use crate::domain::recent::{Owner, RecentEntry, RecentId, RecentList, StoredEntry};
use crate::features::explorer::roots;
use crate::infrastructure::explorer_filesystem::ExplorerFilesystem;
use crate::infrastructure::session_filesystem;
use std::path::{Path, PathBuf};

/// What an extension asked of the list, or what became of the extension.
#[derive(Clone)]
pub(crate) enum Asked {
    Entries { owner: String, version: String, requests: Vec<loog_extension_host::RecentRequest> },
    Uninstalled(String),
}

#[derive(Default)]
pub(crate) struct Recents {
    pub(crate) list: RecentList,
    /// The session file; without one the list lasts only as long as the window.
    file: Option<PathBuf>,
}

impl Recents {
    pub(crate) fn load(file: PathBuf) -> Recents {
        let mut list = read(&file);
        // Folders that are gone are not offered.
        list.retain(|entry| roots::entry_path(entry).is_none_or(|path| path.is_dir()));
        Recents { list, file: Some(file) }
    }

    pub(crate) fn remember_folder(&mut self, path: &Path) {
        let path = roots::normalized(&ExplorerFilesystem, path.to_path_buf());
        self.change(|list| roots::remember(list, path));
    }

    pub(crate) fn forget(&mut self, id: &RecentId) -> Option<RecentEntry> {
        let mut taken = None;
        self.change(|list| taken = list.forget(id));
        taken
    }

    pub(crate) fn apply(&mut self, asked: Asked) {
        match asked {
            Asked::Uninstalled(id) => {
                let owner = Owner::Extension(id);
                self.change(|list| {
                    list.retain(|entry| entry.owner != owner);
                });
            }
            Asked::Entries { owner: id, version, requests } => {
                use loog_extension_host::RecentRequest;
                let owner = Owner::Extension(id.clone());
                self.change(|list| {
                    for request in requests {
                        match request {
                            RecentRequest::Remember { key, entry } => {
                                let built = RecentEntry::new(owner.clone(), key, &entry.label)
                                    .and_then(|built| match &entry.detail {
                                        Some(detail) => built.with_detail(detail),
                                        None => Ok(built),
                                    })
                                    .map(|built| match &entry.icon {
                                        Some(icon) => built.with_icon(icon),
                                        None => built,
                                    })
                                    .map(|built| built.with_version(&version));
                                match built {
                                    Ok(built) => list.remember(built),
                                    Err(refusal) => crate::features::output::extension_log(
                                        &id,
                                        crate::features::output::Level::Warn,
                                        &format!("a recent entry was refused: {refusal}"),
                                    ),
                                }
                            }
                            RecentRequest::Forget { key } => {
                                list.forget(&RecentId::new(owner.clone(), key));
                            }
                        }
                    }
                });
            }
        }
    }

    /// Changes the list as it is on disk now, so that what another window added
    /// is kept, and writes it back.
    fn change(&mut self, change: impl FnOnce(&mut RecentList)) {
        if let Some(file) = self.file.as_ref().filter(|file| file.exists()) {
            self.list = read(file);
        }
        change(&mut self.list);
        let Some(file) = &self.file else { return };
        let Ok(entries) = serde_json::to_value(self.list.to_stored()) else { return };
        let mut fields = serde_json::Map::new();
        fields.insert("recent_entries".into(), entries);
        write_fields(file, fields, &["recent_folders"]);
    }
}

/// Sets `fields` in the session file and takes `gone` out of it. Everything else
/// is left as it is, and a file that cannot be read is not overwritten.
pub(crate) fn write_fields(file: &Path, fields: serde_json::Map<String, serde_json::Value>, gone: &[&str]) {
    let Ok(mut session) = session_filesystem::read_session::<serde_json::Value>(file) else { return };
    if !session.is_object() {
        session = serde_json::json!({});
    }
    let Some(held) = session.as_object_mut() else { return };
    held.extend(fields);
    for name in gone {
        held.remove(*name);
    }
    if let Err(error) = session_filesystem::write_session(file, &session) {
        eprintln!("The session was not saved: {error}");
    }
}

fn read(file: &Path) -> RecentList {
    let Some(session) = session_filesystem::read_json::<serde_json::Value>(file) else {
        return RecentList::default();
    };
    let field = |name| session.get(name).cloned();
    if let Some(entries) = field("recent_entries").and_then(|v| serde_json::from_value::<Vec<StoredEntry>>(v).ok()) {
        return RecentList::from_stored(entries);
    }
    // COMPAT(recent-folders-session): Earlier sessions store recent folders as
    // bare paths. They are read as application entries when `recent_entries` is
    // absent, so an upgrade keeps the list. The replacement is `recent_entries`,
    // the only field written; no removal version is scheduled.
    let folders: Vec<PathBuf> =
        field("recent_folders").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let mut list = RecentList::default();
    for path in folders.into_iter().rev() {
        roots::remember(&mut list, path);
    }
    list
}

/// `path` without the verbatim prefix Windows' canonical form has.
pub(crate) fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_kept_between_runs_beside_the_rest_of_the_session() {
        let root = std::env::temp_dir().join(format!("loog-recents-{}", std::process::id()));
        let (first, second) = (root.join("first"), root.join("second"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let file = root.join("workspace.json");
        let old = serde_json::json!({ "recent_folders": [first], "show_terminal": true });
        std::fs::write(&file, old.to_string()).unwrap();

        let mut recents = Recents::load(file.clone());
        assert_eq!(recents.list.entries().len(), 1);
        recents.remember_folder(&second);
        let again = Recents::load(file.clone());
        let labels: Vec<&str> = again.list.entries().iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["second", "first"]);
        let written: serde_json::Value = session_filesystem::read_json(&file).unwrap();
        assert_eq!(written["show_terminal"], true);
        assert!(written.get("recent_folders").is_none());

        recents.forget(&again.list.entries()[0].id());
        assert_eq!(Recents::load(file).list.entries().len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
