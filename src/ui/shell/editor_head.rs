//! The bar over the text of a file that a repository holds: who changed its
//! lines, its history and its changes, each one press away.

use super::super::kit::text_top;
use super::*;
use crate::features::localization::tr;
use crate::features::settings::registry::Value;

const HEAD_H: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorAct {
    Blame,
    InlineBlame,
    History,
    Changes,
}

impl Shell {
    /// Takes the bar's height off each editor of a file in a repository.
    pub(super) fn place_editor_heads(&mut self) {
        self.headed.clear();
        let merged = self.merge.as_ref().and_then(|merge| merge.placed).map(|(pane, _)| pane);
        for at in 0..self.views.len() {
            let (pane, area) = self.views[at];
            if Some(pane) == merged || area.h <= 2.0 * HEAD_H || !self.shows_held_text(pane) {
                continue;
            }
            self.headed.push((pane, Rect::new(area.x, area.y, area.w, HEAD_H)));
            self.views[at].1 = Rect::new(area.x, area.y + HEAD_H, area.w, area.h - HEAD_H);
        }
    }

    /// Whether the pane shows the text of a file that is in a repository, not
    /// a page, a comparison or a preview.
    fn shows_held_text(&self, pane: PaneId) -> bool {
        if self.workspace.core.pane_page(pane).is_some() || self.workspace.editor(pane).is_none() {
            return false;
        }
        let Some(view) = self.workspace.pane(pane).and_then(|state| state.active()) else { return false };
        if self.workspace.diff_tab(view).is_some() || self.reading_view(pane).is_some() {
            return false;
        }
        let document = self.workspace.view_document(view).and_then(|id| self.workspace.core.documents.get(&id));
        let Some(document) = document.filter(|d| d.preview.is_none() && d.open_error.is_none()) else { return false };
        let Some(path) = document.meta.resource.local_path() else { return false };
        !crate::domain::media::is_raster(path)
            && self.git.snapshot.as_ref().is_some_and(|snapshot| snapshot.repository_for_path(path).is_some())
    }

    /// The tabs of a pane, over the whole of it: what stands beside or above
    /// the text is under them too.
    pub(super) fn strip_of(&self, pane: PaneId) -> Option<Rect> {
        let area = self.pane_area_of(pane)?;
        let held = |list: &[(PaneId, Rect)]| list.iter().find(|(held, _)| *held == pane).map(|(_, r)| *r);
        let merged = self.merge.as_ref().and_then(|merge| merge.placed).filter(|(held, _)| *held == pane);
        let full = merged.map(|(_, full)| full).or_else(|| held(&self.headed)).or_else(|| held(&self.blamed));
        let full = full.unwrap_or(area);
        Some(Rect::new(full.x, full.y - TABS_H, full.w, TABS_H))
    }

    /// The repository of the file in `pane` and the file's path in it.
    pub(super) fn held_file(&self, pane: PaneId) -> Option<(PathBuf, PathBuf)> {
        let file = self.workspace.pane_document(pane)?;
        let path = self.workspace.core.documents.get(&file)?.meta.resource.local_path()?;
        let repository = self.git.snapshot.as_ref()?.repository_for_path(path)?;
        Some((repository.worktree_root.clone(), repository.relative_path(path)?))
    }

    pub(super) fn draw_editor_head(&mut self, canvas: &mut Canvas<'_>, pane: PaneId) {
        let Some((_, bar)) = self.headed.iter().find(|(held, _)| *held == pane).copied() else { return };
        let Some((root, path)) = self.held_file(pane) else { return };
        canvas.fill(bar, c().bg);
        loog_ui::display::rule(canvas, Rect::new(bar.x, bar.y + bar.h - 1.0, bar.w, 1.0), c().border);
        // Only the shown repository's changes are known.
        let shown = self.git.repository().is_some_and(|r| r.worktree_root == root);
        let changed = !shown || self.git.entries.iter().any(|entry| entry.request.path == path);
        let acts = [
            (EditorAct::Changes, tr("Changes"), false),
            (EditorAct::History, tr("History"), false),
            (EditorAct::InlineBlame, tr("Inline Blame"), self.settings.git_inline_blame),
            (EditorAct::Blame, tr("Blame"), self.blame_column),
        ];
        let mut right = bar.x + bar.w - 8.0;
        for (act, label, on) in acts {
            if act == EditorAct::Changes && !changed {
                continue;
            }
            let wide = canvas.text_width(UI_SIZE, label) + 16.0;
            if right - wide < bar.x + 4.0 {
                break;
            }
            right -= wide;
            let spot = Rect::new(right, bar.y + 3.0, wide, 23.0);
            super::controls::pressed_face(canvas, &mut self.controls.ui, spot, label, on);
            self.hits.push(spot, Hit::EditorHead(pane, act));
            right -= 4.0;
        }
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let room = (right - bar.x - 20.0).max(0.0);
        canvas.text_fit(bar.x + 12.0, text_top(bar, UI_SIZE), room, UI_SIZE, c().text, &name);
    }

    pub(super) fn press_editor_head(&mut self, pane: PaneId, act: EditorAct) {
        let Some((root, path)) = self.held_file(pane) else { return };
        self.workspace.core.activate_pane(pane);
        self.focus = Focus::Text;
        match act {
            EditorAct::Blame => self.blame_column = !self.blame_column,
            EditorAct::InlineBlame => {
                let on = !self.settings.git_inline_blame;
                self.change_setting("git_inline_blame", super::settings_page::Change::Set(Value::Bool(on)));
            }
            EditorAct::History => {
                self.choose_repository(&root);
                self.history.show_file();
                self.show_dock(super::dock::Dock::Commits);
            }
            EditorAct::Changes => {
                self.choose_repository(&root);
                if let Some(entry) = self.git.entries.iter().position(|e| e.request.path == path) {
                    self.open_change(entry, Some(pane));
                }
            }
        }
    }
}
