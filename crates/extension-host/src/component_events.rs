//! What the person did with a component (`loog:ui/components`), waiting until
//! the guest polls.

use std::collections::VecDeque;

use crate::bindings::loog::ui::components::Event;

/// Events waiting for the guest to read them.
pub const MAX_QUEUE: usize = 64;

#[derive(Default)]
pub(super) struct Events {
    queue: VecDeque<Event>,
}

impl Events {
    pub fn push(&mut self, event: Event) {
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
