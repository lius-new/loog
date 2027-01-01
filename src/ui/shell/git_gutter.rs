//! What Git says beside the text: the bars of changed lines, the peek of one
//! change opened from its bar, and who last changed the line at the caret.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::*;
use super::search_panel::tool_button;
use loog_ui::display::scroll_bar;
use loog_ui::kit::hot;
use loog_ui::motion::{channel, HOVER};
use crate::domain::notification_center::Severity;
use crate::ui::code::{CHANGE_BAR, FOLD, FOLD_PAD};
use crate::features::git::actions::BlockAction;
use crate::features::git::blame::{is_uncommitted, BlameCache, BlameKey};
use crate::features::git::diff_document::{ChangeBlock, DiffDocument, DiffRow, DiffRowKind};
use crate::features::git::error::GitErrorKind;
use crate::features::git::{DiffTarget, GitError, GitResult, LineChange};
use crate::features::git::diff::{DiffHunk, DiffLine, FileDiff, UnifiedDiff};
use crate::features::git::snapshot::{line_changes, line_edits};
use crate::ui::code::LineChanges;
use crate::features::localization::{tr, tr_with};
use loog_editor_core::text::Selection;
use crate::ui::code::View;
use loog_editor_core::text::DisplayMap;
use crate::infrastructure::git::CliGitBackend;

const HEADER: f32 = 34.0;
/// As many rows as the card shows before it scrolls.
const MOST_ROWS: usize = 12;
/// How far left of the gutter's end a fold arrow reaches.
const ARROW_REACH: f32 = FOLD_PAD + FOLD + 3.0;
/// The narrowest the card is drawn, where there is room.
const LEAST_WIDE: f32 = 420.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PeekHit {
    Close,
    Next,
    Previous,
    Discard,
    /// The changed lines, which scroll.
    Body,
}

/// One change block of the file, as the diff tab stages or discards it.
#[derive(Clone)]
struct Hunk {
    root: PathBuf,
    relative: PathBuf,
    /// `HeadToIndex` for a staged change, `IndexToWorktree` otherwise.
    target: DiffTarget,
    block: ChangeBlock,
    rows: Vec<DiffRow>,
    /// The 1-based lines the change spans in the file.
    lines: RangeInclusive<usize>,
}

struct Peek {
    pane: PaneId,
    path: PathBuf,
    /// The 1-based line whose bar was pressed.
    line: usize,
    /// `None` while loading; `Ok(None)` when no change covers the line.
    content: Option<Result<Option<Hunk>, String>>,
    /// How far the lines are scrolled.
    scroll: f32,
}

enum Arrival {
    Peek(PathBuf, usize, Result<Option<Hunk>, String>),
    Blame(BlameKey, Vec<crate::features::git::BlameLine>),
    Marks(FileId, Marks),
}

/// The marks beside one open file, kept until its text or what that is
/// compared with changes.
struct Marks {
    version: u64,
    base: Arc<str>,
    lines: Arc<LineChanges>,
}

impl Marks {
    fn of(path: PathBuf, version: u64, base: Arc<str>, text: &str) -> Self {
        let lines = Arc::new(BTreeMap::from([(path, line_changes(&base, text))]));
        Self { version, base, lines }
    }
}

/// Text longer than this, the committed one counted with it, is compared away
/// from the interface.
const COMPARE_HERE: usize = 512 * 1024;

