//! Direct3D 11: the smallest mature GPU API on Windows, and the one whose
//! runtime keeps the least memory per process.

use super::compositor::{Compositor, Surface};
use super::ffi::*;
use super::wic;
use crate::atlas::{Atlas, ATLAS_SIZE};
use crate::engine::{command, Demand, Plan};
use crate::image::{Cache, Image};
use crate::scene::{shape, Instance, PxRect, MAX_CLIPS};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

const DXGI_FORMAT_R32G32B32A32_FLOAT: u32 = 2;
const DXGI_FORMAT_R16G16B16A16_UINT: u32 = 12;
const DXGI_FORMAT_R16G16B16A16_SINT: u32 = 14;
const DXGI_FORMAT_R32G32_UINT: u32 = 17;
const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
const DXGI_FORMAT_R8_UNORM: u32 = 61;
pub const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;

const USAGE_DEFAULT: u32 = 0;
const USAGE_DYNAMIC: u32 = 2;
const USAGE_STAGING: u32 = 3;
const BIND_VERTEX: u32 = 0x1;
const BIND_CONSTANT: u32 = 0x4;
pub const BIND_SHADER_RESOURCE: u32 = 0x8;
pub const BIND_RENDER_TARGET: u32 = 0x20;
const CPU_WRITE: u32 = 0x10000;
const CPU_READ: u32 = 0x20000;
const MAP_READ: u32 = 1;
const MAP_WRITE_DISCARD: u32 = 4;

/// SINGLETHREADED | PREVENT_INTERNAL_THREADING_OPTIMIZATIONS | BGRA_SUPPORT:
/// no driver worker threads, hence fewer stacks, heaps and wake-ups.
const DEVICE_FLAGS: u32 = 0x1 | 0x8 | 0x20;

const SWAPCHAIN_WAITABLE: u32 = 64;
const CLIP_BYTES: usize = MAX_CLIPS * size_of::<crate::scene::Clip>();
const MIN_INSTANCES: usize = 1024;
const MIN_DATA: usize = 256;
/// Textures kept for images that are not currently visible.
const IDLE_IMAGE_BUDGET: u64 = 32 << 20;
/// An instance buffer at least this large is worth giving back.
const LARGE_INSTANCES: usize = 8192;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum GpuPreference {
    /// Usually the integrated GPU, which also drives the laptop panel.
    #[default]
    LowPower,
    HighPerformance,
}

/// Where drawing currently goes.
#[derive(Clone, Copy)]
pub struct Target {
    pub view: Raw,
    pub texture: Raw,
    /// Screen position of its first pixel.
    pub origin: (i32, i32),
    /// Size of the texture, which is the viewport.
    pub size: (u32, u32),
    /// The part that holds this target's picture, in screen pixels.
    pub region: PxRect,
}

pub struct Gpu {
    pub device: Com,
    pub(super) context: Com,
    /// For clearing a rectangle of a target.
    context1: Com,
    pub adapter_name: String,
    vertex_shader: Com,
    pixel_shader: Com,
    layout: Com,
    /// Premultiplied "over".
    pub(super) blend: Com,
    darken: Com,
    add: Com,
    pub(super) rasterizer: Com,
    target_constants: Com,
    clip_constants: Com,
    instances: Com,
    capacity: usize,
    data: Com,
    data_view: Com,
    data_capacity: usize,
    atlas: Com,
    atlas_view: Com,
    pub(super) sampler: Com,
    /// `None` marks an image that failed to load, so it is not retried.
    textures: Cache<Option<Com>>,
    /// Textures ever created on this device.
    images_loaded: usize,
    /// One transparent texel, bound for failed images.
    blank: Com,
    factory: Com,
    /// Off-screen textures and passes; empty until an effect is drawn.
    pub(super) compositor: Compositor,
}

type SetSlots = unsafe extern "system" fn(Raw, u32, u32, *const Raw);

