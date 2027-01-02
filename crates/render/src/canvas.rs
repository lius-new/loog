//! Turns drawing calls into a flat list of GPU instances.

use crate::desktop::Request;
use crate::atlas::{Atlas, GlyphEffect, Rasterizer, Font};
use crate::image::Image;
use crate::line::Line;
use crate::scene::{paint, shape, Backdrop, DrawList, Instance, Layer, Op, PxRect, MAX_CLIPS};
use crate::style::*;
use crate::text::Align;
use std::time::Duration;

pub const MAX_STOPS: usize = 8;
pub const MAX_POINTS: usize = 64;

/// Things a draw asks of the window, beyond pixels.
#[derive(Default)]
pub struct Requests {
    /// Text to put on the clipboard.
    pub copy: Option<String>,
    /// What else is asked of the desktop, in order.
    pub desktop: Vec<Request>,
    /// Redraw after this delay; zero means on the next vertical blank.
    pub redraw: Option<Duration>,
    pub cursor: Cursor,
    /// Where text is being typed, in physical pixels.
    pub text_input: Option<PxRect>,
    /// The families changed, so no pixel of the last frame can be kept.
    pub refaced: bool,
}

/// The height of a line of text, in font sizes.
pub const LINE: f32 = 1.45;

/// How far above the baseline the middle of a Chinese character or a capital
/// letter is, in font sizes.
const MIDDLE: f32 = 0.36;

pub struct Canvas<'a> {
    list: &'a mut DrawList,
    atlas: &'a mut Atlas,
    raster: &'a mut dyn Rasterizer,
    requests: &'a mut Requests,
    scale: f32,
    clip: u16,
    /// Current transform in physical pixels and its slot in the data table.
    matrix: Transform,
    xform: u32,
    alpha: f32,
    /// Added to every primitive, in quarter pixels; whole pixels only.
    shift: [i16; 2],
    /// Whether words that do not fit fade out rather than end in an ellipsis.
    fade_overflow: bool,
    /// Where each run of words drawn in this frame starts, and the words.
    words: Vec<(f32, f32, String)>,
    keep_words: bool,
}

/// How far in the end of words cut short in `width` fades.
fn fade_depth(width: f32) -> f32 {
    (width * 0.5).min(32.0)
}

/// A side no longer than this is the thickness of a line.
const HAIRLINE: f32 = 2.0;

/// Quarter pixels, saturated to the range of the vertex format.
/// `f32::round` is a library call on baseline x86-64, and drawing does this
/// several times per primitive.
#[inline]
fn nudge(v: f32) -> f32 {
    v + 0.5f32.copysign(v)
}

/// Rounds a screen coordinate to a whole pixel.
#[inline]
fn whole(v: f32) -> f32 {
    nudge(v) as i32 as f32
}

// Casting truncates toward zero and saturates at the type's limits.
#[inline]
fn q(v: f32) -> i16 {
    nudge(v * 4.0) as i16
}

