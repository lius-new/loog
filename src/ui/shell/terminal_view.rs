//! Drawing the terminals: the header's tabs and buttons, the screens side by
//! side and the find box.

use super::super::icons;
use super::super::kit::text_top;
use super::controls::inks;
use super::terminal::{colors, TerminalAct, Tool};
use super::*;
use crate::features::terminal::{TerminalRun, TerminalSize, TerminalSnapshot};
use loog_ui::display::{fade_box, FadeBox};
use loog_ui::surfaces::{choice_led, choice_width, hover_panel, Switcher};
use unicode_segmentation::UnicodeSegmentation;

const PADDING: f32 = 8.0;
/// Room for the running mark before a tab's name.
const LEAD: f32 = 14.0;
/// The widest a tab gets.
const TAB_MOST: f32 = 220.0;
const BUTTON: f32 = 22.0;
/// Between two buttons of the header, and the room a rule takes besides.
const GAP: f32 = 4.0;
const RULE: f32 = 9.0;
/// The narrowest a tab is while its name is typed.
const RENAMED_LEAST: f32 = 160.0;
/// How far a pressed tab moves before it is dragged, how far off the strip it
/// may stray, and how it scrolls a strip from near its ends.
const DRAG_LEAST: f32 = 5.0;
const DRAG_SLACK: f32 = 16.0;
const DRAG_EDGE: f32 = 28.0;
const DRAG_STEP: f32 = 18.0;
/// The narrowest a side-by-side screen is dragged to.
const PANE_LEAST: f32 = 120.0;

/// The box the tabs move in when they do not fit.
/// The scrolled strip of tabs of a place.
fn tab_box(region: u64) -> u64 {
    loog_ui::core::part(loog_ui::core::id("terminal tabs"), region as usize)
}

/// What of `r` lies within `bounds`.
fn within(r: Rect, bounds: Rect) -> Rect {
    let x = r.x.max(bounds.x);
    Rect::new(x, r.y, ((r.x + r.w).min(bounds.x + bounds.w) - x).max(0.0), r.h)
}

/// The grid cells of a run as `(column offset, columns, grapheme)`. A wide
/// character is alone in its run; otherwise each takes one cell.
fn run_cells(run: &TerminalRun) -> impl Iterator<Item = (u16, u16, &str)> {
    let alone = run.text.graphemes(true).nth(1).is_none();
    run.text.graphemes(true).enumerate().map(move |(index, grapheme)| {
        if alone {
            (0, run.columns.max(1), grapheme)
        } else {
            (index as u16, 1, grapheme)
        }
    })
}

