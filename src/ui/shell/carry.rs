//! What is carried over the panes: a tab, a file of the tree or a change of the
//! list. It is put among the tabs of a pane, into a pane, or beside one.

use super::super::icons;
use super::super::theme::c;
use super::*;
use crate::domain::pane_layout::Direction;
use loog_ui::surfaces::{Floating, StripOptions};

/// How far the pointer goes before a press is a drag.
const THRESHOLD: f32 = 5.0;
/// How near an end of a strip it is scrolled under a drag, and by how much.
const EDGE: f32 = 28.0;
const STEP: f32 = 18.0;
/// How far out of its own strip a tab is still only reordered.
const SLACK: f32 = 16.0;

/// Where what is carried would be put down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Put {
    /// Elsewhere in the strip the tab is from, to stand at this place.
    Reorder(usize),
    /// Among the tabs of a pane, before this one.
    Insert(PaneId, usize),
    /// Into a pane, or beside it.
    Pane(PaneId, Option<Direction>),
}

/// Something pressed that may be dragged.
pub(crate) struct Carry {
    origin: (f32, f32),
    pub(super) active: bool,
    /// Where of a tab it was taken, as a share of its width.
    grab: f32,
    pub(super) put: Option<Put>,
    pub(super) clicks: u8,
    /// The file of the tree that is carried.
    pub(super) path: Option<PathBuf>,
}

/// A strip as it was last drawn.
pub(crate) struct Strip {
    pub(super) rect: Rect,
    pub(super) widths: Vec<f32>,
    pub(super) offset: f32,
    /// What was chosen then, which a new choice is brought into sight for.
    pub(super) chosen: Option<ViewId>,
}

impl Strip {
    fn length(&self) -> f32 {
        self.widths.iter().sum()
    }

    fn scroll_by(&mut self, by: f32) -> bool {
        let most = (self.length() - self.rect.w).max(0.0);
        let next = (self.offset + by).clamp(0.0, most);
        std::mem::replace(&mut self.offset, next) != next
    }

    fn left_of(&self, index: usize) -> f32 {
        self.widths.iter().take(index).sum()
    }

    /// The place before which something dropped at `x` goes.
    fn before(&self, x: f32) -> usize {
        let along = x - self.rect.x + self.offset;
        let mut left = 0.0;
        for (index, width) in self.widths.iter().enumerate() {
            if along < left + width * 0.5 {
                return index;
            }
            left += width;
        }
        self.widths.len()
    }

    /// The place the tab at `from`, its left edge now at `left`, would take.
    fn slot(&self, from: usize, left: f32) -> usize {
        let Some(width) = self.widths.get(from) else { return from };
        let centre = left + width * 0.5 - self.rect.x + self.offset;
        let mut edge = 0.0;
        let mut passed = 0;
        for (index, width) in self.widths.iter().enumerate() {
            if index != from && edge + width * 0.5 < centre {
                passed += 1;
            }
            edge += width;
        }
        passed
    }
}

/// Which side of a pane a drop splits, or none to go into it. Near an edge,
/// the outer thirds of the width split left or right and the middle third up or
/// down.
fn zone(body: Rect, x: f32, y: f32) -> Option<Direction> {
    const SHARE: f32 = 0.2;
    let (across, down) = ((x - body.x) / body.w.max(1.0), (y - body.y) / body.h.max(1.0));
    let inner = SHARE..=1.0 - SHARE;
    if inner.contains(&across) && inner.contains(&down) {
        return None;
    }
    Some(match () {
        _ if across < 1.0 / 3.0 => Direction::Left,
        _ if across > 2.0 / 3.0 => Direction::Right,
        _ if down < 0.5 => Direction::Up,
        _ => Direction::Down,
    })
}

fn half(body: Rect, side: Option<Direction>) -> Rect {
    let (w, h) = (body.w * 0.5, body.h * 0.5);
    match side {
        None => body,
        Some(Direction::Left) => Rect::new(body.x, body.y, w, body.h),
        Some(Direction::Right) => Rect::new(body.x + w, body.y, w, body.h),
        Some(Direction::Up) => Rect::new(body.x, body.y, body.w, h),
        Some(Direction::Down) => Rect::new(body.x, body.y + h, body.w, h),
    }
}

impl Shell {
    /// Holds what was just pressed, to carry it if the pointer goes far enough.
    pub(super) fn pick_up(&mut self, drag: Drag, x: f32, y: f32, clicks: u8, path: Option<PathBuf>) {
        let grab = match drag {
            Drag::Tab(pane, view) => self.strips.get(&pane).and_then(|strip| {
                let index = self.tab_index(pane, view)?;
                let left = strip.rect.x - strip.offset + strip.left_of(index);
                Some(((x - left) / strip.widths.get(index)?.max(1.0)).clamp(0.0, 1.0))
            }),
            _ => None,
        };
        self.drag = Some(drag);
        self.carry = Some(Carry { origin: (x, y), active: false, grab: grab.unwrap_or(0.5), put: None, clicks, path });
    }

