//! Platform-independent frame builder. A backend only has to execute the
//! commands of a [`Plan`].

use crate::desktop::Request;
use crate::preferences::Preferences;
use crate::atlas::{Atlas, Rasterizer};
use crate::canvas::{Canvas, Requests};
use crate::damage::{expand, Damage, Layout, PxRect};
use crate::image::Image;
use crate::scene::{Backdrop, DrawList, Instance, Layer, Op};
use crate::style::{Color, Cursor};
use crate::App;
use std::time::Duration;

/// Figures from the previous frame.
#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    /// Frames that reached the screen.
    pub frames: u64,
    pub instances: u32,
    /// Instances actually submitted after damage culling.
    pub drawn: u32,
    /// Share of the window that was redrawn, 0..=100.
    pub dirty_percent: f32,
    /// CPU time to build and diff the frame. Zero where no clock exists.
    pub cpu_us: u32,
    /// Private bytes of the process, where the platform can tell.
    pub private_bytes: u64,
}

pub struct FrameInfo<'a> {
    /// Logical pixels.
    pub width: f32,
    pub height: f32,
    /// Seconds since start.
    pub time: f64,
    pub stats: Stats,
    /// GPU in use.
    pub adapter: &'a str,
    pub maximized: bool,
    pub preferences: Preferences,
}

/// What a command's `op` means.
pub mod command {
    /// Draw into the screen (`a` = 0) or clear and draw into layer `a - 1`.
    pub const TARGET: u32 = 0;
    /// Restrict to `rects[a]` and clear it with the background.
    pub const SCISSOR: u32 = 1;
    /// `b` instances from `a`, sampling image `c` if not 0.
    pub const DRAW: u32 = 2;
    /// Lay layer `a`, rendered earlier, on the current target.
    pub const COMPOSITE: u32 = 3;
    /// Blur and tint what the current target holds, per `backdrops[a]`.
    pub const BACKDROP: u32 = 4;
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Command {
    pub op: u32,
    pub a: u32,
    pub b: u32,
    pub c: u32,
}

/// What drawing the current scene takes of a device, so that a backend can tell
/// what it no longer needs.
#[derive(Clone, Copy)]
pub struct Demand {
    pub effects: bool,
    pub images: usize,
    pub instances: usize,
}

/// Everything a backend needs for one frame.
pub struct Plan<'a> {
    /// The whole window is redrawn; do not pass dirty rectangles to present.
    pub full: bool,
    pub rects: &'a [PxRect],
    /// In order: first the layers, then the screen.
    pub commands: &'a [Command],
    pub instances: &'a [Instance],
    pub data: &'a [[f32; 4]],
    pub clips: &'a [crate::scene::Clip],
    pub layers: &'a [Layer],
    pub backdrops: &'a [Backdrop],
    /// Images used anywhere in the scene, not only in the redrawn parts.
    pub images: &'a [Image],
    /// Glyph regions to copy to the GPU first.
    pub atlas: &'a Atlas,
    pub background: Color,
}

pub struct Viewport {
    /// Physical pixels.
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// Turns a laid-out draw list into commands.
#[derive(Default)]
struct Emitter {
    commands: Vec<Command>,
    /// Instances surviving damage culling, in draw order.
    culled: Vec<Instance>,
    needed: Vec<bool>,
    order: Vec<usize>,
    submitted: u32,
    /// Layers are rendered just before they are composited, not all first.
    lazy: bool,
    /// For each layer of the screen itself: the first and last rectangle it
    /// is composited in.
    seen: Vec<[usize; 2]>,
    /// The rectangle being drawn.
    rect: usize,
}

/// Up to this many, all layers are rendered before the screen, which switches
/// targets least. Beyond it each waits until it is wanted, so that only a few
/// surfaces are in use at a time.
const EAGER_LAYERS: usize = 4;

impl Emitter {
    fn push(&mut self, op: u32, a: u32, b: u32, c: u32) {
        self.commands.push(Command { op, a, b, c });
    }

