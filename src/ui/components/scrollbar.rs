//! Shared overlay scrollbar colors and dimensions for editors and drawers.

use lgui::core::{CursorIcon, UiElement};
use lgui::prelude::{Element, UiRect, VisualStyle};

use crate::ui::theme;

pub const SIZE: f32 = 12.0;
pub const INSET: f32 = 2.0;
pub const MIN_THUMB_LENGTH: f32 = 28.0;

/// Where the thumb of a page that scrolls as a whole sits, and how a pointer
/// position in its track maps back to a scroll offset.
#[derive(Clone, Copy)]
pub struct PageThumb {
    track_top: f32,
    top: f32,
    height: f32,
    travel: f32,
    max_scroll: f32,
    right: f32,
}

impl PageThumb {
    /// `None` when the content fits the `viewport`, so no bar is needed.
    pub fn new(viewport: UiRect, content_height: f32, scroll: f32) -> Option<Self> {
        let max_scroll = (content_height - viewport.height()).max(0.0);
        let track_top = viewport.top + 4.0;
        let track_h = viewport.height() - 8.0;
        if max_scroll <= 0.0 || track_h <= 0.0 {
            return None;
        }
        let height = (track_h * viewport.height() / content_height)
            .max(MIN_THUMB_LENGTH)
            .min(track_h);
        let travel = track_h - height;
        Some(Self {
            track_top,
            top: track_top + travel * (scroll / max_scroll).clamp(0.0, 1.0),
            height,
            travel,
            max_scroll,
            right: viewport.right,
        })
    }

    /// Top edge of the thumb, for measuring where it was grabbed.
    pub fn top(self) -> f32 {
        self.top
    }

    /// The scroll offset that puts the grabbed point of the thumb under `pointer_y`.
    pub fn scroll_at(self, pointer_y: f32, grab: f32) -> f32 {
        if self.travel <= 0.0 {
            return 0.0;
        }
        ((pointer_y - self.track_top - grab) / self.travel * self.max_scroll)
            .clamp(0.0, self.max_scroll)
    }

    /// The draggable thumb. `down` gets the distance from the thumb's top to the
    /// pointer, `drag` the pointer's y, `up` fires on release.
    pub fn element(
        self,
        key: &'static str,
        down: impl Fn(f32) + Send + Sync + 'static,
        drag: impl Fn(f32) + Send + Sync + 'static,
        up: impl Fn() + Send + Sync + 'static,
    ) -> Element {
        let top = self.top;
        thumb(UiRect::new(
            self.right - SIZE + INSET,
            top,
            self.right - INSET,
            top + self.height,
        ))
        .key(key)
        .event_policy(lgui::core::EventPolicy::INTERACTIVE)
        .on_pointer_down(move |_cx, p| down(p.point.y - top))
        .on_pointer_drag(move |_cx, p| drag(p.point.y))
        .on_pointer_up(move |_cx, _p| up())
    }
}

/// The track stays transparent, even on hover, so it never covers content.
pub fn track(rect: UiRect) -> Element {
    Element::new(move |cx| {
        UiElement::panel(cx.id, rect, VisualStyle::default()).children(cx.children)
    })
    .cursor(CursorIcon::Default)
}

/// Idle thumb opacity: a faint block over the content, as in VS Code.
const THUMB_ALPHA: u8 = 0x50;
/// Thumb opacity while it is pressed or dragged. Hovering changes nothing.
const THUMB_PRESSED_ALPHA: u8 = 0xa0;

/// A scrollbar thumb with two states: idle and pressed.
pub fn thumb(rect: UiRect) -> Element {
    thumb_with_radius(rect, 2.0)
}

/// How thick the thumb of a scrollbar inside a card is. A card's code is small,
/// and a 12 px bar under one line of it reads as a second, heavier line.
pub const SLIM_THICKNESS: f32 = 4.0;
/// Opacity of a slim thumb the pointer is over.
const THUMB_HOVER_ALPHA: u8 = 0x78;

/// A thumb with three states: idle, hovered and pressed. `dragging` keeps it in
/// the pressed state for as long as its owner is dragging it, wherever the
/// pointer has moved to.
pub fn slim_thumb(rect: UiRect, dragging: bool) -> Element {
    Element::new(move |cx| {
        let flags = cx.context.interaction_flags(&cx.id);
        let alpha = if dragging || flags.pressed {
            THUMB_PRESSED_ALPHA
        } else if flags.hovered {
            THUMB_HOVER_ALPHA
        } else {
            THUMB_ALPHA
        };
        let style = VisualStyle::filled(theme::c().text_dim)
            .alpha(alpha)
            .radius(SLIM_THICKNESS / 2.0);
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .cursor(CursorIcon::Default)
}

/// The same two-state thumb with square corners, for the editor.
pub fn square_thumb(rect: UiRect) -> Element {
    thumb_with_radius(rect, 0.0)
}

/// A thumb that stays mounted while hidden, so it leaves in one repaint.
pub fn thumb_shown(rect: UiRect, shown: bool) -> Element {
    thumb_with_radius_shown(rect, 2.0, shown)
}

fn thumb_with_radius(rect: UiRect, radius: f32) -> Element {
    thumb_with_radius_shown(rect, radius, true)
}

fn thumb_with_radius_shown(rect: UiRect, radius: f32, shown: bool) -> Element {
    Element::new(move |cx| {
        let alpha = if !shown {
            0
        } else if cx.context.interaction_flags(&cx.id).pressed {
            THUMB_PRESSED_ALPHA
        } else {
            THUMB_ALPHA
        };
        let style = VisualStyle::filled(theme::c().text_dim)
            .alpha(alpha)
            .radius(radius);
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .cursor(CursorIcon::Default)
}
