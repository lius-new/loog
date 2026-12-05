//! Application layout: regions.

use crate::domain::application_layout::*;

impl ApplicationLayout {
    /// A split session shares its target's strip, including in a detached region.
    pub fn attach_split(&mut self, session: u64, target: u64) -> bool {
        if self.terminal_region(session).is_some() {
            return false;
        }
        let Some(region) = self.terminal_region(target) else {
            return false;
        };
        let Some(Node::Leaf {
            content: Content::Terminal { tabs, active },
            ..
        }) = self.root.find_mut(region)
        else {
            return false;
        };
        let index = tabs.iter().position(|id| *id == target).unwrap();
        tabs.insert(index + 1, session);
        *active = Some(session);
        self.version += 1;
        true
    }
    /// Moves `session` out of its tab strip into a new region to the right of
    /// `beside`. The two regions share `beside`'s extent equally and a divider
    /// between them can be dragged. Needs no viewport; sizes are enforced when
    /// the layout is next measured.
    pub fn split_beside(&mut self, session: u64, beside: RegionId) -> bool {
        let Some(source) = self.terminal_region(session) else {
            return false;
        };
        // A session alone in the region it would split off from has nothing to split.
        if source == beside
            && self
                .terminal_view(source)
                .is_none_or(|(tabs, _)| tabs.len() < 2)
        {
            return false;
        }
        let temporary = self.alloc();
        let leaf = Node::Leaf {
            id: temporary,
            content: Content::Terminal {
                tabs: vec![session],
                active: Some(session),
            },
        };
        if self.wrap(beside, Direction::Right, leaf).is_none() {
            return false;
        }
        if let Some(Node::Leaf {
            content: Content::Terminal { tabs, active },
            ..
        }) = self.root.find_mut(source)
        {
            tabs.retain(|id| *id != session);
            if *active == Some(session) {
                *active = tabs.first().copied();
            }
        }
        self.clean();
        self.maximized = None;
        self.version += 1;
        true
    }
    pub fn default_terminal_region(&self) -> Option<RegionId> {
        self.default_terminal
    }
    pub fn is_maximized(&self, region: RegionId) -> bool {
        self.maximized.as_ref().is_some_and(|m| m.0 == region)
    }
    /// Gives `region` nearly all of its parent split, which squeezes its siblings
    /// down to their minimum sizes; a second call restores the previous weights.
    /// Returns whether anything changed.
    pub fn toggle_maximize(&mut self, region: RegionId) -> bool {
        if let Some((_, split, weights)) = self.maximized.take() {
            if let Some(current) = self.sizes.get_mut(&split) {
                if current.len() == weights.len() {
                    *current = weights;
                }
            }
            self.version += 1;
            return true;
        }
        fn parent(node: &Node, target: RegionId) -> Option<RegionId> {
            let Node::Split { id, children, .. } = node else {
                return None;
            };
            if children.iter().any(|child| child.id() == target) {
                return Some(*id);
            }
            children.iter().find_map(|child| parent(child, target))
        }
        let Some(split) = parent(&self.root, region) else {
            return false;
        };
        let Some(Node::Split { children, .. }) = self.root.find(split) else {
            return false;
        };
        let Some(index) = children.iter().position(|child| child.id() == region) else {
            return false;
        };
        let Some(previous) = self.sizes.get(&split).cloned() else {
            return false;
        };
        let mut next = vec![0.001; previous.len()];
        next[index] = 1.0;
        self.sizes.insert(split, next);
        self.maximized = Some((region, split, previous));
        self.version += 1;
        true
    }
    pub(crate) fn alloc(&mut self) -> RegionId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    pub fn leaves(&self) -> Vec<(RegionId, Content)> {
        let mut out = vec![];
        self.root.leaves(&mut out);
        out
    }
    pub fn terminal_region(&self, session: u64) -> Option<RegionId> {
        self.leaves().into_iter().find_map(|(id, c)| match c {
            Content::Terminal { tabs, .. } if tabs.contains(&session) => Some(id),
            _ => None,
        })
    }
    pub fn terminal_view(&self, id: RegionId) -> Option<(Vec<u64>, Option<u64>)> {
        match self.root.find(id)? {
            Node::Leaf {
                content: Content::Terminal { tabs, active },
                ..
            } => Some((tabs.clone(), *active)),
            _ => None,
        }
    }
    /// Moves a session within its own tab strip to a final index.
    pub fn reorder_terminal(&mut self, session: u64, index: usize) -> bool {
        let Some(region) = self.terminal_region(session) else {
            return false;
        };
        let Some(Node::Leaf {
            content: Content::Terminal { tabs, .. },
            ..
        }) = self.root.find_mut(region)
        else {
            return false;
        };
        let Some(from) = tabs.iter().position(|id| *id == session) else {
            return false;
        };
        let to = index.min(tabs.len() - 1);
        if from == to {
            return false;
        }
        let id = tabs.remove(from);
        tabs.insert(to, id);
        self.version += 1;
        true
    }
    pub fn default_terminal_active(&self) -> Option<u64> {
        let (tabs, active) = self.terminal_view(self.default_terminal?)?;
        active
            .filter(|id| tabs.contains(id))
            .or_else(|| tabs.first().copied())
    }
    pub fn terminal_visible(&self, session: u64, visible: Visibility) -> bool {
        self.terminal_region(session)
            .is_some_and(|region| self.region_visible(region, visible))
    }
    pub(crate) fn scoped_visibility(&self, flags: Visibility) -> RegionVisibility<'_> {
        RegionVisibility {
            flags,
            hidden: &self.hidden_regions,
            default_terminal: self.default_terminal,
        }
    }
    pub fn region_visible(&self, region: RegionId, flags: Visibility) -> bool {
        self.root
            .find(region)
            .is_some_and(|node| enabled(node, self.scoped_visibility(flags)))
    }
    /// Returns false for missing/non-leaf regions or an unchanged value.
    pub fn set_region_visible(&mut self, region: RegionId, shown: bool) -> bool {
        if !matches!(self.root.find(region), Some(Node::Leaf { .. })) {
            return false;
        }
        let changed = if shown {
            self.hidden_regions.remove(&region)
        } else {
            self.hidden_regions.insert(region)
        };
        if changed {
            self.version += 1;
        }
        changed
    }
}
