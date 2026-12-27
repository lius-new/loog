//! Where things land, and which of them changed. Each frame hashes, per 32x32
//! tile, the ordered sequence of everything touching it. A tile whose hash is
//! unchanged holds the same pixels, however the app rebuilt its scene.
//!
//! Groups that move or spread pixels (blur, shadow, transform, mask) are
//! hashed as one unit over their whole footprint. A backdrop is hashed
//! together with whatever it reads.

use crate::scene::{mix, DrawList, Instance, Layer, Op};
use crate::style::Transform;

pub use crate::scene::PxRect;

pub const TILE: i32 = 32;
/// Each rectangle costs one pass and one present region.
const MAX_RECTS: usize = 16;
/// Above this count pairwise merging costs more than it saves.
const MAX_MERGE_INPUT: usize = 128;
const END: u64 = 0x656e_645f_6c61_7965;

/// Reduces to `MAX_RECTS`, always joining the pair that adds the least area.
fn merge(rects: &mut Vec<PxRect>) {
    if rects.len() > MAX_MERGE_INPUT {
        let all = rects.iter().fold(PxRect::default(), |a, b| a.union(b));
        rects.clear();
        rects.push(all);
        return;
    }
    while rects.len() > MAX_RECTS {
        let mut best = (i64::MAX, 0, 1);
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let waste = rects[i].union(&rects[j]).area() as i64
                    - rects[i].area() as i64
                    - rects[j].area() as i64;
                if waste < best.0 {
                    best = (waste, i, j);
                }
            }
        }
        rects[best.1] = rects[best.1].union(&rects[best.2]);
        rects.swap_remove(best.2);
    }
}

/// Smallest pixel rectangle around a float one.
fn outer(x0: f32, y0: f32, x1: f32, y1: f32) -> PxRect {
    PxRect {
        x0: x0.floor() as i32,
        y0: y0.floor() as i32,
        x1: x1.ceil() as i32,
        y1: y1.ceil() as i32,
    }
}

/// Bounding box of `r` mapped by a homography; all of `view` if part of it
/// lands behind the viewer.
fn project(rows: &[[f32; 4]], r: [f32; 4], view: PxRect) -> PxRect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])] {
        let row = |i: usize| rows[i][0] * x + rows[i][1] * y + rows[i][2];
        let w = row(2);
        if w <= 1e-4 {
            return view;
        }
        let (px, py) = (row(0) / w, row(1) / w);
        (x0, y0) = (x0.min(px), y0.min(py));
        (x1, y1) = (x1.max(px), y1.max(py));
    }
    outer(x0.max(-32768.0), y0.max(-32768.0), x1.min(32767.0), y1.min(32767.0))
}

/// Screen pixels an instance can touch, after transform and clip. `clips` is
/// the pixel form of the list's clip table.
pub fn bounds(i: &Instance, list: &DrawList, clips: &[PxRect], view: PxRect) -> PxRect {
    let [x, y, w, h] = i.rect.map(i32::from);
    let clip = clips[i.params[3] as usize];
    let r = if i.xform == 0 {
        PxRect { x0: x >> 2, y0: y >> 2, x1: (x + w + 3) >> 2, y1: (y + h + 3) >> 2 }
    } else {
        // The shader grows transformed quads by a pixel for anti-aliasing.
        let at = i.xform as usize;
        let [x, y, w, h] = i.rect.map(|v| f32::from(v) * 0.25);
        project(&list.data[at..at + 3], [x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0], view)
    };
    r.intersect(&clip)
}

/// Where a layer's ops and instances are.
#[derive(Clone, Copy, Default, Debug)]
pub struct Span {
    pub begin_op: usize,
    pub end_op: usize,
    pub first: usize,
    pub last: usize,
    /// Index + 1 of the enclosing layer, or 0.
    pub parent: usize,
}

/// Geometry derived from a draw list.
#[derive(Default)]
pub struct Layout {
    /// Per instance.
    pub bounds: Vec<PxRect>,
    /// Per layer: what it changes in its parent.
    pub outputs: Vec<PxRect>,
    pub spans: Vec<Span>,
    /// Per backdrop: what it changes.
    pub drops: Vec<PxRect>,
    /// Backdrops that read the screen itself: (output, source).
    pub roots: Vec<(PxRect, PxRect)>,
    stack: Vec<(usize, PxRect)>,
    clips: Vec<PxRect>,
}

