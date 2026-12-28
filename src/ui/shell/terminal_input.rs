//! Keys, the clipboard and the pointer, as the terminals take them.

use super::terminal::colors;
use super::*;
use crate::features::terminal::input::{
    self, control_character, key_bytes, Modifiers as Held, NamedKey, TerminalKey,
};
use crate::features::terminal::TerminalStatus;
use loog_render::{Key, Modifiers, RawKey};
use std::time::{Duration, Instant};

/// Half of a blink of the caret.
const BLINK: Duration = Duration::from_millis(530);
/// How often a selection dragged past an edge scrolls on.
const SCROLL_EVERY: Duration = Duration::from_millis(50);

fn held(mods: Modifiers) -> Held {
    let mut held = Held::empty();
    for (down, bit) in [(mods.shift, Held::SHIFT), (mods.alt, Held::ALT), (mods.ctrl, Held::CONTROL)] {
        if down {
            held = held | bit;
        }
    }
    held
}

/// Shift, Ctrl, Alt, Caps Lock and the Windows keys: no key event, only raw ones.
fn modifier_key(virtual_key: u16) -> bool {
    matches!(virtual_key, 0x10 | 0x11 | 0x12 | 0x14 | 0x5b | 0x5c)
}

/// A key as the record a shell in Win32 input mode reads; none for what text
/// input delivers on its own.
pub(super) fn win32_record(key: RawKey) -> Option<Vec<u8>> {
    let code = key.virtual_key;
    let mut text = String::new();
    let named = modifier_key(code)
        || matches!(code, 8 | 9 | 13 | 19 | 27 | 33..=40 | 44..=46 | 93 | 144 | 145 | 0x70..=0x87);
    if named {
        text.extend(match code {
            8 => Some('\x08'),
            9 => Some('\t'),
            13 => Some('\r'),
            27 => Some('\x1b'),
            _ => None,
        });
    } else {
        let character = key.character?;
        let (ctrl, alt) = (key.mods.ctrl, key.mods.alt);
        // Plain typing, input methods and AltGr symbols arrive as text.
        if key.down
            && ((!ctrl && !alt)
                || (ctrl && alt && !character.is_ascii_alphabetic())
                || !character.is_ascii())
        {
            return None;
        }
        text.push(if ctrl {
            control_character(character).map(char::from).unwrap_or(character)
        } else {
            character
        });
    }
    let control = u32::from(key.mods.shift) * 16
        | u32::from(key.mods.alt) * 2
        | u32::from(key.mods.ctrl) * 8
        | u32::from(key.caps_lock) * 128
        | u32::from(key.num_lock) * 32
        | u32::from(key.extended) * 256;
    Some(input::win32_key_bytes(code, key.scan, &text, key.down, control))
}

impl Shell {
    /// Whether a terminal has the keys and nothing lies over it.
    fn typing_in_terminal(&self) -> bool {
        self.focus == Focus::Terminal && !self.covered()
    }

    fn win32_mode(&self, id: u64) -> bool {
        self.terminals
            .handle(id)
            .is_some_and(|terminal| terminal.snapshot_with_palette(&colors()).win32_input_mode)
    }

    /// Every key, before anything else is made of it.
    pub(super) fn terminal_raw(&mut self, key: RawKey) -> bool {
        let link = self.hover_link(key.mods.ctrl || key.mods.meta);
        self.terminals.last_raw = Some(key);
        if !key.down {
            self.release_terminal_keys(|held| held.virtual_key == key.virtual_key, key.mods);
        } else if modifier_key(key.virtual_key) && self.typing_in_terminal() {
            if let Some(id) = self.terminals.model.active_id().filter(|id| self.win32_mode(*id)) {
                if let (Some(terminal), Some(bytes)) = (self.terminals.handle(id), win32_record(key)) {
                    terminal.write_protocol(&bytes);
                    self.remember_press(id, key);
                }
            }
        }
        link
    }

    fn remember_press(&mut self, id: u64, key: RawKey) {
        let pressed = &mut self.terminals.pressed;
        if !pressed.iter().any(|(at, held)| *at == id && held.virtual_key == key.virtual_key) {
            pressed.push((id, key));
        }
    }

