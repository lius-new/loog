//! Folding belongs to views; ranges and asynchronous results belong to documents.
use crate::app::{context::AppContext, state::AppState};
use crate::domain::{
    document::DocumentStamp,
    identity::{FileId, ViewId},
    workspace_session::SavedFold,
};
use crate::features::language_service::{reply, request::Feature};
use crate::features::providers::{RequestHandle, RequestSpec};
use loog_editor_core::text::TextBuffer;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

mod indent;

/// Where the ranges of an answer came from; a later answer of a lower one never replaces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    /// An answer with nothing in it.
    Nothing,
    /// The indentation of the text, which needs no tree or server.
    Indent,
    Server,
    /// The current syntax tree.
    Syntax,
}
#[derive(Clone)]
struct Available {
    stamp: DocumentStamp,
    ranges: Arc<[Range<usize>]>,
    source: Source,
}
/// The indentation scan of one version of a document's text.
#[derive(Clone)]
struct IndentJob {
    stamp: DocumentStamp,
    /// Dropped once the scan is no longer wanted; `None` when it has run.
    timer: Option<Arc<super::ui_timer::Timer>>,
}
#[derive(Clone)]
struct Collapsed {
    stamp: DocumentStamp,
    ranges: BTreeMap<usize, usize>,
}
#[derive(Clone, Copy)]
pub enum FoldAction {
    Fold,
    Unfold,
    FoldAll,
    UnfoldAll,
    /// Fold the lines the selections cover. It needs no syntax tree or server.
    FoldSelection,
    /// Fold these lines, first and last inclusive (Vim's `zf` with a motion).
    FoldLines {
        first: usize,
        last: usize,
    },
}
#[derive(Clone)]
struct Intent {
    view: ViewId,
    generation: u64,
    cursor: usize,
    action: FoldAction,
}
#[derive(Clone)]
struct Pending {
    stamp: DocumentStamp,
    handle: Option<Arc<RequestHandle>>,
    timer: Option<Arc<super::ui_timer::Timer>>,
    intent: Option<Intent>,
}
type Providers = Vec<(u64, u64, u64)>;
#[derive(Clone, Default)]
pub struct State {
    available: HashMap<FileId, Available>,
    /// The last answer for a document whose text has changed since, moved along with the
    /// edits. It only keeps the fold arrows on screen until the next answer arrives; every
    /// decision about what can be folded still reads `available`.
    retained: HashMap<FileId, Available>,
    views: HashMap<ViewId, Collapsed>,
    pending: HashMap<FileId, Pending>,
    seen: HashMap<FileId, (DocumentStamp, Providers)>,
    /// The documents whose indentation is being, or has been, read for their current text.
    indent: HashMap<FileId, IndentJob>,
    /// Folds of a restored session, waiting for their file's text to be read.
    restoring: HashMap<ViewId, Vec<SavedFold>>,
    /// The folds each view with some had when `sync` last looked, and its file.
    last: HashMap<ViewId, (PathBuf, Vec<SavedFold>)>,
    /// The folds of views that were closed, by file, oldest first, for a view that opens
    /// the file again.
    closed: Vec<(PathBuf, Vec<SavedFold>)>,
    /// The views `sync` has seen, to tell one that has just opened from one that was there.
    known: HashSet<ViewId>,
    /// What `saved` last answered for a view, so the session is not fingerprinted again
    /// on every frame: the text and folds it was made for, and the answer.
    printed: Arc<Mutex<HashMap<ViewId, Printed>>>,
}
/// The text and folds a session answer was made for, and the answer.
type Printed = (DocumentStamp, Vec<(usize, usize)>, Vec<SavedFold>);
/// A short fingerprint of a line: its length and its first bytes.
fn line_print(buffer: &TextBuffer, line: usize) -> u64 {
    let range = buffer.line_range(line);
    let mut end = range.end.min(range.start + 256);
    while end > range.start && !buffer.is_grapheme_boundary(end) {
        end -= 1;
    }
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ range.len() as u64;
    for byte in buffer.slice(range.start..end).bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
/// Whether a saved fold still fits the text: it covers whole lines and begins and ends
/// with the lines it was made on.
fn still_fits(buffer: &TextBuffer, fold: &SavedFold) -> bool {
    if fold.start >= fold.end || fold.end > buffer.len() {
        return false;
    }
    let (first, last) = (buffer.line_of(fold.start), buffer.line_of(fold.end - 1));
    last > first
        && buffer.line_start(first) == fold.start
        && (fold.end == buffer.len() || buffer.line_start(buffer.line_of(fold.end)) == fold.end)
        && line_print(buffer, first) == fold.head
        && line_print(buffer, last) == fold.tail
}
/// The collapsed folds of a view as the session remembers them.
pub fn saved(app: &AppState, view: ViewId) -> Vec<SavedFold> {
    let folding = &app.editor.editing.folding;
    if let Some(waiting) = folding.restoring.get(&view) {
        return waiting.clone();
    }
    let Some(id) = app.workspace.view_document(view) else {
        return Vec::new();
    };
    let Some(doc) = app.workspace.documents.get(&id).filter(|d| d.is_text()) else {
        return Vec::new();
    };
    let mut printed = folding.printed.lock().unwrap_or_else(|e| e.into_inner());
    let current = folding
        .views
        .get(&view)
        .filter(|f| f.stamp == doc.stamp(id));
    let Some(current) = current else {
        // An edit is waiting to be mapped onto the folds: keep what was saved before.
        return match folding.views.get(&view) {
            Some(_) => printed.get(&view).map(|p| p.2.clone()).unwrap_or_default(),
            None => {
                printed.remove(&view);
                Vec::new()
            }
        };
    };
    let ranges: Vec<(usize, usize)> = current.ranges.iter().map(|(&a, &b)| (a, b)).collect();
    if let Some((stamp, kept, answer)) = printed.get(&view)
        && *stamp == current.stamp
        && *kept == ranges
    {
        return answer.clone();
    }
    let answer: Vec<SavedFold> = ranges
        .iter()
        .filter(|&&(start, end)| start < end && end <= doc.buffer.len())
        .map(|&(start, end)| SavedFold {
            start,
            end,
            head: line_print(&doc.buffer, doc.buffer.line_of(start)),
            tail: line_print(&doc.buffer, doc.buffer.line_of(end - 1)),
        })
        .collect();
    printed.insert(view, (current.stamp, ranges, answer.clone()));
    answer
}
/// Remember the folds a session had for a view; they are applied when its text is read.
pub fn restore(app: &mut AppState, view: ViewId, folds: Vec<SavedFold>) {
    if !folds.is_empty() {
        app.editor.editing.folding.restoring.insert(view, folds);
    }
}
fn restore_waiting(app: &mut AppState) {
    let waiting: Vec<ViewId> = app
        .editor
        .editing
        .folding
        .restoring
        .keys()
        .copied()
        .collect();
    for view in waiting {
        let document = app
            .workspace
            .view_document(view)
            .and_then(|id| app.workspace.documents.get(&id).map(|doc| (id, doc)));
        let Some((id, doc)) = document else {
            app.editor.editing.folding.restoring.remove(&view);
            continue;
        };
        if doc.loading.is_some() {
            continue;
        }
        let stamp = doc.stamp(id);
        let fits: BTreeMap<usize, usize> = if doc.is_text() {
            app.editor.editing.folding.restoring[&view]
                .iter()
                .filter(|fold| still_fits(&doc.buffer, fold))
                .map(|fold| (fold.start, fold.end))
                .collect()
        } else {
            BTreeMap::new()
        };
        let state = &mut app.editor.editing.folding;
        state.restoring.remove(&view);
        if !fits.is_empty() {
            state.views.insert(
                view,
                Collapsed {
                    stamp,
                    ranges: fits,
                },
            );
            normalize_selection(app, view);
        }
    }
}
/// The whole lines a range covers: where the first starts and the last one ends, or `None`
/// when it stays inside one line. Asked of the buffer, which costs a lookup in its line
/// index for each of the four ends.
fn lines_of(buffer: &TextBuffer, range: &Range<usize>) -> Option<(usize, usize)> {
    let first = buffer.line_of(range.start);
    let last = buffer.line_of(range.end - 1);
    if last <= first {
        return None;
    }
    let start = buffer.line_start(first);
    let end = if last + 1 < buffer.line_count() {
        buffer.line_start(last + 1)
    } else {
        buffer.len()
    };
    Some((start, end))
}

/// The same as [`lines_of`] for text in memory, read straight from the bytes around the
/// range: a line break is an LF, so the first line starts after the last LF before the
/// range and the last one ends after the first LF from its final byte on. `None` when
/// the range stays in one line. A line longer than [`LINE_REACH`] is left to the line
/// index, so that a few huge lines cannot make this slower than asking it.
fn lines_around(buffer: &TextBuffer, range: &Range<usize>) -> Option<Option<(usize, usize)>> {
    const LINE_REACH: usize = 4096;
    let text = buffer.text().as_bytes();
    // A break before the last byte puts the end on a later line than the start.
    if !text[range.start..range.end - 1].contains(&b'\n') {
        return Some(None);
    }
    let before = &text[range.start.saturating_sub(LINE_REACH)..range.start];
    let start = match before.iter().rposition(|&byte| byte == b'\n') {
        Some(at) => range.start - before.len() + at + 1,
        None if range.start <= LINE_REACH => 0,
        None => return None,
    };
    let after = &text[range.end - 1..(range.end - 1 + LINE_REACH).min(text.len())];
    let end = match after.iter().position(|&byte| byte == b'\n') {
        Some(at) => range.end - 1 + at + 1,
        None if range.end - 1 + after.len() == text.len() => text.len(),
        None => return None,
    };
    Some(Some((start, end)))
}

fn normalize(buffer: &TextBuffer, ranges: &[Range<usize>]) -> Arc<[Range<usize>]> {
    let in_memory = !buffer.is_file_backed();
    let mut headers: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if range.start >= range.end || range.end > buffer.len() {
            continue;
        }
        let lines = match in_memory.then(|| lines_around(buffer, range)).flatten() {
            Some(found) => found,
            None => lines_of(buffer, range),
        };
        headers.extend(lines);
    }
    // One header per start, with the farthest end of those that share it.
    headers.sort_unstable();
    headers.dedup_by(|later, earlier| {
        let same = later.0 == earlier.0;
        if same {
            earlier.1 = earlier.1.max(later.1);
        }
        same
    });
    let mut accepted = Vec::new();
    let mut parents = Vec::new();
    for (start, end) in headers {
        while parents.last().is_some_and(|&p| p <= start) {
            parents.pop();
        }
        if parents.last().is_some_and(|&p| end > p) {
            continue;
        }
        parents.push(end);
        accepted.push(start..end);
    }
    accepted.into()
}
pub fn sync(app: &mut AppState) {
    restore_waiting(app);
    let documents = &app.workspace.documents;
    let views = &app.workspace.views;
    let state = &mut app.editor.editing.folding;
    // An answer belongs to one version of the text. Dropping it with every edit made all
    // the fold arrows vanish until the next answer: each keystroke removed and rebuilt
    // them, repainting the whole gutter. Keep the answer that just went stale, moved
    // along with the edits, so the arrows stay where they are meanwhile.
    let stale: Vec<_> = state
        .available
        .iter()
        .filter(|(id, a)| {
            documents
                .get(id)
                .is_some_and(|d| d.is_text() && d.stamp(**id) != a.stamp)
        })
        .map(|(id, a)| (*id, a.clone()))
        .collect();
    state.retained.extend(stale);
    state.retained.retain(|id, kept| {
        let Some(doc) = documents.get(id).filter(|d| d.is_text()) else {
            return false;
        };
        let stamp = doc.stamp(*id);
        if state.available.get(id).is_some_and(|a| a.stamp == stamp) {
            return false;
        }
        move_retained(kept, doc, stamp)
    });
    state.available.retain(|id, a| {
        documents
            .get(id)
            .is_some_and(|d| d.is_text() && d.stamp(*id) == a.stamp)
    });
    state.pending.retain(|id, p| {
        documents
            .get(id)
            .is_some_and(|d| d.is_text() && d.stamp(*id) == p.stamp)
    });
    state.indent.retain(|id, job| {
        documents
            .get(id)
            .is_some_and(|d| d.is_text() && d.stamp(*id) == job.stamp)
    });
    state.seen.retain(|id, (stamp, _)| {
        documents
            .get(id)
            .is_some_and(|d| d.is_text() && d.stamp(*id) == *stamp)
    });
    state.views.retain(|view, folded| {
        let Some(doc) = views
            .get(view)
            .and_then(|v| v.document())
            .and_then(|id| documents.get(&id))
        else {
            return false;
        };
        let id = views[view].document().unwrap();
        move_folded(folded, doc, doc.stamp(id))
    });
    remember_closed(app);
}

