//! Glyph cache: rasterise on first use, pack into one 1 MiB coverage texture.
//! Fonts come from the operating system (or browser), so none are embedded.

use crate::image::Image;
use crate::line::GlyphSource;
use crate::vector::Svg;
use std::collections::HashMap;

pub const ATLAS_SIZE: u16 = 1024;

#[derive(Clone, Copy, Default, Debug)]
pub struct GlyphMetrics {
    pub width: u16,
    pub height: u16,
    /// From the pen position to the bitmap's left edge.
    pub left: i16,
    /// From the baseline up to the bitmap's top edge.
    pub top: i16,
    pub advance: f32,
    /// Three coverage bytes a pixel, for its red, green and blue thirds.
    pub subpixel: bool,
}

/// How text looks. Weight, slant and face change the glyphs; the two rules are
/// drawn by the canvas.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Font {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    /// Words read as words: in the proportional face unless families are set.
    pub sans: bool,
    pub underline: bool,
    pub strike: bool,
}

impl Font {
    pub const BOLD: Font = Font { bold: true, italic: false, mono: false, sans: false, underline: false, strike: false };
    pub const ITALIC: Font = Font { bold: false, italic: true, mono: false, sans: false, underline: false, strike: false };
    pub const MONO: Font = Font { bold: false, italic: false, mono: true, sans: false, underline: false, strike: false };
    pub const UNDERLINE: Font = Font { bold: false, italic: false, mono: false, sans: false, underline: true, strike: false };
    pub const SANS: Font = Font { bold: false, italic: false, mono: false, sans: true, underline: false, strike: false };
    pub const SANS_BOLD: Font = Font { bold: true, italic: false, mono: false, sans: true, underline: false, strike: false };

    /// Bold, italic, mono and sans as bits 0 to 3.
    pub fn face_bits(self) -> u8 {
        u8::from(self.bold) | u8::from(self.italic) << 1 | u8::from(self.mono) << 2 | u8::from(self.sans) << 3
    }
}

/// A glyph with colours of its own.
pub struct ColorGlyph {
    pub width: u16,
    pub height: u16,
    pub left: i16,
    pub top: i16,
    pub advance: f32,
    /// Straight-alpha RGBA8 rows.
    pub rgba: Vec<u8>,
}

/// Whether `ch` is normally shown as a coloured picture.
pub fn is_emoji(ch: char) -> bool {
    matches!(u32::from(ch),
        0x1f000..=0x1faff | 0x231a..=0x231b | 0x23e9..=0x23ec | 0x23f0 | 0x23f3 | 0x25fd..=0x25fe
        | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267f | 0x2693 | 0x26a1 | 0x26aa..=0x26ab
        | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26f3 | 0x26f5
        | 0x26fa | 0x26fd | 0x2705 | 0x270a..=0x270b | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755
        | 0x2757 | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55)
}

/// Joiners, variation selectors and skin tones: they only modify a neighbour,
/// which this renderer does not combine, so they take no room.
fn is_invisible(ch: char) -> bool {
    matches!(u32::from(ch), 0x200b..=0x200f | 0x2060..=0x2064 | 0xfe00..=0xfe0f | 0x1f3fb..=0x1f3ff | 0xe0000..=0xe007f)
}

/// Implemented by each platform on top of its own font stack.
pub trait Rasterizer {
    /// Baseline offset from the top of a line, in pixels.
    /// Writes `width * height` coverage bytes (0..=255) into `coverage`, or
    /// three times as many when the metrics say `subpixel`.
    fn rasterize(&mut self, ch: char, px: u16, coverage: &mut Vec<u8>) -> GlyphMetrics;

    /// What the font adds to `left`'s advance when `right` follows it, usually
    /// to bring the two closer.
    fn kerning(&mut self, _left: char, _right: char, _px: u16) -> f32 {
        0.0
    }

    /// Glyphs from now on are drawn `quarters` quarters of a pixel to the right
    /// of the pen, where browsers put them.
    fn set_offset(&mut self, _quarters: u8) {}

    /// The face of the glyphs asked for from now on.
    fn set_font(&mut self, _font: Font) {}

