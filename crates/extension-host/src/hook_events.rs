//! Keys sent to an extension by a key rule (`loog:input/hooks`), waiting for the guest to poll.

use std::collections::VecDeque;

use crate::bindings::loog::input::hooks::KeyEvent;

/// Events waiting for the guest to read them.
pub const MAX_QUEUE: usize = 64;
/// Longest key text of one event, in bytes.
pub const MAX_KEYS: usize = 128;

#[derive(Default)]
pub(super) struct Events {
    queue: VecDeque<KeyEvent>,
}

impl Events {
    /// Every key matters and order matters, so nothing is merged; past the bound the oldest goes.
    pub fn push(&mut self, hook: String, mut keys: String) {
        keys.truncate(keys.floor_char_boundary(MAX_KEYS));
        if self.queue.len() >= MAX_QUEUE {
            self.queue.pop_front();
        }
        self.queue.push_back(KeyEvent { hook, keys });
    }

    pub fn poll(&mut self) -> Vec<KeyEvent> {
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
    fn keys_arrive_in_order_unmerged_and_the_queue_is_bounded() {
        let mut events = Events::default();
        for n in 0..(MAX_QUEUE + 3) {
            events.push("a.b.hook".into(), format!("key{n}"));
        }
        events.push("a.b.hook".into(), "é".repeat(200));
        let all = events.poll();
        assert_eq!(all.len(), MAX_QUEUE);
        assert_eq!(all[0].keys, format!("key{}", 4));
        assert!(all.last().unwrap().keys.len() <= MAX_KEYS);
        assert!(!events.has_events());
    }
}
