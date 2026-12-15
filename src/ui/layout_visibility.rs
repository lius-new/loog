//! Spatial visibility controls; geometry and commands arrive through a narrow port.
use crate::ui::theme;
mod motion;
use lgui::core::{
    AnimProperty, AnimationBinding, Color, CursorIcon, EventPolicy, IconStyle, LogicalKey,
    NamedKey, Observable, PhysicalRect, Point, PointerButton, SemanticRole, Semantics, ShadowStyle,
    Signal, UiElement, UiEventKind, UiEventPayload, UiId, UiScale,
};
use lgui::prelude::{Element, UiRect, VisualStyle, component, group, text};
use std::sync::Arc;

// Native windows schedule hover redraws through animation bindings. The visuals
// read flags directly, so this schedules a frame without a visible transition.
const HOVER_FRAME: AnimationBinding =
    AnimationBinding::new(AnimProperty::Hover, 0.0, 1.0).duration(1.0, 1.0);

#[derive(Clone)]
pub(crate) struct Region {
    pub id: u64,
    pub rect: UiRect,
    pub shown: bool,
    pub label: String,
}
#[derive(Clone)]
pub(crate) struct Drag {
    pub region: u64,
    pub origin: UiRect,
    pub pressed: Point,
}

#[derive(Clone)]
pub(crate) struct Frame {
    pub open: bool,
    pub source: UiRect,
    pub regions: Vec<Region>,
    pub drag: Option<Drag>,
}
#[derive(Clone, Copy)]
pub(crate) enum Command {
    Open,
    Close,
    Toggle(u64),
    Begin {
        region: u64,
        point: Point,
        area: UiRect,
    },
    Move(Point),
    Release(Point),
    Cancel,
}
#[derive(Clone)]
pub(crate) struct Binding {
    read: Arc<dyn Fn() -> Frame + Send + Sync>,
    run: Arc<dyn Fn(Command) + Send + Sync>,
    changes: Option<Observable<u64>>,
    pointer: Option<Signal<Point>>,
    active: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}
impl Binding {
    pub fn new(
        read: impl Fn() -> Frame + Send + Sync + 'static,
        run: impl Fn(Command) + Send + Sync + 'static,
    ) -> Self {
        Self {
            read: Arc::new(read),
            run: Arc::new(run),
            changes: None,
            pointer: None,
            active: None,
        }
    }
    pub fn with_drag(
        mut self,
        changes: Observable<u64>,
        pointer: Option<Signal<Point>>,
        active: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        self.changes = Some(changes);
        self.pointer = pointer;
        self.active = Some(Arc::new(active));
        self
    }
    fn dragging(&self) -> bool {
        self.active.as_ref().is_some_and(|active| active())
    }
    pub fn frame(&self) -> Frame {
        (self.read)()
    }
    pub fn run(&self, command: Command) {
        (self.run)(command);
    }
}

pub(crate) fn popup_rect(viewport: UiRect, anchor: UiRect) -> UiRect {
    let width = 440.0_f32.min((viewport.width() - 16.0).max(1.0));
    let height = 250.0_f32.min((viewport.bottom - anchor.bottom - 16.0).max(1.0));
    let left = (anchor.right - width)
        .max(viewport.left + 8.0)
        .min((viewport.right - width - 8.0).max(viewport.left));
    let top = anchor.bottom + 6.0;
    UiRect::new(left, top, left + width, top + height)
}