impl Gpu {
    pub fn new(preference: GpuPreference) -> Result<Gpu, String> {
        unsafe {
            let factory = Com::create("CreateDXGIFactory2", |out| {
                CreateDXGIFactory2(0, &IID_IDXGI_FACTORY2, out)
            })?;
            let adapter = pick_adapter(&factory, preference);
            let (device, context) = create_device(adapter.as_ref())?;
            let context1 = context.query(&IID_ID3D11_DEVICE_CONTEXT1)?;
            let adapter_name = adapter.as_ref().map_or_else(|| "WARP".into(), describe);

            let vs: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vs.cso"));
            let ps: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ps.cso"));
            let vertex_shader = create_shader(&device, 12, vs)?;
            let pixel_shader = create_shader(&device, 15, ps)?;

            let element = |name: &'static [u8], index, format, offset| D3D11_INPUT_ELEMENT_DESC {
                SemanticName: name.as_ptr(),
                SemanticIndex: index,
                Format: format,
                InputSlot: 0,
                AlignedByteOffset: offset,
                InputSlotClass: 1, // per instance
                InstanceDataStepRate: 1,
            };
            let elements = [
                element(b"RECT\0", 0, DXGI_FORMAT_R16G16B16A16_SINT, 0),
                element(b"COLOR\0", 0, DXGI_FORMAT_R8G8B8A8_UNORM, 8),
                element(b"COLOR\0", 1, DXGI_FORMAT_R8G8B8A8_UNORM, 12),
                element(b"PARAMS\0", 0, DXGI_FORMAT_R16G16B16A16_UINT, 16),
                element(b"SLOTS\0", 0, DXGI_FORMAT_R32G32_UINT, 24),
            ];
            let create_layout: unsafe extern "system" fn(
                Raw,
                *const D3D11_INPUT_ELEMENT_DESC,
                u32,
                *const u8,
                usize,
                *mut Raw,
            ) -> HRESULT = device.method(11);
            let layout = Com::create("CreateInputLayout", |out| {
                create_layout(device.raw(), elements.as_ptr(), 5, vs.as_ptr(), vs.len(), out)
            })?;

            let target = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: 1,
                SrcBlend: 2,  // ONE: colours are premultiplied
                DestBlend: 6, // INV_SRC_ALPHA
                BlendOp: 1,   // ADD
                SrcBlendAlpha: 2,
                DestBlendAlpha: 6,
                BlendOpAlpha: 1,
                RenderTargetWriteMask: 0xf,
            };
            let blend_desc = D3D11_BLEND_DESC {
                AlphaToCoverageEnable: 0,
                IndependentBlendEnable: 0,
                RenderTarget: [target; 8],
            };
            let create_blend: unsafe extern "system" fn(
                Raw,
                *const D3D11_BLEND_DESC,
                *mut Raw,
            ) -> HRESULT = device.method(20);
            let blend = Com::create("CreateBlendState", |out| {
                create_blend(device.raw(), &blend_desc, out)
            })?;

            let raster_desc = D3D11_RASTERIZER_DESC {
                FillMode: 3, // solid
                CullMode: 1, // none
                FrontCounterClockwise: 0,
                DepthBias: 0,
                DepthBiasClamp: 0.0,
                SlopeScaledDepthBias: 0.0,
                DepthClipEnable: 1,
                ScissorEnable: 1,
                MultisampleEnable: 0,
                AntialiasedLineEnable: 0,
            };
            let create_raster: unsafe extern "system" fn(
                Raw,
                *const D3D11_RASTERIZER_DESC,
                *mut Raw,
            ) -> HRESULT = device.method(22);
            let rasterizer = Com::create("CreateRasterizerState", |out| {
                create_raster(device.raw(), &raster_desc, out)
            })?;

            // Text smoothed by thirds of a pixel is drawn twice: the first pass
            // darkens what is behind, channel by channel, by the second colour
            // the pixel shader gives; the next adds the ink. Doing both at once
            // does not round the same way every time on some GPUs.
            let blend_state = |target| {
                let desc = D3D11_BLEND_DESC {
                    AlphaToCoverageEnable: 0,
                    IndependentBlendEnable: 0,
                    RenderTarget: [target; 8],
                };
                Com::create("CreateBlendState", |out| create_blend(device.raw(), &desc, out))
            };
            let darken = blend_state(D3D11_RENDER_TARGET_BLEND_DESC {
                SrcBlend: 1,        // ZERO
                DestBlend: 17,      // INV_SRC1_COLOR
                SrcBlendAlpha: 1,
                DestBlendAlpha: 19, // INV_SRC1_ALPHA
                ..target
            })?;
            let add = blend_state(D3D11_RENDER_TARGET_BLEND_DESC {
                DestBlend: 2, // ONE
                DestBlendAlpha: 2,
                ..target
            })?;

            let target_constants = create_buffer(&device, 32, BIND_CONSTANT)?;
            let clip_constants = create_buffer(&device, CLIP_BYTES, BIND_CONSTANT)?;
            let instances =
                create_buffer(&device, MIN_INSTANCES * size_of::<Instance>(), BIND_VERTEX)?;
            let data = create_buffer(&device, MIN_DATA * 16, BIND_SHADER_RESOURCE)?;
            let data_view = create_data_view(&device, &data, MIN_DATA)?;

            let atlas = create_texture(
                &device,
                ATLAS_SIZE.into(),
                ATLAS_SIZE.into(),
                DXGI_FORMAT_R8_UNORM,
                USAGE_DEFAULT,
                BIND_SHADER_RESOURCE,
                0,
            )?;
            let atlas_view = create_view(&device, &atlas)?;

