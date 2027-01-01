//! A conflicted file with what each side holds beside it. The column in the
//! middle is the editor itself, so the result is edited as any text is, and
//! the buttons over it are those that settle a conflict in the editor.

use std::ops::Range;
use std::path::PathBuf;

use super::super::icons;
use super::*;
use crate::domain::notification_center::Severity;
use crate::features::git::conflict::{ConflictRegion, Resolution};
use crate::features::git::ChangeGroup;
use crate::features::localization::{tr, tr_with};
use loog_editor_core::text::{EditKind, Selection};
use loog_ui::forms::{icon_button, Variant};

/// The room of the bar over the columns, and of their captions under it.
const BAR_H: f32 = 34.0;
const CAPTION_H: f32 = 26.0;
/// A pane narrower than this keeps to the editor alone.
pub(super) const NARROWEST: f32 = 480.0;
/// The room of a side's line numbers.
const NUMBERS_W: f32 = 40.0;

pub(super) struct MergeView {
    /// The file, in full and as its repository names it.
    path: PathBuf,
    relative: PathBuf,
    root: PathBuf,
    sides: [Side; 2],
    /// The pane it lies over, and all of that pane's room.
    pub(super) placed: Option<(PaneId, Rect)>,
    /// Set while the file is saved, to be marked resolved once it is.
    staging: bool,
    /// Set until the caret has been put at the first conflict.
    seeking: bool,
    /// The text as it was first seen in conflict, to start over from.
    original: Option<String>,
}

/// What one side of the conflict holds, current first and incoming second.
struct Side {
    name: String,
    lines: Vec<String>,
    /// How many lines the editor runs ahead of this side.
    offset: isize,
    /// Its lines that are in conflict.
    marked: Vec<Range<usize>>,
}

impl Side {
    fn new(name: String, text: &str) -> Side {
        let lines = text.lines().map(str::to_owned).collect();
        Side { name, lines, offset: 0, marked: Vec::new() }
    }

    /// Finds the side's part of each conflict of the editor's `lines`, and
    /// keeps level with the one nearest the line `top`.
    fn follow(&mut self, lines: &[&str], blocks: impl Iterator<Item = Range<usize>>, top: usize) {
        self.marked.clear();
        let mut from = 0;
        let mut nearest = usize::MAX;
        for block in blocks {
            let start = block.start.saturating_sub(1);
            let Some(wanted) = lines.get(start..block.end.saturating_sub(1)) else { continue };
            if wanted.is_empty() {
                continue;
            }
            let found = self.lines[from..]
                .windows(wanted.len())
                .position(|held| held.iter().zip(wanted).all(|(a, b)| a == b.trim_end_matches('\r')));
            let Some(at) = found.map(|at| at + from) else { continue };
            from = at + wanted.len();
            self.marked.push(at..from);
            if start.abs_diff(top) < nearest {
                nearest = start.abs_diff(top);
                self.offset = start as isize - at as isize;
            }
        }
    }
}

impl Shell {
    /// Opens a conflicted file with both sides beside it.
    pub(super) fn open_merge(&mut self, relative: PathBuf) {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        let read = crate::infrastructure::git::service().and_then(|service| {
            let backend = service.backend();
            let [ours, theirs] = backend.conflict_sides(&root, &relative)?;
            Ok((ours, theirs, backend.incoming_name(&root)?))
        });
        let (ours, theirs, incoming) = match read {
            Ok(found) => found,
            Err(error) => return self.tell(Severity::Error, error.user_message()),
        };
        // A side that deleted the file has no text to set beside it.
        let (Some(ours), Some(theirs)) = (ours, theirs) else {
            return self.tell(Severity::Warning, tr("One side deleted this file. Keep or take it from its menu."));
        };
        let current = match self.git.repository().map(|r| &r.head) {
            Some(crate::features::git::HeadState::Branch(name)) => name.clone(),
            _ => "HEAD".into(),
        };
        let path = root.join(&relative);
        self.merge = Some(MergeView {
            path: path.clone(),
            relative,
            root,
            sides: [Side::new(current, &ours), Side::new(incoming, &theirs)],
            placed: None,
            staging: false,
            seeking: true,
            original: None,
        });
        self.open_path(path, OpenMode::Permanent);
    }

