//! The panel under the panes: the terminals, the commit history, the output
//! channels and the problems of the open files.

use super::controls::inks;
use loog_ui::display::virtual_list;
use loog_ui::surfaces::choice;
use loog_ui::surfaces::choice_width;
use loog_ui::surfaces::Switcher;
use loog_ui::kit::Mark;
use loog_ui::forms::Variant;
use crate::features::localization::{tr, tr_with};
use super::super::icons;
use super::super::kit::text_top;
use super::terminal::HEADER;
use super::*;
use crate::features::language_service::diagnostics::Severity;
use crate::features::output::{self, ChannelId, Level};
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
    OutputFilter,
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
    pub(super) filter: super::super::kit::Field,
    /// What of the messages is selected.
    selected: Option<Selected>,
    /// The lines as last drawn, which the pointer is read against.
    rows: OutputRows,
    problems_scroll: f32,
    problems_tall: f32,
    /// Where each problem of the list leads.
    problems: Vec<(PathBuf, Range<usize>)>,
}

/// A line of the list and a character in its message.
type Spot = (usize, usize);

/// A selection in one channel under one filter; it means nothing under another.
struct Selected {
    channel: ChannelId,
    needle: String,
    anchor: Spot,
    head: Spot,
}

impl Selected {
    fn ends(&self) -> (Spot, Spot) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

/// The part of line `line` of `length` characters between two spots.
fn part_of(line: usize, length: usize, (from, to): (Spot, Spot)) -> Range<usize> {
    let start = if line == from.0 { from.1.min(length) } else { 0 };
    let end = if line == to.0 { to.1.min(length) } else { length };
    start..end.max(start)
}

#[derive(Default)]
struct OutputRows {
    area: Rect,
    /// The number of the first line drawn.
    first: usize,
    /// Where each character boundary of each message is drawn.
    edges: Vec<Vec<f32>>,
}

const LINE: f32 = 18.0;
/// Where the messages start, from the left of the list.
const MESSAGE: f32 = 160.0;

struct Problem {
    severity: Severity,
    message: String,
    line: usize,
}

impl DockState {
    /// The Output channel to show.
    pub(super) fn show_channel(&mut self, channel: ChannelId) {
        (self.channel, self.output_top) = (Some(channel), None);
    }
}

impl Shell {
    pub(super) fn show_dock(&mut self, tab: Dock) {
        if tab == Dock::Terminal {
            if self.region_ids(super::free::DOCK).is_empty() {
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
        // Under the title bar, the bar's own line is the panel's edge.
        if panel.y > crate::ui::theme::TITLE_H {
            loog_ui::display::rule(canvas, Rect::new(panel.x, panel.y, panel.w, 1.0), c().border);
        }
        self.hits.push(Rect::new(panel.x, panel.y - 3.0, panel.w, 6.0), Hit::TerminalSash);

        let mut x = panel.x + 8.0;
        for (tab, label) in TABS {
            let label = tr(label);
            let wide = choice_width(canvas, UI_SIZE, Switcher::Sections, label, false);
            let r = Rect::new(x, panel.y + 4.0, wide, HEADER - 7.0);
            let hit = Hit::Dock(DockHit::Tab(tab));
            let one = loog_ui::surfaces::Choice {
                label,
                chosen: self.dock.tab == tab,
                ink: c().text_muted,
            };
            choice(canvas, &mut self.controls.ui, &inks(), r, UI_SIZE, Switcher::Sections, &one, false);
            self.hits.push(r, hit);
            x += wide + 2.0;
        }
        let hide = Rect::new(panel.x + panel.w - 30.0, panel.y + 4.0, 22.0, HEADER - 7.0);
        let hit = Hit::Dock(DockHit::Hide);
        let id = loog_ui::core::id("dock hide");
        loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, hide, tr("Hide Panel"), false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsChromeMinimize, x, y, 14.0, ink.fade(0.75));
        });
        self.hits.push(hide, hit);