/// Hovering the icon opens the popover; its gap and body retain it.
pub(crate) fn attach(root: Element, viewport: UiRect, anchor: UiRect, binding: Binding) -> Element {
    let rect = popup_rect(viewport, anchor);
    // The transparent gap is part of the hover path into the popover.
    let bridge = UiRect::new(
        rect.left.min(anchor.left),
        anchor.bottom,
        rect.right.max(anchor.right),
        rect.top,
    );
    let hover = binding.clone();
    let keys = binding.clone();
    let moving = binding.clone();
    let released = binding.clone();
    let mut root = root;
    for kind in [UiEventKind::PointerMove, UiEventKind::PointerDrag] {
        let moving = moving.clone();
        root =
            root.on_event_capture(kind, move |cx, payload| {
                if let UiEventPayload::PointerMove { pointer }
                | UiEventPayload::PointerDrag { pointer } = payload
                    && moving.dragging()
                {
                    moving.run(Command::Move(cx.window_point(pointer.point)));
                    cx.stop_propagation();
                }
            });
    }
    root = root.on_event_capture(UiEventKind::PointerUp, move |cx, payload| {
        if let UiEventPayload::PointerUp { pointer } = payload
            && released.dragging()
        {
            let point = cx.window_point(pointer.point);
            released.run(Command::Release(point));
            if !rect.contains(point) {
                released.run(Command::Close);
            }
            cx.prevent_default();
            cx.stop_propagation();
        }
    });
    root.on_event_capture(UiEventKind::PointerMove, move |cx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let frame = hover.frame();
            let open = frame.open;
            if hover.dragging() {
                return;
            }
            // A move over a node inside a local space (the docked Changes panel) reaches
            // every ancestor in that space's coordinates; the popup geometry is in the window's.
            let point = cx.window_point(pointer.point);
            if anchor.contains(point) {
                if !open {
                    hover.run(Command::Open);
                }
            } else if open && !rect.contains(point) && !bridge.contains(point) {
                hover.run(Command::Close);
            }
        }
    })
    .on_event_capture(UiEventKind::KeyDown, move |cx, payload| {
        if let UiEventPayload::Keyboard { event } = payload
            && keys.frame().open
            && event.key == LogicalKey::Named(NamedKey::Escape)
        {
            keys.run(if keys.dragging() {
                Command::Cancel
            } else {
                Command::Close
            });
            cx.prevent_default();
            cx.stop_propagation();
        }
    })
    .on_event_capture(UiEventKind::PointerDown, move |cx, payload| {
        if let UiEventPayload::PointerDown { pointer, .. } = payload
            && binding.frame().open
            && let point = cx.window_point(pointer.point)
            && !rect.contains(point)
            && !anchor.contains(point)
        {
            binding.run(Command::Close);
        }
    })
}

pub(crate) fn render(viewport: UiRect, anchor: UiRect, binding: Binding) -> Element {
    component(viewport, move |cx, viewport| {
        if let Some(changes) = &binding.changes {
            cx.use_observable(changes.clone(), |revision| *revision);
        }
        render_popup(*viewport, anchor, binding)
    })
    .key("layout-visibility-component")
}

