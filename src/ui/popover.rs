//! A floating card next to the control that opened it, holding whatever the caller draws.
//! Unlike [`crate::ui::action_menu`] it has no rows and no arrow keys: it is for a small form,
//! a preview or a list of its own. It closes on a press outside the card and on Escape, and
//! nothing under it is moved over or scrolled while it is open. The caller owns whether it is
//! open; this module only draws it and reports `close`.
use std::sync::Arc;

use lgui::core::{EventPolicy, UiElement, UiId};
use lgui::prelude::{Element, UiRect, VisualStyle};

use crate::ui::theme;

pub const FOCUS_ID: &str = "chrome.popover";

/// How far the card keeps from the control and from the window's edge.
const GAP: f32 = 4.0;
const MARGIN: f32 = 4.0;
const RADIUS: f32 = theme::MENU_RADIUS;
/// The card's padding: [`Popover::content`] is the card without it.
pub const PAD: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Below,
    Above,
}

/// Which edge of the control the card lines up with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Left edges together.
    Start,
    Center,
    /// Right edges together: for a control at the right end of a bar.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub side: Side,
    pub align: Align,
}

impl Placement {
    pub const BELOW: Self = Self {
        side: Side::Below,
        align: Align::Start,
    };
    pub const ABOVE: Self = Self {
        side: Side::Above,
        align: Align::Start,
    };
    pub const ABOVE_END: Self = Self {
        side: Side::Above,
        align: Align::End,
    };
}

/// The card's rect for a control at `anchor`. The card opens on the side asked for, and on the
/// other one when it does not fit there and does fit on the other; it never leaves the window.
pub fn card_rect(
    viewport: UiRect,
    anchor: UiRect,
    placement: Placement,
    width: f32,
    height: f32,
) -> UiRect {
    let width = width.min((viewport.width() - 2.0 * MARGIN).max(0.0));
    let height = height.min((viewport.height() - 2.0 * MARGIN).max(0.0));
    let left = match placement.align {
        Align::Start => anchor.left,
        Align::Center => (anchor.left + anchor.right - width) / 2.0,
        Align::End => anchor.right - width,
    };
    let x = left.clamp(
        viewport.left + MARGIN,
        (viewport.right - MARGIN - width).max(viewport.left + MARGIN),
    );
    let below = anchor.bottom + GAP;
    let above = anchor.top - GAP - height;
    let fits_below = below + height <= viewport.bottom - MARGIN;
    let fits_above = above >= viewport.top + MARGIN;
    let y = match placement.side {
        Side::Below if fits_below || !fits_above => below,
        Side::Above if fits_above || !fits_below => above,
        Side::Below => above,
        Side::Above => below,
    };
    let y = y.clamp(
        viewport.top + MARGIN,
        (viewport.bottom - MARGIN - height).max(viewport.top + MARGIN),
    );
    UiRect::new(x, y, x + width, y + height)
}

/// Where a popover goes and how it ends.
pub struct Popover {
    viewport: UiRect,
    anchor: UiRect,
    placement: Placement,
    width: f32,
    height: f32,
    close: Arc<dyn Fn() + Send + Sync>,
    padding: f32,
    modal: bool,
    trigger: Option<UiRect>,
}

