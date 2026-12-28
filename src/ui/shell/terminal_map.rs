//! The miniature of the window that comes up while a terminal's tab is dragged
//! off its strip: it alone takes the drop, and the window is left as it is
//! until the button is let go.

use super::free::PANEL;
use super::*;
use crate::domain::application_layout::{ApplicationLayout, Content, Divider, DropPlan, Placement, Visibility};
use crate::domain::geometry;
use crate::domain::pane_layout::{Axis, Direction};

/// Share of the window the miniature may take on each axis.
const FRACTION: f32 = 0.56;
/// The bands for the window's edges lie just outside the miniature.
const OUTER: f32 = 18.0;
/// Half the room kept for each edge inside it.
const BETWEEN: f32 = 5.0;
/// How deep a cell's side bands go before its middle takes over.
const SIDE: f32 = 22.0;

struct Zone {
    area: Rect,
    placement: Placement,
    middle: bool,
    /// None where the terminal cannot go.
    plan: Option<DropPlan>,
}

pub(crate) struct Map {
    /// Each region in miniature, and whether it holds the dragged terminal.
    cells: Vec<(Content, Rect, bool)>,
    zones: Vec<Zone>,
    hover: Option<usize>,
}

/// From the window's places to the miniature's.
struct Projection {
    body: geometry::Rect,
    left: f32,
    top: f32,
    scale: f32,
}

impl Projection {
    fn x(&self, x: f32) -> f32 {
        self.left + (x - self.body.left) * self.scale
    }

    fn y(&self, y: f32) -> f32 {
        self.top + (y - self.body.top) * self.scale
    }

    fn rect(&self, r: geometry::Rect) -> Rect {
        Rect::new(self.x(r.left), self.y(r.top), r.width() * self.scale, r.height() * self.scale)
    }
}

/// From its left, top, right and bottom.
fn edges(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
}

/// A cell does not claim the room kept for an edge beside it.
fn clear(cell: Rect, bands: &[(Axis, Rect)]) -> Rect {
    let (mut left, mut top, mut right, mut bottom) = (cell.x, cell.y, cell.x + cell.w, cell.y + cell.h);
    for (axis, band) in bands {
        match axis {
            Axis::Horizontal if top < band.y + band.h && bottom > band.y => {
                let middle = band.x + band.w * 0.5;
                if (left - middle).abs() < 0.5 {
                    left = band.x + band.w;
                }
                if (right - middle).abs() < 0.5 {
                    right = band.x;
                }
            }
            Axis::Vertical if left < band.x + band.w && right > band.x => {
                let middle = band.y + band.h * 0.5;
                if (top - middle).abs() < 0.5 {
                    top = band.y + band.h;
                }
                if (bottom - middle).abs() < 0.5 {
                    bottom = band.y;
                }
            }
            _ => {}
        }
    }
    edges(left, top, right, bottom)
}

impl Map {
    fn build(tree: &ApplicationLayout, session: u64, body: geometry::Rect, visible: Visibility, sessions: Vec<u64>) -> Self {
        let snapshot = tree.snapshot(body, visible);
        let scale = ((body.width() * FRACTION - 2.0 * OUTER).max(1.0) / body.width().max(1.0))
            .min((body.height() * FRACTION - 2.0 * OUTER).max(1.0) / body.height().max(1.0));
        let project = Projection {
            body,
            left: (body.left + body.right - body.width() * scale) * 0.5,
            top: (body.top + body.bottom - body.height() * scale) * 0.5,
            scale,
        };
        let whole = project.rect(body);
        // The edges of the smaller scope come first.
        let mut dividers: Vec<Divider> = snapshot.dividers.clone();
        dividers.sort_by(|a, b| (a.parent.width() * a.parent.height()).total_cmp(&(b.parent.width() * b.parent.height())));
        let mut places: Vec<(Rect, Placement, bool)> = Vec::new();
        let mut bands = Vec::new();
        for divider in &dividers {
            let scope = project.rect(divider.parent);
            let band = match divider.axis {
                Axis::Horizontal => Rect::new(project.x(divider.position) - BETWEEN, scope.y, BETWEEN * 2.0, scope.h),
                Axis::Vertical => Rect::new(scope.x, project.y(divider.position) - BETWEEN, scope.w, BETWEEN * 2.0),
            };
            bands.push((divider.axis, band));
            let between = Placement::Between { split: divider.split, before: divider.before, after: divider.after };
            places.push((band, between, false));
        }
        let (left, top, right, bottom) = (whole.x, whole.y, whole.x + whole.w, whole.y + whole.h);
        for (direction, band) in [
            (Direction::Left, edges(left - OUTER, top, left, bottom)),
            (Direction::Right, edges(right, top, right + OUTER, bottom)),
            (Direction::Up, edges(left, top - OUTER, right, top)),
            (Direction::Down, edges(left, bottom, right, bottom + OUTER)),
        ] {
            places.push((band, Placement::Outer(direction), false));
        }
        let mut cells = Vec::new();
        for (id, content, real) in snapshot.regions {
            let cell = clear(project.rect(real), &bands);
            let terminal = matches!(content, Content::Terminal { .. });
            let middle = if terminal { Placement::Tabs(id) } else { Placement::Side(id, Direction::Right) };
            let (w, h) = (SIDE.min(cell.w * 0.26), SIDE.min(cell.h * 0.26));
            let (left, top, right, bottom) = (cell.x, cell.y, cell.x + cell.w, cell.y + cell.h);
            let side = |direction| Placement::Side(id, direction);
            places.push((edges(left, top, left + w, bottom), side(Direction::Left), false));
            places.push((edges(right - w, top, right, bottom), side(Direction::Right), false));
            places.push((edges(left + w, top, right - w, top + h), side(Direction::Up), false));
            places.push((edges(left + w, bottom - h, right - w, bottom), side(Direction::Down), false));
            places.push((edges(left + w, top + h, right - w, bottom - h), middle, true));
            let holds = matches!(&content, Content::Terminal { tabs, .. } if tabs.contains(&session));
            cells.push((content, cell, holds));
        }
        let zones = places
            .into_iter()
            .map(|(area, placement, middle)| {
                let plan = tree.plan(session, &placement, body, visible, sessions.clone());
                Zone { area, placement, middle, plan }
            })
            .collect();
        Map { cells, zones, hover: None }
    }

