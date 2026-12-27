//! The data a frame consists of, shared by the engine and the backends.

use crate::image::Image;

/// Shapes, in the low byte of `params[2]`.
pub mod shape {
    pub const BOX: u16 = 0;
    pub const GLYPH: u16 = 1;
    pub const SEGMENT: u16 = 2;
    pub const SHADOW: u16 = 3;
    pub const INSET: u16 = 4;
    pub const RING: u16 = 5;
    pub const CORNERS: u16 = 6;
    pub const DASHED: u16 = 7;
    pub const POLYGON: u16 = 8;
    pub const WAVE: u16 = 9;
    /// A glyph with a coverage for each third of a pixel (ClearType).
    pub const SUBPIXEL: u16 = 10;
}

/// Paints, in the high byte of `params[2]`.
pub mod paint {
    pub const SOLID: u16 = 0;
    pub const LINEAR: u16 = 1;
    pub const RADIAL: u16 = 2;
    pub const CONIC: u16 = 3;
    pub const IMAGE: u16 = 4;
    pub const PATTERN: u16 = 5;
}

/// Size of the clip table in the shader's constant buffer.
pub const MAX_CLIPS: usize = 256;

/// One clip as the shaders read it, four vectors: x0, y0, x1, y1; the corner
/// radius, whether anything fades, and two unused; then for the fade from the
/// top and bottom, and again from the left and right: where the edge is, how
/// far in it fades, where the other edge is, how far in that one fades.
pub type Clip = [f32; 16];

/// The only per-primitive data the GPU sees.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instance {
    /// x, y, width, height in quarter physical pixels, before any transform.
    pub rect: [i16; 4],
    /// RGBA8, red in the lowest byte, straight alpha.
    pub color: u32,
    /// Border or background colour; the image id for image paints.
    pub color2: u32,
    /// Two shape arguments, then `shape | paint << 8`, then the clip index.
    pub params: [u16; 4],
    /// Offset into [`DrawList::data`] of shape and paint arguments, or 0.
    pub data: u32,
    /// Offset into [`DrawList::data`] of a 3x3 transform, or 0.
    pub xform: u32,
}

const _: () = assert!(std::mem::size_of::<Instance>() == 32);

impl Instance {
    pub fn shape(&self) -> u16 {
        self.params[2] & 0xff
    }

    /// The image this instance samples, or 0.
    pub fn image(&self) -> u32 {
        if self.params[2] >> 8 == paint::IMAGE {
            self.color2
        } else {
            0
        }
    }
}

/// Same layout as a Win32 `RECT`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PxRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl PxRect {
    pub fn area(&self) -> u64 {
        (self.x1 - self.x0).max(0) as u64 * (self.y1 - self.y0).max(0) as u64
    }

    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn intersects(&self, o: &PxRect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }

    pub fn contains(&self, o: &PxRect) -> bool {
        o.is_empty() || (self.x0 <= o.x0 && self.y0 <= o.y0 && self.x1 >= o.x1 && self.y1 >= o.y1)
    }

    pub fn intersect(&self, o: &PxRect) -> PxRect {
        PxRect {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        }
    }

    /// Smallest rectangle holding both; empty ones are ignored.
    pub fn union(&self, o: &PxRect) -> PxRect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        PxRect {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    pub fn inflate(&self, d: i32) -> PxRect {
        PxRect { x0: self.x0 - d, y0: self.y0 - d, x1: self.x1 + d, y1: self.y1 + d }
    }
}

/// An off-screen group, composited into its parent with effects. Every field
/// is four bytes wide so that hosts can read it as an array.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Layer {
    /// Screen region the layer's texture covers. Set by the engine.
    pub bounds: PxRect,
    pub opacity: f32,
    /// Gaussian sigma in pixels.
    pub blur: f32,
    pub blend: u32,
    /// Index + 1 of the layer whose alpha masks this one, or 0.
    pub mask: u32,
    /// Colour matrix: each row is (r, g, b, offset).
    pub matrix: [[f32; 4]; 3],
    /// Drop shadow: x, y, sigma, 1 if present.
    pub shadow: [f32; 4],
    /// Premultiplied.
    pub shadow_color: [f32; 4],
    /// Homography applied when compositing, in pixels.
    pub transform: [[f32; 4]; 3],
    /// Clip of the composite: x0, y0, x1, y1.
    pub clip: [f32; 4],
    pub clip_radius: f32,
    /// A mask is rendered but never composited by itself.
    pub is_mask: u32,
    pub unused: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<Layer>() == 48 * 4);

/// A region that shows what is already behind it, blurred and tinted.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Backdrop {
    /// Outline: x0, y0, x1, y1 in pixels.
    pub rect: [f32; 4],
    /// Screen region the blur reads. Set by the engine.
    pub source: PxRect,
    pub radius: f32,
    /// Gaussian sigma in pixels.
    pub blur: f32,
    pub clip_radius: f32,
    pub opacity: f32,
    pub matrix: [[f32; 4]; 3],
    /// Premultiplied, laid over the blurred picture.
    pub tint: [f32; 4],
    pub clip: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<Backdrop>() == 32 * 4);

/// A structural event between two instances.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    Begin(u32),
    End(u32),
    Backdrop(u32),
}

#[derive(Default)]
pub struct DrawList {
    pub instances: Vec<Instance>,
    /// Extra arguments, four floats a slot. Slot 0 is unused.
    pub data: Vec<[f32; 4]>,
    /// Content hash of the block starting at each used slot.
    pub hashes: Vec<u64>,
    /// Entry 0 is the viewport.
    pub clips: Vec<Clip>,
    /// Every image with at least one instance.
    pub images: Vec<Image>,
    /// Each with the number of instances that precede it.
    pub ops: Vec<(u32, Op)>,
    pub layers: Vec<Layer>,
    pub backdrops: Vec<Backdrop>,
}

#[inline]
pub(crate) fn mix(h: u64, v: u64) -> u64 {
    (h.rotate_left(23) ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

impl DrawList {
    pub fn clear(&mut self, width: u32, height: u32) {
        self.instances.clear();
        self.data.clear();
        self.hashes.clear();
        self.data.push([0.0; 4]);
        self.hashes.push(0);
        self.clips.clear();
        let (w, h) = (width as f32, height as f32);
        self.clips.push([0.0, 0.0, w, h, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        self.images.clear();
        self.ops.clear();
        self.layers.clear();
        self.backdrops.clear();
    }

    /// Appends a block of arguments and returns its offset.
    pub fn block(&mut self, values: &[[f32; 4]]) -> u32 {
        let at = self.data.len() as u32;
        let mut hash = 0;
        for v in values {
            let low = u64::from(v[0].to_bits()) | u64::from(v[1].to_bits()) << 32;
            let high = u64::from(v[2].to_bits()) | u64::from(v[3].to_bits()) << 32;
            hash = mix(mix(hash, low), high);
        }
        self.data.extend_from_slice(values);
        self.hashes.resize(self.data.len(), 0);
        self.hashes[at as usize] = hash;
        at
    }

    pub fn use_image(&mut self, image: &Image) {
        if !self.images.iter().any(|i| i.id() == image.id()) {
            self.images.push(image.clone());
        }
    }
}