/// The most files whose folds are kept after their tabs close.
const REMEMBERED_FILES: usize = 64;

/// Keeps the folds of a view that closed, and gives them to a view that opens the same
/// file afterwards. Only for as long as the application runs; the session keeps the folds of
/// the tabs that are open. What is given back is checked against the text like a restored
/// session's, so a file that changed in the meantime loses the folds it no longer fits.
fn remember_closed(app: &mut AppState) {
    let live: Vec<ViewId> = app.workspace.views.keys().copied().collect();
    // What each view has now, read before the state is borrowed.
    let now: Vec<(ViewId, Option<PathBuf>, Vec<SavedFold>, bool)> = live
        .iter()
        .map(|&view| {
            let path = app
                .workspace
                .view_document(view)
                .and_then(|id| app.workspace.documents.get(&id))
                .and_then(|doc| doc.meta.local_path().map(PathBuf::from));
            let folds = if path.is_some() {
                saved(app, view)
            } else {
                Vec::new()
            };
            let fresh = !app.editor.editing.folding.known.contains(&view);
            (view, path, folds, fresh)
        })
        .collect();
    let state = &mut app.editor.editing.folding;
    let gone: Vec<ViewId> = state
        .last
        .keys()
        .filter(|view| !live.contains(view))
        .copied()
        .collect();
    for view in gone {
        if let Some((path, folds)) = state.last.remove(&view) {
            state.closed.retain(|(kept, _)| *kept != path);
            state.closed.push((path, folds));
            if state.closed.len() > REMEMBERED_FILES {
                state.closed.remove(0);
            }
        }
    }
    for (view, path, folds, fresh) in now {
        match path {
            Some(path) if !folds.is_empty() => {
                state.last.insert(view, (path, folds));
            }
            Some(path) => {
                state.last.remove(&view);
                // A view that opened with no folds of its own gets the file's, once.
                if fresh
                    && !state.views.contains_key(&view)
                    && !state.restoring.contains_key(&view)
                    && let Some(at) = state.closed.iter().position(|(kept, _)| *kept == path)
                {
                    let (_, folds) = state.closed.remove(at);
                    state.restoring.insert(view, folds);
                }
            }
            None => {
                state.last.remove(&view);
            }
        }
        state.known.insert(view);
    }
    state.known.retain(|view| live.contains(view));
}

type Document = crate::domain::workspace::OpenDocument;

/// Carries a stale answer along with the edits made since; false when it cannot.
fn move_retained(kept: &mut Available, doc: &Document, stamp: DocumentStamp) -> bool {
    if kept.stamp == stamp {
        return true;
    }
    if stamp.incarnation != kept.stamp.incarnation
        || stamp.language_generation != kept.stamp.language_generation
    {
        return false;
    }
    let Some(revisions) = doc
        .buffer
        .revisions_since(kept.stamp.version, kept.stamp.snapshot_identity)
    else {
        return false;
    };
    let moved: Vec<Range<usize>> = kept
        .ranges
        .iter()
        .filter_map(|range| {
            let mut range = range.clone();
            for revision in &revisions {
                range = revision.map(range.start, true)..revision.map(range.end, false);
            }
            (range.start < range.end && range.end <= doc.buffer.len()).then_some(range)
        })
        .collect();
    kept.ranges = moved.into();
    kept.stamp = stamp;
    true
}