fn render_popup(viewport: UiRect, anchor: UiRect, binding: Binding) -> Element {
    let frame = binding.frame();
    if !frame.open {
        return group(UiRect::default()).key("layout-visibility-closed");
    }
    let popup = popup_rect(viewport, anchor);
    let area = UiRect::new(
        popup.left + 9.0,
        popup.top + 9.0,
        popup.right - 9.0,
        popup.bottom - 9.0,
    );
    let project = |r: UiRect| {
        UiRect::new(
            area.left + (r.left - frame.source.left) / frame.source.width().max(1.0) * area.width(),
            area.top + (r.top - frame.source.top) / frame.source.height().max(1.0) * area.height(),
            area.left
                + (r.right - frame.source.left) / frame.source.width().max(1.0) * area.width(),
            area.top
                + (r.bottom - frame.source.top) / frame.source.height().max(1.0) * area.height(),
        )
    };
    let mut view = theme::bordered(
        popup,
        theme::c().surface,
        theme::c().border,
        theme::MENU_RADIUS,
        1.0,
    )
    .shadow(theme::compact_menu_shadow())
    .key("layout-visibility-popup")
    .semantics(Semantics::new(SemanticRole::Dialog).name("Layout view"))
    .event_policy(EventPolicy {
        hover: true,
        press: true,
        focus: false,
    })
    .on_pointer_down(|cx, _| cx.stop_propagation());
    let mut lifted = None;
    for region in frame.regions {
        let bounds = project(region.rect);
        let bounds = UiRect::new(
            bounds.left + 3.0,
            bounds.top + 3.0,
            bounds.right - 3.0,
            bounds.bottom - 3.0,
        );
        let cell = if frame
            .drag
            .as_ref()
            .is_some_and(|drag| drag.region == region.id)
        {
            lifted = Some(region.clone());
            Element::new(move |_| {
                UiElement::panel(
                    UiId::owned(format!("layout-visibility-cell-{}", region.id)),
                    bounds,
                    VisualStyle::filled(theme::c().accent).alpha(24).radius(2.0),
                )
            })
            .event_policy(EventPolicy {
                hover: true,
                press: true,
                focus: true,
            })
            .cursor(CursorIcon::Move)
        } else {
            cell(
                bounds,
                region.clone(),
                area,
                frame.drag.is_some(),
                binding.clone(),
            )
        };
        view = view.child(motion::slide(region.id, bounds, cell));
    }
    if let (Some(region), Some(drag), Some(pointer)) = (lifted, frame.drag, binding.pointer.clone())
    {
        let bounds = project(drag.origin);
        let bounds = UiRect::new(
            bounds.left + 3.0,
            bounds.top + 3.0,
            bounds.right - 3.0,
            bounds.bottom - 3.0,
        );
        let mut label_style = theme::sans(theme::c().text_soft, 10.0);
        label_style.align = lgui::core::TextAlign::Center;
        let face = theme::bordered(bounds, theme::c().surface, theme::c().accent, 3.0, 1.0)
            .shadow(
                ShadowStyle::new(Color::BLACK)
                    .alpha(theme::c().shadow_alpha)
                    .offset(0.0, 4.0)
                    .blur(10.0),
            )
            .event_policy(EventPolicy::NONE)
            .child(text(bounds, region.label, label_style));
        view = view.child(motion::floating(bounds, area, drag.pressed, pointer).child(face));
    }
    view
}

fn cell(rect: UiRect, region: Region, area: UiRect, dragging: bool, binding: Binding) -> Element {
    let cell_id = UiId::owned(format!("layout-visibility-cell-{}", region.id));
    let eye_id = UiId::owned(format!("layout-visibility-eye-{}", region.id));
    let hover_id = cell_id.clone();
    let child_hover_id = eye_id.clone();
    let shown = region.shown;
    let begin = binding.clone();
    let region_id = region.id;
    let mut cell = Element::new(move |cx| {
        let hovered = cx.context.interaction_flags(&hover_id).hovered
            || cx.context.interaction_flags(&child_hover_id).hovered;
        let c = theme::c();
        let border = if hovered && !dragging {
            c.accent
        } else {
            c.border
        };
        let scale = cx.context.scale();
        let pixels = scale.physical_rect(rect);
        if shown {
            let bounds = scale.logical_rect(pixels);
            let width = scale.logical_value(scale.physical_length(1.0));
            let radius = 2.0;
            let mut outline = UiElement::panel(
                UiId::owned(format!("layout-visibility-outline-{region_id}")),
                bounds,
                VisualStyle::filled(border).radius(radius),
            );
            // Inset the fill by whole device pixels so each straight edge has the same width.
            let interior = bounds.inflate(-width, -width);
            if interior.width() > 0.0 && interior.height() > 0.0 {
                outline = outline.child(UiElement::panel(
                    UiId::owned(format!("layout-visibility-fill-{region_id}")),
                    interior,
                    VisualStyle::filled(c.bg).radius((radius - width).max(0.0)),
                ));
            }
            UiElement::panel(cell_id, rect, VisualStyle::default())
                .child(outline)
                .children(cx.children)
        } else {
            let node = UiElement::panel(cell_id, rect, VisualStyle::filled(c.bg));
            dashed_border(node, pixels, region_id, border, scale).children(cx.children)
        }
    })
    .key(format!("layout-visibility-cell-{}", region.id))
    .event_policy(EventPolicy {
        hover: true,
        press: true,
        focus: true,
    })
    .semantics(Semantics::new(SemanticRole::Button).name(format!("Move {}", region.label)))
    .cursor(CursorIcon::Move)
    .on_pointer_down_with_button(move |cx, pointer, button| {
        if button == PointerButton::Left {
            begin.run(Command::Begin {
                region: region_id,
                point: pointer.point,
                area,
            });
            cx.stop_propagation();
        }
    })
    .animation(HOVER_FRAME)
    .on_pointer_move(|_, _| {});

    let center = Point::new(
        (rect.left + rect.right) * 0.5,
        (rect.top + rect.bottom) * 0.5,
    );
    let eye_rect = UiRect::new(
        center.x - 12.0,
        center.y - 12.0,
        center.x + 12.0,
        center.y + 12.0,
    );
    let parent_id = UiId::owned(format!("layout-visibility-cell-{}", region.id));
    let label = format!("{} {}", if shown { "Hide" } else { "Show" }, region.label);
    let id = region.id;
    cell = cell.child(eye_button(
        rect,
        id,
        shown,
        dragging,
        (eye_id, parent_id, eye_rect, center),
        label,
        binding,
    ));
    cell
}