/// The change between `base` and unsaved `text` that covers file line `line`,
/// as the diff of a saved file would give it.
fn unsaved_hunk(root: &Path, relative: &Path, base: &str, text: &str, line: usize) -> Option<Hunk> {
    let (old, new): (Vec<&str>, Vec<&str>) = (base.lines().collect(), text.lines().collect());
    // A side with no lines is numbered by the line before it.
    let start = |range: &std::ops::Range<usize>| range.start + usize::from(!range.is_empty());
    let hunks = line_edits(base, text)
        .into_iter()
        .map(|(was, is)| DiffHunk {
            old_start: start(&was),
            old_lines: was.len(),
            new_start: start(&is),
            new_lines: is.len(),
            header: String::new(),
            lines: old[was.clone()]
                .iter()
                .map(|line| DiffLine::Deletion((*line).to_owned()))
                .chain(new[is.clone()].iter().map(|line| DiffLine::Addition((*line).to_owned())))
                .collect(),
        })
        .collect();
    let file = FileDiff { old_path: Some(relative.to_path_buf()), new_path: Some(relative.to_path_buf()), hunks, ..FileDiff::default() };
    let target = DiffTarget::HeadToWorktree;
    let document = DiffDocument::from_unified(root.to_path_buf(), relative.to_path_buf(), target, UnifiedDiff { files: vec![file] });
    let (block, rows) = hunk_at(&document, line)?;
    Some(Hunk { root: root.to_path_buf(), relative: relative.to_path_buf(), target, block, rows, lines: block_lines(&block) })
}

#[derive(Default)]
pub(crate) struct GitGutter {
    marks: HashMap<FileId, Marks>,
    /// The files whose text is being compared elsewhere.
    comparing: HashSet<FileId>,
    peek: Option<Peek>,
    /// The pane whose change bar the pointer is on.
    pub(super) pointed: Option<PaneId>,
    blame: BlameCache,
    arrived: Arc<Mutex<Vec<Arrival>>>,
}

/// The 1-based file lines `block` covers, as the gutter marks them: a removal
/// is marked on the line after it.
fn block_lines(block: &ChangeBlock) -> RangeInclusive<usize> {
    if block.new_lines == 0 {
        let line = block.new_start + 1;
        line..=line
    } else {
        block.new_start..=block.new_start + block.new_lines - 1
    }
}

/// The change of `document` that covers file line `line`, with its rows.
fn hunk_at(document: &DiffDocument, line: usize) -> Option<(ChangeBlock, Vec<DiffRow>)> {
    let starts = document.change_starts(false);
    document.blocks.iter().zip(starts.iter()).find(|(block, _)| block_lines(block).contains(&line)).map(
        |(block, &start)| {
            let rows = document
                .rows
                .iter_from(start)
                .take_while(|row| matches!(row.kind, DiffRowKind::Addition | DiffRowKind::Deletion))
                .collect();
            (*block, rows)
        },
    )
}

/// Runs of adjacent changed lines, for "change i of n" and the arrows.
fn change_runs(changes: &BTreeMap<usize, LineChange>) -> Vec<RangeInclusive<usize>> {
    let mut runs: Vec<RangeInclusive<usize>> = Vec::new();
    for &line in changes.keys() {
        match runs.last_mut() {
            Some(run) if *run.end() + 1 >= line => *run = *run.start()..=line,
            _ => runs.push(line..=line),
        }
    }
    runs
}

/// The unstaged change at `line`, or else the staged one.
fn load(root: &Path, relative: &Path, line: usize) -> GitResult<Option<Hunk>> {
    let service = crate::infrastructure::git::service()?;
    for target in [DiffTarget::IndexToWorktree, DiffTarget::HeadToIndex] {
        let diff = service.backend().parsed_full_diff(root, target, std::slice::from_ref(&relative.to_path_buf()))?;
        let document = DiffDocument::from_unified(root.to_path_buf(), relative.to_path_buf(), target, diff);
        if let Some((block, rows)) = hunk_at(&document, line) {
            return Ok(Some(Hunk {
                root: root.to_path_buf(),
                relative: relative.to_path_buf(),
                target,
                block,
                rows,
                lines: block_lines(&block),
            }));
        }
    }
    Ok(None)
}

/// Takes `block` back out of the file on disk.
fn discard(backend: &CliGitBackend, root: &Path, path: &Path, target: DiffTarget, block: ChangeBlock) -> GitResult<()> {
    let raw = backend.zero_context_diff(root, target, path)?;
    let diff = crate::features::git::diff::split_raw_diff(&raw)?;
    let place = |b: (usize, usize, usize, usize)| b == (block.old_start, block.old_lines, block.new_start, block.new_lines);
    let hunk = diff
        .hunks
        .iter()
        .find(|hunk| place((hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines)))
        .ok_or_else(|| GitError::new(GitErrorKind::Conflict, "The change moved since the diff was shown. Try again."))?;
    let patch = diff
        .patch(hunk)
        .ok_or_else(|| GitError::new(GitErrorKind::Unsupported, "New, deleted and renamed files are staged as a whole."))?;
    debug_assert!(BlockAction::Discard != BlockAction::Stage);
    backend.apply_zero_context_patch(root, &patch, false, true)
}