            let sampler_desc = D3D11_SAMPLER_DESC {
                Filter: 0x15, // linear, including between mip levels
                AddressU: 3,  // clamp
                AddressV: 3,
                AddressW: 3,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: 1, // never
                BorderColor: [0.0; 4],
                MinLOD: 0.0,
                MaxLOD: f32::MAX,
            };
            let create_sampler: unsafe extern "system" fn(
                Raw,
                *const D3D11_SAMPLER_DESC,
                *mut Raw,
            ) -> HRESULT = device.method(23);
            let sampler = Com::create("CreateSamplerState", |out| {
                create_sampler(device.raw(), &sampler_desc, out)
            })?;
            let transparent = wic::Bitmap { width: 1, height: 1, bgra: vec![0; 4] };
            let blank = create_image(&device, &context, &transparent)?;

            Ok(Gpu {
                device,
                context,
                context1,
                adapter_name,
                vertex_shader,
                pixel_shader,
                layout,
                blend,
                darken,
                add,
                rasterizer,
                target_constants,
                clip_constants,
                instances,
                capacity: MIN_INSTANCES,
                data,
                data_view,
                data_capacity: MIN_DATA,
                atlas,
                atlas_view,
                sampler,
                textures: Cache::default(),
                images_loaded: 0,
                blank,
                factory,
                compositor: Compositor::default(),
            })
        }
    }

    pub(super) unsafe fn map(&self, resource: &Com, kind: u32) -> Option<D3D11_MAPPED_SUBRESOURCE> {
        let map: unsafe extern "system" fn(
            Raw,
            Raw,
            u32,
            u32,
            u32,
            *mut D3D11_MAPPED_SUBRESOURCE,
        ) -> HRESULT = self.context.method(14);
        let mut mapped =
            D3D11_MAPPED_SUBRESOURCE { pData: null_mut(), RowPitch: 0, DepthPitch: 0 };
        let hr = map(self.context.raw(), resource.raw(), 0, kind, 0, &mut mapped);
        (hr >= 0).then_some(mapped)
    }

    pub(super) unsafe fn unmap(&self, resource: &Com) {
        let unmap: unsafe extern "system" fn(Raw, Raw, u32) = self.context.method(15);
        unmap(self.context.raw(), resource.raw(), 0);
    }

    /// Replaces the contents of a dynamic buffer.
    pub(super) unsafe fn write<T: Copy>(&self, buffer: &Com, values: &[T]) -> Result<(), String> {
        let mapped = self.map(buffer, MAP_WRITE_DISCARD).ok_or("map buffer")?;
        std::ptr::copy_nonoverlapping(values.as_ptr(), mapped.pData.cast::<T>(), values.len());
        self.unmap(buffer);
        Ok(())
    }

    fn upload_atlas(&self, atlas: &Atlas) {
        unsafe {
            let update: unsafe extern "system" fn(
                Raw,
                Raw,
                u32,
                *const D3D11_BOX,
                *const u8,
                u32,
                u32,
            ) = self.context.method(48);
            for u in &atlas.uploads {
                let region = D3D11_BOX {
                    left: u.x.into(),
                    top: u.y.into(),
                    front: 0,
                    right: u32::from(u.x) + u32::from(u.w),
                    bottom: u32::from(u.y) + u32::from(u.h),
                    back: 1,
                };
                let pixels = atlas.data.as_ptr().add(u.offset as usize);
                update(self.context.raw(), self.atlas.raw(), 0, &region, pixels, u.w.into(), 0);
            }
        }
    }

    /// Makes sure every image in the scene has a texture, then lets old ones go.
    fn load_images(&mut self, images: &[Image]) {
        self.textures.begin_frame();
        for image in images {
            if self.textures.touch(image.id()) {
                continue;
            }
            // The decoded pixels are freed as soon as the driver has them.
            let loaded = wic::load(image.source()).and_then(|bitmap| {
                let view = unsafe { create_image(&self.device, &self.context, &bitmap)? };
                // Four bytes a texel, plus a third for the mip chain.
                Ok((view, u64::from(bitmap.width) * u64::from(bitmap.height) * 16 / 3))
            });
            match loaded {
                Ok((view, bytes)) => {
                    self.images_loaded += 1;
                    self.textures.insert(image.id(), Some(view), bytes);
                }
                Err(message) => {
                    eprintln!("render: {message}");
                    self.textures.insert(image.id(), None, 0);
                }
            }
        }
        self.textures.evict(IDLE_IMAGE_BUDGET);
    }

    /// Grows by doubling; gives memory back when a much smaller frame follows.
    fn reserve(&mut self, instances: usize, data: usize) -> Result<(), String> {
        let wanted = instances.next_power_of_two().max(MIN_INSTANCES);
        if wanted > self.capacity || self.capacity > wanted * 8 {
            self.instances = unsafe {
                create_buffer(&self.device, wanted * size_of::<Instance>(), BIND_VERTEX)?
            };
            self.capacity = wanted;
        }
        let wanted = data.next_power_of_two().max(MIN_DATA);
        if wanted > self.data_capacity || self.data_capacity > wanted * 8 {
            unsafe {
                self.data = create_buffer(&self.device, wanted * 16, BIND_SHADER_RESOURCE)?;
                self.data_view = create_data_view(&self.device, &self.data, wanted)?;
            }
            self.data_capacity = wanted;
        }
        Ok(())
    }

    /// Records `plan` into `screen`. Only the plan's rectangles are touched.
    pub fn encode(
        &mut self,
        plan: &Plan<'_>,
        screen: (Raw, Raw),
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        self.upload_atlas(plan.atlas);
        self.load_images(plan.images);
        self.reserve(plan.instances.len(), plan.data.len())?;
        unsafe {
            self.write(&self.clip_constants, plan.clips)?;
            self.write(&self.instances, plan.instances)?;
            self.write(&self.data, plan.data)?;
        }

        let window = PxRect { x0: 0, y0: 0, x1: width as i32, y1: height as i32 };
        let screen = Target {
            texture: screen.0,
            view: screen.1,
            origin: (0, 0),
            size: (width, height),
            region: window,
        };
        self.compositor.begin_frame(plan.layers.len());
        let mut current = screen;
        let mut scissor = window;
        let mut dirty = true; // the pipeline needs binding
        let mut by_channel = false; // the target takes subpixel text
        // Where the screen was being drawn, to come back to after a layer.
        let mut screen_scissor = window;
        for cmd in plan.commands {
            match cmd.op {
                command::TARGET => {
                    if cmd.a == 0 {
                        (current, scissor) = (screen, screen_scissor);
                    } else {
                        let layer = cmd.a as usize - 1;
                        current = self.layer_target(layer, plan.layers[layer].bounds)?;
                        scissor = current.region;
                        self.clear(&current, scissor, [0.0; 4]);
                    }
                    dirty = true;
                }
                command::SCISSOR => {
                    scissor = plan.rects[cmd.a as usize];
                    screen_scissor = scissor;
                    self.clear(&current, scissor, plan.background.premultiplied());
                    dirty = true;
                }
                command::DRAW => {
                    if dirty {
                        let opaque = current.view == screen.view && plan.background.premultiplied()[3] >= 1.0;
                        unsafe { self.bind_scene(&current, scissor, opaque)? };
                        by_channel = opaque;
                        dirty = false;
                    }
                    let first = cmd.a as usize;
                    let run = &plan.instances[first..first + cmd.b as usize];
                    // Only text smoothed by thirds is blended by channel: that
                    // blend rounds unsteadily on some GPUs, and everything else
                    // must give the same pixels however much is redrawn.
                    let thirds = |i: &Instance| by_channel && i.params[2] == shape::SUBPIXEL && i.xform == 0;
                    let mut at = cmd.a;
                    for part in run.chunk_by(|a, b| thirds(a) == thirds(b)) {
                        let passes: &[&Com] =
                            if thirds(&part[0]) { &[&self.darken, &self.add] } else { &[&self.blend] };
                        for &state in passes {
                            unsafe {
                                self.set_blend(state);
                                self.draw(at, part.len() as u32, cmd.c);
                            }
                        }
                        at += part.len() as u32;
                    }
                }
                command::COMPOSITE => {
                    self.composite(plan, cmd.a as usize, &current, scissor)?;
                    if cmd.b != 0 {
                        self.compositor.done(plan, cmd.a as usize);
                    }
                    dirty = true;
                }
                command::BACKDROP => {
                    self.backdrop(&plan.backdrops[cmd.a as usize], &current, scissor)?;
                    dirty = true;
                }
                _ => {}
            }
        }
        self.compositor.end_frame();
        Ok(())
    }

    fn clear(&self, target: &Target, area: PxRect, color: [f32; 4]) {
        let (ox, oy) = target.origin;
        let rect = RECT {
            left: area.x0 - ox,
            top: area.y0 - oy,
            right: area.x1 - ox,
            bottom: area.y1 - oy,
        };
        unsafe {
            let clear: unsafe extern "system" fn(Raw, Raw, *const f32, *const RECT, u32) =
                self.context1.method(132);
            clear(self.context1.raw(), target.view, color.as_ptr(), &rect, 1);
        }
    }

    /// Render target, viewport and scissor, the latter given in screen pixels.
    pub(super) unsafe fn bind_target(&self, target: &Target, scissor: PxRect) {
        let c = self.context.raw();
        let set_targets: unsafe extern "system" fn(Raw, u32, *const Raw, Raw) =
            self.context.method(33);
        set_targets(c, 1, &target.view, null_mut());
        let set_viewports: unsafe extern "system" fn(Raw, u32, *const D3D11_VIEWPORT) =
            self.context.method(44);
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: target.size.0 as f32,
            Height: target.size.1 as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        set_viewports(c, 1, &viewport);
        let set_raster: unsafe extern "system" fn(Raw, Raw) = self.context.method(43);
        set_raster(c, self.rasterizer.raw());
        let set_scissor: unsafe extern "system" fn(Raw, u32, *const RECT) = self.context.method(45);
        let (ox, oy) = target.origin;
        let rect = RECT {
            left: scissor.x0 - ox,
            top: scissor.y0 - oy,
            right: scissor.x1 - ox,
            bottom: scissor.y1 - oy,
        };
        set_scissor(c, 1, &rect);
    }

    /// `opaque`: nothing under this target will show through it, so text may
    /// be smoothed by thirds of a pixel.
    unsafe fn bind_scene(&self, target: &Target, scissor: PxRect, opaque: bool) -> Result<(), String> {
        let (w, h) = target.size;
        let constants = [
            1.0 / w as f32,
            1.0 / h as f32,
            target.origin.0 as f32,
            target.origin.1 as f32,
            if opaque { 1.0 } else { 0.0 },
            0.0,
            0.0,
            0.0,
        ];
        self.write(&self.target_constants, &[constants])?;
        self.bind_target(target, scissor);
        let ctx = &self.context;
        let c = ctx.raw();
        let set_layout: unsafe extern "system" fn(Raw, Raw) = ctx.method(17);
        set_layout(c, self.layout.raw());
        let set_vertices: unsafe extern "system" fn(
            Raw,
            u32,
            u32,
            *const Raw,
            *const u32,
            *const u32,
        ) = ctx.method(18);
        let stride = size_of::<Instance>() as u32;
        set_vertices(c, 0, 1, &self.instances.raw(), &stride, &0);
        let set_topology: unsafe extern "system" fn(Raw, u32) = ctx.method(24);
        set_topology(c, 5); // triangle strip
        type SetShader = unsafe extern "system" fn(Raw, Raw, *const Raw, u32);
        let set_vs: SetShader = ctx.method(11);
        set_vs(c, self.vertex_shader.raw(), null(), 0);
        let set_ps: SetShader = ctx.method(9);
        set_ps(c, self.pixel_shader.raw(), null(), 0);

        let constants = [self.target_constants.raw(), self.clip_constants.raw()];
        let vs_constants: SetSlots = ctx.method(7);
        vs_constants(c, 0, 2, constants.as_ptr());
        let ps_constants: SetSlots = ctx.method(16);
        ps_constants(c, 0, 2, constants.as_ptr());
        let ps_resources: SetSlots = ctx.method(8);
        ps_resources(c, 0, 1, &self.atlas_view.raw());
        ps_resources(c, 2, 1, &self.data_view.raw());
        let vs_resources: SetSlots = ctx.method(25);
        vs_resources(c, 2, 1, &self.data_view.raw());
        let set_samplers: SetSlots = ctx.method(10);
        set_samplers(c, 0, 1, &self.sampler.raw());
        Ok(())
    }

    unsafe fn set_blend(&self, state: &Com) {
        let set: unsafe extern "system" fn(Raw, Raw, *const f32, u32) = self.context.method(35);
        set(self.context.raw(), state.raw(), null(), u32::MAX);
    }

    unsafe fn draw(&self, first: u32, count: u32, image: u32) {
        if image != 0 {
            let view = self.textures.get(image).and_then(Option::as_ref);
            let ps_resources: SetSlots = self.context.method(8);
            ps_resources(self.context.raw(), 1, 1, &view.unwrap_or(&self.blank).raw());
        }
        let draw: unsafe extern "system" fn(Raw, u32, u32, u32, u32) = self.context.method(21);
        draw(self.context.raw(), 4, count, 0, first);
    }

    pub fn render_target(&self, texture: &Com) -> Result<Com, String> {
        unsafe { create_target(&self.device, texture) }
    }

    /// An off-screen BGRA target, for tests and screenshots.
    pub fn offscreen(&self, width: u32, height: u32) -> Result<Surface, String> {
        Surface::new(&self.device, width, height)
    }

    /// Copies a BGRA texture back to the CPU, tightly packed.
    pub fn read(&self, texture: &Com, width: u32, height: u32) -> Result<Vec<u8>, String> {
        unsafe {
            let staging = create_texture(
                &self.device,
                width,
                height,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                USAGE_STAGING,
                0,
                CPU_READ,
            )?;
            let copy: unsafe extern "system" fn(Raw, Raw, Raw) = self.context.method(47);
            copy(self.context.raw(), staging.raw(), texture.raw());
            let mapped = self.map(&staging, MAP_READ).ok_or("map staging")?;
            let row = width as usize * 4;
            let mut out = Vec::with_capacity(row * height as usize);
            for y in 0..height as usize {
                let start = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                out.extend_from_slice(std::slice::from_raw_parts(start, row));
            }
            self.unmap(&staging);
            Ok(out)
        }
    }

    /// Unbinds everything, so no reference to a back buffer survives.
    fn unbind(&self) {
        unsafe {
            let clear: unsafe extern "system" fn(Raw) = self.context.method(110);
            clear(self.context.raw());
            let flush: unsafe extern "system" fn(Raw) = self.context.method(111);
            flush(self.context.raw());
        }
    }

    /// Whether this device was used for things the scene no longer asks for.
    /// The driver keeps their memory until the device itself is released:
    /// neither `Trim` nor heap compaction returns it.
    pub fn holds_more_than(&self, scene: Demand) -> bool {
        self.compositor.used() && !scene.effects
            || self.images_loaded > scene.images
            || self.capacity >= LARGE_INSTANCES && self.capacity / 4 > scene.instances
    }

    /// Drops textures that are not on screen and every off-screen surface, and
    /// asks the driver to release its internal scratch allocations.
    pub fn trim(&mut self) {
        self.textures.evict(0);
        self.compositor.trim();
        self.unbind();
        unsafe {
            if let Ok(dxgi) = self.device.query(&IID_IDXGI_DEVICE3) {
                let trim: unsafe extern "system" fn(Raw) = dxgi.method(17);
                trim(dxgi.raw());
            }
        }
    }
}