    /// Follows the pointer, and says whether another zone is under it.
    pub(super) fn point(&mut self, x: f32, y: f32) -> bool {
        let hover = self.zones.iter().position(|zone| zone.area.contains(x, y));
        std::mem::replace(&mut self.hover, hover) != hover
    }

    /// Whether letting go here moves the terminal.
    pub(super) fn takes(&self) -> bool {
        self.hover.is_some_and(|at| self.zones[at].plan.is_some())
    }

    /// The zone that stands for a place, for who is to point at it.
    #[cfg(test)]
    pub(super) fn zone(&self, wanted: impl Fn(&Placement) -> bool) -> Option<Rect> {
        self.zones.iter().find(|zone| zone.plan.is_some() && wanted(&zone.placement)).map(|zone| zone.area)
    }
}

impl Shell {
    /// Brings up the miniature for the terminal `id`.
    pub(super) fn open_terminal_map(&mut self, id: u64) {
        let tree = self.tree_of_window();
        let sessions = std::iter::once(PANEL).chain(self.terminals.ids()).collect();
        let visible = self.free_visibility();
        self.terminal_map = Some(Map::build(&tree, id, self.body(), visible, sessions));
    }

    /// The button is up: moves the terminal to the zone under the pointer.
    pub(super) fn drop_terminal(&mut self, id: u64) {
        let Some(mut map) = self.terminal_map.take() else { return };
        let Some(plan) = map.hover.and_then(|at| map.zones[at].plan.take()) else { return };
        if self.terminals.tab(id).is_none() {
            return;
        }
        // Away from those it stood side by side with.
        self.terminals.model.detach_group(id);
        self.free.tree = Some(plan.layout);
        self.terminals.select(id);
        self.focus = Focus::Terminal;
    }

    pub(super) fn draw_terminal_map(&mut self, canvas: &mut Canvas<'_>) {
        // Only while its tab is held.
        if !matches!(self.drag, Some(Drag::TerminalTab { .. })) {
            self.terminal_map = None;
        }
        let Some(map) = &self.terminal_map else { return };
        let ink = c();
        for (content, cell, holds) in &map.cells {
            let fill = match content {
                Content::Editor => ink.surface,
                Content::Git | Content::Files => ink.sidebar,
                Content::Terminal { .. } => ink.bg,
            };
            let border = if *holds { ink.accent } else { ink.border };
            let inner = Rect::new(cell.x + 1.0, cell.y + 1.0, (cell.w - 2.0).max(0.0), (cell.h - 2.0).max(0.0));
            canvas.outline(inner, 6.0, 1.0, fill, border);
        }
        // The window's edges have no cell to suggest them.
        for zone in &map.zones {
            let Placement::Outer(direction) = zone.placement else { continue };
            let r = zone.area;
            let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
            let rail = match direction {
                Direction::Left | Direction::Right => Rect::new(x - 1.5, r.y + 8.0, 3.0, (r.h - 16.0).max(0.0)),
                Direction::Up | Direction::Down => Rect::new(r.x + 8.0, y - 1.5, (r.w - 16.0).max(0.0), 3.0),
            };
            canvas.round(rail, 1.5, ink.text_faint.fade(0.43));
        }
        if let Some(zone) = map.hover.map(|at| &map.zones[at]) {
            let color = if zone.plan.is_some() { ink.accent } else { ink.warning };
            // A middle outlines its cell; bands are narrow enough to fill.
            if zone.middle {
                canvas.outline(zone.area, 4.0, 2.0, color.fade(0.16), color.fade(0.9));
            } else {
                canvas.round(zone.area, 3.0, color.fade(0.78));
            }
        }
    }
}