impl Shell {
    /// The file of `pane` on disk, if it has one.
    fn pane_path(&self, pane: PaneId) -> Option<(FileId, PathBuf)> {
        let file = self.workspace.pane_document(pane)?;
        let path = self.workspace.core.documents.get(&file)?.meta.resource.local_path()?;
        Some((file, path.to_path_buf()))
    }

    /// Source Control reads what is on screen against what was committed, and
    /// shows the repository of the tab in front.
    pub(super) fn follow_git(&mut self) {
        let panes = self.workspace.core.pane_ids();
        let open = panes.into_iter().filter_map(|pane| self.pane_path(pane)).map(|(_, path)| path).collect();
        self.git.follow_open(open);
        self.follow_repository();
    }

    /// The changed lines of the file in `pane`, numbered from one.
    fn changes_of(&self, pane: PaneId) -> Option<(PathBuf, &BTreeMap<usize, LineChange>)> {
        let (file, path) = self.pane_path(pane)?;
        let changes = self.git_gutter.marks.get(&file)?.lines.get(&path)?;
        Some((path, changes))
    }

    /// Compares the text of `pane`, saved or not, with what was committed.
    fn refresh_marks(&mut self, pane: PaneId) {
        let Some((file, path)) = self.pane_path(pane) else { return };
        let base = self.git.snapshot.as_ref().and_then(|snapshot| snapshot.bases.get(&path)).cloned();
        let Some((base, document)) = base.zip(self.workspace.core.documents.get(&file)) else {
            self.git_gutter.marks.remove(&file);
            return;
        };
        if document.buffer.is_file_backed() {
            return;
        }
        let version = document.buffer.version();
        let held = self.git_gutter.marks.get(&file);
        if held.is_some_and(|held| held.version == version && Arc::ptr_eq(&held.base, &base)) {
            return;
        }
        let text = document.buffer.text();
        if text.len() + base.len() <= COMPARE_HERE {
            let marks = Marks::of(path, version, base, text);
            self.git_gutter.marks.insert(file, marks);
        } else if self.git_gutter.comparing.insert(file) {
            // The marks of the text before stay until these are ready.
            let text = text.to_owned();
            self.in_background(move || Arrival::Marks(file, Marks::of(path, version, base, &text)));
        }
    }

    /// Readies the code to draw what Git says of the file in `pane`.
    pub(super) fn mark_git(&mut self, pane: PaneId) {
        self.refresh_marks(pane);
        self.code.changes = self.pane_path(pane).and_then(|(file, path)| {
            Some((self.git_gutter.marks.get(&file)?.lines.clone(), path))
        });
        self.code.blame = self.blame_label(pane);
    }

    /// Who last changed the line at the caret, and the line, numbered from
    /// zero. A file with unsaved edits shows nothing: Git blames the disk.
    fn blame_label(&mut self, pane: PaneId) -> Option<(usize, String)> {
        if !self.settings.git_inline_blame || self.workspace.active_pane() != pane {
            return None;
        }
        let (_, lines) = self.blame_of(pane)?;
        let editor = self.workspace.editor(pane)?;
        let line = editor.buffer().line_of(editor.cursor());
        let found = lines.get(line)?;
        let label = if is_uncommitted(found) {
            tr("Not committed yet").to_owned()
        } else {
            format!("{}, {} · {}", found.author, super::history::relative_time(found.author_time), found.summary)
        };
        Some((line, label))
    }