    /// Splits a run only where a second image needs the texture slot; all
    /// other instances ignore the bound image, so they ride along.
    fn batch(&mut self, instances: &[Instance], first: usize) {
        let (mut start, mut image) = (0, 0);
        for (i, instance) in instances.iter().enumerate() {
            let used = instance.image();
            if used != 0 && used != image {
                if image != 0 {
                    self.push(command::DRAW, (first + start) as u32, (i - start) as u32, image);
                    start = i;
                }
                image = used;
            }
        }
        let count = instances.len() - start;
        if count > 0 {
            self.push(command::DRAW, (first + start) as u32, count as u32, image);
            self.submitted += instances.len() as u32;
        }
    }

    /// Draws `range`; with `cull`, only what touches it, from a copy.
    fn run(
        &mut self,
        list: &DrawList,
        layout: &Layout,
        range: std::ops::Range<usize>,
        cull: Option<PxRect>,
    ) {
        let Some(area) = cull else {
            return self.batch(&list.instances[range.clone()], range.start);
        };
        let first = self.culled.len();
        for i in range {
            if layout.bounds[i].intersects(&area) {
                self.culled.push(list.instances[i]);
            }
        }
        let culled = std::mem::take(&mut self.culled);
        self.batch(&culled[first..], first);
        self.culled = culled;
    }

    /// The direct contents of a layer, or of the screen.
    fn scope(
        &mut self,
        list: &DrawList,
        layout: &Layout,
        layer: Option<usize>,
        cull: Option<PxRect>,
    ) {
        let (mut op, end_op, mut at, last) = match layer {
            None => (0, list.ops.len(), 0, list.instances.len()),
            Some(l) => {
                let s = layout.spans[l];
                (s.begin_op + 1, s.end_op, s.first, s.last)
            }
        };
        let visible = |r: PxRect| !r.is_empty() && cull.is_none_or(|c| r.intersects(&c));
        while op < end_op {
            let (position, event) = list.ops[op];
            self.run(list, layout, at..position as usize, cull);
            at = position as usize;
            match event {
                Op::Begin(child) => {
                    let c = child as usize;
                    if list.layers[c].is_mask == 0 && visible(layout.outputs[c]) {
                        // Its surfaces may be reused once nothing will read
                        // them again.
                        let mut done = self.lazy;
                        if self.lazy && layer.is_none() {
                            let [first, last] = self.seen[c];
                            if self.rect == first {
                                self.render(list, layout, c, cull.is_some());
                                self.push(command::TARGET, 0, 0, 0);
                            }
                            done = self.rect == last;
                        }
                        self.push(command::COMPOSITE, child, u32::from(done), 0);
                    }
                    let s = layout.spans[c];
                    (op, at) = (s.end_op + 1, s.last);
                    continue;
                }
                Op::Backdrop(b) => {
                    if visible(layout.drops[b as usize]) {
                        self.push(command::BACKDROP, b, 0, 0);
                    }
                }
                Op::End(_) => {}
            }
            op += 1;
        }
        self.run(list, layout, at..last, cull);
    }

    /// Renders a layer, after whatever it composites or is masked by.
    fn render(&mut self, list: &DrawList, layout: &Layout, l: usize, partial: bool) {
        for child in l + 1..list.layers.len() {
            if layout.spans[child].parent == l + 1 && self.needed[child] {
                self.render(list, layout, child, partial);
            }
        }
        self.push(command::TARGET, l as u32 + 1, 0, 0);
        self.scope(list, layout, Some(l), partial.then_some(list.layers[l].bounds));
    }

