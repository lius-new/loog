//! Window-less rendering for screenshots, pixel tests and benchmarks. It runs
//! the same engine and GPU code as the window does.

use super::compositor::Surface;
use super::d3d11::{Gpu, GpuPreference};
use super::gdi::GdiRasterizer;
use super::FONT;
use crate::engine::{Engine, Viewport};
use crate::App;

pub struct Offscreen {
    gpu: Gpu,
    engine: Engine,
    raster: GdiRasterizer,
    width: u32,
    height: u32,
    scale: f32,
    /// Receives partial redraws, like the swap chain.
    screen: Surface,
    /// Receives full redraws, as the ground truth.
    reference: Surface,
}

impl Offscreen {
    pub fn new(width: u32, height: u32, scale: f32, gpu: GpuPreference) -> Result<Self, String> {
        let gpu = Gpu::new(gpu)?;
        let screen = gpu.offscreen(width, height)?;
        let reference = gpu.offscreen(width, height)?;
        Ok(Offscreen {
            gpu,
            engine: Engine::new(true),
            raster: GdiRasterizer::new(FONT),
            width,
            height,
            scale,
            screen,
            reference,
        })
    }

    pub fn adapter(&self) -> &str {
        &self.gpu.adapter_name
    }

    pub fn stats(&self) -> crate::Stats {
        self.engine.stats
    }

    /// Renders one frame the way the window would. Returns `false` if nothing
    /// changed.
    pub fn frame(&mut self, app: &mut dyn App, time: f64) -> Result<bool, String> {
        let view = Viewport { width: self.width, height: self.height, scale: self.scale };
        let Some(plan) =
            self.engine.build(app, &mut self.raster, &view, time, &self.gpu.adapter_name)
        else {
            return Ok(false);
        };
        let screen = (self.screen.texture.raw(), self.screen.view.raw());
        self.gpu.encode(&plan, screen, self.width, self.height)?;
        self.engine.atlas.uploads_done();
        Ok(true)
    }

    /// BGRA pixels of the partially updated target.
    pub fn pixels(&self) -> Result<Vec<u8>, String> {
        self.gpu.read(&self.screen.texture, self.width, self.height)
    }

    /// Redraws the last scene from scratch and counts the pixels that differ
    /// from the partially updated target.
    pub fn verify(&mut self) -> Result<usize, String> {
        let plan = self.engine.replay();
        let reference = (self.reference.texture.raw(), self.reference.view.raw());
        self.gpu.encode(&plan, reference, self.width, self.height)?;
        self.engine.atlas.uploads_done();
        let truth = self.gpu.read(&self.reference.texture, self.width, self.height)?;
        let shown = self.pixels()?;
        // One level is how the edge of a glyph may round in a smaller pass.
        let differs = |(a, b): &(&[u8], &[u8])| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 1);
        Ok(shown.chunks(4).zip(truth.chunks(4)).filter(differs).count())
    }
}