impl Layout {
    /// Also stores each layer's texture bounds and each backdrop's source.
    pub fn update(&mut self, list: &mut DrawList, width: u32, height: u32) {
        let view = PxRect { x0: 0, y0: 0, x1: width as i32, y1: height as i32 };
        self.bounds.clear();
        // Converted once: rounding is not free, and instances share few clips.
        self.clips.clear();
        self.clips.extend(list.clips.iter().map(|c| outer(c[0], c[1], c[2], c[3])));
        let clips = &self.clips;
        self.bounds.extend(list.instances.iter().map(|i| bounds(i, list, clips, view)));
        self.outputs.clear();
        self.outputs.resize(list.layers.len(), PxRect::default());
        self.spans.clear();
        self.spans.resize(list.layers.len(), Span::default());
        self.drops.clear();
        self.drops.resize(list.backdrops.len(), PxRect::default());
        self.roots.clear();
        self.stack.clear();

        let mut next = 0;
        for (index, &(at, op)) in list.ops.iter().enumerate() {
            self.gather(&mut next, at as usize);
            match op {
                Op::Begin(l) => {
                    let parent = self.stack.last().map_or(0, |&(p, _)| p + 1);
                    self.spans[l as usize] =
                        Span { begin_op: index, first: at as usize, parent, ..Default::default() };
                    self.stack.push((l as usize, PxRect::default()));
                }
                Op::End(l) => {
                    let l = l as usize;
                    let content = self.stack.pop().map_or_else(PxRect::default, |(_, c)| c);
                    let layer = &mut list.layers[l];
                    let output = place(layer, content, view);
                    self.outputs[l] = output;
                    (self.spans[l].end_op, self.spans[l].last) = (index, at as usize);
                    if layer.is_mask == 0 {
                        self.include(output);
                    }
                }
                Op::Backdrop(b) => {
                    let b = b as usize;
                    let drop = &mut list.backdrops[b];
                    let [x0, y0, x1, y1] = drop.rect;
                    let [cx0, cy0, cx1, cy1] = drop.clip;
                    let output = outer(x0, y0, x1, y1)
                        .intersect(&outer(cx0, cy0, cx1, cy1))
                        .intersect(&view);
                    let reach = (drop.blur * 3.0).ceil() as i32;
                    drop.source = output.inflate(reach).intersect(&view);
                    self.drops[b] = output;
                    if self.stack.is_empty() && !output.is_empty() {
                        self.roots.push((output, drop.source));
                    }
                    self.include(output);
                }
            }
        }
        // A mask is drawn over exactly the region of the layer it masks.
        for l in 0..list.layers.len() {
            let mask = list.layers[l].mask as usize;
            if mask != 0 {
                list.layers[mask - 1].bounds = list.layers[l].bounds;
            }
        }
    }

    fn include(&mut self, r: PxRect) {
        if let Some(top) = self.stack.last_mut() {
            top.1 = top.1.union(&r);
        }
    }

    /// Adds the instances up to `end` to the current layer.
    fn gather(&mut self, next: &mut usize, end: usize) {
        if let Some(top) = self.stack.last_mut() {
            for b in &self.bounds[*next..end] {
                top.1 = top.1.union(b);
            }
        }
        *next = end;
    }
}

/// Sizes a layer's texture around its content and returns what compositing it
/// will change.
fn place(layer: &mut Layer, content: PxRect, view: PxRect) -> PxRect {
    if content.is_empty() {
        layer.bounds = PxRect::default();
        return PxRect::default();
    }
    let [dx, dy, sigma, shadow] = layer.shadow;
    let margin = (layer.blur.max(sigma * shadow) * 3.0).ceil() as i32;
    let texture = content.inflate(margin).intersect(&view.inflate(margin));
    layer.bounds = texture;
    let mut output = texture;
    if shadow != 0.0 {
        let (dx, dy) = (dx as i32, dy as i32);
        output = output.union(&PxRect {
            x0: texture.x0 + dx,
            y0: texture.y0 + dy,
            x1: texture.x1 + dx,
            y1: texture.y1 + dy,
        });
    }
    if layer.transform != Transform::IDENTITY.rows() {
        let r = [output.x0 as f32, output.y0 as f32, output.x1 as f32, output.y1 as f32];
        output = project(&layer.transform, r, view);
    }
    let [cx0, cy0, cx1, cy1] = layer.clip;
    output.intersect(&outer(cx0, cy0, cx1, cy1)).intersect(&view)
}