    /// `partial` culls to the rectangles, copying instances.
    fn emit(&mut self, list: &DrawList, layout: &Layout, rects: &[PxRect], partial: bool) {
        self.commands.clear();
        self.culled.clear();
        self.submitted = 0;

        // Parents come before children, so one pass settles who is needed.
        self.needed.clear();
        for (l, layer) in list.layers.iter().enumerate() {
            let output = layout.outputs[l];
            let needed = !layer.bounds.is_empty()
                && match layout.spans[l].parent {
                    0 => rects.iter().any(|r| r.intersects(&output)),
                    p => self.needed[p - 1] && (layer.is_mask != 0 || !output.is_empty()),
                };
            self.needed.push(needed);
        }
        // Inner layers end first, and must be rendered first.
        self.order.clear();
        self.order.extend((0..list.layers.len()).filter(|&l| self.needed[l]));
        self.order.sort_by_key(|&l| layout.spans[l].end_op);
        self.lazy = self.order.len() > EAGER_LAYERS;
        if self.lazy {
            self.seen.clear();
            self.seen.resize(list.layers.len(), [usize::MAX; 2]);
            for (index, r) in rects.iter().enumerate() {
                for (seen, output) in self.seen.iter_mut().zip(&layout.outputs) {
                    if !output.is_empty() && (!partial || output.intersects(r)) {
                        *seen = [seen[0].min(index), index];
                    }
                }
            }
        } else {
            let order = std::mem::take(&mut self.order);
            for &l in &order {
                self.push(command::TARGET, l as u32 + 1, 0, 0);
                self.scope(list, layout, Some(l), partial.then_some(list.layers[l].bounds));
            }
            self.order = order;
        }

        self.push(command::TARGET, 0, 0, 0);
        for (index, r) in rects.iter().enumerate() {
            self.rect = index;
            self.push(command::SCISSOR, index as u32, 0, 0);
            self.scope(list, layout, None, partial.then_some(*r));
        }
    }
}

/// Above this many primitives, finding what changed is worth avoiding when the
/// answer keeps being "everything".
const BUSY_INSTANCES: usize = 16 << 10;
/// Full redraws in a row before a scene counts as busy.
const BUSY_AFTER: u32 = 4;
/// Frames then redrawn whole without looking.
const BUSY_SKIP: u32 = 30;

#[derive(Default)]
pub struct Engine {
    /// As the host last read them; passed on to every draw.
    pub preferences: Preferences,
    /// Whether the window fills its screen, passed on to every draw.
    pub maximized: bool,
    pub atlas: Atlas,
    pub stats: Stats,
    list: DrawList,
    layout: Layout,
    damage: Damage,
    rects: Vec<PxRect>,
    emitter: Emitter,
    requests: Requests,
    background: Color,
    size: (u32, u32),
    invalid: bool,
    /// Whether the target keeps the previous frame, enabling partial redraw.
    preserves: bool,
    /// Consecutive frames that changed most of the window.
    streak: u32,
    /// Frames left to redraw without looking for changes.
    skip: u32,
}

impl Engine {
    pub fn new(preserves_content: bool) -> Self {
        Engine { preserves: preserves_content, invalid: true, ..Default::default() }
    }

    /// The target lost its contents (resize, expose, device reset).
    pub fn invalidate(&mut self) {
        self.invalid = true;
    }

    /// The GPU resources are gone, atlas included.
    pub fn device_lost(&mut self) {
        self.atlas.reset();
        self.invalid = true;
    }

    /// What draws have asked of the desktop, each once.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests.desktop)
    }

    /// When the last draw asked to be repeated: zero means next vertical blank.
    pub fn redraw_after(&self) -> Option<Duration> {
        self.requests.redraw
    }

    /// The cursor the last draw asked for.
    /// What the last draw asked to have copied, once.
    pub fn take_copy(&mut self) -> Option<String> {
        self.requests.copy.take()
    }

    pub fn cursor(&self) -> Cursor {
        self.requests.cursor
    }

    /// Where the last draw said text is being typed.
    pub fn text_input(&self) -> Option<PxRect> {
        self.requests.text_input
    }

    /// Every image of the last built scene.
    /// What the whole current scene asks of a device, culled parts included.
    pub fn demand(&self) -> Demand {
        Demand {
            effects: !self.list.layers.is_empty() || !self.list.backdrops.is_empty(),
            images: self.list.images.len(),
            instances: self.list.instances.len(),
        }
    }

