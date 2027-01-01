//! The status poller. It is told what changed, by the application and by its
//! own watcher on the repositories, and reads again only what that could have
//! altered. A timer stays as the fallback for what nobody reports.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use super::discovery::DiscoveredRepository;
use super::service::GitService;
use super::GitBackend as _;
use crate::features::git::commit_selection::Staged;
use crate::features::git::conflict::ConflictRegion;
use crate::features::git::error::GitResult;
use crate::features::git::snapshot::{repository_id, GitStoreSnapshot, PollTarget};
use crate::features::git::types::{comparable_path, ChangeKind, DiffContent, DiffRequest, RepositorySnapshot};

/// How long the watcher's reports are let to settle before they are read.
const QUIET: Duration = Duration::from_millis(150);
/// The longest they are held while more keep coming.
const MOST_HELD: Duration = Duration::from_secs(1);
/// How often everything is read where nothing can be watched: an environment's
/// repository, or a folder the system will not report on.
const UNWATCHED: Duration = Duration::from_secs(2);

/// How much of a repository to read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    /// The status and the sizes of the changes.
    Files,
    /// Those, and tags, worktrees and stashes, which only Git's own directory
    /// tells of.
    All,
}

/// What a reported path means.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Change {
    Repository(PathBuf, Level),
    /// Repositories may have come or gone.
    Everything,
}

#[derive(Debug, Default)]
struct Request {
    target: PollTarget,
    /// Everything is to be read again.
    all: bool,
    repositories: BTreeMap<PathBuf, Level>,
    /// Asked for by the application, and answered at once.
    now: bool,
    /// The first and latest report of the watcher not yet answered.
    seen: Option<(Instant, Instant)>,
    paused: bool,
    /// Counts the writes begun and ended.
    writes: u64,
}

/// One round's work.
#[derive(Debug, Default)]
struct Work {
    target: PollTarget,
    all: bool,
    repositories: BTreeMap<PathBuf, Level>,
    writes: u64,
}

/// What the application tells the poller between rounds.
#[derive(Clone, Debug, Default)]
pub struct PollControl {
    shared: Arc<(Mutex<Request>, Condvar)>,
}

