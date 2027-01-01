//! The commit or stash picked: its changed files, and below them what it says
//! about itself.

use std::path::PathBuf;

use loog_render::{Font, Rect};
use loog_ui::forms::icon_button;
use loog_ui::kit::disclosure_of;

use super::controls::{link, mark_row};
use super::files::Naming;
use super::git_ops::PreviewKind;
use super::git_panel::GitAct;
use super::history::{relative_time, HistoryHit, RefKind};
use super::*;
use super::super::git::{tree_rows, ChangeRow};
use super::super::icons;
use super::super::kit::text_top;
use crate::features::git::ChangeKind;
use crate::features::localization::{tr, tr_with};

const PAD: f32 = 16.0;
const FILE_H: f32 = 22.0;
const INDENT: f32 = 12.0;
const LINE_H: f32 = 16.0;
const HEAD_H: f32 = 34.0;
const MIN_SUMMARY_H: f32 = 48.0;
const MAX_SUMMARY_H: f32 = 120.0;
const MIN_FILES_H: f32 = 60.0;
/// One line of the actions under a commit.
const ACT_H: f32 = 20.0;

/// Words kept to `width`, a word too long for it cut where it must be.
pub(super) fn wrap(canvas: &mut Canvas<'_>, text: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            if !line.is_empty() && canvas.text_width(12.0, &format!("{line}{}", word.trim_end())) > width {
                lines.push(std::mem::take(&mut line));
            }
            for c in word.chars() {
                line.push(c);
                if line.chars().count() > 1 && canvas.text_width(12.0, line.trim_end()) > width {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, c.to_string()));
                }
            }
        }
        lines.push(line);
    }
    lines
}

impl Shell {
    pub(super) fn draw_detail(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::History(HistoryHit::DetailArea));
        loog_ui::display::rule(canvas, Rect::new(area.x, area.y, 1.0, area.h), c().border);
        let inner = (area.w - PAD * 2.0).max(1.0);
        let Some(oid) = self.history.selected.clone() else {
            canvas.text_fit(area.x + PAD, area.y + 12.0, inner, 12.0, c().text_faint, tr("Select a commit or stash to see its changes."));
            return;
        };
        let (details, files) = match &self.history.detail {
            None => return,
            Some(Err(error)) => {
                canvas.text_fit(area.x + PAD, area.y + 12.0, inner, 12.0, c().error, error);
                return;
            }
            Some(Ok(read)) => (read.0.clone(), read.1.clone()),
        };
        let stash = self.history.picked_stash();
        let commit = self.history.commit_of(&oid);

