//! Looking through the files of the folder, on a thread of its own.

use crate::features::localization::{tr, tr_with};
use super::find::Options;
use super::kit::Field;
use crate::features::search::{service, FileMatches, Request, Results};
use crate::infrastructure::search_filesystem::SearchFilesystem;
use loog_render::Waker;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// A row of the list: a file, or one match in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Row {
    File(usize),
    Match(usize, usize),
}

#[derive(Default)]
pub(crate) struct Search {
    pub(crate) query: Field,
    pub(crate) replacement: Field,
    pub(crate) options: Options,
    pub(crate) results: Results,
    pub(crate) rows: Vec<Row>,
    pub(crate) selected: usize,
    pub(crate) scroll: f32,
    pub(crate) problem: Option<String>,
    /// Stops the search that is running.
    cancel: Arc<AtomicBool>,
    /// The newest results the thread has published and not yet taken.
    incoming: Arc<Mutex<Option<Result<Results, String>>>>,
}

impl Search {
    /// Starts over with what the field says.
    pub(crate) fn start(&mut self, request: Request, waker: Option<Waker>) {
        self.stop();
        self.results = Results::default();
        self.rows.clear();
        self.selected = 0;
        self.scroll = 0.0;
        self.problem = None;
        if request.spec.query.is_empty() {
            return;
        }
        let cancel = self.cancel.clone();
        let incoming = self.incoming.clone();
        let publish = move |found: Result<Results, String>| {
            *incoming.lock().unwrap_or_else(|e| e.into_inner()) = Some(found);
            if let Some(waker) = &waker {
                waker.wake();
            }
        };
        let spawned = std::thread::Builder::new().name("search".into()).spawn(move || {
            let ran = service::run(&SearchFilesystem, request, &cancel, |results| {
                if !cancel.load(Ordering::Relaxed) {
                    publish(Ok(results));
                }
            });
            if let Err(error) = ran {
                publish(Err(error));
            }
        });
        if let Err(error) = spawned {
            self.problem = Some(error.to_string());
        }
    }

    pub(crate) fn stop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        // The old thread keeps its own flag and mailbox.
        self.cancel = Arc::default();
        self.incoming = Arc::default();
    }

    /// Takes what the thread has published; whether there was anything.
    pub(crate) fn take(&mut self) -> bool {
        let found = self.incoming.lock().unwrap_or_else(|e| e.into_inner()).take();
        match found {
            Some(Ok(results)) => self.results = results,
            Some(Err(error)) => self.problem = Some(error),
            None => return false,
        }
        self.rows = rows(&self.results.files);
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        true
    }

    /// The file a row is in, and the match it stands for.
    pub(crate) fn target(&self, row: usize) -> Option<(PathBuf, Option<std::ops::Range<usize>>)> {
        let (file, found) = match *self.rows.get(row)? {
            Row::File(file) => (file, None),
            Row::Match(file, index) => (file, Some(index)),
        };
        let file = self.results.files.get(file)?;
        let range = found.and_then(|index| file.matches.get(index)).map(|m| m.range.clone());
        Some((file.path.local_path()?.to_path_buf(), range))
    }

    pub(crate) fn summary(&self) -> String {
        let results = &self.results;
        if self.query.text().is_empty() {
            return String::new();
        }
        let mut text = tr_with("{matches} results in {files} files", &[("matches", &results.matches.to_string()), ("files", &results.files.len().to_string())]);
        if results.limit_hit {
            text.push_str(tr(" (only some are listed)"));
        }
        if !results.complete {
            text.push_str("…");
        }
        text
    }
}

fn rows(files: &[Arc<FileMatches>]) -> Vec<Row> {
    let mut rows = Vec::new();
    for (file, matches) in files.iter().enumerate() {
        rows.push(Row::File(file));
        rows.extend((0..matches.matches.len()).map(|index| Row::Match(file, index)));
    }
    rows
}