impl PollControl {
    fn lock(&self) -> MutexGuard<'_, Request> {
        self.shared.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Request)) {
        change(&mut self.lock());
        self.shared.1.notify_all();
    }

    /// The folders, open diffs and open files to read for. A change to them
    /// reads only what is new.
    pub fn set_target(&self, target: PollTarget) {
        let mut request = self.lock();
        if request.target != target {
            request.target = target;
            request.now = true;
            self.shared.1.notify_all();
        }
    }

    /// Stop the timer while the window is in the background. What is reported
    /// is still read.
    pub fn set_paused(&self, paused: bool) {
        self.change(|request| request.paused = paused);
    }

    /// Read everything again, even while paused.
    pub fn request_refresh(&self) {
        self.change(|request| (request.all, request.now) = (true, true));
    }

    /// A command that changes a repository is about to run. A round it
    /// overlaps is read again rather than shown.
    pub fn begin_write(&self) {
        self.lock().writes += 1;
    }

    /// The command is over: snapshots counting at least the returned number
    /// of writes show what it did.
    pub fn end_write(&self) -> u64 {
        let mut request = self.lock();
        request.writes += 1;
        (request.all, request.now) = (true, true);
        self.shared.1.notify_all();
        request.writes
    }

    fn note(&self, change: Change) {
        self.change(|request| {
            match change {
                Change::Everything => request.all = true,
                Change::Repository(root, level) => {
                    let held = request.repositories.entry(root).or_insert(level);
                    *held = (*held).max(level);
                }
            }
            let now = Instant::now();
            request.seen = Some((request.seen.map_or(now, |seen| seen.0), now));
        });
    }

    /// The work of the round about to start, which answers what was asked.
    fn begin(&self) -> Work {
        let mut request = self.lock();
        (request.now, request.seen) = (false, None);
        Work {
            target: request.target.clone(),
            all: std::mem::take(&mut request.all),
            repositories: std::mem::take(&mut request.repositories),
            writes: request.writes,
        }
    }

    fn writes(&self) -> u64 {
        self.lock().writes
    }

    /// A round that cannot be shown is to be done again.
    fn again(&self, work: Work) {
        self.change(|request| {
            request.all |= work.all;
            for (root, level) in work.repositories {
                let held = request.repositories.entry(root).or_insert(level);
                *held = (*held).max(level);
            }
            request.now = true;
        });
    }

    /// Sleeps until there is something to read: what the application asked for,
    /// reports that have settled, or `interval` passing. Returns false once
    /// `stopped` is set.
    fn wait(&self, interval: Duration, stopped: &AtomicBool) -> bool {
        let deadline = Instant::now() + interval;
        let mut request = self.lock();
        loop {
            if stopped.load(Ordering::Acquire) {
                return false;
            }
            if request.now {
                return true;
            }
            let now = Instant::now();
            let due = match request.seen {
                Some((first, last)) => Some((last + QUIET).min(first + MOST_HELD)),
                None if request.paused => None,
                None => Some(deadline),
            };
            let signal = &self.shared.1;
            request = match due {
                Some(due) if now >= due => {
                    // The timer reads everything; a report only what it named.
                    request.all |= request.seen.is_none();
                    return true;
                }
                Some(due) => signal.wait_timeout(request, due - now).unwrap_or_else(PoisonError::into_inner).0,
                None => signal.wait(request).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    /// Wake every waiting poller so a stopped one can exit. Taking the lock
    /// orders this after a waiter's `stopped` check.
    pub(super) fn notify(&self) {
        let _request = self.lock();
        self.shared.1.notify_all();
    }
}

/// What the watcher needs to know of a repository to say what a path means.
#[derive(Clone, Debug)]
struct Watched {
    /// As the snapshot spells it.
    root: PathBuf,
    worktree: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
    ignored: Arc<BTreeSet<PathBuf>>,
}

/// Whether a file inside Git's directory says something about the repository.
/// Objects and lock files do not.
fn state_file(inside: &Path) -> bool {
    let parts: Vec<&str> = inside.iter().filter_map(|part| part.to_str()).collect();
    let Some(&first) = parts.first() else { return false };
    if parts.last().is_some_and(|last| last.ends_with(".lock")) {
        return false;
    }
    match first {
        "HEAD" | "index" | "packed-refs" | "config" | "MERGE_HEAD" | "CHERRY_PICK_HEAD" | "REVERT_HEAD"
        | "ORIG_HEAD" | "FETCH_HEAD" | "BISECT_LOG" | "refs" | "rebase-merge" | "rebase-apply" | "sequencer" => true,
        "logs" => parts == ["logs", "refs", "stash"],
        "worktrees" => parts.len() <= 2 || parts[2] == "HEAD",
        _ => false,
    }
}

/// What a change to `path` asks to be read again.
fn classify(known: &[Watched], path: &Path) -> Vec<Change> {
    let path = comparable_path(path);
    let mut inside = false;
    let mut found = Vec::new();
    for repository in known {
        for dir in [&repository.git_dir, &repository.common_dir] {
            let Ok(rest) = path.strip_prefix(dir) else { continue };
            inside = true;
            if rest.as_os_str().is_empty() {
                if !dir.exists() {
                    return vec![Change::Everything];
                }
            } else if state_file(rest) {
                found.push(Change::Repository(repository.root.clone(), Level::All));
                break;
            }
        }
    }
    if inside {
        return found;
    }
    let repository = known
        .iter()
        .filter(|repository| path.starts_with(&repository.worktree))
        .max_by_key(|repository| repository.worktree.components().count());
    let within = repository.and_then(|repository| Some((repository, path.strip_prefix(&repository.worktree).ok()?)));
    if within.is_some_and(|(repository, rest)| rest.ancestors().any(|step| repository.ignored.contains(step))) {
        return Vec::new();
    }
    // The metadata of a repository that is not known yet.
    if path.components().any(|part| part == Component::Normal(".git".as_ref())) {
        let came = path.ends_with(".git") || path.ends_with(".git/HEAD");
        return if came { vec![Change::Everything] } else { Vec::new() };
    }
    match within {
        Some((repository, rest)) if !rest.as_os_str().is_empty() => {
            vec![Change::Repository(repository.root.clone(), Level::Files)]
        }
        _ => Vec::new(),
    }
}

/// The path as the watcher's reports are spelled: resolved, and without the
/// verbatim prefix.
fn resolved(path: &Path) -> PathBuf {
    comparable_path(&super::repo_fs::canonical(path.to_path_buf())).into_owned()
}

/// The watcher on the folders and Git directories of the repositories.
#[derive(Default)]
struct Watch {
    dirs: Vec<PathBuf>,
    known: Arc<Mutex<Vec<Watched>>>,
    watcher: Option<RecommendedWatcher>,
    /// Something here cannot be watched.
    failed: bool,
}

impl Watch {
    fn follow(&mut self, roots: &[PathBuf], repositories: Vec<Watched>, control: &PollControl) {
        let local = |path: &&PathBuf| !super::remote::is_remote(path);
        let mut wanted: Vec<PathBuf> = roots.iter().filter(local).map(|root| resolved(root)).collect();
        for repository in &repositories {
            wanted.extend([repository.git_dir.clone(), repository.common_dir.clone()].iter().filter(local).cloned());
        }
        wanted.retain(|dir| dir.is_dir());
        wanted.sort();
        wanted.dedup();
        // A folder under another is watched with it.
        let mut dirs: Vec<PathBuf> = Vec::new();
        for dir in wanted {
            if !dirs.iter().any(|over| dir.starts_with(over)) {
                dirs.push(dir);
            }
        }
        let elsewhere = roots.iter().any(|root| super::remote::is_remote(root));
        *self.known.lock().unwrap_or_else(PoisonError::into_inner) = repositories;
        if dirs == self.dirs {
            self.failed |= elsewhere;
            return;
        }
        (self.dirs, self.failed, self.watcher) = (dirs, elsewhere, None);
        if self.dirs.is_empty() {
            return;
        }
        let (known, control) = (self.known.clone(), control.clone());
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(event) if event.need_rescan() => control.note(Change::Everything),
            Ok(event) if matches!(event.kind, EventKind::Access(_)) => {}
            Ok(event) => {
                for path in &event.paths {
                    let changes = classify(&known.lock().unwrap_or_else(PoisonError::into_inner), path);
                    changes.into_iter().for_each(|change| control.note(change));
                }
            }
            Err(_) => control.note(Change::Everything),
        });
        let watcher = watcher.and_then(|mut watcher| {
            for dir in &self.dirs {
                watcher.watch(dir, RecursiveMode::Recursive)?;
            }
            Ok(watcher)
        });
        match watcher {
            Ok(watcher) => self.watcher = Some(watcher),
            Err(error) => {
                eprintln!("Git changes cannot be watched ({error}); polling instead");
                self.failed = true;
            }
        }
    }
}

