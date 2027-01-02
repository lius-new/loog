//! Lines shaped by DirectWrite: ligatures, kerning, bidirectional text and
//! font fallback come from the system. The layout is asked to draw itself into
//! a collector, which keeps the glyph runs instead of painting them.

use super::dwrite::{DirectWrite, FontFace, GlyphRun};
use super::ffi::*;
use crate::atlas::{is_emoji, GlyphMetrics};
use crate::line::{GlyphSource, Line, ShapedGlyph};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use unicode_segmentation::UnicodeSegmentation;

const IID_IDWRITE_TEXT_FORMAT1: GUID = guid(0x5f174b49_0d8b_4cfb_8bca_f1cce9d06c67);
/// A longer line is shaped only this far, so that one huge line cannot stall a frame.
pub const MAX_LINE_BYTES: usize = 20_000;

const IID_IUNKNOWN: GUID = guid(0x00000000_0000_0000_c000_000000000046);
const IID_PIXEL_SNAPPING: GUID = guid(0xeaf3a2da_ecf4_4d24_b644_b34f6842024b);
const IID_TEXT_RENDERER: GUID = guid(0xef8a8135_5cc6_45fe_8825_c5a0724eb819);
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
const NO_WRAP: u32 = 1;
const STRETCH_NORMAL: u32 = 5;

struct Face {
    id: u32,
    raw: Raw,
    font: FontFace,
    writer: Rc<DirectWrite>,
}

impl GlyphSource for Face {
    fn id(&self) -> u32 {
        self.id
    }

    fn rasterize(&self, glyph: u16, px: u16, quarters: u8, coverage: &mut Vec<u8>) -> GlyphMetrics {
        let offset = f32::from(quarters) * 0.25;
        match self.writer.draw(&self.font, glyph, px, true, offset, coverage) {
            Some(g) => GlyphMetrics {
                width: g.width,
                height: g.height,
                left: g.left,
                top: g.top,
                advance: g.advance,
                subpixel: g.subpixel,
            },
            None => GlyphMetrics::default(),
        }
    }
}

/// The format of one size, with the width of a column in it.
struct Format {
    format: Com,
    column: f32,
}

pub struct TextShaper {
    writer: Rc<DirectWrite>,
    family: Vec<u16>,
    locale: Vec<u16>,
    tab_columns: u32,
    formats: HashMap<u16, Format>,
    faces: Vec<Rc<Face>>,
    weight: u32,
    /// Where a character the family lacks is taken from: the rest of the
    /// stack in order, then what the system would use.
    fallback: Option<Com>,
}

impl TextShaper {
    /// The same family at `weight`: 400 is regular, 700 bold.
    pub fn weighted(mut self, weight: u16) -> TextShaper {
        self.weight = weight.into();
        self.formats.clear();
        self
    }

    /// The same family in its bold face, or heavier where the weight already is.
    pub fn bold(self) -> TextShaper {
        let weight = self.weight.max(700);
        self.weighted(weight as u16)
    }

    /// Uses the first of `families` that is installed.
    pub fn new(families: &[&str], tab_columns: u32) -> Result<TextShaper, String> {
        let writer = Rc::new(DirectWrite::new()?);
        let mut installed = families.iter().map(|name| wide(name)).filter(|name| writer.has_family(name));
        let family = installed.next().unwrap_or_else(|| wide("Consolas"));
        let fallback = writer.fallback(&installed.collect::<Vec<_>>()).ok();
        let mut locale = vec![0u16; 85];
        if unsafe { GetUserDefaultLocaleName(locale.as_mut_ptr(), locale.len() as i32) } == 0 {
            locale = wide("en-us");
        }
        Ok(TextShaper {
            writer,
            family,
            locale,
            tab_columns: tab_columns.max(1),
            formats: HashMap::new(),
            faces: Vec::new(),
            weight: 400,
            fallback,
        })
    }

