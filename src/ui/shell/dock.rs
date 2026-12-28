//! The panel under the panes: the terminals, the commit history, the output
//! channels and the problems of the open files.

use crate::features::localization::{tr, tr_with};
use super::super::icons;
use super::super::kit::text_top;
use super::terminal::HEADER;
use super::*;
use crate::features::language_service::diagnostics::Severity;
use crate::features::output::{self, ChannelId, Level};
use loog_render::Font;
use std::ops::Range;

/// What the panel under the panes shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Dock {
    #[default]
    Terminal,
    Commits,
    Output,
    Problems,
}

const TABS: [(Dock, &str); 4] = [
    (Dock::Terminal, "Terminal"),
    (Dock::Commits, "Commits"),
    (Dock::Output, "Output"),
    (Dock::Problems, "Problems"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DockHit {
    Tab(Dock),
    Hide,
    Channel(usize),
    ClearOutput,
    OutputArea,
    Problem(usize),
    ProblemsArea,
}

#[derive(Default)]
pub(crate) struct DockState {
    pub(crate) tab: Dock,
    channel: Option<ChannelId>,
    /// The channels as last drawn, which a click counts into.
    channels: Vec<ChannelId>,
    /// The first line shown; `None` follows the newest.
    output_top: Option<usize>,
    output_total: usize,
    output_fits: usize,
    problems_scroll: f32,
    problems_tall: f32,
    /// Where each problem of the list leads.
    problems: Vec<(PathBuf, Range<usize>)>,
}

struct Problem {
    severity: Severity,
    message: String,
    line: usize,
}

impl Shell {
    pub(super) fn show_dock(&mut self, tab: Dock) {
        if tab == Dock::Terminal {
            if self.terminals.model.is_empty() {
                return self.new_terminal();
            }
            self.focus = Focus::Terminal;
        } else if self.focus == Focus::Terminal {
            self.focus = Focus::Text;
        }
        self.dock.tab = tab;
        self.terminals.open = true;
        if tab == Dock::Commits {
            self.git.refresh();
        }
    }

    /// Opens the panel on `tab`, or shuts it if that is what it shows.
    pub(super) fn toggle_dock(&mut self, tab: Dock) {
        if self.terminals.open && self.dock.tab == tab {
            self.close_terminal_panel();
        } else {
            self.show_dock(tab);
        }
    }

    pub(super) fn draw_dock(&mut self, canvas: &mut Canvas<'_>, panel: Rect) {
        canvas.fill(panel, c().bg);
        canvas.fill(Rect::new(panel.x, panel.y, panel.w, 1.0), c().border);
        self.hits.push(Rect::new(panel.x, panel.y - 3.0, panel.w, 6.0), Hit::TerminalSash);

        let mut x = panel.x + 8.0;
        for (tab, label) in TABS {
            let label = tr(label);
            let wide = canvas.text_width(UI_SIZE, label) + 20.0;
            let r = Rect::new(x, panel.y + 4.0, wide, HEADER - 7.0);
            let hit = Hit::Dock(DockHit::Tab(tab));
            let shown = self.dock.tab == tab;
            if shown {
                canvas.round(r, 4.0, c().surface);
            } else if self.hover == Some(hit) {
                canvas.round(r, 4.0, c().active_line);
            }
            let color = if shown { c().accent } else { c().text_muted };
            canvas.font(Font::BOLD, |canvas| {
                canvas.text(x + 10.0, text_top(r, UI_SIZE), UI_SIZE, color, label);
            });
            self.hits.push(r, hit);
            x += wide + 2.0;
        }
        let hide = Rect::new(panel.x + panel.w - 30.0, panel.y + 4.0, 22.0, HEADER - 7.0);
        let hit = Hit::Dock(DockHit::Hide);
        if self.hover == Some(hit) {
            canvas.round(hide, 4.0, c().active_line);
        }
        icons::draw(canvas, icondata::VsChromeMinimize, hide.x + 11.0, hide.y + hide.h * 0.5, 14.0, c().text_muted);
        self.hits.push(hide, hit);

        // What is particular to the tab follows the tabs, after a rule.
        canvas.fill(Rect::new(x + 6.0, panel.y + 8.0, 1.0, HEADER - 15.0), c().border);
        let tools = Rect::new(x + 14.0, panel.y + 1.0, (hide.x - x - 20.0).max(0.0), HEADER - 1.0);
        let body = Rect::new(panel.x, panel.y + HEADER, panel.w, (panel.h - HEADER).max(1.0));
        output::hub().observe(self.dock.tab == Dock::Output);
        match self.dock.tab {
            Dock::Terminal => self.draw_terminal(canvas, tools, body),
            Dock::Commits => self.draw_history(canvas, tools, body),
            Dock::Output => self.draw_output(canvas, tools, body),
            Dock::Problems => self.draw_problems(canvas, tools, body),
        }
    }

    fn draw_output(&mut self, canvas: &mut Canvas<'_>, tools: Rect, body: Rect) {
        let hub = output::hub();
        let channels = hub.channels();
        let chosen = self
            .dock
            .channel
            .clone()
            .filter(|id| channels.iter().any(|channel| &channel.id == id))
            .or_else(|| channels.first().map(|channel| channel.id.clone()));
        self.dock.channels = channels.iter().map(|channel| channel.id.clone()).collect();

        let mut x = tools.x;
        for (index, channel) in channels.iter().enumerate() {
            let wide = canvas.text_width(12.0, &channel.title) + 16.0;
            if x + wide > tools.x + tools.w - 56.0 {
                break;
            }
            let r = Rect::new(x, tools.y + 4.0, wide, tools.h - 8.0);
            let hit = Hit::Dock(DockHit::Channel(index));
            let shown = chosen.as_ref() == Some(&channel.id);
            if shown {
                canvas.round(r, 4.0, c().active_tab);
            } else if self.hover == Some(hit) {
                canvas.round(r, 4.0, c().active_line);
            }
            let color = if shown {
                c().text_bright
            } else if channel.unread_error {
                c().error
            } else {
                c().text_muted
            };
            canvas.text(x + 8.0, text_top(r, 12.0), 12.0, color, &channel.title);
            self.hits.push(r, hit);
            x += wide + 4.0;
        }

        self.hits.push(body, Hit::Dock(DockHit::OutputArea));
        let Some(chosen) = chosen else {
            canvas.text(body.x + 12.0, body.y + 6.0, UI_SIZE, c().text_dim, tr("No output yet"));
            return;
        };
        hub.mark_seen(&chosen);
        let clear = Rect::new(tools.x + tools.w - 44.0, tools.y + 4.0, 40.0, tools.h - 8.0);
        let hit = Hit::Dock(DockHit::ClearOutput);
        if self.hover == Some(hit) {
            canvas.round(clear, 4.0, c().active_line);
        }
        canvas.text(clear.x + 8.0, text_top(clear, 12.0), 12.0, c().text_muted, tr("Clear"));
        self.hits.push(clear, hit);

        const LINE: f32 = 18.0;
        let fits = ((body.h / LINE).floor() as usize).max(1);
        let (total, _) = hub.window(&chosen, Level::Trace, "", 0, 0);
        let first = self.dock.output_top.unwrap_or(usize::MAX).min(total.saturating_sub(fits));
        let (_, lines) = hub.window(&chosen, Level::Trace, "", first, fits);
        (self.dock.output_total, self.dock.output_fits) = (total, fits);
        canvas.clip(body, |canvas| {
            for (row, line) in lines.iter().enumerate() {
                let r = Rect::new(body.x, body.y + row as f32 * LINE, body.w, LINE);
                let y = text_top(r, 12.0);
                let color = match line.level {
                    Level::Error => c().error,
                    Level::Warn => c().warning,
                    Level::Info => c().text,
                    _ => c().text_dim,
                };
                canvas.text(r.x + 12.0, y, 12.0, c().text_faint, &output::format_at(line.at));
                canvas.text(r.x + 108.0, y, 12.0, color, line.level.label());
                canvas.text_fit(r.x + 160.0, y, r.w - 172.0, 12.0, color, &line.text);
            }
        });
    }

    fn draw_problems(&mut self, canvas: &mut Canvas<'_>, tools: Rect, body: Rect) {
        let mut files: Vec<_> = self
            .workspace
            .core
            .documents
            .iter()
            .filter_map(|(id, d)| Some((*id, d.meta.local_path()?.to_path_buf())))
            .collect();
        files.sort_by(|a, b| a.1.cmp(&b.1));
        // A heading for each file, then its problems.
        let mut rows: Vec<(PathBuf, Option<(Problem, Range<usize>)>)> = Vec::new();
        let (mut errors, mut warnings) = (0, 0);
        for (file, path) in files {
            let found = self.diagnostics(file);
            if found.is_empty() {
                continue;
            }
            let text = self.workspace.core.documents[&file].buffer.text_snapshot();
            rows.push((path.clone(), None));
            for one in found.iter() {
                match one.severity {
                    Severity::Error => errors += 1,
                    Severity::Warning => warnings += 1,
                    _ => {}
                }
                let line = text[..one.range.start.min(text.len())].matches('\n').count() + 1;
                let message = one.message.lines().next().unwrap_or_default().to_owned();
                let problem = Problem { severity: one.severity, message, line };
                rows.push((path.clone(), Some((problem, one.range.clone()))));
            }
        }
        let summary = tr_with("{errors} errors, {warnings} warnings", &[("errors", &errors.to_string()), ("warnings", &warnings.to_string())]);
        canvas.text_fit(tools.x, text_top(tools, 12.0), tools.w, 12.0, c().text_dim, &summary);

        self.hits.push(body, Hit::Dock(DockHit::ProblemsArea));
        self.dock.problems.clear();
        if rows.is_empty() {
            canvas.text(body.x + 12.0, body.y + 6.0, UI_SIZE, c().text_dim, tr("No problems in the open files"));
            return;
        }
        self.dock.problems_tall = rows.len() as f32 * ROW_H;
        let most = (self.dock.problems_tall - body.h).max(0.0);
        self.dock.problems_scroll = self.dock.problems_scroll.min(most);
        let scroll = self.dock.problems_scroll;
        for (index, (path, problem)) in rows.iter().enumerate() {
            let r = Rect::new(body.x, body.y + index as f32 * ROW_H - scroll, body.w, ROW_H);
            let upper = r.y.max(body.y);
            let height = (r.y + r.h).min(body.y + body.h) - upper;
            let Some((problem, range)) = problem else {
                if height > 0.0 {
                    canvas.clip(body, |canvas| {
                        let name = file_name(path);
                        icons::file(canvas, &name, r.x + 18.0, r.y + ROW_H * 0.5, 15.0, c().text_muted);
                        canvas.text(r.x + 30.0, text_top(r, UI_SIZE), UI_SIZE, c().text, &name);
                        let after = r.x + 38.0 + canvas.text_width(UI_SIZE, &name);
                        let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                        let room = r.x + r.w - after - 12.0;
                        canvas.text_fit(after, text_top(r, 12.0), room, 12.0, c().text_faint, &folder);
                    });
                }
                continue;
            };
            let at = self.dock.problems.len();
            self.dock.problems.push((path.clone(), range.clone()));
            if height <= 0.0 {
                continue;
            }
            let hit = Hit::Dock(DockHit::Problem(at));
            let hovered = self.hover == Some(hit);
            canvas.clip(body, |canvas| {
                if hovered {
                    canvas.fill(r, c().active_line);
                }
                let (icon, color) = match problem.severity {
                    Severity::Error => (icondata::VsError, c().error),
                    Severity::Warning => (icondata::VsWarning, c().warning),
                    _ => (icondata::VsInfo, c().accent),
                };
                icons::draw(canvas, icon, r.x + 34.0, r.y + ROW_H * 0.5, 13.0, color);
                let line = tr_with("Line {line}", &[("line", &problem.line.to_string())]);
                let taken = canvas.text_width(12.0, &line);
                canvas.text(r.x + r.w - taken - 12.0, text_top(r, 12.0), 12.0, c().text_dim, &line);
                let room = r.w - taken - 72.0;
                canvas.text_fit(r.x + 46.0, text_top(r, UI_SIZE), room, UI_SIZE, c().text_soft, &problem.message);
            });
            self.hits.push(Rect::new(r.x, upper, r.w, height), hit);
        }
    }

    pub(super) fn dock_click(&mut self, hit: DockHit) {
        match hit {
            DockHit::Tab(tab) => self.show_dock(tab),
            DockHit::Hide => self.close_terminal_panel(),
            DockHit::Channel(index) => {
                self.dock.channel = self.dock.channels.get(index).cloned();
                self.dock.output_top = None;
            }
            DockHit::ClearOutput => {
                let shown = self.dock.channel.clone().or_else(|| self.dock.channels.first().cloned());
                if let Some(id) = shown {
                    output::hub().clear(&id);
                }
            }
            DockHit::Problem(index) => {
                let Some((path, range)) = self.dock.problems.get(index).cloned() else { return };
                self.jump(path, |text| range.start.min(text.len())..range.end.min(text.len()));
                self.focus = Focus::Text;
            }
            DockHit::OutputArea | DockHit::ProblemsArea => {}
        }
    }

    pub(super) fn dock_wheel(&mut self, hit: DockHit, down: f32) -> bool {
        match hit {
            DockHit::OutputArea => {
                let most = self.dock.output_total.saturating_sub(self.dock.output_fits);
                let from = self.dock.output_top.unwrap_or(most).min(most);
                let next = (from as f32 + down * 3.0).clamp(0.0, most as f32) as usize;
                // Reaching the end follows it again.
                self.dock.output_top = (next < most).then_some(next);
                next != from
            }
            DockHit::ProblemsArea | DockHit::Problem(_) => {
                let most = (self.dock.problems_tall - ROW_H).max(0.0);
                let next = (self.dock.problems_scroll + down * ROW_H * 3.0).clamp(0.0, most);
                std::mem::replace(&mut self.dock.problems_scroll, next) != next
            }
            _ => false,
        }
    }
}
