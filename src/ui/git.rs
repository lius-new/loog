//! What Source Control knows: the repository being watched, what the next
//! commit takes and the diff being read.

use crate::features::localization::{tr, tr_with};
use super::kit::Field;
use crate::features::git::commit_selection::{CommitChoice, CommitSelection, CommitTargets, Staged};
use crate::features::git::diff_document::DiffDocument;
use crate::features::git::diff_selection::DiffSelection;
use crate::features::git::operation::{operation_text, OperationText};
use crate::features::git::types::comparable_path;
use crate::features::git::{
    PollTarget,
    ChangeEntry, ChangeGroup, DiffRequest, GitResult, GitStoreSnapshot, HeadState,
    RepositorySnapshot,
};
use super::diff_loading::{self, DiffLoad, ReadDiff};
use crate::features::git::error::GitError;
use crate::features::git::types::{ResetMode, Undo};
use crate::infrastructure::git::command::record_commands;
use crate::infrastructure::git::{self, CliGitBackend, PollControl, PollingHandle};
use loog_render::{Rect, Waker};
use crate::domain::identity::ViewId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often everything is read without anything having been reported.
const INTERVAL: Duration = Duration::from_secs(10);

/// What a repository's part of the panel is left as while another is shown.
#[derive(Default)]
struct Panel {
    message: Field,
    amend: bool,
    choices: CommitSelection,
    picked: BTreeSet<PathBuf>,
    anchor: Option<PathBuf>,
    selected: Option<PathBuf>,
    scroll: f32,
    closed: BTreeSet<PathBuf>,
    shut: bool,
    error: Option<String>,
}

/// Changes left out of the list while a command takes them away, so that the
/// press is answered at once. What a scan then finds replaces this.
struct Hidden {
    root: PathBuf,
    /// The commit that was checked out when the command started.
    head: Option<String>,
    /// `None` is every change.
    paths: Option<BTreeSet<PathBuf>>,
    /// The scan that has seen the command's end.
    until: Option<u64>,
}

impl Hidden {
    fn holds(&self, path: &Path) -> bool {
        self.paths.as_ref().is_none_or(|paths| paths.contains(path))
    }
}

/// How a command ended: what to say and how to take it back, or why it failed.
type Ran = Result<(String, Option<Undo>), GitError>;

/// What a commit's message can start from: the user's recent messages and the
/// repository's template.
pub(crate) struct Starts {
    pub(crate) recent: Vec<String>,
    pub(crate) template: Option<String>,
}

/// The repository, and the commit it was on, that something was read for.
type Stamp = (PathBuf, Option<String>);

/// What other threads have to say since the last look.
#[derive(Default)]
struct Inbox {
    status: Option<GitResult<GitStoreSnapshot>>,
    starts: Option<(Stamp, GitResult<Starts>)>,
    /// How a command ended: what to say, or why it failed, and the writes
    /// counted once it had.
    done: Option<(Ran, u64, Vec<String>)>,
    diffs: Vec<ReadDiff>,
    /// The message of a commit that was just undone.
    undone: Option<String>,
    /// Wakes the window for what the poller finds.
    waker: Option<Waker>,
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
    /// The root of the repository shown, as the snapshot spells it.
    current: Option<PathBuf>,
    /// What each of the other repositories was left as.
    kept: HashMap<PathBuf, Panel>,
    /// The tab the shown repository last followed, and its repository.
    pub(crate) followed_front: Option<(ViewId, Option<PathBuf>)>,
    /// The changes a command is taking away.
    hidden: Option<Hidden>,
    /// The repository of the running command.
    running: Option<PathBuf>,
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
    pub(crate) failure: Option<GitError>,
    /// The running command is a commit: its message goes once it succeeds.
    committing: bool,
    /// Counts the commands that have ended, so that what they changed is read again.
    pub(crate) finished: u64,
    /// What has been done, newest first.
    pub(crate) operations: Vec<Operation>,
    /// The commands run since they were last taken.
    pub(crate) ran: Vec<String>,
    /// An operation just done that can be undone, to offer that once.
    pub(crate) offer: Option<u64>,
    /// The running command takes back this operation and those after it.
    undoing: Option<(PathBuf, u64)>,
    /// Counts the operations remembered.
    made: u64,
    /// The list of a commit's files, shown while its diff is read.
    pub(crate) commit: CommitList,
    /// The diff tabs that are open.
    pub(crate) views: HashMap<ViewId, DiffView>,
    /// Diffs are read side by side.
    pub(crate) split: bool,
    /// Diffs leave changes of spacing out, and nothing is chosen from them.
    pub(crate) ignore_space: bool,
    /// The next commit runs no hooks.
    pub(crate) skip_hooks: bool,
    /// The share of the old side of a side-by-side diff.
    pub(crate) ratio: f32,
    /// The sides of a split diff light up together under the pointer.
    pub(crate) link: bool,
    /// Counts the reads of diffs.
    pub(crate) reads: u64,
    /// Read ahead, as each takes a run of Git too long to wait for on a press.
    pub(crate) starts: Option<(Stamp, GitResult<Starts>)>,
    /// What is being read of them.
    starting: Option<Stamp>,
    /// The button whose menu waits for them.
    pub(crate) starts_wanted: Option<Rect>,
}