        // What is particular to the tab follows the tabs, after a rule.
        loog_ui::display::rule(canvas, Rect::new(x + 6.0, panel.y + 8.0, 1.0, HEADER - 15.0), c().border);
        let tools = Rect::new(x + 14.0, panel.y + 1.0, (hide.x - x - 20.0).max(0.0), HEADER - 1.0);
        let body = Rect::new(panel.x, panel.y + HEADER, panel.w, (panel.h - HEADER).max(1.0));
        output::hub().observe(self.dock.tab == Dock::Output);
        match self.dock.tab {
            Dock::Terminal => self.draw_terminal_in(canvas, tools, body, super::free::DOCK),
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
            let wide = choice_width(canvas, 12.0, Switcher::Chips, &channel.title, false);
            if x + wide > tools.x + tools.w - 56.0 {
                break;
            }
            let r = Rect::new(x, tools.y + 4.0, wide, tools.h - 8.0);
            let hit = Hit::Dock(DockHit::Channel(index));
            let one = loog_ui::surfaces::Choice {
                label: &channel.title,
                chosen: chosen.as_ref() == Some(&channel.id),
                ink: if channel.unread_error { c().error } else { c().text_muted },
            };
            choice(canvas, &mut self.controls.ui, &inks(), r, 12.0, Switcher::Chips, &one, false);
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
        self.control(canvas, clear, tr("Clear"), Variant::Ghost, hit);

        let field = Rect::new((clear.x - 228.0).max(x + 4.0), tools.y + 2.0, (clear.x - x - 8.0).clamp(0.0, 224.0), tools.h - 4.0);
        if field.w > 60.0 {
            let focused = self.focus == Focus::OutputFilter;
            super::panels::draw_field(canvas, &mut self.controls.ui, &self.dock.filter, field, tr("Find in output"), focused);
            self.hits.push(field, Hit::Dock(DockHit::OutputFilter));
        }
        let needle = self.dock.filter.text().to_owned();
        let fits = ((body.h / LINE).floor() as usize).max(1);
        let (total, _) = hub.window(&chosen, Level::Trace, &needle, 0, 0);
        if total == 0 && !needle.is_empty() {
            canvas.text(body.x + 12.0, body.y + 6.0, UI_SIZE, c().text_dim, tr("No lines match"));
        }
        let first = self.dock.output_top.unwrap_or(usize::MAX).min(total.saturating_sub(fits));
        let (_, lines) = hub.window(&chosen, Level::Trace, &needle, first, fits);
        self.dock.selected.take_if(|s| s.channel != chosen || s.needle != needle);
        let marked = self.dock.selected.as_ref().filter(|s| s.anchor != s.head).map(Selected::ends);
        let room = (body.w - MESSAGE - 12.0).max(0.0);
        let edges: Vec<Vec<f32>> = lines
            .iter()
            .map(|line| {
                let mut ends = vec![body.x + MESSAGE];
                for (at, c) in line.text.char_indices() {
                    let next = body.x + MESSAGE + canvas.text_width(12.0, &line.text[..at + c.len_utf8()]);
                    ends.push(next);
                    if next > body.x + MESSAGE + room {
                        break;
                    }
                }
                ends
            })
            .collect();
        self.dock.rows = OutputRows { area: body, first, edges };
        let edges = &self.dock.rows.edges;
        (self.dock.output_total, self.dock.output_fits) = (total, fits);
        let o = loog_ui::display::List {
            area: body,
            rows: loog_ui::display::Heights::Even(lines.len(), LINE),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: false,
        };
        virtual_list(canvas, &mut self.controls.ui, loog_ui::core::id("dock-0"), o, &mut 0.0, |_| Some(Mark::Still), |canvas, _, row| {
            let (line, r) = (&lines[row.index], row.at);
            let y = text_top(r, 12.0);
            let color = match line.level {
                Level::Error => c().error,
                Level::Warn => c().warning,
                Level::Info => c().text,
                _ => c().text_dim,
            };
            canvas.text(r.x + 12.0, y, 12.0, c().text_faint, &output::format_at(line.at));
            canvas.text(r.x + 108.0, y, 12.0, color, line.level.label());
            if let Some(ends) = marked {
                let line_at = first + row.index;
                if (ends.0.0..=ends.1.0).contains(&line_at) {
                    let ends_at = &edges[row.index];
                    let part = part_of(line_at, line.text.chars().count(), ends);
                    let from = ends_at[part.start.min(ends_at.len() - 1)];
                    // A line break in the selection shows as a little more width.
                    let to = ends_at[part.end.min(ends_at.len() - 1)] + if line_at < ends.1.0 { 4.0 } else { 0.0 };
                    canvas.fill(Rect::new(from, r.y, (to - from).max(0.0), r.h), c().selection);
                }
            }
            canvas.text_fit(r.x + MESSAGE, y, r.w - MESSAGE - 12.0, 12.0, color, &line.text);
        });
        let most = total.saturating_sub(fits);
        let offset = first as f32 * LINE;
        let next = self.controls.bar(canvas, "bar output", body, body.h + most as f32 * LINE, offset);
        if next != offset {
            let top = ((next / LINE).round() as usize).min(most);
            self.dock.output_top = (top < most).then_some(top);
        }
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
        // Which problem each row is, the headings being none.
        let mut numbers = Vec::with_capacity(rows.len());
        for (path, problem) in &rows {
            numbers.push(problem.as_ref().map(|(_, range)| {
                self.dock.problems.push((path.clone(), range.clone()));
                self.dock.problems.len() - 1
            }));
        }
        let o = loog_ui::display::List {
            area: body,
            rows: loog_ui::display::Heights::Even(rows.len(), ROW_H),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: true,
        };
        let hit = |at| Hit::Dock(DockHit::Problem(at));
        let mark = |index: usize| numbers[index].is_none().then_some(Mark::Still);
        let mut scroll = self.dock.problems_scroll;
        let shown = virtual_list(canvas, &mut self.controls.ui, loog_ui::core::id("dock-1"), o, &mut scroll, mark, |canvas, _, row| {
            let (path, problem) = &rows[row.index];
            let r = row.at;
            let Some((problem, _)) = problem else {
                let name = file_name(path);
                icons::file(canvas, &name, r.x + 18.0, r.y + ROW_H * 0.5, 15.0, c().text_muted);
                canvas.text(r.x + 30.0, text_top(r, UI_SIZE), UI_SIZE, c().text, &name);
                let after = r.x + 38.0 + canvas.text_width(UI_SIZE, &name);
                let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                let room = r.x + r.w - after - 12.0;
                canvas.text_fit(after, text_top(r, 12.0), room, 12.0, c().text_faint, &folder);
                return;
            };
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
        self.dock.problems_scroll = scroll;
        for row in shown {
            if let Some(at) = numbers[row.index] {
                self.hits.push(row.seen, hit(at));
            }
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
                self.jump(path, move |text| range.start.min(text.len())..range.end.min(text.len()));
                self.focus = Focus::Text;
            }
            DockHit::OutputFilter => self.focus = Focus::OutputFilter,
            DockHit::OutputArea | DockHit::ProblemsArea => {}
        }
    }

    /// The line and character of the list nearest the point.
    fn output_spot(&self, x: f32, y: f32) -> Option<Spot> {
        let rows = &self.dock.rows;
        let drawn = rows.edges.len();
        if drawn == 0 {
            return None;
        }
        let row = (((y - rows.area.y) / LINE).floor().max(0.0) as usize).min(drawn - 1);
        let ends = &rows.edges[row];
        // The nearer edge of the character under the point.
        let at = ends.windows(2).take_while(|pair| x >= (pair[0] + pair[1]) * 0.5).count();
        Some((rows.first + row, at))
    }

    pub(super) fn press_output(&mut self, x: f32, y: f32) {
        self.focus = Focus::Output;
        let shown = self.dock.channel.clone().or_else(|| self.dock.channels.first().cloned());
        let (Some(channel), Some(spot)) = (shown, self.output_spot(x, y)) else {
            self.dock.selected = None;
            return;
        };
        let needle = self.dock.filter.text().to_owned();
        self.dock.selected = Some(Selected { channel, needle, anchor: spot, head: spot });
    }

    pub(super) fn drag_output(&mut self, x: f32, y: f32) -> bool {
        // Past an edge the list moves, so a selection can outgrow the screen.
        let area = self.dock.rows.area;
        let past = if y < area.y { -0.34 } else if y > area.y + area.h { 0.34 } else { 0.0 };
        let moved = past != 0.0 && self.dock_wheel(DockHit::OutputArea, past);
        let Some(spot) = self.output_spot(x, y) else { return moved };
        let Some(selected) = &mut self.dock.selected else { return moved };
        std::mem::replace(&mut selected.head, spot) != spot || moved
    }

    /// The selected messages, one to a line.
    pub(super) fn copy_output(&self) -> Option<String> {
        let selected = self.dock.selected.as_ref().filter(|s| s.anchor != s.head)?;
        let ends = selected.ends();
        let count = ends.1.0 - ends.0.0 + 1;
        let (_, lines) = output::hub().window(&selected.channel, Level::Trace, &selected.needle, ends.0.0, count);
        let parts: Vec<String> = lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let part = part_of(ends.0.0 + index, line.text.chars().count(), ends);
                line.text.chars().skip(part.start).take(part.len()).collect()
            })
            .collect();
        Some(parts.join("\n"))
    }

    pub(super) fn select_output(&mut self) {
        let Some(channel) = self.dock.channel.clone().or_else(|| self.dock.channels.first().cloned()) else { return };
        let needle = self.dock.filter.text().to_owned();
        let (total, _) = output::hub().window(&channel, Level::Trace, &needle, 0, 0);
        if total > 0 {
            self.dock.selected = Some(Selected { channel, needle, anchor: (0, 0), head: (total - 1, usize::MAX) });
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
