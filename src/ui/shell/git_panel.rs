//! Source Control in the sidebar, and the diff shown over the panes.

use crate::features::localization::{tr, tr_with};
use super::super::kit::text_top;
use super::super::icons;
use super::*;
use crate::ui::palette::{Choice, Item};
use crate::features::git::diff_document::DiffRowKind;
use crate::features::git::{ChangeGroup, ChangeKind, HeadState};
use loog_render::{Key, Modifiers};

/// Height of the message field, the button and the line under them.
const TOP: f32 = 88.0;
const ADDED: Color = Color::rgba(0x4ade80, 30);
const REMOVED: Color = Color::rgba(0xf43f5e, 34);

impl Shell {
    pub(super) fn open_source_control(&mut self) {
        self.git_open = true;
        self.focus = Focus::Commit;
        self.git.refresh();
    }

    /// The branch, as the status bar names it.
    pub(super) fn open_branches(&mut self) {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        let listed = crate::infrastructure::git::service()
            .and_then(|service| service.backend().branches(&root));
        match listed {
            Ok(branches) => {
                let items = branches
                    .into_iter()
                    .filter(|branch| !branch.current)
                    .map(|branch| Item {
                        detail: if branch.remote { tr("Remote").into() } else { String::new() },
                        shortcut: String::new(),
                        choice: Choice::Branch { name: branch.name.clone(), remote: branch.remote },
                        title: branch.name,
                    })
                    .collect();
                self.palette = Some(Palette::new(items, tr("Switch to a branch")));
            }
            Err(error) => self.message = Some(error.user_message()),
        }
    }

    pub(super) fn switch_branch(&mut self, name: String, remote: bool) {
        let done = tr_with("Switched to {name}", &[("name", &name)]);
        self.git.run(self.waker.clone(), done, move |backend, root| {
            if remote {
                backend.switch_tracking(root, &name)
            } else {
                backend.switch(root, &name)
            }
        });
    }

    pub(super) fn branch(&self) -> Option<String> {
        let repository = self.git.repository()?;
        let mut name = match &repository.head {
            HeadState::Branch(name) | HeadState::Unborn(name) => name.clone(),
            HeadState::Detached(oid) => oid.chars().take(8).collect(),
        };
        if repository.behind > 0 {
            name.push_str(&format!(" ↓{}", repository.behind));
        }
        if repository.ahead > 0 {
            name.push_str(&format!(" ↑{}", repository.ahead));
        }
        Some(name)
    }

    pub(super) fn commit(&mut self) {
        self.git.commit(self.waker.clone());
    }

    pub(super) fn git_sync(&mut self, what: Sync) {
        let waker = self.waker.clone();
        match what {
            Sync::Fetch => self.git.run(waker, tr("Fetched").into(), |git, root| git.fetch(root, None, true)),
            Sync::Pull => self.git.run(waker, tr("Pulled").into(), |git, root| git.pull(root, false)),
            Sync::Push => self.git.run(waker, tr("Pushed").into(), |git, root| git.push(root, None, false)),
        };
    }

    /// Asks before throwing a file's changes away.
    pub(super) fn ask_discard(&mut self, entry: usize) {
        let Some(change) = self.git.entries.get(entry) else { return };
        let name = change.request.path.display().to_string();
        self.dialog = Some(Dialog {
            title: tr_with("Discard the changes to {name}?", &[("name", &name)]),
            message: tr("Discarded changes cannot be recovered.").into(),
            buttons: vec![(tr("Cancel"), Command::Dismiss), (tr("Discard"), Command::DiscardChange(entry))],
            selected: 0,
        });
    }

    pub(super) fn discard_change(&mut self, entry: usize) {
        let Some(change) = self.git.entries.get(entry) else { return };
        let (path, untracked) = (change.request.path.clone(), change.group == ChangeGroup::Untracked);
        let done = tr_with("Discarded {path}", &[("path", &path.display().to_string())]);
        self.git.run(self.waker.clone(), done, move |git, root| {
            let paths = [path];
            if untracked {
                git.clean_untracked(root, &paths)
            } else {
                git.restore_worktree(root, &paths)
            }
        });
    }

    /// Stages a change, or takes a staged one back out.
    pub(super) fn toggle_staged(&mut self, entry: usize) {
        let Some(change) = self.git.entries.get(entry) else { return };
        let (path, staged) = (change.request.path.clone(), change.group == ChangeGroup::Staged);
        let done = tr_with(
            if staged { "Unstaged {path}" } else { "Staged {path}" },
            &[("path", &path.display().to_string())],
        );
        self.git.run(self.waker.clone(), done, move |git, root| {
            let paths = [path];
            if staged {
                git.unstage(root, &paths)
            } else {
                git.stage(root, &paths)
            }
        });
    }

