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
pub(crate) struct RegionVisibility<'a> {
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
        let changed = Hold {
            sizes: &mut self.sizes,
            wanted: &self.drawer_widths,
            squeeze: &mut self.drawer_squeeze,
            resized,
            v: visible,
        }
        .hold(&self.root, old, rect);
        if changed {
            self.version += 1;
        }
        changed || (previous - rect.width()).abs() >= 0.01
    }
}

mod drop;
mod geometry;
mod measure;
mod regions;
mod sessions;
#[cfg(test)]
mod tests;

use crate::domain::application_layout::geometry::*;
