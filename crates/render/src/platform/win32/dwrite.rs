//! Glyph coverage from DirectWrite, for a face GDI has selected: the two number
//! their glyphs alike, so choosing fonts stays with GDI.

use super::ffi::*;
use super::sfnt;
use std::ffi::c_void;
use std::ptr::null;

const IID_IDWRITE_FONT_FACE1: GUID = guid(0xa71efdb4_9fdb_4838_ad90_cfc3be8c3daf);
const IID_IDWRITE_FACTORY2: GUID = guid(0x0439fc60_ca44_4994_8dee_3a9af7b732ec);
/// Smoothed across only: with horizontal strokes on whole pixels, the sharpest
/// for small text.
const NATURAL: u32 = 4;
/// `DWRITE_FONT_SIMULATIONS_OBLIQUE`.
const OBLIQUE: u32 = 2;
/// How far browsers lean a font over for italic, per pixel of height.
const SKEW: f32 = 0.25;
/// Smoothed both ways, so that the curves of large text do not step.
const NATURAL_SYMMETRIC: u32 = 5;
/// The largest text drawn the first way by a font that does not say itself.
const SMALL: u16 = 20;
/// Whether horizontal strokes go to whole pixels: they do in small text; large
/// text keeps its designed shape, as in a browser. Widths are never changed.
const GRID_FIT: u32 = 2;
const NO_GRID_FIT: u32 = 1;
const CLEARTYPE: u32 = 0;
const GRAYSCALE: u32 = 1;
/// The largest text drawn with a coverage for each third of a pixel; larger
/// gains nothing from it and takes three times the room in the atlas.
const SHARPENED: u16 = 72;

#[link(name = "dwrite")]
extern "system" {
    fn DWriteCreateFactory(kind: u32, iid: *const GUID, out: *mut Raw) -> HRESULT;
}

#[repr(C)]
pub struct GlyphRun {
    pub face: Raw,
    pub em_size: f32,
    pub count: u32,
    pub indices: *const u16,
    pub advances: *const f32,
    pub offsets: *const c_void,
    pub sideways: i32,
    pub bidi_level: u32,
}

/// `DWRITE_GLYPH_METRICS`, of which only the advance is wanted.
#[repr(C)]
#[derive(Default)]
struct DesignMetrics {
    left_side: i32,
    advance: u32,
    rest: [i32; 5],
}

/// One glyph drawn, rows from the top: a byte of coverage a pixel, or three
/// with `subpixel`.
pub struct Glyph {
    pub width: u16,
    pub height: u16,
    pub left: i16,
    pub top: i16,
    pub advance: f32,
    pub subpixel: bool,
}

pub struct DirectWrite {
    pub(super) factory: Com,
    interop: Com,
}

pub struct FontFace {
    face: Com,
    /// The same face, as the interface that knows its kerning.
    kerned: Option<Com>,
    units_per_em: f32,
    /// The family has no italic, so DirectWrite would slant the upright one.
    pub slanted: bool,
    /// Lean the glyphs over, as a browser does for such a family.
    pub skew: bool,
    /// The font's own table of which sizes to smooth both ways.
    gasp: Vec<u8>,
    /// The font carries instructions for fitting its glyphs to pixels.
    hinted: bool,
}

impl FontFace {
    /// What to add between `left` and `right` at `px` to the em.
    pub fn kerning(&self, left: u16, right: u16, px: u16) -> f32 {
        let Some(face) = &self.kerned else { return 0.0 };
        let glyphs = [left, right];
        let mut adjustments = [0i32; 2];
        unsafe {
            let get: unsafe extern "system" fn(Raw, u32, *const u16, *mut i32) -> HRESULT = face.method(25);
            if get(face.raw(), 2, glyphs.as_ptr(), adjustments.as_mut_ptr()) < 0 {
                return 0.0;
            }
        }
        adjustments[0] as f32 * f32::from(px) / self.units_per_em
    }
}

impl FontFace {
    /// The face a layout drew with, with a reference of its own.
    pub fn retain(raw: Raw) -> Option<FontFace> {
        let face = Com::retain(raw)?;
        unsafe {
            let mut metrics = [0u16; 10];
            let get: unsafe extern "system" fn(Raw, *mut [u16; 10]) = face.method(8);
            get(face.raw(), &mut metrics);
            let gasp = table(&face, *b"gasp");
            let hinted = hinted(&face);
            (metrics[0] > 0).then(|| FontFace {
                face,
                kerned: None,
                units_per_em: f32::from(metrics[0]),
                gasp,
                hinted,
                slanted: false,
                skew: false,
            })
        }
    }
}

/// Whether the font has a program of its own for any size.
unsafe fn hinted(face: &Com) -> bool {
    !table(face, *b"fpgm").is_empty() || !table(face, *b"prep").is_empty()
}

/// A table of the face's font file; empty if it has none.
unsafe fn table(face: &Com, tag: [u8; 4]) -> Vec<u8> {
    type Get = unsafe extern "system" fn(Raw, u32, *mut *const u8, *mut u32, *mut *mut c_void, *mut i32) -> HRESULT;
    let get: Get = face.method(12);
    let (mut data, mut size, mut context, mut exists) = (null::<u8>(), 0u32, std::ptr::null_mut::<c_void>(), 0i32);
    let tag = u32::from_le_bytes(tag);
    if get(face.raw(), tag, &mut data, &mut size, &mut context, &mut exists) < 0 || exists == 0 || data.is_null() {
        return Vec::new();
    }
    let copy = std::slice::from_raw_parts(data, size as usize).to_vec();
    let release: unsafe extern "system" fn(Raw, *mut c_void) = face.method(13);
    release(face.raw(), context);
    copy
}

