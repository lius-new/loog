//! Off-screen surfaces and the passes over them: layers, blur, blending,
//! shadows and frosted glass. Nothing here is allocated until it is used, and
//! all surfaces are released when the application goes idle.

use super::d3d11::{
    create_buffer, create_shader, create_target, create_texture, create_view, Gpu, Target,
    BIND_RENDER_TARGET, BIND_SHADER_RESOURCE, DXGI_FORMAT_B8G8R8A8_UNORM,
};
use super::ffi::*;
use crate::damage::PxRect;
use crate::engine::Plan;
use crate::scene::{Backdrop, Layer};
use std::ptr::{null, null_mut};

/// Surfaces unused for this many frames are released.
const KEEP_FRAMES: u64 = 120;
/// A free surface up to this many times the size wanted is taken rather than
/// another one made: each costs far more memory than its pixels.
const SLACK: u32 = 4;

/// A texture that can be both drawn into and sampled.
pub struct Surface {
    pub texture: Com,
    pub view: Com,
    resource: Com,
    pub width: u32,
    pub height: u32,
    busy: bool,
    used: u64,
}

impl Surface {
    pub fn new(device: &Com, width: u32, height: u32) -> Result<Surface, String> {
        unsafe {
            let texture = create_texture(
                device,
                width,
                height,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                0,
                BIND_RENDER_TARGET | BIND_SHADER_RESOURCE,
                0,
            )?;
            let view = create_target(device, &texture)?;
            let resource = create_view(device, &texture)?;
            Ok(Surface { texture, view, resource, width, height, busy: false, used: 0 })
        }
    }
}

#[derive(Clone, Copy)]
enum Pass {
    Copy,
    Blur,
    Layer,
    Blend,
    Shadow,
    Glass,
}

struct Pipeline {
    vertex: Com,
    pixel: [Com; 6],
    constants: Com,
}

/// Mirrors the constant buffer in `effects.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Constants {
    target: [f32; 4],
    dest: [f32; 4],
    src0: [f32; 4],
    lim0: [f32; 4],
    src1: [f32; 4],
    src2: [f32; 4],
    matrix: [[f32; 4]; 3],
    transform: [[f32; 4]; 3],
    clip: [f32; 4],
    shape: [f32; 4],
    params: [f32; 4],
    color: [f32; 4],
}