    pub(super) fn stage_all(&mut self, stage: bool) {
        let paths: Vec<PathBuf> = self
            .git
            .entries
            .iter()
            .filter(|e| e.group != ChangeGroup::Conflicts && (e.group != ChangeGroup::Staged) == stage)
            .map(|e| e.request.path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        let done = tr_with(
            if stage { "Staged {count} files" } else { "Unstaged {count} files" },
            &[("count", &paths.len().to_string())],
        );
        self.git.run(self.waker.clone(), done, move |git, root| {
            if stage {
                git.stage(root, &paths)
            } else {
                git.unstage(root, &paths)
            }
        });
    }

    pub(super) fn show_diff(&mut self, entry: usize) {
        self.git.show(entry, self.waker.clone());
    }

    pub(super) fn commit_key(&mut self, key: Key, mods: Modifiers) -> bool {
        match key {
            Key::Enter if mods.ctrl => self.commit(),
            Key::Escape => {
                self.git.diff = None;
                self.focus = Focus::Text;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn diff_key(&mut self, key: Key) -> bool {
        let page = (self.pane_area.h / self.code.line_height).floor().max(2.0) - 1.0;
        let Some(diff) = &mut self.git.diff else { return false };
        let lines = match key {
            Key::Up => -1.0,
            Key::Down => 1.0,
            Key::PageUp => -page,
            Key::PageDown => page,
            Key::Home => f32::MIN,
            Key::End => f32::MAX,
            Key::Escape => {
                self.git.diff = None;
                self.focus = Focus::Text;
                return true;
            }
            _ => return false,
        };
        diff.scroll = (diff.scroll + lines * self.code.line_height).max(0.0);
        true
    }

    pub(super) fn diff_wheel(&mut self, down: f32) -> bool {
        let Some(diff) = &mut self.git.diff else { return false };
        diff.scroll = (diff.scroll + down * self.code.line_height * 3.0).max(0.0);
        true
    }

    /// The panel below the drawer's header: the message of the next commit and
    /// the changes, staged above unstaged.
    pub(super) fn draw_git(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::GitArea);
        let (ax, width) = (area.x, area.w);
        if self.git.repository().is_none() {
            let note = match (&self.git.error, self.explorer.root(), &self.git.snapshot) {
                (Some(error), _, _) => error.as_str(),
                (None, None, _) => tr("Open a folder first"),
                (None, Some(_), None) => tr("Reading the repository…"),
                (None, Some(_), Some(_)) => tr("This folder is not a Git repository"),
            };
            canvas.text_fit(ax + 12.0, area.y + 6.0, width - 24.0, 12.0, c().text_dim, note);
            return;
        }
        let field = Rect::new(ax + 8.0, area.y + 4.0, width - 16.0, 28.0);
        let focused = self.focus == Focus::Commit;
        let placeholder = if self.git.amend {
            tr("New message (empty keeps the old one)")
        } else {
            tr("Commit message (Ctrl+Enter commits)")
        };
        panels::draw_field(canvas, &self.git.message, field, placeholder, focused);
        self.hits.push(field, Hit::CommitField);

        let staged = self.git.entries.iter().filter(|e| e.group == ChangeGroup::Staged).count();
        let amend = Rect::new(ax + 8.0, area.y + 38.0, 64.0, 24.0);
        let check = Rect::new(amend.x, amend.y + 6.0, 12.0, 12.0);
        let fill = if self.git.amend { c().accent } else { c().bg };
        canvas.outline(check, 2.0, 1.0, fill, c().border);
        if self.git.amend {
            icons::draw(canvas, icondata::VsCheck, check.x + 6.0, check.y + 6.0, 11.0, c().on_accent);
        }
        canvas.text(check.x + 18.0, text_top(amend, 12.0), 12.0, c().text_muted, tr("Amend"));
        self.hits.push(amend, Hit::Amend);
        let label = if self.git.amend { tr("Amend Commit") } else { tr("Commit") };
        let wide = canvas.text_width(12.0, label) + 32.0;
        let button = Rect::new(ax + width - 8.0 - wide, amend.y, wide, 24.0);
        let ready = (staged > 0 || self.git.amend) && !self.git.busy;
        let back = if ready { c().accent } else { c().surface };
        canvas.round(button, 4.0, back);
        let color = if ready { c().on_accent } else { c().text_dim };
        canvas.text(button.x + 16.0, text_top(button, 12.0), 12.0, color, label);
        self.hits.push(button, Hit::Commit);

        let line = Rect::new(ax + 8.0, area.y + 66.0, width - 16.0, 18.0);
        let (note, color) = match &self.git.error {
            Some(error) => (error.clone(), c().error),
            None if self.git.busy => (tr("Running…").into(), c().text_dim),
            None => (tr_with("{count} staged", &[("count", &staged.to_string())]), c().text_dim),
        };
        canvas.text_fit(line.x, text_top(line, 12.0), line.w, 12.0, color, &note);

        // A heading for each group that has any, then its files unless folded.
        let mut rows: Vec<(ChangeGroup, Option<usize>)> = Vec::new();
        for group in [ChangeGroup::Conflicts, ChangeGroup::Staged, ChangeGroup::Unstaged] {
            let of_group: Vec<usize> = (0..self.git.entries.len())
                .filter(|&i| section_of(self.git.entries[i].group) == group)
                .collect();
            if of_group.is_empty() {
                continue;
            }
            rows.push((group, None));
            if !self.git.folded.contains(&group) {
                rows.extend(of_group.into_iter().map(|i| (group, Some(i))));
            }
        }
        let list = Rect::new(ax, area.y + TOP, width, (area.h - TOP).max(0.0));
        if rows.is_empty() {
            canvas.text(ax + 12.0, list.y + 4.0, 12.0, c().text_dim, tr("The working tree is clean"));
            return;
        }
        let most = (rows.len() as f32 * ROW_H - list.h).max(0.0);
        self.git.scroll = self.git.scroll.clamp(0.0, most);
        for (at, (group, entry)) in rows.into_iter().enumerate() {
            let r = Rect::new(ax, list.y + at as f32 * ROW_H - self.git.scroll, width, ROW_H);
            let upper = r.y.max(list.y);
            let height = (r.y + r.h).min(list.y + list.h) - upper;
            if height <= 0.0 {
                continue;
            }
            let seen = Rect::new(ax, upper, width, height);
            let middle = r.y + ROW_H * 0.5;
            // The button at a row's right end, and the one before it.
            let last = Rect::new(ax + width - 26.0, upper, 22.0, height);
            let before = Rect::new(ax + width - 50.0, upper, 22.0, height);
            let Some(index) = entry else {
                let (title, action, icon) = match group {
                    ChangeGroup::Conflicts => (tr("Conflicts"), None, icondata::VsAdd),
                    ChangeGroup::Staged => (tr("Staged"), Some(Hit::UnstageAll), icondata::VsRemove),
                    _ => (tr("Unstaged"), Some(Hit::StageAll), icondata::VsAdd),
                };
                let open = !self.git.folded.contains(&group);
                let hovered = self.hover == Some(Hit::ChangeSection(group)) || (action.is_some() && self.hover == action);
                canvas.clip(list, |canvas| {
                    if hovered {
                        canvas.fill(r, c().active_line);
                    }
                    let chevron = if open { icondata::VsChevronDown } else { icondata::VsChevronRight };
                    icons::draw(canvas, chevron, r.x + 14.0, middle, 13.0, c().text_dim);
                    canvas.text(r.x + 26.0, text_top(r, 11.0), 11.0, c().text_muted, title);
                    if action.is_some() {
                        icons::draw(canvas, icon, r.x + width - 15.0, middle, 14.0, c().text_muted);
                    }
                });
                self.hits.push(seen, Hit::ChangeSection(group));
                if let Some(action) = action {
                    self.hits.push(last, action);
                }
                continue;
            };
            let Some(change) = self.git.entries.get(index) else { continue };
            let path = &change.request.path;
            let name = file_name(path);
            let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
            let state = self.git.repository().and_then(|r| r.files.get(path));
            let kind = state.map_or(ChangeKind::Unmodified, |f| match change.group {
                ChangeGroup::Staged => f.index,
                _ => f.worktree,
            });
            let (letter, color) = match (group, kind) {
                (ChangeGroup::Conflicts, _) => ("!", c().error),
                (_, ChangeKind::Added | ChangeKind::Untracked) => ("A", Color::rgb(0x4ade80)),
                (_, ChangeKind::Deleted) => ("D", c().error),
                (_, ChangeKind::Renamed | ChangeKind::Copied) => ("R", c().accent),
                _ => ("M", c().warning),
            };
            let hovered = matches!(
                self.hover,
                Some(Hit::Change(i) | Hit::Stage(i) | Hit::DiscardEntry(i)) if i == index
            );
            let selected = self.git.selected == Some(index);
            canvas.clip(list, |canvas| {
                if selected {
                    canvas.fill(r, c().selection);
                } else if hovered {
                    canvas.fill(r, c().active_line);
                }
                icons::file(canvas, &name, r.x + 18.0, middle, 15.0, c().text_muted);
                let y = text_top(r, UI_SIZE);
                let room = width - if hovered { 86.0 } else { 56.0 };
                canvas.text_fit(r.x + 30.0, y, room, UI_SIZE, c().text, &name);
                let taken = canvas.text_width(UI_SIZE, &name) + 8.0;
                if room > taken {
                    canvas.text_fit(r.x + 30.0 + taken, y, room - taken, 12.0, c().text_faint, &folder);
                }
                if hovered {
                    let icon = if group == ChangeGroup::Staged { icondata::VsRemove } else { icondata::VsAdd };
                    icons::draw(canvas, icon, r.x + width - 39.0, middle, 14.0, c().text_muted);
                    if group == ChangeGroup::Unstaged {
                        icons::draw(canvas, icondata::VsDiscard, r.x + width - 61.0, middle, 14.0, c().text_muted);
                    }
                }
                canvas.text(r.x + width - 18.0, y, UI_SIZE, color, letter);
            });
            self.hits.push(seen, Hit::Change(index));
            self.hits.push(before, Hit::Stage(index));
            if group == ChangeGroup::Unstaged {
                self.hits.push(Rect::new(ax + width - 72.0, upper, 22.0, height), Hit::DiscardEntry(index));
            }
        }
    }

    pub(super) fn draw_diff(&mut self, canvas: &mut Canvas<'_>) {
        let area = self.pane_area;
        let line_height = self.code.line_height;
        let column = self.code.column;
        let font_size = self.code.font_size;
        let Some(diff) = &mut self.git.diff else { return };
        canvas.fill(area, c().bg);
        self.hits.push(area, Hit::Diff);
        let header = Rect::new(area.x, area.y, area.w, TABS_H);
        canvas.fill(header, c().sidebar);
        let title = diff.request.path.display().to_string();
        canvas.text_fit(header.x + 12.0, text_top(header, UI_SIZE), header.w - 56.0, UI_SIZE, c().text, &title);
        let close = Rect::new(header.x + header.w - 30.0, header.y + 3.0, 22.0, 22.0);
        canvas.text(close.x + 6.0, text_top(close, 14.0), 14.0, c().text_muted, "×");
        self.hits.push(close, Hit::DiffClose);

        let body = Rect::new(area.x, area.y + TABS_H, area.w, (area.h - TABS_H).max(0.0));
        let note = |canvas: &mut Canvas<'_>, text: &str| {
            canvas.text(body.x + 12.0, body.y + 8.0, UI_SIZE, c().text_dim, text);
        };
        let document = match &diff.document {
            None => return note(canvas, tr("Reading the diff…")),
            Some(Err(error)) => return note(canvas, error),
            Some(Ok(document)) if document.binary => return note(canvas, tr("Binary files")),
            Some(Ok(document)) if document.rows.len() == 0 => return note(canvas, tr("No changes to show")),
            Some(Ok(document)) => document,
        };
        let count = document.rows.len();
        let most = (count as f32 * line_height - body.h).max(0.0);
        diff.scroll = diff.scroll.min(most);
        let first = (diff.scroll / line_height).floor() as usize;
        let last = (((diff.scroll + body.h) / line_height).ceil() as usize).min(count);
        let number = column * 6.0;
        let scroll = diff.scroll;
        let code = &mut self.code;
        canvas.clip(body, |canvas| {
            for index in first..last {
                let Some(row) = document.rows.get(index) else { break };
                let top = body.y + index as f32 * line_height - scroll;
                let whole = Rect::new(body.x, top, body.w, line_height);
                let (back, sign) = match row.kind {
                    DiffRowKind::Addition => (Some(ADDED), "+"),
                    DiffRowKind::Deletion => (Some(REMOVED), "-"),
                    DiffRowKind::Hunk => (Some(c().surface), ""),
                    DiffRowKind::Context => (None, ""),
                };
                if let Some(back) = back {
                    canvas.fill(whole, back);
                }
                let baseline = top + line_height * 0.5 + font_size * 0.36;
                for (place, line_number) in [row.old_line, row.new_line].into_iter().enumerate() {
                    if let Some(value) = line_number {
                        let text = code.shape(&value.to_string());
                        let left = body.x + number * place as f32 + column;
                        canvas.line_colored(left, baseline, &text, |_| c().text_faint);
                    }
                }
                let left = body.x + number * 2.0 + column;
                if !sign.is_empty() {
                    let mark = code.shape(sign);
                    canvas.line_colored(left, baseline, &mark, |_| c().text_dim);
                }
                let color = if row.kind == DiffRowKind::Hunk { c().text_dim } else { c().text };
                let text = code.shape(&row.text);
                canvas.line_colored(left + column * 2.0, baseline, &text, |_| color);
            }
        });
    }
}

/// The group a change is listed under; untracked files are unstaged ones.
fn section_of(group: ChangeGroup) -> ChangeGroup {
    match group {
        ChangeGroup::Untracked => ChangeGroup::Unstaged,
        other => other,
    }
}