impl DirectWrite {
    pub fn new() -> Result<DirectWrite, String> {
        unsafe {
            // Shared: the system keeps one cache of font data.
            let factory = Com::create("DWriteCreateFactory", |out| DWriteCreateFactory(0, &IID_IDWRITE_FACTORY2, out))?;
            let get: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT = factory.method(17);
            let interop = Com::create("GetGdiInterop", |out| get(factory.raw(), out))?;
            Ok(DirectWrite { factory, interop })
        }
    }

    /// The face of the font selected into `dc`.
    pub fn face(&self, dc: HANDLE, gasp: Vec<u8>) -> Option<FontFace> {
        unsafe {
            let from: unsafe extern "system" fn(Raw, HANDLE, *mut Raw) -> HRESULT = self.interop.method(6);
            let face = Com::create("CreateFontFaceFromHdc", |out| from(self.interop.raw(), dc, out)).ok()?;
            // Ten 16-bit fields, the first of them the size of the em.
            let mut metrics = [0u16; 10];
            let get: unsafe extern "system" fn(Raw, *mut [u16; 10]) = face.method(8);
            get(face.raw(), &mut metrics);
            let kerned = face.query(&IID_IDWRITE_FONT_FACE1).ok();
            let simulations: unsafe extern "system" fn(Raw) -> u32 = face.method(6);
            let slanted = simulations(face.raw()) & OBLIQUE != 0;
            let hinted = hinted(&face);
            (metrics[0] > 0).then(|| FontFace { face, kerned, units_per_em: f32::from(metrics[0]), gasp, hinted, slanted, skew: false })
        }
    }

    /// Draws `glyph` at `px` to the em, appending its coverage: by thirds of
    /// a pixel if `sharp` and the text is not too large.
    pub fn draw(&self, face: &FontFace, glyph: u16, px: u16, sharp: bool, offset: f32, coverage: &mut Vec<u8>) -> Option<Glyph> {
        let subpixel = sharp && px <= SHARPENED;
        // The two kinds of texture: 0 is a byte a pixel (grayscale comes as
        // that one), 1 is three.
        let (antialias, texture_kind, bytes) = if subpixel { (CLEARTYPE, 1, 3) } else { (GRAYSCALE, 0, 1) };
        unsafe {
            let design: unsafe extern "system" fn(Raw, *const u16, u32, *mut DesignMetrics, i32) -> HRESULT =
                face.face.method(10);
            let mut metrics = DesignMetrics::default();
            if design(face.face.raw(), &glyph, 1, &mut metrics, 0) < 0 {
                return None;
            }
            let designed = metrics.advance as f32 * f32::from(px) / face.units_per_em;
            // Text placed by thirds of a pixel keeps its designed spacing;
            // whole pixels otherwise, so that a pair of letters is always the
            // same distance apart.
            let advance = designed;
            let mut out = Glyph { width: 0, height: 0, left: 0, top: 0, advance, subpixel: false };

            let no_advance = 0.0f32;
            let run = GlyphRun {
                face: face.face.raw(),
                em_size: px.into(),
                count: 1,
                indices: &glyph,
                advances: &no_advance,
                offsets: null(),
                sideways: 0,
                bidi_level: 0,
            };
            // IDWriteFactory2's, the one that offers grayscale.
            type Analyse = unsafe extern "system" fn(Raw, *const GlyphRun, *const c_void, u32, u32, u32, u32, f32, f32, *mut Raw) -> HRESULT;
            let analyse: Analyse = self.factory.method(30);
            // The two sizes browsers draw differently, and these match them.
            let both_ways = sfnt::smooths_both_ways(&face.gasp, px).unwrap_or(px > SMALL);
            // A font without hinting of its own, as Noto Sans SC, cannot be
            // kept to whole rows: strokes a pixel apart land on one row and
            // the glyph fills in. It keeps its shape, smoothed both ways.
            let whole_rows = face.hinted && !both_ways;
            let (mode, grid) = if whole_rows { (NATURAL, GRID_FIT) } else { (NATURAL_SYMMETRIC, NO_GRID_FIT) };
            // The rows of a DWRITE_MATRIX, then its offset.
            let lean = [1.0f32, 0.0, -SKEW, 1.0, 0.0, 0.0];
            let transform = if face.skew { lean.as_ptr().cast() } else { null() };
            let analysis = Com::create("CreateGlyphRunAnalysis", |to| {
                analyse(self.factory.raw(), &run, transform, mode, 0, grid, antialias, offset, 0.0, to)
            })
            .ok()?;
            let bounds: unsafe extern "system" fn(Raw, u32, *mut RECT) -> HRESULT = analysis.method(3);
            let mut area = RECT::default();
            if bounds(analysis.raw(), texture_kind, &mut area) < 0 {
                return None;
            }
            let (w, h) = ((area.right - area.left).max(0), (area.bottom - area.top).max(0));
            if w == 0 || h == 0 {
                return Some(out); // blank, e.g. a space
            }
            let start = coverage.len();
            coverage.resize(start + (w * h * bytes) as usize, 0);
            let texture: unsafe extern "system" fn(Raw, u32, *const RECT, *mut u8, u32) -> HRESULT = analysis.method(4);
            if texture(analysis.raw(), texture_kind, &area, coverage[start..].as_mut_ptr(), (w * h * bytes) as u32) < 0 {
                coverage.truncate(start);
                return Some(out);
            }
            (out.width, out.height, out.subpixel) = (w as u16, h as u16, subpixel);
            // `top` is how far above the baseline the first row lies.
            (out.left, out.top) = (area.left as i16, (-area.top) as i16);
            Some(out)
        }
    }
}
