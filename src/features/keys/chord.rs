//! Keystrokes: the notation of key files, normalizing key events, labels.
//!
//! A keystroke is written `ctrl+shift+g`: modifiers and the key joined with
//! `+`, lowercase. `mod` is the platform's main modifier (Cmd on macOS, Ctrl
//! elsewhere). A sequence separates keystrokes with spaces: `mod+k mod+s`.

use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Cmd on macOS, the Windows key on Windows, Super on Linux.
    pub meta: bool,
}

impl Modifiers {
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

/// What the keyboard layer reports for the key itself.
#[derive(Clone, Copy)]
pub enum KeyInput<'a> {
    Named(&'a str),
    Character(&'a str),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keystroke {
    pub modifiers: Modifiers,
    /// A lowercase letter, one other character, or a key name (`tab`, `f5`).
    pub key: String,
    /// The character an AltGr chord produced (Ctrl+Alt+Q giving `@`), which a
    /// key written as that bare character also matches.
    pub key_char: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyError(pub String);

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for KeyError {}

fn error<T>(message: String) -> Result<T, KeyError> {
    Err(KeyError(message))
}

/// Key names and how a person reads them.
const NAMES: &[(&str, &str)] = &[
    ("escape", "Esc"),
    ("enter", "Enter"),
    ("tab", "Tab"),
    ("space", "Space"),
    ("backspace", "Backspace"),
    ("delete", "Delete"),
    ("insert", "Insert"),
    ("left", "Left"),
    ("right", "Right"),
    ("up", "Up"),
    ("down", "Down"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "PageUp"),
    ("pagedown", "PageDown"),
    ("menu", "Menu"),
    ("plus", "+"),
];

fn is_function_key(name: &str) -> bool {
    name.strip_prefix('f')
        .and_then(|digits| digits.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number))
}

fn is_name(name: &str) -> bool {
    NAMES.iter().any(|(known, _)| *known == name) || is_function_key(name)
}

/// A letter that has an upper and a lower case.
fn is_cased(character: char) -> bool {
    character.is_alphabetic() && character.is_uppercase() != character.is_lowercase()
}

impl Keystroke {
    /// A keystroke from what the keyboard layer reports. A character that
    /// Shift changed arrives as that character, so Shift is dropped for it
    /// (`!`, not `shift+1`); letters keep it.
    pub fn from_key(input: KeyInput<'_>, mut modifiers: Modifiers) -> Option<Self> {
        let mut key_char = None;
        let key = match input {
            KeyInput::Named(name) => {
                let name = name.to_ascii_lowercase();
                if !is_name(&name) || name == "plus" {
                    return None;
                }
                name
            }
            KeyInput::Character(text) => {
                let mut characters = text.chars();
                let character = characters.next()?;
                if characters.next().is_some() {
                    return None;
                }
                if character == ' ' {
                    "space".to_owned()
                } else if is_cased(character) {
                    character.to_lowercase().collect()
                } else {
                    modifiers.shift = false;
                    if modifiers.ctrl && modifiers.alt && !character.is_ascii_alphanumeric() {
                        key_char = Some(character.to_string());
                    }
                    character.to_string()
                }
            }
        };
        Some(Self {
            modifiers,
            key,
            key_char,
        })
    }

    /// Parse one keystroke in file notation, for the current platform.
    pub fn parse(source: &str) -> Result<Self, KeyError> {
        Self::parse_for(source, cfg!(target_os = "macos"))
    }

    /// Parse one keystroke, saying whether `mod` means Cmd (macOS) or Ctrl.
    pub fn parse_for(source: &str, mac: bool) -> Result<Self, KeyError> {
        let text = source.trim().to_lowercase();
        if text.is_empty() {
            return error("a keystroke is empty".to_owned());
        }
        let parts: Vec<&str> = text.split('+').collect();
        let (key_part, modifier_parts) = parts.split_last().expect("split gives a part");
        if key_part.is_empty() {
            return error(format!(
                "`{source}` ends without a key; write the plus key as `plus`"
            ));
        }
        let mut modifiers = Modifiers::default();
        for part in modifier_parts {
            match *part {
                "ctrl" => modifiers.ctrl = true,
                "alt" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                "meta" => modifiers.meta = true,
                "mod" => {
                    if mac {
                        modifiers.meta = true;
                    } else {
                        modifiers.ctrl = true;
                    }
                }
                "" => {
                    return error(format!(
                        "`{source}` has an empty part; write the plus key as `plus`"
                    ));
                }
                other => {
                    return error(format!(
                        "unknown modifier `{other}` in `{source}` (use ctrl, alt, shift, meta or mod)"
                    ));
                }
            }
        }
        let mut characters = key_part.chars();
        let first = characters.next().expect("key part is not empty");
        let key = if characters.next().is_none() {
            if first == ' ' {
                "space".to_owned()
            } else {
                if modifiers.shift && !is_cased(first) {
                    return error(format!(
                        "`{source}`: Shift only belongs in a key's name for letters and named keys; \
                         write the character the key produces instead, for example `(` for Shift+9"
                    ));
                }
                first.to_string()
            }
        } else if key_part == &"plus" {
            if modifiers.shift {
                return error(format!(
                    "`{source}`: write the character the key produces; Shift is not part of `plus`"
                ));
            }
            "+".to_owned()
        } else if is_name(key_part) {
            (*key_part).to_owned()
        } else {
            return error(format!("unknown key `{key_part}` in `{source}`"));
        };
        Ok(Self {
            modifiers,
            key,
            key_char: None,
        })
    }

    /// Parse keystrokes separated by spaces.
    pub fn parse_sequence(source: &str) -> Result<Vec<Self>, KeyError> {
        let sequence = source
            .split_whitespace()
            .map(Self::parse)
            .collect::<Result<Vec<_>, _>>()?;
        if sequence.is_empty() {
            return error("a binding needs at least one keystroke".to_owned());
        }
        Ok(sequence)
    }

    /// Whether this typed keystroke satisfies `target`, a keystroke from a key file.
    pub fn matches(&self, target: &Keystroke) -> bool {
        if self.modifiers == target.modifiers && self.key == target.key {
            return true;
        }
        self.key_char
            .as_ref()
            .is_some_and(|character| target.modifiers.is_empty() && &target.key == character)
    }

    /// Whether typing this keystroke would insert text if nothing claimed it.
    pub fn is_printable(&self) -> bool {
        let modifiers = self.modifiers;
        !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.meta
            && (self.key == "space" || self.key.chars().count() == 1)
    }

    /// The text this keystroke types, for replaying an abandoned sequence.
    pub fn text(&self) -> Option<String> {
        if !self.is_printable() {
            return None;
        }
        Some(match self.key.as_str() {
            "space" => " ".to_owned(),
            key if self.modifiers.shift => key.to_uppercase(),
            key => key.to_owned(),
        })
    }

    /// The notation written to key files: the main modifier is `mod`.
    pub fn notation(&self) -> String {
        self.write(Some(cfg!(target_os = "macos")))
    }

    fn write(&self, mac: Option<bool>) -> String {
        let mut parts: Vec<&str> = Vec::new();
        let (mut ctrl, mut meta) = (self.modifiers.ctrl, self.modifiers.meta);
        let mut main = false;
        match mac {
            Some(true) if meta => {
                meta = false;
                main = true;
            }
            Some(false) if ctrl => {
                ctrl = false;
                main = true;
            }
            _ => {}
        }
        if main {
            parts.push("mod");
        }
        if ctrl {
            parts.push("ctrl");
        }
        if self.modifiers.alt {
            parts.push("alt");
        }
        if self.modifiers.shift {
            parts.push("shift");
        }
        if meta {
            parts.push("meta");
        }
        let key = match self.key.as_str() {
            "+" => "plus",
            other => other,
        };
        parts.push(key);
        parts.join("+")
    }

    /// The notation with no `mod`, as the keystroke actually is.
    pub fn exact_notation(&self) -> String {
        self.write(None)
    }

    /// What a person reads: `Ctrl+Shift+G`, or `⌘⇧G` on macOS.
    pub fn label(&self) -> String {
        let key = key_label(&self.key);
        if cfg!(target_os = "macos") {
            let mut label = String::new();
            for (on, glyph) in [
                (self.modifiers.ctrl, '⌃'),
                (self.modifiers.alt, '⌥'),
                (self.modifiers.shift, '⇧'),
                (self.modifiers.meta, '⌘'),
            ] {
                if on {
                    label.push(glyph);
                }
            }
            label.push_str(&key);
            return label;
        }
        let mut parts = Vec::new();
        if self.modifiers.ctrl {
            parts.push("Ctrl".to_owned());
        }
        if self.modifiers.alt {
            parts.push("Alt".to_owned());
        }
        if self.modifiers.shift {
            parts.push("Shift".to_owned());
        }
        if self.modifiers.meta {
            parts.push(if cfg!(windows) { "Win" } else { "Super" }.to_owned());
        }
        parts.push(key);
        parts.join("+")
    }

    /// Notation of a whole sequence, for key files.
    pub fn sequence_notation(sequence: &[Keystroke]) -> String {
        sequence
            .iter()
            .map(Keystroke::notation)
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The label of a whole sequence: `Ctrl+K Ctrl+S`.
    pub fn sequence_label(sequence: &[Keystroke]) -> String {
        sequence
            .iter()
            .map(Keystroke::label)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl fmt::Display for Keystroke {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.exact_notation())
    }
}

fn key_label(key: &str) -> String {
    if key == "+" {
        return "+".to_owned();
    }
    if let Some((_, label)) = NAMES.iter().find(|(name, _)| *name == key) {
        return (*label).to_owned();
    }
    if is_function_key(key) {
        return key.to_uppercase();
    }
    key.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Keystroke {
        Keystroke::parse_for(source, false).unwrap()
    }

    fn mods(ctrl: bool, alt: bool, shift: bool, meta: bool) -> Modifiers {
        Modifiers {
            ctrl,
            alt,
            shift,
            meta,
        }
    }

    #[test]
    fn modifiers_and_key_are_joined_with_plus() {
        let stroke = parse("Ctrl+Shift+G");
        assert_eq!(stroke.modifiers, mods(true, false, true, false));
        assert_eq!(stroke.key, "g");
        assert_eq!(parse("f5").key, "f5");
        assert_eq!(parse("ctrl+-").key, "-");
        assert_eq!(parse("alt+shift+h"), parse("shift+alt+h"));
    }

    #[test]
    fn mod_is_the_platform_main_modifier() {
        assert_eq!(
            Keystroke::parse_for("mod+s", false).unwrap().modifiers,
            mods(true, false, false, false)
        );
        assert_eq!(
            Keystroke::parse_for("mod+s", true).unwrap().modifiers,
            mods(false, false, false, true)
        );
    }

    #[test]
    fn the_plus_key_is_written_plus() {
        let stroke = parse("ctrl+plus");
        assert_eq!(stroke.key, "+");
        assert_eq!(stroke.exact_notation(), "ctrl+plus");
        assert!(Keystroke::parse_for("ctrl++", false).is_err());
        assert!(Keystroke::parse_for("+", false).is_err());
    }

    #[test]
    fn shift_belongs_to_letters_and_named_keys_only() {
        assert!(Keystroke::parse_for("shift+tab", false).is_ok());
        assert!(Keystroke::parse_for("shift+g", false).is_ok());
        let message = Keystroke::parse_for("shift+9", false).unwrap_err().0;
        assert!(message.contains("`(`"), "{message}");
        assert!(Keystroke::parse_for("ctrl+shift+[", false).is_err());
        assert!(Keystroke::parse_for("ctrl+{", false).is_ok());
    }

    #[test]
    fn bad_notation_is_reported() {
        assert!(Keystroke::parse_for("hyper+q", false).is_err());
        assert!(Keystroke::parse_for("ctrl+nokey", false).is_err());
        assert!(Keystroke::parse_for("", false).is_err());
        assert!(Keystroke::parse_for("ctrl+f25", false).is_err());
        assert!(Keystroke::parse_sequence("   ").is_err());
    }

    #[test]
    fn notation_round_trips_with_mod() {
        for source in ["mod+k mod+s", "ctrl+alt+up", "shift+tab", "mod+plus", "f12"] {
            let sequence = Keystroke::parse_sequence(source).unwrap();
            let written = Keystroke::sequence_notation(&sequence);
            assert_eq!(Keystroke::parse_sequence(&written).unwrap(), sequence);
        }
        if !cfg!(target_os = "macos") {
            assert_eq!(parse("ctrl+s").notation(), "mod+s");
            assert_eq!(parse("ctrl+alt+s").notation(), "mod+alt+s");
            assert_eq!(parse("meta+s").notation(), "meta+s");
        }
    }

    #[test]
    fn events_become_keystrokes() {
        let typed = Keystroke::from_key(
            KeyInput::Character("G"),
            mods(true, false, true, false),
        )
        .unwrap();
        assert_eq!(typed, parse("ctrl+shift+g"));
        let typed =
            Keystroke::from_key(KeyInput::Character("("), mods(false, false, true, false)).unwrap();
        assert_eq!(typed, Keystroke::parse_for("(", false).unwrap());
        let typed =
            Keystroke::from_key(KeyInput::Named("Tab"), mods(true, false, true, false)).unwrap();
        assert_eq!(typed, parse("ctrl+shift+tab"));
        assert_eq!(
            Keystroke::from_key(KeyInput::Character(" "), Modifiers::default()).unwrap(),
            parse("space")
        );
        assert!(Keystroke::from_key(KeyInput::Named("Shift"), Modifiers::default()).is_none());
        assert!(Keystroke::from_key(KeyInput::Character("ab"), Modifiers::default()).is_none());
    }

    #[test]
    fn altgr_characters_match_the_bare_key() {
        let typed =
            Keystroke::from_key(KeyInput::Character("@"), mods(true, true, false, false)).unwrap();
        assert!(typed.matches(&parse("@")));
        assert!(typed.matches(&parse("ctrl+alt+@")));
        assert!(!typed.matches(&parse("ctrl+@")));
        let plain = Keystroke::from_key(KeyInput::Character("@"), Modifiers::default()).unwrap();
        assert!(plain.matches(&parse("@")));
    }

    #[test]
    fn printable_keystrokes_have_text() {
        assert_eq!(parse("a").text().as_deref(), Some("a"));
        assert_eq!(parse("shift+a").text().as_deref(), Some("A"));
        assert_eq!(parse("space").text().as_deref(), Some(" "));
        assert_eq!(parse("ctrl+a").text(), None);
        assert_eq!(parse("enter").text(), None);
        assert!(parse("(").is_printable());
    }

    #[test]
    fn labels_read_naturally() {
        if cfg!(windows) {
            assert_eq!(parse("ctrl+shift+g").label(), "Ctrl+Shift+G");
            assert_eq!(parse("alt+left").label(), "Alt+Left");
            assert_eq!(parse("ctrl+plus").label(), "Ctrl++");
            assert_eq!(parse("f5").label(), "F5");
        }
        let sequence = Keystroke::parse_sequence("ctrl+k ctrl+s").unwrap();
        assert_eq!(
            Keystroke::sequence_label(&sequence).split(' ').count(),
            2
        );
    }
}
