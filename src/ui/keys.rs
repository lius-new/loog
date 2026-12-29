//! From the window's key events to the keystrokes key files name.

use crate::features::keys::chord::{KeyInput, Keystroke, Modifiers as Held};
use loog_render::{Key, Modifiers};

/// The keystroke of a key going down. `None` for one that only types: that
/// arrives as text.
pub(crate) fn pressed(key: Key, mods: Modifiers) -> Option<Keystroke> {
    let held = Held { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, meta: mods.meta };
    let character;
    let function;
    let input = match key {
        Key::Char(c) => {
            if !(mods.ctrl || mods.alt || mods.meta) {
                return None;
            }
            character = c.to_ascii_lowercase().to_string();
            KeyInput::Character(&character)
        }
        Key::Space if !(mods.ctrl || mods.alt || mods.meta) => return None,
        Key::F(number) => {
            function = format!("f{number}");
            KeyInput::Named(&function)
        }
        Key::Up => KeyInput::Named("up"),
        Key::Down => KeyInput::Named("down"),
        Key::Left => KeyInput::Named("left"),
        Key::Right => KeyInput::Named("right"),
        Key::PageUp => KeyInput::Named("pageup"),
        Key::PageDown => KeyInput::Named("pagedown"),
        Key::Home => KeyInput::Named("home"),
        Key::End => KeyInput::Named("end"),
        Key::Space => KeyInput::Named("space"),
        Key::Enter => KeyInput::Named("enter"),
        Key::Escape => KeyInput::Named("escape"),
        Key::Tab => KeyInput::Named("tab"),
        Key::Backspace => KeyInput::Named("backspace"),
        Key::Delete => KeyInput::Named("delete"),
        Key::Insert => KeyInput::Named("insert"),
    };
    Keystroke::from_key(input, held)
}

/// A typed character as a key of its own, where nothing is being typed: a capital
/// is the letter with Shift, as key files write it.
pub(crate) fn command(c: char) -> Option<Keystroke> {
    let text = c.to_string();
    let input = if c == ' ' { KeyInput::Named("space") } else { KeyInput::Character(&text) };
    Keystroke::from_key(input, Held { shift: c.is_uppercase(), ..Held::default() })
}

/// A typed character, for a sequence that waits for one.
pub(crate) fn typed(c: char) -> Option<Keystroke> {
    let text = c.to_string();
    let input = if c == ' ' { KeyInput::Named("space") } else { KeyInput::Character(&text) };
    Keystroke::from_key(input, Held::default())
}
