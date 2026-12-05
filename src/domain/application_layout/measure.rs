//! Application layout: measure.

use crate::domain::application_layout::*;

impl ApplicationLayout {
    pub fn snapshot(&self, rect: Rect, visible: Visibility) -> Snapshot {
        let mut snapshot = Snapshot {
            regions: vec![],
            dividers: vec![],
        };
        geometry(
            &self.root,
            &self.sizes,
            rect,
            self.scoped_visibility(visible),
            &mut snapshot,
        );
        snapshot
    }
    pub(crate) fn fit(&mut self, rect: Rect, visible: Visibility) -> bool {
        let visible = RegionVisibility {
            flags: visible,
            hidden: &self.hidden_regions,
            default_terminal: self.default_terminal,
        };
        let min = minimum(&self.root, visible);
        if min.0 > rect.width() + 0.01 || min.1 > rect.height() + 0.01 {
            return false;
        }
        fn fit(
            node: &Node,
            sizes: &mut HashMap<RegionId, Vec<f32>>,
            rect: Rect,
            visible: RegionVisibility<'_>,
        ) {
            if let Node::Split { id, axis, children } = node {
                let allocations = allocations(children, &sizes[id], *axis, rect, visible);
                let weights = sizes.get_mut(id).unwrap();
                let enabled_weight: f32 = children
                    .iter()
                    .zip(weights.iter())
                    .filter(|(c, _)| enabled(c, visible))
                    .map(|(_, w)| *w)
                    .sum();
                let extent = extent(rect, *axis);
                for (i, child) in children.iter().enumerate() {
                    if enabled(child, visible) {
                        weights[i] = allocations[i] / extent.max(1.0) * enabled_weight;
                    }
                }
                for (child, r) in children.iter().zip(child_rects(rect, *axis, &allocations)) {
                    if enabled(child, visible) {
                        fit(child, sizes, r, visible);
                    }
                }
            }
        }
        fit(&self.root, &mut self.sizes, rect, visible);
        // The sizes were set by a move, not by the window: the drawers keep what they got.
        self.drawer_squeeze.clear();
        let mut snapshot = Snapshot {
            regions: vec![],
            dividers: vec![],
        };
        geometry(&self.root, &self.sizes, rect, visible, &mut snapshot);
        for (id, content, region) in snapshot.regions {
            if matches!(content, Content::Files | Content::Git) {
                self.drawer_widths.insert(id, region.width());
            }
        }
        true
    }
    pub fn resize(&mut self, divider: &Divider, position: f32, visible: Visibility) -> bool {
        let visible = RegionVisibility {
            flags: visible,
            hidden: &self.hidden_regions,
            default_terminal: self.default_terminal,
        };
        let Some(Node::Split { axis, children, .. }) = self.root.find(divider.split) else {
            return false;
        };
        let axis = *axis;
        if divider.after >= children.len() {
            return false;
        }
        let allocations = allocations(
            children,
            &self.sizes[&divider.split],
            axis,
            divider.parent,
            visible,
        );
        let total = allocations[divider.before] + allocations[divider.after];
        let first_min = min_extent(&children[divider.before], axis, visible);
        let second_min = min_extent(&children[divider.after], axis, visible);
        if total < first_min + second_min {
            return false;
        }
        let start = match axis {
            Axis::Horizontal => divider.parent.left,
            Axis::Vertical => divider.parent.top,
        };
        let before: f32 = allocations[..divider.before].iter().sum();
        let first = (position - start - before).clamp(first_min, total - second_min);
        if (allocations[divider.before] - first).abs() < 0.01 {
            return false;
        }
        // Dragging a divider is a deliberate resize: it ends any maximized state.
        self.maximized = None;
        let weights = self.sizes.get_mut(&divider.split).unwrap();
        // The viewport may have shrunk since the last edit. Start from the
        // actual constrained extents, so neighbouring boundaries do not jump.
        let visible_weight: f32 = children
            .iter()
            .zip(weights.iter())
            .filter(|(n, _)| enabled(n, visible))
            .map(|(_, w)| *w)
            .sum();
        for (i, child) in children.iter().enumerate() {
            if enabled(child, visible) {
                weights[i] = allocations[i] / extent(divider.parent, axis) * visible_weight;
            }
        }
        let pair = weights[divider.before] + weights[divider.after];
        let weight = first / total * pair;
        weights[divider.before] = weight;
        weights[divider.after] = pair - weight;
        // Dragging next to a drawer chooses its width. The other drawers of the split
        // keep the width they have now, squeezed or not.
        for (index, child) in children.iter().enumerate() {
            if let Node::Leaf {
                id,
                content: Content::Files | Content::Git,
            } = child
                && enabled(child, visible)
            {
                self.drawer_widths.insert(*id, allocations[index]);
            }
        }
        self.drawer_squeeze.remove(&divider.split);
        for (index, width) in [(divider.before, first), (divider.after, total - first)] {
            if let Node::Leaf {
                id,
                content: Content::Files | Content::Git,
            } = &children[index]
            {
                self.drawer_widths.insert(*id, width);
            }
        }
        self.version += 1;
        true
    }
}