impl Popover {
    /// A popover of outer size `width` × `height` for the control at `anchor`. `close` is
    /// called on a press outside the card and, while modal, on Escape.
    pub fn new(
        viewport: UiRect,
        anchor: UiRect,
        placement: Placement,
        (width, height): (f32, f32),
        close: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            viewport,
            anchor,
            placement,
            width,
            height,
            close,
            padding: PAD,
            modal: true,
            trigger: None,
        }
    }

    /// The room between the card's edge and its content (default [`PAD`]); none for content
    /// that runs to the edges, such as rows with their own dividers.
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// Whether the popover covers the window (default). A modal one takes focus, closes on
    /// Escape and keeps the pointer and the wheel from reaching what is under it; one that is
    /// not modal is only the card, and the rest of the window carries on as usual.
    pub fn modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    /// The control that toggles the popover: a press on it is not "outside", for the control
    /// closes the popover itself and a close here would be followed by a reopen.
    pub fn trigger(mut self, trigger: UiRect) -> Self {
        self.trigger = Some(trigger);
        self
    }

    /// Draw the card and what `content` returns for the rect inside its padding. `key` tells
    /// this popover's card apart from another's in the same window.
    pub fn render(
        self,
        key: &'static str,
        content: impl FnOnce(UiRect) -> Vec<Element>,
    ) -> Element {
        self.render_styled(key, content, |card| card)
    }

    /// [`render`](Self::render), with `style` applied to the card last: a z-order, a shadow,
    /// semantics or handlers of its own.
    pub fn render_styled(
        self,
        key: &'static str,
        content: impl FnOnce(UiRect) -> Vec<Element>,
        style: impl FnOnce(Element) -> Element,
    ) -> Element {
        let Self {
            viewport,
            anchor,
            placement,
            width,
            height,
            close,
            padding,
            modal,
            trigger,
        } = self;
        let card = card_rect(viewport, anchor, placement, width, height);
        let escape = close.clone();
        let palette = theme::c();
        let mut surface = theme::bordered(card, palette.surface, palette.border, RADIUS, 1.0)
            .key(key)
            .shadow(theme::compact_menu_shadow())
            .on_outside_pointer(move |_, pointer, _| {
                if !trigger.is_some_and(|trigger| trigger.contains(pointer.point)) {
                    close();
                }
            })
            .event_policy(EventPolicy::INTERACTIVE);
        let inner = UiRect::new(
            card.left + padding,
            card.top + padding,
            card.right - padding,
            card.bottom - padding,
        );
        for child in content(inner) {
            surface = surface.child(child);
        }
        let surface = style(surface);
        if !modal {
            return surface;
        }
        Element::new(move |cx| {
            UiElement::panel(UiId::new(FOCUS_ID), viewport, VisualStyle::default())
                .children(cx.children)
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .focus_scope()
        .on_close_requested(move |_| escape())
        // The overlay covers the window: nothing under it is moved over or scrolled.
        .on_pointer_move(|_, _| {})
        .on_wheel(|cx, _| cx.stop_propagation())
        .child(surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiEventKind, UiScale};
    use lgui::prelude::{panel, text};
    use lgui::session::UiSession;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const WINDOW: UiRect = UiRect {
        left: 0.0,
        top: 0.0,
        right: 800.0,
        bottom: 600.0,
    };

    #[test]
    fn the_card_opens_on_the_asked_side_and_lines_up_with_the_control() {
        let anchor = UiRect::new(300.0, 300.0, 360.0, 324.0);
        let below = card_rect(WINDOW, anchor, Placement::BELOW, 200.0, 100.0);
        assert_eq!((below.left, below.top), (300.0, 328.0));
        let above = card_rect(WINDOW, anchor, Placement::ABOVE_END, 200.0, 100.0);
        assert_eq!((above.right, above.bottom), (360.0, 296.0));
        let centered = card_rect(
            WINDOW,
            anchor,
            Placement {
                side: Side::Below,
                align: Align::Center,
            },
            200.0,
            100.0,
        );
        assert_eq!((centered.left + centered.right) / 2.0, 330.0);
    }

    #[test]
    fn the_card_takes_the_other_side_where_there_is_no_room() {
        let low = UiRect::new(300.0, 570.0, 360.0, 594.0);
        let card = card_rect(WINDOW, low, Placement::BELOW, 200.0, 100.0);
        assert!(card.bottom <= low.top, "flipped above the control");
        let high = UiRect::new(300.0, 0.0, 360.0, 24.0);
        let card = card_rect(WINDOW, high, Placement::ABOVE, 200.0, 100.0);
        assert!(card.top >= high.bottom, "flipped below the control");
    }

    #[test]
    fn the_card_stays_inside_the_window_and_is_cut_to_fit_it() {
        let edge = UiRect::new(780.0, 10.0, 800.0, 30.0);
        let card = card_rect(WINDOW, edge, Placement::BELOW, 300.0, 100.0);
        assert!(card.left >= 0.0 && card.right <= 800.0);
        let huge = card_rect(WINDOW, edge, Placement::BELOW, 5000.0, 5000.0);
        assert!(huge.width() <= 800.0 && huge.height() <= 600.0);
        assert!(huge.top >= 0.0 && huge.bottom <= 600.0);
    }

    /// A popover whose content is one label, the number of times it asked to close, and the
    /// session it is drawn in.
    const ANCHOR: UiRect = UiRect {
        left: 10.0,
        top: 0.0,
        right: 60.0,
        bottom: 30.0,
    };

    fn open() -> (UiSession, Arc<AtomicUsize>, UiRect) {
        let (session, closed, _, card) = open_with(|popover| popover);
        (session, closed, card)
    }

    /// Like [`open`], with `setup` applied to the popover, and the number of pointer moves that
    /// reached the layer under it.
    fn open_with(
        setup: impl Fn(Popover) -> Popover + Send + Sync + 'static,
    ) -> (UiSession, Arc<AtomicUsize>, Arc<AtomicUsize>, UiRect) {
        let closed = Arc::new(AtomicUsize::new(0));
        let moved = Arc::new(AtomicUsize::new(0));
        let (counted, seen) = (closed.clone(), moved.clone());
        let view: AppView = Arc::new(move |_| {
            let counted = counted.clone();
            let seen = seen.clone();
            let below = panel(WINDOW, VisualStyle::default())
                .event_policy(EventPolicy::INTERACTIVE)
                .on_event_capture(UiEventKind::PointerMove, move |_cx, _payload| {
                    seen.fetch_add(1, Ordering::SeqCst);
                });
            let popover = setup(Popover::new(
                WINDOW,
                ANCHOR,
                Placement::BELOW,
                (200.0, 80.0),
                Arc::new(move || {
                    counted.fetch_add(1, Ordering::SeqCst);
                }),
            ));
            panel(WINDOW, VisualStyle::default()).child(below).child(
                popover.render("test.popover", |inner| {
                    vec![text(inner, "hello", theme::sans(theme::c().text_soft, 12.0)).into()]
                }),
            )
        });
        let mut session = UiSession::new();
        session.render_view(&view, WINDOW, UiScale::ONE);
        (
            session,
            closed,
            moved,
            card_rect(WINDOW, ANCHOR, Placement::BELOW, 200.0, 80.0),
        )
    }

    fn press(session: &mut UiSession, point: Point) {
        let context = ApplicationContext::empty(Default::default());
        for input in [
            InputEvent::PointerDown {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
        ] {
            session.dispatch_input(input, &context, &lgui::window::WindowId::new("popover"));
        }
    }

    #[test]
    fn the_content_is_drawn_inside_the_card() {
        let (session, _, _) = open();
        let labels: Vec<_> = session
            .tree()
            .nodes()
            .iter()
            .filter_map(|node| node.text.as_deref().map(str::to_owned))
            .collect();
        assert_eq!(labels, vec!["hello".to_owned()]);
    }

    #[test]
    fn a_press_outside_the_card_closes_it_and_one_inside_does_not() {
        let (mut session, closed, card) = open();
        press(
            &mut session,
            Point::new(
                (card.left + card.right) / 2.0,
                (card.top + card.bottom) / 2.0,
            ),
        );
        assert_eq!(closed.load(Ordering::SeqCst), 0, "inside the card");
        press(&mut session, Point::new(600.0, 500.0));
        assert_eq!(closed.load(Ordering::SeqCst), 1, "outside the card");
    }

    #[test]
    fn a_press_on_the_trigger_is_not_a_press_outside() {
        let (mut session, closed, _, _) = open_with(|popover| popover.trigger(ANCHOR));
        press(&mut session, Point::new(30.0, 15.0));
        assert_eq!(closed.load(Ordering::SeqCst), 0, "the control closes it");
        press(&mut session, Point::new(600.0, 500.0));
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }

    fn move_pointer(session: &mut UiSession) {
        let context = ApplicationContext::empty(Default::default());
        session.dispatch_input(
            InputEvent::PointerMove(PointerData::mouse(Point::new(600.0, 500.0))),
            &context,
            &lgui::window::WindowId::new("popover"),
        );
    }

    #[test]
    fn a_modal_popover_keeps_the_pointer_from_what_is_under_it_and_another_does_not() {
        let (mut session, _, moved, _) = open_with(|popover| popover);
        move_pointer(&mut session);
        assert_eq!(moved.load(Ordering::SeqCst), 0, "modal");
        let (mut session, _, moved, _) = open_with(|popover| popover.modal(false));
        move_pointer(&mut session);
        assert!(moved.load(Ordering::SeqCst) > 0, "not modal");
    }

    #[test]
    fn padding_sets_the_rect_the_content_gets() {
        let rects = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = rects.clone();
        let card = card_rect(WINDOW, ANCHOR, Placement::BELOW, 200.0, 80.0);
        for padding in [PAD, 0.0] {
            let seen = seen.clone();
            let _ = Popover::new(
                WINDOW,
                ANCHOR,
                Placement::BELOW,
                (200.0, 80.0),
                Arc::new(|| {}),
            )
            .padding(padding)
            .render("test.padding", move |inner| {
                seen.lock().unwrap().push(inner);
                Vec::new()
            });
        }
        let rects = rects.lock().unwrap();
        assert_eq!(rects[0].left, card.left + PAD);
        assert_eq!(rects[1], card);
    }
}
