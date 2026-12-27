//! What Source Control knows: the repository being watched, the files chosen
//! for the next commit and the diff being read.

use super::kit::Field;
use crate::features::git::diff_document::DiffDocument;
use crate::features::git::{
    ChangeEntry, ChangeGroup, DiffRequest, GitResult, GitStoreSnapshot, RepositorySnapshot,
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
    /// Files left out of the next commit.
    pub(crate) skipped: BTreeSet<PathBuf>,
    pub(crate) message: Field,
    pub(crate) selected: Option<usize>,
    pub(crate) scroll: f32,
    pub(crate) error: Option<String>,
    /// A command is running.
    pub(crate) busy: bool,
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
        self.skipped.clear();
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
                let path = previous.map(|entry| entry.request.path.clone());
                self.entries = self.repository().map_or_else(Vec::new, |r| r.change_entries());
                self.selected =
                    path.and_then(|path| self.entries.iter().position(|e| e.request.path == path));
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
        match done? {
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

    /// The files the next commit takes.
    fn chosen(&self) -> Vec<PathBuf> {
        self.entries
            .iter()
            .filter(|e| e.group != ChangeGroup::Conflicts)
            .map(|e| e.request.path.clone())
            .filter(|path| !self.skipped.contains(path))
            .collect()
    }

    pub(crate) fn commit(&mut self, waker: Option<Waker>) {
        let message = self.message.text().trim().to_owned();
        let whole = self.chosen();
        if message.is_empty() {
            self.error = Some("先写提交说明".into());
            return;
        }
        if whole.is_empty() {
            self.error = Some("没有选中要提交的文件".into());
            return;
        }
        let done = format!("已提交 {} 个文件", whole.len());
        let started = self.run(waker, done, move |backend, root| {
            backend.commit_selection(root, &whole, &[], &message, false, false).map(drop)
        });
        if started {
            self.message.set("");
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