    pub fn images(&self) -> &[Image] {
        &self.list.images
    }

    /// Returns `None` when no pixel would change.
    pub fn build(
        &mut self,
        app: &mut dyn App,
        raster: &mut dyn Rasterizer,
        view: &Viewport,
        time: f64,
        adapter: &str,
    ) -> Option<Plan<'_>> {
        let info = FrameInfo {
            width: view.width as f32 / view.scale,
            height: view.height as f32 / view.scale,
            time,
            stats: self.stats,
            adapter,
            maximized: self.maximized,
            preferences: self.preferences,
        };
        for attempt in 0..2 {
            let mut canvas = Canvas::new(
                &mut self.list,
                &mut self.atlas,
                raster,
                &mut self.requests,
                view.width,
                view.height,
                view.scale,
            );
            app.draw(&mut canvas, &info);
            if self.requests.refaced {
                self.invalid = true;
            }
            if !self.atlas.overflow {
                break;
            }
            // Old glyph coordinates are now meaningless: start over once.
            if attempt == 0 {
                self.atlas.reset();
                self.invalid = true;
            }
        }
        self.atlas.overflow = false;

        let background = app.background();
        if background != self.background {
            self.background = background;
            self.invalid = true;
        }
        self.size = (view.width, view.height);
        let window = PxRect { x0: 0, y0: 0, x1: view.width as i32, y1: view.height as i32 };
        // Layers and backdrops need the layout, so only plain scenes skip.
        let plain = self.list.instances.len() >= BUSY_INSTANCES
            && self.list.layers.is_empty()
            && self.list.backdrops.is_empty();
        let (dirty, full) = if plain && self.skip > 0 {
            self.skip -= 1;
            (window.area(), true)
        } else {
            self.layout.update(&mut self.list, view.width, view.height);
            self.damage.update(&self.list, &self.layout, view.width, view.height, &mut self.rects);
            if !self.invalid && self.rects.is_empty() {
                self.streak = 0;
                return None;
            }
            expand(&mut self.rects, &self.layout.roots);
            let dirty: u64 = self.rects.iter().map(PxRect::area).sum();
            // Past about two thirds, culling and partial present stop paying off.
            let mostly = dirty * 3 > window.area() * 2;
            self.streak = if mostly { self.streak + 1 } else { 0 };
            if plain && self.streak >= BUSY_AFTER {
                self.skip = BUSY_SKIP;
                self.damage.forget();
                // Two frames of looking are enough to decide again.
                self.streak = BUSY_AFTER - 2;
            }
            (dirty, self.invalid || !self.preserves || mostly)
        };
        self.invalid = false;
        if full {
            self.rects.clear();
            self.rects.push(window);
        }
        self.emitter.emit(&self.list, &self.layout, &self.rects, !full);

