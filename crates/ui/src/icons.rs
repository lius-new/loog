//! The icons the components draw with: Lucide, the set shadcn/ui uses, as SVG
//! files in `ui/icons` (ISC licence, kept beside them). An application's own
//! icons need no list: [`loog_render::Svg::parse`] one and draw it with
//! [`Canvas::svg`].

use loog_render::{Canvas, Color, Path, Rect, Svg};
use std::sync::OnceLock;

macro_rules! icons {
    ($($name:ident => $file:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Debug)]
        pub enum Icon {
            $($name,)*
        }

        impl Icon {
            pub const ALL: &'static [Icon] = &[$(Icon::$name,)*];

            /// The name Lucide gives it.
            pub fn name(self) -> &'static str {
                match self {
                    $(Icon::$name => $file,)*
                }
            }

            fn source(self) -> &'static str {
                match self {
                    $(Icon::$name => include_str!(concat!("../icons/", $file, ".svg")),)*
                }
            }
        }
    };
}

icons! {
    Check => "check",
    Minus => "minus",
    Plus => "plus",
    Close => "x",
    ChevronDown => "chevron-down",
    ChevronUp => "chevron-up",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    ChevronsUpDown => "chevrons-up-down",
    Search => "search",
    Calendar => "calendar",
    Dots => "ellipsis",
    Circle => "circle",
    Bold => "bold",
    Italic => "italic",
    Underline => "underline",
    Info => "info",
    Alert => "triangle-alert",
    Send => "send",
    Copy => "copy",
    File => "file",
    Image => "image",
    User => "user",
    Folder => "folder",
    Panel => "panel-left",
    Grip => "grip-vertical",
    ArrowUp => "arrow-up",
    ArrowDown => "arrow-down",
    ThumbUp => "thumbs-up",
    ThumbDown => "thumbs-down",
    Retry => "refresh-cw",
    Pencil => "pencil",
    Paperclip => "paperclip",
    Terminal => "terminal",
    Sparkle => "sparkles",
    Wrench => "wrench",
    Bot => "bot",
    External => "external-link",
    Dot => "circle-dot",
    CheckCircle => "circle-check",
    Restore => "undo-2",
    Globe => "globe",
}

/// The parsed file, read the first time it is wanted.
pub fn svg(icon: Icon) -> &'static Svg {
    static PARSED: [OnceLock<Svg>; Icon::ALL.len()] = [const { OnceLock::new() }; Icon::ALL.len()];
    PARSED[icon as usize].get_or_init(|| Svg::parse(icon.source()).expect("an icon that ships with the library"))
}

/// Its outlines on the 24 by 24 grid.
pub fn path(icon: Icon) -> Path {
    svg(icon).outline()
}

/// Draws an icon `size` points wide centred on `(x, y)`.
pub fn draw(c: &mut Canvas<'_>, icon: Icon, x: f32, y: f32, size: f32, color: Color) {
    c.svg(Rect::new(x - size * 0.5, y - size * 0.5, size, size), svg(icon), color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_a04_icons_stay_inside_their_grid() {
        for icon in [Icon::Check, Icon::Search, Icon::Calendar, Icon::User, Icon::Info, Icon::Image] {
            let p = path(icon);
            assert!(!p.parts.is_empty());
            assert!(p.parts.iter().flatten().all(|&(x, y)| (0.0..=24.0).contains(&x) && (0.0..=24.0).contains(&y)), "{icon:?}");
        }
    }

    #[test]
    fn every_icon_parses_on_the_lucide_grid_and_leaves_a_mark() {
        for &icon in Icon::ALL {
            assert_eq!(svg(icon).size(), (24.0, 24.0), "{icon:?}");
            let inside = |&(x, y): &(f32, f32)| (0.0..=24.0).contains(&x) && (0.0..=24.0).contains(&y);
            assert!(path(icon).parts.iter().flatten().all(inside), "{icon:?}");
            let marked = svg(icon).coverage(16, 16).iter().filter(|&&a| a > 128).count();
            assert!(marked >= 8, "{icon:?} covers {marked} pixels");
        }
    }
}
