//! Fonts from GDI, which chooses them, and glyphs from DirectWrite, which
//! draws them. The font file is mapped by the system and shared between
//! processes, so CJK text costs no private memory for font data. A character
//! the main face lacks is taken from the first system face that has it, and
//! emoji are painted from their colour layers.

use super::dwrite::{DirectWrite, FontFace, Glyph};
use super::ffi::*;
use super::sfnt;
use crate::atlas::{is_emoji, ColorGlyph, Font, GlyphMetrics, Rasterizer};
use std::collections::HashMap;
use std::ptr::null_mut;

const GDI_ERROR: u32 = u32::MAX;

const EMOJI: &str = "Segoe UI Emoji";
/// Tried in order for what the main face has no glyph for. All ship with
/// Windows.
const FALLBACKS: [&str; 9] = [
    "Microsoft YaHei UI",
    "Segoe UI Symbol",
    EMOJI,
    "Malgun Gothic",
    "Yu Gothic UI",
    "Nirmala UI",
    "Leelawadee UI",
    "Ebrima",
    "SimSun-ExtB",
];

/// The proportional face.
const SANS: &str = "Segoe UI";
/// Stands in for the main face when code is drawn.
const MONO: &str = "Cascadia Mono";
/// What code tries before the system's fallbacks, where installed: small
/// Chinese keeps its strokes apart better in these than in the system's face.
const CODE_FALLBACKS: [&str; 2] = ["Noto Sans SC", "DengXian"];
/// Takes the place of a face this system does not have.
const PLAIN_MONO: &str = "Consolas";

struct Face {
    name: Vec<u16>,
    /// By size and face bits.
    fonts: HashMap<(u16, u8), HANDLE>,
    /// Loaded the first time it is needed.
    cmap: Option<Vec<u8>>,
}

impl Face {
    fn new(name: &str) -> Face {
        Face { name: wide(name), fonts: HashMap::new(), cmap: None }
    }
}

pub struct GdiRasterizer {
    dc: HANDLE,
    /// The main faces first, then the fallbacks, then the installed code
    /// fallbacks, then the proportional face and the monospaced ones.
    faces: Vec<Face>,
    /// How many main faces there are, and where the monospaced ones start.
    main: usize,
    mono: usize,
    /// The face it was made with, and the families set since.
    base: String,
    families: (Vec<String>, Vec<String>),
    font: Font,
    /// Quarters of a pixel to the right that glyphs are drawn.
    quarters: u8,
    /// `None` if the system would not start it; text is then blank.
    writer: Option<DirectWrite>,
    /// The font in the device context, and the face of each one drawn with.
    selected: HANDLE,
    /// The face and size last selected.
    current: (usize, u16),
    outlines: HashMap<HANDLE, FontFace>,
    /// Which face and glyph each character resolved to. Glyph numbers differ
    /// between the weights of a family, so each style is looked up for itself.
    found: HashMap<(char, u8), (usize, u16)>,
    colors: Option<(Vec<u8>, Vec<u8>)>,
}

impl GdiRasterizer {
    pub fn new(face: &str) -> Self {
        Self::with_families(face, &[], &[])
    }

    fn with_families(face: &str, main: &[String], mono: &[String]) -> Self {
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        let present = |name: &'static str| if installed(dc, name) { name } else { PLAIN_MONO };
        let own = if face == MONO { present(MONO) } else { face };
        let here = |names: &[String]| -> Vec<Face> {
            names.iter().filter(|name| installed(dc, name)).map(|name| Face::new(name)).collect()
        };
        let code = CODE_FALLBACKS.into_iter().filter(|name| installed(dc, name));
        let mut faces = here(main);
        faces.push(Face::new(own));
        let leading = faces.len();
        faces.extend(FALLBACKS.into_iter().chain(code).chain([present(SANS)]).map(Face::new));
        let monospaced = faces.len();
        faces.extend(here(mono));
        if faces.len() == monospaced {
            faces.push(Face::new(present(MONO)));
        }
        GdiRasterizer {
            dc,
            faces,
            main: leading,
            mono: monospaced,
            base: face.to_owned(),
            families: (main.to_vec(), mono.to_vec()),
            font: Font::default(),
            quarters: 0,
            writer: DirectWrite::new().map_err(|e| eprintln!("render: {e}")).ok(),
            selected: null_mut(),
            current: (0, 0),
            outlines: HashMap::new(),
            found: HashMap::new(),
            colors: None,
        }
    }