/// Keeps a composition visual showing the swap chain.
struct Composition {
    device: Com,
    _target: Com,
    _visual: Com,
}

/// A flip-model swap chain presented with dirty rectangles: the system copies
/// the untouched pixels from the previous frame, so we never redraw them.
pub struct Swapchain {
    chain: Com,
    /// The back buffer and a view of it.
    target: Option<(Com, Com)>,
    waitable: HANDLE,
    /// Present only for windows with per-pixel transparency.
    composition: Option<Composition>,
    pub width: u32,
    pub height: u32,
}

pub enum PresentError {
    DeviceLost,
    Other(String),
}

impl Swapchain {
    /// With `transparent`, alpha reaches the desktop; the window must have been
    /// created without a redirection surface.
    pub fn new(
        gpu: &Gpu,
        hwnd: HWND,
        width: u32,
        height: u32,
        transparent: bool,
    ) -> Result<Swapchain, String> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: 0,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: 0x20, // render target output
            BufferCount: 2,
            Scaling: if transparent { 0 } else { 1 }, // stretch or none
            SwapEffect: 3, // flip sequential: keeps contents for dirty rects
            AlphaMode: if transparent { 1 } else { 0 }, // premultiplied
            Flags: SWAPCHAIN_WAITABLE,
        };
        unsafe {
            let base = if transparent {
                let create: unsafe extern "system" fn(
                    Raw,
                    Raw,
                    *const DXGI_SWAP_CHAIN_DESC1,
                    Raw,
                    *mut Raw,
                ) -> HRESULT = gpu.factory.method(24);
                Com::create("CreateSwapChainForComposition", |out| {
                    create(gpu.factory.raw(), gpu.device.raw(), &desc, null_mut(), out)
                })?
            } else {
                let create: unsafe extern "system" fn(
                    Raw,
                    Raw,
                    HWND,
                    *const DXGI_SWAP_CHAIN_DESC1,
                    *const c_void,
                    Raw,
                    *mut Raw,
                ) -> HRESULT = gpu.factory.method(15);
                Com::create("CreateSwapChainForHwnd", |out| {
                    create(gpu.factory.raw(), gpu.device.raw(), hwnd, &desc, null(), null_mut(), out)
                })?
            };
            let chain = base.query(&IID_IDXGI_SWAPCHAIN2)?;
            let composition =
                if transparent { Some(compose(gpu, hwnd, &chain)?) } else { None };
            let no_alt_enter: unsafe extern "system" fn(Raw, HWND, u32) -> HRESULT =
                gpu.factory.method(8);
            no_alt_enter(gpu.factory.raw(), hwnd, 2);
            let set_latency: unsafe extern "system" fn(Raw, u32) -> HRESULT = chain.method(31);
            set_latency(chain.raw(), 1);
            let get_waitable: unsafe extern "system" fn(Raw) -> HANDLE = chain.method(33);
            let waitable = get_waitable(chain.raw());
            Ok(Swapchain { chain, target: None, waitable, composition, width, height })
        }
    }

    /// Blocks until the display can accept another frame. Call once per present.
    pub fn wait(&self) {
        unsafe {
            WaitForSingleObject(self.waitable, 100);
        }
    }

    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<(), PresentError> {
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        // Every reference to the old buffers must go first.
        self.target = None;
        gpu.unbind();
        unsafe {
            let resize: unsafe extern "system" fn(Raw, u32, u32, u32, u32, u32) -> HRESULT =
                self.chain.method(13);
            check(resize(self.chain.raw(), 0, width, height, 0, SWAPCHAIN_WAITABLE))?;
            if let Some(composition) = &self.composition {
                let commit: unsafe extern "system" fn(Raw) -> HRESULT = composition.device.method(3);
                check(commit(composition.device.raw()))?;
            }
        }
        (self.width, self.height) = (width, height);
        Ok(())
    }

    pub fn present(&mut self, gpu: &mut Gpu, plan: &Plan<'_>) -> Result<(), PresentError> {
        if self.target.is_none() {
            let back = unsafe {
                let get: unsafe extern "system" fn(Raw, u32, *const GUID, *mut Raw) -> HRESULT =
                    self.chain.method(9);
                Com::create("GetBuffer", |out| {
                    get(self.chain.raw(), 0, &IID_ID3D11_TEXTURE2D, out)
                })
            }
            .map_err(PresentError::Other)?;
            let view = gpu.render_target(&back).map_err(PresentError::Other)?;
            self.target = Some((back, view));
        }
        let (texture, view) = self.target.as_ref().unwrap();
        gpu.encode(plan, (texture.raw(), view.raw()), self.width, self.height)
            .map_err(PresentError::Other)?;

        let params = DXGI_PRESENT_PARAMETERS {
            DirtyRectsCount: if plan.full { 0 } else { plan.rects.len() as u32 },
            pDirtyRects: if plan.full { null() } else { plan.rects.as_ptr().cast() },
            pScrollRect: null(),
            pScrollOffset: null(),
        };
        unsafe {
            let present: unsafe extern "system" fn(
                Raw,
                u32,
                u32,
                *const DXGI_PRESENT_PARAMETERS,
            ) -> HRESULT = self.chain.method(22);
            check(present(self.chain.raw(), 1, 0, &params))
        }
    }
}