    /// The repository of the file in `pane` and the file's path in it.
    fn held_file(&self, pane: PaneId) -> Option<(PathBuf, PathBuf)> {
        let file = self.workspace.pane_document(pane)?;
        let path = self.workspace.core.documents.get(&file)?.meta.resource.local_path()?;
        let repository = self.git.snapshot.as_ref()?.repository_for_path(path)?;
        Some((repository.worktree_root.clone(), repository.relative_path(path)?))
    }

    /// The file in `pane` as its repository names it, when it is one of the
    /// shown repository's conflicts.
    pub(super) fn conflicted_file(&self, pane: PaneId) -> Option<PathBuf> {
        let (root, path) = self.held_file(pane)?;
        self.git.repository().filter(|r| r.worktree_root == root)?;
        let conflicted = |entry: &crate::features::git::ChangeEntry| {
            entry.group == ChangeGroup::Conflicts && entry.request.path == path
        };
        self.git.entries.iter().any(conflicted).then_some(path)
    }

    pub(super) fn open_three_way(&mut self, pane: PaneId) {
        if let Some(path) = self.conflicted_file(pane) {
            self.workspace.core.activate_pane(pane);
            self.open_merge(path);
        }
    }

    /// Whether the merge view takes the sides of `pane`, where its bar
    /// settles the conflicts in place of the buttons in the text.
    pub(super) fn merging(&self, pane: PaneId) -> bool {
        self.merge.as_ref().and_then(|merge| merge.placed).is_some_and(|(held, _)| held == pane)
    }

    /// The caret goes to the first conflict once the file is read, which
    /// brings it into view.
    fn seek_conflict(&mut self, pane: PaneId, regions: &[ConflictRegion]) {
        let Some(first) = regions.first() else { return };
        let Some(merge) = self.merge.as_mut().filter(|merge| merge.seeking) else { return };
        merge.seeking = false;
        let Some(mut editor) = self.workspace.editor_mut(pane) else { return };
        let at = editor.buffer().line_start(first.start - 1);
        editor.set_selection(Selection::caret(at));
        self.follow = true;
    }

    /// The pane that shows the file being merged.
    fn merge_pane(&self) -> Option<PaneId> {
        let merge = self.merge.as_ref()?;
        self.views.iter().map(|(pane, _)| *pane).find(|&pane| {
            let document = self.workspace.pane_document(pane).and_then(|id| self.workspace.core.documents.get(&id));
            document.and_then(|document| document.meta.resource.local_path()) == Some(merge.path.as_path())
        })
    }

    /// Narrows the file's pane to the middle column, which is all the editor
    /// has of it.
    pub(super) fn place_merge(&mut self) {
        let pane = self.merge_pane();
        let Some(merge) = &mut self.merge else { return };
        merge.placed = None;
        let Some(pane) = pane else { return };
        let Some((_, area)) = self.views.iter_mut().find(|(id, _)| *id == pane) else { return };
        if area.w < NARROWEST {
            return;
        }
        merge.placed = Some((pane, *area));
        let side = (area.w * 0.28).floor();
        let head = BAR_H + CAPTION_H;
        *area = Rect::new(area.x + side, area.y + head, area.w - 2.0 * side, (area.h - head).max(1.0));
    }

    /// Puts the text back as it was in conflict, as one edit that can be
    /// undone.
    pub(super) fn start_merge_over(&mut self) {
        let Some((pane, _)) = self.merge.as_ref().and_then(|merge| merge.placed) else { return };
        let Some(original) = self.merge.as_ref().and_then(|merge| merge.original.clone()) else { return };
        self.workspace.core.activate_pane(pane);
        let Some(mut editor) = self.workspace.editor_mut(pane) else { return };
        let all = 0..editor.buffer().len();
        let _ = editor.replace(all, &original, EditKind::Other);
        if let Some(merge) = &mut self.merge {
            merge.seeking = true;
        }
    }

    /// Marks the file resolved, saving it first. A file that still holds
    /// markers is left as it is.
    pub(super) fn finish_merge(&mut self) {
        let Some((pane, _)) = self.merge.as_ref().and_then(|merge| merge.placed) else { return };
        let Some(id) = self.workspace.pane_document(pane) else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let marked = editor
            .buffer()
            .text_snapshot()
            .lines()
            .any(|line| line.starts_with("<<<<<<<") || line.starts_with(">>>>>>>"));
        if marked {
            return self.tell(Severity::Warning, tr("Resolve the remaining conflicts first"));
        }
        if self.workspace.core.documents.get(&id).is_some_and(|document| document.is_dirty()) {
            self.save_document(id);
        }
        if let Some(merge) = &mut self.merge {
            merge.staging = true;
        }
        self.stage_merged();
    }

