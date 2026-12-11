//! Recent entries an extension registers (`loog:recent/entries`): bounded and rate limited
//! here, read by the application after a round. The application stores and shows the
//! entries and decides what the person's choices mean; this only carries what the guest
//! asked and what the person did.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::bindings::loog::recent::entries::{Entry, Event};

/// Calls accepted in any one second.
pub const MAX_PER_SECOND: usize = 4;
pub const MAX_KEY: usize = 128;
pub const MAX_LABEL: usize = 120;
pub const MAX_DETAIL: usize = 200;
pub const MAX_ICON: usize = 256;
/// Events waiting for the guest to read them.
pub const MAX_QUEUE: usize = 32;

/// What the guest asked for, in order.
#[derive(Clone, Debug)]
pub enum Request {
    Remember { key: String, entry: Entry },
    Forget { key: String },
}

#[derive(Default)]
pub(super) struct Recents {
    requests: Vec<Request>,
    events: VecDeque<Event>,
    recent: VecDeque<Instant>,
}

impl Recents {
    pub fn remember(&mut self, key: String, entry: Entry, now: Instant) -> Result<(), String> {
        check_key(&key)?;
        if entry.label.is_empty()
            || entry.label.len() > MAX_LABEL
            || entry.label.contains(['\n', '\r'])
        {
            return Err("a label is one line of 1 to 120 bytes".into());
        }
        if entry
            .detail
            .as_ref()
            .is_some_and(|detail| detail.len() > MAX_DETAIL || detail.contains(['\n', '\r']))
        {
            return Err("a detail is one line of at most 200 bytes".into());
        }
        if entry
            .icon
            .as_ref()
            .is_some_and(|icon| icon.len() > MAX_ICON)
        {
            return Err("an icon is at most 256 bytes".into());
        }
        self.admit(now)?;
        self.requests.push(Request::Remember { key, entry });
        Ok(())
    }

    pub fn forget(&mut self, key: String, now: Instant) -> Result<(), String> {
        check_key(&key)?;
        self.admit(now)?;
        self.requests.push(Request::Forget { key });
        Ok(())
    }

    fn admit(&mut self, now: Instant) -> Result<(), String> {
        while self
            .recent
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(1))
        {
            self.recent.pop_front();
        }
        if self.recent.len() >= MAX_PER_SECOND {
            return Err("too many recent entry changes in a second".into());
        }
        self.recent.push_back(now);
        Ok(())
    }

    pub fn poll(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// The person chose the entry under `key`. The key may be one the extension no longer
    /// knows; it checks.
    pub fn deliver_activated(&mut self, key: String) -> Result<(), String> {
        self.push(Event::Activated(key))
    }

    /// The person removed the entry under `key`; it is no longer in the list.
    pub fn deliver_removed(&mut self, key: String) -> Result<(), String> {
        self.push(Event::Removed(key))
    }

    fn push(&mut self, event: Event) -> Result<(), String> {
        if self.events.len() >= MAX_QUEUE {
            return Err("too many events are waiting for the extension".into());
        }
        self.events.push_back(event);
        Ok(())
    }
}

fn check_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > MAX_KEY {
        return Err("a recent entry key is 1 to 128 bytes".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str) -> Entry {
        Entry {
            label: label.into(),
            detail: None,
            icon: None,
        }
    }

    #[test]
    fn requests_are_queued_in_order() {
        let mut recents = Recents::default();
        let t = Instant::now();
        recents.remember("a".into(), entry("A"), t).unwrap();
        recents.forget("b".into(), t).unwrap();
        let requests = recents.take_requests();
        assert!(matches!(&requests[0], Request::Remember { key, .. } if key == "a"));
        assert!(matches!(&requests[1], Request::Forget { key } if key == "b"));
        assert!(recents.take_requests().is_empty());
    }

    #[test]
    fn keys_and_text_are_bounded() {
        let mut recents = Recents::default();
        let t = Instant::now();
        assert!(recents.remember(String::new(), entry("A"), t).is_err());
        assert!(
            recents
                .remember("k".repeat(MAX_KEY + 1), entry("A"), t)
                .is_err()
        );
        assert!(recents.remember("k".into(), entry(""), t).is_err());
        assert!(
            recents
                .remember("k".into(), entry("two\nlines"), t)
                .is_err()
        );
        let mut long_detail = entry("A");
        long_detail.detail = Some("d".repeat(MAX_DETAIL + 1));
        assert!(recents.remember("k".into(), long_detail, t).is_err());
        let mut long_icon = entry("A");
        long_icon.icon = Some("i".repeat(MAX_ICON + 1));
        assert!(recents.remember("k".into(), long_icon, t).is_err());
        assert!(recents.forget(String::new(), t).is_err());
        assert!(
            recents.take_requests().is_empty(),
            "a refused call leaves nothing"
        );
    }

    #[test]
    fn calls_are_rate_limited() {
        let mut recents = Recents::default();
        let t = Instant::now();
        for index in 0..MAX_PER_SECOND {
            recents
                .remember(format!("k{index}"), entry("A"), t)
                .unwrap();
        }
        assert!(recents.remember("late".into(), entry("A"), t).is_err());
        recents
            .remember("late".into(), entry("A"), t + Duration::from_millis(1100))
            .unwrap();
    }

    #[test]
    fn events_reach_the_guest_once_for_any_key() {
        let mut recents = Recents::default();
        recents.deliver_activated("after-a-restart".into()).unwrap();
        recents.deliver_removed("gone".into()).unwrap();
        assert!(recents.has_events());
        let events = recents.poll();
        assert_eq!(events.len(), 2);
        assert!(matches!(&events[0], Event::Activated(key) if key == "after-a-restart"));
        assert!(!recents.has_events());
    }

    #[test]
    fn the_event_queue_is_bounded() {
        let mut recents = Recents::default();
        for index in 0..MAX_QUEUE {
            recents.deliver_removed(format!("k{index}")).unwrap();
        }
        assert!(recents.deliver_removed("more".into()).is_err());
    }
}
