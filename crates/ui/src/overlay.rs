//! Where floating surfaces go and what closes them.

use loog_render::{Button, Event, Key, Rect};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    fn opposite(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

/// Puts a surface of `w` by `h` beside `anchor`, on `side` unless only the
/// opposite one has room, lined up with the anchor's start and pushed back
/// inside `screen`. Returns it with the side used.
pub fn place(anchor: Rect, (w, h): (f32, f32), screen: Rect, side: Side, gap: f32) -> (Rect, Side) {
    let room = |s: Side| match s {
        Side::Top => anchor.y - screen.y - gap - h,
        Side::Bottom => screen.y + screen.h - (anchor.y + anchor.h) - gap - h,
        Side::Left => anchor.x - screen.x - gap - w,
        Side::Right => screen.x + screen.w - (anchor.x + anchor.w) - gap - w,
    };
    let side = if room(side) < 0.0 && room(side.opposite()) > room(side) { side.opposite() } else { side };
    let (x, y) = match side {
        Side::Top => (anchor.x, anchor.y - gap - h),
        Side::Bottom => (anchor.x, anchor.y + anchor.h + gap),
        Side::Left => (anchor.x - gap - w, anchor.y),
        Side::Right => (anchor.x + anchor.w + gap, anchor.y),
    };
    let x = x.min(screen.x + screen.w - w).max(screen.x);
    let y = y.min(screen.y + screen.h - h).max(screen.y);
    (Rect::new(x, y, w, h), side)
}

#[derive(Clone, Copy, Debug)]
struct Open {
    id: u32,
    area: Rect,
    /// A dialog that asks a question stays until answered.
    dismissable: bool,
}

/// The open surfaces, the newest on top.
#[derive(Default)]
pub struct Overlays {
    open: Vec<Open>,
}

impl Overlays {
    pub fn open(&mut self, id: u32, area: Rect, dismissable: bool) {
        self.open.retain(|o| o.id != id);
        self.open.push(Open { id, area, dismissable });
    }

    /// The layout of a frame says where each one is now.
    pub fn moved(&mut self, id: u32, area: Rect) {
        if let Some(o) = self.open.iter_mut().find(|o| o.id == id) {
            o.area = area;
        }
    }

    pub fn close(&mut self, id: u32) {
        self.open.retain(|o| o.id != id);
    }

    /// Closes a surface and everything opened on top of it, returning them.
    pub fn close_from(&mut self, id: u32) -> Vec<u32> {
        match self.open.iter().position(|o| o.id == id) {
            Some(at) => self.open.drain(at..).map(|o| o.id).collect(),
            None => Vec::new(),
        }
    }

    /// The newest surface.
    pub fn top(&self) -> Option<u32> {
        self.open.last().map(|o| o.id)
    }

    pub fn is_open(&self, id: u32) -> bool {
        self.open.iter().any(|o| o.id == id)
    }

    /// Bottom to top, the order to draw them in.
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.open.iter().map(|o| o.id)
    }

    /// Escape closes the top one; a press closes those above the one pressed.
    /// Returns what closed. A press that closes something is used up.
    pub fn event(&mut self, event: Event) -> Vec<u32> {
        let mut closed = Vec::new();
        match event {
            Event::Key { key: Key::Escape, .. } => {
                if self.open.last().is_some_and(|o| o.dismissable) {
                    closed.extend(self.open.pop().map(|o| o.id));
                }
            }
            Event::PointerDown { x, y, button: Button::Primary | Button::Secondary, .. } => {
                while self.open.last().is_some_and(|o| o.dismissable && !o.area.contains(x, y)) {
                    closed.extend(self.open.pop().map(|o| o.id));
                }
            }
            _ => {}
        }
        closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::Focus;

    const SCREEN: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

    #[test]
    fn flips_and_stays_on_screen() {
        let low = Rect::new(380.0, 270.0, 20.0, 20.0);
        let (r, side) = place(low, (100.0, 80.0), SCREEN, Side::Bottom, 4.0);
        assert_eq!(side, Side::Top);
        assert_eq!((r.x, r.y), (300.0, 186.0));
        let (_, side) = place(Rect::new(0.0, 0.0, 20.0, 20.0), (50.0, 50.0), SCREEN, Side::Left, 4.0);
        assert_eq!(side, Side::Right);
    }

    #[test]
    fn escape_and_outside_presses_close_from_the_top() {
        let mut o = Overlays::default();
        o.open(1, Rect::new(0.0, 0.0, 200.0, 200.0), true);
        o.open(2, Rect::new(300.0, 0.0, 50.0, 50.0), true);
        assert_eq!(o.event(Event::press(10.0, 10.0)), [2], "inside 1, outside 2");
        o.open(2, Rect::new(300.0, 0.0, 50.0, 50.0), true);
        assert_eq!(o.event(Event::key(Key::Escape)), [2]);
        assert_eq!(o.event(Event::press(390.0, 290.0)), [1]);
        o.open(3, Rect::new(0.0, 0.0, 10.0, 10.0), false);
        assert!(o.event(Event::press(390.0, 290.0)).is_empty());
        assert!(o.event(Event::key(Key::Escape)).is_empty());
    }

    #[test]
    fn focus_stays_in_an_open_dialog() {
        let (mut overlays, mut focus) = (Overlays::default(), Focus::default());
        focus.add(1, 0);
        focus.step(1);
        overlays.open(5, SCREEN, true);
        focus.open(5);
        focus.begin();
        [(1, 0), (2, 5)].iter().for_each(|&(id, scope)| focus.add(id, scope));
        focus.step(1);
        focus.step(1);
        assert_eq!(focus.current(), Some(2));
        for id in overlays.event(Event::key(Key::Escape)) {
            focus.close(id);
        }
        assert_eq!(focus.current(), Some(1));
    }
}