/// Whether a change inside the layer can show up elsewhere.
fn spatial(layer: &Layer) -> bool {
    layer.blur > 0.0
        || layer.shadow[3] != 0.0
        || layer.mask != 0
        || layer.is_mask != 0
        || layer.transform != Transform::IDENTITY.rows()
}

/// `clips` holds one hash per clip, so shared clips are hashed once.
fn hash(i: &Instance, list: &DrawList, clips: &[u64]) -> u64 {
    let pack = |a: u16, b: u16, c: u16, d: u16| {
        u64::from(a) | u64::from(b) << 16 | u64::from(c) << 32 | u64::from(d) << 48
    };
    let [x, y, w, h] = i.rect.map(|v| v as u16);
    let [p0, p1, kind, clip] = i.params;
    // Hash what the indices point at: the indices are not stable.
    let mut out = mix(clips[clip as usize], pack(x, y, w, h));
    out = mix(out, u64::from(i.color) | u64::from(i.color2) << 32);
    out = mix(out, pack(p0, p1, kind, 0));
    if i.data != 0 {
        out = mix(out, list.hashes[i.data as usize]);
    }
    if i.xform != 0 {
        out = mix(out, list.hashes[i.xform as usize].rotate_left(17));
    }
    out ^ (out >> 31)
}

fn hash_floats(mut h: u64, values: &[f32]) -> u64 {
    for pair in values.chunks(2) {
        let high = pair.get(1).map_or(0, |v| v.to_bits());
        h = mix(h, u64::from(pair[0].to_bits()) | u64::from(high) << 32);
    }
    h
}

/// Hashes a layer or backdrop: both are made of 4-byte fields only.
fn hash_words<T: Copy>(value: &T) -> u64 {
    let words = std::mem::size_of::<T>() / 4;
    // SAFETY: the types passed here are repr(C), padding-free and made of
    // 32-bit fields.
    let words = unsafe { std::slice::from_raw_parts((value as *const T).cast::<u32>(), words) };
    words.iter().fold(0x6772_6f75_70, |h, &w| mix(h, u64::from(w)))
}

#[derive(Default)]
pub struct Damage {
    previous: Vec<u64>,
    current: Vec<u64>,
    clips: Vec<u64>,
    size: (u32, u32),
    cols: usize,
}

impl Damage {
    /// Fills `rects` with the regions that differ from the last call. A size
    /// change reports the whole viewport.
    pub fn update(
        &mut self,
        list: &DrawList,
        layout: &Layout,
        width: u32,
        height: u32,
        rects: &mut Vec<PxRect>,
    ) {
        rects.clear();
        let tile = TILE as u32;
        self.cols = width.div_ceil(tile) as usize;
        let rows = height.div_ceil(tile) as usize;
        self.current.clear();
        self.current.resize(self.cols * rows, 0);
        self.clips.clear();
        self.clips.extend(list.clips.iter().map(|c| hash_floats(0, c)));

        // The layer being hashed as one unit: (hash, depth, layer).
        let mut unit: Option<(u64, u32, usize)> = None;
        let mut next = 0;
        for &(at, op) in &list.ops {
            self.instances(list, layout, next..at as usize, &mut unit);
            next = at as usize;
            match op {
                Op::Begin(l) => {
                    let l = l as usize;
                    let params = hash_words(&list.layers[l]);
                    if let Some(u) = &mut unit {
                        (u.0, u.1) = (mix(u.0, params), u.1 + 1);
                    } else if spatial(&list.layers[l]) {
                        unit = Some((params, 1, l));
                    } else {
                        self.stamp(layout.outputs[l], params);
                    }
                }
                Op::End(l) => match &mut unit {
                    Some(u) => {
                        (u.0, u.1) = (mix(u.0, END), u.1 - 1);
                        if u.1 == 0 {
                            let (h, _, layer) = *u;
                            self.stamp(layout.outputs[layer], h);
                            unit = None;
                        }
                    }
                    None => self.stamp(layout.outputs[l as usize], END),
                },
                Op::Backdrop(b) => {
                    let b = b as usize;
                    let params = hash_words(&list.backdrops[b]);
                    match &mut unit {
                        Some(u) => u.0 = mix(u.0, params),
                        None => {
                            let below = self.read(list.backdrops[b].source, params);
                            self.stamp(layout.drops[b], below);
                        }
                    }
                }
            }
        }
        self.instances(list, layout, next..list.instances.len(), &mut unit);

        let full = PxRect { x0: 0, y0: 0, x1: width as i32, y1: height as i32 };
        if self.size != (width, height) || self.previous.len() != self.current.len() {
            self.size = (width, height);
            rects.push(full);
        } else {
            self.collect(self.cols, rows, full, rects);
        }
        std::mem::swap(&mut self.previous, &mut self.current);
    }

