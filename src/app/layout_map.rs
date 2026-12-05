//! The miniature itself is the drop surface. Hit tests and fills share rectangles.
use crate::app::context::AppContext;
use crate::app::state::AppState;
#[cfg(test)]
use crate::app::terminal_binding::TerminalTabs;
use crate::domain::application_layout::{ApplicationLayout, Content, Placement, Visibility};
use crate::domain::pane_layout::{Axis, Direction};
use crate::ui::terminal::layout_binding::{
    FloatingTab, MapCommand, MapOutcome, MapScene, MapSignal, StripDrag, TerminalDrag, Zone,
};
#[cfg(test)]
use crate::ui::theme;
use lgui::core::{CursorIcon, Observable, ObservableListener, Point, Signal};
#[cfg(test)]
use lgui::core::{LogicalKey, NamedKey};
#[cfg(test)]
use lgui::prelude::VisualStyle;
use lgui::prelude::{Element, UiRect};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Share of the content area the miniature may occupy on each axis.
const MAP_FRACTION: f32 = 0.56;
/// Window-edge drop bands sit just outside the miniature's silhouette.
const OUTER_BAND: f32 = 18.0;
/// Half-width of the gutter reserved for each internal divider.
const DIVIDER_HALF: f32 = 5.0;
/// Depth of a cell's side drop bands before its centre takes over.
const EDGE_BAND: f32 = 22.0;
/// Cell corner radius; also used by the centre-drop highlight.
const CELL_RADIUS: f32 = 6.0;

/// The miniature's drag state, kept outside `AppState`. Changing it re-renders
/// only its subscribers (the overlay and the tab cursors), never the app.
#[derive(Clone, Default)]
pub struct MapStore(Arc<MapInner>);
#[derive(Default)]
struct MapInner {
    drag: Mutex<Option<TerminalDrag>>,
    revision: AtomicU64,
    listeners: Mutex<Vec<(u64, ObservableListener)>>,
    next_listener: AtomicU64,
    pointer_x: Option<Signal<f32>>,
}

impl MapStore {
    pub fn with_pointer_x(pointer_x: Signal<f32>) -> Self {
        Self(Arc::new(MapInner {
            pointer_x: Some(pointer_x),
            ..MapInner::default()
        }))
    }

