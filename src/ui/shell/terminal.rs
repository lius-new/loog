//! The terminals in the panel under the panes.

use super::super::icons;
use super::controls::inks;
use loog_ui::surfaces::choice;
use loog_ui::surfaces::choice_width;
use loog_ui::surfaces::Switcher;
use super::super::kit::text_top;
use super::dock::Dock;
use super::*;
use crate::features::terminal::input::{
    control_character, key_bytes, Modifiers as Held, NamedKey, TerminalKey,
};
use crate::features::terminal::model::TerminalModel;
use crate::features::terminal::profiles::ShellProfile;
use crate::features::terminal::screen::Palette;
use crate::features::terminal::{ShellKind, TerminalSize, TerminalStatus};
use crate::infrastructure::terminal::notification::FrameNotifier;
use crate::infrastructure::terminal::runtime::{TerminalHandle, TerminalRuntime};
use loog_render::{Key, Modifiers};
use std::sync::Arc;

pub(crate) const HEADER: f32 = 28.0;
const PADDING: f32 = 8.0;
/// The terminal's colours, from the theme in use.
fn colors() -> Palette {
    let theme = c();
    Palette {
        ansi: theme.ansi,
        ansi_backgrounds: theme.ansi_backgrounds,
        foreground: theme.text_soft.hex(),
        background: theme.bg.hex(),
    }
}

pub(crate) struct Terminals {
    pub(crate) model: TerminalModel,
    runtime: Arc<TerminalRuntime>,
    pub(crate) open: bool,
    pub(crate) height: f32,
    /// The shell new terminals run.
    pub(crate) shell: ShellKind,
    /// Where the character grid was drawn last, and the size of one cell.
    grid: (Rect, f32, f32),
}

impl Default for Terminals {
    fn default() -> Self {
        Terminals {
            model: TerminalModel::restored(Vec::new(), None),
            runtime: Arc::new(TerminalRuntime::default()),
            open: false,
            height: 240.0,
            shell: ShellKind::default(),
            grid: (Rect::new(0.0, 0.0, 0.0, 0.0), 8.0, 16.0),
        }
    }
}

impl Terminals {
    pub(crate) fn active(&self) -> Option<TerminalHandle> {
        let tab = self.model.active()?;
        Some(self.runtime.handle(tab.id(), tab.shell()))
    }

    /// Puts back the terminals of an earlier session, each with a new shell.
    pub(crate) fn restore(&mut self, model: TerminalModel, open: bool) {
        self.model = model;
        self.open = open;
        self.runtime.synchronize(&self.model);
    }

    pub(crate) fn add(&mut self, cwd: Option<PathBuf>) {
        self.model.add_at(self.shell, cwd);
        self.runtime.synchronize(&self.model);
    }

    fn close(&mut self, id: u64, notifier: FrameNotifier) {
        if let Some(tab) = self.model.close(id) {
            self.runtime.handle(id, tab.shell()).terminate(notifier);
        }
        if self.model.is_empty() {
            self.open = false;
        }
    }

    /// The shells the user added to the built-in ones.
    pub(crate) fn set_profiles(&mut self, profiles: Vec<ShellProfile>) {
        self.runtime.set_profile_source(move || profiles.clone());
        self.runtime.refresh_profiles(&self.model);
    }

    pub(crate) fn shutdown(&self) {
        self.runtime.shutdown();
    }

    /// The cell and the nearest cell boundary at a point.
    fn cell_at(&self, x: f32, y: f32) -> (u16, u16, u16) {
        let (area, width, height) = self.grid;
        let row = ((y - area.y) / height).floor().clamp(0.0, (area.h / height - 1.0).max(0.0));
        let along = ((x - area.x) / width).max(0.0);
        (row as u16, along.round() as u16, along.floor() as u16)
    }
}

impl Shell {
    fn notifier(&self) -> FrameNotifier {
        let waker = self.waker.clone();
        FrameNotifier::new(move || {
            if let Some(waker) = &waker {
                waker.wake();
            }
        })
    }

    pub(super) fn new_terminal(&mut self) {
        let cwd = self.explorer.root().map(Path::to_path_buf);
        self.terminals.add(cwd);
        self.terminals.open = true;
        self.dock.tab = Dock::Terminal;
        self.focus = Focus::Terminal;
    }

    pub(super) fn toggle_terminal(&mut self) {
        if self.terminals.open && self.focus == Focus::Terminal {
            self.terminals.open = false;
            self.focus = Focus::Text;
        } else if self.terminals.model.is_empty() {
            self.new_terminal();
        } else {
            self.show_dock(Dock::Terminal);
        }
    }

    pub(super) fn close_terminal(&mut self, id: u64) {
        let notifier = self.notifier();
        self.terminals.close(id, notifier);
        if !self.terminals.open && self.focus == Focus::Terminal {
            self.focus = Focus::Text;
        }
    }