        self.stats.frames += 1;
        self.stats.instances = self.list.instances.len() as u32;
        self.stats.drawn = self.emitter.submitted;
        self.stats.dirty_percent =
            if full { 100.0 } else { dirty as f32 * 100.0 / window.area().max(1) as f32 };
        Some(self.plan(full))
    }

    fn plan(&self, full: bool) -> Plan<'_> {
        Plan {
            full,
            rects: &self.rects,
            commands: &self.emitter.commands,
            instances: if full { &self.list.instances } else { &self.emitter.culled },
            data: &self.list.data,
            clips: &self.list.clips,
            layers: &self.list.layers,
            backdrops: &self.list.backdrops,
            images: &self.list.images,
            atlas: &self.atlas,
            background: self.background,
        }
    }

    /// A plan that redraws the last built scene from scratch, to check partial
    /// redraws against. The next [`Engine::build`] starts afresh.
    pub fn replay(&mut self) -> Plan<'_> {
        self.rects.clear();
        self.rects.push(PxRect { x0: 0, y0: 0, x1: self.size.0 as i32, y1: self.size.1 as i32 });
        self.emitter.emit(&self.list, &self.layout, &self.rects, false);
        self.plan(true)
    }

    /// Releases memory grown by a heavy frame. Call when going idle.
    pub fn shrink(&mut self) {
        let keep = self.stats.instances as usize * 2;
        self.list.instances.shrink_to(keep);
        self.layout.bounds.shrink_to(keep);
        self.emitter.culled = Vec::new();
        self.damage.shrink();
        self.atlas.shrink();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::GlyphMetrics;
    use crate::scene::{paint, shape};
    use crate::style::{LayerStyle, Rect};
    use crate::Event;

    struct NoFont;

    impl Rasterizer for NoFont {
        fn rasterize(&mut self, _: char, _: u16, _: &mut Vec<u8>) -> GlyphMetrics {
            GlyphMetrics::default()
        }
    }

    /// Every character is ten pixels wide.
    struct Fixed;

    impl Rasterizer for Fixed {
        fn rasterize(&mut self, _: char, _: u16, _: &mut Vec<u8>) -> GlyphMetrics {
            GlyphMetrics { advance: 10.0, ..Default::default() }
        }
    }

    #[test]
    fn goal_a03_underline_and_strike_are_drawn_and_faces_are_cached_apart() {
        use crate::{Canvas, Color, Font, FrameInfo};
        struct Page(Font, f32);
        impl crate::App for Page {
            fn event(&mut self, _: Event) -> bool {
                false
            }
            fn draw(&mut self, c: &mut Canvas<'_>, _: &FrameInfo<'_>) {
                let font = self.0;
                self.1 = c.font(font, |c| c.text(0.0, 40.0, 14.0, Color::WHITE, "ab"));
                c.text(0.0, 60.0, 14.0, Color::WHITE, "ab");
            }
        }
        let count = |font| {
            let mut page = Page(font, 0.0);
            let mut engine = Engine::new(false);
            let view = Viewport { width: 100, height: 100, scale: 1.0 };
            let quads = engine.build(&mut page, &mut Fixed, &view, 0.0, "test").expect("a frame").instances.len();
            assert!(page.1 > 0.0);
            quads
        };
        let plain = count(Font::default());
        assert_eq!(count(Font::UNDERLINE), plain + 1);
        assert_eq!(count(Font { strike: true, underline: true, ..Font::default() }), plain + 2);
        assert_ne!(Font::BOLD.face_bits(), Font::ITALIC.face_bits());
    }

    #[test]
    fn goal_a01_paragraphs_wrap_on_the_canvas_at_any_scale() {
        use crate::{Align, Canvas, Color, FrameInfo};
        struct Page(f32);
        impl crate::App for Page {
            fn event(&mut self, _: Event) -> bool {
                false
            }
            fn draw(&mut self, c: &mut Canvas<'_>, _: &FrameInfo<'_>) {
                let area = Rect::new(0.0, 0.0, 100.0, 200.0);
                self.0 = c.paragraph(area, 10.0, Color::WHITE, Align::Center, &"word ".repeat(6));
            }
        }
        for scale in [1.0, 2.0] {
            let mut page = Page(0.0);
            let view = Viewport { width: 400, height: 400, scale };
            Engine::new(false).build(&mut page, &mut Fixed, &view, 0.0, "test");
            // Ten-pixel letters in a 100 point box: two words a line, or four
            // where the box is twice as many pixels. A line is 15 points.
            assert_eq!(page.0, if scale == 1.0 { 45.0 } else { 30.0 }, "at {scale}");
        }
    }

    #[test]
    fn a_line_is_as_thick_wherever_it_lies_at_any_scale() {
        use crate::{Canvas, Color, FrameInfo};
        struct Lines;
        impl crate::App for Lines {
            fn event(&mut self, _: Event) -> bool {
                false
            }
            fn draw(&mut self, c: &mut Canvas<'_>, _: &FrameInfo<'_>) {
                for y in 0..40 {
                    c.fill(Rect::new(0.0, y as f32 * 3.0, 100.0, 1.0), Color::WHITE);
                }
                // The last row of a clipped box stays inside it.
                c.clip(Rect::new(0.0, 0.0, 100.0, 103.0), |c| c.fill(Rect::new(0.0, 102.0, 100.0, 1.0), Color::WHITE));
            }
        }
        for (scale, pixels) in [(0.8, 1), (1.0, 1), (1.25, 1), (1.5, 2), (2.0, 2)] {
            let view = Viewport { width: 400, height: 400, scale };
            let mut engine = Engine::new(false);
            engine.build(&mut Lines, &mut Fixed, &view, 0.0, "test");
            let lines: Vec<[i16; 4]> = engine.list.instances.iter().filter(|i| i.rect[2] > 0).map(|i| i.rect).collect();
            assert!(lines.iter().all(|r| r[3] == pixels * 4), "at {scale}: {lines:?}");
            if scale == 0.8 {
                assert_eq!(lines.last().unwrap()[1], 81 * 4);
            }
        }
    }

    fn instance(kind: u16, image: u32) -> Instance {
        Instance {
            rect: [0, 0, 4, 4],
            color: 0,
            color2: image,
            params: [0, 0, shape::BOX | kind << 8, 0],
            data: 0,
            xform: 0,
        }
    }

    fn split(list: &[Instance]) -> Vec<(u32, u32, u32)> {
        let mut emitter = Emitter::default();
        emitter.batch(list, 0);
        emitter.commands.iter().map(|c| (c.a, c.b, c.c)).collect()
    }

    #[test]
    fn one_image_costs_no_extra_draw() {
        let b = instance(paint::SOLID, 9);
        let a = instance(paint::IMAGE, 1);
        assert_eq!(split(&[b, a, b, a, b]), vec![(0, 5, 1)]);
    }

    #[test]
    fn a_second_image_splits_where_it_appears() {
        let b = instance(paint::SOLID, 0);
        let (one, two) = (instance(paint::IMAGE, 1), instance(paint::IMAGE, 2));
        assert_eq!(split(&[b, one, b, two, one]), vec![(0, 3, 1), (3, 1, 2), (4, 1, 1)]);
    }

    struct Nested;

    impl App for Nested {
        fn event(&mut self, _: Event) -> bool {
            false
        }
        fn draw(&mut self, c: &mut Canvas<'_>, _: &FrameInfo<'_>) {
            let fade = LayerStyle { opacity: 0.5, ..Default::default() };
            c.fill(Rect::new(0.0, 0.0, 10.0, 10.0), Color::WHITE);
            c.layer(fade, |c| {
                c.fill(Rect::new(10.0, 0.0, 10.0, 10.0), Color::WHITE);
                c.layer(fade, |c| c.fill(Rect::new(20.0, 0.0, 10.0, 10.0), Color::WHITE));
            });
            c.fill(Rect::new(30.0, 0.0, 10.0, 10.0), Color::WHITE);
        }
    }

    #[test]
    fn inner_layers_are_rendered_first_and_each_is_composited_once() {
        let mut engine = Engine::new(true);
        let view = Viewport { width: 64, height: 64, scale: 1.0 };
        let plan = engine.build(&mut Nested, &mut NoFont, &view, 0.0, "").unwrap();
        let ops: Vec<_> = plan.commands.iter().map(|c| (c.op, c.a, c.b)).collect();
        use command::*;
        assert_eq!(
            ops,
            vec![
                (TARGET, 2, 0),
                (DRAW, 2, 1),
                (TARGET, 1, 0),
                (DRAW, 1, 1),
                (COMPOSITE, 1, 0),
                (TARGET, 0, 0),
                (SCISSOR, 0, 0),
                (DRAW, 0, 1),
                (COMPOSITE, 0, 0),
                (DRAW, 3, 1),
            ]
        );
        // Nothing changed: no work at all the second time.
        assert!(engine.build(&mut Nested, &mut NoFont, &view, 1.0, "").is_none());
    }

    /// Six masked, nested and plain layers, more than are rendered eagerly.
    struct Many;

    impl App for Many {
        fn event(&mut self, _: Event) -> bool {
            false
        }

        fn draw(&mut self, c: &mut Canvas<'_>, _: &FrameInfo<'_>) {
            let fade = LayerStyle { opacity: 0.5, ..Default::default() };
            let square = |c: &mut Canvas<'_>, x: f32| c.fill(Rect::new(x, 0.0, 8.0, 8.0), Color::WHITE);
            c.layer(fade, |c| square(c, 0.0));
            c.masked(|m| square(m, 10.0), |c| square(c, 10.0));
            c.layer(fade, |c| {
                square(c, 20.0);
                c.layer(fade, |c| square(c, 20.0));
            });
            c.layer(fade, |c| square(c, 30.0));
        }
    }

    #[test]
    fn many_layers_are_each_rendered_when_wanted_and_then_let_go() {
        let mut engine = Engine::new(true);
        let view = Viewport { width: 64, height: 64, scale: 1.0 };
        let plan = engine.build(&mut Many, &mut NoFont, &view, 0.0, "").unwrap();
        use command::*;
        let ops: Vec<_> = plan.commands.iter().filter(|c| c.op == TARGET || c.op == COMPOSITE).map(|c| (c.op, c.a, c.b)).collect();
        assert_eq!(
            ops,
            vec![
                (TARGET, 0, 0),
                (TARGET, 1, 0),
                (TARGET, 0, 0),
                (COMPOSITE, 0, 1),
                // The mask before what it masks.
                (TARGET, 3, 0),
                (TARGET, 2, 0),
                (TARGET, 0, 0),
                (COMPOSITE, 1, 1),
                // What is inside before what is around it.
                (TARGET, 5, 0),
                (TARGET, 4, 0),
                (COMPOSITE, 4, 1),
                (TARGET, 0, 0),
                (COMPOSITE, 3, 1),
                (TARGET, 6, 0),
                (TARGET, 0, 0),
                (COMPOSITE, 5, 1),
            ]
        );
    }

    /// Enough squares to count as a heavy scene, shifted by `at` pixels.
    struct Crowd {
        at: f32,
    }

    impl App for Crowd {
        fn event(&mut self, _: Event) -> bool {
            false
        }
        fn draw(&mut self, c: &mut Canvas<'_>, _: &FrameInfo<'_>) {
            for i in 0..BUSY_INSTANCES + 64 {
                let (x, y) = ((i % 160) as f32 * 4.0, (i / 160) as f32 * 4.0);
                c.round(Rect::new(x + self.at, y, 3.0, 3.0), 0.0, Color::rgb(0xffffff));
            }
        }
    }

    #[test]
    fn a_busy_scene_stops_being_hashed_but_still_settles() {
        let mut engine = Engine::new(true);
        let mut app = Crowd { at: 0.0 };
        let view = Viewport { width: 640, height: 480, scale: 1.0 };
        let draw = |engine: &mut Engine, app: &mut Crowd| {
            engine.build(app, &mut NoFont, &view, 0.0, "").map(|p| p.full)
        };
        for frame in 0..100 {
            app.at = (frame % 2) as f32;
            assert_eq!(draw(&mut engine, &mut app), Some(true));
        }
        assert!(engine.skip > 0, "hashing should be paused");
        // Still from here on: it must notice and stop presenting.
        let redrawn = (0..100).take_while(|_| draw(&mut engine, &mut app).is_some()).count();
        assert!(redrawn <= BUSY_SKIP as usize + 2, "{redrawn} frames after calming down");
        assert_eq!(draw(&mut engine, &mut app), None);
        // And a small change afterwards is partial again.
        app.at = 1.0 - app.at;
        assert!(draw(&mut engine, &mut app).is_some());
    }
}