/// The eye that hides or shows a region; it appears under the pointer.
fn eye_button(
    rect: UiRect,
    id: u64,
    shown: bool,
    dragging: bool,
    eye: (UiId, UiId, UiRect, Point),
    label: String,
    binding: Binding,
) -> Element {
    let (eye_id, parent_id, eye_rect, center) = eye;
    Element::new(move |cx| {
        let flags = cx.context.interaction_flags(&eye_id);
        let reveal = !dragging
            && (!shown
                || flags.hovered
                || flags.focused
                || cx.context.interaction_flags(&parent_id).hovered);
        let mut node = UiElement::panel(eye_id, eye_rect, VisualStyle::default());
        if reveal {
            let glyph = UiRect::new(
                center.x - 7.0,
                center.y - 7.0,
                center.x + 7.0,
                center.y + 7.0,
            );
            node = node.child(
                UiElement::icon(
                    UiId::owned(format!("layout-visibility-glyph-{id}")),
                    glyph,
                    if shown {
                        "layout-eye"
                    } else {
                        "layout-eye-off"
                    },
                )
                .icon_style(IconStyle::new(if flags.hovered {
                    theme::c().accent
                } else {
                    theme::c().text_soft
                })),
            );
        }
        node
    })
    .key(format!("layout-visibility-eye-{id}"))
    .animation(HOVER_FRAME)
    // Hovering the eye also changes the enclosing region's border.
    .paint_bounds(rect)
    .semantics(Semantics::new(SemanticRole::Button).name(label))
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(lgui::core::CursorIcon::Pointer)
    .on_pointer_down(|cx, _| cx.stop_propagation())
    .on_click(move || binding.run(Command::Toggle(id)))
}