        // What can be done with a commit stays at the foot; a stash has its
        // buttons beside its number.
        let acts_h = if commit.is_some() && stash.is_none() { self.draw_commit_acts(canvas, area) } else { 0.0 };
        // What it says about itself, the message first.
        let tall = area.h - acts_h;
        let summary_h = self
            .history
            .summary_h
            .map_or((tall * 0.30).min(MAX_SUMMARY_H), |h| h.clamp(MIN_SUMMARY_H, (tall - HEAD_H - MIN_FILES_H).max(MIN_SUMMARY_H)))
            .floor();
        let summary = Rect::new(area.x, area.y + tall - summary_h, area.w, summary_h);
        let mut lines: Vec<(Vec<(String, Color)>, f32)> = Vec::new();
        let mut body = false;
        for line in wrap(canvas, &details.message.replace('\t', "    "), inner) {
            body |= line.is_empty();
            lines.push((vec![(line, if body { c().text_soft } else { c().text })], LINE_H));
        }
        lines.push((Vec::new(), 6.0));
        let mut wrapped = |canvas: &mut Canvas<'_>, words: String, color: Color| {
            for line in wrap(canvas, &words, inner) {
                lines.push((vec![(line, color)], LINE_H));
            }
        };
        match &commit {
            Some(commit) => {
                wrapped(canvas, format!("{} <{}>", details.author, details.author_email), c().text_bright);
                wrapped(canvas, format!("{} · {}", details.date, relative_time(commit.timestamp)), c().text_muted);
            }
            None => wrapped(canvas, details.date.clone(), c().text_muted),
        }
        if details.files_changed > 0 {
            let many = if details.files_changed == 1 { "{count} file" } else { "{count} files" };
            let mut stats = vec![(tr_with(many, &[("count", &details.files_changed.to_string())]), c().text_soft)];
            if details.insertions > 0 {
                stats.push((format!("  +{}", details.insertions), c().diff.add_mark));
            }
            if details.deletions > 0 {
                stats.push((format!("  −{}", details.deletions), c().diff.del_mark));
            }
            lines.push((stats, LINE_H));
        }
        if let Some(commit) = &commit {
            let refs: Vec<String> = commit
                .decorations
                .iter()
                .filter_map(|value| super::history::decoration_of(value).map(|(_, name, _)| name.to_owned()))
                .collect();
            let mut wrapped = |canvas: &mut Canvas<'_>, words: String, color: Color| {
                for line in wrap(canvas, &words, inner) {
                    lines.push((vec![(line, color)], LINE_H));
                }
            };
            if !refs.is_empty() {
                wrapped(canvas, refs.join(", "), c().accent);
            }
            if !commit.parents.is_empty() {
                let parents: Vec<String> = commit.parents.iter().map(|oid| oid.chars().take(7).collect()).collect();
                wrapped(canvas, tr_with("parent {parents}", &[("parents", &parents.join(" "))]), c().text_dim);
            }
        }
        const TOP_H: f32 = 26.0;
        let tall = 8.0 + TOP_H + lines.iter().map(|(_, h)| h).sum::<f32>() + 8.0;
        let scroll = self.history.summary_scroll.clamp(0.0, (tall - summary.h).max(0.0));
        self.hits.push(summary, Hit::History(HistoryHit::Summary));
        let top = summary.y + 8.0 - scroll;
        let mut buttons = Vec::new();
        canvas.clip(summary, |canvas| {
            let head = Rect::new(summary.x + PAD, top, inner, 20.0);
            let hash = match stash {
                Some(at) => format!("stash@{{{}}}", self.history.stash_number(at)),
                None => oid.chars().take(7).collect(),
            };
            canvas.font(Font::MONO, |canvas| {
                canvas.text(head.x, text_top(head, 13.0), 13.0, c().accent, &hash);
            });
            let mut right = head.x + head.w;
            let mut row = vec![(icondata::VsCopy, tr("Copy commit hash"), HistoryHit::CopyHash)];
            if stash.is_some() {
                row.extend([
                    (icondata::VsTrash, tr("Drop Stash"), HistoryHit::DropStash),
                    (icondata::VsGitStashPop, tr("Pop Stash"), HistoryHit::ApplyStash(true)),
                    (icondata::VsGitStashApply, tr("Apply Stash"), HistoryHit::ApplyStash(false)),
                ]);
            }
            for (icon, name, hit) in row {
                right -= 20.0;
                let button = Rect::new(right, top, 20.0, 20.0);
                right -= 2.0;
                let id = loog_ui::core::id(&format!("log detail {hit:?}"));
                icon_button(canvas, &mut self.controls.ui, id, button, name, false, |canvas, x, y, ink| {
                    icons::draw(canvas, icon, x, y, 13.0, ink.fade(0.75));
                });
                buttons.push((button, hit));
            }
            let mut y = top + TOP_H;
            for (parts, height) in &lines {
                let r = Rect::new(summary.x + PAD, y, inner, *height);
                let mut x = r.x;
                for (words, color) in parts {
                    canvas.text_fit(x, text_top(r, 12.0), (r.x + r.w - x).max(0.0), 12.0, *color, words);
                    x += canvas.text_width(12.0, words);
                }
                y += height;
            }
        });
        for (button, hit) in buttons {
            if button.y >= summary.y {
                self.hits.push(button, Hit::History(hit));
            }
        }
        self.history.summary_scroll = self.controls.bar(canvas, "bar commit summary", summary, tall, scroll);
        loog_ui::display::rule(canvas, Rect::new(area.x + PAD, summary.y - 1.0, inner, 1.0), c().border);
        self.hits.push(Rect::new(area.x + PAD, summary.y - 4.0, inner, 7.0), Hit::HistorySash(2));

        // The files, under how many they are.
        let head = Rect::new(area.x, area.y + 8.0, area.w, 22.0);
        let many = if files.len() == 1 { "{count} changed file" } else { "{count} changed files" };
        let title = tr_with(many, &[("count", &files.len().to_string())]);
        canvas.text_fit(head.x + PAD, text_top(head, 11.0), inner - 24.0, 11.0, c().text_faint, &title);
        // A stash is only ever shown as folders.
        let grouped = stash.is_some() || !self.history.flat;
        if stash.is_none() && !files.is_empty() {
            let toggle = Rect::new(head.x + head.w - PAD - 20.0, head.y + 1.0, 20.0, 20.0);
            let (icon, name) = if grouped {
                (icondata::VsListFlat, tr("View as List"))
            } else {
                (icondata::VsListTree, tr("Group by Folder"))
            };
            icon_button(canvas, &mut self.controls.ui, loog_ui::core::id("log files layout"), toggle, name, false, |canvas, x, y, ink| {
                icons::draw(canvas, icon, x, y, 14.0, ink.fade(0.75));
            });
            self.hits.push(toggle, Hit::History(HistoryHit::Layout));
        }
        let list = Rect::new(area.x + 1.0, area.y + HEAD_H, area.w - 1.0, (summary.y - 6.0 - area.y - HEAD_H).max(0.0));
        let rows = if grouped {
            let closed = &self.history.closed;
            tree_rows(files.iter().map(|(_, path)| path.as_path()), &|path| !closed.contains(path))
        } else {
            (0..files.len()).map(|entry| ChangeRow::File { entry, depth: 0 }).collect()
        };
        self.draw_detail_files(canvas, list, &rows, &files);
        self.history.rows_shown = rows;
    }

    /// The commit's actions as words along the foot of `area`, wrapped to its
    /// width; says how much of the area they took.
    fn draw_commit_acts(&mut self, canvas: &mut Canvas<'_>, area: Rect) -> f32 {
        let again = if self.history.in_head {
            (tr("Revert"), HistoryHit::Revert)
        } else {
            (tr("Cherry-pick"), HistoryHit::CherryPick)
        };
        let acts = [
            (tr("Open changes"), HistoryHit::OpenChanges),
            (tr("Branch from here"), HistoryHit::BranchFrom),
            again,
            (tr("More…"), HistoryHit::More),
        ];
        let inner = (area.w - PAD * 2.0).max(1.0);
        let (mut x, mut row) = (0.0, 0);
        let spots: Vec<_> = acts
            .into_iter()
            .map(|(words, hit)| {
                let wide = canvas.text_width(12.0, words).min(inner);
                if x > 0.0 && x + wide > inner {
                    (x, row) = (0.0, row + 1);
                }
                let at = (x, row, wide);
                x += wide + 12.0;
                (at, words, hit)
            })
            .collect();
        let height = (row + 1) as f32 * ACT_H + 8.0;
        for ((x, row, wide), words, hit) in spots {
            let spot = Rect::new(area.x + PAD + x, area.y + area.h - height + row as f32 * ACT_H + 2.0, wide, ACT_H);
            self.styled_control(canvas, spot, words, link(), Hit::History(hit));
        }
        height
    }

    fn draw_detail_files(&mut self, canvas: &mut Canvas<'_>, list: Rect, rows: &[ChangeRow], files: &[(ChangeKind, PathBuf)]) {
        let tall = rows.len() as f32 * FILE_H;
        self.history.detail_tall = tall;
        let scroll = self.history.detail_scroll.clamp(0.0, (tall - list.h).max(0.0));
        let depth = |at: usize| match &rows[at] {
            ChangeRow::Folder { depth, .. } | ChangeRow::File { depth, .. } => *depth,
        };
        let covered = self.covered();
        let pointed = super::sticky::guides_pointed(&mut self.controls.ui, "log file guides", list, covered);
        let guides = super::sticky::Guides::new(pointed, rows.len(), depth, None, |folder| folder);
        let mut seen = Vec::new();
        canvas.clip(list, |canvas| {
            let first = (scroll / FILE_H) as usize;
            for (at, row) in rows.iter().enumerate().skip(first) {
                let r = Rect::new(list.x, list.y + at as f32 * FILE_H - scroll, list.w, FILE_H);
                if r.y >= list.y + list.h {
                    break;
                }
                mark_row(canvas, &mut self.controls.ui, r, None);
                let level = depth(at);
                loog_ui::thread::guides(canvas, r, level, INDENT, |guide| guides.color(at, guide));
                let left = r.x + level as f32 * INDENT;
                let middle = r.y + FILE_H * 0.5;
                match row {
                    ChangeRow::Folder { label, open, path, .. } => {
                        let arrow = Rect::new(left + 6.0, middle - 8.0, 16.0, 16.0);
                        let id = loog_ui::core::id(&format!("log files folder {}", path.display()));
                        disclosure_of(canvas, &mut self.controls.ui, id, arrow, 12.0, c().text_faint, *open);
                        canvas.text_fit(left + 24.0, text_top(r, 12.0), r.x + r.w - left - 32.0, 12.0, c().text_muted, label);
                    }
                    ChangeRow::File { entry, .. } => {
                        let (kind, path) = &files[*entry];
                        let (letter, color) = match kind {
                            ChangeKind::Added | ChangeKind::Untracked => ("A", c().diff.add_mark),
                            ChangeKind::Deleted => ("D", c().diff.del_mark),
                            ChangeKind::Renamed | ChangeKind::Copied => ("R", c().accent),
                            _ => ("M", c().diff.mod_mark),
                        };
                        let name = file_name(path);
                        icons::file(canvas, &name, left + 18.0, middle, 14.0, c().text_muted);
                        let room = (r.x + r.w - left - 56.0).max(0.0);
                        canvas.text_fit(left + 30.0, text_top(r, 12.0), room, 12.0, color, &name);
                        let taken = canvas.text_width(12.0, &name) + 8.0;
                        if let Some(folder) = path.parent().filter(|_| !matches!(level, 1..) && room > taken) {
                            let folder = folder.display().to_string();
                            canvas.text_fit(left + 30.0 + taken, text_top(r, 11.0), room - taken, 11.0, c().text_faint, &folder);
                        }
                        canvas.text(r.x + r.w - 18.0, text_top(r, 11.0), 11.0, color, letter);
                    }
                }
                let upper = r.y.max(list.y);
                seen.push((Rect::new(r.x, upper, r.w, (r.y + r.h).min(list.y + list.h) - upper), at));
            }
        });
        for (rect, at) in seen {
            let hit = match &rows[at] {
                ChangeRow::Folder { .. } => HistoryHit::FileFolder(at),
                ChangeRow::File { entry, .. } => HistoryHit::File(*entry),
            };
            self.hits.push(rect, Hit::History(hit));
        }
        self.history.detail_scroll = self.controls.bar(canvas, "bar commit", list, tall, scroll);
    }

    /// The presses on the detail pane's own controls.
    pub(super) fn detail_click(&mut self, hit: HistoryHit) {
        let Some(oid) = self.history.selected.clone() else { return };
        let message = self.history.refs.iter().find(|r| r.kind == RefKind::Stash && r.revision == oid).map(|r| r.name.clone());
        match hit {
            HistoryHit::CopyHash => self.copied = Some(oid),
            HistoryHit::OpenChanges => self.git_act(GitAct::CommitChanges(oid)),
            HistoryHit::BranchFrom => self.prompt_name(Naming::BranchAt(oid)),
            HistoryHit::Revert => self.git_act(GitAct::Revert(oid)),
            HistoryHit::CherryPick => self.git_act(GitAct::Preview(PreviewKind::CherryPick, oid)),
            HistoryHit::More => {
                let (x, y) = self.pointer;
                self.log_commit_menu(x, y, oid);
            }
            HistoryHit::ApplyStash(pop) => self.git_act(super::git_panel::GitAct::ApplyStash(oid, pop)),
            HistoryHit::DropStash => {
                self.git_act(super::git_panel::GitAct::AskDropStash(oid, message.unwrap_or_default()))
            }
            HistoryHit::Layout => {
                self.history.flat = !self.history.flat;
                self.history.detail_scroll = 0.0;
            }
            HistoryHit::FileFolder(at) => {
                if let Some(ChangeRow::Folder { path, .. }) = self.history.rows_shown.get(at) {
                    if !self.history.closed.remove(path) {
                        self.history.closed.insert(path.clone());
                    }
                }
            }
            _ => {}
        }
    }
}
