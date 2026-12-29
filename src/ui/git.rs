//! What Source Control knows: the repository being watched, what the next
//! commit takes and the diff being read.

use crate::features::localization::{tr, tr_with};
use super::kit::Field;
use crate::features::git::commit_selection::{CommitChoice, CommitSelection, CommitTargets};
use crate::features::git::diff_document::DiffDocument;
use crate::features::git::diff_selection::DiffSelection;
use crate::features::git::operation::{operation_text, OperationText};
use crate::features::git::{
    PollTarget,
    ChangeEntry, ChangeGroup, DiffRequest, GitResult, GitStoreSnapshot, HeadState,
    RepositorySnapshot,
};
use super::diff_loading::{self, DiffLoad, ReadDiff};
use crate::infrastructure::git::{self, CliGitBackend, PollControl, PollingHandle};
use loog_render::Waker;
use crate::domain::identity::ViewId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const INTERVAL: Duration = Duration::from_secs(2);

/// What other threads have to say since the last look.
#[derive(Default)]
struct Inbox {
    status: Option<GitResult<GitStoreSnapshot>>,
    /// How a command ended: what to say, or why it failed.
    done: Option<Result<String, String>>,
    diffs: Vec<ReadDiff>,
    /// The message of a commit that was just undone.
    undone: Option<String>,
}

pub(crate) struct Git {
    control: PollControl,
    /// What each look at the repository reads besides its status.
    followed: PollTarget,
    polling: Option<PollingHandle>,
    inbox: Arc<Mutex<Inbox>>,
    pub(crate) snapshot: Option<GitStoreSnapshot>,
    /// A snapshot has come that the open diffs have not been compared with.
    pub(crate) fresh: bool,
    pub(crate) entries: Vec<ChangeEntry>,
    /// The next commit replaces the last one.
    pub(crate) amend: bool,
    /// The next commit is signed off.
    pub(crate) signoff: bool,
    /// What the next commit takes of the changes; nothing is staged by it.
    pub(crate) choices: CommitSelection,
    /// The changes are listed under their folders.
    pub(crate) tree: bool,
    /// The list of changes is folded away.
    pub(crate) shut: bool,
    /// The folders folded away.
    pub(crate) closed: BTreeSet<PathBuf>,
    /// The folder, or with `None` the whole list, opening or shutting, and
    /// whether it is shutting. What it holds stays listed until it has shut.
    pub(crate) turning: Option<(Option<PathBuf>, bool)>,
    /// The files picked with Ctrl or Shift, and where a Shift range starts.
    pub(crate) picked: BTreeSet<PathBuf>,
    pub(crate) anchor: Option<PathBuf>,
    /// The rows the list was last drawn with.
    pub(crate) rows: Vec<ChangeRow>,
    pub(crate) message: Field,
    /// The file whose diff was last opened.
    pub(crate) selected: Option<usize>,
    pub(crate) scroll: f32,
    pub(crate) error: Option<String>,
    /// A command is running.
    pub(crate) busy: bool,
    /// The remote operation the running command is, if it is one.
    pub(crate) syncing: Option<crate::ui::shell::Sync>,
    /// What the last command that failed said, until it has been reported.
    pub(crate) failure: Option<String>,
    /// The running command is a commit: its message goes once it succeeds.
    committing: bool,
    /// Counts the commands that have ended, so that what they changed is read again.
    pub(crate) finished: u64,
    /// The list of a commit's files, shown while its diff is read.
    pub(crate) commit: CommitList,
    /// The diff tabs that are open.
    pub(crate) views: HashMap<ViewId, DiffView>,
    /// Diffs are read side by side.
    pub(crate) split: bool,
    /// The share of the old side of a side-by-side diff.
    pub(crate) ratio: f32,
    /// The sides of a split diff light up together under the pointer.
    pub(crate) link: bool,
    /// Counts the reads of diffs.
    pub(crate) reads: u64,
}

impl Default for Git {
    fn default() -> Self {
        Self {
            fresh: false,
            control: PollControl::default(),
            followed: PollTarget::default(),
            polling: None,
            inbox: Arc::default(),
            snapshot: None,
            entries: Vec::new(),
            amend: false,
            signoff: false,
            choices: CommitSelection::default(),
            tree: false,
            shut: false,
            closed: BTreeSet::new(),
            turning: None,
            picked: BTreeSet::new(),
            anchor: None,
            rows: Vec::new(),
            message: Field::default(),
            selected: None,
            scroll: 0.0,
            error: None,
            busy: false,
            syncing: None,
            failure: None,
            committing: false,
            finished: 0,
            views: HashMap::new(),
            commit: CommitList::default(),
            split: false,
            ratio: 0.5,
            link: true,
            reads: 0,
        }
    }
}