fn dashed_border(
    node: UiElement,
    rect: PhysicalRect,
    id: u64,
    color: Color,
    scale: UiScale,
) -> UiElement {
    let shortest = rect.width().min(rect.height());
    if shortest <= 0 {
        return node;
    }
    let paint = |(index, bounds)| {
        UiElement::panel(
            UiId::owned(format!("layout-visibility-dash-{id}-{index}")),
            scale.logical_rect(bounds),
            VisualStyle::filled(color),
        )
    };
    if shortest < 3 {
        return node.child(paint((0, rect)));
    }
    let width = scale.physical_length(1.0).min((shortest - 1) / 2);
    let dash = scale.physical_length(3.0).min(shortest - 2 * width);
    let period = scale.physical_length(6.0).max(dash + 1);
    let starts = |start, end| {
        // Fit only whole dashes between the corners and split the leftover pixels across both ends.
        let length = end - start;
        let count = (length - 2 * width + period - dash) / period;
        let occupied = (count - 1) * period + dash;
        let first = start + (length - occupied) / 2;
        (0..count).map(move |index| first + index * period)
    };
    let horizontal = starts(rect.left, rect.right).flat_map(|x| {
        [rect.top, rect.bottom - width].map(|y| PhysicalRect::new(x, y, x + dash, y + width))
    });
    let vertical = starts(rect.top, rect.bottom).flat_map(|y| {
        [rect.left, rect.right - width].map(|x| PhysicalRect::new(x, y, x + width, y + dash))
    });
    node.children(horizontal.chain(vertical).enumerate().map(paint))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::test_support::TestSurface;
    use lgui::application::AppView;
    use lgui::core::{InputEvent, PointerData};
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;

    #[test]
    fn region_borders_have_equal_opaque_edges_at_display_scales() {
        let viewport = UiRect::new(0.0, 0.0, 128.0, 128.0);
        let rect = UiRect::new(18.25, 21.6, 113.75, 89.2);
        let bgra = |color: Color| {
            let [blue, green, red, _] = color.0.to_le_bytes();
            [blue, green, red, 255]
        };
        let border = bgra(theme::c().border);
        let fill = bgra(theme::c().bg);
        for (factor, width) in [(0.8, 1), (1.0, 1), (1.25, 1), (1.5, 2), (2.0, 2)] {
            let scale = UiScale::new(factor);
            let size = scale.physical_value(viewport.width());
            let bounds = scale.physical_rect(rect);
            for shown in [true, false] {
                let view: AppView = Arc::new(move |_| {
                    let region = Region {
                        id: 1,
                        rect,
                        shown,
                        label: "Test region".into(),
                    };
                    let binding =
                        Binding::new(|| unreachable!("a cell does not read the frame"), |_| {});
                    motion::slide(1, rect, cell(rect, region, viewport, false, binding))
                });
                let mut session = UiSession::new();
                session.render_view(&view, viewport, scale);
                let frame = FrameInfo::new(
                    PhysicalRect::new(0, 0, size, size),
                    &[],
                    scale,
                    FrameReason::SceneChange,
                    true,
                );
                let mut surface = TestSurface::new(1024 * 1024);
                surface
                    .draw(&session.tree().scene().project_to_physical(scale), &frame)
                    .unwrap();
                let pixel = |x, y| {
                    let index = ((y * size + x) * 4) as usize;
                    &surface.pixels()[index..index + 4]
                };
                let (along_x, along_y) = if shown {
                    (scale.physical_value(8.0), scale.physical_value(8.0))
                } else {
                    let row = |y| {
                        check_dashes(bounds.width(), width, scale, |x| {
                            pixel(bounds.left + x, y) == border
                        })
                    };
                    let column = |x| {
                        check_dashes(bounds.height(), width, scale, |y| {
                            pixel(x, bounds.top + y) == border
                        })
                    };
                    let top = row(bounds.top);
                    let left = column(bounds.left);
                    assert_eq!(top, row(bounds.bottom - 1));
                    assert_eq!(left, column(bounds.right - 1));
                    (top, left)
                };
                let horizontal = bounds.left + along_x;
                let vertical = bounds.top + along_y;
                for offset in -1..=width {
                    let expected = match offset {
                        -1 => [0; 4],
                        n if n == width => fill,
                        _ => border,
                    };
                    for (edge, x, y) in [
                        ("top", horizontal, bounds.top + offset),
                        ("bottom", horizontal, bounds.bottom - 1 - offset),
                        ("left", bounds.left + offset, vertical),
                        ("right", bounds.right - 1 - offset, vertical),
                    ] {
                        let actual = pixel(x, y);
                        // Skia can round a color channel by one when painting the rounded fill.
                        assert!(
                            actual[3] == expected[3]
                                && actual[..3]
                                    .iter()
                                    .zip(&expected[..3])
                                    .all(|(actual, expected)| actual.abs_diff(*expected) <= 1),
                            "scale={factor}, shown={shown}, edge={edge}, offset={offset}: {actual:?} != {expected:?}"
                        );
                    }
                }
            }
        }
    }

    fn check_dashes(span: i32, width: i32, scale: UiScale, is_dash: impl Fn(i32) -> bool) -> i32 {
        let painted: Vec<_> = (0..span).filter(|&pixel| is_dash(pixel)).collect();
        let first = *painted.first().expect("the edge has no dashes");
        let trailing = span - 1 - painted.last().unwrap();
        assert!(first >= width && trailing >= width);
        assert!(first.abs_diff(trailing) <= 1);

        let mut start = first;
        for run in painted.chunk_by(|a, b| *a + 1 == *b) {
            assert_eq!(run[0], start, "uneven dash spacing at {:?}", scale.factor());
            assert_eq!(
                run.len(),
                scale.physical_length(3.0) as usize,
                "uneven dash length at {:?}",
                scale.factor()
            );
            start += scale.physical_length(6.0);
        }
        first
    }

    fn bounds(session: &UiSession, id: u64) -> UiRect {
        session
            .tree()
            .node(&UiId::owned(format!("layout-visibility-cell-{id}")))
            .unwrap()
            .layout_rect
    }

    fn assert_active(session: &UiSession, active: Option<u64>) {
        for id in 1..=3 {
            let node = session
                .tree()
                .node(&UiId::owned(format!("layout-visibility-outline-{id}")))
                .unwrap();
            assert_eq!(
                node.style.fill.unwrap(),
                if active == Some(id) {
                    theme::c().accent
                } else {
                    theme::c().border
                },
                "region {id} retained the wrong hover border"
            );
            assert_eq!(
                session
                    .tree()
                    .node(&UiId::owned(format!("layout-visibility-glyph-{id}")))
                    .is_some(),
                active == Some(id),
                "region {id} retained the wrong eye"
            );
        }
    }

    #[test]
    fn native_hover_frames_move_highlight_and_eye_between_regions_and_clear_on_leave() {
        let viewport = UiRect::new(0.0, 0.0, 1000.0, 700.0);
        let anchor = UiRect::new(800.0, 0.0, 832.0, 30.0);
        let frame = Frame {
            open: true,
            drag: None,
            source: UiRect::new(0.0, 0.0, 900.0, 600.0),
            regions: (1..=3)
                .map(|id| Region {
                    id,
                    rect: UiRect::new((id - 1) as f32 * 300.0, 0.0, id as f32 * 300.0, 600.0),
                    shown: true,
                    label: format!("Region {id}"),
                })
                .collect(),
        };
        let view: AppView = Arc::new(move |_| {
            let frame = frame.clone();
            render(
                viewport,
                anchor,
                Binding::new(move || frame.clone(), |_| {}),
            )
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        assert_active(&session, None);
        let body = |r: UiRect| Point::new(r.left + 5.0, r.top + 5.0);
        let eye = |r: UiRect| Point::new((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
        let middle = bounds(&session, 2);
        let right = bounds(&session, 3);
        let moves = [
            (body(middle), Some(2)),
            (body(right), Some(3)),
            (eye(right), Some(3)),
            (eye(middle), Some(2)),
            (body(middle), Some(2)),
            (body(right), Some(3)),
        ];
        for (point, active) in moves {
            native_frame(
                &mut session,
                &view,
                viewport,
                InputEvent::PointerMove(PointerData::mouse(point)),
            );
            assert_active(&session, active);
        }
        native_frame(
            &mut session,
            &view,
            viewport,
            InputEvent::PointerLeave(PointerData::mouse(eye(right))),
        );
        assert_active(&session, None);
    }

    /// Follow native window scheduling: a hover must schedule an animation tick,
    /// and that tick must request repaint before rendering the new view.
    fn native_frame(session: &mut UiSession, view: &AppView, viewport: UiRect, input: InputEvent) {
        let output = session.handle_input(input);
        assert!(
            output.animation_changed,
            "hover did not schedule a native frame: {:?}",
            output.events
        );
        if let Some(rect) = output.dirty_bounds {
            session.invalidations_mut().invalidate_rect(rect);
        }
        let tick = session.advance(16.0);
        assert!(
            tick.animation_changed,
            "hover tick did not request a redraw"
        );
        if let Some(rect) = tick.dirty_bounds {
            session.invalidations_mut().invalidate_rect(rect);
        }
        session.render_view(view, viewport, UiScale::ONE);
    }
}