    /// Stages the merged file once its save has reached the disk.
    fn stage_merged(&mut self) {
        let Some(merge) = self.merge.as_ref().filter(|merge| merge.staging) else { return };
        let Some((pane, _)) = merge.placed else { return };
        let Some(id) = self.workspace.pane_document(pane) else { return };
        if self.saving.contains_key(&id) {
            return;
        }
        // A save that failed has said why; the view stays for another try.
        if self.workspace.core.documents.get(&id).is_some_and(|document| document.is_dirty()) {
            if let Some(merge) = &mut self.merge {
                merge.staging = false;
            }
            return;
        }
        let Some(merge) = self.merge.take() else { return };
        self.choose_repository(&merge.root);
        self.git_act(git_panel::GitAct::MarkResolved(merge.relative));
    }

    /// The bar and the two sides around the editor of `pane`.
    pub(super) fn draw_merge(&mut self, canvas: &mut Canvas<'_>, pane: PaneId) {
        self.stage_merged();
        let Some((held, full)) = self.merge.as_ref().and_then(|merge| merge.placed) else { return };
        let Some(area) = self.pane_area_of(pane).filter(|_| held == pane) else { return };
        let regions = self.conflicts_of(pane);
        self.seek_conflict(pane, &regions);
        let row = self.code.line_height;
        let scroll = self.workspace.scroll(pane).1;
        let first = (scroll / row).floor().max(0.0) as usize;
        let top = self.display_map(pane).map_or(first, |map| map.source_line(first));
        if let (Some(editor), Some(merge)) = (self.workspace.editor(pane), &mut self.merge) {
            let text = editor.buffer().text_snapshot();
            if merge.original.is_none() && !regions.is_empty() {
                merge.original = Some(text.to_string());
            }
            let lines: Vec<&str> = text.split('\n').collect();
            let [current, incoming] = &mut merge.sides;
            current.follow(&lines, regions.iter().map(|region| region.current.clone()), top);
            incoming.follow(&lines, regions.iter().map(|region| region.incoming.clone()), top);
        }
        self.draw_merge_bar(canvas, pane, full, &regions);

        let Some(merge) = &self.merge else { return };
        let left = Rect::new(full.x, area.y, area.x - full.x, area.h);
        let right = Rect::new(area.x + area.w, area.y, full.x + full.w - area.x - area.w, area.h);
        let captions = Rect::new(full.x, full.y + BAR_H, full.w, CAPTION_H);
        canvas.fill(captions, c().sidebar);
        let titles = [
            (left, tr("Current"), merge.sides[0].name.as_str()),
            (area, tr("Result"), tr("editable")),
            (right, tr("Incoming"), merge.sides[1].name.as_str()),
        ];
        for (column, title, name) in titles {
            let (x, y) = (column.x + 10.0, captions.y + 6.0);
            let end = column.x + column.w - 6.0;
            canvas.text_fit(x, y, (end - x).max(0.0), 11.0, c().text_bright, title);
            let past = x + 8.0 + canvas.text_width(11.0, title);
            canvas.text_fit(past, y, (end - past).max(0.0), 11.0, c().text_faint, name);
        }
        loog_ui::display::rule(canvas, Rect::new(full.x, captions.y + CAPTION_H - 1.0, full.w, 1.0), c().border);

        let Some(merge) = &self.merge else { return };
        let colors = c().diff;
        let tints = [colors.add_mark, colors.mod_mark];
        // Partly scrolled, as the editor between them is.
        let shift = scroll - first as f32 * row;
        for ((column, side), tint) in [left, right].into_iter().zip(&merge.sides).zip(tints) {
            canvas.fill(column, c().bg);
            canvas.clip(column, |canvas| {
                let start = top as isize - side.offset;
                let mut y = column.y - shift;
                for at in start.. {
                    if y >= column.y + column.h || at >= side.lines.len() as isize {
                        break;
                    }
                    if let Ok(at) = usize::try_from(at) {
                        if side.marked.iter().any(|marked| marked.contains(&at)) {
                            canvas.fill(Rect::new(column.x, y, column.w, row), tint.fade(0.16));
                        }
                        let number = (at + 1).to_string();
                        let wide = canvas.text_width(11.0, &number);
                        let text_y = y + (row - UI_SIZE * 1.4) * 0.5;
                        canvas.text(column.x + NUMBERS_W - 10.0 - wide, text_y, 11.0, c().text_faint, &number);
                        let room = Rect::new(column.x + NUMBERS_W, y, (column.w - NUMBERS_W - 4.0).max(0.0), row);
                        let line = side.lines[at].replace('\t', "    ");
                        canvas.clip(room, |canvas| {
                            canvas.text(room.x, text_y, UI_SIZE, c().text_dim, &line);
                        });
                    }
                    y += row;
                }
            });
            self.hits.push(column, Hit::MergeSide(pane));
        }
        for x in [area.x - 1.0, area.x + area.w] {
            loog_ui::display::rule(canvas, Rect::new(x, captions.y, 1.0, area.h + CAPTION_H), c().border);
        }
    }