const UNIT: [[f32; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

/// A surface holding part of the screen at `1 / factor` resolution.
#[derive(Clone, Copy)]
struct Picture {
    index: usize,
    /// Texels that hold content.
    used: (u32, u32),
    factor: u32,
}

#[derive(Default)]
pub struct Compositor {
    surfaces: Vec<Surface>,
    /// Per layer of the current frame.
    layers: Vec<Option<usize>>,
    pipeline: Option<Pipeline>,
    frame: u64,
}

impl Compositor {
    /// Whether an effect has ever been drawn with this device.
    pub(super) fn used(&self) -> bool {
        self.pipeline.is_some()
    }

    pub(super) fn begin_frame(&mut self, layers: usize) {
        self.frame += 1;
        self.layers.clear();
        self.layers.resize(layers, None);
    }

    /// A layer and its mask will not be read again this frame.
    pub(super) fn done(&mut self, plan: &Plan<'_>, layer: usize) {
        let mask = (plan.layers[layer].mask as usize).checked_sub(1);
        for which in [Some(layer), mask].into_iter().flatten() {
            if let Some(index) = self.layers[which].take() {
                self.release(index);
            }
        }
    }

    pub(super) fn end_frame(&mut self) {
        let frame = self.frame;
        self.layers.clear();
        self.surfaces.retain(|s| frame - s.used < KEEP_FRAMES);
        self.surfaces.iter_mut().for_each(|s| s.busy = false);
    }

    pub(super) fn trim(&mut self) {
        self.surfaces = Vec::new();
        self.layers = Vec::new();
    }

    /// A free surface at least this large and not wastefully larger; new ones
    /// are rounded up so that sizes get reused.
    fn acquire(&mut self, device: &Com, width: u32, height: u32) -> Result<usize, String> {
        let round = |v: u32| v.max(1).div_ceil(64) * 64;
        let (width, height) = (round(width), round(height));
        let free = (0..self.surfaces.len())
            .filter(|&i| {
                let s = &self.surfaces[i];
                let fits = s.width >= width && s.height >= height;
                !s.busy && fits && s.width * s.height <= width * height * SLACK
            })
            .min_by_key(|&i| self.surfaces[i].width * self.surfaces[i].height);
        let index = match free {
            Some(index) => index,
            None => {
                self.surfaces.push(Surface::new(device, width, height)?);
                self.surfaces.len() - 1
            }
        };
        let frame = self.frame;
        let surface = &mut self.surfaces[index];
        (surface.busy, surface.used) = (true, frame);
        Ok(index)
    }

    fn release(&mut self, index: usize) {
        self.surfaces[index].busy = false;
    }

    fn target(&self, index: usize, origin: (i32, i32), used: (u32, u32)) -> Target {
        let s = &self.surfaces[index];
        Target {
            view: s.view.raw(),
            texture: s.texture.raw(),
            origin,
            size: (s.width, s.height),
            region: PxRect {
                x0: origin.0,
                y0: origin.1,
                x1: origin.0 + used.0 as i32,
                y1: origin.1 + used.1 as i32,
            },
        }
    }

    /// `(source origin, uv per screen pixel)` and the valid uv range.
    fn sampling(&self, p: Picture, origin: (f32, f32)) -> ([f32; 4], [f32; 4]) {
        let s = &self.surfaces[p.index];
        let (w, h) = (s.width as f32, s.height as f32);
        let source = [origin.0, origin.1, 1.0 / (w * p.factor as f32), 1.0 / (h * p.factor as f32)];
        let limit = [0.5 / w, 0.5 / h, (p.used.0 as f32 - 0.5) / w, (p.used.1 as f32 - 0.5) / h];
        (source, limit)
    }
}

impl Gpu {
    fn pipeline(&mut self) -> Result<(), String> {
        if self.compositor.pipeline.is_some() {
            return Ok(());
        }
        macro_rules! code {
            ($name:literal) => {
                include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))
            };
        }
        let device = &self.device;
        let pipeline = unsafe {
            Pipeline {
                vertex: create_shader(device, 12, code!("effect_vs"))?,
                // In the order of `Pass`.
                pixel: [
                    create_shader(device, 15, code!("copy"))?,
                    create_shader(device, 15, code!("blur"))?,
                    create_shader(device, 15, code!("layer"))?,
                    create_shader(device, 15, code!("blend"))?,
                    create_shader(device, 15, code!("shadow"))?,
                    create_shader(device, 15, code!("glass"))?,
                ],
                constants: create_buffer(device, size_of::<Constants>(), 0x4)?,
            }
        };
        self.compositor.pipeline = Some(pipeline);
        Ok(())
    }

    /// Draws one quad with an effect shader. `blend` is off for passes that
    /// compute the final pixel themselves.
    fn pass(
        &mut self,
        kind: Pass,
        mut constants: Constants,
        target: &Target,
        scissor: PxRect,
        textures: [Option<usize>; 3],
        blend: bool,
    ) -> Result<(), String> {
        self.pipeline()?;
        constants.target = [
            1.0 / target.size.0 as f32,
            1.0 / target.size.1 as f32,
            target.origin.0 as f32,
            target.origin.1 as f32,
        ];
        let pipeline = self.compositor.pipeline.as_ref().unwrap();
        let views = textures
            .map(|t| t.map_or(null_mut(), |i| self.compositor.surfaces[i].resource.raw()));
        unsafe {
            self.write(&pipeline.constants, &[constants])?;
            let ctx = &self.context;
            let c = ctx.raw();
            type SetSlots = unsafe extern "system" fn(Raw, u32, u32, *const Raw);
            let ps_resources: SetSlots = ctx.method(8);
            let nothing = [null_mut::<std::ffi::c_void>(); 3];
            // A surface cannot be read while it is still bound for writing, and
            // the target must not still be bound for reading.
            ps_resources(c, 0, 3, nothing.as_ptr());
            self.bind_target(target, scissor);
            let set_layout: unsafe extern "system" fn(Raw, Raw) = ctx.method(17);
            set_layout(c, null_mut());
            let set_topology: unsafe extern "system" fn(Raw, u32) = ctx.method(24);
            set_topology(c, 5);
            type SetShader = unsafe extern "system" fn(Raw, Raw, *const Raw, u32);
            let set_vs: SetShader = ctx.method(11);
            set_vs(c, pipeline.vertex.raw(), null(), 0);
            let set_ps: SetShader = ctx.method(9);
            set_ps(c, pipeline.pixel[kind as usize].raw(), null(), 0);
            let vs_constants: SetSlots = ctx.method(7);
            vs_constants(c, 0, 1, &pipeline.constants.raw());
            let ps_constants: SetSlots = ctx.method(16);
            ps_constants(c, 0, 1, &pipeline.constants.raw());
            ps_resources(c, 0, 3, views.as_ptr());
            let set_samplers: SetSlots = ctx.method(10);
            set_samplers(c, 0, 1, &self.sampler.raw());
            let set_blend: unsafe extern "system" fn(Raw, Raw, *const f32, u32) = ctx.method(35);
            let state = if blend { self.blend.raw() } else { null_mut() };
            set_blend(c, state, null(), u32::MAX);
            let draw: unsafe extern "system" fn(Raw, u32, u32, u32, u32) = ctx.method(21);
            draw(c, 4, 1, 0, 0);
            ps_resources(c, 0, 3, nothing.as_ptr());
        }
        Ok(())
    }

    /// The surface a layer is rendered into.
    pub(super) fn layer_target(&mut self, layer: usize, bounds: PxRect) -> Result<Target, String> {
        let used = ((bounds.x1 - bounds.x0) as u32, (bounds.y1 - bounds.y0) as u32);
        let index = self.compositor.acquire(&self.device, used.0, used.1)?;
        self.compositor.layers[layer] = Some(index);
        Ok(self.compositor.target(index, (bounds.x0, bounds.y0), used))
    }

    /// Gaussian blur, halving the picture until a short kernel covers it.
    fn blur(&mut self, source: Picture, sigma: f32) -> Result<Picture, String> {
        let mut current = source;
        let mut owned = false;
        while sigma / current.factor as f32 > 3.0 && current.factor < 32 {
            let used = (current.used.0.div_ceil(2), current.used.1.div_ceil(2));
            let index = self.compositor.acquire(&self.device, used.0, used.1)?;
            let target = self.compositor.target(index, (0, 0), used);
            // One destination pixel spans two source texels.
            let (_, limit) = self.compositor.sampling(current, (0.0, 0.0));
            let s = &self.compositor.surfaces[current.index];
            let constants = Constants {
                dest: [0.0, 0.0, used.0 as f32, used.1 as f32],
                src0: [0.0, 0.0, 2.0 / s.width as f32, 2.0 / s.height as f32],
                lim0: limit,
                transform: UNIT,
                ..Default::default()
            };
            self.pass(Pass::Copy, constants, &target, target.region, [Some(current.index), None, None], false)?;
            if owned {
                self.compositor.release(current.index);
            }
            current = Picture { index, used, factor: current.factor * 2 };
            owned = true;
        }
        let local = (sigma / current.factor as f32).max(0.1);
        for horizontal in [true, false] {
            let used = current.used;
            let index = self.compositor.acquire(&self.device, used.0, used.1)?;
            let target = self.compositor.target(index, (0, 0), used);
            let (_, limit) = self.compositor.sampling(current, (0.0, 0.0));
            let s = &self.compositor.surfaces[current.index];
            let (w, h) = (s.width as f32, s.height as f32);
            let constants = Constants {
                dest: [0.0, 0.0, used.0 as f32, used.1 as f32],
                src0: [0.0, 0.0, 1.0 / w, 1.0 / h],
                lim0: limit,
                params: [0.0, local, 0.0, 0.0],
                color: if horizontal { [1.0 / w, 0.0, 0.0, 0.0] } else { [0.0, 1.0 / h, 0.0, 0.0] },
                transform: UNIT,
                ..Default::default()
            };
            self.pass(Pass::Blur, constants, &target, target.region, [Some(current.index), None, None], false)?;
            if owned {
                self.compositor.release(current.index);
            }
            current = Picture { index, used, factor: current.factor };
            owned = true;
        }
        Ok(current)
    }

    /// A copy of `region` of the current target.
    fn snapshot(&mut self, from: &Target, region: PxRect) -> Result<Picture, String> {
        let used = ((region.x1 - region.x0) as u32, (region.y1 - region.y0) as u32);
        let index = self.compositor.acquire(&self.device, used.0, used.1)?;
        let source = D3D11_BOX {
            left: (region.x0 - from.origin.0) as u32,
            top: (region.y0 - from.origin.1) as u32,
            front: 0,
            right: (region.x1 - from.origin.0) as u32,
            bottom: (region.y1 - from.origin.1) as u32,
            back: 1,
        };
        unsafe {
            let copy: unsafe extern "system" fn(Raw, Raw, u32, u32, u32, u32, Raw, u32, *const D3D11_BOX) =
                self.context.method(46);
            let texture = self.compositor.surfaces[index].texture.raw();
            copy(self.context.raw(), texture, 0, 0, 0, 0, from.texture, 0, &source);
        }
        Ok(Picture { index, used, factor: 1 })
    }

    pub(super) fn composite(
        &mut self,
        plan: &Plan<'_>,
        which: usize,
        target: &Target,
        scissor: PxRect,
    ) -> Result<(), String> {
        let layer: &Layer = &plan.layers[which];
        let Some(content) = self.compositor.layers[which] else {
            return Ok(());
        };
        let mask = match layer.mask {
            0 => None,
            // An empty mask hides everything.
            m => match self.compositor.layers[m as usize - 1] {
                Some(index) => Some(index),
                None => return Ok(()),
            },
        };
        let b = layer.bounds;
        let used = ((b.x1 - b.x0) as u32, (b.y1 - b.y0) as u32);
        let original = Picture { index: content, used, factor: 1 };
        let source =
            if layer.blur >= 0.5 { self.blur(original, layer.blur)? } else { original };
        let dest = [b.x0 as f32, b.y0 as f32, used.0 as f32, used.1 as f32];
        let base = Constants {
            dest,
            matrix: layer.matrix,
            transform: layer.transform,
            clip: layer.clip,
            params: [layer.opacity, 0.0, 0.0, layer.clip_radius],
            ..Default::default()
        };

        let [dx, dy, sigma, shadow] = layer.shadow;
        if shadow != 0.0 {
            let soft = if sigma >= 0.5 { self.blur(original, sigma)? } else { original };
            let origin = (dest[0] + dx, dest[1] + dy);
            let (src0, lim0) = self.compositor.sampling(soft, origin);
            let constants = Constants {
                dest: [origin.0, origin.1, dest[2], dest[3]],
                src0,
                lim0,
                color: layer.shadow_color,
                ..base
            };
            self.pass(Pass::Shadow, constants, target, scissor, [Some(soft.index), None, None], true)?;
            if soft.index != content {
                self.compositor.release(soft.index);
            }
        }

        let (src0, lim0) = self.compositor.sampling(source, (dest[0], dest[1]));
        let mut constants = Constants { src0, lim0, ..base };
        if let Some(index) = mask {
            let picture = Picture { index, used, factor: 1 };
            (constants.src2, _) = self.compositor.sampling(picture, (dest[0], dest[1]));
            constants.params[2] = 1.0;
        }
        if layer.blend == 0 {
            self.pass(Pass::Layer, constants, target, scissor, [Some(source.index), None, mask], true)?;
        } else {
            // The area the quad lands on, within what may be written.
            let area = mapped_bounds(&layer.transform, dest)
                .intersect(&scissor)
                .intersect(&target.region);
            if !area.is_empty() {
                let below = self.snapshot(target, area)?;
                (constants.src1, _) = self.compositor.sampling(below, (area.x0 as f32, area.y0 as f32));
                constants.params[1] = layer.blend as f32;
                let textures = [Some(source.index), Some(below.index), mask];
                self.pass(Pass::Blend, constants, target, area, textures, false)?;
                self.compositor.release(below.index);
            }
        }
        if source.index != content {
            self.compositor.release(source.index);
        }
        Ok(())
    }

    pub(super) fn backdrop(
        &mut self,
        drop: &Backdrop,
        target: &Target,
        scissor: PxRect,
    ) -> Result<(), String> {
        let region = drop.source.intersect(&target.region);
        let [x0, y0, x1, y1] = drop.rect;
        if region.is_empty() {
            return Ok(());
        }
        let original = self.snapshot(target, region)?;
        let blurred =
            if drop.blur >= 0.5 { self.blur(original, drop.blur)? } else { original };
        let origin = (region.x0 as f32, region.y0 as f32);
        let (src0, lim0) = self.compositor.sampling(blurred, origin);
        let (src1, _) = self.compositor.sampling(original, origin);
        let constants = Constants {
            dest: [x0 - 1.0, y0 - 1.0, x1 - x0 + 2.0, y1 - y0 + 2.0],
            src0,
            lim0,
            src1,
            matrix: drop.matrix,
            transform: UNIT,
            clip: drop.clip,
            shape: [(x0 + x1) * 0.5, (y0 + y1) * 0.5, (x1 - x0) * 0.5, (y1 - y0) * 0.5],
            params: [drop.opacity, 0.0, drop.radius, drop.clip_radius],
            color: drop.tint,
            ..Default::default()
        };
        let textures = [Some(blurred.index), Some(original.index), None];
        self.pass(Pass::Glass, constants, target, scissor, textures, false)?;
        if blurred.index != original.index {
            self.compositor.release(blurred.index);
        }
        self.compositor.release(original.index);
        Ok(())
    }
}

/// Screen bounding box of a quad under the layer's homography.
fn mapped_bounds(rows: &[[f32; 4]; 3], [x, y, w, h]: [f32; 4]) -> PxRect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (px, py) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
        let row = |i: usize| rows[i][0] * px + rows[i][1] * py + rows[i][2];
        let d = row(2);
        if d <= 1e-4 {
            return PxRect { x0: i32::MIN / 2, y0: i32::MIN / 2, x1: i32::MAX / 2, y1: i32::MAX / 2 };
        }
        let (sx, sy) = (row(0) / d, row(1) / d);
        (x0, y0) = (x0.min(sx), y0.min(sy));
        (x1, y1) = (x1.max(sx), y1.max(sy));
    }
    PxRect { x0: x0.floor() as i32, y0: y0.floor() as i32, x1: x1.ceil() as i32, y1: y1.ceil() as i32 }
}
