//! Looking through the files of the workspace, on a thread of its own.

use super::find::Options;
use super::kit::Field;
use crate::features::search::model::{SearchKey, SearchModel};
use crate::features::search::{service, Request, Results};
use crate::infrastructure::search_filesystem::SearchFilesystem;
use loog_render::Waker;
use loog_workspace_api::ResourceRef;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) const FILE_ROW: f32 = 24.0;
pub(crate) const MATCH_ROW: f32 = 20.0;
/// The share of the sidebar the open section takes until it is dragged.
const DEFAULT_SHARE: f32 = 1.0 / 3.0;

/// A row of the list: a file, or one match in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Row {
    File(usize),
    Match(usize, usize),
}

impl Row {
    pub(crate) fn height(self) -> f32 {
        match self {
            Row::File(_) => FILE_ROW,
            Row::Match(..) => MATCH_ROW,
        }
    }
}

pub(crate) struct Search {
    pub(crate) query: Field,
    pub(crate) replacement: Field,
    pub(crate) include: Field,
    pub(crate) exclude: Field,
    pub(crate) options: Options,
    pub(crate) replace_open: bool,
    pub(crate) filters_open: bool,
    /// Whether the files passed over are counted out.
    pub(crate) details_open: bool,
    pub(crate) model: SearchModel,
    /// Files whose matches are folded away.
    collapsed: HashSet<ResourceRef>,
    /// The file opening or closing, and whether it is closing. Its matches stay
    /// listed until it has shut.
    turning: Option<(ResourceRef, bool)>,
    pub(crate) rows: Vec<Row>,
    /// The chosen match: its file and its place among the file's.
    pub(crate) selected: Option<(ResourceRef, usize)>,
    pub(crate) scroll: f32,
    /// How tall the list was when last drawn.
    pub(crate) viewport: f32,
    /// The share of the sidebar the section takes.
    pub(crate) share: f32,
    /// Raised to search again for the same thing.
    pub(crate) refresh: u64,
    /// Stops the search that is running.
    cancel: Arc<AtomicBool>,
    /// The newest results the thread has published and not yet taken.
    incoming: Arc<Mutex<Option<Result<Results, String>>>>,
}

impl Default for Search {
    fn default() -> Search {
        Search {
            query: Field::default(),
            replacement: Field::default(),
            include: Field::default(),
            exclude: Field::default(),
            options: Options::default(),
            replace_open: false,
            filters_open: false,
            details_open: false,
            model: SearchModel::default(),
            collapsed: HashSet::new(),
            turning: None,
            rows: Vec::new(),
            selected: None,
            scroll: 0.0,
            viewport: 0.0,
            share: DEFAULT_SHARE,
            refresh: 0,
            cancel: Arc::default(),
            incoming: Arc::default(),
        }
    }
}

impl Search {
    pub(crate) fn results(&self) -> &Arc<Results> {
        &self.model.status().results
    }

    pub(crate) fn spec(&self) -> crate::features::search::SearchSpec {
        let mut spec = self.options.spec(self.query.text());
        spec.include = self.include.text().into();
        spec.exclude = self.exclude.text().into();
        spec
    }

    /// Whether what `key` describes is not what was last searched.
    pub(crate) fn stale(&self, key: &SearchKey) -> bool {
        self.model.status().applied_key.as_ref() != Some(key)
    }

