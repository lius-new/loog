//! What Source Control knows: the repository being watched, the files chosen
//! for the next commit and the diff being read.

use crate::features::localization::{tr, tr_with};
use super::kit::Field;
use crate::features::git::diff_document::DiffDocument;
use crate::features::git::{
    ChangeEntry, ChangeGroup, ChangeKind, DiffContent, DiffRequest, DiffTarget, GitResult, GitStoreSnapshot, RepositorySnapshot,
};
use crate::infrastructure::git::{self, CliGitBackend, PollControl, PollingHandle};
use loog_render::Waker;
use std::collections::BTreeSet;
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
    diff: Option<(DiffRequest, Result<Box<DiffDocument>, String>)>,
}

#[derive(Default)]
pub(crate) struct Git {
    control: PollControl,
    polling: Option<PollingHandle>,
    inbox: Arc<Mutex<Inbox>>,
    pub(crate) snapshot: Option<GitStoreSnapshot>,
    pub(crate) entries: Vec<ChangeEntry>,
    /// The next commit replaces the last one.
    pub(crate) amend: bool,
    /// The groups of changes shut in the drawer.
    pub(crate) folded: BTreeSet<ChangeGroup>,
    pub(crate) message: Field,
    pub(crate) selected: Option<usize>,
    pub(crate) scroll: f32,
    pub(crate) error: Option<String>,
    /// A command is running.
    pub(crate) busy: bool,
    /// Counts the commands that have ended, so that what they changed is read again.
    pub(crate) finished: u64,
    /// The diff shown over the panes.
    pub(crate) diff: Option<Diff>,
}

pub(crate) struct Diff {
    pub(crate) request: DiffRequest,
    /// `None` while Git is reading it.
    pub(crate) document: Option<Result<Box<DiffDocument>, String>>,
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
        self.diff = None;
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

    pub(crate) fn repository(&self) -> Option<&RepositorySnapshot> {
        self.snapshot.as_ref()?.active()
    }

    /// Takes in what arrived; returns what a finished command has to say.
    pub(crate) fn take(&mut self) -> Option<String> {
        let (status, done, diff) = {
            let mut inbox = self.inbox.lock().unwrap();
            (inbox.status.take(), inbox.done.take(), inbox.diff.take())
        };
        match status {
            Some(Ok(snapshot)) => {
                self.snapshot = Some(snapshot);
                let previous = self.selected.and_then(|at| self.entries.get(at));
                let kept = previous.map(|entry| (entry.request.path.clone(), entry.group));
                self.entries = self.repository().map_or_else(Vec::new, entries);
                self.selected = kept.and_then(|(path, group)| {
                    let same = |e: &ChangeEntry| e.request.path == path;
                    let exact = self.entries.iter().position(|e| same(e) && e.group == group);
                    exact.or_else(|| self.entries.iter().position(same))
                });
                self.error = None;
            }
            Some(Err(error)) => self.error = Some(error.user_message()),
            None => {}
        }
        if let Some((request, document)) = diff {
            if let Some(shown) = self.diff.as_mut().filter(|shown| shown.request == request) {
                shown.document = Some(document);
            }
        }
        let done = done?;
        self.finished += 1;
        match done {
            Ok(message) => {
                self.busy = false;
                self.error = None;
                Some(message)
            }
            Err(error) => {
                self.busy = false;
                self.error = Some(error);
                None
            }
        }
    }

    /// Reads the diff of one entry off the UI thread.
    pub(crate) fn show(&mut self, entry: usize, waker: Option<Waker>) {
        let Some(request) = self.entries.get(entry).map(|e| e.request.clone()) else { return };
        let Some(snapshot) = self.snapshot.clone() else { return };
        self.selected = Some(entry);
        self.diff = Some(Diff { request: request.clone(), document: None, scroll: 0.0 });
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let document = git::service()
                .and_then(|service| service.refresh_diff(&request, &snapshot))
                .map(|content| Box::new(DiffDocument::from_content(request.clone(), content)))
                .map_err(|error| error.user_message());
            inbox.lock().unwrap().diff = Some((request, document));
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }

