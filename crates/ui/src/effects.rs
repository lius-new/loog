//! shadcn/ui's two utilities. `shimmer` sweeps a band of light across a line of
//! text while something is under way; `scroll-fade` lets what scrolls dissolve
//! at the sides there is more behind.

use loog_render::canvas::LINE;
use loog_render::{Canvas, Color, Paint, Rect};

use crate::core::{Id, Ui};
use crate::kit;
use crate::motion::channel;

// ---- shimmer ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shimmer {
    /// The highlight; `None` derives it from the colour of the text.
    pub color: Option<Color>,
    /// How long one sweep takes.
    pub seconds: f32,
    /// How far the band reaches to either side of its middle, in points;
    /// `None` is three characters and 40.
    pub spread: Option<f32>,
    /// Tilt of the band, in degrees.
    pub angle: f32,
    /// Against the reading direction.
    pub reverse: bool,
    /// One sweep, not one after another.
    pub once: bool,
}

impl Default for Shimmer {
    fn default() -> Self {
        Shimmer { color: None, seconds: 2.0, spread: None, angle: 20.0, reverse: false, once: false }
    }
}

/// A line of text in `color` with the shimmer across it, in the line box whose
/// top left corner is at (x, y). Returns its width. With motion to be reduced,
/// or in high contrast, it is plain text.
///
/// `id` only matters to a shimmer that plays once: the sweep starts when the id
/// is first drawn.
#[allow(clippy::too_many_arguments)]
pub fn shimmer(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    x: f32,
    y: f32,
    size: f32,
    color: Color,
    text: &str,
    how: Shimmer,
) -> f32 {
    let width = c.text_width(size, text);
    let height = size * LINE;
    let seconds = how.seconds.max(0.1);
    let through = match () {
        _ if ui.reduced_motion || ui.high_contrast => 1.0,
        _ if how.once => ui.once(id, channel::SWEEP, seconds),
        _ => (ui.time / f64::from(seconds)).fract() as f32,
    };
    let playing = !ui.reduced_motion && !ui.high_contrast && (!how.once || through < 1.0);
    if !playing {
        c.text(x, y, size, color, text);
        return width;
    }
    let spread = how.spread.unwrap_or_else(|| 3.0 * c.text_width(size, "0") + 40.0).max(1.0);
    let along = if how.reverse != ui.rtl { 1.0 - through } else { through };
    // From wholly before the text to wholly past it.
    let middle = x - spread + (width + 2.0 * spread) * along;
    let dark = {
        let [r, g, b, _] = ui.theme.background.to_f32();
        r + g + b < 1.5
    };
    let highlight = how.color.unwrap_or_else(|| if dark { lifted(color) } else { color.fade(0.2) });
    let half = halfway(highlight, color);
    let stops = [(0.0, color), (0.25, half), (0.5, highlight), (0.75, half), (1.0, color)];
    // A gradient across a box of no height reaches `spread` either way along its
    // slant when the box is this wide, and keeps its end colours beyond.
    let reach = spread / how.angle.to_radians().cos().abs().max(0.05);
    let band = Rect::new(middle - reach, y + height * 0.5, reach * 2.0, 0.0);
    c.text_paint_in(x, y, size, band, &Paint::Linear { angle: how.angle, stops: &stops, shift: 0.0 }, text);
    // What has scrolled away needs no frames.
    if c.visible(Rect::new(x, y, width, height)) {
        c.animate();
    }
    width
}

/// [`kit::label`] with a shimmer.
#[allow(clippy::too_many_arguments)]
pub fn label(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, size: f32, color: Color, text: &str, how: Shimmer) {
    let width = c.text_width(size, text);
    // Too long to fit: cut short, and still.
    if width > r.w + 0.5 {
        return kit::label(c, ui, r, size, color, text);
    }
    let x = if ui.rtl { r.x + r.w - width } else { r.x };
    shimmer(c, ui, id, x, r.y + (r.h - size * LINE) * 0.5, size, color, text, how);
}

/// Half of each, mixed with their opacity, as CSS `color-mix` does.
fn halfway(a: Color, b: Color) -> Color {
    let (p, q) = (a.premultiplied(), b.premultiplied());
    let alpha = (p[3] + q[3]) * 0.5;
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    let part = |i: usize| byte((p[i] + q[i]) * 0.5 / alpha.max(1e-4));
    Color(part(0) | part(1) << 8 | part(2) << 16 | byte(alpha) << 24)
}

/// The highlight on a dark background: CSS
/// `oklch(from color max(0.8, l + 0.4) c h / calc(alpha + 0.4))`.
fn lifted(color: Color) -> Color {
    let [r, g, b, alpha] = color.to_f32();
    let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (linear(r), linear(g), linear(b));
    // Björn Ottosson's Oklab: https://bottosson.github.io/posts/oklab/
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.283_718_85 * g + 0.629_978_7 * b).cbrt();
    let light = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
    let green_red = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let blue_yellow = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    let light = (light + 0.4).max(0.8).min(1.0);
    let l = (light + 0.396_337_78 * green_red + 0.215_803_76 * blue_yellow).powi(3);
    let m = (light - 0.105_561_346 * green_red - 0.063_854_17 * blue_yellow).powi(3);
    let s = (light - 0.089_484_18 * green_red - 1.291_485_5 * blue_yellow).powi(3);
    let byte = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0).round() as u32
    };
    let red = byte(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s);
    let green = byte(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s);
    let blue = byte(-0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s);
    let alpha = ((alpha + 0.4).min(1.0) * 255.0).round() as u32;
    Color(red | green << 8 | blue << 16 | alpha << 24)
}