impl Shell {
    /// A button of the header, named for its tooltip.
    fn terminal_tool(
        &mut self,
        canvas: &mut Canvas<'_>,
        r: Rect,
        tool: Tool,
        name: &'static str,
        icon: icondata::Icon,
        ink_of: Option<Color>,
        region: u64,
    ) {
        let id = loog_ui::core::part(loog_ui::core::part(loog_ui::core::id("terminal tool"), region as usize), tool as usize);
        let on = match tool {
            Tool::Find => self.terminals.find.as_ref().is_some_and(|find| self.region_of(find.target) == region),
            Tool::Maximize => self.terminals.maximized,
            _ => false,
        };
        loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, r, name, on, move |canvas, x, y, ink| {
            icons::draw(canvas, icon, x, y, 14.0, ink_of.unwrap_or(ink.fade(0.75)));
        });
        self.hits.push(r, Hit::TerminalTool(tool));
    }

    /// The terminals' own tabs and buttons go after the panel's, and the
    /// screens of the chosen group below.
    pub(super) fn draw_terminal_in(&mut self, canvas: &mut Canvas<'_>, tools: Rect, panel: Rect, region: u64) {
        let strip = self.draw_terminal_tools(canvas, tools, region);
        self.draw_terminal_tabs(canvas, strip, region);

        let shown = self.region_active(region);
        let of = shown.and_then(|id| self.terminals.tab(id)).map(|tab| tab.group_id());
        let group: Vec<(u64, f32)> = self
            .region_ids(region)
            .into_iter()
            .filter_map(|id| self.terminals.tab(id))
            .filter(|tab| Some(tab.group_id()) == of)
            .map(|tab| (tab.id(), tab.width_weight()))
            .collect();
        let total: f32 = group.iter().map(|(_, weight)| *weight).sum();
        let least = PANE_LEAST.min(panel.w / group.len().max(1) as f32);
        let free = (panel.w - least * group.len() as f32).max(0.0);
        let mut x = panel.x;
        let target = self.terminals.model.active_id();
        let mut sashes = Vec::new();
        for (index, (id, weight)) in group.iter().enumerate() {
            let wide = if index + 1 == group.len() {
                (panel.x + panel.w - x).max(1.0)
            } else {
                (least + free * weight / total.max(f32::EPSILON)).floor()
            };
            let area = Rect::new(x, panel.y, wide, panel.h);
            self.draw_terminal_screen(canvas, *id, area, target == Some(*id));
            x += wide;
            if let Some((next, _)) = group.get(index + 1) {
                sashes.push((x, *id, *next));
            }
        }
        // Over every screen, so that the edges take the press.
        for (at, left, right) in sashes {
            let span = Rect::new(at - 3.0, panel.y, 6.0, panel.h);
            let dragged = self.drag == Some(Drag::TerminalSplit(left, right));
            self.controls.sash(canvas, span, at, false, dragged);
            self.hits.push(span, Hit::TerminalSplitSash(left, right));
        }
    }

    /// Gives the screens either side of an edge the room up to the pointer.
    pub(super) fn drag_terminal_split(&mut self, left: u64, right: u64, x: f32) -> bool {
        let area = |id: u64| self.terminals.grids.iter().find(|(at, _)| *at == id).map(|(_, area)| *area);
        let (Some(first), Some(second)) = (area(left), area(right)) else { return false };
        let from = first.x - PADDING;
        let to = second.x + second.w + PADDING;
        let least = PANE_LEAST.min((to - from) * 0.5);
        let extra = to - from - least * 2.0;
        if extra <= 0.0 {
            return false;
        }
        self.terminals.model.resize_pair(left, right, (x - from - least) / extra);
        true
    }

    /// The buttons at the right of the header; returns the room left for tabs.
    fn draw_terminal_tools(&mut self, canvas: &mut Canvas<'_>, tools: Rect, region: u64) -> Rect {
        let running = self.region_active(region).is_some_and(|id| self.terminals.running.contains(&id));
        let new = tr("New Terminal");
        let maximize = if self.terminals.maximized { tr("Restore Panel") } else { tr("Maximize Panel") };
        let maximize_icon =
            if self.terminals.maximized { icondata::VsScreenNormal } else { icondata::VsScreenFull };
        let mut buttons: Vec<(Tool, &'static str, icondata::Icon, Option<Color>)> = Vec::new();
        if running {
            buttons.push((Tool::Stop, tr("Stop Running Program"), icondata::VsDebugStop, Some(c().error)));
        }
        buttons.push((Tool::New, new, icondata::VsAdd, None));
        buttons.push((Tool::Shells, tr("Choose Shell"), icondata::VsChevronDown, None));
        buttons.push((Tool::Split, tr("Split Terminal"), icondata::VsSplitHorizontal, None));
        buttons.push((Tool::Find, tr("Find in Terminal"), icondata::VsSearch, None));
        buttons.push((Tool::More, tr("More Actions"), icondata::VsEllipsis, None));
        // The panel alone is maximized.
        if region == super::free::DOCK {
            buttons.push((Tool::Maximize, maximize, maximize_icon, None));
        }

        // A rule parts what acts on the sessions, on this terminal and on the panel.
        let ruled = |tool: Tool| matches!(tool, Tool::Split | Tool::Maximize);
        let width = |buttons: &[(Tool, &str, icondata::Icon, Option<Color>)]| {
            let rules = buttons.iter().filter(|button| ruled(button.0)).count() as f32;
            buttons.len() as f32 * (BUTTON + GAP) + rules * RULE
        };
        let mut x = tools.x + tools.w - width(&buttons);
        // A narrow header keeps its room for the tabs.
        if x < tools.x + 90.0 {
            buttons.retain(|(tool, ..)| matches!(tool, Tool::New | Tool::More | Tool::Stop));
            x = tools.x + tools.w - width(&buttons);
        }
        let right = x - 6.0;
        for (tool, name, icon, ink) in buttons {
            if ruled(tool) {
                loog_ui::display::rule(canvas, Rect::new((x + (RULE - GAP) * 0.5).floor(), tools.y + 7.0, 1.0, tools.h - 14.0), c().border);
                x += RULE;
            }
            let r = Rect::new(x, tools.y + 3.0, BUTTON, tools.h - 6.0);
            self.terminal_tool(canvas, r, tool, name, icon, ink, region);
            x += BUTTON + GAP;
        }
        Rect::new(tools.x, tools.y, (right - tools.x).max(0.0), tools.h)
    }

    fn draw_terminal_tabs(&mut self, canvas: &mut Canvas<'_>, mut strip: Rect, region: u64) {
        let ids = self.region_ids(region);
        let active = self.region_active(region);
        let renamed = self.terminals.rename.as_ref().map(|(id, _)| *id);
        let tabs: Vec<(u64, String, f32)> = ids
            .into_iter()
            .map(|id| {
                let label = self.terminals.label(id);
                let wide = choice_width(canvas, 12.0, Switcher::Chips, &label, true) + LEAD;
                let least = if renamed == Some(id) { RENAMED_LEAST } else { 0.0 };
                (id, label, wide.min(TAB_MOST).max(least))
            })
            .collect();
        let needed: f32 = tabs.iter().map(|tab| tab.2 + 4.0).sum();
        self.terminals.tabs_width.insert(region, needed);
        if needed > strip.w {
            strip.w = (strip.w - BUTTON - 4.0).max(0.0);
            let r = Rect::new(strip.x + strip.w + 4.0, strip.y + 3.0, BUTTON, strip.h - 6.0);
            self.terminal_tool(canvas, r, Tool::Sessions, tr("All Terminals"), icondata::VsListFlat, None, region);
        }
        self.hits.push(strip, Hit::TerminalStrip(region));
        // Before the tabs are laid out, so that what was hidden can be pressed
        // as soon as it shows.
        // Which tab is followed by one that is side by side with it.
        let group = |id: u64| self.terminals.tab(id).map(|tab| tab.group_id());
        let linked: Vec<u64> = tabs.windows(2).filter(|pair| group(pair[0].0) == group(pair[1].0)).map(|pair| pair[0].0).collect();
        // While a tab is dragged, the others make room where it would land.
        let mut rest = Vec::new();
        let mut start = 0.0;
        for (id, _, wide) in &tabs {
            rest.push((*id, start, *wide));
            start += wide + 4.0;
        }
        self.terminals.places.insert(region, rest);
        let dragged = match self.drag {
            Some(Drag::TerminalTab { id, grab, to: Some(to), .. }) => Some((id, grab, to)),
            _ => None,
        };
        let mut order: Vec<usize> = (0..tabs.len()).collect();
        if let Some((id, _, to)) = dragged {
            if let Some(from) = tabs.iter().position(|tab| tab.0 == id) {
                let moved = order.remove(from);
                order.insert(to.min(order.len()), moved);
            }
        }
        let mut offsets = vec![0.0; tabs.len()];
        let mut start = 0.0;
        for index in order {
            offsets[index] = start;
            start += tabs[index].2 + 4.0;
        }
        // Drawn last, over those it passes.
        let mut drawn: Vec<(usize, (u64, String, f32))> = tabs.into_iter().enumerate().collect();
        drawn.sort_by_key(|(_, tab)| dragged.is_some_and(|(id, ..)| id == tab.0));
        let pointer = self.pointer.0;
        let renaming = renamed;
        let focused = self.focus == Focus::TerminalRename;
        let mut places = Vec::new();
        let terminals = &self.terminals;
        let how = FadeBox::new(needed, strip.h);
        fade_box(canvas, &mut self.controls.ui, tab_box(region), strip, how, |canvas, ui, at| {
            for (index, (id, label, wide)) in drawn {
                let key = loog_ui::core::part(tab_box(region), id as usize);
                let held = dragged.filter(|(dragged, ..)| *dragged == id);
                // A held tab is under the pointer; let go, it slides home from there.
                let toward = held.map_or(offsets[index], |(_, grab, _)| {
                    (pointer - grab - at.x).clamp(0.0, (strip.x + strip.w - wide - at.x).max(0.0))
                });
                let eased = ui.ease(key, loog_ui::motion::channel::X, toward, loog_ui::motion::MOVE);
                let x = at.x + if held.is_some() { toward } else { eased };
                let tab = Rect::new(x, strip.y + 3.0, wide, strip.h - 6.0);
                if held.is_some() {
                    canvas.round(tab, 6.0, c().bg);
                } else if dragged.is_none() && linked.contains(&id) {
                    canvas.fill(Rect::new(tab.x + tab.w, tab.y + tab.h * 0.5, 4.0, 1.0), c().text_dim);
                }
                if within(tab, strip).w <= 0.0 {
                    continue;
                }
                if renaming == Some(id) {
                    if let Some((_, field)) = &terminals.rename {
                        super::panels::draw_field(canvas, ui, field, tab, "", focused);
                    }
                    places.push((id, label, tab, None));
                    continue;
                }
                let named = loog_ui::surfaces::Choice { label: &label, chosen: active == Some(id), ink: c().text_muted };
                let close = choice_led(canvas, ui, &inks(), tab, 12.0, Switcher::Chips, &named, true, LEAD).close;
                let (cx, cy) = (tab.x + 14.0, tab.y + tab.h * 0.5);
                if terminals.running.contains(&id) {
                    loog_ui::display::turning(canvas, ui, cx, cy, 5.0, c().diff.add_mark);
                } else {
                    canvas.circle(cx, cy, 3.0, c().text_dim);
                }
                places.push((id, label, tab, close));
            }
        });
        // Hit tests and the next frame find the tabs in their own order.
        places.sort_by(|a, b| a.2.x.total_cmp(&b.2.x));
        for (id, label, tab, close) in places {
            let seen = within(tab, strip);
            if renaming == Some(id) {
                self.hits.push(seen, Hit::TerminalRenameField);
                continue;
            }
            self.hits.push(seen, Hit::TerminalTab(id));
            if let Some(close) = close {
                let close = within(close, strip);
                if close.w > 0.0 {
                    self.hits.push(close, Hit::TerminalClose(id));
                }
            }
            if self.drag.is_none() {
                self.terminal_tip(canvas, id, &label, tab, seen);
            }
        }
    }

    pub(super) fn press_terminal_tab(&mut self, id: u64, x: f32, y: f32) {
        let region = self.region_of(id);
        let Some(strip) = self.hits.rect_of(&Hit::TerminalStrip(region)) else { return };
        let scrolled = self.controls.ui.scroll(tab_box(region)).offset;
        let places = self.terminals.places.get(&region);
        let Some(&(_, start, _)) = places.and_then(|places| places.iter().find(|place| place.0 == id)) else { return };
        let grab = x - (strip.x - scrolled + start);
        self.drag = Some(Drag::TerminalTab { id, grab, from: (x, y), to: None });
    }

    pub(super) fn drag_terminal_tab(
        &mut self,
        id: u64,
        grab: f32,
        from: (f32, f32),
        to: Option<usize>,
        x: f32,
        y: f32,
    ) -> bool {
        if to.is_none() && (x - from.0).hypot(y - from.1) < DRAG_LEAST {
            return false;
        }
        let region = self.region_of(id);
        let Some(strip) = self.hits.rect_of(&Hit::TerminalStrip(region)) else { return false };
        // Off the strip the miniature takes over, until the pointer is back on
        // the strip itself.
        let slack = if self.terminal_map.is_some() { 0.0 } else { DRAG_SLACK };
        if y < strip.y - slack || y >= strip.y + strip.h + slack {
            if self.terminal_map.is_none() {
                self.open_terminal_map(id);
                self.drag = Some(Drag::TerminalTab { id, grab, from, to: None });
            }
            if let Some(map) = &mut self.terminal_map {
                map.point(x, y);
            }
            return true;
        }
        self.terminal_map = None;
        let Some(places) = self.terminals.places.get(&region) else { return false };
        let Some(source) = places.iter().position(|place| place.0 == id) else { return false };
        // Near an end of a strip that scrolls, the tabs out of sight come by.
        if x < strip.x + DRAG_EDGE {
            self.scroll_terminal_tabs(region, -DRAG_STEP);
        } else if x > strip.x + strip.w - DRAG_EDGE {
            self.scroll_terminal_tabs(region, DRAG_STEP);
        }
        let scrolled = self.controls.ui.scroll(tab_box(region)).offset;
        let Some(places) = self.terminals.places.get(&region) else { return false };
        let centre = x - grab + places[source].2 * 0.5 - (strip.x - scrolled);
        // How many of the others have their middle before this one's.
        let slot = |at: f32| {
            let crossed = places.partition_point(|(_, start, wide)| start + wide * 0.5 < at);
            crossed - usize::from(source < crossed)
        };
        // A little over a middle before changing places, so that it does not
        // flicker.
        let current = to.unwrap_or(source);
        let (back, on) = (slot(centre - 4.0), slot(centre + 4.0));
        let next = if back > current {
            back
        } else if on < current {
            on
        } else {
            current
        };
        self.drag = Some(Drag::TerminalTab { id, grab, from, to: Some(next) });
        true
    }

    /// Moves the tabs that do not fit, and says whether they moved.
    pub(super) fn scroll_terminal_tabs(&mut self, region: u64, by: f32) -> bool {
        let Some(strip) = self.hits.rect_of(&Hit::TerminalStrip(region)) else { return false };
        let needed = self.terminals.tabs_width.get(&region).copied().unwrap_or_default();
        self.controls.ui.scroll(tab_box(region)).by(by, needed, strip.w)
    }

    /// The whole name of a hovered tab and where it runs.
    fn terminal_tip(&mut self, canvas: &mut Canvas<'_>, id: u64, label: &str, tab: Rect, seen: Rect) {
        const LINE: f32 = 18.0;
        // The tab's own hover, which the library keys by where it is drawn.
        let target = loog_ui::kit::place_id(tab, 7);
        let (x, y) = self.controls.ui.hover_at();
        if self.controls.ui.resting(target).is_some() && !seen.contains(x, y) {
            return;
        }
        let (title, detail) = (label.to_owned(), self.terminals.detail(id));
        let natural = canvas.text_width(12.0, &detail);
        let widest = canvas.text_width(12.0, &title).max(natural) + 22.0;
        let width = widest.clamp(120.0, 520.0);
        // A long folder wraps, so that all of it can be read.
        let lines = (natural / (width - 20.0)).ceil().max(1.0);
        let size = (width, LINE * (lines + 1.0) + 10.0);
        let name = title.clone();
        let muted = c().text_muted;
        let side = loog_ui::overlay::Side::Top;
        hover_panel(canvas, &mut self.controls.ui, target, tab, side, size, &name, move |ui, c, area| {
            let line = Rect::new(area.x + 10.0, area.y + 5.0, area.w - 20.0, LINE);
            loog_ui::display::fade_text(c, ui, loog_ui::kit::place_id(line, 8), line, 12.0, ui.theme.foreground, &title);
            let body = Rect::new(line.x, line.y + LINE, line.w, LINE * lines);
            c.paragraph(body, 12.0, muted, Default::default(), &detail);
        });
    }

    /// The character grid of a terminal's screen as drawn last.
    pub(super) fn grid_size(&self, id: u64) -> TerminalSize {
        let area = self
            .terminals
            .grids
            .iter()
            .find(|(at, _)| *at == id)
            .map_or(Rect::new(0.0, 0.0, 640.0, 384.0), |(_, area)| *area);
        let (width, height) = self.terminals.cell;
        let cols = (area.w / width).floor().clamp(2.0, 500.0);
        let rows = (area.h / height).floor().clamp(1.0, 300.0);
        TerminalSize {
            rows: rows as u16,
            cols: cols as u16,
            pixel_width: (cols * width) as u16,
            pixel_height: (rows * height) as u16,
        }
    }

    /// One terminal's screen filling `panel`, starting its shell if it has none.
    pub(super) fn draw_terminal_screen(&mut self, canvas: &mut Canvas<'_>, id: u64, panel: Rect, chosen: bool) {
        let area = Rect::new(
            panel.x + PADDING,
            panel.y,
            (panel.w - PADDING * 2.0).max(1.0),
            panel.h.max(1.0),
        );
        self.hits.push(panel, Hit::TerminalGrid(id));
        let (width, height) = (self.terminal_code.column, self.terminal_code.line_height);
        self.terminals.cell = (width, height);
        self.terminals.grids.push((id, area));
        let size = self.grid_size(id);
        let Some(terminal) = self.terminals.handle(id) else { return };
        let folder = self.start_directory(id);
        terminal.ensure_started(folder.as_deref(), size, self.notifier());
        // The shell is told once a size that is on its way has arrived.
        if self.terminals.covering <= 0.0 || self.terminals.covering >= 1.0 {
            terminal.resize(size);
        }
        let snapshot = terminal.snapshot_with_palette(&colors());
        if chosen {
            self.note_screen(id, &snapshot);
        }
        let focused = chosen && self.focus == Focus::Terminal && !self.covered() && !self.terminals.away;
        let lit = self.caret_lit();
        self.terminals.blink_on = lit;
        self.draw_cells(canvas, area, &snapshot, focused, lit);
        if focused {
            self.draw_terminal_caret_text(canvas, area, &snapshot);
        }
        // Scrolled by rows back from the newest line.
        let history = snapshot.scrollback_rows;
        let above = history.saturating_sub(snapshot.scrollback) as f32 * height;
        let length = area.h + history as f32 * height;
        let next = self.controls.bar(canvas, &format!("bar terminal {id}"), panel, length, above);
        if next != above {
            terminal.set_scrollback(history.saturating_sub((next / height).round() as usize));
        }
        self.draw_terminal_find(canvas, id, panel);
    }

    fn draw_cells(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        snapshot: &TerminalSnapshot,
        focused: bool,
        lit: bool,
    ) {
        let (width, height) = self.terminals.cell;
        let code = &mut self.terminal_code;
        let font_size = code.font_size;
        let scale = code.scale;
        let foreground = c().text;
        canvas.clip(area, |canvas| {
            let cell = |row: usize, col: u16, cols: u16| {
                Rect::new(
                    area.x + f32::from(col) * width,
                    area.y + row as f32 * height,
                    f32::from(cols) * width,
                    height,
                )
            };
            for (row, runs) in snapshot.lines.iter().enumerate() {
                for run in runs {
                    if let Some(background) = run.style.background {
                        canvas.fill(cell(row, run.start_col, run.columns), Color::rgb(background));
                    }
                }
            }
            // Over the cells' colours and under their glyphs.
            for &(row, from, to) in &snapshot.selection {
                canvas.fill(cell(usize::from(row), from, to.saturating_sub(from)), c().selection);
            }
            for (row, runs) in snapshot.lines.iter().enumerate() {
                let baseline = area.y + row as f32 * height + height * 0.5 + font_size * 0.36;
                for run in runs {
                    let color = run.style.foreground.map_or(foreground, Color::rgb);
                    let color = if run.style.dim { color.fade(0.56) } else { color };
                    // Each cell is pinned to its column, so that a glyph of
                    // another width cannot move what follows it.
                    for (offset, columns, grapheme) in run_cells(run) {
                        if grapheme.trim().is_empty() {
                            continue;
                        }
                        let at = cell(row, run.start_col + offset, columns);
                        let line = code.cell(grapheme, run.style.bold);
                        let spare = (at.w - line.width / scale).max(-width) * 0.5;
                        let left = if columns > 1 || spare.abs() > 0.5 { at.x + spare } else { at.x };
                        canvas.line_colored(left, baseline, &line, |_| color);
                    }
                    if run.style.underline {
                        let at = cell(row, run.start_col, run.columns);
                        canvas.fill(Rect::new(at.x, baseline + 3.0, at.w, 1.0), color);
                    }
                }
            }
            if let Some((row, from, to)) = snapshot.link {
                let at = cell(usize::from(row), from, to.saturating_sub(from));
                canvas.fill(Rect::new(at.x, at.y + at.h - 3.0, at.w, 1.0), c().text);
            }
            if snapshot.cursor_visible && snapshot.scrollback == 0 {
                let (row, col) = snapshot.cursor;
                let at = cell(usize::from(row), col, 1);
                if !focused {
                    let edge = c().text_dim;
                    for side in [
                        Rect::new(at.x, at.y, at.w, 1.0),
                        Rect::new(at.x, at.y + at.h - 1.0, at.w, 1.0),
                        Rect::new(at.x, at.y, 1.0, at.h),
                        Rect::new(at.x + at.w - 1.0, at.y, 1.0, at.h),
                    ] {
                        canvas.fill(side, edge);
                    }
                } else if lit {
                    canvas.fill(at, c().text_soft.fade(0.78));
                }
            }
            let note = snapshot.status.message().or_else(|| snapshot.notice.clone());
            if let Some(note) = note {
                let line = Rect::new(area.x, area.y + area.h - height, area.w, height);
                canvas.fill(line, c().bg);
                canvas.text(line.x, text_top(line, 12.0), 12.0, c().text_dim, &note);
            }
        });
    }

    /// What an input method is composing, at the caret, and where its list goes.
    fn draw_terminal_caret_text(&mut self, canvas: &mut Canvas<'_>, area: Rect, snapshot: &TerminalSnapshot) {
        let (width, height) = self.terminals.cell;
        let (row, col) = snapshot.cursor;
        let x = area.x + f32::from(col) * width;
        let y = area.y + f32::from(row) * height;
        canvas.text_input(Rect::new(x, y, width, height));
        if self.composing.0.is_empty() {
            return;
        }
        let line = self.terminal_code.shape(&self.composing.0);
        let scale = self.terminal_code.scale;
        let wide = line.width / scale;
        let x = x.min((area.x + area.w - wide).max(area.x));
        let before = self.composing.0.char_indices().nth(self.composing.1).map_or(self.composing.0.len(), |c| c.0);
        canvas.fill(Rect::new(x, y, wide, height), c().surface);
        let baseline = y + height * 0.5 + self.terminal_code.font_size * 0.36;
        canvas.line_colored(x, baseline, &line, |_| c().text);
        canvas.fill(Rect::new(x, y + height - 2.0, wide, 1.0), c().text);
        canvas.fill(Rect::new(x + line.x_of(before) / scale, y, 1.0, height), c().text);
    }

    /// The find box at the top right of the screen it searches.
    fn draw_terminal_find(&mut self, canvas: &mut Canvas<'_>, id: u64, panel: Rect) {
        let open = self.terminals.find.as_ref().is_some_and(|find| find.target == id);
        // Asked of every screen in every frame, so that the box also comes in
        // the first time.
        let name = loog_ui::core::part(loog_ui::core::id("terminal find box"), id as usize);
        let p = loog_ui::display::opened(&mut self.controls.ui, name, open);
        if !open && p <= 0.0 {
            self.terminals.find_leaving.take_if(|find| find.target == id);
            return;
        }
        let taken = self.hits.len();
        // While it goes, it is only looked at.
        let was = self.controls.ui.look_only(!open);
        canvas.clip(panel, |canvas| {
            loog_ui::kit::settle(canvas, p, 8.0, |canvas| self.draw_find_box(canvas, id, panel));
        });
        self.controls.ui.look_only(was);
        if !open {
            self.hits.truncate(taken);
        }
    }

    /// One bare line: what is searched for, how many there are, and the way to
    /// the one before, the one after and out.
    fn draw_find_box(&mut self, canvas: &mut Canvas<'_>, id: u64, panel: Rect) {
        const WIDEST: f32 = 340.0;
        const HIGH: f32 = 30.0;
        const COUNT: f32 = 76.0;
        /// Keeps the box clear of the screen's scrollbar.
        const RIGHT: f32 = 14.0;
        const TOP: f32 = 8.0;
        let kept = [&self.terminals.find, &self.terminals.find_leaving];
        let Some(find) = kept.into_iter().flatten().find(|find| find.target == id) else { return };
        let width = WIDEST.min((panel.w - RIGHT * 2.0).max(0.0));
        let card = Rect::new(panel.x + panel.w - RIGHT - width, panel.y + TOP, width, HIGH);
        loog_ui::kit::surface(canvas, &self.controls.ui, card);
        self.controls.block(card);
        self.hits.push(card, Hit::Panel);

        // The buttons from the right edge, the count before them, and the field
        // in what is left.
        let buttons = card.x + card.w - 4.0 - 3.0 * BUTTON - 2.0 * 2.0;
        let count_from = (buttons + 2.0 - COUNT).max(card.x);
        let input = Rect::new(card.x, card.y + 3.0, (count_from - 4.0 - card.x).max(8.0), HIGH - 6.0);
        let focused = self.focus == Focus::TerminalFind && self.terminals.find.is_some();
        find.field.draw_bare(canvas, &mut self.controls.ui, input, tr("Find"), focused);
        self.hits.push(input, Hit::TerminalFindField);
        let empty = find.field.text().is_empty();
        let (count, ink) = if empty || find.unsearched {
            (String::new(), c().text_muted)
        } else if find.status.total == 0 {
            (tr("No results").to_owned(), c().error)
        } else {
            (format!("{}/{}", find.status.current, find.status.total), c().text_muted)
        };
        let line = Rect::new(count_from, card.y, buttons + 2.0 - count_from, card.h);
        let wide = canvas.text_width(12.0, &count);
        canvas.text(line.x + line.w - wide - 4.0, text_top(line, 12.0), 12.0, ink, &count);
        let mut x = buttons;
        for (step, name, icon) in [
            (-1_i8, tr("Previous Match"), icondata::VsChevronUp),
            (1, tr("Next Match"), icondata::VsChevronDown),
            (0, tr("Close Search"), icondata::VsClose),
        ] {
            let r = Rect::new(x, card.y + (HIGH - BUTTON) * 0.5, BUTTON, BUTTON);
            let id = loog_ui::core::part(loog_ui::core::id("terminal find"), (step + 1) as usize);
            loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, r, name, false, move |canvas, x, y, ink| {
                icons::draw(canvas, icon, x, y, 14.0, ink.fade(0.75));
            });
            self.hits.push(r, Hit::TerminalFind(step));
            x += BUTTON + 2.0;
        }
    }

    /// A header's button was pressed: what it does, it does to the terminal of
    /// that header's place.
    pub(super) fn aim_tool(&mut self, tool: Tool, x: f32, y: f32) {
        let region = self.region_at(x, y);
        let shown = self.region_active(region);
        if let Some(id) = shown {
            self.terminals.select(id);
        }
        self.free.into = shown.filter(|_| region != super::free::DOCK);
        self.terminals.pressed_tool = self.hits.rect_at(x, y).map(|at| (tool, at));
    }

    pub(super) fn terminal_tool_click(&mut self, tool: Tool) {
        let active = self.terminals.model.active_id();
        match tool {
            Tool::Stop => {
                // The byte a keyboard Ctrl+C sends to what runs in front.
                if let Some(terminal) = active.and_then(|id| self.terminals.handle(id)) {
                    terminal.write(&[0x03]);
                }
                self.focus = Focus::Terminal;
            }
            Tool::New => self.new_terminal(),
            Tool::Shells => self.terminal_shell_menu(),
            Tool::Split => {
                if let Some(id) = active {
                    self.run_terminal(TerminalAct::Split(id));
                }
            }
            Tool::Find => self.toggle_terminal_find(),
            Tool::More => self.terminal_more_menu(),
            Tool::Maximize => self.terminals.maximized = !self.terminals.maximized,
            Tool::Sessions => self.terminal_sessions_menu(),
        }
    }

    /// Opens the find box over the terminal with the keys, or closes it.
    pub(super) fn toggle_terminal_find(&mut self) {
        let Some(target) = self.terminals.model.active_id() else { return };
        if self.terminals.find.as_ref().is_some_and(|find| find.target == target) {
            return self.close_terminal_find();
        }
        self.close_terminal_find();
        self.terminals.find = Some(super::terminal::TerminalFind {
            target,
            field: Default::default(),
            status: Default::default(),
            unsearched: false,
        });
        self.focus = Focus::TerminalFind;
    }

    pub(super) fn close_terminal_find(&mut self) {
        let Some(find) = self.terminals.find.take() else { return };
        if let Some(terminal) = self.terminals.handle(find.target) {
            terminal.search_clear();
        }
        self.terminals.find_leaving = Some(find);
        self.focus = Focus::Terminal;
    }

    pub(super) fn search_terminal(&mut self) {
        let Some(find) = &mut self.terminals.find else { return };
        let terminal = self.terminals.model.tabs().iter().find(|tab| tab.id() == find.target);
        let Some(tab) = terminal else { return };
        find.status = self.terminals.runtime.handle(find.target, tab.shell()).search(find.field.text());
        find.unsearched = false;
    }

    /// There is one find box, and it searches the terminal in focus: of a
    /// split, the pane last clicked.
    pub(super) fn follow_terminal_find(&mut self) {
        // A press in a pane may be the start of a selection there.
        if matches!(self.drag, Some(Drag::Terminal(_))) {
            return;
        }
        let Some(active) = self.terminals.model.active_id() else { return };
        let Some(before) = self.terminals.find.as_ref().map(|find| find.target).filter(|&id| id != active) else { return };
        if let Some(terminal) = self.terminals.handle(before) {
            terminal.search_clear();
        }
        // What was just selected there is left to be copied.
        let selected = self.terminals.handle(active).and_then(|terminal| terminal.selected_text()).is_some_and(|text| !text.is_empty());
        if let Some(find) = &mut self.terminals.find {
            find.target = active;
            find.status = Default::default();
            find.unsearched = !find.field.text().is_empty();
        }
        if !selected {
            self.search_terminal();
        }
    }

    pub(super) fn step_terminal_search(&mut self, step: i32) {
        if self.terminals.find.as_ref().is_some_and(|find| find.unsearched) {
            return self.search_terminal();
        }
        let Some(target) = self.terminals.find.as_ref().map(|find| find.target) else { return };
        let Some(terminal) = self.terminals.handle(target) else { return };
        let status = terminal.search_step(step);
        if let Some(find) = &mut self.terminals.find {
            find.status = status;
        }
    }
}