impl Default for Git {
    fn default() -> Self {
        Self {
            fresh: false,
            current: None,
            kept: HashMap::new(),
            followed_front: None,
            hidden: None,
            running: None,
            control: PollControl::default(),
            followed: PollTarget::default(),
            polling: None,
            inbox: Arc::default(),
            snapshot: None,
            entries: Vec::new(),
            amend: false,
            signoff: false,
            ignore_space: false,
            skip_hooks: false,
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
            operations: Vec::new(),
            ran: Vec::new(),
            offer: None,
            undoing: None,
            made: 0,
            views: HashMap::new(),
            commit: CommitList::default(),
            split: false,
            ratio: 0.5,
            link: true,
            reads: 0,
            starts: None,
            starting: None,
            starts_wanted: None,
        }
    }
}

mod operations;

pub(crate) use operations::{moving_head, Operation};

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
    /// Watches the repositories of the workspace's folders. Those that stay
    /// keep what was read and what was written in them.
    pub(crate) fn watch(&mut self, roots: Vec<PathBuf>, waker: Option<Waker>) {
        if roots.is_empty() {
            return self.forget();
        }
        self.followed.roots = roots;
        self.control.set_target(self.followed.clone());
        // Folders opened before the window was up started the poller with
        // nothing to wake: it reads the waker afresh each time, and what is
        // already waiting is announced as soon as there is one.
        if let Some(waker) = waker {
            let mut inbox = self.inbox.lock().unwrap();
            let waiting = inbox.waker.is_none() && inbox.status.is_some();
            inbox.waker = Some(waker.clone());
            drop(inbox);
            if waiting {
                waker.wake();
            }
        }
        if self.polling.is_some() {
            return;
        }
        let inbox = self.inbox.clone();
        self.polling = Some(git::start_polling(self.control.clone(), INTERVAL, move |result| {
            let waker = {
                let mut inbox = inbox.lock().unwrap();
                inbox.status = Some(result);
                inbox.waker.clone()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        }));
    }

    /// Drops everything about repositories, keeping how they are looked at.
    fn forget(&mut self) {
        let (tree, split, link, ratio, signoff) = (self.tree, self.split, self.link, self.ratio, self.signoff);
        let ignore_space = self.ignore_space;
        *self = Self { tree, split, link, ratio, signoff, ignore_space, ..Self::default() };
    }

    /// The files on screen, whose text is compared with what was committed.
    pub(crate) fn follow_open(&mut self, open: Vec<PathBuf>) {
        if self.followed.open != open {
            self.followed.open = open;
            self.control.set_target(self.followed.clone());
        }
    }

    /// The repository that is shown.
    pub(crate) fn repository(&self) -> Option<&RepositorySnapshot> {
        let snapshot = self.snapshot.as_ref()?;
        self.current
            .as_deref()
            .and_then(|root| snapshot.repositories.values().find(|repository| repository.worktree_root == root))
            .or_else(|| self.repositories().into_iter().next())
    }

    /// Every repository, in the order of the folders that hold them.
    pub(crate) fn repositories(&self) -> Vec<&RepositorySnapshot> {
        let Some(snapshot) = &self.snapshot else { return Vec::new() };
        let mut all: Vec<&RepositorySnapshot> = snapshot.repositories.values().collect();
        let folder = |repository: &RepositorySnapshot| {
            let root = comparable_path(&repository.worktree_root);
            self.followed.roots.iter().position(|folder| {
                let folder = comparable_path(folder);
                root.starts_with(&folder) || folder.starts_with(&root)
            })
        };
        all.sort_by_key(|repository| (folder(repository), repository.worktree_root.clone()));
        all
    }

    /// The root of the repository holding `path`, the innermost where they nest.
    pub(crate) fn root_of(&self, path: &Path) -> Option<PathBuf> {
        Some(self.snapshot.as_ref()?.repository_for_path(path)?.worktree_root.clone())
    }

    /// Shows the repository at `root`, putting away what belongs to the one
    /// shown before. Returns whether another one is shown now.
    pub(crate) fn choose(&mut self, root: &Path) -> bool {
        let wanted = comparable_path(root);
        let found = self
            .repositories()
            .into_iter()
            .find(|repository| comparable_path(&repository.worktree_root) == wanted)
            .map(|repository| repository.worktree_root.clone());
        let Some(root) = found else { return false };
        if self.current.as_ref() == Some(&root) {
            return false;
        }
        if let Some(before) = self.current.take() {
            let panel = Panel {
                message: std::mem::take(&mut self.message),
                amend: std::mem::take(&mut self.amend),
                choices: std::mem::take(&mut self.choices),
                picked: std::mem::take(&mut self.picked),
                anchor: self.anchor.take(),
                selected: self.selected.and_then(|at| self.entries.get(at)).map(|entry| entry.request.path.clone()),
                scroll: std::mem::take(&mut self.scroll),
                closed: std::mem::take(&mut self.closed),
                shut: std::mem::take(&mut self.shut),
                error: self.error.take(),
            };
            self.kept.insert(before, panel);
        }
        let panel = self.kept.remove(&root).unwrap_or_default();
        self.message = panel.message;
        (self.amend, self.choices, self.picked, self.anchor) = (panel.amend, panel.choices, panel.picked, panel.anchor);
        (self.scroll, self.closed, self.shut, self.error) = (panel.scroll, panel.closed, panel.shut, panel.error);
        self.current = Some(root);
        (self.turning, self.selected) = (None, None);
        self.rows.clear();
        self.list(panel.selected);
        self.keep_starts();
        true
    }

    fn stamp(&self) -> Option<Stamp> {
        self.repository().map(|repository| (repository.worktree_root.clone(), repository.head_oid.clone()))
    }

    /// The commit starts of the repository shown, as it is now; `None` while
    /// they are still to be read.
    pub(crate) fn starts(&self) -> Option<&GitResult<Starts>> {
        let stamp = self.stamp()?;
        self.starts.as_ref().filter(|read| read.0 == stamp).map(|read| &read.1)
    }

    /// Reads them unless what is held, or on its way, is still for this commit.
    fn keep_starts(&mut self) {
        let Some(stamp) = self.stamp() else { return };
        if self.starts.as_ref().is_none_or(|read| read.0 != stamp) && self.starting.as_ref() != Some(&stamp) {
            self.read_starts();
        }
    }

    /// Reads them on another thread, and wakes the window with them.
    pub(crate) fn read_starts(&mut self) {
        let Some(stamp) = self.stamp() else { return };
        self.starting = Some(stamp.clone());
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let read = git::service().and_then(|service| {
                let backend = service.backend();
                let recent = backend.recent_messages(&stamp.0, 6)?;
                Ok(Starts { recent, template: backend.commit_template(&stamp.0)? })
            });
            let waker = {
                let mut inbox = inbox.lock().unwrap();
                inbox.starts = Some((stamp, read));
                inbox.waker.clone()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }

    /// What the next commit of the repository at `root` takes.
    pub(crate) fn choices_of(&self, root: &Path) -> Option<&CommitSelection> {
        let wanted = comparable_path(root);
        if self.repository().is_some_and(|shown| comparable_path(&shown.worktree_root) == wanted) {
            return Some(&self.choices);
        }
        self.kept.iter().find(|(held, _)| comparable_path(held) == wanted).map(|(_, panel)| &panel.choices)
    }

    /// Lists the changes of the shown repository, with `selected` marked.
    fn list(&mut self, selected: Option<PathBuf>) {
        let staged = self.repository().and_then(|shown| self.staged_in(&shown.worktree_root));
        self.choices.mirror(staged);
        let hidden = self.hidden.as_ref();
        let shown = self.repository();
        let mut listed = shown.map_or_else(Vec::new, entries);
        if let Some(hidden) = hidden.filter(|hidden| shown.is_some_and(|shown| shown.worktree_root == hidden.root)) {
            listed.retain(|entry| !hidden.holds(&entry.request.path));
        }
        self.entries = listed;
        self.selected = selected.and_then(|path| self.entries.iter().position(|e| e.request.path == path));
        let paths: BTreeSet<&Path> = self.entries.iter().map(|e| e.request.path.as_path()).collect();
        self.picked.retain(|path| paths.contains(path.as_path()));
    }

    /// What is staged in the repository at `root`.
    fn staged_in(&self, root: &Path) -> Option<Arc<Staged>> {
        self.snapshot.as_ref()?.staged.get(root).cloned()
    }

    fn selected_path(&self) -> Option<PathBuf> {
        Some(self.entries.get(self.selected?)?.request.path.clone())
    }

    /// Takes `paths`, or with `None` every change, out of the list while the
    /// command just started is taking them.
    pub(crate) fn hide(&mut self, paths: Option<BTreeSet<PathBuf>>) {
        let Some(repository) = self.repository() else { return };
        let (root, head) = (repository.worktree_root.clone(), repository.head_oid.clone());
        self.hidden = Some(Hidden { root, head, paths, until: None });
        let selected = self.selected_path();
        self.list(selected);
    }

    pub(crate) fn set_paused(&self, paused: bool) {
        self.control.set_paused(paused);
    }

    /// Takes in what arrived; returns what a finished command has to say.
    pub(crate) fn take(&mut self) -> Option<String> {
        let (status, done, undone, starts) = {
            let mut inbox = self.inbox.lock().unwrap();
            (inbox.status.take(), inbox.done.take(), inbox.undone.take(), inbox.starts.take())
        };
        if let Some(read) = starts {
            self.starting = None;
            self.starts = Some(read);
        }
        if let Some(message) = undone {
            let field = match &self.running {
                Some(root) if self.current.as_ref() != Some(root) => &mut self.kept.entry(root.clone()).or_default().message,
                _ => &mut self.message,
            };
            if field.text().is_empty() {
                field.set(&message);
            }
        }
        match status {
            Some(Ok(snapshot)) => {
                let selected = self.selected_path();
                // What a command hid is shown as it is once a scan has seen
                // the command's end, or the commit it made.
                let seen = self.hidden.as_ref().is_some_and(|hidden| {
                    hidden.until.is_some_and(|until| snapshot.writes >= until)
                        || snapshot
                            .repositories
                            .values()
                            .any(|r| r.worktree_root == hidden.root && r.head_oid != hidden.head)
                });
                if seen {
                    self.hidden = None;
                }
                self.snapshot = Some(snapshot);
                self.fresh = true;
                self.error = None;
                // The ones put away follow their index too.
                let snapshot = &self.snapshot;
                for (root, panel) in &mut self.kept {
                    panel.choices.mirror(snapshot.as_ref().and_then(|all| all.staged.get(root).cloned()));
                }
                let shown = self.repository().map(|repository| repository.worktree_root.clone());
                match (&shown, &self.current) {
                    // The first scan, or the shown repository has gone.
                    (Some(root), current) if current.as_ref() != Some(root) => {
                        let root = root.clone();
                        self.current = None;
                        self.choose(&root);
                    }
                    _ => self.list(selected),
                }
                self.keep_starts();
            }
            Some(Err(error)) => self.error = Some(error.user_message()),
            None => {}
        }
        let (done, writes, commands) = done?;
        let changed = !commands.is_empty();
        let pushed = commands.iter().any(|line| line.split_whitespace().nth(1) == Some("push"));
        self.ran.extend(commands);
        self.finished += 1;
        self.busy = false;
        let committing = std::mem::take(&mut self.committing);
        let ran_in = self.running.take();
        let elsewhere = ran_in.clone().filter(|root| self.current.as_ref() != Some(root));
        match done {
            Ok((message, undo)) => {
                self.syncing = None;
                if self.undoing.is_some() {
                    self.forget_undone();
                } else if let Some(root) = ran_in.filter(|_| changed) {
                    self.remember(message.clone(), root, undo, pushed);
                }
                if let Some(hidden) = &mut self.hidden {
                    hidden.until = Some(writes);
                }
                // The scan of its end may already be in.
                if self.snapshot.as_ref().is_some_and(|snapshot| snapshot.writes >= writes) && self.hidden.take().is_some() {
                    let selected = self.selected_path();
                    self.list(selected);
                }
                match elsewhere.and_then(|root| self.kept.get_mut(&root)) {
                    Some(panel) => {
                        if committing {
                            panel.message.set("");
                            panel.amend = false;
                            panel.choices.clear();
                        }
                        panel.error = None;
                    }
                    None => {
                        if committing {
                            self.message.set("");
                            self.amend = false;
                            self.choices.clear();
                        }
                        self.error = None;
                    }
                }
                Some(message)
            }
            Err(error) => {
                self.undoing = None;
                // What was to be taken away is still there.
                if self.hidden.take().is_some() {
                    let selected = self.selected_path();
                    self.list(selected);
                }
                self.failure = Some(error.clone());
                let error = error.user_message();
                match elsewhere {
                    Some(root) => self.kept.entry(root).or_default().error = Some(error),
                    None => self.error = Some(error),
                }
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
        let skip_hooks = std::mem::take(&mut self.skip_hooks);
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
        let whole: BTreeSet<PathBuf> = targets.whole.iter().cloned().collect();
        let started = self.run_saying(waker, move |backend, root| {
            let backend = &backend.skipping_hooks(skip_hooks);
            // The commit is taken back with its changes staged.
            let undo = moving_head(backend, root, ResetMode::Soft, None, || {
                backend.commit_selection(root, &targets.whole, &targets.blocks, &message, amend, signoff).map(drop)
            })?;
            if !push {
                return Ok((done, undo));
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
                // What has been sent is not taken back here.
                Ok(()) => (done, None),
                Err(error) => (format!("{done}. {}", error.user_message()), undo),
            })
        });
        self.committing = started;
        if started {
            self.hide(Some(whole));
        }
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
        self.run_saying(waker, move |backend, root| command(backend, root).map(|()| (done, None)))
    }

    /// [`Self::run`] for a command that says how it is taken back.
    pub(crate) fn run_undoable(
        &mut self,
        waker: Option<Waker>,
        done: String,
        command: impl FnOnce(&CliGitBackend, &Path) -> GitResult<Option<Undo>> + Send + 'static,
    ) -> bool {
        self.run_saying(waker, move |backend, root| command(backend, root).map(|undo| (done, undo)))
    }

    /// [`Self::run`] for a command that says itself how it went.
    fn run_saying(
        &mut self,
        waker: Option<Waker>,
        command: impl FnOnce(&CliGitBackend, &Path) -> GitResult<(String, Option<Undo>)> + Send + 'static,
    ) -> bool {
        let Some(root) = self.repository().map(|r| r.worktree_root.clone()) else { return false };
        if self.busy {
            return false;
        }
        self.busy = true;
        self.error = None;
        self.running = Some(root.clone());
        let inbox = self.inbox.clone();
        let control = self.control.clone();
        control.begin_write();
        std::thread::spawn(move || {
            let (result, commands) = record_commands(|| {
                git::service()
                    .and_then(|service| service.write(&root, |backend| command(backend, &root)))
            });
            let writes = control.end_write();
            inbox.lock().unwrap().done = Some((result, writes, commands));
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