/// A row of the list of changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChangeRow {
    /// A folder, with every change below it. A chain of folders that each hold
    /// only one folder is one row; `path` is the innermost.
    Folder { path: PathBuf, label: String, depth: usize, open: bool, inside: Vec<usize> },
    File { entry: usize, depth: usize },
}

#[derive(Default)]
struct Folder {
    folders: BTreeMap<String, Folder>,
    files: Vec<usize>,
    all: Vec<usize>,
}

impl Folder {
    fn insert(&mut self, names: &[String], entry: usize) {
        self.all.push(entry);
        match names {
            [] => self.files.push(entry),
            [first, rest @ ..] => self.folders.entry(first.clone()).or_default().insert(rest, entry),
        }
    }

    fn list(&self, at: &Path, depth: usize, open: &dyn Fn(&Path) -> bool, rows: &mut Vec<ChangeRow>) {
        for (name, child) in &self.folders {
            let (mut label, mut path, mut node) = (name.clone(), at.join(name), child);
            while node.files.is_empty() && node.folders.len() == 1 {
                let (next, inner) = node.folders.iter().next().expect("one folder");
                label = format!("{label}/{next}");
                path = path.join(next);
                node = inner;
            }
            let shown = open(&path);
            let inside = node.all.clone();
            rows.push(ChangeRow::Folder { path: path.clone(), label, depth, open: shown, inside });
            if shown {
                node.list(&path, depth + 1, open, rows);
            }
        }
        rows.extend(self.files.iter().map(|&entry| ChangeRow::File { entry, depth }));
    }
}

/// How one diff tab is looked at; what it shows is the workspace's.
#[derive(Default)]
pub(crate) struct DiffView {
    /// In pixels of the rows both sides share.
    pub(crate) scroll: f32,
    pub(crate) scroll_x: f32,
    /// The change last gone to with the arrows.
    pub(crate) at: Option<usize>,
    pub(crate) selection: Option<DiffSelection>,
    /// The block held lit on both sides, as its file and itself.
    pub(crate) locked: Option<(usize, usize)>,
    pub(crate) turning: Option<Turning>,
    pub(crate) turns: u32,
    pub(crate) error: Option<String>,
    pub(crate) loading: bool,
    /// The file to bring into view once it has been read.
    pub(crate) reveal: Option<PathBuf>,
    /// The read whose answer the tab is waiting for.
    pub(crate) sequence: u64,
}

#[derive(Default)]
pub(crate) struct CommitList {
    pub(crate) scroll: f32,
    pub(crate) closed: BTreeSet<PathBuf>,
    /// The folder folding, whether it is shutting, and which time this is.
    pub(crate) turning: Option<(PathBuf, bool, u32)>,
    pub(crate) turns: u32,
    /// The file last gone to.
    pub(crate) selected: Option<PathBuf>,
    /// The rows as they were drawn.
    pub(crate) rows: Vec<ChangeRow>,
}

/// A file of a diff that is folding.
#[derive(Clone, Copy)]
pub(crate) struct Turning {
    pub(crate) section: usize,
    pub(crate) shutting: bool,
    /// Which way it first went: a press on the way turns it round from where
    /// it is.
    pub(crate) began_shut: bool,
    pub(crate) turn: u32,
    /// Where the view was when it began.
    pub(crate) scroll: f32,
}


impl Git {
    /// Watches the repositories under `root`.
    pub(crate) fn watch(&mut self, root: PathBuf, waker: Option<Waker>) {
        let inbox = self.inbox.clone();
        self.control = PollControl::default();
        self.snapshot = None;
        self.entries.clear();
        self.amend = false;
        self.choices.clear();
        self.picked.clear();
        self.closed.clear();
        self.polling = Some(git::start_polling(
            vec![root],
            self.control.clone(),
            INTERVAL,
            move |_, result| {
                inbox.lock().unwrap().status = Some(result);
                if let Some(waker) = &waker {
                    waker.wake();
                }
            },
        ));
    }

    /// The file being edited, whose changed lines are read with the status.
    pub(crate) fn follow_file(&mut self, active_path: Option<PathBuf>) {
        self.followed.active_path = active_path;
        self.control.set_target(self.followed.clone());
    }

    pub(crate) fn repository(&self) -> Option<&RepositorySnapshot> {
        self.snapshot.as_ref()?.active()
    }