    fn instances(
        &mut self,
        list: &DrawList,
        layout: &Layout,
        range: std::ops::Range<usize>,
        unit: &mut Option<(u64, u32, usize)>,
    ) {
        for index in range {
            let b = layout.bounds[index];
            if b.is_empty() {
                continue;
            }
            let h = hash(&list.instances[index], list, &self.clips);
            match unit {
                Some(u) => u.0 = mix(u.0, h),
                None => self.stamp(b, h),
            }
        }
    }

    /// Drops the last frame's hashes: the next update reports everything.
    pub fn forget(&mut self) {
        self.previous.clear();
    }

    /// Mixes `h` into every tile `r` touches.
    fn stamp(&mut self, r: PxRect, h: u64) {
        if r.is_empty() {
            return;
        }
        for ty in (r.y0 / TILE)..=((r.y1 - 1) / TILE) {
            let row = ty as usize * self.cols;
            for tx in (r.x0 / TILE)..=((r.x1 - 1) / TILE) {
                let t = &mut self.current[row + tx as usize];
                *t = mix(*t, h);
            }
        }
    }

    /// Combines `seed` with every tile `r` touches, as they stand now.
    fn read(&self, r: PxRect, seed: u64) -> u64 {
        let mut h = seed;
        if r.is_empty() {
            return h;
        }
        for ty in (r.y0 / TILE)..=((r.y1 - 1) / TILE) {
            let row = ty as usize * self.cols;
            for tx in (r.x0 / TILE)..=((r.x1 - 1) / TILE) {
                h = mix(h, self.current[row + tx as usize]);
            }
        }
        h
    }

    /// Turns changed tiles into runs per row, then stacks identical runs.
    fn collect(&self, cols: usize, rows: usize, full: PxRect, rects: &mut Vec<PxRect>) {
        for ty in 0..rows {
            let base = ty * cols;
            let changed = |tx: usize| self.current[base + tx] != self.previous[base + tx];
            let mut tx = 0;
            while tx < cols {
                if !changed(tx) {
                    tx += 1;
                    continue;
                }
                let start = tx;
                while tx < cols && changed(tx) {
                    tx += 1;
                }
                let run = PxRect {
                    x0: start as i32 * TILE,
                    y0: ty as i32 * TILE,
                    x1: (tx as i32 * TILE).min(full.x1),
                    y1: ((ty as i32 + 1) * TILE).min(full.y1),
                };
                match rects
                    .iter_mut()
                    .find(|r| r.x0 == run.x0 && r.x1 == run.x1 && r.y1 == run.y0)
                {
                    Some(r) => r.y1 = run.y1,
                    None => rects.push(run),
                }
            }
        }
        merge(rects);
    }

    pub fn shrink(&mut self) {
        self.current = Vec::new();
    }
}

