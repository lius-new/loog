//! Window content topology. Sizes and terminal ownership are independent of PTYs.
use crate::domain::geometry::Rect;
use crate::domain::pane_layout::{Axis, Direction};
use std::collections::{HashMap, HashSet};

pub type RegionId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Editor,
    Git,
    Files,
    /// Sessions share a tab strip; the active session's split group occupies the body.
    Terminal {
        tabs: Vec<u64>,
        active: Option<u64>,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf {
        id: RegionId,
        content: Content,
    },
    Split {
        id: RegionId,
        axis: Axis,
        children: Vec<Node>,
    },
}
impl Node {
    pub fn id(&self) -> RegionId {
        match self {
            Self::Leaf { id, .. } | Self::Split { id, .. } => *id,
        }
    }
    fn find(&self, id: RegionId) -> Option<&Self> {
        if self.id() == id {
            return Some(self);
        }
        match self {
            Self::Split { children, .. } => children.iter().find_map(|n| n.find(id)),
            _ => None,
        }
    }
    fn find_mut(&mut self, id: RegionId) -> Option<&mut Self> {
        if self.id() == id {
            return Some(self);
        }
        match self {
            Self::Split { children, .. } => children.iter_mut().find_map(|n| n.find_mut(id)),
            _ => None,
        }
    }
    fn leaves(&self, out: &mut Vec<(RegionId, Content)>) {
        match self {
            Self::Leaf { id, content } => out.push((*id, content.clone())),
            Self::Split { children, .. } => {
                for n in children {
                    n.leaves(out);
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Visibility {
    pub git: bool,
    pub files: bool,
    /// Controls only the default terminal region; detached regions stay visible.
    pub terminal: bool,
}
#[derive(Clone, Copy)]
struct RegionVisibility<'a> {
    flags: Visibility,
    hidden: &'a HashSet<RegionId>,
    default_terminal: Option<RegionId>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ApplicationLayout {
    pub root: Node,
    /// Fractions belong to split IDs, never to terminal sessions.
    pub sizes: HashMap<RegionId, Vec<f32>>,
    pub version: u64,
    /// Hiding a leaf preserves its topology, proportions and live sessions.
    hidden_regions: HashSet<RegionId>,
    /// New sessions always join this tabbed region, independently of focus/groups.
    default_terminal: Option<RegionId>,
    default_terminal_fraction: f32,
    next_id: RegionId,
    /// Width of the area the weights were last laid out in, so a window resize can
    /// tell how the other regions shared it.
    viewport_width: f32,
    /// The width each drawer (files, changes) has when there is room: set at the
    /// start and by dragging its divider, and not touched by a window resize.
    drawer_widths: HashMap<RegionId, f32>,
    /// Per split with drawers: the share of their widths they get while the window
    /// is too narrow for all of them, and which drawers were shown when it was
    /// worked out. Showing or hiding a drawer leaves the share alone, so the other
    /// drawers do not change width; only a window resize works it out again.
    drawer_squeeze: HashMap<RegionId, (f32, Vec<RegionId>)>,
    /// The region that was maximized, its parent split and the weights that split
    /// had before, so toggling again restores them.
    maximized: Option<(RegionId, RegionId, Vec<f32>)>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub split: RegionId,
    pub before: usize,
    pub after: usize,
    pub axis: Axis,
    pub parent: Rect,
    pub position: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub regions: Vec<(RegionId, Content, Rect)>,
    pub dividers: Vec<Divider>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Placement {
    Tabs(RegionId),
    Outer(Direction),
    Side(RegionId, Direction),
    Between {
        split: RegionId,
        before: usize,
        after: usize,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct DropPlan {
    pub base_version: u64,
    pub layout: ApplicationLayout,
    pub destination: RegionId,
    pub session: u64,
    pub viewport: Rect,
    pub visibility: Visibility,
    pub sessions: Vec<u64>,
}

impl ApplicationLayout {
    pub fn initial(rect: Rect, git_width: f32, files_width: f32, terminal_height: f32) -> Self {
        let terminal_height = terminal_height
            .max(120.0)
            .min(rect.height().max(240.0) - 120.0);
        let leaf = |id, content| Node::Leaf { id, content };
        Self {
            root: Node::Split {
                id: 5,
                axis: Axis::Horizontal,
                // The file tree stands at the left of the editor and the changes
                // at the right.
                children: vec![
                    leaf(3, Content::Files),
                    Node::Split {
                        id: 6,
                        axis: Axis::Vertical,
                        children: vec![
                            leaf(1, Content::Editor),
                            leaf(
                                4,
                                Content::Terminal {
                                    tabs: vec![],
                                    active: None,
                                },
                            ),
                        ],
                    },
                    leaf(2, Content::Git),
                ],
            },
            sizes: HashMap::from([
                (
                    5,
                    vec![
                        files_width / rect.width(),
                        (rect.width() - git_width - files_width).max(200.0) / rect.width(),
                        git_width / rect.width(),
                    ],
                ),
                (
                    6,
                    vec![
                        (rect.height() - terminal_height).max(120.0) / rect.height(),
                        terminal_height / rect.height(),
                    ],
                ),
            ]),
            version: 0,
            hidden_regions: HashSet::new(),
            default_terminal: Some(4),
            default_terminal_fraction: (terminal_height / rect.height().max(1.0)).clamp(0.1, 0.7),
            next_id: 7,
            viewport_width: rect.width(),
            drawer_widths: HashMap::from([(3, files_width), (2, git_width)]),
            drawer_squeeze: HashMap::new(),
            maximized: None,
        }
    }
    /// Lays the weights out for the content area as it is now. The file tree and the
    /// changes drawer have the width they were given however the window changes,
    /// and the editor's split takes the difference, until the editor would get
    /// narrower than [`EDITOR_FLOOR`]: from there the drawers give up width
    /// together, and take it back as the window grows. Heights and every other
    /// split keep their proportions. Returns whether any weight changed.
    pub fn hold_drawer_widths(&mut self, rect: Rect, visible: Visibility) -> bool {
        let previous = std::mem::replace(&mut self.viewport_width, rect.width());
        let visible = RegionVisibility {
            flags: visible,
            hidden: &self.hidden_regions,
            default_terminal: self.default_terminal,
        };
        let old_width = if previous > 0.0 {
            previous
        } else {
            rect.width()
        };
        let old = Rect::new(rect.left, rect.top, rect.left + old_width, rect.bottom);
        let resized = previous > 0.0 && (previous - rect.width()).abs() >= 0.01;
        let changed = hold(
            &self.root,
            &mut self.sizes,
            &self.drawer_widths,
            &mut self.drawer_squeeze,
            resized,
            old,
            rect,
            visible,
        );
        if changed {
            self.version += 1;
        }
        changed || (previous - rect.width()).abs() >= 0.01
    }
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
    fn alloc(&mut self) -> RegionId {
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
    fn scoped_visibility(&self, flags: Visibility) -> RegionVisibility<'_> {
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

    fn wrap(&mut self, target: RegionId, direction: Direction, leaf: Node) -> Option<RegionId> {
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
    fn remove_tab(&mut self, region: u64, session: u64) {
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
    fn insert_terminal(&mut self, target: &Placement, session: u64, temporary: u64) -> Option<()> {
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
    fn clean(&mut self) {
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
    fn fit(&mut self, rect: Rect, visible: Visibility) -> bool {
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
fn enabled(node: &Node, v: RegionVisibility<'_>) -> bool {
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
fn minimum(node: &Node, v: RegionVisibility<'_>) -> (f32, f32) {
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
fn min_extent(n: &Node, axis: Axis, v: RegionVisibility<'_>) -> f32 {
    let m = minimum(n, v);
    match axis {
        Axis::Horizontal => m.0,
        Axis::Vertical => m.1,
    }
}
fn extent(r: Rect, a: Axis) -> f32 {
    match a {
        Axis::Horizontal => r.width(),
        Axis::Vertical => r.height(),
    }
}
fn allocations(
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
fn child_rects(rect: Rect, axis: Axis, allocations: &[f32]) -> Vec<Rect> {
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

/// Moves a split from the area `old` to the area `new`, which differ in width. A
/// drawer is a file tree or changes leaf directly inside a horizontal split; it
/// gets the width in `wanted` unless the others would fall below [`EDITOR_FLOOR`].
/// Returns whether a weight changed.
fn hold(
    node: &Node,
    sizes: &mut HashMap<RegionId, Vec<f32>>,
    wanted: &HashMap<RegionId, f32>,
    squeeze: &mut HashMap<RegionId, (f32, Vec<RegionId>)>,
    resized: bool,
    old: Rect,
    new: Rect,
    v: RegionVisibility<'_>,
) -> bool {
    let Node::Split { id, axis, children } = node else {
        return false;
    };
    if !enabled(node, v) {
        return false;
    }
    let before = allocations(children, &sizes[id], *axis, old, v);
    let mut changed = hold_drawers(node, sizes, wanted, squeeze, resized, &before, new, v);
    let after = allocations(children, &sizes[id], *axis, new, v);
    let old_rects = child_rects(old, *axis, &before);
    let new_rects = child_rects(new, *axis, &after);
    for (child, (old, new)) in children.iter().zip(old_rects.into_iter().zip(new_rects)) {
        if enabled(child, v) {
            changed |= hold(child, sizes, wanted, squeeze, resized, old, new, v);
        }
    }
    changed
}
/// Works out the drawers' share of a horizontal split when the window width changes, and
/// rewrites the split's weights. `before` is the old allocation of every child.
fn hold_drawers(
    node: &Node,
    sizes: &mut HashMap<RegionId, Vec<f32>>,
    wanted: &HashMap<RegionId, f32>,
    squeeze: &mut HashMap<RegionId, (f32, Vec<RegionId>)>,
    resized: bool,
    before: &[f32],
    new: Rect,
    v: RegionVisibility<'_>,
) -> bool {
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
fn geometry(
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

#[cfg(test)]
mod tests {
    use crate::domain::application_layout::*;
    const V: Visibility = Visibility {
        git: true,
        files: true,
        terminal: true,
    };
    fn setup() -> (ApplicationLayout, Rect) {
        let rect = Rect::new(0.0, 30.0, 1200.0, 800.0);
        let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
        layout.sync(&[(10, 10), (11, 11)], Some(10));
        (layout, rect)
    }
    #[test]
    fn swapping_regions_preserves_identities_hidden_masks_and_terminal_ownership() {
        let (mut layout, rect) = setup();
        layout.set_region_visible(1, false);
        let before = layout.clone();
        let original = layout.overview(rect);
        assert!(!layout.swap_regions(1, 1));
        assert!(!layout.swap_regions(1, 999));
        assert!(!layout.swap_regions(1, 5));
        assert_eq!(layout, before);
        assert!(layout.swap_regions(1, 4));
        assert_eq!(layout.sizes, before.sizes);
        assert_eq!(
            layout.default_terminal_region(),
            before.default_terminal_region()
        );
        assert_eq!(layout.terminal_region(10), before.terminal_region(10));
        assert_eq!(layout.terminal_view(4), before.terminal_view(4));
        assert!(!layout.region_visible(1, V));
        let swapped = layout.overview(rect);
        assert_eq!(
            layout.content_rect(&swapped, &Content::Editor),
            original
                .regions
                .iter()
                .find(|(id, _, _)| *id == 4)
                .map(|(_, _, rect)| *rect)
        );
        assert!(layout.swap_regions(1, 4));
        assert_eq!(layout.root, before.root);
        assert_eq!(layout.sizes, before.sizes);
    }

    #[test]
    fn the_drawers_keep_their_width_while_the_window_is_resized() {
        let rect = Rect::new(0.0, 30.0, 1200.0, 800.0);
        let mut layout = ApplicationLayout::initial(rect, 300.0, 240.0, 240.0);
        layout.attach(10);
        let widths = |layout: &ApplicationLayout, rect: Rect| {
            let snapshot = layout.snapshot(rect, V);
            let width =
                |content: &Content| layout.content_rect(&snapshot, content).unwrap().width();
            (
                width(&Content::Files),
                width(&Content::Editor),
                width(&Content::Git),
            )
        };
        assert_eq!(widths(&layout, rect), (240.0, 660.0, 300.0));
        // Wide enough for the editor to keep its floor: the drawers do not move.
        for width in [1100.0, 1600.0, 1020.0, 1200.0] {
            let resized = Rect::new(0.0, 30.0, width, 800.0);
            layout.hold_drawer_widths(resized, V);
            let (files, editor, git) = widths(&layout, resized);
            assert!((files - 240.0).abs() < 0.01, "files at {width}: {files}");
            assert!((git - 300.0).abs() < 0.01, "git at {width}: {git}");
            assert!((editor - (width - 540.0)).abs() < 0.01, "editor at {width}");
        }
        // Narrower, the editor keeps its floor and the drawers narrow together ...
        let narrow = Rect::new(0.0, 30.0, 800.0, 800.0);
        layout.hold_drawer_widths(narrow, V);
        let (files, editor, git) = widths(&layout, narrow);
        assert!((editor - EDITOR_FLOOR).abs() < 0.01, "editor: {editor}");
        assert!((files / git - 240.0 / 300.0).abs() < 0.001, "{files} {git}");
        // ... and give the width back when the window grows again.
        layout.hold_drawer_widths(rect, V);
        assert_eq!(widths(&layout, rect), (240.0, 660.0, 300.0));
        // The same layout again changes nothing, so a frame does not dirty the state.
        assert!(!layout.hold_drawer_widths(rect, V));
        // Dragging a divider chooses the width the drawer keeps from then on.
        let divider = layout
            .snapshot(rect, V)
            .dividers
            .into_iter()
            .find(|divider| divider.split == 5 && divider.before == 0)
            .unwrap();
        assert!(layout.resize(&divider, 300.0, V));
        let wider = Rect::new(0.0, 30.0, 1500.0, 800.0);
        layout.hold_drawer_widths(wider, V);
        assert!((widths(&layout, wider).0 - 300.0).abs() < 0.01);
        // With the other drawer hidden, the one that shows keeps its width too.
        let hidden = Visibility { git: false, ..V };
        for window in [1000.0, 1400.0] {
            let resized = Rect::new(0.0, 30.0, window, 800.0);
            layout.hold_drawer_widths(resized, hidden);
            let snapshot = layout.snapshot(resized, hidden);
            assert_eq!(layout.content_rect(&snapshot, &Content::Git), None);
            let files = layout.content_rect(&snapshot, &Content::Files).unwrap();
            assert!((files.width() - 300.0).abs() < 0.01, "at {window}");
        }
    }

    #[test]
    fn showing_a_drawer_does_not_change_the_width_of_the_one_already_shown() {
        // Too narrow for both drawers and the editor floor.
        let rect = Rect::new(0.0, 30.0, 1000.0, 800.0);
        let mut layout = ApplicationLayout::initial(rect, 288.0, 288.0, 240.0);
        layout.attach(10);
        let files_only = Visibility { git: false, ..V };
        let width = |layout: &ApplicationLayout, visible, content: &Content| {
            let snapshot = layout.snapshot(rect, visible);
            layout.content_rect(&snapshot, content).unwrap().width()
        };
        layout.hold_drawer_widths(rect, files_only);
        assert!((width(&layout, files_only, &Content::Files) - 288.0).abs() < 0.01);
        // The changes drawer opens: it comes in at its width and the editor gives way.
        layout.hold_drawer_widths(rect, V);
        assert!((width(&layout, V, &Content::Files) - 288.0).abs() < 0.01);
        assert!((width(&layout, V, &Content::Git) - 288.0).abs() < 0.01);
        // And closes again.
        layout.hold_drawer_widths(rect, files_only);
        assert!((width(&layout, files_only, &Content::Files) - 288.0).abs() < 0.01);
        // A resize of the window is what makes the drawers share the shortage.
        layout.hold_drawer_widths(rect, V);
        let resized = Rect::new(0.0, 30.0, 1001.0, 800.0);
        layout.hold_drawer_widths(resized, V);
        let snapshot = layout.snapshot(resized, V);
        let editor = layout.content_rect(&snapshot, &Content::Editor).unwrap();
        assert!((editor.width() - EDITOR_FLOOR).abs() < 0.01);
    }

    #[test]
    fn default_dock_stays_between_full_height_drawers_as_visibility_changes() {
        for width in [1200.0, 500.0] {
            let rect = Rect::new(20.0, 30.0, 20.0 + width, 800.0);
            let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
            layout.attach(10);
            for git in [false, true] {
                for files in [false, true] {
                    for terminal in [false, true] {
                        let snapshot = layout.snapshot(
                            rect,
                            Visibility {
                                git,
                                files,
                                terminal,
                            },
                        );
                        let editor = layout.content_rect(&snapshot, &Content::Editor).unwrap();
                        let dock = snapshot.regions.iter().find(|(id, _, _)| *id == 4);
                        if terminal {
                            let dock = dock.unwrap().2;
                            assert_eq!(dock.left, editor.left);
                            assert_eq!(dock.right, editor.right);
                            assert_eq!(dock.top, editor.bottom);
                            assert_eq!(dock.bottom, rect.bottom);
                        } else {
                            assert!(dock.is_none());
                            assert_eq!(editor.bottom, rect.bottom);
                        }
                        for (content, shown) in [(Content::Git, git), (Content::Files, files)] {
                            let drawer = layout.content_rect(&snapshot, &content);
                            assert_eq!(drawer.is_some(), shown);
                            if let Some(drawer) = drawer {
                                assert_eq!(drawer.top, rect.top);
                                assert_eq!(drawer.bottom, rect.bottom);
                                if content == Content::Files {
                                    assert_eq!(drawer.right, editor.left);
                                } else {
                                    assert_eq!(drawer.left, editor.right);
                                }
                            }
                        }
                        if !files {
                            assert_eq!(editor.left, rect.left);
                        }
                        if !git {
                            assert_eq!(editor.right, rect.right);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn visibility_overview_retains_locations_while_workspace_reflows_and_restores() {
        let (mut layout, rect) = setup();
        assert!(layout.split_beside(11, 1));
        let before = layout.snapshot(rect, V);
        let sizes = layout.sizes.clone();
        let terminal = layout.terminal_region(11).unwrap();
        assert!(layout.set_region_visible(terminal, false));
        assert!(!layout.terminal_visible(11, V));
        assert_eq!(layout.overview(rect), before);
        let hidden = layout.snapshot(rect, V);
        assert!(hidden.regions.iter().all(|(id, _, _)| *id != terminal));
        assert!(
            hidden
                .regions
                .iter()
                .find(|(id, _, _)| *id == 1)
                .unwrap()
                .2
                .width()
                > before
                    .regions
                    .iter()
                    .find(|(id, _, _)| *id == 1)
                    .unwrap()
                    .2
                    .width()
        );
        assert!(layout.set_region_visible(terminal, true));
        assert_eq!(layout.snapshot(rect, V), before);
        assert_eq!(layout.sizes, sizes);
        for (id, _) in layout.leaves() {
            layout.set_region_visible(id, false);
        }
        assert!(layout.snapshot(rect, V).regions.is_empty());
        assert_eq!(layout.overview(rect), before);
        assert!(!layout.set_region_visible(9999, false));
        for (id, _) in layout.leaves() {
            layout.set_region_visible(id, true);
        }
        assert_eq!(layout.snapshot(rect, V), before);
    }
    fn region(layout: &ApplicationLayout, rect: Rect, id: u64) -> Rect {
        layout
            .snapshot(rect, V)
            .regions
            .into_iter()
            .find(|r| r.0 == id)
            .unwrap()
            .2
    }
    #[test]
    fn maximizing_the_terminal_squeezes_the_editor_and_toggling_restores_the_split() {
        let (mut layout, rect) = setup();
        let terminal = layout.terminal_region(10).unwrap();
        let before = region(&layout, rect, terminal);
        let editor_before = region(&layout, rect, 1);
        let git_before = region(&layout, rect, 2);
        let files_before = region(&layout, rect, 3);
        assert!(!layout.is_maximized(terminal));

        assert!(layout.toggle_maximize(terminal));
        assert!(layout.is_maximized(terminal));
        let maximized = region(&layout, rect, terminal);
        let editor = region(&layout, rect, 1);
        assert!(maximized.height() > before.height());
        // The editor keeps its 120px minimum and the drawers keep their widths.
        assert_eq!(editor.height(), 120.0);
        assert_eq!(editor.left, editor_before.left);
        assert_eq!(editor.right, editor_before.right);
        assert_eq!(maximized.left, editor.left);
        assert_eq!(maximized.right, editor.right);
        assert_eq!(region(&layout, rect, 2), git_before);
        assert_eq!(region(&layout, rect, 3), files_before);
        assert!((maximized.top - editor.bottom).abs() < 0.01);
        assert!((maximized.bottom - rect.bottom).abs() < 0.01);

        assert!(layout.toggle_maximize(terminal));
        assert!(!layout.is_maximized(terminal));
        assert_eq!(region(&layout, rect, terminal), before);
        assert_eq!(region(&layout, rect, 1), editor_before);
    }

    #[test]
    fn splitting_places_a_session_beside_its_region_with_a_draggable_divider() {
        let (mut layout, rect) = setup();
        let terminal = layout.terminal_region(10).unwrap();
        let before = region(&layout, rect, terminal);
        // Session 11 shares the default strip with 10; split it off to the right.
        assert_eq!(layout.terminal_region(11), Some(terminal));
        assert!(layout.split_beside(11, terminal));
        let moved = layout.terminal_region(11).unwrap();
        assert_ne!(moved, terminal);
        assert_eq!(layout.terminal_region(10), Some(terminal));
        let (left, right) = (
            region(&layout, rect, terminal),
            region(&layout, rect, moved),
        );
        assert!((left.width() + right.width() - before.width()).abs() < 1.0);
        assert!((left.width() - right.width()).abs() < 1.0);
        assert!((left.right - right.left).abs() < 1.0);
        // Their shared boundary is a divider the user can drag.
        let divider = layout
            .snapshot(rect, V)
            .dividers
            .into_iter()
            .find(|d| d.axis == Axis::Horizontal && (d.position - left.right).abs() < 2.0)
            .expect("a divider between the two terminals");
        assert!(layout.resize(&divider, divider.position + 100.0, V));
        assert!(region(&layout, rect, terminal).width() > left.width());
    }

    #[test]
    fn a_lone_session_cannot_be_split_from_its_own_region_and_unknown_ones_are_ignored() {
        let mut layout =
            ApplicationLayout::initial(Rect::new(0.0, 30.0, 1200.0, 800.0), 220.0, 220.0, 240.0);
        layout.sync(&[(10, 10)], Some(10));
        let terminal = layout.terminal_region(10).unwrap();
        assert!(!layout.split_beside(10, terminal));
        assert!(!layout.split_beside(99, terminal));
        assert!(!layout.split_beside(10, 999));
    }

    #[test]
    fn dragging_a_divider_ends_the_maximized_state_and_unknown_regions_are_ignored() {
        let (mut layout, rect) = setup();
        let terminal = layout.terminal_region(10).unwrap();
        assert!(!layout.toggle_maximize(999));
        assert!(layout.toggle_maximize(terminal));
        let divider = layout
            .snapshot(rect, V)
            .dividers
            .into_iter()
            .find(|d| d.axis == Axis::Vertical)
            .unwrap();
        // The editor already sits at its minimum, so the divider can only move down.
        assert!(layout.resize(&divider, divider.position + 60.0, V));
        assert!(!layout.is_maximized(terminal));
        // With nothing maximized the next toggle maximizes again.
        assert!(layout.toggle_maximize(terminal));
        assert!(layout.is_maximized(terminal));
    }

    #[test]
    fn outer_moves_beyond_drawers_and_preview_is_pure() {
        for dir in [
            Direction::Left,
            Direction::Right,
            Direction::Up,
            Direction::Down,
        ] {
            let (mut layout, rect) = setup();
            let before = layout.clone();
            let plan = layout
                .plan(10, &Placement::Outer(dir), rect, V, vec![10, 11])
                .unwrap();
            assert_eq!(layout, before);
            let r = region(&plan.layout, rect, plan.destination);
            match dir {
                Direction::Left => assert_eq!(r.left, rect.left),
                Direction::Right => assert_eq!(r.right, rect.right),
                Direction::Up => assert_eq!(r.top, rect.top),
                Direction::Down => assert!((r.bottom - rect.bottom).abs() < 0.01),
            }
            let expected = plan.layout.clone();
            assert!(layout.commit(plan, rect, V, &[10, 11]));
            assert_eq!(layout, expected);
        }
    }
    #[test]
    fn narrow_drawer_split_fits_by_redistributing_surplus() {
        let (layout, rect) = setup();
        let plan = layout
            .plan(
                10,
                &Placement::Side(3, Direction::Right),
                rect,
                V,
                vec![10, 11],
            )
            .unwrap();
        assert!(region(&plan.layout, rect, plan.destination).width() >= 199.99);
        assert!(region(&plan.layout, rect, 3).width() >= 99.99);
        assert!(
            layout
                .plan(
                    10,
                    &Placement::Outer(Direction::Right),
                    Rect::new(0.0, 0.0, 450.0, 300.0),
                    V,
                    vec![10, 11]
                )
                .is_none()
        );
    }
    #[test]
    fn moving_beside_another_terminal_keeps_both_items_and_stable_ids() {
        let (layout, rect) = setup();
        let plan = layout
            .plan(
                10,
                &Placement::Side(1, Direction::Right),
                rect,
                V,
                vec![10, 11],
            )
            .unwrap();
        let destination = plan.destination;
        let layout = plan.layout;
        assert!(
            layout
                .plan(
                    10,
                    &Placement::Side(destination, Direction::Down),
                    rect,
                    V,
                    vec![10, 11]
                )
                .is_none()
        );
        let other = layout.terminal_region(11).unwrap();
        let plan = layout
            .plan(
                10,
                &Placement::Side(other, Direction::Right),
                rect,
                V,
                vec![10, 11],
            )
            .unwrap();
        assert_eq!(plan.layout.terminal_region(10), Some(destination));
        assert_eq!(plan.layout.terminal_region(11), Some(other));
        assert_eq!(
            plan.layout.terminal_view(destination),
            Some((vec![10], Some(10)))
        );
        assert_eq!(plan.layout.terminal_view(other), Some((vec![11], Some(11))));
        let first = region(&plan.layout, rect, other);
        let second = region(&plan.layout, rect, destination);
        assert!((first.right - second.left).abs() < 0.01);
        assert!(
            plan.layout
                .content_rect(&plan.layout.snapshot(rect, V), &Content::Editor)
                .unwrap()
                .width()
                >= 199.99
        );
    }
    #[test]
    fn divider_insertion_resize_and_hidden_regions_keep_topology() {
        let (layout, rect) = setup();
        let divider = layout
            .snapshot(rect, V)
            .dividers
            .into_iter()
            .find(|d| d.split == 5)
            .unwrap();
        let plan = layout
            .plan(
                10,
                &Placement::Between {
                    split: divider.split,
                    before: divider.before,
                    after: divider.after,
                },
                rect,
                V,
                vec![10, 11],
            )
            .unwrap();
        let r = region(&plan.layout, rect, plan.destination);
        assert!(r.left >= region(&plan.layout, rect, 3).right - 0.01);
        assert!(r.right <= region(&plan.layout, rect, 1).left + 0.01);
        let mut layout = plan.layout;
        let topology = layout.root.clone();
        let d = layout
            .snapshot(rect, V)
            .dividers
            .into_iter()
            .find(|d| d.axis == Axis::Horizontal)
            .unwrap();
        layout.resize(&d, d.position + 40.0, V);
        assert_eq!(layout.root, topology);
        let v = Visibility {
            git: false,
            files: false,
            terminal: false,
        };
        let snapshot = layout.snapshot(rect, v);
        assert_eq!(snapshot.regions.len(), 2);
        assert!(
            snapshot
                .regions
                .iter()
                .any(|(_, c, _)| matches!(c, Content::Terminal { tabs, .. } if tabs == &[10]))
        );
        assert!(
            !snapshot
                .regions
                .iter()
                .any(|(_, c, _)| matches!(c, Content::Terminal { tabs, .. } if tabs.contains(&11)))
        );
        assert_eq!(layout.root, topology);
    }
    #[test]
    fn detached_sessions_keep_visibility_when_the_default_region_is_hidden() {
        let (mut layout, rect) = setup();
        let plan = layout
            .plan(
                10,
                &Placement::Outer(Direction::Left),
                rect,
                V,
                vec![10, 11],
            )
            .unwrap();
        assert!(layout.commit(plan, rect, V, &[10, 11]));
        let hidden = Visibility {
            terminal: false,
            ..V
        };
        assert!(layout.terminal_visible(10, hidden));
        assert!(!layout.terminal_visible(11, hidden));
        let topology = layout.root.clone();
        let snapshot = layout.snapshot(rect, hidden);
        assert!(
            snapshot
                .regions
                .iter()
                .any(|(_, c, _)| matches!(c, Content::Terminal { tabs, .. } if tabs.contains(&10)))
        );
        assert!(
            !snapshot
                .regions
                .iter()
                .any(|(_, c, _)| matches!(c, Content::Terminal { tabs, .. } if tabs.contains(&11)))
        );
        assert_eq!(layout.root, topology);
    }

    #[test]
    fn moving_the_last_default_session_does_not_move_the_default_ownership() {
        let rect = Rect::new(0.0, 0.0, 1600.0, 900.0);
        let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
        layout.sync(&[(10, 10)], Some(10));
        let source = layout.terminal_region(10).unwrap();
        let plan = layout
            .plan(10, &Placement::Outer(Direction::Left), rect, V, vec![10])
            .unwrap();
        assert!(layout.commit(plan, rect, V, &[10]));
        assert_eq!(layout.terminal_region(10), Some(source));
        assert_eq!(layout.default_terminal_active(), None);
        let hidden = Visibility {
            terminal: false,
            ..V
        };
        assert!(layout.terminal_visible(10, hidden));
        let recreated = layout.attach(11);
        assert_ne!(recreated, source);
        assert_eq!(layout.default_terminal_active(), Some(11));
        assert!(layout.terminal_visible(10, hidden));
        assert!(!layout.terminal_visible(11, hidden));
    }

    #[test]
    fn returning_to_the_default_tab_group_restores_its_visibility_scope() {
        let (mut layout, rect) = setup();
        let plan = layout
            .plan(
                10,
                &Placement::Outer(Direction::Left),
                rect,
                V,
                vec![10, 11],
            )
            .unwrap();
        assert!(layout.commit(plan, rect, V, &[10, 11]));
        let default = layout.terminal_region(11).unwrap();
        let before = layout.clone();
        let plan = layout
            .plan(10, &Placement::Tabs(default), rect, V, vec![10, 11])
            .unwrap();
        assert_eq!(
            layout, before,
            "preview must preserve ownership until release"
        );
        assert!(layout.commit(plan, rect, V, &[10, 11]));
        assert_eq!(
            layout.terminal_view(default),
            Some((vec![11, 10], Some(10)))
        );
        assert_eq!(layout.default_terminal_active(), Some(10));
        let hidden = Visibility {
            terminal: false,
            ..V
        };
        assert!(!layout.terminal_visible(10, hidden));
        assert!(!layout.terminal_visible(11, hidden));
    }
    #[test]
    fn stale_model_viewport_visibility_or_closed_session_cannot_commit() {
        let (mut layout, rect) = setup();
        let plan = layout
            .plan(
                10,
                &Placement::Outer(Direction::Left),
                rect,
                V,
                vec![10, 11],
            )
            .unwrap();
        assert!(!layout.commit(plan.clone(), rect, V, &[11]));
        assert!(!layout.commit(
            plan.clone(),
            Rect::new(0.0, 0.0, 1300.0, 800.0),
            V,
            &[10, 11]
        ));
        assert!(!layout.commit(
            plan.clone(),
            rect,
            Visibility { files: false, ..V },
            &[10, 11]
        ));
        layout.sync(&[(11, 11)], Some(11));
        assert!(!layout.commit(plan, rect, V, &[10, 11]));
    }

    #[test]
    fn resizing_after_window_shrink_keeps_the_other_boundary_fixed() {
        let (mut layout, _) = setup();
        let small = Rect::new(0.0, 0.0, 500.0, 600.0);
        let before = layout.snapshot(small, V);
        let git = region(&layout, small, 2);
        let sash = before
            .dividers
            .iter()
            .find(|d| d.split == 5 && d.before == 0)
            .unwrap();
        assert!(layout.resize(sash, sash.position + 20.0, V));
        assert!((region(&layout, small, 2).left - git.left).abs() < 0.01);
        assert!((region(&layout, small, 3).right - (sash.position + 20.0)).abs() < 0.01);
    }

    #[test]
    fn new_sessions_share_one_tab_strip_independently_of_legacy_groups() {
        let rect = Rect::new(0.0, 0.0, 1600.0, 800.0);
        let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
        layout.sync(&[(1, 1), (2, 1), (3, 3)], Some(1));
        let snapshot = layout.snapshot(rect, V);
        let items = snapshot
            .regions
            .iter()
            .filter(|(_, c, _)| matches!(c, Content::Terminal { .. }))
            .collect::<Vec<_>>();
        assert_eq!(items.len(), 1);
        assert_eq!(layout.terminal_view(4), Some((vec![1, 2, 3], Some(1))));
        layout.sync(&[(1, 1), (2, 1), (3, 3)], Some(3));
        assert_eq!(region(&layout, rect, 4), items[0].2);
        assert_eq!(layout.terminal_view(4), Some((vec![1, 2, 3], Some(3))));
        layout.sync(&[(1, 1), (3, 3)], Some(3));
        assert_eq!(layout.terminal_region(2), None);
        assert_eq!(layout.terminal_region(1), Some(4));
        assert_eq!(layout.terminal_region(3), Some(4));
        assert_eq!(layout.terminal_view(4), Some((vec![1, 3], Some(3))));
    }

    #[test]
    fn new_sessions_stay_in_default_strip_after_selecting_a_moved_terminal() {
        let (mut layout, rect) = setup();
        let plan = layout
            .plan(
                10,
                &Placement::Outer(Direction::Left),
                rect,
                V,
                vec![10, 11],
            )
            .unwrap();
        assert!(layout.commit(plan, rect, V, &[10, 11]));
        let moved = layout.terminal_region(10).unwrap();
        let moved_rect = region(&layout, rect, moved);
        let remaining = layout.terminal_region(11).unwrap();
        // Keyboard creation reconciles while the detached session is active.
        layout.sync(&[(10, 10), (11, 11), (12, 10)], Some(10));
        let new = layout.terminal_region(12).unwrap();
        assert_eq!(region(&layout, rect, moved), moved_rect);
        let dock = region(&layout, rect, remaining);
        let new_rect = region(&layout, rect, new);
        assert_eq!(new, remaining);
        assert_eq!(new_rect, dock);
        assert_eq!(
            layout.terminal_view(remaining),
            Some((vec![11, 12], Some(12)))
        );
    }

    #[test]
    fn new_sessions_recreate_the_default_strip_when_all_previous_items_were_moved() {
        let rect = Rect::new(0.0, 0.0, 1600.0, 900.0);
        let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
        layout.sync(&[(10, 10)], Some(10));
        let moved = layout.terminal_region(10).unwrap();
        let plan = layout
            .plan(10, &Placement::Outer(Direction::Left), rect, V, vec![10])
            .unwrap();
        assert!(layout.commit(plan, rect, V, &[10]));
        let moved_rect = region(&layout, rect, moved);
        let git_rect = region(&layout, rect, 2);
        let files_rect = region(&layout, rect, 3);
        layout.sync(&[(10, 10), (11, 11)], Some(10));
        let new = layout.terminal_region(11).unwrap();
        let new_rect = region(&layout, rect, new);
        assert!((new_rect.bottom - rect.bottom).abs() < 0.01);
        let editor = region(&layout, rect, 1);
        assert_eq!(new_rect.left, editor.left);
        assert_eq!(new_rect.right, editor.right);
        assert_eq!(new_rect.top, editor.bottom);
        assert_eq!(region(&layout, rect, 2), git_rect);
        assert_eq!(region(&layout, rect, 3), files_rect);
        assert_eq!(region(&layout, rect, moved), moved_rect);
        assert_eq!(layout.terminal_region(10), Some(moved));
        layout.sync(&[(10, 10)], Some(10));
        layout.sync(&[(10, 10), (12, 12), (13, 13)], Some(10));
        let first = region(&layout, rect, layout.terminal_region(12).unwrap());
        let second = region(&layout, rect, layout.terminal_region(13).unwrap());
        assert_eq!(first.top, second.top);
        assert_eq!(first.bottom, second.bottom);
        assert_eq!(first, second);
        assert_eq!(first, new_rect);
        assert_eq!(region(&layout, rect, moved), moved_rect);
        assert_eq!(layout.terminal_region(10), Some(moved));
    }

    #[test]
    fn a_single_tab_can_be_detached_beside_its_shared_source() {
        let rect = Rect::new(0.0, 0.0, 1600.0, 800.0);
        let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
        layout.sync(&[(1, 1), (2, 1)], Some(1));
        let plan = layout
            .plan(
                1,
                &Placement::Side(4, Direction::Right),
                rect,
                V,
                vec![1, 2],
            )
            .unwrap();
        assert_eq!(layout.terminal_view(4), Some((vec![1, 2], Some(1))));
        assert!(layout.commit(plan, rect, V, &[1, 2]));
        let first = region(&layout, rect, layout.terminal_region(1).unwrap());
        let second = region(&layout, rect, layout.terminal_region(2).unwrap());
        assert!((second.right - first.left).abs() < 0.01);
        assert_eq!(layout.terminal_region(2), Some(4));
        assert_ne!(layout.terminal_region(1), Some(4));
        assert_eq!(layout.terminal_view(4), Some((vec![2], Some(2))));
        layout.attach(3);
        assert_eq!(layout.terminal_view(4), Some((vec![2, 3], Some(3))));
        assert_eq!(
            region(&layout, rect, layout.terminal_region(1).unwrap()),
            first
        );
    }
}
