//! A column beside the editor naming who last changed each line. A run of
//! lines of one commit is named once, and pressing it shows that commit in
//! the history.

use super::*;
use crate::features::git::blame::is_uncommitted;
use crate::features::localization::tr;

const COLUMN: f32 = 210.0;
/// A pane narrower than this keeps to the editor alone.
const NARROWEST: f32 = 420.0;

impl Shell {
    /// The tabs of a pane, over the whole of it: what stands beside the text
    /// is under them too.
    pub(super) fn strip_of(&self, pane: PaneId) -> Option<Rect> {
        let area = self.pane_area_of(pane)?;
        let held = |list: &[(PaneId, Rect)]| list.iter().find(|(held, _)| *held == pane).map(|(_, r)| *r);
        let merged = self.merge.as_ref().and_then(|merge| merge.placed).filter(|(held, _)| *held == pane);
        let full = merged.map(|(_, full)| full).or_else(|| held(&self.blamed)).unwrap_or(area);
        Some(Rect::new(full.x, full.y - TABS_H, full.w, TABS_H))
    }

    /// Narrows each editor of a file in a repository by the column's width.
    pub(super) fn place_blame(&mut self) {
        self.blamed.clear();
        if !self.settings.git_blame_column {
            return;
        }
        let merged = self.merge.as_ref().and_then(|merge| merge.placed).map(|(pane, _)| pane);
        for at in 0..self.views.len() {
            let (pane, area) = self.views[at];
            let page = self.workspace.core.pane_page(pane).is_some();
            if Some(pane) == merged || page || self.workspace.editor(pane).is_none() {
                continue;
            }
            let path = self.workspace.pane_document(pane).and_then(|id| self.workspace.core.documents.get(&id));
            let path = path.and_then(|document| document.meta.resource.local_path());
            let held = path.zip(self.git.snapshot.as_ref()).is_some_and(|(path, snapshot)| snapshot.repository_for_path(path).is_some());
            if !held || area.w < NARROWEST {
                continue;
            }
            let wide = COLUMN.min((area.w * 0.35).floor());
            self.blamed.push((pane, area));
            self.views[at].1 = Rect::new(area.x + wide, area.y, area.w - wide, area.h);
        }
    }

    pub(super) fn draw_blame(&mut self, canvas: &mut Canvas<'_>, pane: PaneId) {
        let Some(area) = self.pane_area_of(pane) else { return };
        let Some((_, full)) = self.blamed.iter().find(|(held, _)| *held == pane).copied() else { return };
        let column = Rect::new(full.x, area.y, area.x - full.x, area.h);
        canvas.fill(column, c().bg);
        loog_ui::display::rule(canvas, Rect::new(column.x + column.w - 1.0, column.y, 1.0, column.h), c().border);
        let lines = self.blame_of(pane).map(|(_, lines)| lines);
        let Some(map) = self.display_map(pane) else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let buffer = editor.buffer();
        let Some(lines) = lines else {
            let dirty = self.workspace.pane_document(pane).and_then(|id| self.workspace.core.documents.get(&id));
            let note = match dirty.is_some_and(|document| document.is_dirty()) {
                true => tr("Save to see the blame"),
                false => tr("Reading the blame…"),
            };
            canvas.text_fit(column.x + 10.0, column.y + 6.0, column.w - 20.0, 11.0, c().text_faint, note);
            return;
        };
        let row = self.code.line_height;
        let scroll = self.workspace.scroll(pane).1;
        let first = (scroll / row).floor().max(0.0) as usize;
        let last_line = buffer.line_of(buffer.len());
        let mut shown = Vec::new();
        let mut before: Option<(usize, &str)> = None;
        for at in first.. {
            let y = column.y + at as f32 * row - scroll;
            if y >= column.y + column.h {
                break;
            }
            let line = map.source_line(at);
            // A wrapped line is named once; so is the end of the rows.
            if before.is_some_and(|(held, _)| held == line) || line > last_line {
                if line > last_line {
                    break;
                }
                continue;
            }
            let Some(found) = lines.get(line) else { break };
            let starts = before.is_none_or(|(_, oid)| oid != found.oid);
            before = Some((line, &found.oid));
            shown.push((line, y, starts, found));
        }
        canvas.clip(column, |canvas| {
            for (line, y, starts, found) in shown {
                let spot = Rect::new(column.x, y, column.w, row);
                let uncommitted = is_uncommitted(found);
                let text_y = y + (row - 11.0 * 1.4) * 0.5;
                if starts {
                    loog_ui::display::rule(canvas, Rect::new(column.x, y, column.w - 1.0, 1.0), c().border.fade(0.6));
                    if uncommitted {
                        canvas.text_fit(column.x + 10.0, text_y, column.w - 20.0, 11.0, c().text_faint, tr("Not committed"));
                    } else {
                        let oid: String = found.oid.chars().take(7).collect();
                        canvas.text(column.x + 10.0, text_y, 11.0, c().accent, &oid);
                        let when = super::history::relative_time(found.author_time);
                        let end = column.x + column.w - 10.0 - canvas.text_width(11.0, &when);
                        canvas.text(end, text_y, 11.0, c().text_faint, &when);
                        let name = column.x + 16.0 + canvas.text_width(11.0, &oid);
                        canvas.text_fit(name, text_y, (end - name - 8.0).max(0.0), 11.0, c().text_dim, &found.author);
                    }
                }
                if !uncommitted {
                    let y = spot.y.max(column.y);
                    let held = Rect::new(spot.x, y, spot.w, (spot.y + row).min(column.y + column.h) - y);
                    let id = loog_ui::core::id(&format!("blame {pane:?} {line}"));
                    let over = self.controls.ui.pointed(id, &found.summary, held);
                    if over {
                        canvas.fill(held, c().text.fade(0.06));
                    }
                    loog_ui::surfaces::tooltip(canvas, &mut self.controls.ui, id, held, loog_ui::overlay::Side::Right, &found.summary, "");
                    self.hits.push(held, Hit::BlameLine(pane, line));
                }
            }
        });
    }

    /// Shows the commit that last changed `line` in the history.
    pub(super) fn show_blamed(&mut self, pane: PaneId, line: usize) {
        let Some((root, lines)) = self.blame_of(pane) else { return };
        let Some(found) = lines.get(line).filter(|found| !is_uncommitted(found)) else { return };
        self.show_dock(super::dock::Dock::Commits);
        self.choose_repository(&root);
        self.history.pick(root, found.oid.clone(), self.waker.clone());
    }
}
