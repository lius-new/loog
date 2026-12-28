//! Terminals dragged out of the bottom panel. While there are any, the window
//! is divided by the application's layout tree; without one it is laid out as
//! usual. As before the renderer changed, the arrangement lasts as long as the
//! window does.

use super::*;
use super::dock::Dock;
use loog_ui::surfaces::Docked;
use crate::domain::application_layout::{ApplicationLayout, Content, RegionId, Visibility};
use crate::domain::geometry;
use crate::domain::pane_layout::Axis;

/// Stands for the bottom panel in the tree, which keeps its place there even
/// with no terminal of its own.
pub(super) const PANEL: u64 = u64::MAX;
/// The bottom panel, where the header and the tabs ask which place they are of.
pub(super) const DOCK: u64 = 0;

/// Where the parts of the window stand.
#[derive(Default)]
pub(crate) struct Free {
    pub(super) tree: Option<ApplicationLayout>,
    /// Regions holding a terminal each or more, apart from the bottom panel's.
    pub(super) regions: Vec<(RegionId, Rect)>,
    pub(super) dividers: Vec<crate::domain::application_layout::Divider>,
    /// The terminal whose header asked for a new one, which goes beside it.
    pub(super) into: Option<u64>,
    pub(super) files: Rect,
    pub(super) git: Rect,
    pub(super) dock: Rect,
}

fn window(r: geometry::Rect) -> Rect {
    Rect::new(r.left, r.top, r.width(), r.height())
}

