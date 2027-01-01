//! What the editor shows of a whole file at once: the conflicts Git reports,
//! with the buttons that settle them, and the marks along the right edge.

use std::ops::Range;
use std::rc::Rc;

use super::*;
use crate::domain::notification_center::Severity;
use crate::features::git::conflict::{resolution_edit, shifted, ConflictRegion, Resolution};
use crate::features::localization::tr;
use loog_editor_core::text::{DisplayMap, EditKind};
use loog_ui::forms::Variant;

/// How wide the lane of the marks is, at the right edge of a pane: that of
/// the scrollbar, which draws over them.
const LANE: f32 = 12.0;
const SHORTEST: f32 = 3.0;
/// The strip of the block the caret is in, inside the lane's right side.
const BLOCK: f32 = 2.0;
const BLOCK_INK: Color = Color::rgb(0x8399b3);

impl Shell {
    /// The conflicts of the file in `pane`, where they are in the text as it
    /// is now. Git reads the disk, so one the unsaved edits touch is left out.
    pub(super) fn conflicts_of(&self, pane: PaneId) -> Rc<Vec<ConflictRegion>> {
        let found = self.workspace.pane_document(pane).and_then(|file| {
            let document = self.workspace.core.documents.get(&file)?;
            let path = document.meta.resource.local_path()?;
            let regions = self.git.snapshot.as_ref()?.conflicts.get(path)?;
            Some(if document.is_dirty() {
                shifted(regions, &document.saved_text, &document.buffer.text_snapshot())
            } else {
                regions.to_vec()
            })
        });
        Rc::new(found.unwrap_or_default())
    }

    /// The buttons that keep a side of each conflict, on its opening line at
    /// the right, where the text of a marker rarely reaches.
    pub(super) fn draw_conflict_actions(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        let regions = self.code.conflicts.clone();
        if regions.is_empty() || self.merging(pane) {
            return;
        }
        let row = self.code.line_height;
        // Where the merge view would fit; a narrow pane has room for the
        // sides' names alone.
        let three_way = area.w >= super::merge_view::NARROWEST && self.conflicted_file(pane).is_some();
        let narrow = area.w < 640.0;
        for region in regions.iter() {
            let Some(editor) = self.workspace.editor(pane) else { return };
            let buffer = editor.buffer();
            let line = region.start - 1;
            if line > buffer.line_of(buffer.len()) {
                continue;
            }
            let start = buffer.line_start(line);
            let Some((_, top)) = self.point_of(pane, start) else { continue };
            if top < area.y || top + row > area.y + area.h {
                continue;
            }
            let mut right = area.x + area.w - LANE - 8.0;
            let accept = |resolution| Hit::Conflict(pane, region.start, resolution);
            let pick = |long: &'static str, short: &'static str| if narrow { short } else { long };
            let mut actions = vec![
                (accept(Resolution::Both), pick(tr("Accept Both"), tr("Both"))),
                (accept(Resolution::Incoming), pick(tr("Accept Incoming"), tr("Incoming"))),
                (accept(Resolution::Current), pick(tr("Accept Current"), tr("Current"))),
            ];
            // Drawn from the right, so this stands after the three.
            if three_way {
                actions.insert(0, (Hit::OpenThreeWay(pane), pick(tr("Open Three-Way View"), tr("Three-Way"))));
            }
            for (hit, label) in actions {
                let wide = canvas.text_width(UI_SIZE, label) + 16.0;
                right -= wide;
                let button = Rect::new(right, top + 1.0, wide, row - 2.0);
                canvas.fill(button, c().surface);
                self.control(canvas, button, label, Variant::Secondary, hit);
                right -= 4.0;
            }
        }
    }

    pub(super) fn resolve_conflict(&mut self, pane: PaneId, start: usize, resolution: Resolution) {
        let regions = self.conflicts_of(pane);
        let Some(region) = regions.iter().find(|region| region.start == start) else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let text = editor.buffer().text_snapshot();
        let Some((range, replacement)) = resolution_edit(&text, region, resolution) else {
            self.tell(Severity::Warning, tr("The file changed since Git looked at it. Save it and try again."));
            return;
        };
        self.workspace.core.activate_pane(pane);
        let Some(mut editor) = self.workspace.editor_mut(pane) else { return };
        let _ = editor.replace(range, &replacement, EditKind::Other);
        self.follow = true;
    }

    /// The lines inside the innermost block around the caret of `pane`,
    /// where indent guides are shown.
    pub(super) fn active_block(&mut self, pane: PaneId) -> Option<(usize, usize)> {
        if !self.editor_settings(pane).indent_guides {
            return None;
        }
        let blocks = self.blocks(pane);
        let editor = self.workspace.editor(pane)?;
        let line = editor.buffer().line_of(editor.cursor());
        let around = blocks.iter().filter(|block| block.0 <= line && line <= block.1);
        around.min_by_key(|block| block.1 - block.0).map(|block| (block.0 + 1, block.1))
    }

    /// Ticks where the whole file has changes, problems and matches.
    pub(super) fn draw_rulers(
        &self,
        canvas: &mut Canvas<'_>,
        pane: PaneId,
        area: Rect,
        map: &DisplayMap,
        content: f32,
        marks: &[Range<usize>],
        underlines: &[(Range<usize>, Color)],
        block: Option<(usize, usize)>,
    ) {
        let Some(editor) = self.workspace.editor(pane) else { return };
        let buffer = editor.buffer();
        let row = self.code.line_height;
        let scale = area.h / content.max(area.h);
        let last = buffer.line_of(buffer.len());
        let row_of = |offset: usize| map.row_of(buffer, offset.min(buffer.len()));
        let mut tick = |x: f32, wide: f32, first: usize, rows: usize, color: Color| {
            let top = (area.y + first as f32 * row * scale).min(area.y + area.h - SHORTEST);
            let tall = (rows as f32 * row * scale).max(SHORTEST);
            canvas.fill(Rect::new(x, top, wide, tall), color);
        };
        let right = area.x + area.w;
        // Where the text of the find box, the selection or the word at the
        // caret appears.
        for found in marks {
            tick(right - LANE + 1.0, LANE - 2.0, row_of(found.start), 1, c().accent.fade(0.6));
        }
        if let Some((all, path)) = &self.code.changes {
            let colors = c().diff;
            for (&line, change) in all.get(path).into_iter().flatten() {
                let color = match change {
                    crate::features::git::LineChange::Added => colors.add_mark,
                    crate::features::git::LineChange::Modified => colors.mod_mark,
                    crate::features::git::LineChange::Deleted => colors.del_mark,
                };
                tick(right - LANE + 1.0, 4.0, row_of(buffer.line_start((line - 1).min(last))), 1, color);
            }
        }
        for region in self.code.conflicts.iter() {
            let first = row_of(buffer.line_start((region.start - 1).min(last)));
            let end = row_of(buffer.line_start(region.end.min(last)));
            tick(right - LANE + 1.0, 4.0, first, end.saturating_sub(first).max(1), c().warning);
        }
        // The most serious problem of a line is drawn last, over the others.
        for (found, color) in underlines {
            tick(right - 5.0, 3.0, row_of(found.start), 1, *color);
        }
        if let Some((first, end)) = block {
            let first = row_of(buffer.line_start(first.min(last)));
            let after = if end < last { row_of(buffer.line_start(end + 1)) } else { map.len() };
            tick(right - BLOCK, BLOCK, first, after.saturating_sub(first).max(1), BLOCK_INK);
        }
    }
}