    pub fn with<R>(&self, f: impl FnOnce(Option<&TerminalDrag>) -> R) -> R {
        f(self.0.drag.lock().expect("map store poisoned").as_ref())
    }
    /// Mutate the drag; subscribers are notified only when `f` reports a
    /// visible change. Plain pointer bookkeeping returns false.
    pub fn update(&self, f: impl FnOnce(&mut Option<TerminalDrag>) -> bool) -> bool {
        let changed = f(&mut self.0.drag.lock().expect("map store poisoned"));
        if changed {
            self.0.revision.fetch_add(1, Ordering::AcqRel);
            let listeners = self
                .0
                .listeners
                .lock()
                .expect("map listeners poisoned")
                .iter()
                .map(|(_, l)| l.clone())
                .collect::<Vec<_>>();
            for listener in listeners {
                listener();
            }
        }
        changed
    }
    pub fn snapshot(&self) -> Option<TerminalDrag> {
        self.with(|d| d.cloned())
    }
    pub fn is_dragging(&self) -> bool {
        self.with(|d| d.is_some())
    }
    pub fn is_active(&self) -> bool {
        self.with(|d| d.is_some_and(|d| d.active))
    }
    pub fn cancel(&self) -> bool {
        self.update(|d| d.take().is_some())
    }
    pub fn observable(&self) -> Observable<MapSignal> {
        let read = self.clone();
        let subscribe = self.clone();
        Observable::new(
            Arc::as_ptr(&self.0) as u64,
            move || MapSignal {
                revision: read.0.revision.load(Ordering::Acquire),
                cursor: drag_cursor(&read),
                floating: read.with(|drag| {
                    let drag = drag.filter(|drag| drag.floating)?;
                    Some(FloatingTab {
                        strip: drag.strip.as_ref()?.rect,
                        session: drag.session,
                        index: drag.reorder?,
                        grab_x: drag.grab_x,
                    })
                }),
            },
            move |listener| {
                let inner = subscribe.0.clone();
                let id = inner.next_listener.fetch_add(1, Ordering::Relaxed);
                inner
                    .listeners
                    .lock()
                    .expect("map listeners poisoned")
                    .push((id, listener));
                Box::new(move || {
                    inner
                        .listeners
                        .lock()
                        .expect("map listeners poisoned")
                        .retain(|(i, _)| *i != id);
                })
            },
        )
    }
}
/// Borrow the app state without invalidating it.
fn with_app<R>(state: &AppContext, f: impl FnOnce(&mut AppState) -> R) -> R {
    let mut out = None;
    state.model().try_update(|app| {
        out = Some(f(app));
        false
    });
    out.expect("state update ran")
}
pub fn visibility(app: &AppState) -> Visibility {
    Visibility {
        git: app.source_control.visible,
        files: app.drawer.visible,
        terminal: app.terminal_chrome.show_terminal,
    }
}
pub fn begin(
    app: &mut AppState,
    map: &MapStore,
    session: u64,
    point: Point,
    strip: Option<StripDrag>,
) {
    let source = strip.as_ref().and_then(|strip| {
        let index = strip.tabs.iter().position(|(id, _, _)| *id == session)?;
        let (_, left, right) = strip.tabs[index];
        Some((index, (point.x - left).clamp(0.0, right - left)))
    });
    let (source_index, grab_x) = source.unwrap_or_default();
    map.update(|d| {
        *d = Some(TerminalDrag {
            session,
            strip: strip.filter(|_| source.is_some()),
            reorder: None,
            floating: false,
            grab_x,
            source_index,
            origin: point,
            point,
            active: false,
            scene: None,
            hover: None,
            release: None,
        });
        true
    });
    app.terminal.ui.terminal_tab_context_menu = None;
    app.terminal.ui.terminal_shell_menu = false;
}
fn contains(rect: UiRect, point: Point) -> bool {
    point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
}
/// Maps real layout coordinates into the centred miniature.
struct Projection {
    viewport: UiRect,
    left: f32,
    top: f32,
    scale: f32,
}
impl Projection {
    fn rect(&self, r: UiRect) -> UiRect {
        let (v, s) = (self.viewport, self.scale);
        UiRect::new(
            self.left + (r.left - v.left) * s,
            self.top + (r.top - v.top) * s,
            self.left + (r.right - v.left) * s,
            self.top + (r.bottom - v.top) * s,
        )
    }
}
fn zone(rect: UiRect, placement: Placement, center: bool) -> Zone {
    Zone {
        rect,
        placement,
        center,
        plan: None,
    }
}
fn divider_zones(
    dividers: &[crate::domain::application_layout::Divider],
    project: &Projection,
) -> (Vec<Zone>, Vec<(Axis, UiRect)>) {
    let (viewport, left, top, scale) = (project.viewport, project.left, project.top, project.scale);
    let (mut zones, mut rects) = (vec![], vec![]);
    for divider in dividers {
        let scope = project.rect(divider.parent.into());
        let r = match divider.axis {
            Axis::Horizontal => {
                let x = left + (divider.position - viewport.left) * scale;
                UiRect::new(x - DIVIDER_HALF, scope.top, x + DIVIDER_HALF, scope.bottom)
            }
            Axis::Vertical => {
                let y = top + (divider.position - viewport.top) * scale;
                UiRect::new(scope.left, y - DIVIDER_HALF, scope.right, y + DIVIDER_HALF)
            }
        };
        rects.push((divider.axis, r));
        let between = Placement::Between {
            split: divider.split,
            before: divider.before,
            after: divider.after,
        };
        zones.push(zone(r, between, false));
    }
    (zones, rects)
}
fn outer_zones(s: UiRect) -> [Zone; 4] {
    let band = |dir, r| zone(r, Placement::Outer(dir), false);
    [
        band(
            Direction::Left,
            UiRect::new(s.left - OUTER_BAND, s.top, s.left, s.bottom),
        ),
        band(
            Direction::Right,
            UiRect::new(s.right, s.top, s.right + OUTER_BAND, s.bottom),
        ),
        band(
            Direction::Up,
            UiRect::new(s.left, s.top - OUTER_BAND, s.right, s.top),
        ),
        band(
            Direction::Down,
            UiRect::new(s.left, s.bottom, s.right, s.bottom + OUTER_BAND),
        ),
    ]
}
/// The cell cannot claim its neighbour's divider band.
fn clear_dividers(mut r: UiRect, bands: &[(Axis, UiRect)]) -> UiRect {
    for (axis, band) in bands {
        match axis {
            Axis::Horizontal if r.top < band.bottom && r.bottom > band.top => {
                if (r.left - (band.left + band.right) / 2.0).abs() < 0.1 {
                    r.left = band.right;
                }
                if (r.right - (band.left + band.right) / 2.0).abs() < 0.1 {
                    r.right = band.left;
                }
            }
            Axis::Vertical if r.left < band.right && r.right > band.left => {
                if (r.top - (band.top + band.bottom) / 2.0).abs() < 0.1 {
                    r.top = band.bottom;
                }
                if (r.bottom - (band.top + band.bottom) / 2.0).abs() < 0.1 {
                    r.bottom = band.top;
                }
            }
            _ => {}
        }
    }
    r
}
fn cell_zones(r: UiRect, side: impl Fn(Direction) -> Placement, centre: Placement) -> Vec<Zone> {
    let ew = EDGE_BAND.min(r.width() * 0.26);
    let eh = EDGE_BAND.min(r.height() * 0.26);
    vec![
        zone(
            UiRect::new(r.left, r.top, r.left + ew, r.bottom),
            side(Direction::Left),
            false,
        ),
        zone(
            UiRect::new(r.right - ew, r.top, r.right, r.bottom),
            side(Direction::Right),
            false,
        ),
        zone(
            UiRect::new(r.left + ew, r.top, r.right - ew, r.top + eh),
            side(Direction::Up),
            false,
        ),
        zone(
            UiRect::new(r.left + ew, r.bottom - eh, r.right - ew, r.bottom),
            side(Direction::Down),
            false,
        ),
        zone(
            UiRect::new(r.left + ew, r.top + eh, r.right - ew, r.bottom - eh),
            centre,
            true,
        ),
    ]
}
impl MapScene {
    pub fn hit(&self, point: Point) -> Option<usize> {
        self.zones.iter().position(|z| contains(z.rect, point))
    }
    fn build(
        layout: &ApplicationLayout,
        session: u64,
        viewport: UiRect,
        visible: Visibility,
        sessions: Vec<u64>,
    ) -> Self {
        let snapshot = layout.snapshot(viewport.into(), visible);
        let width = viewport.width() * MAP_FRACTION;
        let height = viewport.height() * MAP_FRACTION;
        let scale = ((width - 2.0 * OUTER_BAND).max(1.0) / viewport.width().max(1.0))
            .min((height - 2.0 * OUTER_BAND).max(1.0) / viewport.height().max(1.0));
        let left = (viewport.left + viewport.right - viewport.width() * scale) / 2.0;
        let top = (viewport.top + viewport.bottom - viewport.height() * scale) / 2.0;
        let project = Projection {
            viewport,
            left,
            top,
            scale,
        };
        let silhouette = project.rect(viewport);
        // Internal boundaries reserve a gutter, ordered by smaller scope.
        let mut dividers = snapshot.dividers.clone();
        dividers.sort_by(|a, b| {
            (a.parent.width() * a.parent.height())
                .total_cmp(&(b.parent.width() * b.parent.height()))
        });
        let (mut zones, divider_rects) = divider_zones(&dividers, &project);
        zones.extend(outer_zones(silhouette));
        let mut cells = vec![];
        for (id, content, real) in snapshot.regions {
            let r = clear_dividers(project.rect(real.into()), &divider_rects);
            let centre = if matches!(content, Content::Terminal { .. }) {
                Placement::Tabs(id)
            } else {
                Placement::Side(id, Direction::Right)
            };
            zones.extend(cell_zones(r, |dir| Placement::Side(id, dir), centre));
            cells.push((id, content, r));
        }
        for zone in &mut zones {
            zone.plan = layout.plan(
                session,
                &zone.placement,
                viewport.into(),
                visible,
                sessions.clone(),
            );
        }
        Self {
            version: layout.version,
            viewport,
            visibility: visible,
            sessions,
            cells,
            zones,
        }
    }
}
pub fn refresh(app: &AppState, map: &MapStore, viewport: UiRect, sessions: Vec<u64>) -> bool {
    let visible = visibility(app);
    let Some(layout) = &app.layout.application_layout else {
        return false;
    };
    map.update(|slot| {
        let Some(drag) = slot else {
            return false;
        };
        if !layout.terminal_visible(drag.session, visible) {
            *slot = None;
            return true;
        }
        let stale = drag.scene.as_ref().is_none_or(|s| {
            s.version != layout.version
                || s.viewport != viewport
                || s.visibility != visible
                || s.sessions != sessions
        });
        if stale {
            drag.scene = Some(MapScene::build(
                layout,
                drag.session,
                viewport,
                visible,
                sessions,
            ));
        }
        let hover = drag.scene.as_ref().and_then(|s| s.hit(drag.point));
        let changed = drag.hover != hover;
        drag.hover = hover;
        stale || changed
    })
}
fn update_pointer(
    app: &AppState,
    map: &MapStore,
    point: Point,
    viewport: UiRect,
    sessions: impl FnOnce() -> Vec<u64>,
) -> bool {
    // Only a visible change notifies the overlay; plain movement inside the
    // same zone is recorded silently.
    let activated = map.update(|slot| {
        let Some(drag) = slot.as_mut().filter(|d| d.release.is_none()) else {
            return false;
        };
        drag.point = point;
        let moved = (point.x - drag.origin.x).hypot(point.y - drag.origin.y)
            >= crate::ui::tabs::DRAG_THRESHOLD;
        // Once the map is open, return to the reorder preview when the
        // pointer enters the tab strip itself. Before that, retain the
        // drop tolerance around the strip.
        if let Some(strip) = drag
            .strip
            .as_ref()
            .filter(|s| s.viewport.contains(point) || (!drag.active && s.holds(point)))
        {
            if drag.reorder.is_none() && !moved {
                return false;
            }
            let floating = strip.viewport.contains(point);
            let current = drag.reorder.unwrap_or(drag.source_index);
            let slot_at = |x| strip.target(drag.source_index, x);
            let target = if floating {
                let (_, left, right) = strip.tabs[drag.source_index];
                let center = point.x - drag.grab_x + (right - left) / 2.0;
                if let Some(pointer_x) = &map.0.pointer_x {
                    pointer_x.set(point.x);
                }
                crate::ui::components::tab_motion::reorder_slot(current, center, |x| {
                    Some(slot_at(x))
                })
                .unwrap_or(current)
            } else {
                slot_at(point.x)
            };
            let changed = drag.active || drag.reorder != Some(target) || drag.floating != floating;
            drag.active = false;
            drag.reorder = Some(target);
            drag.floating = floating;
            return changed;
        }
        if moved && !drag.active {
            drag.reorder = None;
            drag.floating = false;
            drag.active = true;
            return true;
        }
        false
    });
    let (pending, reordering) = map.with(|d| {
        (
            d.is_some_and(|d| d.release.is_none()),
            d.is_some_and(|d| d.reorder.is_some()),
        )
    });
    pending && ((!reordering && refresh(app, map, viewport, sessions())) | activated)
}
/// Return whether a drag was consumed and which session should receive focus.
pub fn finish(
    app: &mut AppState,
    map: &MapStore,
    point: Point,
    viewport: UiRect,
    sessions: &[u64],
) -> (bool, Option<u64>) {
    let mut taken = None;
    map.update(|slot| {
        taken = slot.take();
        taken.is_some()
    });
    let Some(drag) = taken else {
        return (false, None);
    };
    if !drag.active {
        if let Some(index) = drag.reorder {
            if let Some(layout) = &mut app.layout.application_layout {
                layout.reorder_terminal(drag.session, index);
            }
            return (true, Some(drag.session));
        }
        return (false, Some(drag.session));
    }
    let visible = visibility(app);
    let plan = drag
        .scene
        .as_ref()
        .filter(|s| s.hit(point).is_some())
        .and_then(|s| drag.hover.and_then(|i| s.zones[i].plan.clone()));
    if let Some(plan) = plan
        && let Some(layout) = &mut app.layout.application_layout
        && layout.commit(plan, viewport.into(), visible, sessions)
    {
        return (true, Some(drag.session));
    }
    (true, None)
}
pub fn drag_cursor(map: &MapStore) -> CursorIcon {
    map.with(|d| match d.filter(|d| d.active || d.reorder.is_some()) {
        Some(d) if d.floating => CursorIcon::Pointer,
        Some(d) if d.reorder.is_some() => CursorIcon::Move,
        Some(d)
            if d.scene
                .as_ref()
                .and_then(|s| d.hover.map(|i| &s.zones[i]))
                .is_some_and(|z| z.plan.is_some()) =>
        {
            CursorIcon::Move
        }
        Some(_) => CursorIcon::NotAllowed,
        None => CursorIcon::Pointer,
    })
}

