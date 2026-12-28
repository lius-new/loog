//! Files are read off the UI thread. The newest request wins, a slow one shows
//! a tab with a turning mark, and what arrives after the person has gone on to
//! something else is dropped.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{surfaces, Focus, Shell};
use crate::app::documents;
use crate::app::workspace::{OpenMode, PreparedTextFile};
use crate::domain::identity::{PaneId, ViewId};
use crate::domain::preview::Owner;
use crate::infrastructure::file_loader::{Request, Worker};

/// How long a file may take before its tab says it is being read.
const INDICATOR_DELAY: Duration = Duration::from_millis(300);

/// What is left to do once the file is open.
pub(super) type After = Box<dyn FnOnce(&mut Shell)>;

#[derive(Clone)]
struct Read {
    generation: u64,
    started: Instant,
    path: PathBuf,
    /// The extension that previews the file, which then is not read.
    preview: Option<Owner>,
}

impl Request for Read {
    fn generation(&self) -> u64 {
        self.generation
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }
}

/// The file being read, and what it was asked from.
pub(super) struct Pending {
    generation: u64,
    pub(super) path: PathBuf,
    pub(super) pane: PaneId,
    pub(super) mode: OpenMode,
    pub(super) indicator: bool,
    active: Option<ViewId>,
    input_generation: Option<u64>,
    folders: Vec<PathBuf>,
    /// The other files of the same drop or choice.
    remaining: Vec<PathBuf>,
    after: Option<After>,
}

#[derive(Default)]
struct Inbox {
    read: Vec<(u64, PreparedTextFile)>,
    slow: Option<u64>,
}

#[derive(Default)]
pub(super) struct Loading {
    worker: Option<Worker<Read>>,
    pub(super) pending: Option<Pending>,
    inbox: Arc<Mutex<Inbox>>,
}

impl Loading {
    pub(super) fn start(&mut self, waker: impl Fn() + Clone + Send + 'static) {
        let (inbox, slow) = (self.inbox.clone(), self.inbox.clone());
        let (wake, wake_slow) = (waker.clone(), waker);
        self.worker = Some(Worker::new(
            |read: &Read| match &read.preview {
                Some(owner) => surfaces::prepared(&read.path, owner.clone())
                    .unwrap_or_else(|error| documents::failed(&read.path, &error)),
                None => documents::prepare(&read.path),
            },
            move |generation, prepared, _| {
                inbox.lock().unwrap().read.push((generation, prepared));
                wake();
            },
            move |generation, _| {
                slow.lock().unwrap().slow = Some(generation);
                wake_slow();
            },
            INDICATOR_DELAY,
        ));
    }
}

impl Shell {
    /// The extension that reads `path` itself, when it is not open already.
    fn previewer(&self, path: &std::path::Path) -> Option<Owner> {
        self.language
            .services
            .as_ref()
            .filter(|_| self.workspace.file_id_for_path(path).is_none())
            .and_then(|services| services.preview_renderer(path, None))
            .and_then(Result::ok)
            .map(|(owner, _)| owner)
    }

    /// Opens a file and then does `after`. A file that has to be read is read
    /// on the loader's thread; one already open is shown at once.
    pub(super) fn open_file(&mut self, path: PathBuf, mode: OpenMode, after: Option<After>) {
        let open = self
            .workspace
            .file_id_for_path(&path)
            .is_some_and(|id| self.workspace.open_error(id).is_none());
        let preview = self.previewer(&path);
        if let Some(pending) = &mut self.loading.pending {
            // A second click keeps the tab that is on its way.
            if pending.path == path && pending.pane == self.workspace.active_pane() {
                if mode == OpenMode::Permanent {
                    pending.mode = mode;
                }
                pending.after = after.or(pending.after.take());
                return;
            }
        }
        let Some(worker) = self.loading.worker.as_ref().filter(|_| !open) else {
            self.loading.pending = None;
            if let Some(worker) = &self.loading.worker {
                worker.invalidate();
            }
            match preview.and_then(|owner| surfaces::prepared(&path, owner).ok()) {
                Some(prepared) => self.workspace.open_prepared_text(prepared, mode),
                None => documents::open(&mut self.workspace, path, mode),
            };
            self.file_shown();
            if let Some(after) = after {
                after(self);
            }
            return;
        };
        let generation = worker.reserve_generation();
        let pane = self.workspace.active_pane();
        let active = self.workspace.pane(pane).and_then(|p| p.active());
        let read = Read { generation, started: Instant::now(), path: path.clone(), preview };
        self.loading.pending = Some(Pending {
            generation,
            path,
            pane,
            mode,
            indicator: false,
            active,
            input_generation: active.and_then(|id| self.workspace.view(id)).map(|v| v.input_generation),
            folders: self.explorer.roots().to_vec(),
            remaining: Vec::new(),
            after,
        });
        worker.send_timer(read.clone());
        worker.send_work(read);
        self.focus = Focus::Text;
    }

    /// Opens every file of a drop or a choice, one after the other.
    pub(super) fn open_files(&mut self, paths: Vec<PathBuf>) {
        let mut paths = paths.into_iter();
        while let Some(path) = paths.next() {
            self.open_path(path, OpenMode::Permanent);
            if let Some(pending) = &mut self.loading.pending {
                pending.remaining = paths.collect();
                break;
            }
        }
    }

    fn file_shown(&mut self) {
        self.surfaces.focused = None;
        self.focus = Focus::Text;
        self.follow = true;
    }

    /// Takes in the files that have been read.
    pub(super) fn apply_loads(&mut self) {
        let (read, slow) = {
            let mut inbox = self.loading.inbox.lock().unwrap();
            (std::mem::take(&mut inbox.read), inbox.slow.take())
        };
        if let Some(pending) = &mut self.loading.pending {
            pending.indicator |= slow == Some(pending.generation);
        }
        for (generation, prepared) in read {
            let Some(pending) = self.loading.pending.take_if(|p| p.generation == generation) else {
                continue;
            };
            let valid = self.explorer.roots() == pending.folders
                && self.workspace.active_pane() == pending.pane
                && self.workspace.pane(pending.pane).is_some_and(|p| p.active() == pending.active)
                && pending.active.and_then(|id| self.workspace.view(id)).map(|v| v.input_generation)
                    == pending.input_generation;
            if !valid {
                continue;
            }
            let succeeded = !prepared.is_failed();
            let keys = self.focus;
            self.workspace.open_prepared_text(prepared, pending.mode);
            self.file_shown();
            // A single click in the file tree left the keys there.
            if keys == Focus::Tree {
                self.focus = keys;
            }
            if let Some(after) = pending.after.filter(|_| succeeded) {
                after(self);
            }
            if !pending.remaining.is_empty() {
                self.open_files(pending.remaining);
            }
        }
    }
}