    fn tab_index(&self, pane: PaneId, view: ViewId) -> Option<usize> {
        self.workspace.pane(pane)?.items().iter().position(|&one| one == view)
    }

    fn pane_at(&self, x: f32, y: f32) -> Option<(PaneId, Rect)> {
        // A terminal over the panes is not dropped through.
        if self.terminals.covering > 0.0 {
            return None;
        }
        let panes: Vec<PaneId> = self.workspace.core.layout().leaves().to_vec();
        panes.into_iter().find_map(|pane| {
            let area = self.pane_area_of(pane)?;
            area.contains(x, y).then_some((pane, area))
        })
    }

    fn strip_at(&self, x: f32, y: f32) -> Option<PaneId> {
        let panes: Vec<PaneId> = self.workspace.core.layout().leaves().to_vec();
        panes.into_iter().find(|pane| {
            let area = self.pane_area_of(*pane);
            area.is_some_and(|area| Rect::new(area.x, area.y - TABS_H, area.w, TABS_H).contains(x, y))
        })
    }

    fn put_at(&self, x: f32, y: f32) -> Option<Put> {
        let grab = self.carry.as_ref().map_or(0.5, |carry| carry.grab);
        let strip = self.strip_at(x, y);
        if let Some(Drag::Tab(from, view)) = self.drag {
            let own = self.strips.get(&from).filter(|own| {
                strip == Some(from)
                    || strip.is_none()
                        && x >= own.rect.x
                        && x <= own.rect.x + own.rect.w
                        && y >= own.rect.y - SLACK
                        && y <= own.rect.y + own.rect.h + SLACK
            });
            if let Some(own) = own {
                let index = self.tab_index(from, view)?;
                let left = x - grab * own.widths.get(index)?;
                return Some(Put::Reorder(own.slot(index, left)));
            }
        }
        if let Some(pane) = strip {
            let empty = self.workspace.pane(pane).is_none_or(|state| state.items().is_empty());
            let before = self.strips.get(&pane).filter(|_| !empty).map_or(0, |strip| strip.before(x));
            return Some(Put::Insert(pane, before));
        }
        self.pane_at(x, y).map(|(pane, area)| Put::Pane(pane, zone(area, x, y)))
    }

    /// The pointer moved with something held.
    pub(super) fn carried(&mut self, x: f32, y: f32) -> bool {
        let Some(carry) = &mut self.carry else { return false };
        if !carry.active {
            if (x - carry.origin.0).hypot(y - carry.origin.1) < THRESHOLD {
                return false;
            }
            carry.active = true;
        }
        // A strip is scrolled while something is held near its ends.
        if let Some(strip) = self.strip_at(x, y).and_then(|pane| self.strips.get_mut(&pane)) {
            if x <= strip.rect.x + EDGE {
                strip.scroll_by(-STEP);
            } else if x >= strip.rect.x + strip.rect.w - EDGE {
                strip.scroll_by(STEP);
            }
        }
        let put = self.put_at(x, y);
        if let Some(carry) = &mut self.carry {
            carry.put = put;
        }
        true
    }

    pub(super) fn scroll_tabs(&mut self, pane: PaneId, by: f32) -> bool {
        self.strips.get_mut(&pane).is_some_and(|strip| strip.scroll_by(by))
    }