    fn select(&mut self, face: usize, px: u16) {
        self.select_style(face, px, self.font.face_bits());
    }

    fn select_style(&mut self, face: usize, px: u16, bits: u8) {
        self.current = (face, px);
        let face = &mut self.faces[face];
        let name = face.name.as_ptr();
        let font = *face.fonts.entry((px, bits)).or_insert_with(|| unsafe {
            // Negative height asks for that em size in pixels.
            let weight = if bits & 1 != 0 { 700 } else { 400 };
            let italic = u32::from(bits & 2 != 0);
            CreateFontW(-i32::from(px), 0, 0, 0, weight, italic, 0, 0, 1, 4, 0, 4, 0, name)
        });
        self.selected = font;
        unsafe {
            SelectObject(self.dc, font);
        }
    }

    /// A table of the selected font; empty if it has none.
    fn table(&self, tag: &[u8; 4]) -> Vec<u8> {
        let tag = u32::from_le_bytes(*tag);
        unsafe {
            let size = GetFontData(self.dc, tag, 0, null_mut(), 0);
            if size == GDI_ERROR {
                return Vec::new();
            }
            let mut data = vec![0u8; size as usize];
            if GetFontData(self.dc, tag, 0, data.as_mut_ptr().cast(), size) == GDI_ERROR {
                data.clear();
            }
            data
        }
    }

    /// The glyph of `ch` in that face.
    fn lookup(&mut self, face: usize, ch: char, px: u16) -> Option<u16> {
        self.select(face, px);
        let code = u32::from(ch);
        if code <= 0xffff {
            let unit = [code as u16];
            let mut glyph = [0xffffu16];
            unsafe {
                GetGlyphIndicesW(self.dc, unit.as_ptr(), 1, glyph.as_mut_ptr(), 1);
            }
            return (glyph[0] != 0xffff).then_some(glyph[0]);
        }
        if self.faces[face].cmap.is_none() {
            let cmap = self.table(b"cmap");
            self.faces[face].cmap = Some(cmap);
        }
        sfnt::glyph_index(self.faces[face].cmap.as_deref()?, code)
    }

    /// Face and glyph for `ch`. Glyph 0 of the main face, its "missing" box, if
    /// no face has it.
    fn resolve(&mut self, ch: char, px: u16) -> (usize, u16) {
        let (mono, sans, style) = (self.font.mono, self.font.sans, self.font.face_bits());
        if let Some(&found) = self.found.get(&(ch, style)) {
            return found;
        }
        // Pictures belong to the emoji face even if the symbol face has an
        // outline for them.
        let emoji_first = is_emoji(ch);
        let emoji = self.main + FALLBACKS.iter().position(|&f| f == EMOJI).unwrap_or(0);
        let found = emoji_first
            .then(|| self.lookup(emoji, ch, px).map(|g| (emoji, g)))
            .flatten()
            .or_else(|| {
                // The monospaced face first for code and the proportional one
                // for prose, never otherwise.
                let sans_face = self.mono - 1;
                // Families given for the words are for prose as well.
                let prose = sans && !mono && self.families.0.is_empty();
                let fallbacks = self.main..self.main + FALLBACKS.len();
                let monospaced = if mono { self.mono..self.faces.len() } else { 0..0 };
                // Prose keeps to the system's order; the rest tries the code
                // fallbacks right after the main faces.
                let early = if prose { 0..0 } else { fallbacks.end..sans_face };
                monospaced
                    .chain(prose.then_some(sans_face))
                    .chain(0..self.main)
                    .chain(early)
                    .chain(fallbacks)
                    .find_map(|face| self.lookup(face, ch, px).map(|g| (face, g)))
            })
            .unwrap_or((0, 0));
        self.found.insert((ch, style), found);
        found
    }

