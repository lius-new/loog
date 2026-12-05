//! Application layout: sessions.

use crate::domain::application_layout::*;

impl ApplicationLayout {
    /// The overview includes hidden leaves in their original locations.
    pub fn overview(&self, rect: Rect) -> Snapshot {
        let mut layout = self.clone();
        layout.hidden_regions.clear();
        layout.snapshot(
            rect,
            Visibility {
                git: true,
                files: true,
                terminal: true,
            },
        )
    }
    /// New sessions join the default tab strip. Only explicit DropPlans move items
    /// elsewhere; neither the selected terminal nor a legacy group chooses position.
    pub fn attach(&mut self, session: u64) -> RegionId {
        if let Some(existing) = self.terminal_region(session) {
            return existing;
        }
        let region = self
            .default_terminal
            .filter(|id| {
                matches!(
                    self.root.find(*id),
                    Some(Node::Leaf {
                        content: Content::Terminal { .. },
                        ..
                    })
                )
            })
            .unwrap_or_else(|| {
                let region = self.alloc();
                let leaf = Node::Leaf {
                    id: region,
                    content: Content::Terminal {
                        tabs: vec![],
                        active: None,
                    },
                };
                let editor = self
                    .leaves()
                    .into_iter()
                    .find_map(|(id, content)| (content == Content::Editor).then_some(id))
                    .expect("application layout contains an editor");
                let split = self
                    .wrap(editor, Direction::Down, leaf)
                    .expect("editor region exists");
                self.sizes.insert(
                    split,
                    vec![
                        1.0 - self.default_terminal_fraction,
                        self.default_terminal_fraction,
                    ],
                );
                self.default_terminal = Some(region);
                region
            });
        if let Some(Node::Leaf {
            content: Content::Terminal { tabs, active },
            ..
        }) = self.root.find_mut(region)
        {
            tabs.push(session);
            *active = Some(session);
            self.version += 1;
            return region;
        }
        unreachable!("default terminal must be a terminal leaf");
    }
    /// Joins `session` to the strip of the terminal region holding `beside`, so a
    /// terminal created from a detached region stays there. Falls back to the
    /// default strip when `beside` is unknown.
    pub fn attach_beside(&mut self, session: u64, beside: u64) -> RegionId {
        if let Some(existing) = self.terminal_region(session) {
            return existing;
        }
        let Some(region) = self.terminal_region(beside) else {
            return self.attach(session);
        };
        if let Some(Node::Leaf {
            content: Content::Terminal { tabs, active },
            ..
        }) = self.root.find_mut(region)
        {
            tabs.push(session);
            *active = Some(session);
            self.version += 1;
        }
        region
    }
    /// Reconcile creates/closes from existing commands without touching controllers.
    pub fn sync(&mut self, sessions: &[(u64, u64)], active_id: Option<u64>) {
        let before = self.clone();
        let ids = sessions.iter().map(|p| p.0).collect::<HashSet<_>>();
        for (region, content) in self.leaves() {
            if let Content::Terminal { .. } = content
                && let Some(Node::Leaf {
                    content: Content::Terminal { tabs, active },
                    ..
                }) = self.root.find_mut(region)
            {
                tabs.retain(|id| ids.contains(id));
                if !active.is_some_and(|id| tabs.contains(&id)) {
                    *active = tabs.first().copied();
                }
            }
        }
        for &(id, _) in sessions {
            if self.terminal_region(id).is_some() {
                continue;
            }
            self.attach(id);
        }
        if let Some(active_id) = active_id
            && let Some(region) = self.terminal_region(active_id)
            && let Some(Node::Leaf {
                content: Content::Terminal { active, .. },
                ..
            }) = self.root.find_mut(region)
        {
            *active = Some(active_id);
        }
        self.clean();
        if self.root != before.root || self.sizes != before.sizes {
            self.version = before.version + 1;
        }
    }
    pub fn content_rect(&self, snapshot: &Snapshot, kind: &Content) -> Option<Rect> {
        snapshot
            .regions
            .iter()
            .find(|(_, c, _)| c == kind)
            .map(|(_, _, r)| *r)
    }
    /// Exchange leaf locations while identities, visibility and session ownership follow the content.
    pub fn swap_regions(&mut self, first: RegionId, second: RegionId) -> bool {
        if first == second {
            return false;
        }
        let Some(a @ Node::Leaf { .. }) = self.root.find(first).cloned() else {
            return false;
        };
        let Some(b @ Node::Leaf { .. }) = self.root.find(second).cloned() else {
            return false;
        };
        fn exchange(node: &mut Node, a: &Node, b: &Node) {
            if node.id() == a.id() {
                *node = b.clone();
            } else if node.id() == b.id() {
                *node = a.clone();
            } else if let Node::Split { children, .. } = node {
                for child in children {
                    exchange(child, a, b);
                }
            }
        }
        exchange(&mut self.root, &a, &b);
        self.maximized = None;
        self.version += 1;
        true
    }
}