    /// The repository of the file in `pane` and who last changed each of its
    /// lines, once that has been read. A file with unsaved edits has none: Git
    /// blames what is on the disk.
    pub(super) fn blame_of(&mut self, pane: PaneId) -> Option<(PathBuf, Arc<[crate::features::git::BlameLine]>)> {
        let (file, path) = self.pane_path(pane)?;
        let document = self.workspace.core.documents.get(&file)?;
        if document.is_dirty() {
            return None;
        }
        let version = document.buffer.version();
        let repository = self.git.snapshot.as_ref()?.repository_for_path(&path)?;
        let relative = repository.relative_path(&path)?;
        if relative.as_os_str().is_empty() {
            return None;
        }
        let key = BlameKey { path, head: repository.head_oid.clone(), revision: (loog_ui::core::id(&format!("{file:?}")), version) };
        let root = repository.worktree_root.clone();
        let Some(lines) = self.git_gutter.blame.lines(&key) else {
            if self.git_gutter.blame.begin(&key) {
                self.in_background(move || {
                    // A file Git cannot blame is kept as no lines, so that it
                    // is not asked again.
                    let lines = crate::infrastructure::git::service()
                        .and_then(|service| service.backend().blame(&root, &relative))
                        .unwrap_or_default();
                    Arrival::Blame(key, lines)
                });
            }
            return None;
        };
        let lines = lines.clone();
        Some((self.git.snapshot.as_ref()?.repository_for_path(&self.pane_path(pane)?.1)?.worktree_root.clone(), lines))
    }

    fn in_background(&self, work: impl FnOnce() -> Arrival + Send + 'static) {
        let arrived = self.git_gutter.arrived.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let arrival = work();
            arrived.lock().unwrap().push(arrival);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }

    pub(super) fn poll_git_gutter(&mut self) -> bool {
        let arrived = std::mem::take(&mut *self.git_gutter.arrived.lock().unwrap());
        let any = !arrived.is_empty();
        for arrival in arrived {
            match arrival {
                Arrival::Blame(key, lines) => self.git_gutter.blame.finish(key, lines),
                Arrival::Marks(file, marks) => {
                    self.git_gutter.comparing.remove(&file);
                    self.git_gutter.marks.insert(file, marks);
                }
                Arrival::Peek(path, line, content) => {
                    // Only the answer to the peek still open is kept.
                    if let Some(peek) = &mut self.git_gutter.peek {
                        if peek.path == path && peek.line == line {
                            peek.content = Some(content);
                        }
                    }
                }
            }
        }
        any
    }

    /// Whether `x` on `line`, counted from zero, is on the bar of its change,
    /// as wide as the bar gets when lit. Nothing else opens the change.
    fn on_change_bar(&self, pane: PaneId, x: f32, line: usize) -> bool {
        let Some(view) = self.view_of(pane) else { return false };
        let Some(editor) = self.workspace.editor(pane) else { return false };
        let edge = view.area.x + self.code.gutter(editor.buffer());
        (edge - CHANGE_BAR..edge + CHANGE_BAR).contains(&x)
            && self.changes_of(pane).is_some_and(|(_, changes)| changes.contains_key(&(line + 1)))
    }

    /// Whether a press at `(x, y)` in the gutter would fold or unfold a block
    /// from its arrow.
    pub(super) fn on_fold_arrow(&mut self, pane: PaneId, x: f32, y: f32) -> bool {
        let Some(view) = self.view_of(pane) else { return false };
        let Some(map) = self.display_map(pane) else { return false };
        let blocks = self.blocks(pane);
        let Some(editor) = self.workspace.editor(pane) else { return false };
        let line = map.source_line(self.code.row_at(&map, view, y));
        let headers: Vec<usize> = blocks.iter().map(|block| block.0).collect();
        let edge = view.area.x + self.code.gutter(editor.buffer());
        headers.contains(&line) && (edge - ARROW_REACH..edge - CHANGE_BAR).contains(&x)
    }

    /// Whether a change is open, loaded or not.
    #[cfg(test)]
    pub(super) fn peeking(&self) -> bool {
        self.git_gutter.peek.is_some()
    }