    /// The width of one column, a digit, at `px` to the em.
    pub fn column(&mut self, px: u16) -> f32 {
        self.format(px).map_or(f32::from(px) * 0.6, |format| format.column)
    }

    /// Shapes one line, which holds no line break.
    pub fn shape(&mut self, text: &str, px: u16) -> Line {
        let mut end = text.len().min(MAX_LINE_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let text = &text[..end];
        let empty = Line { px, carets: vec![(0, 0.0)], ..Line::default() };
        if text.is_empty() {
            return empty;
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        let Some(format) = self.format(px).map(|f| f.format.raw()) else { return empty };
        let Ok(layout) = self.writer.layout(&units, format) else { return empty };
        let mut sink = Sink::default();
        unsafe {
            let draw: unsafe extern "system" fn(Raw, *mut c_void, *mut Renderer, f32, f32) -> HRESULT =
                layout.method(58);
            let mut renderer = Renderer { vtable: &VTABLE, baseline: line_baseline(&layout), sink: &mut sink };
            draw(layout.raw(), std::ptr::null_mut(), &mut renderer, 0.0, 0.0);
        }
        let mut glyphs = Vec::with_capacity(sink.glyphs.len());
        for g in &sink.glyphs {
            if let Some(face) = self.face(g.face) {
                glyphs.push(ShapedGlyph { face, glyph: g.glyph, x: g.x, y: g.y, advance: g.advance });
            }
        }
        let (mut carets, width) = carets(&layout, text, units.len());
        if sink.right_to_left.get() {
            // Widths added in reading order do not say where a character is.
            for caret in &mut carets {
                caret.1 = hit_position(&layout, text, caret.0, units.len());
            }
        }
        Line { px, glyphs, emoji: sink.emoji, carets, width }
    }

    fn format(&mut self, px: u16) -> Option<&Format> {
        if !self.formats.contains_key(&px) {
            let format = self.writer.format(&self.family, &self.locale, px, self.weight).ok()?;
            // Without it the system's choice stands.
            if let (Some(fallback), Ok(extended)) = (&self.fallback, format.query(&IID_IDWRITE_TEXT_FORMAT1)) {
                unsafe {
                    let set: unsafe extern "system" fn(Raw, Raw) -> HRESULT = extended.method(34);
                    set(extended.raw(), fallback.raw());
                }
            }
            let zero: Vec<u16> = "0".encode_utf16().collect();
            let column = self
                .writer
                .layout(&zero, format.raw())
                .ok()
                .map_or(f32::from(px) * 0.6, |layout| carets(&layout, "0", 1).1);
            unsafe {
                let tabs: unsafe extern "system" fn(Raw, f32) -> HRESULT = format.method(8);
                tabs(format.raw(), column * self.tab_columns as f32);
            }
            self.formats.insert(px, Format { format, column });
        }
        self.formats.get(&px)
    }

    /// The face DirectWrite drew with, kept so that its glyphs can be drawn later.
    fn face(&mut self, raw: Raw) -> Option<Rc<dyn GlyphSource>> {
        if let Some(face) = self.faces.iter().find(|face| face.raw == raw) {
            return Some(face.clone());
        }
        // The reference `FontFace` holds keeps `raw` the address of this face.
        let font = FontFace::retain(raw)?;
        // Glyphs are cached by this number, so no two faces may share one, whichever
        // shaper made them. Zero is not used, so that an id never looks unset.
        static FACES: AtomicU32 = AtomicU32::new(1);
        let face = Rc::new(Face {
            id: FACES.fetch_add(1, Ordering::Relaxed),
            raw,
            font,
            writer: self.writer.clone(),
        });
        self.faces.push(face.clone());
        Some(face)
    }
}

impl DirectWrite {
    fn has_family(&self, name: &[u16]) -> bool {
        unsafe {
            let system: unsafe extern "system" fn(Raw, *mut Raw, i32) -> HRESULT = self.factory.method(3);
            let Ok(collection) = Com::create("GetSystemFontCollection", |out| system(self.factory.raw(), out, 0))
            else {
                return false;
            };
            let find: unsafe extern "system" fn(Raw, *const u16, *mut u32, *mut i32) -> HRESULT = collection.method(5);
            let (mut index, mut exists) = (0u32, 0i32);
            find(collection.raw(), name.as_ptr(), &mut index, &mut exists) >= 0 && exists != 0
        }
    }

    fn format(&self, family: &[u16], locale: &[u16], px: u16, weight: u32) -> Result<Com, String> {
        unsafe {
            type Create = unsafe extern "system" fn(
                Raw,
                *const u16,
                Raw,
                u32,
                u32,
                u32,
                f32,
                *const u16,
                *mut Raw,
            ) -> HRESULT;
            let create: Create = self.factory.method(15);
            let format = Com::create("CreateTextFormat", |out| {
                create(
                    self.factory.raw(),
                    family.as_ptr(),
                    std::ptr::null_mut(),
                    weight,
                    0,
                    STRETCH_NORMAL,
                    px.into(),
                    locale.as_ptr(),
                    out,
                )
            })?;
            let wrapping: unsafe extern "system" fn(Raw, u32) -> HRESULT = format.method(5);
            wrapping(format.raw(), NO_WRAP);
            Ok(format)
        }
    }

    /// A fallback that tries `families` for text before the system's own.
    /// Pictures are left to the system, which has the colour face.
    fn fallback(&self, families: &[Vec<u16>]) -> Result<Com, String> {
        const TEXT: [[u32; 2]; 3] = [[0, 0x1FFF], [0x2E80, 0xFFEF], [0x20000, 0x3FFFF]];
        unsafe {
            let create: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT = self.factory.method(27);
            let builder = Com::create("CreateFontFallbackBuilder", |out| create(self.factory.raw(), out))?;
            let names: Vec<*const u16> = families.iter().map(|name| name.as_ptr()).collect();
            if !names.is_empty() {
                type Add = unsafe extern "system" fn(
                    Raw,
                    *const [u32; 2],
                    u32,
                    *const *const u16,
                    u32,
                    Raw,
                    *const u16,
                    *const u16,
                    f32,
                ) -> HRESULT;
                let add: Add = builder.method(3);
                let none = std::ptr::null();
                add(builder.raw(), TEXT.as_ptr(), TEXT.len() as u32, names.as_ptr(), names.len() as u32, std::ptr::null_mut(), none, none, 1.0);
            }
            let system: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT = self.factory.method(26);
            let system = Com::create("GetSystemFontFallback", |out| system(self.factory.raw(), out))?;
            let append: unsafe extern "system" fn(Raw, Raw) -> HRESULT = builder.method(4);
            append(builder.raw(), system.raw());
            let finish: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT = builder.method(5);
            Com::create("CreateFontFallback", |out| finish(builder.raw(), out))
        }
    }

    fn layout(&self, units: &[u16], format: Raw) -> Result<Com, String> {
        unsafe {
            type Create =
                unsafe extern "system" fn(Raw, *const u16, u32, Raw, f32, f32, *mut Raw) -> HRESULT;
            let create: Create = self.factory.method(18);
            Com::create("CreateTextLayout", |out| {
                create(self.factory.raw(), units.as_ptr(), units.len() as u32, format, 1e7, 1e6, out)
            })
        }
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct LineMetrics {
    length: u32,
    trailing_whitespace: u32,
    newline: u32,
    height: f32,
    baseline: f32,
    trimmed: i32,
}

fn line_baseline(layout: &Com) -> f32 {
    let mut metrics = LineMetrics::default();
    let mut count = 0u32;
    unsafe {
        let get: unsafe extern "system" fn(Raw, *mut LineMetrics, u32, *mut u32) -> HRESULT = layout.method(59);
        get(layout.raw(), &mut metrics, 1, &mut count);
    }
    metrics.baseline
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct ClusterMetrics {
    width: f32,
    length: u16,
    flags: u16,
}

/// A caret at every grapheme boundary, and the width of the line. A ligature's
/// width is shared evenly by the characters in it.
fn carets(layout: &Com, text: &str, units: usize) -> (Vec<(usize, f32)>, f32) {
    let mut clusters = vec![ClusterMetrics::default(); units];
    let mut count = 0u32;
    unsafe {
        let get: unsafe extern "system" fn(Raw, *mut ClusterMetrics, u32, *mut u32) -> HRESULT = layout.method(62);
        if get(layout.raw(), clusters.as_mut_ptr(), units as u32, &mut count) < 0 {
            count = 0;
        }
    }
    let mut carets = vec![(0, 0.0)];
    let (mut x, mut at) = (0.0f32, 0usize);
    let mut chars = text.char_indices().peekable();
    for cluster in &clusters[..count as usize] {
        let start = at;
        let mut taken = 0;
        while taken < usize::from(cluster.length) {
            let Some((_, ch)) = chars.next() else { break };
            taken += ch.len_utf16();
        }
        at = chars.peek().map_or(text.len(), |next| next.0);
        let graphemes: Vec<usize> = text[start..at].grapheme_indices(true).map(|g| g.0).collect();
        let each = cluster.width / graphemes.len().max(1) as f32;
        for (i, offset) in graphemes.iter().enumerate().skip(1) {
            carets.push((start + offset, x + each * i as f32));
        }
        x += cluster.width;
        if at > start {
            carets.push((at, x));
        }
    }
    (carets, x)
}

#[repr(C)]
#[derive(Default)]
struct HitMetrics {
    position: u32,
    length: u32,
    area: [f32; 4],
    bidi_level: u32,
    is_text: i32,
    trimmed: i32,
}

fn hit_position(layout: &Com, text: &str, offset: usize, units: usize) -> f32 {
    let position = text[..offset].encode_utf16().count();
    // The end of the line is the far side of its last character.
    let (position, trailing) = if position >= units { (units - 1, 1) } else { (position, 0) };
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let mut metrics = HitMetrics::default();
    unsafe {
        type Hit = unsafe extern "system" fn(Raw, u32, i32, *mut f32, *mut f32, *mut HitMetrics) -> HRESULT;
        let hit: Hit = layout.method(65);
        hit(layout.raw(), position as u32, trailing, &mut x, &mut y, &mut metrics);
    }
    x
}

// ---- the collector ------------------------------------------------------

struct Collected {
    face: Raw,
    glyph: u16,
    x: f32,
    y: f32,
    advance: f32,
}

#[derive(Default)]
struct Sink {
    glyphs: Vec<Collected>,
    emoji: Vec<(f32, char)>,
    right_to_left: Cell<bool>,
}

#[repr(C)]
struct Renderer<'a> {
    vtable: &'static Vtable,
    baseline: f32,
    sink: &'a mut Sink,
}

#[repr(C)]
struct RunDescription {
    locale: *const u16,
    string: *const u16,
    length: u32,
    cluster_map: *const u16,
    position: u32,
}

type This = *mut Renderer<'static>;

#[repr(C)]
struct Vtable {
    query: unsafe extern "system" fn(This, *const GUID, *mut Raw) -> HRESULT,
    add_ref: unsafe extern "system" fn(This) -> u32,
    release: unsafe extern "system" fn(This) -> u32,
    snapping_disabled: unsafe extern "system" fn(This, *mut c_void, *mut i32) -> HRESULT,
    transform: unsafe extern "system" fn(This, *mut c_void, *mut [f32; 6]) -> HRESULT,
    pixels_per_dip: unsafe extern "system" fn(This, *mut c_void, *mut f32) -> HRESULT,
    glyph_run: unsafe extern "system" fn(
        This,
        *mut c_void,
        f32,
        f32,
        u32,
        *const GlyphRun,
        *const RunDescription,
        Raw,
    ) -> HRESULT,
    underline: unsafe extern "system" fn(This, *mut c_void, f32, f32, *const c_void, Raw) -> HRESULT,
    strikethrough: unsafe extern "system" fn(This, *mut c_void, f32, f32, *const c_void, Raw) -> HRESULT,
    inline_object: unsafe extern "system" fn(This, *mut c_void, f32, f32, Raw, i32, i32, Raw) -> HRESULT,
}

static VTABLE: Vtable = Vtable {
    query,
    add_ref: one,
    release: one,
    snapping_disabled,
    transform,
    pixels_per_dip,
    glyph_run,
    underline: decoration,
    strikethrough: decoration,
    inline_object,
};

unsafe extern "system" fn query(this: This, iid: *const GUID, out: *mut Raw) -> HRESULT {
    let asked = &*iid;
    let known = [IID_IUNKNOWN, IID_PIXEL_SNAPPING, IID_TEXT_RENDERER]
        .iter()
        .any(|known| known.0 == asked.0 && known.1 == asked.1 && known.2 == asked.2 && known.3 == asked.3);
    *out = if known { this.cast() } else { std::ptr::null_mut() };
    if known {
        0
    } else {
        E_NOINTERFACE
    }
}

/// The collector lives on the stack of the call that uses it.
unsafe extern "system" fn one(_: This) -> u32 {
    1
}

unsafe extern "system" fn snapping_disabled(_: This, _: *mut c_void, out: *mut i32) -> HRESULT {
    *out = 0;
    0
}

unsafe extern "system" fn transform(_: This, _: *mut c_void, out: *mut [f32; 6]) -> HRESULT {
    *out = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    0
}

unsafe extern "system" fn pixels_per_dip(_: This, _: *mut c_void, out: *mut f32) -> HRESULT {
    *out = 1.0;
    0
}

unsafe extern "system" fn glyph_run(
    this: This,
    _: *mut c_void,
    origin: f32,
    baseline: f32,
    _: u32,
    run: *const GlyphRun,
    description: *const RunDescription,
    _: Raw,
) -> HRESULT {
    let renderer = &mut *this;
    let (run, text) = (&*run, &*description);
    let count = run.count as usize;
    if count == 0 {
        return 0;
    }
    let indices = std::slice::from_raw_parts(run.indices, count);
    let advances = std::slice::from_raw_parts(run.advances, count);
    let offsets = (!run.offsets.is_null())
        .then(|| std::slice::from_raw_parts(run.offsets.cast::<[f32; 2]>(), count));
    let right_to_left = run.bidi_level & 1 != 0;
    if right_to_left {
        renderer.sink.right_to_left.set(true);
    }

    // Which glyphs belong to a colour picture.
    let units = std::slice::from_raw_parts(text.string, text.length as usize);
    let map = std::slice::from_raw_parts(text.cluster_map, text.length as usize);
    let mut pictures: Vec<(usize, usize, char)> = Vec::new();
    let mut unit = 0;
    for ch in char::decode_utf16(units.iter().copied()) {
        let ch = ch.unwrap_or('\u{fffd}');
        let next = unit + ch.len_utf16();
        if is_emoji(ch) {
            let first = usize::from(map[unit]);
            let end = map.get(next).map_or(count, |&g| usize::from(g)).max(first + 1);
            pictures.push((first, end, ch));
        }
        unit = next;
    }

    // A right-to-left run starts at its right end.
    let mut pen = origin;
    for i in 0..count {
        let advance = advances[i];
        if right_to_left {
            pen -= advance;
        }
        let [along, up] = offsets.map_or([0.0, 0.0], |o| o[i]);
        let x = pen + if right_to_left { -along } else { along };
        match pictures.iter().find(|p| p.0 <= i && i < p.1) {
            Some(&(first, _, ch)) => {
                if first == i {
                    renderer.sink.emoji.push((x, ch));
                }
            }
            None => renderer.sink.glyphs.push(Collected {
                face: run.face,
                glyph: indices[i],
                x,
                y: baseline - renderer.baseline - up,
                advance,
            }),
        }
        if !right_to_left {
            pen += advance;
        }
    }
    0
}

unsafe extern "system" fn decoration(
    _: This,
    _: *mut c_void,
    _: f32,
    _: f32,
    _: *const c_void,
    _: Raw,
) -> HRESULT {
    0
}

unsafe extern "system" fn inline_object(
    _: This,
    _: *mut c_void,
    _: f32,
    _: f32,
    _: Raw,
    _: i32,
    _: i32,
    _: Raw,
) -> HRESULT {
    0
}

#[link(name = "kernel32")]
extern "system" {
    fn GetUserDefaultLocaleName(name: *mut u16, len: i32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shaper() -> TextShaper {
        TextShaper::new(&["Cascadia Mono", "Consolas"], 4).unwrap()
    }

    #[test]
    fn what_the_family_lacks_comes_from_the_next_of_the_stack() {
        let glyph = |second: &str| {
            let line = TextShaper::new(&["Cascadia Mono", second], 4).unwrap().shape("中", 16);
            line.glyphs[0].glyph
        };
        // Two faces number the same character differently.
        assert_ne!(glyph("DengXian"), glyph("SimSun"));
    }

    fn drawn(line: &Line, i: usize) -> Vec<u8> {
        let g = &line.glyphs[i];
        let mut coverage = Vec::new();
        g.face.rasterize(g.glyph, line.px, 0, &mut coverage);
        coverage
    }

    #[test]
    fn carets_stand_a_column_apart_and_tabs_reach_the_stop() {
        let mut shaper = shaper();
        let column = shaper.column(16);
        let line = shaper.shape("ab\tc", 16);
        let at: Vec<f32> = [0, 1, 2, 3, 4].iter().map(|&o| line.x_of(o) / column).collect();
        for (found, wanted) in at.iter().zip([0.0, 1.0, 2.0, 4.0, 5.0]) {
            assert!((found - wanted).abs() < 0.05, "{at:?}");
        }
    }

    #[test]
    fn other_scripts_fall_back_to_a_face_that_has_them() {
        let mut shaper = shaper();
        let line = shaper.shape("a中", 16);
        assert_eq!(line.glyphs.len(), 2);
        assert_ne!(line.glyphs[0].face.id(), line.glyphs[1].face.id());
        assert!(drawn(&line, 1).iter().any(|&v| v > 0));
        assert_eq!(line.carets.len(), 3);
        assert_eq!(line.carets[2].0, "a中".len());
    }

    #[test]
    fn a_character_of_two_units_is_one_step_and_emoji_are_pictures() {
        let mut shaper = shaper();
        let line = shaper.shape("x𠀋e\u{301}😀", 16);
        let offsets: Vec<usize> = line.carets.iter().map(|c| c.0).collect();
        assert_eq!(offsets, [0, 1, 5, 8, 12]);
        assert_eq!(line.emoji.len(), 1);
        assert_eq!(line.emoji[0].1, '😀');
    }

    #[test]
    fn right_to_left_text_runs_right_to_left() {
        let mut shaper = shaper();
        let line = shaper.shape("ab שלום", 16);
        let (first, last) = ("ab ".len(), "ab שלו".len());
        assert!(line.x_of(first) > line.x_of(last), "{:?}", line.carets);
    }

    #[test]
    fn an_empty_line_has_one_caret() {
        let line = shaper().shape("", 16);
        assert_eq!(line.carets, [(0, 0.0)]);
    }
}