    /// The selected font as DirectWrite sees it.
    fn outlines(&mut self) -> Option<&FontFace> {
        if !self.outlines.contains_key(&self.selected) {
            let gasp = self.table(b"gasp");
            let mut face = self.writer.as_ref()?.face(self.dc, gasp)?;
            if face.slanted {
                // Lean the upright face over ourselves, as browsers do.
                let ((at, px), bits) = (self.current, self.font.face_bits());
                self.select_style(at, px, bits & !2);
                let gasp = self.table(b"gasp");
                let upright = self.writer.as_ref()?.face(self.dc, gasp);
                self.select_style(at, px, bits);
                face = upright?;
                face.skew = true;
            }
            self.outlines.insert(self.selected, face);
        }
        self.outlines.get(&self.selected)
    }

    /// Coverage of one glyph of the selected face, appended to `coverage`.
    fn outline(&mut self, glyph: u16, px: u16, sharp: bool, coverage: &mut Vec<u8>) -> Option<GlyphMetrics> {
        self.outlines()?;
        let g = self.writer.as_ref()?.draw(&self.outlines[&self.selected], glyph, px, sharp, f32::from(self.quarters) * 0.25, coverage)?;
        let Glyph { width, height, left, top, advance, subpixel } = g;
        Some(GlyphMetrics { width, height, left, top, advance, subpixel })
    }
}

/// Whether GDI has a face of this name rather than a substitute for it.
fn installed(dc: HANDLE, name: &str) -> bool {
    let wanted = wide(name);
    unsafe {
        let font = CreateFontW(-12, 0, 0, 0, 400, 0, 0, 0, 1, 4, 0, 4, 0, wanted.as_ptr());
        let before = SelectObject(dc, font);
        let mut got = [0u16; 64];
        let length = GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
        SelectObject(dc, before);
        DeleteObject(font);
        // A name typed by hand need not match in case.
        usize::try_from(length)
            .is_ok_and(|n| n > 0 && String::from_utf16_lossy(&got[..n - 1]).eq_ignore_ascii_case(name))
    }
}

impl Rasterizer for GdiRasterizer {
    fn kerning(&mut self, left: char, right: char, px: u16) -> f32 {
        let (face, a) = self.resolve(left, px);
        let (other, b) = self.resolve(right, px);
        if face != other {
            return 0.0;
        }
        self.select(face, px);
        self.outlines().map_or(0.0, |font| font.kerning(a, b, px))
    }

    fn set_offset(&mut self, quarters: u8) {
        self.quarters = quarters;
    }

    fn set_font(&mut self, font: Font) {
        self.font = font;
    }

    fn set_families(&mut self, main: &[String], mono: &[String]) -> bool {
        if self.families.0 == main && self.families.1 == mono {
            return false;
        }
        // Everything found so far was found in the faces being let go.
        *self = Self::with_families(&self.base, main, mono);
        true
    }

    fn rasterize(&mut self, ch: char, px: u16, coverage: &mut Vec<u8>) -> GlyphMetrics {
        let (face, glyph) = self.resolve(ch, px);
        self.select(face, px);
        let missing = GlyphMetrics { advance: f32::from(px) * 0.5, ..Default::default() };
        self.outline(glyph, px, true, coverage).unwrap_or(missing)
    }