    /// Takes in what arrived; returns what a finished command has to say.
    pub(crate) fn take(&mut self) -> Option<String> {
        let (status, done, undone) = {
            let mut inbox = self.inbox.lock().unwrap();
            (inbox.status.take(), inbox.done.take(), inbox.undone.take())
        };
        if let Some(message) = undone {
            if self.message.text().is_empty() {
                self.message.set(&message);
            }
        }
        match status {
            Some(Ok(snapshot)) => {
                self.snapshot = Some(snapshot);
                self.fresh = true;
                let previous = self.selected.and_then(|at| self.entries.get(at));
                let kept = previous.map(|entry| entry.request.path.clone());
                self.entries = self.repository().map_or_else(Vec::new, entries);
                self.selected = kept.and_then(|path| self.entries.iter().position(|e| e.request.path == path));
                let listed: BTreeSet<&Path> = self.entries.iter().map(|e| e.request.path.as_path()).collect();
                self.picked.retain(|path| listed.contains(path.as_path()));
                self.error = None;
            }
            Some(Err(error)) => self.error = Some(error.user_message()),
            None => {}
        }
        let done = done?;
        self.finished += 1;
        self.busy = false;
        let committing = std::mem::take(&mut self.committing);
        match done {
            Ok(message) => {
                self.syncing = None;
                if committing {
                    self.message.set("");
                    self.amend = false;
                    self.choices.clear();
                }
                self.error = None;
                Some(message)
            }
            Err(error) => {
                self.failure = Some(error.clone());
                self.error = Some(error);
                None
            }
        }
    }

    /// The reads that have come back for diff tabs.
    pub(crate) fn take_diffs(&mut self) -> Vec<ReadDiff> {
        std::mem::take(&mut self.inbox.lock().unwrap().diffs)
    }

    /// What the last look at the repository read for an open diff.
    pub(crate) fn polled(&self, request: &DiffRequest) -> Option<&Arc<DiffDocument>> {
        // The poller prepares these on its own thread.
        self.snapshot.as_ref()?.presentation.diffs.get(request)
    }

    /// The diffs to keep reading with every look at the repository.
    pub(crate) fn follow(&mut self, diffs: Vec<DiffRequest>) {
        self.followed.diffs = diffs;
        self.control.set_target(self.followed.clone());
    }