    /// Draws text, prose included, with the first installed of `main` and code
    /// with that of `mono`, each ahead of the rasterizer's own faces. Whether
    /// that changed.
    fn set_families(&mut self, _main: &[String], _mono: &[String]) -> bool {
        false
    }

    /// The coloured form of an emoji, if there is one.
    fn color(&mut self, _ch: char, _px: u16) -> Option<ColorGlyph> {
        None
    }
}

/// A variant of a glyph, computed once on the CPU and cached like any other,
/// so that soft shadows and outlines cost the GPU nothing extra.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GlyphEffect {
    Plain,
    /// Gaussian blur, sigma in quarter pixels.
    Blur(u16),
    /// Outline only, width in quarter pixels.
    Stroke(u16),
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Glyph {
    pub u: u16,
    pub v: u16,
    pub w: u16,
    pub h: u16,
    pub left: i16,
    pub top: i16,
    pub advance: f32,
    /// Not zero for a coloured glyph: its place in [`Atlas::colors`], plus one.
    pub color: u32,
    /// The atlas holds three texels for each of its `w` pixels.
    pub subpixel: bool,
}

/// A region of the atlas texture waiting to be copied to the GPU.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Upload {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    /// Start of the pixels in [`Atlas::data`].
    pub offset: u32,
}

#[derive(Default)]
pub struct Atlas {
    glyphs: HashMap<u64, Glyph>,
    /// Icons, by source and pixel size.
    vectors: HashMap<(u64, u16, u16), Glyph>,
    kerns: HashMap<(char, char, u16, u8), f32>,
    /// Glyphs asked for by number, from shaped lines.
    numbered: HashMap<(u32, u16, u16, u8), Glyph>,
    x: u16,
    y: u16,
    row_height: u16,
    pub uploads: Vec<Upload>,
    pub data: Vec<u8>,
    /// The face of the text being drawn.
    pub font: Font,
    /// How many times the families have changed: what was measured before a
    /// change no longer holds.
    pub families_changed: u64,
    /// Coloured glyphs, each a small image.
    pub colors: Vec<Image>,
    scratch: Vec<u8>,
    /// Set when a glyph did not fit; the engine then resets and rebuilds.
    pub overflow: bool,
}

impl Atlas {
    /// The adjustment between two characters of a line; none before the first.
    pub fn kerning(&mut self, left: Option<char>, right: char, px: u16, raster: &mut dyn Rasterizer) -> f32 {
        let Some(left) = left else { return 0.0 };
        let font = self.font;
        *self.kerns.entry((left, right, px, font.face_bits() as u8)).or_insert_with(|| {
            raster.set_font(font);
            raster.kerning(left, right, px)
        })
    }

    pub fn glyph(
        &mut self,
        ch: char,
        px: u16,
        effect: GlyphEffect,
        raster: &mut dyn Rasterizer,
    ) -> Glyph {
        self.glyph_at(ch, px, effect, 0, raster)
    }

    /// The glyph as drawn with the pen `quarters` quarters into a pixel.
    pub fn glyph_at(
        &mut self,
        ch: char,
        px: u16,
        effect: GlyphEffect,
        quarters: u8,
        raster: &mut dyn Rasterizer,
    ) -> Glyph {
        // A coloured glyph is a picture, placed on whole pixels.
        let quarters = if is_emoji(ch) { 0 } else { quarters };
        let (tag, amount) = match effect {
            GlyphEffect::Plain => (0, 0),
            GlyphEffect::Blur(v) => (1, v),
            GlyphEffect::Stroke(v) => (2, v),
        };
        // 21 bits of code point, then size, variant, its amount and the face.
        let key = u64::from(ch as u32)
            | u64::from(px) << 21
            | u64::from(amount) << 37
            | tag << 53
            | u64::from(self.font.face_bits()) << 55
            | u64::from(quarters) << 59;
        if let Some(g) = self.glyphs.get(&key) {
            return *g;
        }
        if is_invisible(ch) {
            return Glyph::default();
        }
        raster.set_font(self.font);
        raster.set_offset(quarters);
        if effect == GlyphEffect::Plain && is_emoji(ch) {
            if let Some(c) = raster.color(ch, px) {
                let rgba = c.rgba;
                self.colors.push(Image::rgba(c.width.into(), c.height.into(), move || rgba.clone()));
                let g = Glyph {
                    w: c.width,
                    h: c.height,
                    left: c.left,
                    top: c.top,
                    advance: c.advance,
                    color: self.colors.len() as u32,
                    ..Glyph::default()
                };
                self.glyphs.insert(key, g);
                return g;
            }
        }
        self.scratch.clear();
        let m = raster.rasterize(ch, px, &mut self.scratch);
        let (g, kept) = self.store(m, effect);
        if kept {
            self.glyphs.insert(key, g);
        }
        g
    }