    /// A press on a changed line's bar opens its change.
    pub(super) fn press_change_bar(&mut self, pane: PaneId, x: f32, line: usize) -> bool {
        if !self.on_change_bar(pane, x, line) {
            return false;
        }
        self.toggle_peek(pane, line + 1);
        true
    }

    /// Widens the bar of the change the pointer is on, the whole run of it.
    /// Returns where each bar in view is taken hold of.
    pub(super) fn light_change_bars(&mut self, pane: PaneId, area: Rect, map: &DisplayMap, scroll: f32) -> Vec<Rect> {
        self.code.lit_changes.clear();
        let mut runs: Vec<(usize, usize, LineChange)> = Vec::new();
        for (&line, &change) in self.changes_of(pane).map(|(_, changes)| changes).into_iter().flatten() {
            match runs.last_mut() {
                Some(run) if run.1 + 1 == line && run.2 == change => run.1 = line,
                _ => runs.push((line, line, change)),
            }
        }
        let Some(editor) = self.workspace.editor(pane) else { return Vec::new() };
        let buffer = editor.buffer();
        let (gutter, row) = (self.code.gutter(buffer), self.code.line_height);
        let count = buffer.line_of(buffer.len()) + 1;
        let top_of = |line: usize| {
            let rows = if line < count { map.row_of(buffer, buffer.line_start(line)) } else { map.len() };
            area.y + rows as f32 * row - scroll
        };
        let shown: Vec<(usize, usize, Rect)> = runs
            .into_iter()
            .filter(|run| run.0 <= count)
            .filter_map(|(first, last, _)| {
                let (top, bottom) = (top_of(first - 1).max(area.y), top_of(last).min(area.y + area.h));
                let bar = Rect::new(area.x + gutter - CHANGE_BAR, top, CHANGE_BAR * 2.0, bottom - top);
                (bottom > top).then(|| (first - 1, last - 1, bar))
            })
            .collect();
        let (x, y) = self.pointer;
        let under = shown.iter().any(|run| self.controls.ui.points_at(run.2)).then(|| {
            let line = map.source_line(self.code.row_at(map, View { area, scroll: (0.0, scroll) }, y));
            self.on_change_bar(pane, x, line).then_some(line)
        });
        let under = under.flatten();
        match under {
            Some(_) => self.git_gutter.pointed = Some(pane),
            None if self.git_gutter.pointed == Some(pane) => self.git_gutter.pointed = None,
            None => {}
        }
        let bars = shown.iter().map(|run| run.2).collect();
        for (first, last, spot) in shown {
            let name = loog_ui::core::id(&format!("change bar {pane:?} {first}"));
            hot(&mut self.controls.ui, name, "Show change", spot);
            // A bar lights only where a press opens its change, not for the
            // pointer on a fold arrow beside it.
            let on = under.is_some_and(|line| (first..=last).contains(&line));
            let glow = self.controls.ui.fade(loog_ui::core::part(name, 1), channel::HOVER, on, HOVER);
            if glow > 0.0 {
                self.code.lit_changes.extend((first..=last).map(|line| (line, glow)));
            }
        }
        bars
    }

    pub(super) fn scroll_peek(&mut self, down: f32) -> bool {
        let step = down * self.code.line_height * 3.0;
        let Some(peek) = &mut self.git_gutter.peek else { return false };
        // The drawing keeps it within the lines.
        let next = (peek.scroll + step).max(0.0);
        std::mem::replace(&mut peek.scroll, next) != next
    }

    fn toggle_peek(&mut self, pane: PaneId, line: usize) {
        let shown = self.git_gutter.peek.as_ref().is_some_and(|peek| {
            peek.pane == pane
                && (peek.line == line || matches!(&peek.content, Some(Ok(Some(hunk))) if hunk.lines.contains(&line)))
        });
        if shown {
            self.git_gutter.peek = None;
        } else {
            self.open_change_peek(pane, line);
        }
    }

