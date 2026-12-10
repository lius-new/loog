//! Notifications an extension raises (`loog:notify/notifications`): bounded and rate
//! limited here, read by the application after a round. The application decides how
//! they are shown; this only carries what the guest asked and what the person did.
use std::collections::{BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use crate::bindings::loog::notify::notifications::{ActionRun, Event, Notification};

/// Notifications one extension may have live at once.
pub const MAX_LIVE: usize = 16;
/// Raises accepted in any one second.
pub const MAX_PER_SECOND: usize = 4;
pub const MAX_KEY: usize = 128;
pub const MAX_ACTIONS: usize = 4;
pub const MAX_ACTION_ID: usize = 128;
/// Events waiting for the guest to read them.
pub const MAX_QUEUE: usize = 32;

/// What the guest asked for, in order.
#[derive(Clone, Debug)]
pub enum Request {
    Raise {
        key: String,
        notification: Notification,
    },
    Withdraw {
        key: String,
    },
}

#[derive(Default)]
pub(super) struct Notifications {
    requests: Vec<Request>,
    events: VecDeque<Event>,
    live: BTreeSet<String>,
    recent: VecDeque<Instant>,
}

impl Notifications {
    pub fn raise(
        &mut self,
        key: String,
        notification: Notification,
        now: Instant,
    ) -> Result<(), String> {
        if key.is_empty() || key.len() > MAX_KEY {
            return Err("a notification key is 1 to 128 bytes".into());
        }
        if notification.actions.len() > MAX_ACTIONS {
            return Err("a notification has at most 4 actions".into());
        }
        if notification
            .actions
            .iter()
            .any(|a| a.id.is_empty() || a.id.len() > MAX_ACTION_ID)
        {
            return Err("an action id is 1 to 128 bytes".into());
        }
        if notification.title.contains(['\n', '\r']) {
            return Err("a title is one line".into());
        }
        while self
            .recent
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(1))
        {
            self.recent.pop_front();
        }
        if self.recent.len() >= MAX_PER_SECOND {
            return Err("too many notifications in a second".into());
        }
        if !self.live.contains(&key) && self.live.len() >= MAX_LIVE {
            return Err("too many notifications are live; withdraw one first".into());
        }
        self.recent.push_back(now);
        self.live.insert(key.clone());
        self.requests.push(Request::Raise { key, notification });
        Ok(())
    }

    pub fn withdraw(&mut self, key: String) -> Result<(), String> {
        if !self.live.remove(&key) {
            return Err("no notification is live under that key".into());
        }
        self.requests.push(Request::Withdraw { key });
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

    /// The person ran an action of the notification under `key`.
    pub fn deliver_action(&mut self, key: String, action: String) -> Result<(), String> {
        if !self.live.contains(&key) {
            return Err("that notification is not live".into());
        }
        self.push(Event::ActionRun(ActionRun { key, action }))
    }

    /// The person dismissed it; it is no longer live.
    pub fn deliver_dismissed(&mut self, key: String) -> Result<(), String> {
        self.live.remove(&key);
        self.push(Event::Dismissed(key))
    }

    fn push(&mut self, event: Event) -> Result<(), String> {
        if self.events.len() >= MAX_QUEUE {
            return Err("too many events are waiting for the extension".into());
        }
        self.events.push_back(event);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::loog::notify::notifications::{Action, Severity};

    fn note(title: &str) -> Notification {
        Notification {
            severity: Severity::Error,
            title: title.into(),
            summary: None,
            details: None,
            actions: vec![Action {
                id: "retry".into(),
                label: "Retry".into(),
            }],
            progress: None,
        }
    }

    #[test]
    fn a_raise_is_queued_in_order_and_withdrawn_by_key() {
        let mut n = Notifications::default();
        let t = Instant::now();
        n.raise("a".into(), note("one"), t).unwrap();
        n.raise("b".into(), note("two"), t).unwrap();
        n.withdraw("a".into()).unwrap();
        assert!(n.withdraw("a".into()).is_err(), "only a live key");
        let requests = n.take_requests();
        assert_eq!(requests.len(), 3);
        assert!(matches!(&requests[2], Request::Withdraw { key } if key == "a"));
        assert!(n.take_requests().is_empty());
    }

    #[test]
    fn limits_hold_for_keys_actions_titles_live_count_and_rate() {
        let mut n = Notifications::default();
        let t = Instant::now();
        assert!(n.raise(String::new(), note("x"), t).is_err());
        assert!(n.raise("k".repeat(MAX_KEY + 1), note("x"), t).is_err());
        assert!(n.raise("k".into(), note("two\nlines"), t).is_err());
        let mut many = note("x");
        many.actions = (0..=MAX_ACTIONS)
            .map(|i| Action {
                id: format!("a{i}"),
                label: "L".into(),
            })
            .collect();
        assert!(n.raise("k".into(), many, t).is_err());

        // Four a second; the fifth is refused, and one a second later is accepted.
        for i in 0..MAX_PER_SECOND {
            n.raise(format!("r{i}"), note("x"), t).unwrap();
        }
        assert!(n.raise("late".into(), note("x"), t).is_err());
        n.raise("late".into(), note("x"), t + Duration::from_millis(1100))
            .unwrap();

        // Live count: a key already live may be raised again, a 17th may not.
        let mut n = Notifications::default();
        let mut at = t;
        for i in 0..MAX_LIVE {
            at += Duration::from_millis(300);
            n.raise(format!("k{i}"), note("x"), at).unwrap();
        }
        at += Duration::from_millis(300);
        assert!(n.raise("one-more".into(), note("x"), at).is_err());
        at += Duration::from_millis(300);
        n.raise("k0".into(), note("again"), at).unwrap();
    }

    #[test]
    fn events_reach_the_guest_once_and_only_for_live_keys() {
        let mut n = Notifications::default();
        let t = Instant::now();
        n.raise("a".into(), note("x"), t).unwrap();
        assert!(n.deliver_action("nope".into(), "retry".into()).is_err());
        n.deliver_action("a".into(), "retry".into()).unwrap();
        n.deliver_dismissed("a".into()).unwrap();
        assert!(n.has_events());
        let events = n.poll();
        assert_eq!(events.len(), 2);
        assert!(matches!(&events[1], Event::Dismissed(key) if key == "a"));
        assert!(!n.has_events());
        assert!(
            n.deliver_action("a".into(), "retry".into()).is_err(),
            "dismissed means no longer live"
        );
    }

    #[test]
    fn the_event_queue_is_bounded() {
        let mut n = Notifications::default();
        for i in 0..MAX_QUEUE {
            n.deliver_dismissed(format!("k{i}")).unwrap();
        }
        assert!(n.deliver_dismissed("more".into()).is_err());
    }
}