    /// Tells shells in Win32 input mode that keys they saw go down came up.
    pub(super) fn release_terminal_keys(&mut self, which: impl Fn(&RawKey) -> bool, mods: Modifiers) {
        let mut released = Vec::new();
        self.terminals.pressed.retain(|(id, key)| {
            if which(key) {
                released.push((*id, RawKey { down: false, mods, ..*key }));
                return false;
            }
            true
        });
        for (id, key) in released {
            if let (Some(terminal), Some(bytes)) = (self.terminals.handle(id), win32_record(key)) {
                terminal.write_protocol(&bytes);
            }
        }
    }

    /// Sends a key no shortcut claimed to the shell.
    pub(super) fn terminal_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(id) = self.terminals.model.active_id() else { return false };
        let Some(terminal) = self.terminals.handle(id) else { return false };
        let snapshot = terminal.snapshot_with_palette(&colors());
        self.terminals.blink_from = Instant::now();
        if key == Key::Enter
            && matches!(snapshot.status, TerminalStatus::Exited(_) | TerminalStatus::Failed(_))
        {
            let size = self.grid_size(id);
            let folder = self.start_directory(id);
            terminal.restart(terminal.shell(), folder.as_deref(), size, self.notifier());
            return true;
        }
        if snapshot.win32_input_mode {
            if let Some(raw) = self.terminals.last_raw.filter(|raw| raw.down) {
                self.remember_press(id, raw);
                return match win32_record(raw) {
                    Some(bytes) => {
                        terminal.write_protocol(&bytes);
                        true
                    }
                    None => false,
                };
            }
        }
        let held = held(mods);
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
        self.terminals.blink_from = Instant::now();
        terminal.write(bytes);
        true
    }

    /// The selected text, which stops being selected: Ctrl+C can interrupt next.
    pub(super) fn take_terminal_selection(&mut self) -> Option<String> {
        let terminal = self.terminals.active()?;
        let text = terminal.selected_text().filter(|text| !text.is_empty())?;
        terminal.clear_selection();
        Some(text)
    }

    pub(super) fn terminal_paste(&mut self, text: &str) -> bool {
        let Some(terminal) = self.terminals.active() else { return false };
        self.terminals.blink_from = Instant::now();
        terminal.paste(text);
        true
    }

    fn grid(&self, id: u64) -> Option<Rect> {
        self.terminals.grids.iter().find(|(at, _)| *at == id).map(|(_, area)| *area)
    }

    /// The row, the nearest cell boundary and the cell at a point.
    fn cell_at(&self, id: u64, x: f32, y: f32) -> Option<(u16, u16, u16)> {
        let area = self.grid(id)?;
        let (width, height) = self.terminals.cell;
        let row = ((y - area.y) / height).floor().clamp(0.0, (area.h / height - 1.0).floor().max(0.0));
        let along = ((x - area.x) / width).max(0.0);
        let last = (area.w / width).floor().max(1.0);
        Some((row as u16, along.round().min(last) as u16, along.floor().min(last - 1.0) as u16))
    }

    pub(super) fn terminal_press(&mut self, id: u64, x: f32, y: f32, extend: bool, ctrl: bool) {
        self.terminals.select(id);
        self.focus = Focus::Terminal;
        let Some((row, boundary, cell)) = self.cell_at(id, x, y) else { return };
        let Some(terminal) = self.terminals.handle(id) else { return };
        if ctrl {
            if let Some(url) = terminal.url_at(row, cell) {
                if let Err(error) = crate::infrastructure::update::open_page(&url) {
                    self.tell(crate::domain::notification_center::Severity::Error, error.to_string());
                }
                return;
            }
        }
        terminal.press_selection(row, boundary, cell, extend);
        self.drag = Some(Drag::Terminal(id));
    }

    /// Right click copies a selection, or pastes when there is none.
    pub(super) fn terminal_secondary(&mut self, id: u64) {
        self.terminals.select(id);
        self.focus = Focus::Terminal;
        match self.take_terminal_selection() {
            Some(text) => self.copied = Some(text),
            None => self.requests.push(Request::Paste),
        }
    }

    pub(super) fn terminal_drag(&mut self, id: u64, x: f32, y: f32) {
        let Some((row, boundary, _)) = self.cell_at(id, x, y) else { return };
        if let Some(terminal) = self.terminals.handle(id) {
            terminal.extend_selection(row, boundary);
        }
    }

    /// Rows to scroll while a selection drag rests above or below the screen.
    fn drag_past(&self) -> Option<(u64, i32)> {
        let Some(Drag::Terminal(id)) = self.drag else { return None };
        let area = self.grid(id)?;
        let y = self.pointer.1;
        let past = if y < area.y {
            area.y - y
        } else if y > area.y + area.h {
            -(y - area.y - area.h)
        } else {
            return None;
        };
        let rows = ((past.abs() / self.terminals.cell.1).ceil() as i32).clamp(1, 8);
        Some((id, if past < 0.0 { -rows } else { rows }))
    }

    /// Underlines the link under the pointer while Ctrl is held; true if that
    /// changes what is shown.
    pub(super) fn hover_link(&mut self, held: bool) -> bool {
        let over = match self.hits.at(self.pointer.0, self.pointer.1) {
            Some(Hit::TerminalGrid(id)) if !self.covered() => Some(id),
            _ => None,
        };
        let mut changed = false;
        for (id, _) in self.terminals.grids.clone() {
            let cell = (held && over == Some(id))
                .then(|| self.cell_at(id, self.pointer.0, self.pointer.1))
                .flatten()
                .map(|(row, _, cell)| (row, cell));
            if let Some(terminal) = self.terminals.handle(id) {
                changed |= terminal.set_link_hover(cell);
            }
        }
        changed
    }

    pub(super) fn terminal_wheel(&mut self, id: u64, x: f32, y: f32, down: f32) -> bool {
        let Some((row, _, cell)) = self.cell_at(id, x, y) else { return false };
        let Some(terminal) = self.terminals.handle(id) else { return false };
        let mods = self.terminals.last_raw.map_or_else(Modifiers::default, |raw| {
            if raw.down { raw.mods } else { Modifiers::default() }
        });
        terminal.set_mouse_position(row, cell);
        terminal.wheel(-down, held(mods));
        true
    }

    /// Where the pointer is, for programs that follow it.
    pub(super) fn terminal_moved(&mut self, id: u64, x: f32, y: f32) -> bool {
        if let (Some((row, _, cell)), Some(terminal)) = (self.cell_at(id, x, y), self.terminals.handle(id)) {
            terminal.set_mouse_position(row, cell);
        }
        let held = self.ctrl_held
            || self.terminals.last_raw.is_some_and(|raw| raw.down && (raw.mods.ctrl || raw.mods.meta));
        self.hover_link(held)
    }

    fn blinking(&self) -> bool {
        self.typing_in_terminal() && !self.terminals.away && !self.terminals.grids.is_empty()
    }

    /// Whether the caret is in the lit half of its blink.
    pub(super) fn caret_lit(&self) -> bool {
        !self.blinking() || (self.terminals.blink_from.elapsed().as_millis() / BLINK.as_millis()) % 2 == 0
    }

    /// When the terminals next need to run without input.
    pub(super) fn terminal_due(&self) -> Option<Duration> {
        if self.drag_past().is_some() {
            return Some(SCROLL_EVERY);
        }
        self.blinking().then(|| {
            let into = self.terminals.blink_from.elapsed().as_millis() % BLINK.as_millis();
            BLINK - Duration::from_millis(into as u64)
        })
    }

    pub(super) fn terminal_tick(&mut self) -> bool {
        let mut changed = false;
        if let Some((id, rows)) = self.drag_past() {
            if self.terminals.scrolled.elapsed() >= SCROLL_EVERY {
                self.terminals.scrolled = Instant::now();
                if let Some(terminal) = self.terminals.handle(id) {
                    terminal.scroll(rows);
                }
                let (x, y) = self.pointer;
                self.terminal_drag(id, x, y);
                changed = true;
            }
        }
        changed || self.caret_lit() != self.terminals.blink_on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(virtual_key: u16, character: Option<char>, down: bool, ctrl: bool) -> RawKey {
        RawKey {
            virtual_key,
            scan: 1,
            extended: false,
            down,
            mods: Modifiers { ctrl, ..Default::default() },
            caps_lock: false,
            num_lock: false,
            character,
        }
    }

    #[test]
    fn win32_records_leave_plain_typing_to_text_input() {
        assert_eq!(win32_record(key(65, Some('a'), true, false)), None);
        for sent in [
            key(65, Some('a'), false, false),
            key(65, Some('a'), true, true),
            key(13, None, true, false),
            key(0x11, None, true, true),
        ] {
            let bytes = win32_record(sent).expect("a record");
            assert!(bytes.starts_with(b"\x1b[") && bytes.ends_with(b"_"), "{bytes:?}");
        }
    }
}