#[inline]
fn uq(v: f32) -> u16 {
    nudge(v * 4.0) as u16
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(
        list: &'a mut DrawList,
        atlas: &'a mut Atlas,
        raster: &'a mut dyn Rasterizer,
        requests: &'a mut Requests,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Self {
        list.clear(width, height);
        *requests = Requests::default();
        Canvas {
            list,
            atlas,
            raster,
            requests,
            scale,
            clip: 0,
            matrix: Transform::IDENTITY,
            xform: 0,
            alpha: 1.0,
            shift: [0, 0],
            fade_overflow: false,
            words: Vec::new(),
            keep_words: false,
        }
    }

    // ---- requests to the window -------------------------------------------

    /// Asks for another frame on the next vertical blank. Use while something
    /// short is moving.
    pub fn animate(&mut self) {
        self.requests.redraw = Some(Duration::ZERO);
    }

    /// Asks for another frame after `delay`. Use for slow, endless motion.
    pub fn animate_every(&mut self, delay: Duration) {
        let current = self.requests.redraw.unwrap_or(delay);
        self.requests.redraw = Some(current.min(delay));
    }

    /// Puts `text` on the clipboard once the frame is built. For a copy button:
    /// call it in the frame that shows the press.
    pub fn set_clipboard(&mut self, text: &str) {
        self.requests.copy = Some(text.to_string());
    }

    /// Asks something of the desktop once this draw is done.
    pub fn request(&mut self, request: Request) {
        self.requests.desktop.push(request);
    }

    /// Physical pixels to a logical one.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn cursor(&mut self, cursor: Cursor) {
        self.requests.cursor = cursor;
    }

    /// Says that text is being typed, with the caret at `caret`. The window
    /// turns its input method on and puts the candidate list next to it; frames
    /// that do not say so turn it off again.
    pub fn text_input(&mut self, caret: Rect) {
        let s = self.scale;
        let [dx, dy] = self.shift.map(|v| f32::from(v) * 0.25);
        let at = |x: f32, y: f32| self.matrix.apply(x * s + dx, y * s + dy).unwrap_or((x * s + dx, y * s + dy));
        let (x0, y0) = at(caret.x, caret.y);
        let (x1, y1) = at(caret.x + caret.w, caret.y + caret.h);
        self.requests.text_input = Some(PxRect {
            x0: x0 as i32,
            y0: y0 as i32,
            x1: x1.ceil() as i32,
            y1: y1.ceil() as i32,
        });
    }

    // ---- low level --------------------------------------------------------

    fn tinted(&self, color: Color) -> u32 {
        if self.alpha >= 1.0 {
            color.0
        } else {
            color.fade(self.alpha).0
        }
    }

    /// Appends an instance unless it surely lies outside the current clip.
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        rect: [i16; 4],
        color: u32,
        color2: u32,
        args: [u16; 2],
        shape: u16,
        paint: u16,
        data: u32,
    ) -> bool {
        if rect[2] <= 0 || rect[3] <= 0 {
            return false;
        }
        let [dx, dy] = self.shift;
        let rect = [rect[0].saturating_add(dx), rect[1].saturating_add(dy), rect[2], rect[3]];
        if self.xform == 0 {
            let c = self.list.clips[self.clip as usize];
            let [x, y, w, h] = rect.map(|v| f32::from(v) * 0.25);
            if x >= c[2] || y >= c[3] || x + w <= c[0] || y + h <= c[1] {
                return false;
            }
        }
        self.list.instances.push(Instance {
            rect,
            color,
            color2,
            params: [args[0], args[1], shape | paint << 8, self.clip],
            data,
            xform: self.xform,
        });
        true
    }

    /// Edges snapped to whole physical pixels so straight sides stay crisp.
    fn snapped(&self, r: Rect) -> [i16; 4] {
        let clip = self.list.clips[self.clip as usize];
        let side = |from: f32, len: f32, far: f32| {
            let (start, end) = (whole(from * self.scale), whole((from + len) * self.scale));
            if len <= 0.0 || len > HAIRLINE {
                return (start, end - start);
            }
            // A line keeps the same pixels wherever it lies: taken from its two
            // edges it comes out one here, two there, or none.
            let thick = whole(len * self.scale).max(1.0);
            // One along the far side of a clip stays inside it.
            (if start >= far && end <= far { far - thick } else { start }, thick)
        };
        let (x, w) = side(r.x, r.w, clip[2]);
        let (y, h) = side(r.y, r.h, clip[3]);
        [q(x), q(y), q(w), q(h)]
    }

    fn physical(&self, rect: [i16; 4]) -> [f32; 4] {
        rect.map(|v| f32::from(v) * 0.25)
    }

    /// Encodes a paint: the instance's colours, its kind and its arguments.
    /// `area` is the box gradients and images are laid out in, in pixels.
    fn paint_args(&mut self, p: &Paint<'_>, area: [f32; 4], out: &mut Vec<[f32; 4]>) -> (u32, u32, u16) {
        let alpha = self.alpha;
        let stops_args = |stops: Stops<'_>, out: &mut Vec<[f32; 4]>| {
            let count = stops.len().min(MAX_STOPS);
            for &(_, color) in &stops[..count] {
                let mut c = color.to_f32();
                c[3] *= alpha;
                out.push(c);
            }
            let mut positions = [[1.0f32; 4]; MAX_STOPS / 4];
            for (i, &(at, _)) in stops[..count].iter().enumerate() {
                positions[i / 4][i % 4] = at;
            }
            out.extend_from_slice(&positions[..count.div_ceil(4)]);
        };
        match *p {
            Paint::Solid(color) => (self.tinted(color), 0, paint::SOLID),
            Paint::Linear { angle, stops, shift } => {
                let (s, c) = angle.to_radians().sin_cos();
                out.push(area);
                // Exact axes keep 0 and 90 degrees free of rounding slant.
                let snap = |v: f32| if v.abs() < 1e-6 { 0.0 } else { v };
                out.push([snap(c), snap(s), shift, stops.len().min(MAX_STOPS) as f32]);
                stops_args(stops, out);
                (u32::MAX, 0, paint::LINEAR)
            }
            Paint::Radial { stops, shift } => {
                out.push(area);
                out.push([0.0, 0.0, shift, stops.len().min(MAX_STOPS) as f32]);
                stops_args(stops, out);
                (u32::MAX, 0, paint::RADIAL)
            }
            Paint::Conic { start, stops } => {
                out.push(area);
                out.push([(start / 360.0).rem_euclid(1.0), 0.0, 0.0, stops.len().min(MAX_STOPS) as f32]);
                stops_args(stops, out);
                (u32::MAX, 0, paint::CONIC)
            }
            Paint::Image { image, fit, tint } => {
                out.push(area);
                out.push([fit as u32 as f32, 0.0, 0.0, 0.0]);
                self.list.use_image(image);
                (self.tinted(tint), image.id(), paint::IMAGE)
            }
            Paint::Pattern { kind, cell, weight, color, background, shift } => {
                let s = self.scale;
                out.push(area);
                out.push([
                    (cell * s).max(1.0),
                    weight * s,
                    shift[0] * s,
                    shift[1] * s,
                ]);
                out.push([kind as u32 as f32, 0.0, 0.0, 0.0]);
                (self.tinted(color), self.tinted(background), paint::PATTERN)
            }
        }
    }

    /// Shape with paint: `shape_data` precedes the paint arguments.
    #[allow(clippy::too_many_arguments)]
    fn filled(
        &mut self,
        rect: [i16; 4],
        area: [f32; 4],
        args: [u16; 2],
        shape: u16,
        shape_data: &[[f32; 4]],
        p: &Paint<'_>,
        border: Option<Color>,
    ) {
        let mut data = shape_data.to_vec();
        // Gradients and images are laid out where the box lands.
        let [dx, dy] = self.shift.map(|v| f32::from(v) * 0.25);
        let area = [area[0] + dx, area[1] + dy, area[2], area[3]];
        let (color, color2, kind) = self.paint_args(p, area, &mut data);
        let color2 = match border {
            Some(border) if kind != paint::IMAGE && kind != paint::PATTERN => self.tinted(border),
            _ => color2,
        };
        let data = if data.is_empty() { 0 } else { self.list.block(&data) };
        self.push(rect, color, color2, args, shape, kind, data);
    }

    // ---- boxes ------------------------------------------------------------

    pub fn fill(&mut self, r: Rect, color: Color) {
        self.round(r, 0.0, color);
    }

    pub fn round(&mut self, r: Rect, radius: f32, color: Color) {
        let rect = self.snapped(r);
        let radius = uq(radius * self.scale);
        let color = self.tinted(color);
        self.push(rect, color, 0, [radius, 0], shape::BOX, paint::SOLID, 0);
    }

    /// Filled rounded box with an inner border.
    pub fn outline(&mut self, r: Rect, radius: f32, width: f32, fill: Color, border: Color) {
        let rect = self.snapped(r);
        let args = [uq(radius * self.scale), uq((width * self.scale).round().max(1.0))];
        let (fill, border) = (self.tinted(fill), self.tinted(border));
        self.push(rect, fill, border, args, shape::BOX, paint::SOLID, 0);
    }

    /// Rounded box filled with any paint.
    pub fn paint(&mut self, r: Rect, radius: f32, p: &Paint<'_>) {
        let rect = self.snapped(r);
        let args = [uq(radius * self.scale), 0];
        self.filled(rect, self.physical(rect), args, shape::BOX, &[], p, None);
    }

    /// Box with a different radius per corner: top-left, top-right,
    /// bottom-right, bottom-left.
    pub fn corners(&mut self, r: Rect, radii: [f32; 4], p: &Paint<'_>) {
        let rect = self.snapped(r);
        let data = [radii.map(|v| v * self.scale)];
        self.filled(rect, self.physical(rect), [0, 0], shape::CORNERS, &data, p, None);
    }

    /// Only the border of a rounded box, `width` wide, in any paint.
    pub fn ring(&mut self, r: Rect, radius: f32, width: f32, p: &Paint<'_>) {
        let rect = self.snapped(r);
        let args = [uq(radius * self.scale), uq((width * self.scale).round().max(1.0))];
        self.filled(rect, self.physical(rect), args, shape::RING, &[], p, None);
    }

    /// A dashed border. `phase` moves the dashes along the outline.
    #[allow(clippy::too_many_arguments)]
    pub fn dashed(
        &mut self,
        r: Rect,
        radius: f32,
        width: f32,
        dash: f32,
        gap: f32,
        phase: f32,
        p: &Paint<'_>,
    ) {
        let rect = self.snapped(r);
        let s = self.scale;
        let args = [uq(radius * s), uq(width * s)];
        let data = [[(dash * s).max(0.5), (gap * s).max(0.0), phase * s, 0.0]];
        self.filled(rect, self.physical(rect), args, shape::DASHED, &data, p, None);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, radius: f32, color: Color) {
        let r = radius * self.scale;
        let rect = [q(cx * self.scale - r), q(cy * self.scale - r), q(2.0 * r), q(2.0 * r)];
        let color = self.tinted(color);
        self.push(rect, color, 0, [uq(r), 0], shape::BOX, paint::SOLID, 0);
    }

    pub fn gradient(&mut self, r: Rect, radius: f32, from: Color, to: Color, angle: f32) {
        let stops = [(0.0, from), (1.0, to)];
        self.paint(r, radius, &Paint::Linear { angle, stops: &stops, shift: 0.0 });
    }

    pub fn radial_gradient(&mut self, r: Rect, radius: f32, inner: Color, outer: Color) {
        let stops = [(0.0, inner), (1.0, outer)];
        self.paint(r, radius, &Paint::Radial { stops: &stops, shift: 0.0 });
    }

    pub fn image(&mut self, r: Rect, image: &Image, style: ImageStyle) {
        self.paint(r, style.radius, &Paint::Image { image, fit: style.fit, tint: style.tint });
    }

    // ---- shadows ----------------------------------------------------------

    /// Outer shadow of a rounded box. Draw it before the box. Like CSS, it is
    /// cut out underneath the box itself.
    pub fn shadow(&mut self, r: Rect, radius: f32, s: Shadow) {
        let source = self.physical(self.snapped(r));
        let scale = self.scale;
        let spread = (s.spread * scale).round();
        let (dx, dy) = ((s.x * scale).round(), (s.y * scale).round());
        let sigma = uq(s.blur * scale * 0.5);
        // The quad reaches three sigmas past the shadow's box.
        let pad = f32::from(sigma) * 0.25 * 3.0;
        let (x, y) = (source[0] - spread + dx, source[1] - spread + dy);
        let (w, h) = (source[2] + 2.0 * spread, source[3] + 2.0 * spread);
        let rect = [q(x - pad), q(y - pad), q(w + 2.0 * pad), q(h + 2.0 * pad)];
        let corner = radius * scale;
        let data = self.list.block(&[
            [-dx, -dy, source[2] * 0.5, source[3] * 0.5],
            [corner, 0.0, 0.0, 0.0],
        ]);
        let color = self.tinted(s.color);
        let args = [uq((corner + spread).max(0.0)), sigma];
        self.push(rect, color, 0, args, shape::SHADOW, paint::SOLID, data);
    }

    /// Shadow cast inwards from the edges of a rounded box. Draw it after.
    pub fn inset_shadow(&mut self, r: Rect, radius: f32, s: Shadow) {
        let rect = self.snapped(r);
        let scale = self.scale;
        let data = self.list.block(&[[s.x * scale, s.y * scale, s.spread * scale, 0.0]]);
        let args = [uq(radius * scale), uq(s.blur * scale * 0.5)];
        let color = self.tinted(s.color);
        self.push(rect, color, 0, args, shape::INSET, paint::SOLID, data);
    }

    // ---- paths ------------------------------------------------------------

    /// Anti-aliased segment with round caps.
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Color) {
        let s = self.scale;
        let (x0, y0, x1, y1) = (x0 * s, y0 * s, x1 * s, y1 * s);
        let thickness = width * s;
        // The shader derives the end points from the box, so both sides of
        // this padding formula must stay in step with it.
        let pad = thickness * 0.5 + 1.0;
        let rect = [
            q(x0.min(x1) - pad),
            q(y0.min(y1) - pad),
            q((x1 - x0).abs() + 2.0 * pad),
            q((y1 - y0).abs() + 2.0 * pad),
        ];
        let rising = u16::from((x1 - x0) * (y1 - y0) < 0.0);
        let color = self.tinted(color);
        self.push(rect, color, 0, [uq(thickness), rising], shape::SEGMENT, paint::SOLID, 0);
    }

    /// Filled simple polygon of up to [`MAX_POINTS`] corners.
    /// Draws along every run of `path` with a round pen.
    pub fn stroke_path(&mut self, path: &crate::path::Path, width: f32, color: Color) {
        for part in &path.parts {
            for pair in part.windows(2) {
                self.line(pair[0].0, pair[0].1, pair[1].0, pair[1].1, width, color);
            }
        }
    }

    pub fn polygon(&mut self, points: &[(f32, f32)], p: &Paint<'_>) {
        let n = points.len().min(MAX_POINTS);
        if n < 3 {
            return;
        }
        let s = self.scale;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in &points[..n] {
            (x0, y0) = (x0.min(x * s), y0.min(y * s));
            (x1, y1) = (x1.max(x * s), y1.max(y * s));
        }
        let (x0, y0) = (x0.floor() - 1.0, y0.floor() - 1.0);
        let (x1, y1) = (x1.ceil() + 1.0, y1.ceil() + 1.0);
        let rect = [q(x0), q(y0), q(x1 - x0), q(y1 - y0)];
        let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        let mut data = vec![[n as f32, 0.0, 0.0, 0.0]];
        for pair in points[..n].chunks(2) {
            let a = pair[0];
            let b = *pair.get(1).unwrap_or(&a);
            data.push([a.0 * s - cx, a.1 * s - cy, b.0 * s - cx, b.1 * s - cy]);
        }
        self.filled(rect, self.physical(rect), [0, 0], shape::POLYGON, &data, p, None);
    }

    /// A box whose top edge is a sine wave.
    pub fn wave(&mut self, r: Rect, wave: Wave, p: &Paint<'_>) {
        let rect = self.snapped(r);
        let s = self.scale;
        let data = [[wave.amplitude * s, (wave.length * s).max(1.0), wave.phase, 0.0]];
        self.filled(rect, self.physical(rect), [0, 0], shape::WAVE, &data, p, None);
    }

    // ---- icons ------------------------------------------------------------

    /// Draws `svg` in `color`, fitted inside `r` and on whole pixels, up to 512
    /// of them a side.
    pub fn svg(&mut self, r: Rect, svg: &crate::vector::Svg, color: Color) {
        let s = self.scale;
        // A limit, so that one icon cannot fill the atlas.
        let across = |v: f32| (v * s).round().clamp(0.0, 512.0) as u16;
        let (w, h) = (across(r.w), across(r.h));
        if w == 0 || h == 0 {
            return;
        }
        let g = self.atlas.vector(svg, w, h);
        if g.w > 0 {
            // The shader reads a texel for each pixel: the box is the bitmap's.
            let (x, y) = r.center();
            let left = (x * s - f32::from(g.w) * 0.5).round();
            let top = (y * s - f32::from(g.h) * 0.5).round();
            let rect = [q(left), q(top), q(f32::from(g.w)), q(f32::from(g.h))];
            let color = self.tinted(color);
            self.push(rect, color, 0, [g.u, g.v], shape::GLYPH, paint::SOLID, 0);
        }
    }

    // ---- text -------------------------------------------------------------

    fn pixel_size(&self, size: f32) -> u16 {
        (size * self.scale).round().clamp(1.0, 512.0) as u16
    }

    /// Emits one quad per glyph; returns the advance width in pixels.
    #[allow(clippy::too_many_arguments)]
    fn glyphs(
        &mut self,
        x: f32,
        y: f32,
        size: f32,
        text: &str,
        effect: GlyphEffect,
        color: u32,
        color2: u32,
        kind: u16,
        data: u32,
    ) -> f32 {
        let px = self.pixel_size(size);
        // Characters, not the font's own ascent and descent, sit in the middle
        // of the line box whose top is at `y`. Rounded once, and upwards from a
        // half: text a shade high looks centred, a shade low does not.
        let middle = (y + size * LINE * 0.5) * self.scale;
        let baseline = (middle + f32::from(px) * MIDDLE + 0.4).floor();
        let start = x * self.scale;
        let mut pen = start;
        let font = self.atlas.font;
        let mut before = None;
        for ch in text.chars() {
            pen += self.atlas.kerning(before.replace(ch), ch, px, self.raster);
            let quarters = (pen * 4.0).round() as i32;
            let g = self.atlas.glyph_at(ch, px, effect, quarters.rem_euclid(4) as u8, self.raster);
            if g.w > 0 {
                // The glyph was drawn for the fraction of a pixel the pen is at.
                let gx = quarters.div_euclid(4) as f32 + f32::from(g.left);
                let gy = baseline - f32::from(g.top);
                let rect = [q(gx), q(gy), q(f32::from(g.w)), q(f32::from(g.h))];
                if g.color > 0 {
                    // An emoji keeps its own colours.
                    let image = self.atlas.colors[g.color as usize - 1].clone();
                    let p = Paint::Image { image: &image, fit: Fit::Cover, tint: Color::WHITE };
                    let area = self.physical(rect);
                    self.filled(rect, area, [0, 0], shape::BOX, &[], &p, None);
                } else {
                    let shape = if g.subpixel { shape::SUBPIXEL } else { shape::GLYPH };
                    self.push(rect, color, color2, [g.u, g.v], shape, kind, data);
                }
            }
            pen += g.advance;
        }
        if effect == GlyphEffect::Plain && pen > start {
            let thick = (f32::from(px) / 14.0).round().max(1.0);
            let under = (font.underline, baseline + (f32::from(px) * 0.14).round());
            let through = (font.strike, baseline - (f32::from(px) * 0.3).round());
            for (_, y) in [under, through].into_iter().filter(|rule| rule.0) {
                let rect = [q(start), q(y), q(pen - start), q(thick)];
                self.push(rect, color, color2, [0, 0], shape::BOX, kind, data);
            }
        }
        pen - start
    }

    /// Draws one line of text in a line box `LINE` times `size` high whose
    /// top-left corner is at (x, y), and returns the advance width.
    pub fn text(&mut self, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
        self.note(x, y, size, text);
        let color = self.tinted(color);
        self.glyphs(x, y, size, text, GlyphEffect::Plain, color, 0, paint::SOLID, 0) / self.scale
    }

    /// Draws text, prose included, with the first installed of `main` and code
    /// with that of `mono`; empty keeps the built-in faces. To be called before
    /// a frame draws or measures any text: a change forgets every glyph.
    pub fn set_families(&mut self, main: &[String], mono: &[String]) {
        if self.raster.set_families(main, mono) {
            self.atlas.reset();
            self.atlas.families_changed += 1;
            self.requests.refaced = true;
        }
    }

    /// Changes when [`Canvas::set_families`] did, for what keeps measurements.
    pub fn families_changed(&self) -> u64 {
        self.atlas.families_changed
    }

    /// Remembers the words drawn from here on, for [`Canvas::words_in`].
    pub fn keep_words(&mut self, on: bool) {
        self.keep_words = on;
    }

    fn note(&mut self, x: f32, y: f32, size: f32, text: &str) {
        if self.keep_words && !text.trim().is_empty() && self.alpha > 0.0 && self.visible(Rect::new(x, y, 1.0, size)) {
            let [dx, dy] = self.shift.map(|v| f32::from(v) * 0.25 / self.scale);
            self.words.push((x + dx, y + dy + size * 0.5, text.to_owned()));
        }
    }

    /// The words drawn in this frame that start inside `r`, as one line: what
    /// someone who sees the window reads there.
    pub fn words_in(&self, r: Rect) -> String {
        let mut found = String::new();
        for (x, y, text) in &self.words {
            if r.contains(*x, *y) {
                if !found.is_empty() {
                    found.push(' ');
                }
                found.push_str(text.trim());
            }
        }
        found
    }

    /// Words cut short are known in full.
    fn note_whole(&mut self, from: usize, text: &str) {
        if let Some(word) = self.words.get_mut(from) {
            text.clone_into(&mut word.2);
        }
    }

    /// Draws a shaped line with its left end at `x` and its baseline at
    /// `baseline`. The line was shaped for this window's scale.
    pub fn line_glyphs(&mut self, x: f32, baseline: f32, line: &Line, color: Color) {
        self.line_colored(x, baseline, line, |_| color);
    }

    /// [`Canvas::line_glyphs`] with each glyph coloured by where its middle is:
    /// physical pixels from the left end of the line.
    pub fn line_colored(&mut self, x: f32, baseline: f32, line: &Line, color_at: impl Fn(f32) -> Color) {
        let start = whole(x * self.scale);
        let baseline = whole(baseline * self.scale);
        // Glyphs outside the clip are not even looked up; a transform moves
        // them in ways not worked out here.
        let clip = self.list.clips[self.clip as usize];
        let margin = f32::from(line.px) * 2.0;
        let shift = f32::from(self.shift[0]) * 0.25;
        for g in &line.glyphs {
            let mut pen = start + g.x;
            let at = pen + shift;
            if self.xform == 0 && (at > clip[2] + margin || at + g.advance < clip[0] - margin) {
                continue;
            }
            // A character as wide as it is high gains nothing from a position
            // within a pixel, and there are far too many to keep four of each.
            if g.advance >= f32::from(line.px) * 0.9 {
                pen = whole(pen);
            }
            let quarters = (pen * 4.0).round() as i32;
            let drawn = self.atlas.numbered(&*g.face, g.glyph, line.px, quarters.rem_euclid(4) as u8);
            if drawn.w > 0 {
                let gx = quarters.div_euclid(4) as f32 + f32::from(drawn.left);
                let gy = baseline + whole(g.y) - f32::from(drawn.top);
                let rect = [q(gx), q(gy), q(f32::from(drawn.w)), q(f32::from(drawn.h))];
                let shape = if drawn.subpixel { shape::SUBPIXEL } else { shape::GLYPH };
                let color = self.tinted(color_at(g.x + g.advance * 0.5));
                self.push(rect, color, 0, [drawn.u, drawn.v], shape, paint::SOLID, 0);
            }
        }
        for &(at, ch) in &line.emoji {
            let g = self.atlas.glyph(ch, line.px, GlyphEffect::Plain, self.raster);
            if g.color > 0 {
                let gx = whole(start + at) + f32::from(g.left);
                let gy = baseline - f32::from(g.top);
                let rect = [q(gx), q(gy), q(f32::from(g.w)), q(f32::from(g.h))];
                let image = self.atlas.colors[g.color as usize - 1].clone();
                let p = Paint::Image { image: &image, fit: Fit::Cover, tint: Color::WHITE };
                let area = self.physical(rect);
                self.filled(rect, area, [0, 0], shape::BOX, &[], &p, None);
            }
        }
    }

    /// Text filled with a gradient, image or pattern.
    pub fn text_paint(&mut self, x: f32, y: f32, size: f32, p: &Paint<'_>, text: &str) -> f32 {
        let width = self.text_width(size, text);
        let s = self.scale;
        let area = [(x * s).round(), (y * s).round(), (width * s).ceil(), (size * LINE * s).ceil()];
        self.text_over(x, y, size, area, p, text);
        width
    }

    /// [`Canvas::text_paint`] with the paint laid over `area` instead of the box
    /// of the text itself, to slide it across.
    pub fn text_paint_in(&mut self, x: f32, y: f32, size: f32, area: Rect, p: &Paint<'_>, text: &str) {
        let s = self.scale;
        self.text_over(x, y, size, [area.x * s, area.y * s, area.w * s, area.h * s], p, text);
    }

    fn text_over(&mut self, x: f32, y: f32, size: f32, area: [f32; 4], p: &Paint<'_>, text: &str) {
        // The paint moves with the glyphs.
        let [dx, dy] = self.shift.map(|v| f32::from(v) * 0.25);
        let area = [area[0] + dx, area[1] + dy, area[2], area[3]];
        self.note(x, y, size, text);
        let mut data = Vec::new();
        let (color, color2, kind) = self.paint_args(p, area, &mut data);
        let data = if data.is_empty() { 0 } else { self.list.block(&data) };
        self.glyphs(x, y, size, text, GlyphEffect::Plain, color, color2, kind, data);
    }

    /// Blurred copy of the text, offset. Draw it before the text itself.
    pub fn text_shadow(&mut self, x: f32, y: f32, size: f32, s: Shadow, text: &str) {
        let sigma = uq(s.blur * self.scale * 0.5).min(4 * 32);
        let effect = if sigma == 0 { GlyphEffect::Plain } else { GlyphEffect::Blur(sigma) };
        let color = self.tinted(s.color);
        self.glyphs(x + s.x, y + s.y, size, text, effect, color, 0, paint::SOLID, 0);
    }

    /// The outline of the glyphs, `width` wide, without the inside.
    pub fn text_stroke(&mut self, x: f32, y: f32, size: f32, width: f32, color: Color, text: &str) {
        let effect = GlyphEffect::Stroke(uq(width * self.scale).clamp(1, 4 * 16));
        let color = self.tinted(color);
        self.glyphs(x, y, size, text, effect, color, 0, paint::SOLID, 0);
    }

    /// Text wrapped to the width of `r` and aligned in it, from the top down.
    /// Returns the height it takes; lines past the bottom are not drawn.
    pub fn paragraph(&mut self, r: Rect, size: f32, color: Color, align: Align, text: &str) -> f32 {
        let px = self.pixel_size(size);
        let mut before = None;
        let lines = crate::text::wrap(text, r.w * self.scale, |c| self.step(&mut before, c, px));
        let step = (size * LINE).round();
        for (i, line) in lines.iter().enumerate() {
            let y = r.y + i as f32 * step;
            if y + step > r.y + r.h + 0.5 {
                break;
            }
            let line = text[line.clone()].trim_end();
            let spare = r.w - self.text_width(size, line);
            self.text(r.x + align.offset(spare), y, size, color, line);
        }
        lines.len() as f32 * step
    }

    /// From here on, [`Canvas::text_fit`] fades out what runs past instead of
    /// ending it with an ellipsis. Returns how it was, to be given back.
    pub fn fade_overflow(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.fade_overflow, on)
    }

    /// Whether words that do not fit are to fade out.
    pub fn fades_overflow(&self) -> bool {
        self.fade_overflow
    }

    /// One line, cut short if wider than `width`: with an ellipsis, or fading
    /// out at its end after [`Canvas::fade_overflow`].
    pub fn text_fit(&mut self, x: f32, y: f32, width: f32, size: f32, color: Color, text: &str) {
        let from = self.words.len();
        if self.fade_overflow {
            self.text_fading(x, y, width, size, color, text);
            return self.note_whole(from, text);
        }
        let px = self.pixel_size(size);
        let mut before = None;
        let shown = crate::text::ellipsize(text, width * self.scale, |c| self.step(&mut before, c, px));
        self.text(x, y, size, color, &shown);
        self.note_whole(from, text);
    }

    fn text_fading(&mut self, x: f32, y: f32, width: f32, size: f32, color: Color, text: &str) {
        if width <= 0.0 {
            return;
        }
        // Nothing is shaped past the first letter that runs over.
        let px = self.pixel_size(size);
        let room = width * self.scale + 0.5;
        let (mut pen, mut before) = (0.0, None);
        let over = text.char_indices().find_map(|(at, ch)| {
            pen += self.step(&mut before, ch, px);
            (pen > room).then_some(at + ch.len_utf8())
        });
        let Some(end) = over else {
            self.text(x, y, size, color, text);
            return;
        };
        let fade = EdgeFade { right: fade_depth(width), ..Default::default() };
        self.clip_fade(Rect::new(x, y - size, width, size * 3.0), fade, |c| {
            c.text(x, y, size, color, &text[..end]);
        });
    }

    /// One line in `width` which, where it does not fit, keeps its end and
    /// loses its start: faded or behind an ellipsis, as [`Canvas::text_fit`].
    pub fn text_tail(&mut self, x: f32, y: f32, width: f32, size: f32, color: Color, text: &str) {
        let wide = self.text_width(size, text);
        if wide <= width + 0.5 {
            self.text(x, y, size, color, text);
        } else if self.fade_overflow {
            let fade = EdgeFade { left: fade_depth(width), ..Default::default() };
            self.clip_fade(Rect::new(x, y - size, width, size * 3.0), fade, |c| {
                c.text(x + width - wide, y, size, color, text);
            });
        } else {
            let mut rest = text;
            while !rest.is_empty() {
                let mut chars = rest.chars();
                chars.next();
                rest = chars.as_str();
                let cut = format!("…{rest}");
                if self.text_width(size, &cut) <= width {
                    self.text(x, y, size, color, &cut);
                    return;
                }
            }
        }
    }

    pub fn text_width(&mut self, size: f32, text: &str) -> f32 {
        let px = self.pixel_size(size);
        let (mut pen, mut before) = (0.0, None);
        for ch in text.chars() {
            pen += self.step(&mut before, ch, px);
        }
        pen / self.scale
    }

    /// How far `ch` moves the pen when it follows `before`, which it replaces.
    fn step(&mut self, before: &mut Option<char>, ch: char, px: u16) -> f32 {
        let kerning = self.atlas.kerning(before.replace(ch), ch, px, self.raster);
        kerning + self.atlas.glyph(ch, px, GlyphEffect::Plain, self.raster).advance
    }

    // ---- scopes -----------------------------------------------------------

    /// Appends where the pen stands after each character of `text`, for text
    /// that is laid out a character at a time.
    pub fn advances(&mut self, size: f32, text: &str, out: &mut Vec<f32>) {
        let px = self.pixel_size(size);
        let (mut pen, mut before) = (0.0, None);
        for ch in text.chars() {
            pen += self.step(&mut before, ch, px);
            out.push(pen / self.scale);
        }
    }

    /// Draws the text inside `f`, and measures it, in `font`.
    pub fn font<R>(&mut self, font: Font, f: impl FnOnce(&mut Self) -> R) -> R {
        let outer = std::mem::replace(&mut self.atlas.font, font);
        let out = f(self);
        self.atlas.font = outer;
        out
    }

    /// Restricts everything drawn inside `f` to `r`. Clipping happens in the
    /// shaders, so it costs no extra draw call. Past `MAX_CLIPS` distinct
    /// regions per frame, the enclosing clip is used instead.
    pub fn clip(&mut self, r: Rect, f: impl FnOnce(&mut Self)) {
        self.clip_round(r, 0.0, f);
    }

    /// Clip with rounded corners; half the side gives a circle. Only the
    /// innermost radius applies when rounded clips are nested.
    pub fn clip_round(&mut self, r: Rect, radius: f32, f: impl FnOnce(&mut Self)) {
        self.clip_with(r, radius, EdgeFade::default(), f);
    }

    /// [`Canvas::clip`], with what is inside fading out towards the sides of
    /// `r`. A clip inside this one fades with it, unless it fades the same way
    /// itself.
    pub fn clip_fade(&mut self, r: Rect, fade: EdgeFade, f: impl FnOnce(&mut Self)) {
        self.clip_with(r, 0.0, fade, f);
    }

    /// Whether any of `r` can show here; `true` under a transform, which is not
    /// worked out.
    pub fn visible(&self, r: Rect) -> bool {
        let c = self.list.clips[self.clip as usize];
        let [dx, dy] = self.shift.map(|v| f32::from(v) * 0.25);
        let s = self.scale;
        self.xform != 0
            || (r.x * s + dx < c[2] && r.y * s + dy < c[3] && (r.x + r.w) * s + dx > c[0] && (r.y + r.h) * s + dy > c[1])
    }

    /// What drawing is cut to here.
    pub fn clip_bounds(&self) -> Rect {
        let c = self.list.clips[self.clip as usize];
        let [x0, y0, x1, y1] = [c[0], c[1], c[2], c[3]].map(|v| v / self.scale);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    fn clip_with(&mut self, r: Rect, radius: f32, fade: EdgeFade, f: impl FnOnce(&mut Self)) {
        let parent = self.clip;
        let p = self.list.clips[parent as usize];
        let s = self.scale;
        // Under a transform the clip is the bounding box of the mapped corners.
        let [dx, dy] = self.shift.map(|v| f32::from(v) * 0.25);
        let mut area = [r.x * s + dx, r.y * s + dy, (r.x + r.w) * s + dx, (r.y + r.h) * s + dy];
        if self.xform != 0 {
            let corners = [(area[0], area[1]), (area[2], area[1]), (area[0], area[3]), (area[2], area[3])];
            area = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for (x, y) in corners {
                if let Some((x, y)) = self.matrix.apply(x, y) {
                    area = [area[0].min(x), area[1].min(y), area[2].max(x), area[3].max(y)];
                }
            }
        }
        let x0 = area[0].round().max(p[0]);
        let y0 = area[1].round().max(p[1]);
        let x1 = area[2].round().min(p[2]).max(x0);
        let y1 = area[3].round().min(p[3]).max(y0);
        if self.list.clips.len() < MAX_CLIPS {
            self.clip = self.list.clips.len() as u16;
            let corner = if radius > 0.0 { (radius * s).min((x1 - x0).min(y1 - y0) * 0.5) } else { p[4] };
            let mut clip = p;
            clip[..5].copy_from_slice(&[x0, y0, x1, y1, corner]);
            // Measured from the sides of `r` itself, wherever an outer clip cuts.
            let inward = |v: f32| (v * s).max(0.0);
            if fade.top > 0.0 || fade.bottom > 0.0 {
                clip[8..12].copy_from_slice(&[area[1], inward(fade.top), area[3], inward(fade.bottom)]);
            }
            if fade.left > 0.0 || fade.right > 0.0 {
                clip[12..].copy_from_slice(&[area[0], inward(fade.left), area[2], inward(fade.right)]);
            }
            clip[5] = f32::from(u8::from([9, 11, 13, 15].iter().any(|&i| clip[i] > 0.0)));
            self.list.clips.push(clip);
        }
        f(self);
        self.clip = parent;
    }

    /// Maps everything drawn inside `f` through `t`.
    pub fn transform(&mut self, t: Transform, f: impl FnOnce(&mut Self)) {
        if t == Transform::IDENTITY {
            return f(self);
        }
        let (matrix, xform) = (self.matrix, self.xform);
        self.matrix = t.scaled(self.scale).then(matrix);
        self.xform = self.list.block(&self.matrix.rows());
        f(self);
        (self.matrix, self.xform) = (matrix, xform);
    }

    /// Draws `f` moved by (dx, dy), to the nearest pixel. Unlike a transform
    /// this leaves text as sharp as it is at rest. For things on their way:
    /// what the pointer can hit does not move with it.
    pub fn shifted(&mut self, dx: f32, dy: f32, f: impl FnOnce(&mut Self)) {
        let outer = self.shift;
        let by = |v: f32| q(whole(v * self.scale));
        self.shift = [outer[0].saturating_add(by(dx)), outer[1].saturating_add(by(dy))];
        f(self);
        self.shift = outer;
    }

    /// Makes each primitive inside `f` more transparent. Cheap, but where
    /// primitives overlap they show through each other; use
    /// [`Canvas::layer`] to fade a group as one.
    pub fn opacity(&mut self, factor: f32, f: impl FnOnce(&mut Self)) {
        let parent = self.alpha;
        self.alpha *= factor.clamp(0.0, 1.0);
        f(self);
        self.alpha = parent;
    }

    fn scoped(&mut self, layer: Layer, f: impl FnOnce(&mut Self)) -> u32 {
        let index = self.list.layers.len() as u32;
        self.list.layers.push(layer);
        self.list.ops.push((self.list.instances.len() as u32, Op::Begin(index)));
        // The group's opacity is applied once, when it is composited.
        let alpha = std::mem::replace(&mut self.alpha, 1.0);
        f(self);
        self.alpha = alpha;
        self.list.ops.push((self.list.instances.len() as u32, Op::End(index)));
        index
    }

    fn base_layer(&self) -> Layer {
        let c = self.list.clips[self.clip as usize];
        Layer {
            opacity: self.alpha,
            matrix: Filter::NONE.0,
            transform: Transform::IDENTITY.rows(),
            clip: [c[0], c[1], c[2], c[3]],
            clip_radius: c[4],
            ..Default::default()
        }
    }

    /// Draws `f` off screen, then composites it as one with `style`.
    pub fn layer(&mut self, style: LayerStyle, f: impl FnOnce(&mut Self)) {
        // A layer that would change nothing is not worth a texture.
        if style == LayerStyle::default() && self.alpha >= 1.0 {
            return f(self);
        }
        let s = self.scale;
        let mut layer = self.base_layer();
        layer.opacity *= style.opacity.clamp(0.0, 1.0);
        layer.blur = (style.blur * s).clamp(0.0, 200.0);
        layer.blend = style.blend as u32;
        layer.matrix = style.filter.0;
        layer.transform = style.transform.scaled(s).rows();
        if let Some(shadow) = style.shadow {
            layer.shadow = [
                (shadow.x * s).round(),
                (shadow.y * s).round(),
                (shadow.blur * s * 0.5).clamp(0.0, 200.0),
                1.0,
            ];
            layer.shadow_color = shadow.color.premultiplied();
        }
        self.scoped(layer, f);
    }

    /// Shows `content` only where `mask` paints, in proportion to its alpha.
    /// The mask may hold shapes, gradients, images or text.
    pub fn masked(&mut self, mask: impl FnOnce(&mut Self), content: impl FnOnce(&mut Self)) {
        let outer = self.base_layer();
        let inner = Layer { is_mask: 1, opacity: 1.0, ..outer };
        let index = self.list.layers.len();
        self.scoped(outer, |c| {
            let mask_index = c.scoped(inner, mask);
            c.list.layers[index].mask = mask_index + 1;
            content(c);
        });
    }

    /// Frosted glass: blurs and tints whatever has been drawn under `r`.
    /// Draw the panel's border and content afterwards.
    pub fn backdrop(&mut self, r: Rect, radius: f32, style: BackdropStyle) {
        let [x, y, w, h] = self.physical(self.snapped(r));
        let c = self.list.clips[self.clip as usize];
        if w <= 0.0 || h <= 0.0 || x >= c[2] || y >= c[3] || x + w <= c[0] || y + h <= c[1] {
            return;
        }
        let index = self.list.backdrops.len() as u32;
        self.list.backdrops.push(Backdrop {
            rect: [x, y, x + w, y + h],
            source: PxRect::default(),
            radius: (radius * self.scale).min(w.min(h) * 0.5),
            blur: (style.blur * self.scale).clamp(0.0, 200.0),
            clip_radius: c[4],
            opacity: self.alpha,
            matrix: style.filter.0,
            tint: style.tint.premultiplied(),
            clip: [c[0], c[1], c[2], c[3]],
        });
        self.list.ops.push((self.list.instances.len() as u32, Op::Backdrop(index)));
    }
}
