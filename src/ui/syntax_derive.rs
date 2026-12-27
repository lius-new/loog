//! Foregrounds for the highlight classes a theme leaves out, worked out from
//! the colors it does set. A theme names a few roles (keyword, function, type,
//! string, comment, number, property); the finer classes are blends of those
//! roles and the theme's own text colors, so every theme, light or dark,
//! gets a matching result without listing every class.
use super::theme::Palette;
use crate::features::highlighting::HighlightId;
use loog_render::Color;

/// A color built from a palette.
enum Source {
    /// The foreground of another class, as the theme resolves it.
    Class(HighlightId),
    /// `from` moved `part` of the way (0.0 to 1.0) toward `toward`.
    Blend {
        from: &'static Source,
        toward: &'static Source,
        part: f32,
    },
    Text,
    TextMuted,
}

const KEYWORD: Source = Source::Class(HighlightId::KEYWORD);
const FUNCTION: Source = Source::Class(HighlightId::FUNCTION);
const TYPE: Source = Source::Class(HighlightId::TYPE);
const STRING: Source = Source::Class(HighlightId::STRING);
const COMMENT: Source = Source::Class(HighlightId::COMMENT);
const NUMBER: Source = Source::Class(HighlightId::NUMBER);
const PROPERTY: Source = Source::Class(HighlightId::PROPERTY);

const fn blend(from: &'static Source, toward: &'static Source, part: f32) -> Source {
    Source::Blend { from, toward, part }
}

/// How each class without a color of its own is derived. Classes missing here
/// follow their ancestors (`function.method` reads as `function`).
const RULES: &[(HighlightId, Source)] = &[
    // Structure stays quiet so that words carry the color.
    (HighlightId::PUNCTUATION, Source::TextMuted),
    (HighlightId::OPERATOR, blend(&Source::Text, &KEYWORD, 0.35)),
    // Names
    (
        HighlightId::VARIABLE_PARAMETER,
        blend(&Source::Text, &NUMBER, 0.35),
    ),
    // Constants read like the literals they name.
    (HighlightId::CONSTANT, NUMBER),
    (
        HighlightId::FUNCTION_BUILTIN,
        blend(&FUNCTION, &KEYWORD, 0.2),
    ),
    (
        HighlightId::FUNCTION_MACRO,
        blend(&FUNCTION, &KEYWORD, 0.45),
    ),
    // Markup and annotations
    (HighlightId::TAG, KEYWORD),
    (HighlightId::ATTRIBUTE, blend(&PROPERTY, &FUNCTION, 0.4)),
    // Inside literals and comments
    (HighlightId::STRING_ESCAPE, NUMBER),
    (HighlightId::STRING_REGEX, blend(&STRING, &TYPE, 0.5)),
    (
        HighlightId::COMMENT_DOCUMENTATION,
        blend(&COMMENT, &Source::Text, 0.3),
    ),
];

impl Palette {
    /// The derived foreground for `class`, if the rules have one.
    pub(super) fn derived_syntax_color(&self, class: HighlightId) -> Option<Color> {
        let (_, source) = RULES.iter().find(|(known, _)| *known == class)?;
        Some(self.source_color(source))
    }

    fn source_color(&self, source: &Source) -> Color {
        match source {
            Source::Class(class) => self.syntax_color(*class),
            Source::Text => self.text,
            Source::TextMuted => self.text_muted,
            Source::Blend { from, toward, part } => {
                mix(self.source_color(from), self.source_color(toward), *part)
            }
        }
    }
}

fn mix(from: Color, toward: Color, part: f32) -> Color {
    let channel = |shift: u32| {
        let a = ((from.hex() >> shift) & 0xff) as f32;
        let b = ((toward.hex() >> shift) & 0xff) as f32;
        ((a + (b - a) * part).round() as u32).min(255) << shift
    };
    Color::rgb(channel(16) | channel(8) | channel(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::THEMES;

    #[test]
    fn blends_move_between_the_two_colors() {
        assert_eq!(mix(Color::rgb(0x000000), Color::rgb(0xffffff), 0.0), Color::rgb(0x000000));
        assert_eq!(mix(Color::rgb(0x000000), Color::rgb(0xffffff), 1.0), Color::rgb(0xffffff));
        assert_eq!(mix(Color::rgb(0x102030), Color::rgb(0x304050), 0.5), Color::rgb(0x203040));
    }

    #[test]
    fn no_class_is_derived_from_itself() {
        // A rule that read its own class would recurse without end.
        fn reads(source: &Source, class: HighlightId) -> bool {
            match source {
                Source::Class(read) => *read == class,
                Source::Blend { from, toward, .. } => reads(from, class) || reads(toward, class),
                Source::Text | Source::TextMuted => false,
            }
        }
        for (class, source) in RULES {
            assert!(!reads(source, *class), "{}", class.name());
        }
    }

    #[test]
    fn a_class_the_theme_sets_is_not_derived() {
        let mut palette = THEMES[0].palette;
        let derived = palette.syntax_color(HighlightId::OPERATOR);
        assert_ne!(derived, palette.text, "the base theme derives operators");
        static SET: [(HighlightId, crate::features::highlighting::HighlightStyle); 1] = [(
            HighlightId::OPERATOR,
            crate::features::highlighting::HighlightStyle::fg(0x123456),
        )];
        palette.syntax = crate::features::highlighting::StyleTable {
            classes: &SET,
            modifiers: &[],
        };
        assert_eq!(palette.syntax_color(HighlightId::OPERATOR), Color::rgb(0x123456));
    }

    #[test]
    fn derived_colors_follow_the_theme_roles() {
        let mut palette = THEMES[0].palette;
        static RED_STRINGS: [(HighlightId, crate::features::highlighting::HighlightStyle); 2] = [
            (
                HighlightId::STRING,
                crate::features::highlighting::HighlightStyle::fg(0xff0000),
            ),
            (
                HighlightId::TYPE,
                crate::features::highlighting::HighlightStyle::fg(0xff0000),
            ),
        ];
        palette.syntax = crate::features::highlighting::StyleTable {
            classes: &RED_STRINGS,
            modifiers: &[],
        };
        // Regexes blend string and type, which are both red here.
        assert_eq!(
            palette.syntax_color(HighlightId::STRING_REGEX),
            Color::rgb(0xff0000)
        );
    }
}