/// Carries a view's folds along with the edits made since; a fold an edit
/// touched is dropped. False when none of them can be kept.
fn move_folded(folded: &mut Collapsed, doc: &Document, stamp: DocumentStamp) -> bool {
    if stamp == folded.stamp {
        return true;
    }
    if stamp.incarnation != folded.stamp.incarnation
        || stamp.language_generation != folded.stamp.language_generation
    {
        return false;
    }
    if stamp.version != folded.stamp.version {
        let Some(revisions) = doc
            .buffer
            .revisions_since(folded.stamp.version, folded.stamp.snapshot_identity)
        else {
            return false;
        };
        let mut mapped = BTreeMap::new();
        for (&start, &end) in &folded.ranges {
            let mut range = start..end;
            let mut valid = true;
            for revision in &revisions {
                if revision.edits.iter().any(|e| {
                    if e.old.is_empty() {
                        range.contains(&e.old.start)
                    } else {
                        e.old.start < range.end && e.old.end > range.start
                    }
                }) {
                    valid = false;
                    break;
                }
                range = revision.map(range.start, true)..revision.map(range.end, false);
            }
            if valid && range.start < range.end && range.end <= doc.buffer.len() {
                mapped.insert(range.start, range.end);
            }
        }
        folded.ranges = mapped;
    }
    folded.stamp = stamp;
    true
}
pub fn collapsed(app: &AppState, view: ViewId) -> Vec<Range<usize>> {
    let Some(doc) = app
        .workspace
        .view_document(view)
        .and_then(|id| app.workspace.documents.get(&id))
    else {
        return Vec::new();
    };
    app.editor
        .editing
        .folding
        .views
        .get(&view)
        .filter(|f| doc.stamp(f.stamp.document) == f.stamp)
        .map(|f| f.ranges.iter().map(|(&a, &b)| a..b).collect())
        .unwrap_or_default()
}
pub fn markers(
    app: &AppState,
    view: ViewId,
    visible: &Range<usize>,
) -> Arc<[crate::ui::editor_binding::FoldMarker]> {
    let Some(id) = app.workspace.view_document(view) else {
        return Arc::from([]);
    };
    let doc = &app.workspace.documents[&id];
    let stamp = doc.stamp(id);
    // Only the headers on screen are needed, and a document can have very many.
    let lines = doc.buffer.line_count();
    if visible.start >= lines || visible.is_empty() {
        return Arc::from([]);
    }
    let first = doc.buffer.line_start(visible.start);
    let end = if visible.end < lines {
        doc.buffer.line_start(visible.end)
    } else {
        usize::MAX
    };
    let mut headers = BTreeMap::new();
    let folding = &app.editor.editing.folding;
    if let Some(a) = folding
        .available
        .get(&id)
        .filter(|a| a.stamp == stamp)
        .or_else(|| folding.retained.get(&id).filter(|a| a.stamp == stamp))
    {
        // Sorted by start, so the ones on screen are one slice.
        let from = a.ranges.partition_point(|r| r.start < first);
        for range in a.ranges[from..].iter().take_while(|r| r.start < end) {
            headers.insert(range.start, (range.end, false));
        }
    }
    if let Some(f) = app
        .editor
        .editing
        .folding
        .views
        .get(&view)
        .filter(|f| f.stamp == stamp)
    {
        for (&start, &stop) in f.ranges.range(first..end) {
            headers.insert(start, (stop, true));
        }
    }
    headers
        .into_iter()
        .filter_map(|(start, (end, collapsed))| {
            let line = doc.buffer.line_of(start);
            visible
                .contains(&line)
                .then_some(crate::ui::editor_binding::FoldMarker {
                    line,
                    start,
                    end,
                    collapsed,
                })
        })
        .collect::<Vec<_>>()
        .into()
}
pub fn publish_syntax(
    app: &mut AppState,
    stamp: DocumentStamp,
    ranges: Option<Arc<[Range<usize>]>>,
) {
    let Some(doc) = app
        .workspace
        .documents
        .get(&stamp.document)
        .filter(|d| d.is_text() && d.stamp(stamp.document) == stamp)
    else {
        return;
    };
    // Every result for a text that did not change brings the same ranges again.
    // Working them out takes a line lookup for each, which for a big file is longer
    // than a frame, so what was published for this stamp is kept.
    let state = &mut app.editor.editing.folding;
    if !state.pending.contains_key(&stamp.document)
        && state
            .available
            .get(&stamp.document)
            .is_some_and(|a| a.stamp == stamp && a.source == Source::Syntax)
    {
        return;
    }
    let ranges = normalize(&doc.buffer, ranges.as_deref().unwrap_or(&[]));
    if ranges.is_empty()
        && state
            .available
            .get(&stamp.document)
            .is_some_and(|a| a.stamp == stamp && !a.ranges.is_empty())
    {
        return;
    }
    let syntax = !ranges.is_empty();
    state.available.insert(
        stamp.document,
        Available {
            stamp,
            ranges,
            source: if syntax {
                Source::Syntax
            } else {
                Source::Nothing
            },
        },
    );
    if syntax {
        // The tree answers better than the indentation would.
        if let Some(job) = state.indent.get_mut(&stamp.document) {
            job.timer = None;
        }
        let intent = state.pending.remove(&stamp.document).and_then(|p| p.intent);
        if let Some(intent) = intent {
            fulfill(app, stamp, intent);
        }
    }
}
fn fulfill(app: &mut AppState, stamp: DocumentStamp, intent: Intent) {
    if app.workspace.active() != Some(intent.view)
        || app
            .workspace
            .view(intent.view)
            .is_none_or(|v| v.input_generation != intent.generation)
        || app
            .workspace
            .active_editor()
            .is_none_or(|e| e.cursor() != intent.cursor)
    {
        return;
    }
    apply(app, intent.view, stamp, intent.action);
    if let Some(rect) = app.editor.language.rect {
        super::editor::reveal_cursor(app, rect);
    }
}
fn normalize_selection(app: &mut AppState, view: ViewId) {
    let ranges = collapsed(app, view);
    let Some(pane) = app.workspace.pane_of(view) else {
        return;
    };
    if let Some(mut editor) = app.workspace.view_editor_mut(pane, view) {
        editor.map_selections(|buffer, mut selection| {
            for range in &ranges {
                let end = buffer.line_end(buffer.line_of(range.start));
                if selection.cursor > end && selection.cursor < range.end {
                    selection.cursor = end;
                }
                if let Some(anchor) = selection.anchor
                    && anchor > end
                    && anchor < range.end
                {
                    selection.anchor = Some(end);
                }
            }
            selection
        });
    }
}
/// The whole lines a selection folds: its first line stays as the header and the lines
/// through the one holding its last selected character are hidden. A selection inside one
/// line has nothing to hide. Only the two ends are looked at, so the cost does not depend on
/// how much is selected.
fn selection_fold(buffer: &TextBuffer, selection: Range<usize>) -> Option<Range<usize>> {
    if selection.is_empty() || selection.end > buffer.len() {
        return None;
    }
    line_fold(
        buffer,
        buffer.line_of(selection.start),
        buffer.line_of(selection.end - 1),
    )
}
/// The fold that hides the lines after `first` through `last`; one line has nothing to hide.
fn line_fold(buffer: &TextBuffer, first: usize, last: usize) -> Option<Range<usize>> {
    let last = last.min(buffer.line_count().checked_sub(1)?);
    if last <= first {
        return None;
    }
    let end = if last + 1 < buffer.line_count() {
        buffer.line_start(last + 1)
    } else {
        buffer.len()
    };
    Some(buffer.line_start(first)..end)
}
fn apply(app: &mut AppState, view: ViewId, stamp: DocumentStamp, action: FoldAction) {
    // What is at the top of the view stays there, whatever the fold adds or hides above it.
    let rect = app.editor.language.rect;
    let top = rect
        .filter(|_| app.workspace.active() == Some(view))
        .and_then(|rect| super::editor::top_anchor(app, rect));
    let Some(doc) = app
        .workspace
        .documents
        .get(&stamp.document)
        .filter(|d| d.stamp(stamp.document) == stamp)
    else {
        return;
    };
    let ranges = app
        .editor
        .editing
        .folding
        .available
        .get(&stamp.document)
        .filter(|a| a.stamp == stamp)
        .map(|a| a.ranges.clone())
        .unwrap_or_else(|| Arc::from([]));
    let cursor = app
        .workspace
        .pane_of(view)
        .and_then(|p| app.workspace.editor(p))
        .map_or(0, |e| e.cursor());
    let line = doc.buffer.line_of(cursor);
    // The lines the selections cover, whatever the document is or how large it is.
    let selected: Vec<Range<usize>> = match action {
        FoldAction::FoldSelection => app
            .workspace
            .pane_of(view)
            .and_then(|p| app.workspace.editor(p))
            .map(|e| {
                e.selections()
                    .iter()
                    .filter_map(|s| s.range())
                    .filter_map(|range| selection_fold(&doc.buffer, range))
                    .collect()
            })
            .unwrap_or_default(),
        FoldAction::FoldLines { first, last } => {
            line_fold(&doc.buffer, first, last).into_iter().collect()
        }
        _ => Vec::new(),
    };
    let folding = &mut app.editor.editing.folding.views;
    let folded = folding.entry(view).or_insert_with(|| Collapsed {
        stamp,
        ranges: BTreeMap::new(),
    });
    if folded.stamp != stamp {
        folded.stamp = stamp;
        folded.ranges.clear();
    }
    match action {
        FoldAction::UnfoldAll => folded.ranges.clear(),
        FoldAction::FoldAll => {
            for r in ranges.iter() {
                folded.ranges.insert(r.start, r.end);
            }
        }
        FoldAction::Unfold => {
            let found = folded
                .ranges
                .iter()
                .filter(|&(&a, &b)| a <= cursor && (cursor < b || doc.buffer.line_of(a) == line))
                .min_by_key(|&(&a, &b)| b - a)
                .map(|(&a, _)| a);
            if let Some(start) = found {
                folded.ranges.remove(&start);
            }
        }
        FoldAction::Fold => {
            let found = ranges
                .iter()
                .filter(|r| {
                    (r.start <= cursor && cursor < r.end) || doc.buffer.line_of(r.start) == line
                })
                .filter(|r| !folded.ranges.contains_key(&r.start))
                .min_by_key(|r| r.end - r.start);
            if let Some(r) = found {
                folded.ranges.insert(r.start, r.end);
            }
        }
        FoldAction::FoldSelection | FoldAction::FoldLines { .. } => {
            for r in selected {
                // Folding the same header again never shows lines that were hidden.
                let end = folded
                    .ranges
                    .get(&r.start)
                    .map_or(r.end, |&old| old.max(r.end));
                folded.ranges.insert(r.start, end);
            }
        }
    }
    app.editor.drag = None;
    normalize_selection(app, view);
    if let (Some(rect), Some(top)) = (rect, top) {
        super::editor::restore_top(app, rect, top);
    }
}
pub fn toggle(
    app: &mut AppState,
    view: ViewId,
    stamp: DocumentStamp,
    start: usize,
    rect: lgui::prelude::UiRect,
) -> bool {
    sync(app);
    if app.workspace.view_document(view) != Some(stamp.document)
        || app
            .workspace
            .documents
            .get(&stamp.document)
            .is_none_or(|d| d.stamp(stamp.document) != stamp)
    {
        return false;
    }
    if app
        .workspace
        .pane_of(view)
        .and_then(|p| app.workspace.pane(p))
        .is_none_or(|p| p.active() != Some(view))
    {
        return false;
    }
    let selections = |app: &AppState| {
        app.workspace
            .pane_of(view)
            .and_then(|p| app.workspace.editor(p))
            .map(|e| e.selections())
            .unwrap_or_default()
    };
    // The click is in this pane, whose view is the one that keeps its place on screen.
    if let Some(pane) = app.workspace.pane_of(view) {
        app.workspace.activate_pane(pane);
    }
    let before = selections(app);
    let top = super::editor::top_anchor(app, rect);
    let existing = app
        .editor
        .editing
        .folding
        .views
        .get_mut(&view)
        .and_then(|f| f.ranges.remove(&start));
    if existing.is_none() {
        let Some(range) = app
            .editor
            .editing
            .folding
            .available
            .get(&stamp.document)
            .filter(|a| a.stamp == stamp)
            .and_then(|a| a.ranges.iter().find(|r| r.start == start))
            .cloned()
        else {
            return false;
        };
        let folded = app
            .editor
            .editing
            .folding
            .views
            .entry(view)
            .or_insert_with(|| Collapsed {
                stamp,
                ranges: BTreeMap::new(),
            });
        folded.stamp = stamp;
        folded.ranges.insert(range.start, range.end);
        normalize_selection(app, view);
    }
    if let Some(top) = top {
        super::editor::restore_top(app, rect, top);
    }
    // A click on an arrow does not bring the view back to the caret, which may be far
    // off screen; only a caret the fold had to move is shown again.
    if selections(app) != before {
        super::editor::reveal_cursor(app, rect);
    }
    true
}
pub fn reveal(app: &mut AppState) {
    sync(app);
    let Some(view) = app.workspace.active() else {
        return;
    };
    let Some(editor) = app.workspace.active_editor() else {
        return;
    };
    let selections = editor.selections();
    let remove = collapsed(app, view)
        .into_iter()
        .filter(|r| {
            selections.iter().any(|s| {
                [Some(s.cursor), s.anchor]
                    .into_iter()
                    .flatten()
                    .any(|cursor| {
                        editor.line_of(r.start) < editor.line_of(cursor) && cursor < r.end
                    })
            })
        })
        .map(|r| r.start)
        .collect::<Vec<_>>();
    if let Some(f) = app.editor.editing.folding.views.get_mut(&view) {
        for start in remove {
            f.ranges.remove(&start);
        }
    }
}
fn providers(ctx: &AppContext, resource: &loog_workspace_api::ResourceRef) -> Providers {
    let mut keys = super::language_ui::services(ctx)
        .map(|s| {
            s.capability_sources(Some(resource))
                .into_iter()
                .filter(|i| i.providers.folding_range)
                .map(|i| (i.id, i.run, i.revision))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    keys.sort_unstable();
    keys
}
fn request(ctx: &AppContext, app: &mut AppState, id: FileId) {
    let Some(pending) = app.editor.editing.folding.pending.get(&id).cloned() else {
        return;
    };
    let Some(doc) = app
        .workspace
        .documents
        .get(&id)
        .filter(|d| d.stamp(id) == pending.stamp)
    else {
        return;
    };
    if app
        .editor
        .editing
        .folding
        .available
        .get(&id)
        .is_some_and(|a| a.stamp == pending.stamp && a.source == Source::Syntax)
    {
        return;
    }
    let Some(services) = super::language_ui::services(ctx) else {
        return;
    };
    services.sync(app);
    let Some(path) = doc.meta.local_path() else {
        return;
    };
    let handle = Arc::new(services.request(RequestSpec::new(
        Feature::FoldingRange,
        path.to_path_buf(),
        super::language_ui::lsp_stamp(&pending.stamp),
        0,
    )));
    if let Some(p) = app.editor.editing.folding.pending.get_mut(&id) {
        p.timer = None;
        p.handle = Some(handle);
    }
}
/// The text of a document and its tab width, when its folds are to be read from the
/// indentation: a text in memory of a size that is scanned in a moment, in a language, with
/// the setting on. A plain text is not code, and its indentation is not structure.
fn indent_input(app: &AppState, id: FileId) -> Option<(Arc<String>, usize)> {
    let doc = app.workspace.documents.get(&id).filter(|d| d.is_text())?;
    let buffer = &doc.buffer;
    if buffer.is_file_backed()
        || buffer.len() > indent::MAX_BYTES
        || buffer.line_count() > indent::MAX_LINES
        || doc.meta.lang.name() == crate::domain::language::PLAIN_TEXT
        || !super::editing::effective(app, id).fold_by_indent
    {
        return None;
    }
    Some((buffer.text_snapshot(), buffer.options().tab_width))
}
/// Reads the indentation of the document's current text in the background, once its text
/// has stood still for a moment and nothing better has answered by then.
fn schedule_indent(ctx: &AppContext, app: &mut AppState, id: FileId) {
    let Some(doc) = app.workspace.documents.get(&id) else {
        return;
    };
    let stamp = doc.stamp(id);
    let state = &app.editor.editing.folding;
    if state.indent.get(&id).is_some_and(|job| job.stamp == stamp)
        || state
            .available
            .get(&id)
            .is_some_and(|a| a.stamp == stamp && a.source >= Source::Indent)
    {
        return;
    }
    // Whether or not it is wanted, it is decided once for each text.
    let input = indent_input(app, id);
    let mut job = IndentJob { stamp, timer: None };
    if let (Some((text, tab_width)), Some(application)) =
        (input, ctx.services().and_then(|r| r.application()))
    {
        let timed = ctx.clone();
        job.timer = Some(Arc::new(super::ui_timer::background_after(
            application,
            Duration::from_millis(250),
            move |cancelled| indent::ranges(&text, tab_width, cancelled),
            move |ranges| timed.update(|app| publish_indent(app, stamp, ranges)),
        )));
    }
    app.editor.editing.folding.indent.insert(id, job);
}
/// Reads the indentation now, for a command that cannot wait for the background scan.
fn read_indent_now(app: &mut AppState, id: FileId, stamp: DocumentStamp) {
    if let Some((text, tab_width)) = indent_input(app, id)
        && let Some(ranges) = indent::ranges(&text, tab_width, &|| false)
    {
        publish_indent(app, stamp, ranges);
    }
}
/// Offers the folds the indentation of a text makes, unless something better is there.
fn publish_indent(app: &mut AppState, stamp: DocumentStamp, ranges: Vec<Range<usize>>) {
    let current = app
        .workspace
        .documents
        .get(&stamp.document)
        .is_some_and(|d| d.is_text() && d.stamp(stamp.document) == stamp);
    let state = &mut app.editor.editing.folding;
    if let Some(job) = state.indent.get_mut(&stamp.document)
        && job.stamp == stamp
    {
        job.timer = None;
    }
    if !current
        || ranges.is_empty()
        || state
            .available
            .get(&stamp.document)
            .is_some_and(|a| a.stamp == stamp && a.source >= Source::Indent)
    {
        return;
    }
    state.available.insert(
        stamp.document,
        Available {
            stamp,
            ranges: ranges.into(),
            source: Source::Indent,
        },
    );
}
pub fn observe(ctx: &AppContext, app: &mut AppState) {
    reveal(app);
    let Some(t) = super::language_ui::target(app, app.workspace.active_pane()) else {
        return;
    };
    if app
        .editor
        .editing
        .folding
        .available
        .get(&t.document)
        .is_some_and(|a| a.stamp == t.stamp && a.source == Source::Syntax)
    {
        return;
    }
    let keys = providers(ctx, &t.resource);
    if keys.is_empty() {
        // Nothing will answer, so the indentation is all there is to fold by.
        schedule_indent(ctx, app, t.document);
        return;
    }
    let state = &mut app.editor.editing.folding;
    if state.seen.get(&t.document) == Some(&(t.stamp, keys.clone())) {
        return;
    }
    state.seen.insert(t.document, (t.stamp, keys));
    let intent = state.pending.remove(&t.document).and_then(|p| p.intent);
    let Some(application) = ctx.services().and_then(|r| r.application()) else {
        return;
    };
    let timed = ctx.clone();
    let id = t.document;
    let timer = Arc::new(super::ui_timer::after(
        application,
        Duration::from_millis(250),
        move || {
            timed.update(|app| request(&timed, app, id));
        },
    ));
    state.pending.insert(
        id,
        Pending {
            stamp: t.stamp,
            handle: None,
            timer: Some(timer),
            intent,
        },
    );
}
pub fn command(ctx: &AppContext, action: FoldAction, rect: lgui::prelude::UiRect) {
    ctx.update(|app| {
        app.editor.language.rect = Some(rect);
        sync(app);
        let Some(t) = super::language_ui::target(app, app.workspace.active_pane()) else {
            return;
        };
        // Folding what the cursor is in needs ranges. With no server to ask, the
        // indentation gives them at once; with one, its answer is waited for.
        if matches!(action, FoldAction::Fold | FoldAction::FoldAll)
            && providers(ctx, &t.resource).is_empty()
            && !app
                .editor
                .editing
                .folding
                .available
                .get(&t.document)
                .is_some_and(|a| a.stamp == t.stamp && !a.ranges.is_empty())
        {
            read_indent_now(app, t.document, t.stamp);
        }
        // These never wait for a syntax tree or a server.
        if matches!(
            action,
            FoldAction::Unfold
                | FoldAction::UnfoldAll
                | FoldAction::FoldSelection
                | FoldAction::FoldLines { .. }
        ) || app
            .editor
            .editing
            .folding
            .available
            .get(&t.document)
            .is_some_and(|a| a.stamp == t.stamp && !a.ranges.is_empty())
        {
            apply(app, t.view, t.stamp, action);
            super::editor::reveal_cursor(app, rect);
            return;
        }
        let keys = providers(ctx, &t.resource);
        app.editor
            .editing
            .folding
            .seen
            .insert(t.document, (t.stamp, keys));
        let intent = Intent {
            view: t.view,
            generation: t.input_generation,
            cursor: t.cursor,
            action,
        };
        app.editor.editing.folding.pending.insert(
            t.document,
            Pending {
                stamp: t.stamp,
                handle: None,
                timer: None,
                intent: Some(intent),
            },
        );
        request(ctx, app, t.document);
    });
}
pub fn tick(app: &mut AppState) -> bool {
    sync(app);
    let mut completed = Vec::new();
    for (&id, p) in &app.editor.editing.folding.pending {
        if let Some(handle) = &p.handle {
            let result = handle.poll();
            if result.finished {
                completed.push((id, p.clone(), result));
            }
        }
    }
    let mut changed = false;
    for (id, pending, progress) in completed {
        app.editor.editing.folding.pending.remove(&id);
        let Some(doc) = app
            .workspace
            .documents
            .get(&id)
            .filter(|d| d.stamp(id) == pending.stamp)
        else {
            continue;
        };
        if app
            .editor
            .editing
            .folding
            .available
            .get(&id)
            .is_some_and(|a| a.stamp == pending.stamp && a.source == Source::Syntax)
        {
            continue;
        }
        let ranges = progress
            .usable(Feature::FoldingRange)
            .iter()
            .flat_map(|p| reply::folding_ranges(&p.value))
            .filter_map(|r| {
                let first = r.start_line as usize;
                let last = r.end_line as usize;
                (first < last && last < doc.buffer.line_count()).then(|| {
                    doc.buffer.line_start(first)..if last + 1 < doc.buffer.line_count() {
                        doc.buffer.line_start(last + 1)
                    } else {
                        doc.buffer.len()
                    }
                })
            })
            .collect::<Vec<_>>();
        let ranges = normalize(&doc.buffer, &ranges);
        let available = &mut app.editor.editing.folding.available;
        // A server with nothing to fold never takes away what the indentation found.
        if !ranges.is_empty()
            || !available
                .get(&id)
                .is_some_and(|a| a.stamp == pending.stamp && !a.ranges.is_empty())
        {
            let source = if ranges.is_empty() {
                Source::Nothing
            } else {
                Source::Server
            };
            available.insert(
                id,
                Available {
                    stamp: pending.stamp,
                    ranges,
                    source,
                },
            );
        }
        changed = true;
        if let Some(intent) = pending.intent {
            fulfill(app, pending.stamp, intent);
        }
    }
    changed
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)] // the tests expect one range, not a list of indices
mod tests {
    use super::*;
    use crate::domain::pane_layout::Direction;
    const TEXT: &str = "head\nfn f() {\n  body();\n}\ntail\n";
    fn fixture() -> (AppState, ViewId, DocumentStamp, usize, usize) {
        let mut app = AppState::new();
        let view = app.workspace.test_open_view("fold.rs".into(), TEXT.into());
        let id = app.workspace.view_document(view).unwrap();
        let doc = &app.workspace.documents[&id];
        let stamp = doc.stamp(id);
        let start = doc.buffer.line_start(1);
        let end = doc.buffer.line_start(4);
        let range = start..end;
        publish_syntax(
            &mut app,
            stamp,
            Some(Arc::from(std::slice::from_ref(&range))),
        );
        (app, view, stamp, start, end)
    }
    #[test]
    fn fold_arrows_stay_where_the_text_moved_until_the_next_answer() {
        let (mut app, view, _, start, _) = fixture();
        let all = 0..usize::MAX;
        assert_eq!(markers(&app, view, &all).len(), 1);
        let mut ed = app.workspace.active_editor_mut().unwrap();
        ed.set_cursor(0);
        loog_editor_core::normal::insert(&mut ed, "x");
        sync(&mut app);
        let shown = markers(&app, view, &all);
        assert_eq!(shown.len(), 1, "an edit must not remove the arrows");
        assert_eq!(shown[0].start, start + 1, "and they follow the text");
        assert_eq!(shown[0].line, 1);
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        assert!(
            !app.editor.editing.folding.available.contains_key(&id),
            "the stale answer is not offered as a current one"
        );
        let retained = start + 1..start + 20;
        publish_syntax(&mut app, stamp, Some(Arc::from([retained])));
        sync(&mut app);
        assert!(app.editor.editing.folding.retained.is_empty());
    }
    #[test]
    fn indentation_folds_a_text_without_a_tree_and_gives_way_to_one() {
        let mut app = AppState::new();
        let text = "fn f() {\n    a();\n    b();\n}\ntail\n";
        let view = app.workspace.test_open_view("fold.rs".into(), text.into());
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        let source = |app: &AppState| {
            app.editor
                .editing
                .folding
                .available
                .get(&id)
                .map(|a| (a.source, a.ranges.to_vec()))
        };
        read_indent_now(&mut app, id, stamp);
        assert_eq!(
            source(&app),
            Some((Source::Indent, vec![0..text.len() - 5]))
        );
        assert_eq!(markers(&app, view, &(0..100)).len(), 1);
        // A tree's answer replaces it, and the indentation never replaces a tree's.
        let tree = 9..text.len() - 5;
        publish_syntax(&mut app, stamp, Some(Arc::from([tree.clone()])));
        assert_eq!(source(&app), Some((Source::Syntax, vec![tree.clone()])));
        publish_indent(&mut app, stamp, vec![0..text.len() - 5]);
        assert_eq!(source(&app), Some((Source::Syntax, vec![tree])));
    }
    #[test]
    fn indentation_is_not_read_for_plain_text_large_texts_or_when_it_is_off() {
        let mut app = AppState::new();
        let code = "a:\n  b\n";
        let view = app.workspace.test_open_view("a.rs".into(), code.into());
        let id = app.workspace.view_document(view).unwrap();
        assert!(indent_input(&app, id).is_some());
        app.preferences.values_mut().editor.fold_by_indent = false;
        assert!(indent_input(&app, id).is_none(), "the setting turns it off");
        app.preferences.values_mut().editor.fold_by_indent = true;
        let notes = app
            .workspace
            .test_open_view("notes.txt".into(), code.into());
        let notes = app.workspace.view_document(notes).unwrap();
        assert!(
            indent_input(&app, notes).is_none(),
            "plain text has no code"
        );
        let big = format!("a:\n  b\n{}", "x\n".repeat(indent::MAX_LINES));
        let large = app.workspace.test_open_view("big.rs".into(), big);
        let large = app.workspace.view_document(large).unwrap();
        assert!(
            indent_input(&app, large).is_none(),
            "a text of too many lines"
        );
    }
    #[test]
    fn the_fold_command_uses_the_indentation_when_nothing_else_answers() {
        let mut app = AppState::new();
        let text = "fn f() {\n    a();\n}\ntail\n";
        let view = app.workspace.test_open_view("fold.rs".into(), text.into());
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        assert!(!app.editor.editing.folding.available.contains_key(&id));
        read_indent_now(&mut app, id, stamp);
        apply(&mut app, view, stamp, FoldAction::FoldAll);
        assert_eq!(collapsed(&app, view), [0..text.len() - 5]);
    }
    #[test]
    fn clicking_an_arrow_does_not_scroll_back_to_a_caret_that_is_off_screen() {
        let mut app = AppState::new();
        let mut text = String::from("head\n");
        for line in 0..60 {
            text.push_str(&format!("line {line}\n"));
        }
        let view = app.workspace.test_open_view("long.rs".into(), text.clone());
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        let buffer = &app.workspace.documents[&id].buffer;
        let range = buffer.line_start(41)..buffer.line_start(45);
        publish_syntax(&mut app, stamp, Some(Arc::from([range.clone()])));
        let rect = lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0);
        // The caret is at the start of the text, and the view is scrolled well past it.
        app.workspace.set_active_scroll(0.0, 400.0);
        let scrolled = app.workspace.active_scroll();
        assert!(scrolled.1 > 0.0);
        assert!(toggle(&mut app, view, stamp, range.start, rect));
        assert_eq!(collapsed(&app, view), std::slice::from_ref(&range));
        assert_eq!(app.workspace.active_scroll(), scrolled);
        // Opening it again does not move the view either.
        assert!(toggle(&mut app, view, stamp, range.start, rect));
        assert!(collapsed(&app, view).is_empty());
        assert_eq!(app.workspace.active_scroll(), scrolled);
    }
    #[test]
    fn folding_above_or_over_the_top_of_the_view_keeps_the_text_on_screen_where_it_was() {
        let mut app = AppState::new();
        let mut text = String::from("head\n");
        for line in 0..60 {
            text.push_str(&format!("line {line}\n"));
        }
        let view = app.workspace.test_open_view("long.rs".into(), text);
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        let buffer = &app.workspace.documents[&id].buffer;
        let above = buffer.line_start(10)..buffer.line_start(20);
        let over = buffer.line_start(25)..buffer.line_start(35);
        let top_of_line_30 = buffer.line_start(30);
        publish_syntax(
            &mut app,
            stamp,
            Some(Arc::from([above.clone(), over.clone()])),
        );
        let rect = lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0);
        let line_h = crate::ui::fonts::editor().line_h;
        let scroll_of = |app: &AppState| app.workspace.active_scroll().1;
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        // Line 30 is the top row, a little way scrolled.
        app.workspace.set_active_scroll(0.0, 30.0 * line_h + 3.0);
        // Nine lines above it are hidden: it moves up nine rows, and so does the view.
        assert!(toggle(&mut app, view, stamp, above.start, rect));
        assert!(
            near(scroll_of(&app), 21.0 * line_h + 3.0),
            "{}",
            scroll_of(&app)
        );
        let shown = crate::app::editing::active_projection(&app, rect);
        let buffer = &app.workspace.documents[&id].buffer;
        assert_eq!(shown.row_of(buffer, top_of_line_30), 21);
        // The fold over line 30 hides it: the view stays on the header that stands for it.
        assert!(toggle(&mut app, view, stamp, over.start, rect));
        assert!(
            near(scroll_of(&app), 16.0 * line_h + 3.0),
            "{}",
            scroll_of(&app)
        );
        // Opening both puts every row back where it was.
        assert!(toggle(&mut app, view, stamp, over.start, rect));
        assert!(toggle(&mut app, view, stamp, above.start, rect));
        assert!(
            near(scroll_of(&app), 25.0 * line_h + 3.0),
            "{}",
            scroll_of(&app)
        );
    }
    /// Opens `text` as `path`, folds the function in it, and closes the tab again.
    fn fold_and_close(app: &mut AppState, path: &str, text: &str) {
        let view = app.workspace.test_open_view(path.into(), text.into());
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        apply(
            app,
            view,
            stamp,
            FoldAction::FoldLines { first: 1, last: 3 },
        );
        sync(app);
        assert_eq!(collapsed(app, view).len(), 1);
        let pane = app.workspace.pane_of(view).unwrap();
        app.workspace.close_item(pane, view);
        sync(app);
    }
    #[test]
    fn folds_come_back_once_when_a_closed_file_is_opened_again() {
        let mut app = AppState::new();
        let text = "head\nfn f() {\n  body();\n}\ntail\n";
        fold_and_close(&mut app, "again.rs", text);
        let again = app.workspace.test_open_view("again.rs".into(), text.into());
        sync(&mut app);
        sync(&mut app);
        assert_eq!(collapsed(&app, again), [5..text.len() - 5]);
        // Opening it a third time finds nothing left to give.
        let pane = app.workspace.pane_of(again).unwrap();
        let id = app.workspace.view_document(again).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        apply(&mut app, again, stamp, FoldAction::UnfoldAll);
        sync(&mut app);
        app.workspace.close_item(pane, again);
        sync(&mut app);
        let third = app.workspace.test_open_view("again.rs".into(), text.into());
        sync(&mut app);
        sync(&mut app);
        assert!(collapsed(&app, third).is_empty());
    }
    #[test]
    fn folds_of_a_file_that_changed_while_closed_do_not_come_back() {
        let mut app = AppState::new();
        fold_and_close(&mut app, "moved.rs", "head\nfn f() {\n  body();\n}\ntail\n");
        let again = app.workspace.test_open_view(
            "moved.rs".into(),
            "head\nfn g() {\n  body();\n}\ntail\n".into(),
        );
        sync(&mut app);
        sync(&mut app);
        assert!(collapsed(&app, again).is_empty());
    }
    #[test]
    fn the_folds_of_a_file_still_open_in_another_view_are_not_given_to_a_new_one() {
        let mut app = AppState::new();
        let text = "head\nfn f() {\n  body();\n}\ntail\n";
        let first = app.workspace.test_open_view("two.rs".into(), text.into());
        sync(&mut app);
        let other = app.workspace.test_open_view("other.rs".into(), text.into());
        sync(&mut app);
        sync(&mut app);
        assert!(collapsed(&app, first).is_empty() && collapsed(&app, other).is_empty());
        assert!(app.editor.editing.folding.closed.is_empty());
    }
    /// A (line, byte in the line) position, and the two of a selection.
    type Position = (usize, usize);
    type Span = (Position, Position);
    /// Select from (line, byte in the line) to (line, byte in the line), for each pair.
    fn select(app: &mut AppState, selections: &[Span]) {
        use loog_editor_core::text::Selection;
        let buffer = &app.workspace.active_editor().unwrap();
        let offset = |(line, column): (usize, usize)| buffer.line_start(line) + column;
        let mut all = selections
            .iter()
            .map(|&(anchor, cursor)| Selection::spanning(offset(anchor), offset(cursor)))
            .collect::<Vec<_>>()
            .into_iter();
        let primary = all.next().unwrap();
        app.workspace
            .active_editor_mut()
            .unwrap()
            .set_selections(primary, all.collect());
    }
    #[test]
    fn selected_lines_fold_without_syntax_and_fold_again_without_showing_lines() {
        let text: String = (0..12).map(|n| format!("line {n}\n")).collect();
        let mut app = AppState::new();
        let view = app.workspace.test_open_view("plain.txt".into(), text);
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        assert!(!app.editor.editing.folding.available.contains_key(&id));
        let at = |app: &AppState, line: usize| app.workspace.documents[&id].buffer.line_start(line);
        let rect = lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0);
        // Inside one line, or empty: nothing to hide.
        select(&mut app, &[((1, 1), (1, 4))]);
        apply(&mut app, view, stamp, FoldAction::FoldSelection);
        assert!(collapsed(&app, view).is_empty());
        // From the middle of line 1 to the middle of line 3.
        select(&mut app, &[((1, 2), (3, 3))]);
        apply(&mut app, view, stamp, FoldAction::FoldSelection);
        assert_eq!(collapsed(&app, view), vec![at(&app, 1)..at(&app, 4)]);
        let map = super::super::editing::projection(&app, view, rect);
        // 12 lines and the empty one after the last break; lines 2 and 3 are hidden.
        assert_eq!(map.len(), 13 - 2);
        assert!(map.hidden(&app.workspace.documents[&id].buffer, at(&app, 2)));
        // The folded header shows its arrow to open it again.
        let shown = markers(&app, view, &(0..13));
        assert!(shown.iter().any(|m| m.line == 1 && m.collapsed));
        // The selection that was inside the fold is moved onto the header.
        let end = app.workspace.documents[&id].buffer.line_end(1);
        let cursor = app.workspace.active_editor().unwrap().cursor();
        assert!(cursor <= end, "the caret is not left in hidden lines");
        // A smaller selection from the same line does not show lines again.
        select(&mut app, &[((1, 0), (2, 1))]);
        apply(&mut app, view, stamp, FoldAction::FoldSelection);
        assert_eq!(collapsed(&app, view), vec![at(&app, 1)..at(&app, 4)]);
        // A selection that ends at the start of a line leaves that line visible, and
        // every selection of several folds its own lines.
        select(&mut app, &[((6, 0), (8, 0)), ((9, 0), (11, 0))]);
        apply(&mut app, view, stamp, FoldAction::FoldSelection);
        assert_eq!(
            collapsed(&app, view),
            vec![
                at(&app, 1)..at(&app, 4),
                at(&app, 6)..at(&app, 8),
                at(&app, 9)..at(&app, 11)
            ]
        );
        let sixth = at(&app, 6);
        assert!(toggle(&mut app, view, stamp, sixth, rect));
        assert_eq!(
            collapsed(&app, view).len(),
            2,
            "an arrow opens a manual fold"
        );
        apply(&mut app, view, stamp, FoldAction::UnfoldAll);
        assert!(collapsed(&app, view).is_empty());
    }
    #[test]
    fn vim_zf_folds_the_lines_it_is_given_and_never_more_than_exist() {
        let text: String = (0..6).map(|n| format!("line {n}\n")).collect();
        let mut app = AppState::new();
        let view = app.workspace.test_open_view("plain.txt".into(), text);
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        let at = |app: &AppState, line: usize| app.workspace.documents[&id].buffer.line_start(line);
        apply(
            &mut app,
            view,
            stamp,
            FoldAction::FoldLines { first: 2, last: 2 },
        );
        assert!(
            collapsed(&app, view).is_empty(),
            "one line has nothing to hide"
        );
        apply(
            &mut app,
            view,
            stamp,
            FoldAction::FoldLines { first: 1, last: 3 },
        );
        assert_eq!(collapsed(&app, view), vec![at(&app, 1)..at(&app, 4)]);
        apply(
            &mut app,
            view,
            stamp,
            FoldAction::FoldLines {
                first: 4,
                last: 900,
            },
        );
        assert_eq!(
            collapsed(&app, view).len(),
            2,
            "a line past the end is the last line"
        );
    }
    #[test]
    fn collapsed_folds_survive_a_session_and_are_dropped_for_a_changed_file() {
        use crate::app::workspace_session::{hydrate_editor_layout_with, saved_app_editor_layout};
        let text: String = (0..12).map(|n| format!("line {n}\n")).collect();
        let mut app = AppState::new();
        let view = app
            .workspace
            .test_open_view("plain.txt".into(), text.clone());
        let id = app.workspace.view_document(view).unwrap();
        let stamp = app.workspace.documents[&id].stamp(id);
        let at = |app: &AppState, line: usize| app.workspace.documents[&id].buffer.line_start(line);
        select(&mut app, &[((1, 2), (3, 3)), ((6, 0), (9, 0))]);
        apply(&mut app, view, stamp, FoldAction::FoldSelection);
        let expected = vec![at(&app, 1)..at(&app, 4), at(&app, 6)..at(&app, 9)];
        assert_eq!(collapsed(&app, view), expected);
        let layout = saved_app_editor_layout(&app).unwrap();
        let json = serde_json::to_string(&layout).unwrap();
        assert_eq!(json.matches("\"head\"").count(), 2);
        let restore = |contents: String| {
            let mut restored = AppState::new();
            hydrate_editor_layout_with(
                &mut restored,
                Some(serde_json::from_str(&json).unwrap()),
                move |_| Ok(contents.clone()),
            );
            restored
        };
        let mut same = restore(text.clone());
        let view = same.workspace.active().unwrap();
        // Saving before the folds are applied keeps them for the next run.
        assert_eq!(saved_app_editor_layout(&same), Some(layout.clone()));
        sync(&mut same);
        assert_eq!(collapsed(&same, view), expected);
        assert_eq!(saved_app_editor_layout(&same), Some(layout));
        // The same length of text, but not the same lines.
        let mut changed = restore(text.replace("line 6", "LINE 6"));
        let view = changed.workspace.active().unwrap();
        sync(&mut changed);
        assert_eq!(collapsed(&changed, view), vec![at(&app, 1)..at(&app, 4)]);
        let mut shorter = restore("line 0\nline 1\n".into());
        let view = shorter.workspace.active().unwrap();
        sync(&mut shorter);
        assert!(collapsed(&shorter, view).is_empty());
        assert!(
            !serde_json::to_string(&saved_app_editor_layout(&shorter).unwrap())
                .unwrap()
                .contains("folds")
        );
    }
    #[test]
    fn a_selection_of_any_size_folds_in_a_document_of_any_size() {
        const LINES: usize = 400_000;
        let text: String = (0..LINES).map(|n| format!("row {n}\n")).collect();
        let mut app = AppState::new();
        let view = app.workspace.test_open_view("huge.log".into(), text);
        let id = app.workspace.view_document(view).unwrap();
        let doc = &app.workspace.documents[&id];
        assert!(doc.buffer.len() > 1024 * 1024 && doc.buffer.line_count() > 100_000);
        let stamp = doc.stamp(id);
        let (from, to) = (doc.buffer.line_start(10), doc.buffer.line_start(LINES - 10));
        select(&mut app, &[((10, 0), (LINES - 10, 0))]);
        apply(&mut app, view, stamp, FoldAction::FoldSelection);
        assert_eq!(collapsed(&app, view), vec![from..to]);
        let rect = lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0);
        let map = super::super::editing::projection(&app, view, rect);
        assert_eq!(map.len(), LINES + 1 - (LINES - 10 - 10 - 1));
        assert_eq!(map.source_line(10), 10);
        assert_eq!(map.source_line(11), LINES - 10);
    }
    #[test]
    fn a_document_over_a_megabyte_and_a_hundred_thousand_lines_folds_like_a_small_one() {
        // Blocks of three lines: more than 8192 of them, past both former size limits.
        const BLOCKS: usize = 40_000;
        let text: String = (0..BLOCKS)
            .map(|n| format!("fn f{n}() {{\n    body();\n}}\n"))
            .collect();
        assert!(text.len() > 1024 * 1024);
        let mut app = AppState::new();
        let view = app.workspace.test_open_view("big.rs".into(), text);
        let id = app.workspace.view_document(view).unwrap();
        let doc = &app.workspace.documents[&id];
        assert!(doc.buffer.line_count() > 100_000);
        let stamp = doc.stamp(id);
        let ranges: Vec<_> = (0..BLOCKS)
            .map(|n| doc.buffer.line_start(n * 3)..doc.buffer.line_start(n * 3 + 3))
            .collect();
        publish_syntax(&mut app, stamp, Some(Arc::from(ranges.as_slice())));
        assert_eq!(
            app.editor.editing.folding.available[&id].ranges.len(),
            BLOCKS
        );
        // Only the headers on screen are listed, wherever the screen is.
        assert_eq!(markers(&app, view, &(0..30)).len(), 10);
        let far = BLOCKS * 3 - 30..BLOCKS * 3;
        let shown = markers(&app, view, &far);
        assert_eq!(shown.len(), 10);
        assert!(shown.iter().all(|m| far.contains(&m.line) && !m.collapsed));
        let rect = lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0);
        let before = super::super::editing::projection(&app, view, rect).len();
        let near_end = ranges[BLOCKS - 5].start;
        assert!(toggle(&mut app, view, stamp, near_end, rect));
        assert!(toggle(&mut app, view, stamp, ranges[3].start, rect));
        let map = super::super::editing::projection(&app, view, rect);
        assert!(map.folded());
        assert_eq!(map.len(), before - 4);
        let end = ranges[BLOCKS - 5].start;
        let hidden = app.workspace.documents[&id]
            .buffer
            .line_start(BLOCKS * 3 - 13);
        assert!(map.hidden(&app.workspace.documents[&id].buffer, hidden));
        assert!(map.hidden(&app.workspace.documents[&id].buffer, end + 14));
        assert!(
            markers(&app, view, &(BLOCKS * 3 - 15..BLOCKS * 3))
                .iter()
                .any(|m| m.start == near_end && m.collapsed)
        );
    }
    #[test]
    fn folds_belong_to_views_and_map_only_across_edits_outside_the_region() {
        let (mut app, view, stamp, start, end) = fixture();
        let rect = lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0);
        assert!(toggle(&mut app, view, stamp, start, rect));
        assert_eq!(super::super::editing::projection(&app, view, rect).len(), 4);
        let left = app.workspace.active_pane();
        let right = app.workspace.split(left, Direction::Right).unwrap();
        let peer = app.workspace.pane(right).unwrap().active().unwrap();
        assert!(collapsed(&app, peer).is_empty());
        assert_eq!(collapsed(&app, view).len(), 1);
        app.workspace.activate_pane(left);
        let mut ed = app.workspace.active_editor_mut().unwrap();
        ed.set_cursor(0);
        loog_editor_core::normal::insert(&mut ed, "新\n");
        sync(&mut app);
        assert_eq!(collapsed(&app, view), vec![start + 4..end + 4]);
        let id = app.workspace.view_document(view).unwrap();
        let header = app.workspace.documents[&id].buffer.line_end(2);
        app.workspace
            .active_editor_mut()
            .unwrap()
            .set_cursor(header);
        app.workspace
            .active_editor_mut()
            .unwrap()
            .set_line_ending(loog_editor_core::text::LineEnding::Lf)
            .unwrap();
        sync(&mut app);
        assert_eq!(
            collapsed(&app, view).len(),
            1,
            "metadata-only changes preserve structure"
        );
        app.workspace.activate_pane(right);
        let body = app.workspace.active_editor().unwrap().line_start(3);
        let mut ed = app.workspace.active_editor_mut().unwrap();
        ed.set_cursor(body);
        loog_editor_core::normal::insert(&mut ed, "change");
        sync(&mut app);
        assert!(collapsed(&app, view).is_empty());
    }
    #[test]
    fn navigation_skips_hidden_lines_and_search_reveal_expands_the_target() {
        let (mut app, view, stamp, start, _) = fixture();
        let rect = lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0);
        app.workspace.active_editor_mut().unwrap().set_cursor(start);
        toggle(&mut app, view, stamp, start, rect);
        assert!(super::super::editing::move_displayed(
            &mut app,
            loog_editor_core::commands::Command::Move(
                loog_editor_core::normal::Movement::Down,
                false
            )
        ));
        assert_eq!(app.workspace.active_editor().unwrap().line_col().0, 4);
        let body = app.workspace.active_editor().unwrap().line_start(2);
        app.workspace
            .active_editor_mut()
            .unwrap()
            .select_range(body + 2..body + 6);
        super::super::editor::reveal_cursor(&mut app, rect);
        assert!(collapsed(&app, view).is_empty());
        assert_eq!(
            app.workspace.active_editor().unwrap().selected_text(),
            Some("body")
        );
    }
    #[test]
    fn stale_ranges_and_deferred_intents_cannot_change_another_view_or_revision() {
        let (mut app, view, stamp, start, _) = fixture();
        let intent = Intent {
            view,
            generation: app.workspace.view(view).unwrap().input_generation,
            cursor: 0,
            action: FoldAction::FoldAll,
        };
        app.editor.editing.folding.pending.insert(
            stamp.document,
            Pending {
                stamp,
                handle: None,
                timer: None,
                intent: Some(intent),
            },
        );
        app.workspace
            .test_open_view("other.txt".into(), "other".into());
        let range = start..TEXT.find("tail").unwrap();
        publish_syntax(
            &mut app,
            stamp,
            Some(Arc::from(std::slice::from_ref(&range))),
        );
        assert!(collapsed(&app, view).is_empty());
        assert!(!toggle(
            &mut app,
            view,
            stamp,
            start,
            lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0)
        ));
        app.workspace.set_active(view);
        loog_editor_core::normal::insert(&mut app.workspace.active_editor_mut().unwrap(), "new\n");
        publish_syntax(
            &mut app,
            stamp,
            Some(Arc::from(std::slice::from_ref(&range))),
        );
        sync(&mut app);
        // The answer for the old text only keeps its arrow in place meanwhile; it cannot
        // be folded, as the check below shows.
        assert_eq!(markers(&app, view, &(0..100)).len(), 1);
        assert!(!toggle(
            &mut app,
            view,
            stamp,
            start,
            lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0)
        ));
    }
    /// Reading the line breaks from the text finds the same lines as the line index does,
    /// for short lines, lines past the reach, CRLF and a text that ends with a break.
    #[test]
    fn lines_read_from_the_text_are_the_lines_the_index_finds() {
        let mut texts = vec![
            "a\nbb\r\nccc\n\ndddd\n".to_owned(),
            "no break at all".to_owned(),
            "\n\n\n".to_owned(),
            "é\nü\nx".to_owned(),
        ];
        // A line past the reach, between short ones.
        texts.push(format!("head\n{}\ntail\nlast", "x".repeat(10_000)));
        let mut seed = 0x2545_f491_u64;
        let mut next = move |limit: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % limit.max(1)
        };
        for text in &texts {
            let buffer = TextBuffer::new(text);
            // Only offsets between characters, as a syntax tree gives them.
            let boundaries: Vec<usize> = text
                .char_indices()
                .map(|(at, _)| at)
                .chain([text.len()])
                .collect();
            for _ in 0..2_000 {
                let a = boundaries[next(boundaries.len())];
                let b = boundaries[next(boundaries.len())];
                let range = a.min(b)..a.max(b);
                if range.is_empty() {
                    continue;
                }
                assert_eq!(
                    lines_around(&buffer, &range).unwrap_or_else(|| lines_of(&buffer, &range)),
                    lines_of(&buffer, &range),
                    "{range:?} in {text:?}"
                );
            }
        }
    }

    #[test]
    fn nested_and_crossing_ranges_and_hidden_selection_are_normalized() {
        let buffer = TextBuffer::new("0\n1\n2\n3\n4\n5\n6\n7");
        let ranges = [0..8, 2..6, 4..12];
        let found = normalize(&buffer, &ranges);
        assert_eq!(found.len(), 2, "crossing ranges are rejected");
        let (mut app, view, stamp, start, _) = fixture();
        let a = app.workspace.active_editor().unwrap().line_start(2);
        app.workspace
            .active_editor_mut()
            .unwrap()
            .select_range(a + 2..a + 6);
        toggle(
            &mut app,
            view,
            stamp,
            start,
            lgui::prelude::UiRect::new(0.0, 0.0, 500.0, 300.0),
        );
        assert!(app.workspace.active_editor().unwrap().selection().is_none());
        assert_eq!(app.workspace.active_editor().unwrap().line_col().0, 1);
    }
}