    fn draw_merge_bar(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, full: Rect, regions: &[ConflictRegion]) {
        let Some(merge) = &self.merge else { return };
        // What is accepted is of the conflict the caret is in or nearest to.
        let caret = self.workspace.editor(pane).map_or(0, |editor| editor.buffer().line_of(editor.cursor()) + 1);
        let nearest = regions.iter().min_by_key(|region| {
            if region.lines().contains(&caret) {
                0
            } else {
                region.start.abs_diff(caret).min(region.end.abs_diff(caret))
            }
        });
        let nearest = nearest.map(|region| region.start);
        let changed = merge.original.as_deref().is_some_and(|original| {
            self.workspace.editor(pane).is_some_and(|editor| &*editor.buffer().text_snapshot() != original)
        });
        let bar = Rect::new(full.x, full.y, full.w, BAR_H);
        canvas.fill(bar, c().sidebar);
        loog_ui::display::rule(canvas, Rect::new(bar.x, bar.y + bar.h - 1.0, bar.w, 1.0), c().border);
        let name = merge.relative.display().to_string();
        let state = match regions.len() {
            0 => tr("No conflicts left").to_owned(),
            1 => tr("1 conflict").to_owned(),
            count => tr_with("{count} conflicts", &[("count", &count.to_string())]),
        };
        let mut right = bar.x + bar.w - 8.0;
        let close = Rect::new(right - 24.0, bar.y + 5.0, 24.0, 24.0);
        right -= 30.0;
        let id = loog_ui::core::id("merge close");
        icon_button(canvas, &mut self.controls.ui, id, close, tr("Close Merge View"), false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsClose, x, y, 13.0, ink.fade(0.75));
        });
        self.hits.push(close, Hit::MergeClose);
        let label = tr("Mark Resolved");
        let wide = canvas.text_width(UI_SIZE, label) + 18.0;
        right -= wide;
        self.control(canvas, Rect::new(right, bar.y + 5.0, wide, 24.0), label, Variant::Default, Hit::MergeDone);
        right -= 6.0;
        // A narrow bar names the sides alone.
        let narrow = bar.w < 720.0;
        let pick = |long: &'static str, short: &'static str| if narrow { short } else { long };
        if changed {
            let label = tr("Start Over");
            let wide = canvas.text_width(UI_SIZE, label) + 14.0;
            right -= wide;
            self.control(canvas, Rect::new(right, bar.y + 5.0, wide, 24.0), label, Variant::Ghost, Hit::MergeAgain);
            right -= 4.0;
        }
        if let Some(start) = nearest {
            let takes = [
                (Resolution::Both, pick(tr("Accept Both"), tr("Both"))),
                (Resolution::Incoming, pick(tr("Accept Incoming"), tr("Incoming"))),
                (Resolution::Current, pick(tr("Accept Current"), tr("Current"))),
            ];
            for (resolution, label) in takes {
                let wide = canvas.text_width(UI_SIZE, label) + 14.0;
                right -= wide;
                let spot = Rect::new(right, bar.y + 5.0, wide, 24.0);
                self.control(canvas, spot, label, Variant::Secondary, Hit::Conflict(pane, start, resolution));
                right -= 4.0;
            }
        }
        let room = (right - bar.x - 24.0).max(0.0);
        canvas.text_fit(bar.x + 12.0, bar.y + 9.0, room, UI_SIZE, c().text_bright, &name);
        let past = bar.x + 24.0 + canvas.text_width(UI_SIZE, &name);
        let ink = if regions.is_empty() { c().git.added_text } else { c().warning };
        canvas.text_fit(past, bar.y + 10.0, (right - past).max(0.0), 11.0, ink, &state);
    }
}
