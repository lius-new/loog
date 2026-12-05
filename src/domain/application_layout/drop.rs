//! Application layout: drop.

use crate::domain::application_layout::*;

impl ApplicationLayout {
    pub(crate) fn wrap(
        &mut self,
        target: RegionId,
        direction: Direction,
        leaf: Node,
    ) -> Option<RegionId> {
        let split = self.alloc();
        let node = self.root.find_mut(target)?;
        let original = node.clone();
        let children = if matches!(direction, Direction::Right | Direction::Down) {
            vec![original, leaf]
        } else {
            vec![leaf, original]
        };
        *node = Node::Split {
            id: split,
            axis: direction.axis(),
            children,
        };
        self.sizes.insert(split, vec![0.5, 0.5]);
        Some(split)
    }
    pub fn plan(
        &self,
        session: u64,
        target: &Placement,
        rect: Rect,
        visible: Visibility,
        sessions: Vec<u64>,
    ) -> Option<DropPlan> {
        let source = self.terminal_region(session)?;
        let only_tab = self.terminal_view(source)?.0.len() == 1;
        let mut layout = self.clone();
        let destination = if let Placement::Tabs(destination) = *target {
            if destination == source || self.terminal_view(destination).is_none() {
                return None;
            }
            layout.remove_tab(source, session);
            if let Some(Node::Leaf {
                content: Content::Terminal { tabs, active },
                ..
            }) = layout.root.find_mut(destination)
            {
                tabs.push(session);
                *active = Some(session);
            }
            layout.clean();
            destination
        } else {
            if let Placement::Side(region, _) = *target
                && region == source
                && only_tab
            {
                return None;
            }
            let temporary = layout.alloc();
            layout.insert_terminal(target, session, temporary)?;
            layout.remove_tab(source, session);
            layout.clean();
            // A shared source retains its region; an independent terminal retains its ID.
            if only_tab {
                if let Some(Node::Leaf { id, .. }) = layout.root.find_mut(temporary) {
                    *id = source;
                }
                source
            } else {
                temporary
            }
        };
        if !layout.fit(rect, visible) {
            return None;
        }
        layout.version = self.version + 1;
        Some(DropPlan {
            base_version: self.version,
            layout,
            destination,
            session,
            viewport: rect,
            visibility: visible,
            sessions,
        })
    }
    /// Takes `session` out of the terminal group at `region`, moving focus to its first tab.
    pub(crate) fn remove_tab(&mut self, region: u64, session: u64) {
        if let Some(Node::Leaf {
            content: Content::Terminal { tabs, active },
            ..
        }) = self.root.find_mut(region)
        {
            tabs.retain(|id| *id != session);
            if *active == Some(session) {
                *active = tabs.first().copied();
            }
        }
    }
    /// Inserts a new single-terminal leaf named `temporary` at a non-tab placement.
    pub(crate) fn insert_terminal(
        &mut self,
        target: &Placement,
        session: u64,
        temporary: u64,
    ) -> Option<()> {
        let leaf = Node::Leaf {
            id: temporary,
            content: Content::Terminal {
                tabs: vec![session],
                active: Some(session),
            },
        };
        match *target {
            Placement::Tabs(_) => unreachable!("tab-group placement is handled by the caller"),
            Placement::Outer(dir) => {
                self.wrap(self.root.id(), dir, leaf)?;
            }
            Placement::Side(region, dir) => {
                self.wrap(region, dir, leaf)?;
            }
            Placement::Between {
                split,
                before,
                after,
            } => {
                let Some(Node::Split { children, .. }) = self.root.find_mut(split) else {
                    return None;
                };
                if before >= after || after >= children.len() {
                    return None;
                }
                let sizes = self.sizes.get_mut(&split)?;
                let extra = (sizes[before] + sizes[after]) / 3.0;
                sizes[before] *= 2.0 / 3.0;
                sizes[after] *= 2.0 / 3.0;
                children.insert(after, leaf);
                sizes.insert(after, extra);
            }
        }
        Some(())
    }
    pub fn commit(
        &mut self,
        plan: DropPlan,
        rect: Rect,
        visibility: Visibility,
        sessions: &[u64],
    ) -> bool {
        if self.version != plan.base_version
            || rect != plan.viewport
            || visibility != plan.visibility
            || sessions != plan.sessions
            || self.terminal_region(plan.session).is_none()
        {
            return false;
        }
        *self = plan.layout;
        true
    }
    pub(crate) fn clean(&mut self) {
        fn clean(node: &mut Node, sizes: &mut HashMap<RegionId, Vec<f32>>) -> bool {
            match node {
                Node::Leaf {
                    content: Content::Terminal { tabs, .. },
                    ..
                } => tabs.is_empty(),
                Node::Leaf { .. } => false,
                Node::Split { id, children, .. } => {
                    let mut removed = vec![];
                    for (i, child) in children.iter_mut().enumerate() {
                        if clean(child, sizes) {
                            removed.push(i);
                        }
                    }
                    let weights = sizes.get_mut(id).unwrap();
                    for i in removed.into_iter().rev() {
                        children.remove(i);
                        let freed = weights.remove(i);
                        if !weights.is_empty() {
                            let near = i.min(weights.len() - 1);
                            weights[near] += freed;
                        }
                    }
                    if children.is_empty() {
                        sizes.remove(id);
                        true
                    } else if children.len() == 1 {
                        let split = *id;
                        *node = children.remove(0);
                        sizes.remove(&split);
                        false
                    } else {
                        children.is_empty()
                    }
                }
            }
        }
        clean(&mut self.root, &mut self.sizes);
        self.hidden_regions
            .retain(|id| self.root.find(*id).is_some());
        self.default_terminal = self
            .default_terminal
            .filter(|id| self.root.find(*id).is_some());
    }
}
