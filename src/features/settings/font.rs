//! Pure persisted font preferences and clamping rules.
use serde::{Deserialize, Serialize};

pub const MIN_SIZE: u16 = 8;
pub const MAX_SIZE: u16 = 32;
pub const MIN_WEIGHT: u16 = 100;
pub const MAX_WEIGHT: u16 = 900;
pub const WEIGHT_STEP: u16 = 100;
pub const MIN_LINE_HEIGHT: u16 = 100;
pub const MAX_LINE_HEIGHT: u16 = 250;
pub const LINE_HEIGHT_STEP: u16 = 10;

/// The font names of a stored family, in priority order. Names are trimmed,
/// surrounding quotes are dropped, and repeats (ignoring case) keep their
/// first position.
pub fn parse_stack(family: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for part in family.split(',') {
        let name = part.trim();
        let name = ['"', '\'']
            .iter()
            .find_map(|quote| name.strip_prefix(*quote)?.strip_suffix(*quote))
            .unwrap_or(name)
            .trim();
        if !name.is_empty() && !names.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
            names.push(name.to_owned());
        }
    }
    names
}

/// The stored form of a font stack: names joined by `", "`.
pub fn join_stack(names: &[String]) -> String {
    names.join(", ")
}

/// A code font preference (`"editor_font"` / `"terminal_font"` in
/// `settings.json`).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct FontSettings {
    /// Preferred font stack: family names separated by commas, tried in order
    /// like CSS `font-family`. A single name is a stack of one. The built-in
    /// monospace stack always follows, so a missing font still renders
    /// monospace. Empty inherits: the editor uses the built-in stack alone,
    /// the terminal the editor's stack.
    pub family: String,
    /// Font size in logical pixels.
    pub size: u16,
    /// Font weight: 400 is regular, 700 is bold.
    pub weight: u16,
    /// Line height as a percentage of `size`.
    pub line_height: u16,
}

impl FontSettings {
    pub const EDITOR: Self = Self::new(12, 160);
    pub const TERMINAL: Self = Self::new(12, 160);

    const fn new(size: u16, line_height: u16) -> Self {
        Self {
            family: String::new(),
            size,
            weight: 400,
            line_height,
        }
    }

    /// The same preference with every field in its supported range.
    pub fn clamped(&self) -> Self {
        Self {
            family: join_stack(&parse_stack(&self.family)),
            size: self.size.clamp(MIN_SIZE, MAX_SIZE),
            weight: self.weight.clamp(MIN_WEIGHT, MAX_WEIGHT),
            line_height: self.line_height.clamp(MIN_LINE_HEIGHT, MAX_LINE_HEIGHT),
        }
    }

    /// This preference, with the editor's family when it names none of its own.
    pub fn inheriting(&self, editor: &Self) -> Self {
        let mut font = self.clone();
        if parse_stack(&font.family).is_empty() {
            font.family.clone_from(&editor.family);
        }
        font
    }

    /// Line height in whole pixels, so rows stay on the pixel grid.
    pub fn line_px(&self) -> f32 {
        let font = self.clamped();
        (f32::from(font.size) * f32::from(font.line_height) / 100.0).round()
    }
}

impl Default for FontSettings {
    fn default() -> Self {
        Self::EDITOR
    }
}