impl Drop for Swapchain {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.waitable);
        }
    }
}

unsafe fn compose(gpu: &Gpu, hwnd: HWND, chain: &Com) -> Result<Composition, String> {
    let dxgi = gpu.device.query(&IID_IDXGI_DEVICE)?;
    let device = Com::create("DCompositionCreateDevice", |out| {
        DCompositionCreateDevice(dxgi.raw(), &IID_IDCOMPOSITION_DEVICE, out)
    })?;
    let create_target: unsafe extern "system" fn(Raw, HWND, i32, *mut Raw) -> HRESULT =
        device.method(6);
    let target = Com::create("CreateTargetForHwnd", |out| {
        create_target(device.raw(), hwnd, 1, out)
    })?;
    let create_visual: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT = device.method(7);
    let visual = Com::create("CreateVisual", |out| create_visual(device.raw(), out))?;
    let set_content: unsafe extern "system" fn(Raw, Raw) -> HRESULT = visual.method(15);
    let set_root: unsafe extern "system" fn(Raw, Raw) -> HRESULT = target.method(3);
    let commit: unsafe extern "system" fn(Raw) -> HRESULT = device.method(3);
    let ok = set_content(visual.raw(), chain.raw()) >= 0
        && set_root(target.raw(), visual.raw()) >= 0
        && commit(device.raw()) >= 0;
    if !ok {
        return Err("cannot set up window composition".into());
    }
    Ok(Composition { device, _target: target, _visual: visual })
}

