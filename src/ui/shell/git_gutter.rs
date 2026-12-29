//! What Git says beside the text: the bars of changed lines, the peek of one
//! change opened from its bar, and who last changed the line at the caret.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::*;
use crate::domain::notification_center::Severity;
use crate::features::git::actions::BlockAction;
use crate::features::git::blame::{is_uncommitted, BlameCache, BlameKey};
use crate::features::git::diff_document::{ChangeBlock, DiffDocument, DiffRow, DiffRowKind};
use crate::features::git::error::GitErrorKind;
use crate::features::git::{DiffTarget, GitError, GitResult, LineChange};
use crate::features::localization::{tr, tr_with};
use loog_editor_core::text::Selection;
use loog_ui::forms::Variant;
use crate::infrastructure::git::CliGitBackend;

const HEADER: f32 = 30.0;
const MOST_ROWS: usize = 14;
/// How far left of the gutter's edge a press is still on the change bar.
const BAR_REACH: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PeekHit {
    Close,
    Next,
    Previous,
    Discard,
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
}

enum Arrival {
    Peek(PathBuf, usize, Result<Option<Hunk>, String>),
    Blame(BlameKey, Vec<crate::features::git::BlameLine>),
}

#[derive(Default)]
pub(crate) struct GitGutter {
    peek: Option<Peek>,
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

    /// The changed lines of the file in `pane`, numbered from one.
    fn changes_of(&self, pane: PaneId) -> Option<(PathBuf, &BTreeMap<usize, LineChange>)> {
        let (_, path) = self.pane_path(pane)?;
        let changes = self.git.snapshot.as_ref()?.line_changes.get(&path)?;
        Some((path, changes))
    }

    /// Readies the code to draw what Git says of the file in `pane`.
    pub(super) fn mark_git(&mut self, pane: PaneId) {
        self.code.changes = self.changes_of(pane).and_then(|(path, _)| {
            Some((self.git.snapshot.as_ref()?.line_changes.clone(), path))
        });
        self.code.blame = self.blame_label(pane);
    }