    fn open_change_peek(&mut self, pane: PaneId, line: usize) {
        let Some((file, path)) = self.pane_path(pane) else { return };
        let Some(repository) = self.git.snapshot.as_ref().and_then(|s| s.repository_for_path(&path)) else { return };
        let Some(relative) = repository.relative_path(&path) else { return };
        let root = repository.worktree_root.clone();
        // Git reads the disk, so unsaved text is compared here instead.
        let unsaved = self
            .workspace
            .core
            .documents
            .get(&file)
            .filter(|document| document.is_dirty())
            .and_then(|document| {
                let base = self.git.snapshot.as_ref()?.bases.get(&path)?.clone();
                Some((base, document.buffer.text().to_owned()))
            });
        self.git_gutter.peek = Some(Peek { pane, path: path.clone(), line, content: None, scroll: 0.0 });
        self.in_background(move || {
            let result = match unsaved {
                Some((base, text)) => Ok(unsaved_hunk(&root, &relative, &base, &text, line)),
                None => load(&root, &relative, line).map_err(|error| error.user_message()),
            };
            Arrival::Peek(path, line, result)
        });
    }

    pub(super) fn close_change_peek(&mut self) -> bool {
        self.git_gutter.peek.take().is_some()
    }

    pub(super) fn peek_hit(&mut self, hit: PeekHit) {
        match hit {
            PeekHit::Close => self.git_gutter.peek = None,
            PeekHit::Next => self.step_peek(1),
            PeekHit::Previous => self.step_peek(-1),
            PeekHit::Discard => self.ask_discard_hunk(),
            PeekHit::Body => {}
        }
    }

    fn step_peek(&mut self, by: isize) {
        let Some((pane, line)) = self.git_gutter.peek.as_ref().map(|peek| (peek.pane, peek.line)) else { return };
        let Some((_, changes)) = self.changes_of(pane) else { return };
        let runs = change_runs(changes);
        let Some(at) = runs.iter().position(|run| run.contains(&line)) else { return };
        let to = *runs[(at as isize + by).rem_euclid(runs.len() as isize) as usize].start();
        let Some(mut editor) = self.workspace.editor_mut(pane) else { return };
        let start = editor.buffer().line_start(to - 1);
        editor.set_selection(Selection::caret(start));
        self.follow = true;
        self.open_change_peek(pane, to);
    }

    fn ask_discard_hunk(&mut self) {
        let Some(Peek { pane, content: Some(Ok(Some(hunk))), .. }) = &self.git_gutter.peek else { return };
        let (pane, count) = (*pane, hunk.block.new_lines.max(hunk.block.old_lines));
        let name = hunk.relative.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let dirty = self
            .workspace
            .pane_document(pane)
            .and_then(|id| self.workspace.core.documents.get(&id))
            .is_some_and(|document| document.is_dirty());
        if dirty {
            self.tell(Severity::Warning, tr("Save or revert the open editor changes before discarding."));
            return;
        }
        self.dialog = Some(Dialog {
            title: tr("Discard this change?").into(),
            message: tr_with(
                "The changed lines ({count}) in {name} will be lost. This cannot be undone.",
                &[("count", &count.to_string()), ("name", &name)],
            ),
            parts: Vec::new(),
            link: None,
            buttons: vec![(tr("Discard"), Command::DiscardHunk), (tr("Cancel"), Command::Dismiss)],
            selected: 1,
        });
    }

    pub(super) fn discard_hunk(&mut self) {
        self.dialog = None;
        let Some(Peek { content: Some(Ok(Some(hunk))), .. }) = self.git_gutter.peek.take() else { return };
        let waker = self.waker.clone();
        // The file may belong to another repository than the one shown.
        self.choose_repository(&hunk.root);
        self.git.run(waker, tr("Discarded the change").into(), move |backend, _| {
            discard(backend, &hunk.root, &hunk.relative, hunk.target, hunk.block)
        });
    }

