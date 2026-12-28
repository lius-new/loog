//! The named colours and measures components draw with.

use loog_render::Color;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    pub background: Color,
    pub foreground: Color,
    pub card: Color,
    pub muted: Color,
    pub muted_foreground: Color,
    pub primary: Color,
    pub primary_foreground: Color,
    pub destructive: Color,
    pub destructive_foreground: Color,
    pub border: Color,
    pub ring: Color,
    /// Corner radius of controls, in points.
    pub radius: f32,
}

impl Theme {
    pub const fn light() -> Theme {
        Theme {
            background: Color::rgb(0xffffff),
            foreground: Color::rgb(0x09090b),
            card: Color::rgb(0xffffff),
            muted: Color::rgb(0xf4f4f5),
            muted_foreground: Color::rgb(0x62626b),
            primary: Color::rgb(0x18181b),
            primary_foreground: Color::rgb(0xfafafa),
            destructive: Color::rgb(0xc91c1c),
            destructive_foreground: Color::rgb(0xffffff),
            border: Color::rgb(0xe4e4e7),
            ring: Color::rgb(0x71717a),
            radius: 8.0,
        }
    }

    /// Nothing but the colours of the system's high contrast theme.
    pub fn contrast(c: loog_render::Contrast) -> Theme {
        Theme {
            background: c.background,
            foreground: c.foreground,
            card: c.background,
            muted: c.background.mix(c.foreground, 0.16),
            muted_foreground: c.foreground,
            primary: c.highlight,
            primary_foreground: c.highlight_text,
            destructive: c.highlight,
            destructive_foreground: c.highlight_text,
            border: c.foreground,
            ring: c.highlight,
            radius: 4.0,
        }
    }

    pub const fn dark() -> Theme {
        Theme {
            background: Color::rgb(0x09090b),
            foreground: Color::rgb(0xfafafa),
            card: Color::rgb(0x18181b),
            muted: Color::rgb(0x27272a),
            muted_foreground: Color::rgb(0xa1a1aa),
            primary: Color::rgb(0xfafafa),
            primary_foreground: Color::rgb(0x18181b),
            destructive: Color::rgb(0xb91c1c),
            destructive_foreground: Color::rgb(0xffffff),
            border: Color::rgb(0x2e2e33),
            ring: Color::rgb(0xa1a1aa),
            radius: 8.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio.
    fn contrast(a: Color, b: Color) -> f32 {
        let luminance = |c: Color| {
            let [r, g, b, _] = c.to_f32().map(|v| {
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (x, y) = (luminance(a) + 0.05, luminance(b) + 0.05);
        x.max(y) / x.min(y)
    }

    #[test]
    fn text_is_readable_in_both_themes() {
        for t in [Theme::light(), Theme::dark()] {
            for (text, behind) in [
                (t.foreground, t.background),
                (t.foreground, t.card),
                (t.foreground, t.muted),
                (t.muted_foreground, t.background),
                (t.muted_foreground, t.muted),
                (t.primary_foreground, t.primary),
                (t.destructive_foreground, t.destructive),
            ] {
                assert!(contrast(text, behind) >= 4.5, "{text:?} on {behind:?}: {}", contrast(text, behind));
            }
        }
        assert_ne!(Theme::light(), Theme::dark());
    }
}