    pub(super) fn close_terminal_panel(&mut self) {
        self.terminals.open = false;
        if self.focus == Focus::Terminal {
            self.focus = Focus::Text;
        }
    }

    /// Sends a key no shortcut claimed to the shell.
    pub(super) fn terminal_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(terminal) = self.terminals.active() else { return false };
        let snapshot = terminal.snapshot_with_palette(&colors());
        if key == Key::Enter
            && matches!(snapshot.status, TerminalStatus::Exited(_) | TerminalStatus::Failed(_))
        {
            let size = self.grid_size();
            let cwd = self.explorer.root().map(Path::to_path_buf);
            terminal.restart(terminal.shell(), cwd.as_deref(), size, self.notifier());
            return true;
        }
        let mut held = Held::empty();
        for (down, bit) in [(mods.shift, Held::SHIFT), (mods.alt, Held::ALT), (mods.ctrl, Held::CONTROL)] {
            if down {
                held = held | bit;
            }
        }
        let named = match key {
            Key::Up => Some(NamedKey::ArrowUp),
            Key::Down => Some(NamedKey::ArrowDown),
            Key::Left => Some(NamedKey::ArrowLeft),
            Key::Right => Some(NamedKey::ArrowRight),
            Key::Home => Some(NamedKey::Home),
            Key::End => Some(NamedKey::End),
            Key::Insert => Some(NamedKey::Insert),
            Key::Delete => Some(NamedKey::Delete),
            Key::PageUp => Some(NamedKey::PageUp),
            Key::PageDown => Some(NamedKey::PageDown),
            Key::Backspace => Some(NamedKey::Backspace),
            Key::Enter => Some(NamedKey::Enter),
            Key::Tab => Some(NamedKey::Tab),
            Key::Escape => Some(NamedKey::Escape),
            Key::F(number) => Some(NamedKey::Function(number)),
            Key::Char(_) | Key::Space => None,
        };
        let bytes = match (named, key) {
            (Some(named), _) => {
                key_bytes(TerminalKey::Named(named), held, snapshot.application_cursor)
            }
            // Plain typing arrives as text; only chords are read from keys.
            (None, Key::Char(c)) if mods.ctrl && !mods.alt => {
                control_character(c.to_ascii_lowercase()).map(|byte| vec![byte])
            }
            (None, Key::Char(c)) if mods.alt && !mods.ctrl => {
                Some(vec![0x1b, c.to_ascii_lowercase() as u8])
            }
            (None, Key::Space) if mods.ctrl => Some(vec![0]),
            _ => None,
        };
        match bytes {
            Some(bytes) => {
                terminal.write(&bytes);
                true
            }
            None => false,
        }
    }

    pub(super) fn terminal_write(&mut self, bytes: &[u8]) -> bool {
        let Some(terminal) = self.terminals.active() else { return false };
        terminal.write(bytes);
        true
    }

    pub(super) fn terminal_press(&mut self, x: f32, y: f32, extend: bool) {
        self.focus = Focus::Terminal;
        let (row, boundary, cell) = self.terminals.cell_at(x, y);
        if let Some(terminal) = self.terminals.active() {
            terminal.press_selection(row, boundary, cell, extend);
        }
        self.drag = Some(Drag::Terminal);
    }

    pub(super) fn terminal_drag(&mut self, x: f32, y: f32) {
        let (row, boundary, _) = self.terminals.cell_at(x, y);
        if let Some(terminal) = self.terminals.active() {
            terminal.extend_selection(row, boundary);
        }
    }

    pub(super) fn terminal_wheel(&mut self, x: f32, y: f32, down: f32) -> bool {
        let (row, _, cell) = self.terminals.cell_at(x, y);
        let Some(terminal) = self.terminals.active() else { return false };
        terminal.set_mouse_position(row, cell);
        terminal.wheel(-down, Held::empty());
        true
    }

    pub(super) fn terminal_selection(&self) -> Option<String> {
        self.terminals.active()?.selected_text().filter(|text| !text.is_empty())
    }

    pub(super) fn terminal_paste(&mut self, text: &str) -> bool {
        let Some(terminal) = self.terminals.active() else { return false };
        terminal.paste(text);
        true
    }

    /// The character grid that fits the panel.
    fn grid_size(&self) -> TerminalSize {
        let (area, width, height) = self.terminals.grid;
        let cols = (area.w / width).floor().clamp(2.0, 500.0);
        let rows = (area.h / height).floor().clamp(1.0, 300.0);
        TerminalSize {
            rows: rows as u16,
            cols: cols as u16,
            pixel_width: (cols * width) as u16,
            pixel_height: (rows * height) as u16,
        }
    }

    /// The terminals' own tabs go after the panel's, and the screen below them.
    pub(super) fn draw_terminal(&mut self, canvas: &mut Canvas<'_>, tools: Rect, panel: Rect) {
        let active = self.terminals.model.active_id();
        let tabs: Vec<(u64, String)> = self
            .terminals
            .model
            .tabs()
            .iter()
            .map(|tab| {
                let handle = self.terminals.runtime.handle(tab.id(), tab.shell());
                (tab.id(), tab.title().unwrap_or_else(|| handle.short_label()))
            })
            .collect();
        let mut x = tools.x;
        for (id, label) in tabs {
            let wide = choice_width(canvas, 12.0, Switcher::Chips, &label, true);
            let tab = Rect::new(x, tools.y + 3.0, wide, tools.h - 6.0);
            let one = loog_ui::surfaces::Choice {
                label: &label,
                chosen: active == Some(id),
                ink: c().text_muted,
            };
            let place = choice(canvas, &mut self.controls.ui, &inks(), tab, 12.0, Switcher::Chips, &one, true);
            self.hits.push(place.body, Hit::TerminalTab(id));
            if let Some(close) = place.close {
                self.hits.push(close, Hit::TerminalClose(id));
            }
            x += wide + 4.0;
        }
        let new = Rect::new(x, tools.y + 3.0, 22.0, tools.h - 6.0);
        let id = loog_ui::core::id("terminal new");
        loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, new, tr("New Terminal"), false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsAdd, x, y, 14.0, ink.fade(0.75));
        });
        self.hits.push(new, Hit::TerminalNew);

        let area = Rect::new(
            panel.x + PADDING,
            panel.y,
            (panel.w - PADDING * 2.0).max(1.0),
            panel.h.max(1.0),
        );
        self.hits.push(Rect::new(panel.x, area.y, panel.w, area.h), Hit::TerminalGrid);
        let (width, height) = (self.terminal_code.column, self.terminal_code.line_height);
        self.terminals.grid = (area, width, height);
        let size = self.grid_size();
        let cwd = self.explorer.root().map(Path::to_path_buf);
        let notifier = self.notifier();
        let Some(terminal) = self.terminals.active() else { return };
        terminal.ensure_started(cwd.as_deref(), size, notifier);
        terminal.resize(size);
        let colors = colors();
        let snapshot = terminal.snapshot_with_palette(&colors);
        let focused = self.focus == Focus::Terminal && !self.covered();
        let font_size = self.terminal_code.font_size;
        let code = &mut self.terminal_code;
        // Scrolled by rows back from the newest line.
        let history = snapshot.scrollback_rows;
        let above = history.saturating_sub(snapshot.scrollback) as f32 * height;
        canvas.clip(area, |canvas| {
            for &(row, from, to) in &snapshot.selection {
                let r = Rect::new(
                    area.x + f32::from(from) * width,
                    area.y + f32::from(row) * height,
                    f32::from(to - from) * width,
                    height,
                );
                canvas.fill(r, c().selection);
            }
            for (row, runs) in snapshot.lines.iter().enumerate() {
                let top = area.y + row as f32 * height;
                for run in runs {
                    let left = area.x + f32::from(run.start_col) * width;
                    if let Some(background) = run.style.background {
                        let wide = f32::from(run.columns) * width;
                        canvas.fill(Rect::new(left, top, wide, height), Color::rgb(background));
                    }
                    let color = Color::rgb(run.style.foreground.unwrap_or(colors.foreground));
                    let color = if run.style.dim { c().text_dim } else { color };
                    let line = code.shape(&run.text);
                    let baseline = top + height * 0.5 + font_size * 0.36;
                    canvas.line_colored(left, baseline, &line, |_| color);
                    if run.style.underline {
                        let wide = f32::from(run.columns) * width;
                        canvas.fill(Rect::new(left, baseline + 3.0, wide, 1.0), color);
                    }
                }
            }
            if snapshot.cursor_visible && snapshot.scrollback == 0 {
                let (row, col) = snapshot.cursor;
                let caret = Rect::new(
                    area.x + f32::from(col) * width,
                    area.y + f32::from(row) * height,
                    if focused { 2.0 } else { width },
                    height,
                );
                canvas.fill(caret, if focused { c().text } else { c().thumb() });
            }
            let note = snapshot.notice.clone().or_else(|| snapshot.status.message());
            if let Some(note) = note {
                let line = Rect::new(area.x, area.y + area.h - ROW_H, area.w, ROW_H);
                canvas.fill(line, c().surface);
                canvas.text(line.x + 4.0, text_top(line, 12.0), 12.0, c().text_muted, &note);
            }
        });
        let length = area.h + history as f32 * height;
        let next = self.controls.bar(canvas, "bar terminal", area, length, above);
        if next != above {
            if let Some(terminal) = self.terminals.active() {
                terminal.set_scrollback(history.saturating_sub((next / height).round() as usize));
            }
        }
    }
}