    /// A glyph of a shaped line, drawn with the pen `quarters` quarters into
    /// a pixel.
    pub fn numbered(&mut self, source: &dyn GlyphSource, glyph: u16, px: u16, quarters: u8) -> Glyph {
        let key = (source.id(), glyph, px, quarters);
        if let Some(g) = self.numbered.get(&key) {
            return *g;
        }
        self.scratch.clear();
        let m = source.rasterize(glyph, px, quarters, &mut self.scratch);
        let (g, kept) = self.store(m, GlyphEffect::Plain);
        if kept {
            self.numbered.insert(key, g);
        }
        g
    }

    /// Puts the bitmap in `scratch` into the texture. `false` if there was no
    /// room, so that it is not remembered.
    fn store(&mut self, m: GlyphMetrics, effect: GlyphEffect) -> (Glyph, bool) {
        let mut g = Glyph { left: m.left, top: m.top, advance: m.advance, ..Glyph::default() };
        let (width, height) = (m.width as usize, m.height as usize);
        let mut len = width * height;
        if m.subpixel && len > 0 && self.scratch.len() >= len * 3 {
            if effect == GlyphEffect::Plain {
                len *= 3;
            } else {
                // A blurred or outlined glyph has no use for thirds.
                for i in 0..len {
                    let sum: u16 = self.scratch[i * 3..i * 3 + 3].iter().map(|&v| u16::from(v)).sum();
                    self.scratch[i] = ((sum + 1) / 3) as u8;
                }
                self.scratch.truncate(len);
            }
        }
        let thirds = if m.subpixel && effect == GlyphEffect::Plain { 3 } else { 1 };
        if len > 0 && self.scratch.len() >= len {
            // Room around the bitmap for the effect, plus one clear texel so
            // that filtered sampling under a transform never reads a neighbour.
            let grow = match effect {
                GlyphEffect::Plain => 0,
                GlyphEffect::Blur(sigma) => (f32::from(sigma) * 0.75).ceil() as usize,
                GlyphEffect::Stroke(w) => (f32::from(w) * 0.25).ceil() as usize,
            };
            let border = grow + 1;
            let (w, h) = (width + 2 * border, height + 2 * border);
            // Texels in a row of the atlas.
            let stride = w * thirds;
            let mut pixels = vec![0u8; stride * h];
            let line = width * thirds;
            for row in 0..height {
                let at = (row + border) * stride + border * thirds;
                pixels[at..at + line].copy_from_slice(&self.scratch[row * line..(row + 1) * line]);
            }
            match effect {
                GlyphEffect::Plain => {}
                GlyphEffect::Blur(sigma) => blur(&mut pixels, w, h, f32::from(sigma) * 0.25),
                GlyphEffect::Stroke(v) => outline(&mut pixels, w, h, f32::from(v) * 0.25),
            }
            let Some((u, v)) = self.place(stride as u16, h as u16) else {
                self.overflow = true;
                return (g, false);
            };
            // The instance covers the bitmap without the clear texel.
            (g.u, g.v, g.w, g.h) = (u + thirds as u16, v + 1, w as u16 - 2, h as u16 - 2);
            g.subpixel = thirds == 3;
            g.left -= grow as i16;
            g.top += grow as i16;
            let offset = self.data.len() as u32;
            self.data.extend_from_slice(&pixels);
            self.uploads.push(Upload { x: u, y: v, w: stride as u16, h: h as u16, offset });
        }
        (g, true)
    }