    /// Who last changed the line at the caret, and the line, numbered from
    /// zero. A file with unsaved edits shows nothing: Git blames the disk.
    fn blame_label(&mut self, pane: PaneId) -> Option<(usize, String)> {
        if !self.settings.git_inline_blame || self.workspace.active_pane() != pane {
            return None;
        }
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
        let editor = self.workspace.editor(pane)?;
        let line = editor.buffer().line_of(editor.cursor());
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
        let found = lines.get(line)?;
        let label = if is_uncommitted(found) {
            tr("Not committed yet").to_owned()
        } else {
            format!("{}, {} · {}", found.author, super::history::relative_time(found.author_time), found.summary)
        };
        Some((line, label))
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

    /// A press on the right edge of the gutter opens the change of its line.
    pub(super) fn press_change_bar(&mut self, pane: PaneId, x: f32, line: usize) -> bool {
        let Some(view) = self.view_of(pane) else { return false };
        let Some(editor) = self.workspace.editor(pane) else { return false };
        let edge = view.area.x + self.code.gutter(editor.buffer());
        if x < edge - BAR_REACH || !self.changes_of(pane).is_some_and(|(_, changes)| changes.contains_key(&(line + 1))) {
            return false;
        }
        self.toggle_peek(pane, line + 1);
        true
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
        let Some((_, path)) = self.pane_path(pane) else { return };
        let Some(repository) = self.git.snapshot.as_ref().and_then(|s| s.repository_for_path(&path)) else { return };
        let Some(relative) = repository.relative_path(&path) else { return };
        let root = repository.worktree_root.clone();
        self.git_gutter.peek = Some(Peek { pane, path: path.clone(), line, content: None });
        self.in_background(move || {
            let result = load(&root, &relative, line).map_err(|error| error.user_message());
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
            buttons: vec![(tr("Discard"), Command::DiscardHunk), (tr("Cancel"), Command::Dismiss)],
            selected: 1,
        });
    }

    pub(super) fn discard_hunk(&mut self) {
        self.dialog = None;
        let Some(Peek { content: Some(Ok(Some(hunk))), .. }) = self.git_gutter.peek.take() else { return };
        let waker = self.waker.clone();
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
        let shown = total.min(MOST_ROWS);
        let more = total - shown;
        let height = HEADER + (shown.max(1) + usize::from(more > 0)) as f32 * row + 8.0;
        let below = last_top + row + 2.0;
        let top = if below + height <= view.area.y + view.area.h {
            below
        } else {
            (first_top - height - 2.0).max(view.area.y + 2.0)
        };
        let card = Rect::new(view.area.x + gutter, top, (view.area.w - gutter - 16.0).max(240.0), height);
        loog_ui::kit::surface(canvas, &self.controls.ui, card);
        self.hits.push(card, Hit::Panel);

        let staged = hunk.as_ref().is_some_and(|hunk| hunk.target == DiffTarget::HeadToIndex);
        let title = match at {
            Some(at) => {
                let values = [("index", (at + 1).to_string()), ("total", runs.len().to_string())];
                let values = [(values[0].0, values[0].1.as_str()), (values[1].0, values[1].1.as_str())];
                if staged {
                    tr_with("Staged change {index} of {total}", &values)
                } else {
                    tr_with("Change {index} of {total}", &values)
                }
            }
            None if staged => tr("Staged change").to_owned(),
            None => tr("Change").to_owned(),
        };
        canvas.text(card.x + 10.0, card.y + (HEADER - UI_SIZE) * 0.5, UI_SIZE, c().text_dim, &title);
        let mut right = card.x + card.w - 6.0;
        let mut buttons = vec![(tr("Close"), PeekHit::Close), (tr("Next"), PeekHit::Next), (tr("Previous"), PeekHit::Previous)];
        if hunk.as_ref().is_some_and(|hunk| hunk.target != DiffTarget::HeadToIndex) {
            buttons.push((tr("Discard"), PeekHit::Discard));
        }
        for (label, hit) in buttons {
            let wide = canvas.text_width(UI_SIZE, label) + 18.0;
            right -= wide;
            let button = Rect::new(right, card.y + 4.0, wide, HEADER - 8.0);
            self.control(canvas, button, label, Variant::Ghost, Hit::GitPeek(hit));
            right -= 2.0;
        }
        canvas.fill(Rect::new(card.x, card.y + HEADER, card.w, 1.0), c().border);

        let body = card.y + HEADER + 2.0;
        // Where the baseline of a row of the card is.
        let low = |index: usize| body + index as f32 * row + row * 0.5 + self.code.font_size * 0.36;
        let lows: Vec<f32> = (0..shown.max(1) + 1).map(low).collect();
        if let Some(message) = message {
            canvas.text(card.x + 10.0, body + (row - UI_SIZE) * 0.5, UI_SIZE, c().text_dim, &message);
            return;
        }
        let Some(hunk) = hunk else { return };
        let colors = c().diff;
        let shaped: Vec<_> = hunk
            .rows
            .iter()
            .take(MOST_ROWS)
            .map(|line| {
                let (back, sign_color, sign) = match line.kind {
                    DiffRowKind::Deletion => (colors.del_bg, colors.del_fg, "-"),
                    _ => (colors.add_bg, colors.add_fg, "+"),
                };
                (back, sign_color, self.code.shape(sign), self.code.shape(&line.text.replace('\t', "    ")))
            })
            .collect();
        canvas.clip(Rect::new(card.x + 1.0, body, card.w - 2.0, height - HEADER - 4.0), |canvas| {
            for (index, (back, sign_color, sign, line)) in shaped.iter().enumerate() {
                canvas.fill(Rect::new(card.x + 1.0, body + index as f32 * row, card.w - 2.0, row), *back);
                canvas.line_glyphs(card.x + 8.0, lows[index], sign, *sign_color);
                canvas.line_glyphs(card.x + 24.0, lows[index], line, c().text);
            }
            if more > 0 {
                let note = tr_with("… {count} more lines", &[("count", &more.to_string())]);
                canvas.text(card.x + 10.0, body + shown as f32 * row + (row - UI_SIZE) * 0.5, UI_SIZE, c().text_faint, &note);
            }
        });
    }
}