    /// Reads what one commit did to one file.
    pub(crate) fn show_commit(&mut self, root: PathBuf, oid: String, path: PathBuf, waker: Option<Waker>) {
        let request = DiffRequest { repository_root: root.clone(), path: path.clone(), target: DiffTarget::Commit };
        self.diff = Some(Diff { request: request.clone(), document: None, scroll: 0.0 });
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let document = git::service()
                .and_then(|service| service.backend().commit_diff(&root, &oid, &[path], None))
                .map(|diff| Box::new(DiffDocument::from_content(request.clone(), DiffContent::Unified(diff))))
                .map_err(|error| error.user_message());
            inbox.lock().unwrap().diff = Some((request, document));
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }

    /// Commits what is staged; amending may keep the last message.
    pub(crate) fn commit(&mut self, waker: Option<Waker>) {
        let message = self.message.text().trim().to_owned();
        let amend = self.amend;
        let staged = self.entries.iter().filter(|e| e.group == ChangeGroup::Staged).count();
        if staged == 0 && !amend {
            self.error = Some(tr("Stage the files to commit first").into());
            return;
        }
        if message.is_empty() && !amend {
            self.error = Some(tr("Write a commit message first").into());
            return;
        }
        let done = if amend {
            tr("Amended the commit").into()
        } else {
            tr_with("Committed {count} files", &[("count", &staged.to_string())])
        };
        let started = self.run(waker, done, move |backend, root| {
            backend.commit(root, &message, amend, false).map(drop)
        });
        if started {
            self.message.set("");
            self.amend = false;
        }
    }

    /// Runs a command that changes the repository, one at a time, off the UI
    /// thread; returns whether it started.
    pub(crate) fn run(
        &mut self,
        waker: Option<Waker>,
        done: String,
        command: impl FnOnce(&CliGitBackend, &Path) -> GitResult<()> + Send + 'static,
    ) -> bool {
        let Some(root) = self.repository().map(|r| r.worktree_root.clone()) else { return false };
        if self.busy {
            return false;
        }
        self.busy = true;
        self.error = None;
        self.diff = None;
        let inbox = self.inbox.clone();
        let control = self.control.clone();
        std::thread::spawn(move || {
            let result = git::service()
                .and_then(|service| service.write(&root, |backend| command(backend, &root)))
                .map(|()| done)
                .map_err(|error| error.user_message());
            inbox.lock().unwrap().done = Some(result);
            control.request_refresh();
            if let Some(waker) = waker {
                waker.wake();
            }
        });
        true
    }

    pub(crate) fn refresh(&self) {
        self.control.request_refresh();
    }
}

/// The changes as the drawer lists them: conflicts, what is staged, then what
/// is not. A file staged and changed again is in both.
fn entries(repository: &RepositorySnapshot) -> Vec<ChangeEntry> {
    let mut entries = Vec::new();
    for group in [ChangeGroup::Conflicts, ChangeGroup::Staged, ChangeGroup::Unstaged] {
        for (path, file) in repository.files.iter() {
            let conflicted = file.conflict.is_some();
            let (taken, target, group) = match group {
                ChangeGroup::Conflicts => (conflicted, DiffTarget::HeadToWorktree, group),
                ChangeGroup::Staged => {
                    let staged = !matches!(file.index, ChangeKind::Unmodified | ChangeKind::Untracked);
                    (!conflicted && staged, DiffTarget::HeadToIndex, group)
                }
                _ => {
                    let group = if file.worktree == ChangeKind::Untracked { ChangeGroup::Untracked } else { group };
                    let changed = file.worktree != ChangeKind::Unmodified;
                    (!conflicted && changed, DiffTarget::IndexToWorktree, group)
                }
            };
            if taken {
                let request = DiffRequest {
                    repository_root: repository.worktree_root.clone(),
                    path: path.clone(),
                    target,
                };
                entries.push(ChangeEntry { request, group });
            }
        }
    }
    entries
}