/// Grows rectangles until each one that redraws a screen backdrop also redraws
/// everything that backdrop reads, then joins the ones that overlap.
pub fn expand(rects: &mut Vec<PxRect>, roots: &[(PxRect, PxRect)]) {
    if roots.is_empty() {
        return;
    }
    loop {
        let mut changed = false;
        for r in rects.iter_mut() {
            for (output, source) in roots {
                if r.intersects(output) && !r.contains(source) {
                    *r = r.union(source);
                    changed = true;
                }
            }
        }
        let mut i = 0;
        while i < rects.len() {
            let mut j = i + 1;
            while j < rects.len() {
                if rects[i].intersects(&rects[j]) {
                    rects[i] = rects[i].union(&rects[j]);
                    rects.swap_remove(j);
                    changed = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        if !changed {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{shape, Backdrop};

    fn boxed(x: i16, y: i16, w: i16, h: i16, color: u32) -> Instance {
        Instance {
            rect: [x * 4, y * 4, w * 4, h * 4],
            color,
            color2: 0,
            params: [0, 0, shape::BOX, 0],
            data: 0,
            xform: 0,
        }
    }

    fn scene(instances: &[Instance]) -> DrawList {
        let mut list = DrawList::default();
        list.clear(640, 480);
        list.instances.extend_from_slice(instances);
        list
    }

    fn run(a: DrawList, b: DrawList) -> (Vec<PxRect>, Layout) {
        let mut damage = Damage::default();
        let mut layout = Layout::default();
        let mut rects = Vec::new();
        for mut list in [a, b] {
            layout.update(&mut list, 640, 480);
            damage.update(&list, &layout, 640, 480, &mut rects);
        }
        (rects, layout)
    }

    fn diff(a: &[Instance], b: &[Instance]) -> Vec<PxRect> {
        run(scene(a), scene(b)).0
    }

    #[test]
    fn identical_scene_is_clean() {
        let a = [boxed(0, 0, 640, 480, 1), boxed(10, 10, 20, 20, 2)];
        assert!(diff(&a, &a).is_empty());
    }

    #[test]
    fn small_change_dirties_only_its_tile() {
        let back = boxed(0, 0, 640, 480, 1);
        let rects = diff(&[back, boxed(70, 70, 4, 4, 2)], &[back, boxed(70, 70, 4, 4, 3)]);
        assert_eq!(rects, vec![PxRect { x0: 64, y0: 64, x1: 96, y1: 96 }]);
    }

    #[test]
    fn draw_order_is_significant() {
        let (a, b) = (boxed(0, 0, 20, 20, 1), boxed(5, 5, 20, 20, 2));
        assert!(!diff(&[a, b], &[b, a]).is_empty());
    }

    #[test]
    fn removal_dirties_the_old_position() {
        let back = boxed(0, 0, 640, 480, 1);
        let rects = diff(&[back, boxed(300, 200, 8, 8, 2)], &[back]);
        assert!(rects.iter().any(|r| r.intersects(&PxRect { x0: 300, y0: 200, x1: 308, y1: 208 })));
    }

    #[test]
    fn many_changes_merge_but_stay_covered() {
        let back = boxed(0, 0, 640, 480, 1);
        let dots: Vec<_> =
            (0..40).map(|i| boxed((i % 8) * 80 + 2, (i / 8) * 96 + 2, 4, 4, 2)).collect();
        let mut after = vec![back];
        after.extend(&dots);
        let rects = diff(&[back], &after);
        assert!(rects.len() <= MAX_RECTS);
        for d in &dots {
            let view = PxRect { x0: 0, y0: 0, x1: 640, y1: 480 };
            let b = bounds(d, &scene(&[]), &[view], view);
            assert!(rects.iter().any(|r| r.contains(&b)));
        }
    }

    fn blurred(color: u32) -> DrawList {
        let mut list = scene(&[boxed(100, 100, 100, 100, color)]);
        list.layers.push(Layer {
            blur: 8.0,
            opacity: 1.0,
            transform: Transform::IDENTITY.rows(),
            clip: [0.0, 0.0, 640.0, 480.0],
            ..Default::default()
        });
        list.ops = vec![(0, Op::Begin(0)), (1, Op::End(0))];
        list
    }

    #[test]
    fn a_blurred_layer_redraws_its_whole_footprint() {
        let (rects, layout) = run(blurred(1), blurred(2));
        let footprint = PxRect { x0: 76, y0: 76, x1: 224, y1: 224 };
        assert_eq!(layout.outputs[0], footprint);
        assert!(rects.iter().any(|r| r.contains(&footprint)));
    }

    fn glass(under: u32) -> DrawList {
        let mut list = scene(&[boxed(40, 40, 10, 10, under)]);
        list.backdrops.push(Backdrop {
            rect: [64.0, 32.0, 200.0, 160.0],
            blur: 10.0,
            clip: [0.0, 0.0, 640.0, 480.0],
            ..Default::default()
        });
        list.ops = vec![(1, Op::Backdrop(0))];
        list
    }

    #[test]
    fn a_change_under_glass_redraws_the_glass_and_all_it_reads() {
        // The changed box is beside the pane but within the blur's reach.
        let (mut rects, layout) = run(glass(1), glass(2));
        assert!(rects.iter().any(|r| r.intersects(&layout.drops[0])));
        expand(&mut rects, &layout.roots);
        let (_, source) = layout.roots[0];
        assert!(rects.iter().any(|r| r.contains(&source)));
    }
}
