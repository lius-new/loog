//! What the person did over a canvas (`loog:ui/canvas`): pointer and wheel input,
//! waiting here until the guest polls.

use std::collections::VecDeque;

use crate::bindings::loog::ui::canvas::{Event, Phase, PointerEvent, WheelEvent};

/// Events waiting for the guest to read them.
pub const MAX_QUEUE: usize = 64;

#[derive(Default)]
pub(super) struct Events {
    queue: VecDeque<Event>,
}

impl Events {
    pub fn pointer(&mut self, event: PointerEvent) {
        // Motion is continuous: only the latest unread position of a canvas matters.
        if event.phase == Phase::Move {
            self.queue.retain(|known| {
                !matches!(known, Event::Pointer(other)
                    if other.node == event.node && other.phase == Phase::Move)
            });
        }
        self.push(Event::Pointer(event));
    }

    pub fn wheel(&mut self, event: WheelEvent) {
        // Wheel turns add up, so a slow guest still sees the whole distance.
        if let Some(Event::Wheel(last)) = self.queue.back_mut()
            && last.node == event.node
        {
            last.x += event.x;
            last.y += event.y;
            return;
        }
        self.push(Event::Wheel(event));
    }

    fn push(&mut self, event: Event) {
        if self.queue.len() >= MAX_QUEUE {
            self.queue.pop_front();
        }
        self.queue.push_back(event);
    }

    pub fn poll(&mut self) -> Vec<Event> {
        self.queue.drain(..).collect()
    }

    pub fn has_events(&self) -> bool {
        !self.queue.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pointer(node: u64, x: f32, phase: Phase) -> PointerEvent {
        PointerEvent {
            node,
            x,
            y: 0.0,
            phase,
            button: None,
        }
    }

    #[test]
    fn motion_keeps_the_latest_position_but_presses_keep_their_order() {
        let mut events = Events::default();
        events.pointer(pointer(1, 1.0, Phase::Down));
        events.pointer(pointer(1, 2.0, Phase::Move));
        events.pointer(pointer(1, 3.0, Phase::Move));
        events.pointer(pointer(1, 3.0, Phase::Up));
        let read = events.poll();
        assert_eq!(read.len(), 3);
        assert!(matches!(&read[1], Event::Pointer(p) if p.phase == Phase::Move && p.x == 3.0));
        assert!(matches!(&read[2], Event::Pointer(p) if p.phase == Phase::Up));
    }

    #[test]
    fn wheel_turns_of_one_canvas_add_up() {
        let mut events = Events::default();
        for _ in 0..3 {
            events.wheel(WheelEvent {
                node: 1,
                x: 0.0,
                y: 10.0,
            });
        }
        let read = events.poll();
        assert!(matches!(&read[..], [Event::Wheel(w)] if w.y == 30.0));
    }
}
