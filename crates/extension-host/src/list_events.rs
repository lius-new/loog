//! What the person did with a windowed list (`loog:ui/list`): the range of rows now
//! visible, a selection and an activation. They wait here until the guest polls.

use std::collections::VecDeque;

use crate::bindings::loog::ui::rows::{Event, IndexEvent, RangeEvent};

/// Events waiting for the guest to read them.
pub const MAX_QUEUE: usize = 64;

#[derive(Default)]
pub(super) struct Events {
    queue: VecDeque<Event>,
}

impl Events {
    /// Only the latest range of a list matters, so it replaces an earlier one that has
    /// not been read.
    pub fn range(&mut self, node: u64, first: u32, last: u32) {
        self.queue
            .retain(|event| !matches!(event, Event::Range(range) if range.node == node));
        self.push(Event::Range(RangeEvent { node, first, last }));
    }

    pub fn selected(&mut self, node: u64, index: u32) {
        self.queue
            .retain(|event| !matches!(event, Event::Selected(known) if known.node == node));
        self.push(Event::Selected(IndexEvent { node, index }));
    }

    /// Activations are discrete and stay in order.
    pub fn activated(&mut self, node: u64, index: u32) {
        self.push(Event::Activated(IndexEvent { node, index }));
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

    #[test]
    fn a_range_replaces_the_unread_one_of_its_list_and_activations_keep_their_order() {
        let mut events = Events::default();
        events.range(1, 0, 10);
        events.range(2, 0, 5);
        events.range(1, 3, 13);
        events.activated(1, 4);
        events.activated(1, 5);
        let read = events.poll();
        assert_eq!(read.len(), 4);
        assert!(matches!(&read[0], Event::Range(r) if r.node == 2));
        assert!(matches!(&read[1], Event::Range(r) if r.node == 1 && r.first == 3));
        assert!(matches!(&read[2], Event::Activated(i) if i.index == 4));
        assert!(matches!(&read[3], Event::Activated(i) if i.index == 5));
        assert!(!events.has_events());
    }

    #[test]
    fn a_slow_guest_loses_the_oldest_events_not_the_newest() {
        let mut events = Events::default();
        for index in 0..(MAX_QUEUE as u32 + 10) {
            events.activated(1, index);
        }
        let read = events.poll();
        assert_eq!(read.len(), MAX_QUEUE);
        assert!(matches!(&read[0], Event::Activated(i) if i.index == 10));
    }
}
