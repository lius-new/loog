//! The colours and measures everything is drawn with. Colours come from the
//! theme in use: the built-in one, or one an extension package contributes.

use crate::features::highlighting::{HighlightId, HighlightModifiers, HighlightStyle, StyleTable};
use loog_render::{Color, Contrast};
use std::cell::Cell;
use std::sync::RwLock;

pub(crate) use crate::features::settings::theme_id::ThemeId;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette {
    pub(crate) bg: Color,
    pub(crate) sidebar: Color,
    /// Cards, inputs and popups.
    pub(crate) surface: Color,
    pub(crate) border: Color,
    pub(crate) active_line: Color,
    pub(crate) active_tab: Color,
    pub(crate) selection: Color,
    pub(crate) accent: Color,
    pub(crate) accent_hover: Color,
    /// Text drawn on an accent fill.
    pub(crate) on_accent: Color,
    pub(crate) scrollbar: Color,
    pub(crate) shadow_alpha: u8,
    pub(crate) text_bright: Color,
    pub(crate) text: Color,
    pub(crate) text_soft: Color,
    pub(crate) text_muted: Color,
    pub(crate) text_dim: Color,
    pub(crate) text_faint: Color,
    pub(crate) text_ghost: Color,
    pub(crate) error: Color,
    pub(crate) error_text: Color,
    pub(crate) warning: Color,
    pub(crate) syntax: StyleTable,
    pub(crate) diff: DiffColors,
    pub(crate) conflict: ConflictColors,
    pub(crate) git: GitColors,
    pub(crate) badge: BadgeColors,
    /// Terminal colours, as `0xRRGGBB`.
    pub(crate) ansi: [u32; 16],
    pub(crate) ansi_backgrounds: [Option<u32>; 16],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DiffColors {
    pub(crate) add_bg: Color,
    pub(crate) add_fg: Color,
    pub(crate) add_mark: Color,
    pub(crate) del_bg: Color,
    pub(crate) del_fg: Color,
    pub(crate) del_mark: Color,
    pub(crate) mod_mark: Color,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ConflictColors {
    pub(crate) incoming_bg: Color,
    pub(crate) marker_bg: Color,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GitColors {
    pub(crate) added: Color,
    pub(crate) added_text: Color,
    pub(crate) modified: Color,
    pub(crate) deleted: Color,
    pub(crate) staged: Color,
    pub(crate) ignored: Color,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BadgeColors {
    pub(crate) csharp: Color,
    pub(crate) rust: Color,
    pub(crate) typescript: Color,
    pub(crate) javascript: Color,
    pub(crate) diff: Color,
}

impl Palette {
    /// The class's foreground. A class the theme does not colour itself is
    /// derived from the colours it does set (see `syntax_derive`), and reads as
    /// its ancestor or as normal text when there is no rule for it.
    pub(crate) fn syntax_color(&self, class: HighlightId) -> Color {
        if !self.syntax.sets_fg(class)
            && let Some(derived) = self.derived_syntax_color(class)
        {
            return derived;
        }
        self.syntax.resolve(class, HighlightModifiers::NONE).fg.map_or(self.text, Color::rgb)
    }

    pub(crate) fn thumb(&self) -> Color {
        self.text_dim.with_alpha(70)
    }

    /// The fill behind search matches and the like.
    pub(crate) fn highlight(&self) -> Color {
        self.warning.with_alpha(55)
    }

    /// Laid over the window behind what is modal.
    pub(crate) fn shade(&self) -> Color {
        Color::rgba(0x000000, self.shadow_alpha.saturating_add(40))
    }
}

pub(crate) struct Theme {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) palette: Palette,
}

pub(crate) static THEMES: &[Theme] =
    &[Theme { id: "aura-dark", name: "Aura Dark", palette: AURA_DARK }];

const fn rgb(hex: u32) -> Color {
    Color::rgb(hex)
}

const AURA_DARK: Palette = Palette {
    bg: rgb(0x14161b),
    sidebar: rgb(0x111216),
    surface: rgb(0x1c1f26),
    border: rgb(0x2c313e),
    active_line: rgb(0x1a1d24),
    active_tab: rgb(0x303030),
    selection: rgb(0x273449),
    accent: rgb(0x818cf8),
    accent_hover: rgb(0xa5b4fc),
    on_accent: rgb(0x101223),
    scrollbar: rgb(0x27272a),
    shadow_alpha: 80,

    text_bright: rgb(0xf4f4f5),
    text: rgb(0xe4e4e7),
    text_soft: rgb(0xd4d4d8),
    text_muted: rgb(0xa1a1aa),
    text_dim: rgb(0x7f7f88),
    text_faint: rgb(0x64646f),
    text_ghost: rgb(0x3f3f46),

    error: rgb(0xf43f5e),
    error_text: rgb(0xfda4af),
    warning: rgb(0xfbbf24),

    syntax: StyleTable {
        classes: &[
            (HighlightId::KEYWORD, HighlightStyle::fg(0xf472b6)),
            (HighlightId::FUNCTION, HighlightStyle::fg(0x60a5fa)),
            (HighlightId::TYPE, HighlightStyle::fg(0xfbbf24)),
            (HighlightId::STRING, HighlightStyle::fg(0x4ade80)),
            (HighlightId::COMMENT, HighlightStyle::fg(0x75849c)),
            (HighlightId::CONSTANT, HighlightStyle::fg(0x67e8f9)),
            (HighlightId::NUMBER, HighlightStyle::fg(0xfb923c)),
            (HighlightId::PROPERTY, HighlightStyle::fg(0xa78bfa)),
            (HighlightId::CONSTANT_BUILTIN, HighlightStyle::fg(0xf472b6)),
            (HighlightId::VARIABLE_BUILTIN, HighlightStyle::fg(0xf472b6)),
            (HighlightId::CONSTRUCTOR, HighlightStyle::fg(0xfbbf24)),
            (HighlightId::MODULE, HighlightStyle::fg(0xfbbf24)),
        ],
        modifiers: &[],
    },
    diff: DiffColors {
        add_bg: rgb(0x142a27),
        add_fg: rgb(0x6ee7b7),
        add_mark: rgb(0x10b981),
        del_bg: rgb(0x2f1b23),
        del_fg: rgb(0xfda4af),
        del_mark: rgb(0xf43f5e),
        mod_mark: rgb(0x60a5fa),
    },
    conflict: ConflictColors { incoming_bg: rgb(0x1d2736), marker_bg: rgb(0x342e1c) },
    git: GitColors {
        added: rgb(0x38bdf8),
        added_text: rgb(0x34d399),
        modified: rgb(0xeab308),
        deleted: rgb(0xf43f5e),
        staged: rgb(0x34d399),
        ignored: rgb(0x63636c),
    },
    badge: BadgeColors {
        csharp: rgb(0xc084fc),
        rust: rgb(0xfb923c),
        typescript: rgb(0x60a5fa),
        javascript: rgb(0xfbbf24),
        diff: rgb(0xc084fc),
    },
    ansi: [
        0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
        0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
    ],
    ansi_backgrounds: [
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(0x262b36),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    ],
};

impl ThemeId {
    pub(crate) fn theme(self) -> &'static Theme {
        match self.index().checked_sub(THEMES.len()) {
            None => &THEMES[self.index()],
            Some(at) => CONTRIBUTED
                .read()
                .unwrap()
                .get(at)
                .copied()
                .flatten()
                .unwrap_or(&THEMES[0]),
        }
    }
}

/// Package themes, in the places [`ThemeId`] gave their ids.
static CONTRIBUTED: RwLock<Vec<Option<&'static Theme>>> = RwLock::new(Vec::new());

/// Makes exactly these package themes available.
pub(crate) fn set_package_themes(themes: Vec<(String, String, Palette)>) {
    let ids: Vec<&str> = themes.iter().map(|(id, ..)| id.as_str()).collect();
    let places = ThemeId::set_contributed(&ids);
    let mut slots = CONTRIBUTED.write().unwrap();
    let previous = slots.clone();
    for slot in slots.iter_mut() {
        *slot = None;
    }
    for ((id, name, palette), place) in themes.into_iter().zip(places) {
        let at = place - THEMES.len();
        if slots.len() <= at {
            slots.resize(at + 1, None);
        }
        // Themes live for the run, so one that did not change is kept.
        if let Some(old) = previous.get(at).copied().flatten()
            && same_theme(old, &id, &name, &palette)
        {
            slots[at] = Some(old);
            continue;
        }
        slots[at] = Some(Box::leak(Box::new(Theme {
            id: Box::leak(id.into_boxed_str()),
            name: Box::leak(name.into_boxed_str()),
            palette,
        })));
    }
}

fn same_theme(old: &Theme, id: &str, name: &str, palette: &Palette) -> bool {
    old.id == id
        && old.name == name
        && old.palette.syntax.classes == palette.syntax.classes
        && super::theme_package::to_source("", &old.palette)
            == super::theme_package::to_source("", palette)
}

/// Offers one remembered package theme before its package has loaded.
pub(crate) fn offer_remembered(id: &str, name: &str, palette: Palette) {
    set_package_themes(vec![(id.to_owned(), name.to_owned(), palette)]);
}

/// The text that brings a package theme back on the next start.
pub(crate) fn remembered_text(id: ThemeId) -> Option<String> {
    if id.index() < THEMES.len() || !id.is_available() {
        return None;
    }
    let theme = id.theme();
    Some(format!("{}\n{}", theme.id, super::theme_package::to_source(theme.name, &theme.palette)))
}

thread_local! {
    static CURRENT: Cell<usize> = const { Cell::new(0) };
}

/// The colours of the theme in use, unless the system asks for high contrast.
pub(crate) fn c() -> &'static Palette {
    CONTRAST.get().map_or_else(|| &ThemeId::from_index(CURRENT.get()).theme().palette, |(_, palette)| palette)
}

thread_local! {
    static CONTRAST: Cell<Option<(Contrast, &'static Palette)>> = const { Cell::new(None) };
}

/// Draws with nothing but the colours of the system's high contrast theme,
/// whichever theme is chosen; with none, with the chosen one again.
pub(crate) fn set_contrast(contrast: Option<Contrast>) {
    let next = contrast.map(|contrast| match CONTRAST.get() {
        Some((known, palette)) if known == contrast => (known, palette),
        // The system's theme changes a handful of times in a run.
        _ => (contrast, &*Box::leak(Box::new(high_contrast(contrast)))),
    });
    CONTRAST.set(next);
}

fn high_contrast(system: Contrast) -> Palette {
    let Contrast { background, foreground, highlight, highlight_text, disabled, link } = system;
    let marked = background.mix(highlight, 0.45);
    Palette {
        bg: background,
        sidebar: background,
        surface: background,
        border: foreground,
        active_line: background,
        active_tab: marked,
        selection: marked,
        accent: highlight,
        accent_hover: highlight,
        on_accent: highlight_text,
        scrollbar: foreground,
        shadow_alpha: 0,
        text_bright: foreground,
        text: foreground,
        text_soft: foreground,
        text_muted: foreground,
        text_dim: foreground,
        text_faint: foreground,
        text_ghost: disabled,
        error: foreground,
        error_text: foreground,
        warning: link,
        syntax: StyleTable { classes: &[], modifiers: &[] },
        diff: DiffColors {
            add_bg: background,
            add_fg: foreground,
            add_mark: highlight,
            del_bg: background,
            del_fg: link,
            del_mark: link,
            mod_mark: highlight,
        },
        conflict: ConflictColors { incoming_bg: background, marker_bg: marked },
        git: GitColors {
            added: foreground,
            added_text: foreground,
            modified: foreground,
            deleted: link,
            staged: foreground,
            ignored: disabled,
        },
        badge: BadgeColors { csharp: foreground, rust: foreground, typescript: foreground, javascript: foreground, diff: foreground },
        ansi: AURA_DARK.ansi,
        ansi_backgrounds: [None; 16],
    }
}

/// Draw with `id` from now on.
pub(crate) fn set(id: ThemeId) {
    CURRENT.set(id.index());
}

/// The colour of a highlight class; plain text for none.
pub(crate) fn syntax(class: Option<HighlightId>) -> Color {
    class.map_or(c().text, |class| c().syntax_color(class))
}

pub(crate) const TITLE_H: f32 = 32.0;
pub(crate) const TABS_H: f32 = 28.0;
pub(crate) const STATUS_H: f32 = 24.0;
pub(crate) const ROW_H: f32 = 20.0;
pub(crate) const SIDEBAR_W: f32 = 288.0;
pub(crate) const SIDEBAR_MIN: f32 = 160.0;
pub(crate) const SIDEBAR_MAX: f32 = 400.0;
/// The size of everything that is not code.
pub(crate) const UI_SIZE: f32 = 12.0;

#[cfg(test)]
mod contrast_tests {
    use super::*;

    /// WCAG contrast ratio.
    fn ratio(a: Color, b: Color) -> f32 {
        let light = |color: Color| {
            let channel = |shift: u32| {
                let v = ((color.hex() >> shift) & 0xff) as f32 / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let (a, b) = (light(a) + 0.05, light(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn the_words_of_the_built_in_theme_stand_out() {
        let p = &AURA_DARK;
        for behind in [p.bg, p.sidebar, p.surface] {
            for text in [p.text_bright, p.text, p.text_soft, p.text_muted] {
                assert!(ratio(text, behind) >= 4.5, "{text:?} on {behind:?}: {}", ratio(text, behind));
            }
            assert!(ratio(p.text_dim, behind) >= 3.0);
        }
    }

    #[test]
    fn high_contrast_uses_the_colours_of_the_system() {
        let system = Contrast {
            background: Color::rgb(0x000000),
            foreground: Color::rgb(0xffffff),
            highlight: Color::rgb(0x1aebff),
            highlight_text: Color::rgb(0x000000),
            disabled: Color::rgb(0x3ff23f),
            link: Color::rgb(0xffff00),
        };
        set_contrast(Some(system));
        assert!(c().text_dim == system.foreground && c().bg == system.background);
        set_contrast(None);
        assert!(c().bg == AURA_DARK.bg);
    }
}