    fn color(&mut self, ch: char, px: u16) -> Option<ColorGlyph> {
        let (face, glyph) = self.resolve(ch, px);
        if FALLBACKS.get(face.wrapping_sub(self.main)) != Some(&EMOJI) {
            return None;
        }
        self.select(face, px);
        if self.colors.is_none() {
            self.colors = Some((self.table(b"COLR"), self.table(b"CPAL")));
        }
        let (colr, cpal) = self.colors.as_ref()?;
        let layers: Vec<(u16, [u8; 4])> = sfnt::color_layers(colr, glyph)?
            .into_iter()
            // 0xFFFF stands for the text colour; a middle grey shows on both
            // light and dark.
            .map(|(g, entry)| (g, sfnt::palette_color(cpal, entry).unwrap_or([128, 128, 128, 255])))
            .collect();
        let advance = self.outline(glyph, px, false, &mut Vec::new())?.advance;
        let drawn: Vec<(GlyphMetrics, Vec<u8>, [u8; 4])> = layers
            .into_iter()
            .filter_map(|(g, color)| {
                let mut coverage = Vec::new();
                let m = self.outline(g, px, false, &mut coverage)?;
                (m.width > 0).then_some((m, coverage, color))
            })
            .collect();
        // The box holding every layer.
        let left = drawn.iter().map(|d| i32::from(d.0.left)).min()?;
        let top = drawn.iter().map(|d| i32::from(d.0.top)).max()?;
        let right = drawn.iter().map(|d| i32::from(d.0.left) + i32::from(d.0.width)).max()?;
        let bottom = drawn.iter().map(|d| i32::from(d.0.top) - i32::from(d.0.height)).min()?;
        let (width, height) = ((right - left) as usize, (top - bottom) as usize);
        // Premultiplied while the layers are laid over one another.
        let mut pixels = vec![[0.0f32; 4]; width * height];
        for (m, coverage, color) in &drawn {
            let (dx, dy) = ((i32::from(m.left) - left) as usize, (top - i32::from(m.top)) as usize);
            for row in 0..usize::from(m.height) {
                for col in 0..usize::from(m.width) {
                    let alpha = f32::from(coverage[row * usize::from(m.width) + col]) / 255.0 * f32::from(color[3]) / 255.0;
                    let pixel = &mut pixels[(row + dy) * width + col + dx];
                    for i in 0..3 {
                        pixel[i] = f32::from(color[i]) * alpha + pixel[i] * (1.0 - alpha);
                    }
                    pixel[3] = alpha + pixel[3] * (1.0 - alpha);
                }
            }
        }
        let rgba = pixels
            .iter()
            .flat_map(|p| {
                let back = |v: f32| if p[3] > 0.0 { (v / p[3]).round().min(255.0) as u8 } else { 0 };
                [back(p[0]), back(p[1]), back(p[2]), (p[3] * 255.0).round() as u8]
            })
            .collect();
        Some(ColorGlyph {
            width: width as u16,
            height: height as u16,
            left: left as i16,
            top: top as i16,
            advance,
            rgba,
        })
    }
}

impl Drop for GdiRasterizer {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            for &font in self.faces.iter().flat_map(|f| f.fonts.values()) {
                DeleteObject(font);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::{Atlas, GlyphEffect};

    fn raster() -> GdiRasterizer {
        GdiRasterizer::new("Microsoft YaHei UI")
    }

    fn inked(r: &mut GdiRasterizer, ch: char) -> usize {
        let mut coverage = Vec::new();
        r.rasterize(ch, 32, &mut coverage);
        coverage.iter().filter(|&&v| v > 0).count()
    }

    fn drawn(r: &mut GdiRasterizer, font: Font, ch: char) -> (GlyphMetrics, Vec<u8>) {
        r.set_font(font);
        let mut coverage = Vec::new();
        let m = r.rasterize(ch, 32, &mut coverage);
        r.set_font(Font::default());
        (m, coverage)
    }

    #[test]
    fn prose_takes_the_families_once_they_are_set() {
        let mut r = raster();
        let both = |r: &mut GdiRasterizer| [Font::default(), Font::SANS].map(|font| drawn(r, font, 'a').1);
        let [words, prose] = both(&mut r);
        assert_ne!(words, prose);
        assert!(r.set_families(&["Consolas".to_owned()], &[]));
        let [words, prose] = both(&mut r);
        assert_eq!(words, prose);
    }

    #[test]
    fn pairs_the_font_kerns_come_closer() {
        let mut r = raster();
        assert!(r.kerning('T', 'y', 40) < -1.0);
        assert_eq!(r.kerning('B', 'u', 40), 0.0);
        assert_eq!(r.kerning('T', '中', 40), 0.0, "two faces");
    }

    #[test]
    fn text_is_covered_by_thirds_of_a_pixel_until_it_is_large() {
        let mut r = raster();
        for (px, thirds) in [(14, 3), (40, 3), (100, 1)] {
            let mut coverage = Vec::new();
            let m = r.rasterize('中', px, &mut coverage);
            assert_eq!(m.subpixel, thirds == 3, "{px}px");
            assert_eq!(coverage.len(), usize::from(m.width) * usize::from(m.height) * thirds);
        }
    }

    #[test]
    fn a_glyph_moved_a_quarter_of_a_pixel_is_drawn_anew() {
        let mut r = raster();
        let here = drawn(&mut r, Font::default(), 'l').1;
        r.set_offset(1);
        assert_ne!(drawn(&mut r, Font::default(), 'l').1, here);
        r.set_offset(0);
        assert_eq!(drawn(&mut r, Font::default(), 'l').1, here);
    }

