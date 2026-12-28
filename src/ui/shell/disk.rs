//! Changes made on disk by others: the folders of the workspace are watched,
//! and what changed is read off the UI thread before it is taken in. Coming
//! back to the window looks at everything once.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use loog_render::Waker;

use super::Shell;
use crate::ui::explorer::Directory;
use crate::app::workspace::{PreparedDiskUpdate, Workspace};
use crate::features::explorer::tree::TreeCache;
use crate::infrastructure::explorer_filesystem::ExplorerFilesystem;
use crate::infrastructure::file_watcher::{
    start_async_scoped, AsyncFileWatchHandle, FileChangeBatch, FileChangeKind, Lease,
};
use loog_editor_core::text::FileOptions;
use crate::domain::identity::FileId;

#[derive(Default)]
struct Inbox {
    /// What the watcher saw, not read yet.
    seen: Vec<FileChangeBatch>,
    read: Vec<Read>,
    failed: Option<String>,
}

struct Read {
    roots: Vec<PathBuf>,
    directories: Vec<Directory>,
    documents: Vec<PreparedDiskUpdate>,
    options: Vec<(FileId, u64, PathBuf, FileOptions)>,
}

#[derive(Default)]
pub(crate) struct Disk {
    watching: Vec<PathBuf>,
    watcher: Option<AsyncFileWatchHandle>,
    inbox: Arc<Mutex<Inbox>>,
}

fn everything() -> FileChangeBatch {
    FileChangeBatch { changes: Vec::new(), requires_full_rescan: true }
}

/// Reads again what a batch says has changed.
fn read(workspace: Workspace, tree: TreeCache, roots: Vec<PathBuf>, batch: FileChangeBatch) -> Read {
    let paths = batch.paths().map(Path::to_path_buf).collect::<Vec<_>>();
    let documents = workspace.prepare_disk_updates(&paths, batch.requires_full_rescan);
    let mut now = tree.clone();
    if batch.requires_full_rescan {
        now.refresh_all(&ExplorerFilesystem, &roots);
    } else {
        let listed = batch.changes.iter().filter(|c| c.kind != FileChangeKind::Modify);
        now.refresh_affected(&ExplorerFilesystem, &roots, listed.map(|c| c.path.clone()));
    }
    let directories = tree
        .listings()
        .filter_map(|(key, before)| {
            let after = now.listing(&key);
            let unchanged = after.as_ref().is_some_and(|after| before.same_entries(after));
            (!unchanged).then(|| (key.clone(), before.to_listing(), after.map(|after| after.to_listing())))
        })
        .collect();
    let settings = batch.requires_full_rescan
        || paths.iter().any(|path| path.file_name().is_some_and(|name| name == ".editorconfig"));
    let options = workspace
        .core
        .documents
        .iter()
        .filter(|(_, document)| settings && document.is_text())
        .filter_map(|(&id, document)| {
            let path = document.meta.local_path()?;
            let options = crate::infrastructure::editorconfig::load(path);
            Some((id, document.incarnation, path.to_path_buf(), options))
        })
        .collect();
    Read { roots, directories, documents, options }
}

impl Disk {
    /// Watches these folders, in place of the ones watched before.
    pub(super) fn follow(&mut self, roots: &[PathBuf], waker: &Waker) {
        if self.watching == roots {
            return;
        }
        self.watching = roots.to_vec();
        self.watcher = None;
        if roots.is_empty() {
            return;
        }
        let (inbox, errors) = (self.inbox.clone(), self.inbox.clone());
        let (wake, wake_error) = (waker.clone(), waker.clone());
        let started = start_async_scoped(
            roots.to_vec(),
            move |batch, lease: Lease| {
                if !lease.cancelled() {
                    inbox.lock().unwrap().seen.push(batch);
                    wake.wake();
                }
            },
            move |error, lease: Lease| {
                if !lease.cancelled() {
                    errors.lock().unwrap().failed = Some(error);
                    wake_error.wake();
                }
            },
        );
        match started {
            Ok(handle) => self.watcher = Some(handle),
            Err(error) => self.inbox.lock().unwrap().failed = Some(error.to_string()),
        }
    }

    /// Looks at everything again.
    pub(super) fn rescan(&self, waker: &Waker) {
        self.inbox.lock().unwrap().seen.push(everything());
        waker.wake();
    }
}

impl Shell {
    /// Takes in what was read, and starts reading what has changed since.
    pub(super) fn apply_disk(&mut self) {
        let (seen, read_now, failed) = {
            let mut inbox = self.disk.inbox.lock().unwrap();
            (std::mem::take(&mut inbox.seen), std::mem::take(&mut inbox.read), inbox.failed.take())
        };
        if let Some(error) = failed {
            self.tell(
                crate::domain::notification_center::Severity::Error,
                &crate::features::localization::tr_with(
                    "File watching is unavailable; Explorer will refresh when Loog regains focus: {error}",
                    &[("error", &error)],
                ),
            );
        }
        let mut stale = false;
        for read in read_now {
            if self.explorer.roots() == read.roots {
                stale |= self.explorer.take_listings(&read.directories);
            }
            for (id, incarnation, path, options) in read.options {
                let document = self.workspace.core.documents.get_mut(&id).filter(|d| {
                    d.incarnation == incarnation && d.meta.local_path() == Some(path.as_path())
                });
                if let Some(document) = document {
                    document.buffer.initialize_file_options(options);
                }
            }
            let expected = read.documents.len();
            stale |= self.workspace.apply_disk_updates(read.documents).len() < expected;
        }
        // Something moved on while it was being read.
        if stale {
            self.disk.inbox.lock().unwrap().seen.push(everything());
            if let Some(waker) = &self.waker {
                waker.wake();
            }
        }
        if seen.is_empty() {
            return;
        }
        let batch = seen.into_iter().fold(
            FileChangeBatch { changes: Vec::new(), requires_full_rescan: false },
            |mut all, next| {
                all.requires_full_rescan |= next.requires_full_rescan;
                all.changes.extend(next.changes);
                all
            },
        );
        let Some(waker) = self.waker.clone() else { return };
        let (workspace, tree, roots) =
            (self.workspace.clone(), self.explorer.tree(), self.explorer.roots().to_vec());
        let inbox = self.disk.inbox.clone();
        std::thread::spawn(move || {
            let done = read(workspace, tree, roots, batch);
            inbox.lock().unwrap().read.push(done);
            waker.wake();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::documents;
    use crate::app::workspace::OpenMode;

    #[test]
    fn a_file_changed_by_others_is_read_and_taken_in() {
        let path = std::env::temp_dir().join(format!("loog-shell-disk-{}.txt", std::process::id()));
        std::fs::write(&path, "one").unwrap();
        let mut workspace = Workspace::new();
        let id = documents::open(&mut workspace, path.clone(), OpenMode::Permanent);
        std::fs::write(&path, "changed by others").unwrap();
        let done = read(workspace.clone(), TreeCache::default(), Vec::new(), everything());
        assert_eq!(workspace.apply_disk_updates(done.documents).len(), 1);
        assert_eq!(workspace.core.documents[&id].buffer.text(), "changed by others");
        std::fs::remove_file(path).ok();
    }
}