    /// An icon's coverage at `w` by `h` pixels.
    pub fn vector(&mut self, svg: &Svg, w: u16, h: u16) -> Glyph {
        let key = (svg.key(), w, h);
        if let Some(g) = self.vectors.get(&key) {
            return *g;
        }
        let coverage = svg.coverage(w.into(), h.into());
        // One clear texel around, as for glyphs.
        let (across, down) = (usize::from(w) + 2, usize::from(h) + 2);
        let mut pixels = vec![0u8; across * down];
        for (row, line) in coverage.chunks_exact(w.into()).enumerate() {
            let at = (row + 1) * across + 1;
            pixels[at..at + line.len()].copy_from_slice(line);
        }
        let Some((u, v)) = self.place(across as u16, down as u16) else {
            self.overflow = true;
            return Glyph::default();
        };
        let offset = self.data.len() as u32;
        self.data.extend_from_slice(&pixels);
        self.uploads.push(Upload { x: u, y: v, w: across as u16, h: down as u16, offset });
        let g = Glyph { u: u + 1, v: v + 1, w, h, ..Glyph::default() };
        self.vectors.insert(key, g);
        g
    }

    /// Shelf packing with one pixel of spacing.
    fn place(&mut self, w: u16, h: u16) -> Option<(u16, u16)> {
        if w >= ATLAS_SIZE || h >= ATLAS_SIZE {
            return None;
        }
        if self.x + w + 1 > ATLAS_SIZE {
            self.x = 0;
            self.y = self.y.saturating_add(self.row_height);
            self.row_height = 0;
        }
        if self.y.saturating_add(h + 1) > ATLAS_SIZE {
            return None;
        }
        let at = (self.x, self.y);
        self.x += w + 1;
        self.row_height = self.row_height.max(h + 1);
        Some(at)
    }

    /// Called once the backend has copied the pending regions to the GPU.
    pub fn uploads_done(&mut self) {
        self.uploads.clear();
        self.data.clear();
    }

    pub fn reset(&mut self) {
        self.glyphs.clear();
        self.vectors.clear();
        self.kerns.clear();
        self.numbered.clear();
        self.colors.clear();
        self.uploads_done();
        self.x = 0;
        self.y = 0;
        self.row_height = 0;
        self.overflow = false;
    }

    pub fn shrink(&mut self) {
        self.data.shrink_to_fit();
        self.uploads.shrink_to_fit();
        self.scratch = Vec::new();
    }
}

/// Separable Gaussian blur of a coverage bitmap.
fn blur(pixels: &mut [u8], w: usize, h: usize, sigma: f32) {
    let radius = (sigma * 3.0).ceil() as isize;
    let mut kernel: Vec<f32> =
        (-radius..=radius).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= total);
    let mut pass = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            pass[y * w + x] = kernel
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let at = x as isize + i as isize - radius;
                    if at >= 0 && at < w as isize { k * f32::from(pixels[y * w + at as usize]) } else { 0.0 }
                })
                .sum();
        }
    }
    for y in 0..h {
        for x in 0..w {
            let value: f32 = kernel
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let at = y as isize + i as isize - radius;
                    if at >= 0 && at < h as isize { k * pass[at as usize * w + x] } else { 0.0 }
                })
                .sum();
            pixels[y * w + x] = value.round().min(255.0) as u8;
        }
    }
}

/// Grows the coverage by `width` pixels, then removes the original shape.
fn outline(pixels: &mut [u8], w: usize, h: usize, width: f32) {
    let original = pixels.to_vec();
    let reach = width.ceil() as isize + 1;
    for y in 0..h as isize {
        for x in 0..w as isize {
            let mut grown = 0.0f32;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (sx, sy) = (x + dx, y + dy);
                    if sx < 0 || sy < 0 || sx >= w as isize || sy >= h as isize {
                        continue;
                    }
                    let near = (width + 1.0 - ((dx * dx + dy * dy) as f32).sqrt()).clamp(0.0, 1.0);
                    grown = grown.max(f32::from(original[sy as usize * w + sx as usize]) * near);
                }
            }
            let at = y as usize * w + x as usize;
            pixels[at] = (grown - f32::from(original[at])).max(0.0).round() as u8;
        }
    }
}