    #[test]
    fn goal_a03_weight_slant_and_monospace_change_the_glyphs() {
        let mut r = raster();
        let weight = |d: &(GlyphMetrics, Vec<u8>)| d.1.iter().map(|&v| u32::from(v)).sum::<u32>();
        for ch in ['H', 'a', '中'] {
            let plain = drawn(&mut r, Font::default(), ch);
            let bold = drawn(&mut r, Font::BOLD, ch);
            let italic = drawn(&mut r, Font::ITALIC, ch);
            assert!(weight(&bold) * 10 > weight(&plain) * 11, "{ch}: bold is heavier");
            assert_ne!(italic.1, plain.1, "{ch}: italic leans");
        }
        let advance = |r: &mut GdiRasterizer, font, ch| drawn(r, font, ch).0.advance;
        assert!(advance(&mut r, Font::default(), 'i') < advance(&mut r, Font::default(), 'W'));
        assert_eq!(advance(&mut r, Font::MONO, 'i'), advance(&mut r, Font::MONO, 'W'));
        assert!(inked(&mut r, '中') > 8);
        r.set_font(Font::MONO);
        assert!(inked(&mut r, '中') > 8, "code keeps Chinese");
    }

    #[test]
    fn goal_a03_one_style_does_not_disturb_another() {
        let text = "笑税的故事国王计划玩笑合计abc";
        for first in [Font::BOLD, Font::ITALIC, Font::MONO] {
            let mut fresh = raster();
            let mut used = raster();
            for ch in text.chars() {
                drawn(&mut used, first, ch);
            }
            for ch in text.chars() {
                let same = drawn(&mut fresh, Font::default(), ch).1 == drawn(&mut used, Font::default(), ch).1;
                assert!(same, "{ch} changed after being drawn as {first:?}");
            }
        }
    }

    #[test]
    fn goal_a02_fallback_covers_scripts_and_symbols() {
        let mut r = raster();
        // Chinese from the main face; the rest from others.
        for ch in ['中', '⇧', '⌥', '⌃', '⌘', '한', 'あ', 'ไ', 'क', '𠀋'] {
            assert!(inked(&mut r, ch) > 8, "{ch} draws nothing");
            assert_ne!(r.resolve(ch, 32), (0, 0), "{ch} falls to the missing box");
        }
        assert_eq!(r.resolve('中', 32).0, 0);
        assert_ne!(r.resolve('⇧', 32).0, 0, "a fallback face");
    }

    #[test]
    fn goal_a02_emoji_are_in_colour() {
        let mut r = raster();
        for ch in ['😀', '👍', '🎉', '✅', '🌍'] {
            let g = r.color(ch, 48).unwrap_or_else(|| panic!("no colour glyph for {ch}"));
            assert_eq!(g.rgba.len(), usize::from(g.width) * usize::from(g.height) * 4);
            assert!(g.width >= 24 && g.height >= 24, "{ch}: {}x{}", g.width, g.height);
            let hues: std::collections::HashSet<[u8; 3]> = g
                .rgba
                .chunks(4)
                .filter(|p| p[3] == 255)
                .map(|p| [p[0] / 64, p[1] / 64, p[2] / 64])
                .collect();
            assert!(hues.len() >= 2, "{ch} has one colour only");
        }
        assert!(r.color('中', 48).is_none());
    }

    #[test]
    fn goal_a02_atlas_keeps_colour_glyphs_as_images() {
        let mut r = raster();
        let mut atlas = Atlas::default();
        let face = atlas.glyph('😀', 32, GlyphEffect::Plain, &mut r);
        assert!(face.color > 0 && face.advance > 16.0);
        assert_eq!(atlas.glyph('😀', 32, GlyphEffect::Plain, &mut r).color, face.color, "made once");
        assert_eq!(atlas.colors.len(), 1);
        assert!(atlas.uploads.is_empty(), "it takes no room in the coverage texture");
        let selector = atlas.glyph('\u{fe0f}', 32, GlyphEffect::Plain, &mut r);
        assert_eq!((selector.w, selector.advance), (0, 0.0), "invisible");
        assert!(is_emoji('✅') && !is_emoji('中') && !is_emoji('A'));
    }
}