fn check(hr: HRESULT) -> Result<(), PresentError> {
    match hr as u32 {
        0x887A_0005 | 0x887A_0007 => Err(PresentError::DeviceLost),
        _ if hr < 0 => Err(PresentError::Other(format!("DXGI error {hr:#010x}"))),
        _ => Ok(()),
    }
}

unsafe fn pick_adapter(factory: &Com, preference: GpuPreference) -> Option<Com> {
    let factory6 = factory.query(&IID_IDXGI_FACTORY6).ok()?;
    let by_preference: unsafe extern "system" fn(Raw, u32, u32, *const GUID, *mut Raw) -> HRESULT =
        factory6.method(29);
    let preference = match preference {
        GpuPreference::LowPower => 1,
        GpuPreference::HighPerformance => 2,
    };
    Com::create("EnumAdapterByGpuPreference", |out| {
        by_preference(factory6.raw(), 0, preference, &IID_IDXGI_ADAPTER1, out)
    })
    .ok()
}

fn describe(adapter: &Com) -> String {
    unsafe {
        let get: unsafe extern "system" fn(Raw, *mut DXGI_ADAPTER_DESC1) -> HRESULT =
            adapter.method(10);
        let mut desc: DXGI_ADAPTER_DESC1 = std::mem::zeroed();
        if get(adapter.raw(), &mut desc) < 0 {
            return "unknown GPU".into();
        }
        let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(128);
        String::from_utf16_lossy(&desc.Description[..end])
    }
}