impl Shell {
    /// The part of the window between the title and the status bar.
    pub(super) fn body(&self) -> geometry::Rect {
        geometry::Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - STATUS_H).max(TITLE_H + 1.0))
    }

    /// The layout tree of the window as it is now arranged.
    pub(super) fn tree_of_window(&self) -> ApplicationLayout {
        if let Some(tree) = &self.free.tree {
            return tree.clone();
        }
        let body = self.body();
        let mut tree = ApplicationLayout::initial(body, self.git_width, self.sidebar_width, self.terminal_height());
        let sessions = std::iter::once(PANEL).chain(self.terminals.ids()).map(|id| (id, 0)).collect::<Vec<_>>();
        tree.sync(&sessions, self.terminals.model.active_id());
        tree
    }

    /// The terminals of the bottom panel (`DOCK`) or of a region, in the order
    /// their tabs stand.
    pub(super) fn region_ids(&self, region: u64) -> Vec<u64> {
        let ids = self.terminals.ids();
        let Some(tree) = &self.free.tree else {
            return if region == DOCK { ids } else { Vec::new() };
        };
        let home = tree.default_terminal_region();
        ids.into_iter()
            .filter(|&id| {
                let at = tree.terminal_region(id);
                if region == DOCK { at.is_none() || at == home } else { at == Some(region) }
            })
            .collect()
    }

    /// The terminal a place shows.
    pub(super) fn region_active(&self, region: u64) -> Option<u64> {
        let ids = self.region_ids(region);
        let active = self.terminals.model.active_id();
        if let Some(id) = active.filter(|id| ids.contains(id)) {
            return Some(id);
        }
        let kept = self.free.tree.as_ref().and_then(|tree| {
            let at = if region == DOCK { tree.default_terminal_region()? } else { region };
            tree.terminal_view(at)?.1
        });
        kept.filter(|id| ids.contains(id)).or_else(|| ids.first().copied())
    }

    /// The place of a terminal: `DOCK` or a region.
    pub(super) fn region_of(&self, id: u64) -> u64 {
        let found = self.free.tree.as_ref().and_then(|tree| {
            tree.terminal_region(id).filter(|&at| Some(at) != tree.default_terminal_region())
        });
        found.unwrap_or(DOCK)
    }

    /// The place at a point of the window.
    pub(super) fn region_at(&self, x: f32, y: f32) -> u64 {
        self.free.regions.iter().find(|(_, area)| area.contains(x, y)).map_or(DOCK, |region| region.0)
    }

    /// Puts a new terminal where it was asked for, if that is not the bottom
    /// panel, and says whether it did.
    pub(super) fn place_beside(&mut self, id: u64) -> bool {
        let asked = self.free.into.take();
        // One that already has a place is shown where it is.
        if self.free.tree.as_ref().is_some_and(|tree| tree.terminal_region(id).is_some()) {
            return self.region_of(id) != DOCK;
        }
        let group = self.terminals.tab(id).map(|tab| tab.group_id());
        let split = self
            .terminals
            .model
            .tabs()
            .iter()
            .find(|tab| tab.id() != id && Some(tab.group_id()) == group)
            .map(|tab| tab.id());
        let Some(beside) = split.or(asked).filter(|&beside| self.region_of(beside) != DOCK) else { return false };
        let Some(tree) = &mut self.free.tree else { return false };
        if split.is_some() {
            tree.attach_split(id, beside)
        } else {
            tree.attach_beside(id, beside);
            true
        }
    }

    /// Keeps the tree up with the terminals, and gives the usual layout back
    /// once none is outside the bottom panel.
    pub(super) fn settle_free(&mut self) {
        let ids = self.terminals.ids();
        let active = self.terminals.model.active_id();
        let Some(tree) = &mut self.free.tree else {
            self.free.regions.clear();
            self.free.dividers.clear();
            return;
        };
        let sessions = std::iter::once(PANEL).chain(ids).map(|id| (id, 0)).collect::<Vec<_>>();
        tree.sync(&sessions, active);
        let home = tree.default_terminal_region();
        let apart = tree
            .leaves()
            .iter()
            .any(|(id, content)| matches!(content, Content::Terminal { .. }) && Some(*id) != home);
        if !apart {
            self.free.tree = None;
            self.free.regions.clear();
            self.free.dividers.clear();
        }
    }

    pub(super) fn free_visibility(&self) -> Visibility {
        // A panel with no terminal to show makes room, unless it shows another tab.
        let empty = self.dock.tab == Dock::Terminal && self.region_ids(DOCK).is_empty();
        Visibility { git: self.git_open, files: self.sidebar, terminal: self.terminals.open && !empty }
    }

    /// Places the parts of the window from the tree, when there is one.
    pub(super) fn layout_free(&mut self) -> bool {
        self.settle_free();
        let visible = self.free_visibility();
        let body = self.body();
        let maximized = self.terminals.maximized;
        let Some(tree) = &mut self.free.tree else { return false };
        tree.hold_drawer_widths(body, visible);
        let home = tree.default_terminal_region();
        let snapshot = match home.filter(|_| maximized && visible.terminal) {
            Some(home) => {
                let mut full = tree.clone();
                full.toggle_maximize(home);
                full.snapshot(body, visible)
            }
            None => tree.snapshot(body, visible),
        };
        let (mut files, mut git, mut dock, mut editor) = (Rect::default(), Rect::default(), Rect::default(), Rect::default());
        self.free.regions.clear();
        for (id, content, area) in snapshot.regions {
            let area = window(area);
            match content {
                Content::Files => files = area,
                Content::Git => git = area,
                Content::Editor => editor = area,
                Content::Terminal { .. } if Some(id) == home => dock = area,
                Content::Terminal { .. } => self.free.regions.push((id, area)),
            }
        }
        self.free.dividers = snapshot.dividers;
        (self.free.files, self.free.git, self.free.dock) = (files, git, dock);
        let docked = |area: Rect| Docked { shown: area.w, window: area, shift: (0.0, 0.0), open: area.w > 0.0 };
        self.panels.sidebar = docked(files);
        self.panels.git = docked(git);
        self.panels.dock = Docked { shown: dock.h, ..docked(dock) };
        self.pane_area = editor;
        self.terminals.covering = 0.0;
        true
    }

    /// The terminals that have regions of their own, and the edges between.
    pub(super) fn draw_free(&mut self, canvas: &mut Canvas<'_>) {
        if self.free.tree.is_none() {
            return;
        }
        for (region, area) in self.free.regions.clone() {
            canvas.fill(area, c().bg);
            let tools = Rect::new(area.x + 8.0, area.y + 1.0, (area.w - 12.0).max(0.0), super::terminal::HEADER - 1.0);
            let body = Rect::new(area.x, area.y + super::terminal::HEADER, area.w, (area.h - super::terminal::HEADER).max(1.0));
            canvas.clip(area, |canvas| self.draw_terminal_in(canvas, tools, body, region));
        }
        // Their own edges are these.
        self.hits.retain(|hit| !matches!(hit, Hit::SidebarSash | Hit::GitSash | Hit::TerminalSash));
        for (index, divider) in self.free.dividers.clone().into_iter().enumerate() {
            let parent = window(divider.parent);
            let at = divider.position;
            let across = divider.axis == Axis::Vertical;
            let grip = if across {
                Rect::new(parent.x, at - 3.0, parent.w, 6.0)
            } else {
                Rect::new(at - 3.0, parent.y, 6.0, parent.h)
            };
            let dragged = self.drag == Some(Drag::FreeSash(index));
            self.controls.sash(canvas, grip, at + 0.5, across, dragged);
            self.hits.push(grip, Hit::FreeSash(index, across));
        }
    }

    pub(super) fn drag_free_sash(&mut self, index: usize, x: f32, y: f32) -> bool {
        let visible = self.free_visibility();
        let Some(divider) = self.free.dividers.get(index) else { return false };
        let to = if divider.axis == Axis::Vertical { y } else { x };
        // Dragging an edge sizes a maximized panel by hand again.
        let restored = std::mem::take(&mut self.terminals.maximized);
        self.free.tree.as_mut().is_some_and(|tree| tree.resize(divider, to, visible)) || restored
    }
}