struct Known {
    found: DiscoveredRepository,
    snapshot: Option<RepositorySnapshot>,
    conflicts: BTreeMap<PathBuf, Arc<[ConflictRegion]>>,
    staged: Option<Arc<Staged>>,
}

/// What an open file is compared with, and what it was read at.
struct Base {
    head: Option<String>,
    added: bool,
    text: Option<Arc<str>>,
}

#[derive(Default)]
struct State {
    roots: Vec<PathBuf>,
    looked: bool,
    repositories: BTreeMap<PathBuf, Known>,
    diffs: BTreeMap<DiffRequest, GitResult<DiffContent>>,
    bases: BTreeMap<PathBuf, Base>,
}

impl State {
    fn watched(&self) -> Vec<Watched> {
        self.repositories
            .values()
            .map(|known| Watched {
                root: known.found.worktree_root.clone(),
                worktree: resolved(&known.found.worktree_root),
                git_dir: resolved(&known.found.git_dir),
                common_dir: resolved(&known.found.common_dir),
                ignored: known.snapshot.as_ref().map(|snapshot| snapshot.ignored.clone()).unwrap_or_default(),
            })
            .collect()
    }

    fn round(&mut self, service: &GitService, work: &Work) -> GitResult<GitStoreSnapshot> {
        let generation = service.next_generation();
        let _ = super::remote::take_problem();
        let roots = &work.target.roots;
        if work.all || !self.looked || *roots != self.roots {
            let found = service.backend().discover(roots)?;
            let mut before = std::mem::take(&mut self.repositories);
            for found in found {
                let root = found.worktree_root.clone();
                let mut known = before.remove(&root).unwrap_or_else(|| Known {
                    found: found.clone(),
                    snapshot: None,
                    conflicts: BTreeMap::new(),
                    staged: None,
                });
                known.found = found;
                self.repositories.insert(root, known);
            }
            (self.roots, self.looked) = (roots.clone(), true);
        }

        let mut read = BTreeSet::new();
        let mut lost = Vec::new();
        for (root, known) in &mut self.repositories {
            let level = match &known.snapshot {
                Some(_) if !work.all => work.repositories.get(root).copied(),
                _ => Some(Level::All),
            };
            let Some(level) = level else { continue };
            let id = repository_id(root);
            let keep = known.snapshot.as_ref().filter(|_| level == Level::Files);
            match service.backend().status_keeping(&known.found, id, generation, keep) {
                Ok(snapshot) => {
                    known.conflicts = service.unmerged_conflicts(&snapshot);
                    known.staged = service.staged(&snapshot);
                    known.snapshot = Some(snapshot);
                    read.insert(root.clone());
                }
                // An environment repository that cannot be read leaves the others be.
                Err(error) if super::remote::is_remote(root) => {
                    super::remote::report_problem(error);
                    lost.push(root.clone());
                }
                Err(error) => return Err(error),
            }
        }
        lost.iter().for_each(|root| drop(self.repositories.remove(root)));

        let mut snapshot = service.empty_snapshot(generation);
        snapshot.writes = work.writes;
        snapshot.last_error = super::remote::take_problem();
        let repositories: BTreeMap<_, _> = self
            .repositories
            .values()
            .filter_map(|known| known.snapshot.clone())
            .map(|repository| (repository.id, repository))
            .collect();
        snapshot.repositories = Arc::new(repositories);
        // By the root the repository is listed under, which is not always the
        // one it was found at.
        let staged = self
            .repositories
            .values()
            .filter_map(|known| Some((known.snapshot.as_ref()?.worktree_root.clone(), known.staged.clone()?)));
        snapshot.staged = Arc::new(staged.collect());
        snapshot.choose_active_for_path(None);

        // Open diffs: those of a repository that was read again, and new ones.
        self.diffs.retain(|request, _| work.target.diffs.contains(request));
        for request in &work.target.diffs {
            let root = comparable_path(&request.repository_root);
            let stale = read.iter().any(|held| comparable_path(held) == root)
                || (work.all && !self.repositories.keys().any(|held| comparable_path(held) == root));
            if stale || !self.diffs.contains_key(request) {
                let content = service.refresh_diff(request, &snapshot);
                self.diffs.insert(request.clone(), content);
            }
        }
        snapshot.diffs = Arc::new(self.diffs.clone());

        let mut conflicts: BTreeMap<PathBuf, Arc<[ConflictRegion]>> =
            self.repositories.values().flat_map(|known| known.conflicts.clone()).collect();
        let mut bases = BTreeMap::new();
        self.bases.retain(|path, _| work.target.open.contains(path));
        for path in &work.target.open {
            let Some(repository) = snapshot.repository_for_path(path) else {
                self.bases.remove(path);
                continue;
            };
            let Some(relative) = repository.relative_path(path).filter(|rest| !rest.as_os_str().is_empty()) else {
                continue;
            };
            // The editor looks a file up by the path it opened it with.
            if let Some(regions) = conflicts.get(&repository.worktree_root.join(&relative)).cloned() {
                conflicts.insert(path.clone(), regions);
            }
            let state = repository.files.get(&relative);
            let added = state.is_some_and(|state| matches!(state.index, ChangeKind::Added | ChangeKind::Renamed));
            let held = self.bases.get(path).is_some_and(|base| base.head == repository.head_oid && base.added == added);
            if !held {
                let text = service.base_of(&repository.worktree_root, &relative, path).or_else(|| added.then(|| "".into()));
                self.bases.insert(path.clone(), Base { head: repository.head_oid.clone(), added, text });
            }
            if let Some(text) = &self.bases[path].text {
                bases.insert(path.clone(), text.clone());
            }
        }
        snapshot.conflicts = Arc::new(conflicts);
        snapshot.bases = Arc::new(bases);
        Ok(snapshot)
    }
}

