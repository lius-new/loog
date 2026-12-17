//! A dense prefix index built on the existing syntax worker in bounded slices.

use super::{Entry, MAX_SCAN, Rules, State, advance_line};
use crate::domain::document::DocumentStamp;
use std::{
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

// Do not prime the small slices used for file-backed documents. Limiting work
// to the synchronous scan horizon also keeps every indexed state exact.
const MIN_BYTES: usize = 512 << 10;
const MARK_EVERY: usize = 2 << 10;
const SLICE_BYTES: usize = 32 << 10;
const EDIT_IDLE: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(super) struct Index {
    marks: Vec<(usize, State)>,
    pending: Weak<()>,
    complete: bool,
    idle_at: Option<Instant>,
}

impl Index {
    pub(super) fn before(&self, start: usize) -> Option<(usize, State)> {
        let count = self.marks.partition_point(|(offset, _)| *offset <= start);
        self.marks[..count].last().copied()
    }

    pub(super) fn begin(&mut self, stamp: DocumentStamp, entry: &Entry) -> Option<Build> {
        if self.complete
            || self.pending.strong_count() > 0
            || self.idle_at.is_some_and(|at| Instant::now() < at)
        {
            return None;
        }
        let length = entry.text.upgrade()?.len();
        if !(MIN_BYTES..=MAX_SCAN).contains(&length) {
            return None;
        }
        let (position, state) = self
            .marks
            .last()
            .copied()
            .unwrap_or_else(|| (0, State::start(entry.rules.family)));
        let ticket = Arc::new(());
        self.pending = Arc::downgrade(&ticket);
        Some(Build {
            stamp,
            ticket,
            text: entry.text.clone(),
            rules: entry.rules.clone(),
            position,
            state,
            last_mark: position,
        })
    }

    pub(super) fn accepts(&self, stamp: DocumentStamp, entry: &Entry, build: &Build) -> bool {
        build.stamp == stamp
            && Weak::ptr_eq(&entry.text, &build.text)
            && self.pending.as_ptr() == Arc::as_ptr(&build.ticket)
    }

    pub(super) fn extend(&mut self, slice: Slice) {
        self.marks.extend(slice.marks);
        self.complete = slice.complete;
    }

    /// Even a metadata-only change invalidates the in-flight request's stamp.
    /// Text edits additionally discard the suffix and pause indexing for typing.
    pub(super) fn revise(&mut self, prefix: Option<usize>) {
        self.pending = Weak::new();
        if let Some(end) = prefix {
            self.marks
                .truncate(self.marks.partition_point(|(at, _)| *at <= end));
            self.complete = false;
            self.idle_at = Some(Instant::now() + EDIT_IDLE);
        }
    }
}

/// Holds no strong text reference between slices. The shared cache is not
/// locked while the scanner reads a slice.
pub(crate) struct Build {
    pub(super) stamp: DocumentStamp,
    ticket: Arc<()>,
    text: Weak<String>,
    rules: Arc<Rules>,
    position: usize,
    state: State,
    last_mark: usize,
}

impl Build {
    pub(crate) fn slice(&mut self) -> Option<Slice> {
        let text = self.text.upgrade()?;
        let limit = (self.position + SLICE_BYTES).min(text.len());
        let mut marks = Vec::new();
        while self.position < limit {
            self.position = advance_line(&text, self.position, &self.rules, &mut self.state);
            if self.position - self.last_mark >= MARK_EVERY {
                marks.push((self.position, self.state));
                self.last_mark = self.position;
            }
        }
        Some(Slice {
            marks,
            complete: self.position == text.len(),
        })
    }
}

pub(crate) struct Slice {
    marks: Vec<(usize, State)>,
    pub(crate) complete: bool,
}