/// The chosen adapter, or the WARP software rasteriser where there is none.
unsafe fn create_device(adapter: Option<&Com>) -> Result<(Com, Com), String> {
    let levels = [0xb000u32]; // feature level 11_0
    let (adapter, driver_type) = match adapter {
        Some(a) => (a.raw(), 0), // unknown: required with an explicit adapter
        None => (null_mut(), 5), // WARP
    };
    let mut context: Raw = null_mut();
    let device = Com::create("D3D11CreateDevice", |out| {
        D3D11CreateDevice(
            adapter,
            driver_type,
            null_mut(),
            DEVICE_FLAGS,
            levels.as_ptr(),
            1,
            7,
            out,
            null_mut(),
            &mut context,
        )
    })?;
    let context = Com::create("immediate context", |out| {
        *out = context;
        0
    })?;
    Ok((device, context))
}

/// Vertex shaders are created by slot 12, pixel shaders by slot 15.
pub(super) unsafe fn create_shader(device: &Com, slot: usize, code: &[u8]) -> Result<Com, String> {
    let create: unsafe extern "system" fn(Raw, *const u8, usize, Raw, *mut Raw) -> HRESULT =
        device.method(slot);
    Com::create("CreateShader", |out| {
        create(device.raw(), code.as_ptr(), code.len(), null_mut(), out)
    })
}

