//! Find and replace in a text too large to match whole. Nothing is counted: matches are looked
//! for from the caret on, beside the interface, and only those on the lines shown are marked.
use super::editor_find_scan::{Hit, Scan};
use super::state::AppState;
use crate::domain::identity::FileId;
use crate::features::search::stream::ByteSource;
use crate::features::search::{Matcher, SearchSpec};
use crate::ui::editor::find::{Answer, Found, Outcome};
use lgui::prelude::UiRect;
use loog_editor_core::text::{PieceText, TextBuffer};
use std::io;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A text over this many bytes is not matched whole.
pub(super) const MAX_WHOLE_BYTES: usize = 4 * 1024 * 1024;
/// How much of the lines shown is looked at to mark matches.
const MARK_BYTES: usize = 2 * 1024 * 1024;
/// Matches marked in the lines shown.
const MARK_LIMIT: usize = 5_000;

pub(super) fn is_large(buffer: &TextBuffer) -> bool {
    buffer.is_file_backed() || buffer.len() > MAX_WHOLE_BYTES
}

/// The text of a buffer, to be read from another thread.
enum Text {
    Pieces(PieceText),
    Memory(Arc<String>),
}

impl ByteSource for Text {
    fn len(&self) -> usize {
        match self {
            Text::Pieces(pieces) => pieces.len(),
            Text::Memory(text) => text.len(),
        }
    }
    fn read(&self, range: Range<usize>) -> io::Result<Vec<u8>> {
        match self {
            Text::Pieces(pieces) => pieces.read(range),
            Text::Memory(text) => text
                .as_bytes()
                .get(range)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "Past the text")),
        }
    }
}

fn text_of(buffer: &TextBuffer) -> Text {
    match buffer.file_pieces() {
        Some(pieces) => Text::Pieces(pieces),
        None => Text::Memory(buffer.text_snapshot()),
    }
}

/// What a search is asked to find.
pub(super) enum Kind {
    /// The first match that starts at or after `from`.
    Next {
        from: usize,
        skip_empty_at: Option<usize>,
    },
    /// The last match that ends at or before `before`.
    Previous {
        before: usize,
        skip_empty_at: Option<usize>,
    },
    /// Every match, with what the template makes of it.
    ReplaceAll(String),
}

fn run(spec: &SearchSpec, text: &Text, kind: &Kind, cancel: &AtomicBool) -> Result<Answer, String> {
    let matcher = Matcher::new(spec)?;
    let scan = Scan {
        matcher: &matcher,
        source: text,
        cancel,
    };
    let failed = |error: io::Error| format!("Could not search the file: {error}");
    match kind {
        Kind::Next {
            from,
            skip_empty_at,
        } => scan
            .next(*from, *skip_empty_at)
            .map(Answer::Match)
            .map_err(failed),
        Kind::Previous {
            before,
            skip_empty_at,
        } => scan
            .previous(*before, *skip_empty_at)
            .map(Answer::Match)
            .map_err(failed),
        Kind::ReplaceAll(template) => scan
            .replacements(template)
            .map(Answer::Replacements)
            .map_err(failed),
    }
}

/// Starts a search of the active document. It runs beside the interface when the box has said
/// how to be told the answer, and here, before returning, when it has not.
pub(super) fn start(app: &mut AppState, spec: SearchSpec, kind: Kind, rect: UiRect) {
    let Some(document) = app.workspace.active_document() else {
        return;
    };
    let Some(buffer) = app.workspace.documents.get(&document).map(|d| &d.buffer) else {
        return;
    };
    let (text, version) = (text_of(buffer), buffer.version());
    let find = &app.editor.find;
    let query = (
        find.query.text().to_owned(),
        find.case_sensitive,
        find.whole_word,
        find.regex,
    );
    let background = find.background.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut running = background.cancel.lock().unwrap();
        running.store(true, Ordering::Relaxed);
        *running = cancel.clone();
    }
    let generation = background.generation.fetch_add(1, Ordering::AcqRel) + 1;
    *background.missed.lock().unwrap() = None;
    background.searching.store(true, Ordering::Release);
    let work = {
        let query = query.clone();
        move || Outcome {
            generation,
            document,
            version,
            query,
            result: run(&spec, &text, &kind, &cancel),
        }
    };
    let wake = background.wake.lock().unwrap().clone();
    let Some(wake) = wake else {
        let outcome = work();
        deliver(app, outcome, rect);
        return;
    };
    let delivery = background.clone();
    let spawned = std::thread::Builder::new()
        .name("loog-find".into())
        .spawn(move || {
            let outcome = work();
            *delivery.outcome.lock().unwrap() = Some(outcome);
            wake();
        });
    if let Err(error) = spawned {
        background.searching.store(false, Ordering::Release);
        app.show_error(format!("Could not search the file: {error}"));
    }
}

/// Takes the answer a search left, if there is one still wanted.
pub(super) fn take(app: &mut AppState, rect: UiRect) {
    let outcome = app.editor.find.background.outcome.lock().unwrap().take();
    if let Some(outcome) = outcome {
        deliver(app, outcome, rect);
    }
}