// ---- scroll-fade -----------------------------------------------------------------------

/// How far in a side fades.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Depth {
    Sharp,
    /// 12% of the view, at most 40 points.
    Auto,
    Points(f32),
    /// A share of the view, 0 to 1.
    Share(f32),
}

/// Which ends of a scrolling view fade, and how far. The start is the top, or
/// the side reading begins at; the end is the other one. An end fades only
/// while there is more beyond it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ScrollFade {
    pub start: Depth,
    pub end: Depth,
    /// The distance scrolled over which a fade comes and goes.
    pub reveal: f32,
}

impl Default for ScrollFade {
    fn default() -> Self {
        ScrollFade::BOTH
    }
}

impl ScrollFade {
    pub const NONE: ScrollFade = ScrollFade { start: Depth::Sharp, end: Depth::Sharp, reveal: 96.0 };
    pub const BOTH: ScrollFade = ScrollFade { start: Depth::Auto, end: Depth::Auto, reveal: 96.0 };
    pub const START: ScrollFade = ScrollFade { start: Depth::Auto, end: Depth::Sharp, reveal: 96.0 };
    pub const END: ScrollFade = ScrollFade { start: Depth::Sharp, end: Depth::Auto, reveal: 96.0 };

    /// Both ends, `points` deep.
    pub const fn deep(points: f32) -> ScrollFade {
        ScrollFade { start: Depth::Points(points), end: Depth::Points(points), reveal: 96.0 }
    }

    /// How far in the start and the end fade, `offset` into `content` seen
    /// through `view`.
    pub fn edges(self, offset: f32, content: f32, view: f32) -> (f32, f32) {
        let most = content - view;
        if most <= 0.5 {
            return (0.0, 0.0);
        }
        let depth = |d: Depth| match d {
            Depth::Sharp => 0.0,
            Depth::Auto => (view * 0.12).min(40.0),
            Depth::Points(points) => points,
            Depth::Share(share) => view * share,
        };
        let reveal = self.reveal.max(1.0);
        (
            depth(self.start) * ease_in_out(offset / reveal),
            depth(self.end) * (1.0 - ease_in_out((offset - (most - reveal)) / reveal)),
        )
    }
}

/// CSS `ease-in-out`, the curve `cubic-bezier(0.42, 0, 0.58, 1)`.
fn ease_in_out(x: f32) -> f32 {
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    let across = |t: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * 0.42 + 3.0 * (1.0 - t) * t * t * 0.58 + t * t * t;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..20 {
        let t = (low + high) * 0.5;
        if across(t) < x {
            low = t;
        } else {
            high = t;
        }
    }
    let t = (low + high) * 0.5;
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_follows_the_scroll_position() {
        // 300 seen of 1000: 12% would be 36.
        let at = |offset: f32| ScrollFade::BOTH.edges(offset, 1000.0, 300.0);
        assert_eq!(at(0.0), (0.0, 36.0), "sharp where nothing is behind");
        assert_eq!(at(350.0), (36.0, 36.0));
        assert_eq!(at(700.0), (36.0, 0.0), "sharp at the end");
        // Half of the reveal distance is half the depth, the curve being even.
        assert!((at(48.0).0 - 18.0).abs() < 0.01 && (at(652.0).1 - 18.0).abs() < 0.01);
        assert_eq!(ScrollFade::BOTH.edges(0.0, 200.0, 300.0), (0.0, 0.0), "nothing overflows");
        assert_eq!(ScrollFade::END.edges(350.0, 1000.0, 400.0), (0.0, 40.0), "never more than 40 by itself");
        assert_eq!(ScrollFade::deep(96.0).edges(350.0, 1000.0, 300.0), (96.0, 96.0));
    }

    #[test]
    fn highlights_keep_the_hue_and_change_the_light() {
        let grey = Color::rgb(0x71717a);
        let half = halfway(grey.fade(0.2), grey);
        assert_eq!((half.0 & 0x00ff_ffff, half.alpha()), (grey.0 & 0x00ff_ffff, 153));
        // Mid grey is far enough from white to stop short of it; dark grey goes to 0.8.
        let [r, g, b, a] = lifted(Color::rgba(0xa1a1aa, 100)).to_f32();
        assert!(r > 0.97 && g > 0.97 && b > 0.97 && (a - 202.0 / 255.0).abs() < 0.01);
        let [r, _, b, _] = lifted(Color::rgb(0x202080)).to_f32();
        assert!(b > r, "blue stays blue: {r} {b}");
    }
}
