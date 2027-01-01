//! What the user does, and how other threads get the window's attention.

use std::sync::Arc;

/// Lines ending in `\n` alone, whatever wrote the clipboard.
pub(crate) fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Coordinates are logical (DPI independent) pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    PointerMove { x: f32, y: f32 },
    /// `clicks` is 1 for a single click, 2 for the second of a double click.
    PointerDown { x: f32, y: f32, button: Button, mods: Modifiers, clicks: u8 },
    PointerUp { x: f32, y: f32, button: Button },
    PointerLeave,
    /// Positive `delta` scrolls content down, in wheel notches.
    Wheel { x: f32, y: f32, delta: f32 },
    /// The wheel turned sideways, or with Shift held. Positive scrolls right.
    Sideways { x: f32, y: f32, delta: f32 },
    /// The wheel turned with Ctrl held. Positive asks for a larger size.
    Zoom { x: f32, y: f32, delta: f32 },
    /// A key went down (or repeats). For shortcuts and editing; what the user
    /// types arrives as [`Event::Text`].
    Key { key: Key, mods: Modifiers },
    /// One typed character, from the keyboard or an input method. Never a
    /// control character.
    Text(char),
    /// Some thread called [`Waker::wake`].
    Woken,
    /// The window has the keyboard again.
    Focused,
    Tick,
}

impl Event {
    /// A single click of the primary button.
    pub fn press(x: f32, y: f32) -> Event {
        Event::PointerDown {
            x,
            y,
            button: Button::Primary,
            mods: Modifiers::default(),
            clicks: 1,
        }
    }

    pub fn release(x: f32, y: f32) -> Event {
        Event::PointerUp { x, y, button: Button::Primary }
    }

    /// A key with no modifiers.
    pub fn key(key: Key) -> Event {
        Event::Key { key, mods: Modifiers::default() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Button {
    /// The left one, unless the user swapped them.
    #[default]
    Primary,
    Secondary,
    Middle,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The Windows or Command key.
    pub meta: bool,
}

impl Modifiers {
    /// Shift, ctrl, alt and meta as bits 0 to 3.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn from_bits(bits: u32) -> Self {
        Modifiers {
            shift: bits & 1 != 0,
            ctrl: bits & 2 != 0,
            alt: bits & 4 != 0,
            meta: bits & 8 != 0,
        }
    }

    /// Whether a key press is a command rather than typing.
    pub fn command(&self) -> bool {
        self.ctrl || self.alt || self.meta
    }
}

/// One key going down or up as the system reports it, modifier keys included,
/// for programs that pass keys on, such as a terminal.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RawKey {
    /// The Windows virtual-key number.
    pub virtual_key: u16,
    pub scan: u16,
    /// From the extended part of the keyboard.
    pub extended: bool,
    pub down: bool,
    pub mods: Modifiers,
    pub caps_lock: bool,
    pub num_lock: bool,
    /// The character the key stands for, if it stands for one.
    pub character: Option<char>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Insert,
    /// F1 to F12.
    F(u8),
    /// Upper-case ASCII letter, digit or punctuation.
    Char(char),
}

impl Key {
    /// From a Windows virtual-key number, which the browser host maps to too.
    pub(crate) fn from_virtual(code: u32) -> Option<Key> {
        Some(match code {
            0x08 => Key::Backspace,
            0x09 => Key::Tab,
            0x0D => Key::Enter,
            0x1B => Key::Escape,
            0x20 => Key::Space,
            0x21 => Key::PageUp,
            0x22 => Key::PageDown,
            0x23 => Key::End,
            0x24 => Key::Home,
            0x25 => Key::Left,
            0x26 => Key::Up,
            0x27 => Key::Right,
            0x28 => Key::Down,
            0x2D => Key::Insert,
            0x2E => Key::Delete,
            0x30..=0x39 | 0x41..=0x5a => Key::Char(code as u8 as char),
            0x70..=0x7B => Key::F((code - 0x6F) as u8),
            // Punctuation, as the US layout names these keys.
            0xBA => Key::Char(';'),
            0xBB => Key::Char('='),
            0xBC => Key::Char(','),
            0xBD => Key::Char('-'),
            0xBE => Key::Char('.'),
            0xBF => Key::Char('/'),
            0xC0 => Key::Char('`'),
            0xDB => Key::Char('['),
            0xDC => Key::Char('\\'),
            0xDD => Key::Char(']'),
            0xDE => Key::Char('\''),
            _ => return None,
        })
    }
}

/// Wakes the window from any thread: it receives [`Event::Woken`] on its own
/// thread, soon. Calls made before it gets there are folded into one, so send
/// the data through a channel and drain all of it.
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    /// A waker that calls `wake`: the window's, or a stand-in where there is
    /// no window.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Waker(Arc::new(wake))
    }

    pub fn wake(&self) {
        (self.0)()
    }
}

/// Tells single, double and triple clicks apart.
#[derive(Default)]
pub(crate) struct Clicks {
    last: Option<(Button, f64, f32, f32)>,
    count: u8,
}

impl Clicks {
    /// `time` and `within` are in seconds; a press no later than `within` after
    /// the last one and no farther than `reach` from it continues the run.
    pub(crate) fn press(
        &mut self,
        button: Button,
        time: f64,
        (x, y): (f32, f32),
        within: f64,
        reach: f32,
    ) -> u8 {
        let again = self.last.is_some_and(|(b, t, px, py)| {
            b == button && time - t <= within && (x - px).abs() <= reach && (y - py).abs() <= reach
        });
        self.count = if again { self.count.saturating_add(1) } else { 1 };
        self.last = Some((button, time, x, y));
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_count_only_quick_presses_in_the_same_spot() {
        let mut clicks = Clicks::default();
        let mut press = |button, time, x| clicks.press(button, time, (x, 0.0), 0.5, 4.0);
        assert_eq!(press(Button::Primary, 0.0, 10.0), 1);
        assert_eq!(press(Button::Primary, 0.3, 12.0), 2);
        assert_eq!(press(Button::Primary, 0.6, 12.0), 3);
        assert_eq!(press(Button::Primary, 2.0, 12.0), 1, "too late");
        assert_eq!(press(Button::Primary, 2.1, 40.0), 1, "too far");
        assert_eq!(press(Button::Secondary, 2.2, 40.0), 1, "another button");
    }

    #[test]
    fn line_endings() {
        assert_eq!(unix_lines("a\r\nb\rc\nd"), "a\nb\nc\nd");
    }

    #[test]
    fn virtual_keys_and_modifier_bits() {
        assert_eq!(Key::from_virtual(0x70), Some(Key::F(1)));
        assert_eq!(Key::from_virtual(0x7B), Some(Key::F(12)));
        assert_eq!(Key::from_virtual(0x41), Some(Key::Char('A')));
        assert_eq!(Key::from_virtual(0xE5), None, "taken by an input method");
        let mods = Modifiers::from_bits(0b0101);
        assert!(mods.shift && mods.alt && !mods.ctrl && !mods.meta && mods.command());
    }
}