fn deliver(app: &mut AppState, outcome: Outcome, rect: UiRect) {
    let background = app.editor.find.background.clone();
    // A newer search is running: its answer is the one that counts.
    if outcome.generation != background.generation.load(Ordering::Acquire) {
        return;
    }
    background.searching.store(false, Ordering::Release);
    let current = app
        .workspace
        .documents
        .get(&outcome.document)
        .map(|document| document.buffer.version());
    if current != Some(outcome.version) || app.workspace.active_document() != Some(outcome.document)
    {
        return;
    }
    match outcome.result {
        Err(message) => app.show_error(message),
        Ok(Answer::Match(Some(range))) => super::editor_find::select(app, range, rect),
        Ok(Answer::Match(None)) => {
            *background.missed.lock().unwrap() =
                Some((outcome.document, outcome.version, outcome.query));
        }
        Ok(Answer::Replacements(changes)) => {
            super::editor_find::apply_replacements(app, changes, rect);
        }
    }
}

/// Whether the last search of a large text found nothing in this version of the document.
pub(super) fn missed(
    app: &AppState,
    document: FileId,
    version: u64,
    query: &(String, bool, bool, bool),
) -> bool {
    app.editor
        .find
        .background
        .missed
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|miss| miss.0 == document && miss.1 == version && miss.2 == *query)
}

pub(super) fn searching(app: &AppState) -> bool {
    app.editor.find.background.searching.load(Ordering::Acquire)
}

/// The matches on the lines `first..last` of a large text, to mark them.
pub(super) fn marks(
    found: &Found,
    spec: &SearchSpec,
    buffer: &TextBuffer,
    lines: &Range<usize>,
) -> Vec<Range<usize>> {
    let last = lines.end.saturating_sub(1).min(buffer.line_count() - 1);
    let top = buffer.line_start(lines.start.min(last));
    let mut bottom = buffer.line_end(last).min(top + MARK_BYTES);
    // A cut must not fall inside a character.
    while bottom > top && !is_boundary(buffer, bottom) {
        bottom -= 1;
    }
    let window = top..bottom;
    let mut cached = found.visible.lock().unwrap();
    if let Some((known, ranges)) = cached.as_ref()
        && *known == window
    {
        return ranges.clone();
    }
    let ranges = match Matcher::new(spec) {
        Ok(matcher) => matcher
            .matches(
                &buffer.slice(window.clone()),
                &AtomicBool::new(false),
                MARK_LIMIT,
            )
            .into_iter()
            .map(|hit| top + hit.range.start..top + hit.range.end)
            .collect(),
        Err(_) => Vec::new(),
    };
    *cached = Some((window, ranges.clone()));
    ranges
}

fn is_boundary(buffer: &TextBuffer, at: usize) -> bool {
    match buffer.file_pieces() {
        Some(pieces) => pieces.is_char_boundary(at),
        None => buffer.text().is_char_boundary(at),
    }
}

/// Replaces the selected match if it is one, then moves on; otherwise only moves on.
pub(super) fn replace_current(app: &mut AppState, spec: &SearchSpec, rect: UiRect) {
    let Some(at) = super::editor_find::selection(app) else {
        return;
    };
    let template = app.editor.find.replace.text().to_owned();
    let Some(buffer) = app
        .workspace
        .active_document()
        .and_then(|id| app.workspace.documents.get(&id))
        .map(|document| &document.buffer)
    else {
        return;
    };
    let text = text_of(buffer);
    let never = AtomicBool::new(false);
    let replacement = Matcher::new(spec).ok().and_then(|matcher| {
        let scan = Scan {
            matcher: &matcher,
            source: &text,
            cancel: &never,
        };
        let (start, line) = scan.line(at.start).ok()?;
        let local = at.start.checked_sub(start)?..at.end.checked_sub(start)?;
        if local.end > line.len() {
            return None;
        }
        matcher.replacement(&line, &local, &template)
    });
    let Some(new) = replacement else {
        super::editor_find::step(app, 1, rect);
        return;
    };
    let replaced = app.workspace.active_editor_mut().is_some_and(|mut editor| {
        editor
            .replace(at, &new, loog_editor_core::text::EditKind::Other)
            .is_ok()
    });
    if replaced {
        super::editor_find::step(app, 1, rect);
    } else {
        app.show_error("This file is read-only");
    }
}

/// Where a search for the match after or before the selection starts.
pub(super) fn from_selection(selection: &Hit, direction: isize, typing: bool) -> Kind {
    let empty = selection.is_empty().then_some(selection.start);
    if direction >= 0 {
        Kind::Next {
            from: if typing {
                selection.start
            } else {
                selection.end
            },
            skip_empty_at: if typing { None } else { empty },
        }
    } else {
        Kind::Previous {
            before: selection.start,
            skip_empty_at: empty,
        }
    }
}