    /// Searches for what `key` describes. The matches of the same query stay
    /// in place while they are looked for again.
    pub(crate) fn start(&mut self, key: SearchKey, request: Request, waker: Option<Waker>) {
        self.stop();
        let begun = self.model.begin(key);
        if !begun.retained {
            self.selected = None;
            self.scroll = 0.0;
            self.rebuild();
        }
        if !begun.running {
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
            self.apply(Err(error.to_string()));
        }
    }

    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        // The old thread keeps its own flag and mailbox.
        self.cancel = Arc::default();
        self.incoming = Arc::default();
    }

    /// Stops the running search and keeps what it found. Whether one ran.
    pub(crate) fn halt(&mut self) -> bool {
        let halted = self.model.cancel();
        if halted {
            self.stop();
        }
        halted
    }

    /// Forgets the query and what it found.
    pub(crate) fn clear(&mut self) {
        self.stop();
        self.model.clear();
        self.query.set("");
        self.selected = None;
        self.scroll = 0.0;
        self.details_open = false;
        self.collapsed.clear();
        self.turning = None;
        self.rows.clear();
    }

    /// Takes what the thread has published; whether there was anything.
    pub(crate) fn take(&mut self) -> bool {
        let found = self.incoming.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(found) = found else { return false };
        self.apply(found);
        true
    }

    fn apply(&mut self, found: Result<Results, String>) {
        let status = self.model.status();
        let (generation, Some(key)) = (status.generation, status.applied_key.clone()) else { return };
        if self.model.apply(generation, &key, &key, false, found).replaced {
            let gone = self.selected.is_some() && self.chosen().is_none();
            if gone {
                self.selected = None;
            }
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        self.rows.clear();
        for (file, matches) in self.model.status().results.files.iter().enumerate() {
            self.rows.push(Row::File(file));
            let shutting = self.turning.as_ref().is_some_and(|(path, closing)| *closing && *path == matches.path);
            if !self.collapsed.contains(&matches.path) || shutting {
                self.rows.extend((0..matches.matches.len()).map(|index| Row::Match(file, index)));
            }
        }
    }

    pub(crate) fn expanded(&self, file: usize) -> bool {
        self.results().files.get(file).is_some_and(|file| !self.collapsed.contains(&file.path))
    }

    pub(crate) fn toggle_file(&mut self, file: usize) {
        let Some(path) = self.results().files.get(file).map(|file| file.path.clone()) else { return };
        let closing = !self.collapsed.remove(&path);
        if closing {
            self.collapsed.insert(path.clone());
        }
        self.turning = Some((path, closing));
        self.rebuild();
    }

    /// The rows of the file opening or closing: the first, how many, and
    /// which way.
    pub(crate) fn turning(&self) -> Option<(usize, usize, &ResourceRef, bool)> {
        let (path, closing) = self.turning.as_ref()?;
        let file = self.results().files.iter().position(|file| file.path == *path)?;
        let first = self.rows.iter().position(|row| *row == Row::File(file))? + 1;
        let count = self.rows[first..].iter().take_while(|row| matches!(row, Row::Match(..))).count();
        Some((first, count, path, *closing))
    }

    /// The fold has arrived.
    pub(crate) fn settle(&mut self) {
        if self.turning.take().is_some() {
            self.rebuild();
        }
    }

    /// Folds every file, or opens them all when all are folded.
    pub(crate) fn toggle_all(&mut self) {
        self.turning = None;
        let results = self.results().clone();
        if results.files.iter().all(|file| self.collapsed.contains(&file.path)) {
            self.collapsed.clear();
        } else {
            self.collapsed.extend(results.files.iter().map(|file| file.path.clone()));
        }
        self.rebuild();
    }

    /// The row of the chosen match, when it shows.
    pub(crate) fn chosen(&self) -> Option<usize> {
        let (path, index) = self.selected.as_ref()?;
        let results = self.results();
        let file = results.files.iter().position(|file| &file.path == path)?;
        if *index >= results.files[file].matches.len() {
            return None;
        }
        // A folded file still holds its chosen match.
        self.rows.iter().position(|row| *row == Row::Match(file, *index)).or(
            self.rows.iter().position(|row| *row == Row::File(file)),
        )
    }

    pub(crate) fn choose(&mut self, row: usize) {
        if let Some(&Row::Match(file, index)) = self.rows.get(row) {
            if let Some(file) = self.results().files.get(file) {
                self.selected = Some((file.path.clone(), index));
            }
        }
    }

    /// Moves to the match `by` places on among those that show, and scrolls to
    /// it. With none chosen it starts at the first, or the last going up.
    pub(crate) fn step(&mut self, by: isize) -> Option<usize> {
        let matches: Vec<usize> = (0..self.rows.len()).filter(|&row| matches!(self.rows[row], Row::Match(..))).collect();
        let last = matches.len().checked_sub(1)?;
        let chosen = self.chosen();
        let next = match matches.iter().position(|&row| Some(row) == chosen) {
            Some(at) => at.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        let row = matches[next];
        self.choose(row);
        self.reveal(row);
        Some(row)
    }

    fn reveal(&mut self, row: usize) {
        let top: f32 = self.rows[..row].iter().map(|row| row.height()).sum();
        let height = self.viewport.max(MATCH_ROW);
        self.scroll = self.scroll.min(top).max(top + self.rows[row].height() - height).max(0.0);
    }

    /// The file a row is in, and the match it stands for.
    pub(crate) fn target(&self, row: usize) -> Option<(PathBuf, Option<std::ops::Range<usize>>)> {
        let (file, found) = match *self.rows.get(row)? {
            Row::File(file) => (file, None),
            Row::Match(file, index) => (file, Some(index)),
        };
        let file = self.results().files.get(file)?;
        let range = found.and_then(|index| file.matches.get(index)).map(|m| m.range.clone());
        Some((file.path.local_path()?.to_path_buf(), range))
    }
}