    /// What the strip of `pane` is told of its scrolling and what is over it.
    pub(super) fn strip_options<'a>(
        &self,
        pane: PaneId,
        rect: Rect,
        items: &[ViewId],
        offset: &'a mut f32,
        chosen: Option<ViewId>,
    ) -> StripOptions<'a> {
        let last = self.strips.get(&pane);
        let reveal = last.is_none_or(|strip| strip.chosen != chosen || strip.rect.w != rect.w);
        let carry = self.carry.as_ref().filter(|carry| carry.active);
        let floating = carry.and_then(|carry| {
            let (Some(Drag::Tab(from, view)), Some(Put::Reorder(to))) = (self.drag, carry.put) else { return None };
            let index = items.iter().position(|&one| one == view).filter(|_| from == pane)?;
            let width = *last?.widths.get(index)?;
            let left = (self.pointer.0 - carry.grab * width).clamp(rect.x, rect.x + (rect.w - width).max(0.0));
            Some(Floating { index, left, to })
        });
        let marker = carry.and_then(|carry| match carry.put {
            Some(Put::Insert(to, before)) if to == pane => Some(before),
            _ => None,
        });
        StripOptions { scroll: Some((offset, reveal)), floating, marker }
    }

    /// The part of a pane a drop would fill, and the name that goes with the
    /// pointer.
    pub(super) fn draw_carry(&mut self, canvas: &mut Canvas<'_>) {
        let Some(carry) = self.carry.as_ref().filter(|carry| carry.active) else { return };
        if let Some(Put::Pane(pane, side)) = carry.put {
            if let Some(area) = self.pane_area_of(pane) {
                canvas.fill(half(area, side), c().accent.with_alpha(40));
            }
        }
        let path = match self.drag {
            Some(Drag::File) => carry.path.clone(),
            Some(Drag::Change(entry)) => self.git.entries.get(entry).map(|entry| entry.request.path.clone()),
            _ => None,
        };
        let Some(path) = path else { return };
        let name = file_name(&path);
        let width = canvas.text_width(12.0, &name) + 40.0;
        let (x, y) = self.pointer;
        let label = Rect::new((x + 12.0).min(self.window.0 - width - 4.0), (y + 8.0).min(self.window.1 - 28.0), width, 24.0);
        loog_ui::kit::framed(canvas, &super::controls::theme(), label, 4.0, c().surface);
        icons::file(canvas, &name, label.x + 16.0, label.y + 12.0, 14.0, c().text_muted);
        canvas.text(label.x + 28.0, super::super::kit::text_top(label, 12.0), 12.0, c().text_soft, &name);
    }

    pub(super) fn drop_carried(&mut self) {
        self.drag = None;
        self.carry = None;
    }

    /// What was held is let go.
    pub(super) fn put_down(&mut self, drag: Drag) {
        let Some(carry) = self.carry.take() else { return };
        if !carry.active {
            // It was only pressed: a tab is chosen already.
            match drag {
                Drag::File => {
                    let Some(path) = carry.path else { return };
                    let mode = if carry.clicks >= 2 { OpenMode::Permanent } else { OpenMode::Preview };
                    self.open_path(path, mode);
                    // A single click leaves the keys with the list.
                    self.focus = if carry.clicks < 2 { Focus::Tree } else { Focus::Text };
                }
                Drag::Change(entry) => self.show_diff(entry),
                _ => {}
            }
            return;
        }
        let Some(put) = carry.put else { return };
        match drag {
            Drag::Tab(from, view) => self.put_tab(from, view, put),
            Drag::File => {
                let Some(path) = carry.path else { return };
                let Some((pane, at)) = self.pane_for(put) else { return };
                self.workspace.core.activate_pane(pane);
                self.open_file(
                    path,
                    OpenMode::Permanent,
                    at.map(|at| Box::new(move |shell: &mut Shell| shell.place_active(pane, at)) as _),
                );
            }
            Drag::Change(entry) => {
                let Some((pane, at)) = self.pane_for(put) else { return };
                self.open_change(entry, Some(pane));
                if let Some(at) = at {
                    self.place_active(pane, at);
                }
            }
            _ => {}
        }
    }

    /// The pane a drop opens something in, split off if need be, and the place
    /// among its tabs.
    fn pane_for(&mut self, put: Put) -> Option<(PaneId, Option<usize>)> {
        match put {
            Put::Insert(pane, at) => Some((pane, Some(at))),
            Put::Pane(pane, None) => Some((pane, None)),
            Put::Pane(pane, Some(side)) => Some((self.workspace.split_empty(pane, side)?, None)),
            Put::Reorder(_) => None,
        }
    }

    fn place_active(&mut self, pane: PaneId, at: usize) {
        if let Some(view) = self.workspace.pane(pane).and_then(|state| state.active()) {
            self.workspace.move_tab(pane, view, at);
        }
    }

    /// With Ctrl held the file stays where it was too.
    fn put_tab(&mut self, from: PaneId, view: ViewId, put: Put) {
        // A test has no keyboard to ask; it says what was held when it pressed.
        let copy = loog_render::platform::win32::modifiers_held().ctrl || cfg!(test) && self.ctrl_held;
        let workspace = &mut self.workspace;
        let mut send = |to: PaneId, index: usize| {
            if copy {
                workspace.copy_item(from, view, to, index);
            } else {
                workspace.move_item(from, view, to, index);
            }
        };
        match put {
            Put::Reorder(at) => {
                self.workspace.move_tab(from, view, at);
            }
            Put::Insert(pane, at) => send(pane, at),
            Put::Pane(pane, None) => {
                if pane != from {
                    send(pane, usize::MAX);
                }
            }
            Put::Pane(pane, Some(side)) => {
                self.workspace.split_with_item(from, view, pane, side, copy);
            }
        }
        self.focus = Focus::Text;
    }
}