pub(crate) fn binding(
    state: &AppContext,
    map: &MapStore,
    tabs: &crate::app::terminal_binding::TerminalStore,
) -> crate::ui::terminal::layout_binding::MapBinding {
    use crate::ui::terminal::layout_binding::MapBinding;
    let inspect = map.clone();
    let observed = map.clone();
    let ports = Ports {
        operated: map.clone(),
        target: state.clone(),
        sessions: tabs.clone(),
    };
    let sash = state.clone();
    MapBinding::new(
        move |read| inspect.with(read),
        move || observed.observable(),
        map.0.pointer_x.clone(),
        move |command| ports.run(command),
        move |divider| {
            sash.get()
                .layout
                .application_sash_drag
                .as_ref()
                .is_some_and(|d| {
                    d.split == divider.split
                        && d.before == divider.before
                        && d.after == divider.after
                })
        },
    )
}
fn drag_divider(app: &mut AppState, point: Point) -> bool {
    let Some(drag) = &app.layout.application_sash_drag else {
        return false;
    };
    let visible = visibility(app);
    let Some(layout) = &mut app.layout.application_layout else {
        return false;
    };
    layout.resize(
        drag,
        match drag.axis {
            Axis::Horizontal => point.x,
            Axis::Vertical => point.y,
        },
        visible,
    )
}
struct Ports {
    operated: MapStore,
    target: AppContext,
    sessions: crate::app::terminal_binding::TerminalStore,
}
impl Ports {
    fn ids(&self) -> Vec<u64> {
        self.sessions
            .get()
            .tabs()
            .iter()
            .map(|tab| tab.id)
            .collect()
    }
    /// `Err` is a finished outcome; `Ok` still needs the shared focus step.
    fn release(&self, point: Point, viewport: UiRect) -> Result<(bool, Option<u64>), MapOutcome> {
        let Self {
            operated,
            target,
            sessions,
        } = self;
        let ids = || self.ids();
        if operated.is_active() {
            operated.update(|drag| {
                if let Some(drag) = drag {
                    drag.release = Some(point);
                }
                true
            });
            Ok((true, None))
        } else if operated.with(|d| d.is_some_and(|d| d.reorder.is_some())) {
            // A reorder changes the layout, so it must invalidate the app.
            let mut result = (true, None);
            target.update(|app| {
                result = finish(app, operated, point, viewport, &ids());
            });
            if let Some(id) = result.1 {
                sessions.update(|tabs| tabs.select(id));
            }
            Err(MapOutcome {
                consumed: result.0,
                focus: result.1.is_some(),
            })
        } else {
            Ok(with_app(target, |app| {
                finish(app, operated, point, viewport, &ids())
            }))
        }
    }
    fn run(&self, command: MapCommand) -> MapOutcome {
        let Self {
            operated,
            target,
            sessions,
        } = self;
        {
            let ids = || self.ids();
            let result = match command {
                MapCommand::Cancel => {
                    return MapOutcome {
                        consumed: operated.cancel(),
                        focus: false,
                    };
                }
                MapCommand::Begin {
                    session,
                    point,
                    strip,
                } => {
                    if ids().contains(&session) {
                        target.update(|app| {
                            if app.layout.application_layout.is_some() {
                                begin(app, operated, session, point, strip);
                            }
                        });
                    }
                    return MapOutcome::default();
                }
                MapCommand::Pointer { point, viewport } => {
                    with_app(target, |app| {
                        update_pointer(app, operated, point, viewport, ids);
                    });
                    return MapOutcome {
                        consumed: operated.is_active(),
                        focus: false,
                    };
                }
                MapCommand::Release { point, viewport } => match self.release(point, viewport) {
                    Ok(result) => result,
                    Err(outcome) => return outcome,
                },
                MapCommand::Finish {
                    point,
                    viewport,
                    hovered,
                } => {
                    if !hovered {
                        return MapOutcome {
                            consumed: operated.cancel(),
                            focus: false,
                        };
                    }
                    let mut result = (true, None);
                    target.try_update(|app| {
                        result = finish(app, operated, point, viewport, &ids());
                        result.1.is_some()
                    });
                    result
                }
                MapCommand::DividerStart(divider) => {
                    target.update(|app| app.layout.application_sash_drag = Some(divider));
                    return MapOutcome::default();
                }
                MapCommand::DividerDrag(point) => {
                    target.try_update(|app| drag_divider(app, point));
                    return MapOutcome::default();
                }
                MapCommand::DividerEnd => {
                    target.update(|app| app.layout.application_sash_drag = None);
                    return MapOutcome::default();
                }
            };
            if let Some(id) = result.1 {
                sessions.update(|tabs| {
                    if result.0 {
                        tabs.detach_group(id);
                    }
                    tabs.select(id);
                });
            }
            MapOutcome {
                consumed: result.0,
                focus: result.1.is_some(),
            }
        }
    }
}
pub(crate) fn attach(
    root: Element,
    state: AppContext,
    map: MapStore,
    tabs: crate::app::terminal_binding::TerminalStore,
    viewport: UiRect,
    focus: lgui::core::UiFocusHandle,
) -> Element {
    crate::ui::terminal::layout::attach(root, binding(&state, &map, &tabs), viewport, focus)
}
pub(crate) fn render(
    viewport: UiRect,
    state: AppContext,
    map: MapStore,
    tabs: crate::app::terminal_binding::TerminalStore,
    focus: lgui::core::UiFocusHandle,
) -> Element {
    crate::ui::terminal::layout::render(viewport, binding(&state, &map, &tabs), focus)
}
pub(crate) fn render_divider(
    divider: crate::domain::application_layout::Divider,
    state: AppContext,
) -> Element {
    // Dividers use only sash commands; the session port stays empty.
    let reader = state.clone();
    let writer = state.clone();
    let map = crate::ui::terminal::layout_binding::MapBinding::new(
        |read| read(None),
        || MapStore::default().observable(),
        None,
        move |command| {
            use crate::ui::terminal::layout_binding::MapCommand;
            match command {
                MapCommand::DividerStart(divider) => {
                    writer.update(|app| app.layout.application_sash_drag = Some(divider))
                }
                MapCommand::DividerDrag(point) => {
                    writer.try_update(|app| {
                        let Some(drag) = &app.layout.application_sash_drag else {
                            return false;
                        };
                        let visible = visibility(app);
                        let Some(layout) = &mut app.layout.application_layout else {
                            return false;
                        };
                        layout.resize(
                            drag,
                            match drag.axis {
                                Axis::Horizontal => point.x,
                                Axis::Vertical => point.y,
                            },
                            visible,
                        )
                    });
                }
                MapCommand::DividerEnd => {
                    writer.update(|app| app.layout.application_sash_drag = None)
                }
                _ => {}
            }
            crate::ui::terminal::layout_binding::MapOutcome::default()
        },
        move |divider| {
            reader
                .get()
                .layout
                .application_sash_drag
                .as_ref()
                .is_some_and(|d| {
                    d.split == divider.split
                        && d.before == divider.before
                        && d.after == divider.after
                })
        },
    );
    crate::ui::terminal::layout::render_divider(divider, map)
}

#[cfg(test)]
mod tests;
