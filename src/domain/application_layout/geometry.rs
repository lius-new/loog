//! Application layout: sizing, allocation and drawer-width helpers shared by the layout methods.

use crate::domain::application_layout::*;

pub(crate) fn enabled(node: &Node, v: RegionVisibility<'_>) -> bool {
    if v.hidden.contains(&node.id()) {
        return false;
    }
    match node {
        Node::Leaf { id, content } => match content {
            Content::Git => v.flags.git,
            Content::Files => v.flags.files,
            Content::Terminal { tabs, .. } => {
                (Some(*id) != v.default_terminal || v.flags.terminal) && !tabs.is_empty()
            }
            Content::Editor => true,
        },
        Node::Split { children, .. } => children.iter().any(|n| enabled(n, v)),
    }
}
pub(crate) fn minimum(node: &Node, v: RegionVisibility<'_>) -> (f32, f32) {
    if !enabled(node, v) {
        return (0.0, 0.0);
    }
    match node {
        Node::Leaf { content, .. } => match content {
            Content::Terminal { .. } => (200.0, 120.0),
            Content::Editor => (200.0, 120.0),
            _ => (100.0, 120.0),
        },
        Node::Split { axis, children, .. } => {
            children
                .iter()
                .map(|n| minimum(n, v))
                .fold((0.0, 0.0), |a, b| match axis {
                    Axis::Horizontal => (a.0 + b.0, a.1.max(b.1)),
                    Axis::Vertical => (a.0.max(b.0), a.1 + b.1),
                })
        }
    }
}
pub(crate) fn min_extent(n: &Node, axis: Axis, v: RegionVisibility<'_>) -> f32 {
    let m = minimum(n, v);
    match axis {
        Axis::Horizontal => m.0,
        Axis::Vertical => m.1,
    }
}
pub(crate) fn extent(r: Rect, a: Axis) -> f32 {
    match a {
        Axis::Horizontal => r.width(),
        Axis::Vertical => r.height(),
    }
}
pub(crate) fn allocations(
    children: &[Node],
    weights: &[f32],
    axis: Axis,
    rect: Rect,
    v: RegionVisibility<'_>,
) -> Vec<f32> {
    let extent = extent(rect, axis).max(0.0);
    let sum: f32 = children
        .iter()
        .zip(weights)
        .filter(|(n, _)| enabled(n, v))
        .map(|(_, w)| *w)
        .sum();
    let mins = children
        .iter()
        .map(|n| min_extent(n, axis, v))
        .collect::<Vec<_>>();
    let min_sum: f32 = mins.iter().sum();
    if min_sum > extent {
        return mins.iter().map(|m| extent * m / min_sum).collect();
    }
    let mut out = children
        .iter()
        .zip(weights)
        .map(|(n, w)| {
            if enabled(n, v) {
                extent * w / sum.max(0.0001)
            } else {
                0.0
            }
        })
        .collect::<Vec<_>>();
    // Water-fill: enforce subtree minima, taking only surplus from other children.
    let deficit: f32 = out.iter().zip(&mins).map(|(a, m)| (m - a).max(0.0)).sum();
    let surplus: f32 = out.iter().zip(&mins).map(|(a, m)| (a - m).max(0.0)).sum();
    for (a, m) in out.iter_mut().zip(mins) {
        *a = if *a < m {
            m
        } else {
            *a - (*a - m) / surplus.max(0.0001) * deficit
        };
    }
    out
}
pub(crate) fn child_rects(rect: Rect, axis: Axis, allocations: &[f32]) -> Vec<Rect> {
    let mut position = match axis {
        Axis::Horizontal => rect.left,
        Axis::Vertical => rect.top,
    };
    allocations
        .iter()
        .map(|a| {
            let start = position;
            position += a;
            match axis {
                Axis::Horizontal => Rect::new(start, rect.top, position, rect.bottom),
                Axis::Vertical => Rect::new(rect.left, start, rect.right, position),
            }
        })
        .collect()
}
/// The editor's split keeps at least this much width before the drawers beside it
/// start to narrow with the window.
pub const EDITOR_FLOOR: f32 = 480.0;

/// What [`Hold::hold`] needs besides the split it moves.
pub(crate) struct Hold<'a> {
    pub(crate) sizes: &'a mut HashMap<RegionId, Vec<f32>>,
    pub(crate) wanted: &'a HashMap<RegionId, f32>,
    pub(crate) squeeze: &'a mut HashMap<RegionId, (f32, Vec<RegionId>)>,
    pub(crate) resized: bool,
    pub(crate) v: RegionVisibility<'a>,
}