    /// The card of the change being looked at, under its lines or else above.
    pub(super) fn draw_change_peek(&mut self, canvas: &mut Canvas<'_>) {
        let Some(peek) = &self.git_gutter.peek else { return };
        let (pane, line) = (peek.pane, peek.line);
        if self.covered() && self.dialog.is_none() {
            return;
        }
        // The file the peek is of has to be the one still shown.
        if self.pane_path(pane).map(|(_, path)| path).as_ref() != Some(&peek.path) {
            self.git_gutter.peek = None;
            return;
        }
        let runs = self.changes_of(pane).map(|(_, changes)| change_runs(changes)).unwrap_or_default();
        let at = runs.iter().position(|run| run.contains(&line));
        let Some(peek) = &self.git_gutter.peek else { return };
        let (message, hunk) = match &peek.content {
            None => (Some(tr("Loading change…").to_owned()), None),
            Some(Err(error)) => (Some(error.clone()), None),
            Some(Ok(None)) => (Some(tr("This change is no longer in the file.").to_owned()), None),
            Some(Ok(Some(hunk))) => (None, Some(hunk.clone())),
        };
        let lines = hunk.as_ref().map_or(line..=line, |hunk| hunk.lines.clone());
        let Some(view) = self.view_of(pane) else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let buffer = editor.buffer();
        let last = buffer.line_of(buffer.len());
        let offsets = [*lines.start(), *lines.end()].map(|line| buffer.line_start((line - 1).min(last)));
        let gutter = self.code.gutter(buffer);
        let (Some((_, first_top)), Some((_, last_top))) =
            (self.point_of(pane, offsets[0]), self.point_of(pane, offsets[1]))
        else {
            return;
        };
        let row = self.code.line_height;
        // The block scrolled out of view takes its card with it.
        if last_top + row < view.area.y || first_top > view.area.y + view.area.h {
            return;
        }
        let total = hunk.as_ref().map_or(0, |hunk| hunk.rows.len());
        let shown = total.clamp(1, MOST_ROWS);
        let height = HEADER + shown as f32 * row + 9.0;
        let below = last_top + row + 2.0;
        let top = if below + height <= view.area.y + view.area.h {
            below
        } else {
            (first_top - height - 2.0).max(view.area.y + 2.0)
        };

        // Two columns of line numbers, the sign, and the words.
        let highest = hunk.as_ref().and_then(|hunk| hunk.rows.iter().flat_map(|one| [one.old_line, one.new_line]).flatten().max());
        let column = self.code.column;
        let numbers = (highest.unwrap_or(line).max(10).ilog10() + 1) as f32 * column;
        let lead = 10.0 + numbers * 2.0 + 10.0 + 12.0 + column + 8.0;
        let columns = |text: &str| text.chars().map(|ch| if ch == '\t' { 4 } else if ch >= '\u{2e80}' { 2 } else { 1 }).sum::<usize>();
        let longest = hunk.as_ref().map_or(0, |hunk| hunk.rows.iter().map(|one| columns(&one.text)).max().unwrap_or(0));
        let most = (view.area.w - gutter - 16.0).max(240.0);
        let wide = (lead + longest as f32 * column + 24.0).max(LEAST_WIDE).min(most);
        let card = Rect::new(view.area.x + gutter, top, wide, height);
        loog_ui::cards::card(canvas, &self.controls.ui, card);
        self.controls.block(card);
        self.hits.push(card, Hit::Panel);

        // The head: which change, how much of it, and what can be done.
        let staged = hunk.as_ref().is_some_and(|hunk| hunk.target == DiffTarget::HeadToIndex);
        let title = match at {
            Some(at) => {
                let (index, total) = ((at + 1).to_string(), runs.len().to_string());
                let values = [("index", index.as_str()), ("total", total.as_str())];
                if staged {
                    tr_with("Staged change {index} of {total}", &values)
                } else {
                    tr_with("Change {index} of {total}", &values)
                }
            }
            None if staged => tr("Staged change").to_owned(),
            None => tr("Change").to_owned(),
        };
        let head = Rect::new(card.x, card.y, card.w, HEADER);
        let colors = c().diff;
        canvas.font(loog_render::Font::SANS, |canvas| {
            let y = loog_ui::kit::line_top(head, UI_SIZE);
            let mut x = card.x + 12.0;
            canvas.text(x, y, UI_SIZE, c().text, &title);
            x += canvas.text_width(UI_SIZE, &title) + 12.0;
            let Some(hunk) = &hunk else { return };
            for (count, sign, ink) in [(hunk.block.new_lines, "+", colors.add_fg), (hunk.block.old_lines, "-", colors.del_fg)] {
                if count > 0 {
                    let said = format!("{sign}{count}");
                    canvas.text(x, y, UI_SIZE, ink, &said);
                    x += canvas.text_width(UI_SIZE, &said) + 8.0;
                }
            }
        });
        let mut buttons = vec![
            (icondata::VsClose, tr("Close"), PeekHit::Close),
            (icondata::VsArrowDown, tr("Next Change"), PeekHit::Next),
            (icondata::VsArrowUp, tr("Previous Change"), PeekHit::Previous),
        ];
        if hunk.as_ref().is_some_and(|hunk| hunk.target != DiffTarget::HeadToIndex) {
            buttons.push((icondata::VsDiscard, tr("Discard"), PeekHit::Discard));
        }
        for (index, (icon, label, hit)) in buttons.into_iter().enumerate() {
            let r = Rect::new(card.x + card.w - 30.0 - index as f32 * 26.0, card.y + (HEADER - 24.0) * 0.5, 24.0, 24.0);
            tool_button(canvas, &mut self.controls.ui, &mut self.hits, r, icon, label, false, Hit::GitPeek(hit));
        }
        loog_ui::cards::rule(canvas, &self.controls.ui, card, card.y + HEADER);

        let body = Rect::new(card.x + 1.0, card.y + HEADER + 5.0, card.w - 2.0, shown as f32 * row);
        if let Some(message) = message {
            canvas.font(loog_render::Font::SANS, |canvas| {
                canvas.text(card.x + 12.0, loog_ui::kit::line_top(Rect::new(body.x, body.y, body.w, row), UI_SIZE), UI_SIZE, c().text_dim, &message);
            });
            return;
        }
        let Some(hunk) = hunk else { return };
        self.hits.push(body, Hit::GitPeek(PeekHit::Body));
        let length = total as f32 * row;
        let offset = self.git_gutter.peek.as_ref().map_or(0.0, |peek| peek.scroll).min((length - body.h).max(0.0));
        // Only the rows in view are shaped.
        let first = (offset / row) as usize;
        let shaped: Vec<_> = hunk
            .rows
            .iter()
            .enumerate()
            .skip(first)
            .take(MOST_ROWS + 1)
            .map(|(index, one)| {
                let (back, ink, sign) = match one.kind {
                    DiffRowKind::Deletion => (colors.del_bg, colors.del_fg, "-"),
                    _ => (colors.add_bg, colors.add_fg, "+"),
                };
                let number = |line: Option<usize>| line.map_or_else(String::new, |line| line.to_string());
                let [old, new] = [one.old_line, one.new_line].map(|line| self.code.shape(&number(line)));
                (index, back, ink, old, new, self.code.shape(sign), self.code.shape(&one.text.replace('\t', "    ")))
            })
            .collect();
        let (scale, size) = (canvas.scale(), self.code.font_size);
        canvas.clip(body, |canvas| {
            for (index, back, ink, old, new, sign, words) in &shaped {
                let y = body.y + *index as f32 * row - offset;
                let baseline = y + row * 0.5 + size * 0.36;
                canvas.fill(Rect::new(body.x, y, body.w, row), *back);
                let mut right = card.x + 10.0 + numbers;
                for number in [old, new] {
                    canvas.line_glyphs(right - number.width / scale, baseline, number, c().text_faint);
                    right += numbers + 10.0;
                }
                canvas.line_glyphs(card.x + lead - column - 8.0, baseline, sign, *ink);
                canvas.line_glyphs(card.x + lead, baseline, words, c().text);
            }
        });
        let next = scroll_bar(canvas, &mut self.controls.ui, loog_ui::core::id("bar change peek"), body, length, offset, false);
        if let Some(peek) = &mut self.git_gutter.peek {
            peek.scroll = next;
        }
    }

}
