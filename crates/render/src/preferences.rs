//! What the person has asked of every program on their system.

use crate::style::Color;

/// The colours of a high contrast theme.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Contrast {
    pub background: Color,
    pub foreground: Color,
    pub highlight: Color,
    pub highlight_text: Color,
    pub disabled: Color,
    pub link: Color,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Preferences {
    /// Applications should be dark.
    pub dark: bool,
    /// `Some` while a high contrast theme is on; draw with these alone.
    pub contrast: Option<Contrast>,
    /// Nothing should move for show.
    pub reduced_motion: bool,
    /// On battery or saving energy: draw less often.
    pub power_saving: bool,
}