impl Hold<'_> {
    /// Moves a split from the area `old` to the area `new`, which differ in width. A
    /// drawer is a file tree or changes leaf directly inside a horizontal split; it
    /// gets the width in `wanted` unless the others would fall below [`EDITOR_FLOOR`].
    /// Returns whether a weight changed.
    pub(crate) fn hold(&mut self, node: &Node, old: Rect, new: Rect) -> bool {
        let v = self.v;
        let Node::Split { id, axis, children } = node else {
            return false;
        };
        if !enabled(node, v) {
            return false;
        }
        let before = allocations(children, &self.sizes[id], *axis, old, v);
        let mut changed = self.hold_drawers(node, &before, new);
        let after = allocations(children, &self.sizes[id], *axis, new, v);
        let old_rects = child_rects(old, *axis, &before);
        let new_rects = child_rects(new, *axis, &after);
        for (child, (old, new)) in children.iter().zip(old_rects.into_iter().zip(new_rects)) {
            if enabled(child, v) {
                changed |= self.hold(child, old, new);
            }
        }
        changed
    }
    /// Works out the drawers' share of a horizontal split when the window width changes, and
    /// rewrites the split's weights. `before` is the old allocation of every child.
    pub(crate) fn hold_drawers(&mut self, node: &Node, before: &[f32], new: Rect) -> bool {
        let Hold {
            sizes,
            wanted,
            squeeze,
            resized,
            v,
        } = self;
        let (resized, v) = (*resized, *v);
        let Node::Split { id, axis, children } = node else {
            return false;
        };
        let mut changed = false;
        let drawer = |n: &Node| {
            enabled(n, v)
                && matches!(
                    n,
                    Node::Leaf {
                        content: Content::Files | Content::Git,
                        ..
                    }
                )
        };
        let others = children
            .iter()
            .filter(|n| enabled(n, v) && !drawer(n))
            .count();
        if !(*axis == Axis::Horizontal && others > 0 && children.iter().any(&drawer)) {
            return false;
        }
        let drawer_width = |i: usize, n: &Node| wanted.get(&n.id()).copied().unwrap_or(before[i]);
        let wants: f32 = children
            .iter()
            .enumerate()
            .filter(|(_, n)| drawer(n))
            .map(|(i, n)| drawer_width(i, n))
            .sum();
        let drawer_min: f32 = children
            .iter()
            .filter(|n| drawer(n))
            .map(|n| min_extent(n, *axis, v))
            .sum();
        let others_min: f32 = children
            .iter()
            .filter(|n| enabled(n, v) && !drawer(n))
            .map(|n| min_extent(n, *axis, v))
            .sum();
        // Room the drawers may take: what the others can spare above their floor.
        let room = (new.width() - EDITOR_FLOOR.max(others_min)).max(drawer_min);
        // Only a resize of the window works the share out. Showing or hiding a drawer
        // keeps it, so the drawers that stay do not change width.
        let scale = match squeeze.get(id) {
            Some((scale, _)) if !resized => *scale,
            _ if wants > room => room / wants,
            _ => 1.0,
        };
        let shown = children
            .iter()
            .filter(|n| drawer(n))
            .map(Node::id)
            .collect::<Vec<_>>();
        squeeze.insert(*id, (scale, shown));
        let drawers_now = wants * scale;
        let others_before: f32 = children
            .iter()
            .zip(before)
            .filter(|(n, _)| enabled(n, v) && !drawer(n))
            .map(|(_, a)| *a)
            .sum();
        let others_now = (new.width() - drawers_now).max(0.0);
        let weights = sizes.get_mut(id).unwrap();
        let total: f32 = children
            .iter()
            .zip(weights.iter())
            .filter(|(n, _)| enabled(n, v))
            .map(|(_, w)| *w)
            .sum();
        let extent = new.width().max(1.0);
        for (i, child) in children.iter().enumerate() {
            if !enabled(child, v) {
                continue;
            }
            let width = if drawer(child) {
                drawer_width(i, child) * scale
            } else if others_before > 0.0 {
                before[i] / others_before * others_now
            } else {
                others_now / others as f32
            };
            let weight = width / extent * total;
            // Weights recomputed every frame must not drift by rounding alone.
            if (weight - weights[i]).abs() * extent > 0.01 {
                weights[i] = weight;
                changed = true;
            }
        }
        changed
    }
}
pub(crate) fn geometry(
    node: &Node,
    sizes: &HashMap<RegionId, Vec<f32>>,
    rect: Rect,
    v: RegionVisibility<'_>,
    out: &mut Snapshot,
) {
    if !enabled(node, v) {
        return;
    }
    match node {
        Node::Leaf { id, content } => out.regions.push((*id, content.clone(), rect)),
        Node::Split { id, axis, children } => {
            let allocations = allocations(children, &sizes[id], *axis, rect, v);
            let rects = child_rects(rect, *axis, &allocations);
            let visible = children
                .iter()
                .enumerate()
                .filter(|(_, n)| enabled(n, v))
                .map(|(i, _)| i)
                .collect::<Vec<_>>();
            for pair in visible.windows(2) {
                out.dividers.push(Divider {
                    split: *id,
                    before: pair[0],
                    after: pair[1],
                    axis: *axis,
                    parent: rect,
                    position: match axis {
                        Axis::Horizontal => rects[pair[0]].right,
                        Axis::Vertical => rects[pair[0]].bottom,
                    },
                });
            }
            for (child, rect) in children.iter().zip(rects) {
                geometry(child, sizes, rect, v, out);
            }
        }
    }
}