/// Reads for `control` until stopped, publishing what each round finds.
pub(crate) fn run(
    service: &GitService,
    control: &PollControl,
    stopped: &AtomicBool,
    interval: Duration,
    publish: &impl Fn(GitResult<GitStoreSnapshot>),
) {
    let mut state = State::default();
    let mut watch = Watch::default();
    let mut previous: Option<GitStoreSnapshot> = None;
    let mut show = |result: GitResult<GitStoreSnapshot>| {
        publish(result.map(|mut snapshot| {
            snapshot.prepare_for_ui(previous.as_ref());
            previous = Some(snapshot.clone());
            snapshot
        }))
    };
    // A quick look first, so that the panel does not wait for nested
    // repositories, untracked files and diffs.
    let first = control.begin();
    let mut quick = service.refresh_fast(&first.target.roots, None);
    if let Ok(snapshot) = &mut quick {
        snapshot.writes = first.writes;
        // The first list is ticked as staged already, not corrected after.
        let staged = snapshot
            .repositories
            .values()
            .filter_map(|repository| Some((repository.worktree_root.clone(), service.staged(repository)?)));
        snapshot.staged = Arc::new(staged.collect());
        // Watched from here on, so that nothing slips past the full read.
        let repositories = snapshot
            .repositories
            .values()
            .map(|repository| Watched {
                root: repository.worktree_root.clone(),
                worktree: resolved(&repository.worktree_root),
                git_dir: resolved(&repository.git_dir),
                common_dir: resolved(&repository.common_dir),
                ignored: Arc::default(),
            })
            .collect();
        watch.follow(&first.target.roots, repositories, control);
    }
    if stopped.load(Ordering::Acquire) {
        return;
    }
    show(quick);
    control.request_refresh();
    loop {
        let every = if watch.failed { interval.min(UNWATCHED) } else { interval };
        if !control.wait(every, stopped) {
            break;
        }
        let work = control.begin();
        let result = state.round(service, &work);
        // A stopped poller's folders are stale; its result must not land.
        if stopped.load(Ordering::Acquire) {
            break;
        }
        if control.writes() != work.writes {
            control.again(work);
            continue;
        }
        watch.follow(&work.target.roots, state.watched(), control);
        show(result);
    }
}

#[cfg(test)]
mod tests;