    /// Reads a diff off the UI thread, the file asked for first.
    pub(crate) fn read(&self, load: DiffLoad, waker: Option<Waker>) {
        let snapshot = self.snapshot.clone().unwrap_or_default();
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            diff_loading::read(load, snapshot, |read| {
                inbox.lock().unwrap().diffs.push(read);
                if let Some(waker) = &waker {
                    waker.wake();
                }
            });
        });
    }

    /// Reads the file that was picked ahead of the others still coming.
    pub(crate) fn read_next(&self, load: DiffLoad, waker: Option<Waker>) {
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            diff_loading::read_next(load, |read| {
                inbox.lock().unwrap().diffs.push(read);
                if let Some(waker) = &waker {
                    waker.wake();
                }
            });
        });
    }

    /// The files a commit may take, with whether each is new to Git. A
    /// conflicted file is resolved, not chosen.
    pub(crate) fn takeable(&self) -> impl Iterator<Item = (&Path, bool)> {
        self.entries
            .iter()
            .filter(|e| e.group != ChangeGroup::Conflicts)
            .map(|e| (e.request.path.as_path(), e.group == ChangeGroup::Untracked))
    }

    pub(crate) fn choice(&self, entry: &ChangeEntry) -> CommitChoice {
        self.choices.choice(&entry.request.path, entry.group == ChangeGroup::Untracked)
    }

    fn targets(&self) -> CommitTargets {
        self.choices.targets(self.takeable())
    }

    /// Why the commit button cannot be used now; `None` when it can.
    pub(crate) fn blocked(&self) -> Option<&'static str> {
        if self.busy {
            return Some(tr("Git operation in progress"));
        }
        if self.repository().is_none() {
            return Some(tr("No repository"));
        }
        if self.entries.iter().any(|e| e.group == ChangeGroup::Conflicts) {
            return Some(tr("Resolve conflicts before committing"));
        }
        if self.amend {
            return None;
        }
        if self.targets().is_empty() {
            return Some(tr("Select the changes to commit"));
        }
        if self.message.text().trim().is_empty() {
            return Some(tr("Enter a commit message"));
        }
        None
    }

    /// Commits what is ticked, and with `push` sends it on; amending may keep
    /// the last message and needs nothing ticked.
    pub(crate) fn commit(&mut self, waker: Option<Waker>, push: bool) {
        if let Some(reason) = self.blocked() {
            self.error = Some(reason.into());
            return;
        }
        let message = self.message.text().trim().to_owned();
        let (amend, signoff) = (self.amend, self.signoff);
        let targets = self.targets();
        let count = targets.whole.len() + targets.blocks.len();
        let done: String = if amend {
            tr("Amended the commit").into()
        } else {
            tr_with("Committed {count} files", &[("count", &count.to_string())])
        };
        let Some(repository) = self.repository() else { return };
        let publish = repository.upstream.is_none();
        let branch = match &repository.head {
            HeadState::Branch(name) => Some(name.clone()),
            _ => None,
        };
        let started = self.run_saying(waker, move |backend, root| {
            backend.commit_selection(root, &targets.whole, &targets.blocks, &message, amend, signoff)?;
            if !push {
                return Ok(done);
            }
            // A rejected push must not make the commit look as if it failed.
            let pushed = match branch.filter(|_| publish) {
                Some(branch) => backend.remotes(root).and_then(|remotes| {
                    let origin = remotes.iter().find(|remote| remote.name == "origin");
                    match origin.or_else(|| remotes.first()) {
                        Some(remote) => backend.push(root, Some((&remote.name, &branch)), false),
                        None => backend.push(root, None, false),
                    }
                }),
                None => backend.push(root, None, false),
            };
            Ok(match pushed {
                Ok(()) => done,
                Err(error) => format!("{done}. {}", error.user_message()),
            })
        });
        self.committing = started;
    }

    /// Takes back the last commit, keeping its changes, and its message.
    pub(crate) fn undo_commit(&mut self, waker: Option<Waker>) {
        let inbox = self.inbox.clone();
        self.run(waker, tr("Undid the last commit").into(), move |backend, root| {
            let message = backend.undo_commit(root)?;
            inbox.lock().unwrap().undone = Some(message);
            Ok(())
        });
    }

    /// The operation Git is in the middle of, if any.
    pub(crate) fn operation(&self) -> Option<OperationText> {
        operation_text(self.repository()?.repository_state)
    }

    /// Runs a command that changes the repository, one at a time, off the UI
    /// thread; returns whether it started.
    pub(crate) fn run(
        &mut self,
        waker: Option<Waker>,
        done: String,
        command: impl FnOnce(&CliGitBackend, &Path) -> GitResult<()> + Send + 'static,
    ) -> bool {
        self.run_saying(waker, move |backend, root| command(backend, root).map(|()| done))
    }

    /// [`Self::run`] for a command that says itself how it went.
    fn run_saying(
        &mut self,
        waker: Option<Waker>,
        command: impl FnOnce(&CliGitBackend, &Path) -> GitResult<String> + Send + 'static,
    ) -> bool {
        let Some(root) = self.repository().map(|r| r.worktree_root.clone()) else { return false };
        if self.busy {
            return false;
        }
        self.busy = true;
        self.error = None;
        let inbox = self.inbox.clone();
        let control = self.control.clone();
        std::thread::spawn(move || {
            let result = git::service()
                .and_then(|service| service.write(&root, |backend| command(backend, &root)))
                .map_err(|error| error.user_message());
            inbox.lock().unwrap().done = Some(result);
            control.request_refresh();
            if let Some(waker) = waker {
                waker.wake();
            }
        });
        true
    }

    /// The rows of the list, with `still_open` listed as open whether or not
    /// it is.
    pub(crate) fn listed(&self, still_open: Option<&Path>) -> Vec<ChangeRow> {
        if !self.tree {
            return (0..self.entries.len()).map(|entry| ChangeRow::File { entry, depth: 0 }).collect();
        }
        let paths = self.entries.iter().map(|e| e.request.path.as_path());
        tree_rows(paths, &|path| still_open == Some(path) || !self.closed.contains(path))
    }

    pub(crate) fn refresh(&self) {
        self.control.request_refresh();
    }
}

/// Files under their folders, each row naming its file by its place in
/// `paths`.
pub(crate) fn tree_rows<'a>(paths: impl Iterator<Item = &'a Path>, open: &dyn Fn(&Path) -> bool) -> Vec<ChangeRow> {
    let mut root = Folder::default();
    for (entry, path) in paths.enumerate() {
        let names: Vec<String> = path.parent().map_or_else(Vec::new, |parent| {
            parent.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect()
        });
        root.insert(&names, entry);
    }
    let mut rows = Vec::new();
    // One level in, so that the tree reads as the header's own.
    root.list(Path::new(""), 1, &open, &mut rows);
    rows
}

/// The changes as the drawer lists them: conflicts first, then the rest by
/// path, each file once.
fn entries(repository: &RepositorySnapshot) -> Vec<ChangeEntry> {
    let mut entries = repository.change_entries();
    let key = |e: &ChangeEntry| (e.group != ChangeGroup::Conflicts, e.request.path.clone());
    entries.sort_by_key(key);
    entries.dedup_by(|a, b| a.request.path == b.request.path);
    entries
}
