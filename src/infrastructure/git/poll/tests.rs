use super::*;
use crate::infrastructure::git::backend::tests::repository;
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};

fn known(worktree: &str, ignored: &[&str]) -> Watched {
    let worktree = PathBuf::from(worktree);
    Watched {
        root: worktree.clone(),
        git_dir: worktree.join(".git"),
        common_dir: worktree.join(".git"),
        worktree,
        ignored: Arc::new(ignored.iter().map(PathBuf::from).collect()),
    }
}

#[test]
fn a_reported_path_asks_for_what_it_could_have_changed() {
    let repositories = [known("/w", &["target"]), known("/w/nested", &[])];
    let of = |path: &str| classify(&repositories, Path::new(path));
    let files = |root: &str| vec![Change::Repository(root.into(), Level::Files)];
    let all = |root: &str| vec![Change::Repository(root.into(), Level::All)];

    assert_eq!(of("/w/src/main.rs"), files("/w"));
    assert_eq!(of("/w/nested/a.txt"), files("/w/nested"));
    assert_eq!(of("/w/target/debug/app"), vec![]);
    assert_eq!(of("/elsewhere/a.txt"), vec![]);
    for state in ["HEAD", "index", "packed-refs", "refs/heads/main", "logs/refs/stash"] {
        assert_eq!(of(&format!("/w/.git/{state}")), all("/w"), "{state}");
    }
    for noise in ["objects/ab/cdef", "index.lock", "refs/heads/main.lock", "logs/HEAD", "COMMIT_EDITMSG"] {
        assert_eq!(of(&format!("/w/.git/{noise}")), vec![], "{noise}");
    }
    // A repository made after the folders were read.
    assert_eq!(of("/w/added/.git"), vec![Change::Everything]);
    assert_eq!(of("/w/added/.git/HEAD"), vec![Change::Everything]);
    assert_eq!(of("/w/added/.git/objects/ab"), vec![]);
}

#[test]
fn waiting_ends_for_what_was_asked_and_not_for_the_timer_while_paused() {
    let control = PollControl::default();
    let stopped = Arc::new(AtomicBool::new(false));
    control.set_paused(true);
    let waiter = {
        let (control, stopped) = (control.clone(), stopped.clone());
        thread::spawn(move || control.wait(Duration::from_millis(1), &stopped))
    };
    thread::sleep(Duration::from_millis(50));
    assert!(!waiter.is_finished(), "the timer ran while paused");
    control.note(Change::Repository("/w".into(), Level::Files));
    assert!(waiter.join().unwrap(), "a report is read even while paused");
    assert_eq!(control.begin().repositories.len(), 1);

    control.begin_write();
    let after = control.end_write();
    assert!(control.wait(Duration::from_secs(60), &stopped), "a write is read at once");
    let work = control.begin();
    assert!(work.all && work.writes == after);

    stopped.store(true, Ordering::Release);
    assert!(!control.wait(Duration::from_secs(60), &stopped));
}

struct Poller {
    control: PollControl,
    stopped: Arc<AtomicBool>,
    found: Receiver<GitStoreSnapshot>,
    thread: Option<JoinHandle<()>>,
}

impl Poller {
    /// Polls with a timer too long to matter, so what arrives was reported.
    fn over(backend: super::super::CliGitBackend, target: PollTarget) -> Self {
        let (control, stopped) = (PollControl::default(), Arc::new(AtomicBool::new(false)));
        control.set_target(target);
        let (send, found) = mpsc::channel();
        let thread = {
            let (control, stopped) = (control.clone(), stopped.clone());
            thread::spawn(move || {
                let service = GitService::new(backend);
                run(&service, &control, &stopped, Duration::from_secs(600), &|result| {
                    let _ = send.send(result.unwrap());
                });
            })
        };
        Self { control, stopped, found, thread: Some(thread) }
    }

    fn until(&self, what: &str, done: impl Fn(&GitStoreSnapshot) -> bool) -> GitStoreSnapshot {
        let limit = Instant::now() + Duration::from_secs(30);
        loop {
            let left = limit.saturating_duration_since(Instant::now());
            let snapshot = self.found.recv_timeout(left).unwrap_or_else(|_| panic!("nothing showed {what}"));
            if done(&snapshot) {
                return snapshot;
            }
        }
    }

    /// Takes what is published until nothing more comes for a while.
    fn settle(&self) -> Vec<GitStoreSnapshot> {
        std::iter::from_fn(|| self.found.recv_timeout(Duration::from_secs(2)).ok()).collect()
    }
}

impl Drop for Poller {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.control.notify();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn shown(snapshot: &GitStoreSnapshot) -> Option<&RepositorySnapshot> {
    snapshot.repositories.values().next()
}

fn holds(snapshot: &GitStoreSnapshot, path: &str) -> bool {
    shown(snapshot).is_some_and(|repository| repository.files.contains_key(Path::new(path)))
}

#[test]
fn changes_made_outside_are_read_when_they_are_reported() {
    let Some((root, backend)) = repository() else { return };
    let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
    write(".gitignore", "out/\n");
    write("a.txt", "one\n");
    backend.stage(&root, &[".gitignore".into(), "a.txt".into()]).unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    std::fs::create_dir(root.join("out")).unwrap();
    write("out/first", "x");

    let target = PollTarget { roots: vec![root.clone()], diffs: Vec::new(), open: vec![root.join("a.txt")] };
    let outside = backend.clone();
    let poller = Poller::over(backend, target.clone());
    poller.until("the start", |snapshot| !snapshot.bases.is_empty());
    let quiet = poller.settle();
    assert!(quiet.len() <= 2, "reading must not report itself: {}", quiet.len());

    write("a.txt", "one\ntwo\n");
    let changed = poller.until("an outside edit", |snapshot| holds(snapshot, "a.txt"));
    assert_eq!(changed.bases.values().next().map(|base| base.as_ref()), Some("one\n"));

    poller.settle();
    write("out/second", "y");
    assert!(poller.settle().is_empty(), "an ignored folder asks for nothing");

    for step in 0..40 {
        write("a.txt", &format!("one\n{step}\n"));
        thread::sleep(Duration::from_millis(5));
    }
    let rounds = poller.settle().len();
    assert!(rounds <= 6, "a burst of writes is read a few times, not {rounds}");

    outside.stage(&root, &["a.txt".into()]).unwrap();
    outside.commit(&root, "second", false, false).unwrap();
    let committed = poller.until("an outside commit", |snapshot| !holds(snapshot, "a.txt"));
    let head = shown(&committed).unwrap().head_oid.clone();
    outside.create_branch(&root, "topic", None).unwrap();
    poller.until("an outside branch switch", |snapshot| {
        shown(snapshot).is_some_and(|r| r.head == crate::features::git::HeadState::Branch("topic".into()) && r.head_oid == head)
    });

    // Looking at another file reads that file, and leaves the repository be.
    poller.settle();
    let generation = |snapshot: &GitStoreSnapshot| shown(snapshot).map(|r| r.generation);
    write(".gitignore", "out/\n#\n");
    let before = generation(&poller.until("an edit", |snapshot| holds(snapshot, ".gitignore")));
    poller.settle();
    poller.control.set_target(PollTarget { open: vec![root.join(".gitignore")], ..target });
    let looked = poller.until("the other file", |snapshot| snapshot.bases.keys().any(|path| path.ends_with(".gitignore")));
    assert_eq!(generation(&looked), before);
}