pub(super) unsafe fn create_view(device: &Com, texture: &Com) -> Result<Com, String> {
    let create: unsafe extern "system" fn(Raw, Raw, *const c_void, *mut Raw) -> HRESULT =
        device.method(7);
    Com::create("CreateShaderResourceView", |out| {
        create(device.raw(), texture.raw(), null(), out)
    })
}

pub(super) unsafe fn create_target(device: &Com, texture: &Com) -> Result<Com, String> {
    let create: unsafe extern "system" fn(Raw, Raw, *const c_void, *mut Raw) -> HRESULT =
        device.method(9);
    Com::create("CreateRenderTargetView", |out| {
        create(device.raw(), texture.raw(), null(), out)
    })
}

unsafe fn create_data_view(device: &Com, buffer: &Com, slots: usize) -> Result<Com, String> {
    let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
        ViewDimension: 1, // buffer
        FirstElement: 0,
        NumElements: slots as u32,
        unused: [0; 2],
    };
    let create: unsafe extern "system" fn(
        Raw,
        Raw,
        *const D3D11_SHADER_RESOURCE_VIEW_DESC,
        *mut Raw,
    ) -> HRESULT = device.method(7);
    Com::create("data view", |out| create(device.raw(), buffer.raw(), &desc, out))
}

/// A mipmapped texture, so that shrunk images do not shimmer.
unsafe fn create_image(device: &Com, context: &Com, bitmap: &wic::Bitmap) -> Result<Com, String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: bitmap.width,
        Height: bitmap.height,
        MipLevels: 0, // the whole chain
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: USAGE_DEFAULT,
        BindFlags: BIND_SHADER_RESOURCE | BIND_RENDER_TARGET,
        CPUAccessFlags: 0,
        MiscFlags: 0x1, // allow GenerateMips
    };
    let create: unsafe extern "system" fn(
        Raw,
        *const D3D11_TEXTURE2D_DESC,
        *const c_void,
        *mut Raw,
    ) -> HRESULT = device.method(5);
    let texture = Com::create("image texture", |out| create(device.raw(), &desc, null(), out))?;
    let update: unsafe extern "system" fn(
        Raw,
        Raw,
        u32,
        *const D3D11_BOX,
        *const u8,
        u32,
        u32,
    ) = context.method(48);
    update(context.raw(), texture.raw(), 0, null(), bitmap.bgra.as_ptr(), bitmap.width * 4, 0);
    let view = create_view(device, &texture)?;
    let generate: unsafe extern "system" fn(Raw, Raw) = context.method(54);
    generate(context.raw(), view.raw());
    Ok(view)
}

pub(super) unsafe fn create_buffer(device: &Com, bytes: usize, bind: u32) -> Result<Com, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes as u32,
        Usage: USAGE_DYNAMIC,
        BindFlags: bind,
        CPUAccessFlags: CPU_WRITE,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let create: unsafe extern "system" fn(
        Raw,
        *const D3D11_BUFFER_DESC,
        *const c_void,
        *mut Raw,
    ) -> HRESULT = device.method(3);
    Com::create("CreateBuffer", |out| create(device.raw(), &desc, null(), out))
}

pub(super) unsafe fn create_texture(
    device: &Com,
    width: u32,
    height: u32,
    format: u32,
    usage: u32,
    bind: u32,
    cpu: u32,
) -> Result<Com, String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: usage,
        BindFlags: bind,
        CPUAccessFlags: cpu,
        MiscFlags: 0,
    };
    let create: unsafe extern "system" fn(
        Raw,
        *const D3D11_TEXTURE2D_DESC,
        *const c_void,
        *mut Raw,
    ) -> HRESULT = device.method(5);
    Com::create("CreateTexture2D", |out| create(device.raw(), &desc, null(), out))
}
