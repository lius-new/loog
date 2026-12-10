//! The notification center's data and rules; see `docs/architecture/notifications.md`.
//!
//! Plain data with no UI, framework or Output dependency. Time is passed in by the
//! caller as milliseconds so the rules stay deterministic.

use crate::domain::action::{ActionRef, clip};

pub const MAX_TITLE: usize = 120;
pub const MAX_SUMMARY: usize = 400;
pub const MAX_DETAILS: usize = 8 * 1024;
pub const MAX_ACTIONS: usize = 4;
pub const MAX_HISTORY: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Percent(u8),
    Indeterminate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadState {
    Unread,
    Read,
}

/// What a raiser hands over.
#[derive(Clone, Debug)]
pub struct Raise {
    /// Who raised it: `"app"` or an extension id. Keys and folding are per owner.
    pub owner: String,
    pub key: Option<String>,
    pub severity: Severity,
    pub source: String,
    pub title: String,
    pub summary: String,
    pub details: String,
    pub actions: Vec<ActionRef>,
    pub progress: Option<Progress>,
}

impl Raise {
    pub fn new(
        owner: impl Into<String>,
        source: impl Into<String>,
        severity: Severity,
        title: impl Into<String>,
    ) -> Self {
        Self {
            owner: owner.into(),
            key: None,
            severity,
            source: source.into(),
            title: title.into(),
            summary: String::new(),
            details: String::new(),
            actions: Vec::new(),
            progress: None,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn summary(mut self, text: impl Into<String>) -> Self {
        self.summary = text.into();
        self
    }

    pub fn details(mut self, text: impl Into<String>) -> Self {
        self.details = text.into();
        self
    }

    pub fn action(mut self, action: ActionRef) -> Self {
        self.actions.push(action);
        self
    }

    pub fn progress(mut self, progress: Progress) -> Self {
        self.progress = Some(progress);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: u64,
    pub owner: String,
    pub key: Option<String>,
    pub severity: Severity,
    pub source: String,
    pub title: String,
    pub summary: String,
    pub details: String,
    pub actions: Vec<ActionRef>,
    pub progress: Option<Progress>,
    pub count: u32,
    pub created: u64,
    pub last: u64,
    pub state: ReadState,
}

impl Notification {
    /// It has something to answer: an action or progress.
    pub fn needs_answer(&self) -> bool {
        !self.actions.is_empty() || self.progress.is_some()
    }

    fn same_cause(&self, raise: &Raise) -> bool {
        if self.owner != raise.owner {
            return false;
        }
        match (&self.key, &raise.key) {
            (Some(a), Some(b)) => a == b,
            (None, None) => {
                self.severity == raise.severity && self.title == clip_title(&raise.title)
            }
            _ => false,
        }
    }
}

fn clip_title(title: &str) -> String {
    clip(title, MAX_TITLE)
}

/// All notifications of the session, newest first.
#[derive(Clone, Debug, Default)]
pub struct NotificationCenter {
    items: Vec<Notification>,
    next_id: u64,
}

impl NotificationCenter {
    /// Raises a notification and returns its id: a new one, or the one it folded into.
    pub fn raise(&mut self, raise: Raise, now: u64) -> u64 {
        let actions: Vec<ActionRef> = raise.actions.iter().take(MAX_ACTIONS).cloned().collect();
        let existing = self.items.iter().position(|n| n.same_cause(&raise));
        let id = match existing {
            Some(at) => {
                let item = &mut self.items[at];
                let updated = raise.progress.is_some()
                    || item.progress.is_some()
                    || item.severity != raise.severity;
                item.severity = raise.severity;
                item.source = raise.source.clone();
                item.summary = clip(&raise.summary, MAX_SUMMARY);
                item.details = clip(&raise.details, MAX_DETAILS);
                item.actions = actions;
                item.progress = raise.progress;
                item.last = now;
                let id = item.id;
                if !updated {
                    // A repeat: it happened again, so it is new again and first in order.
                    item.count = item.count.saturating_add(1);
                    item.state = ReadState::Unread;
                    let item = self.items.remove(at);
                    self.items.insert(0, item);
                }
                id
            }
            None => {
                let id = self.next_id;
                self.next_id += 1;
                self.items.insert(
                    0,
                    Notification {
                        id,
                        owner: raise.owner,
                        key: raise.key,
                        severity: raise.severity,
                        source: raise.source,
                        title: clip_title(&raise.title),
                        summary: clip(&raise.summary, MAX_SUMMARY),
                        details: clip(&raise.details, MAX_DETAILS),
                        actions,
                        progress: raise.progress,
                        count: 1,
                        created: now,
                        last: now,
                        state: ReadState::Unread,
                    },
                );
                id
            }
        };
        self.trim();
        id
    }

    /// Informational and read items leave first, oldest first; one that needs an
    /// answer is never dropped to make room.
    fn trim(&mut self) {
        while self.items.len() > MAX_HISTORY {
            let Some(at) = self.items.iter().rposition(|n| !n.needs_answer()) else {
                break;
            };
            self.items.remove(at);
        }
    }

    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|n| n.id != id);
        self.items.len() != before
    }

    /// The raiser's own removal of a notification whose cause went away.
    pub fn withdraw(&mut self, owner: &str, key: &str) -> bool {
        let before = self.items.len();
        self.items
            .retain(|n| !(n.owner == owner && n.key.as_deref() == Some(key)));
        self.items.len() != before
    }

    /// Replaces a notification's actions, bounded like any raise.
    pub fn set_actions(&mut self, id: u64, actions: Vec<ActionRef>) {
        if let Some(n) = self.items.iter_mut().find(|n| n.id == id) {
            n.actions = actions.into_iter().take(MAX_ACTIONS).collect();
        }
    }

    pub fn mark_read(&mut self, id: u64) {
        if let Some(n) = self.items.iter_mut().find(|n| n.id == id) {
            n.state = ReadState::Read;
        }
    }

    pub fn get(&self, id: u64) -> Option<&Notification> {
        self.items.iter().find(|n| n.id == id)
    }

    /// Every notification, newest first.
    pub fn all(&self) -> &[Notification] {
        &self.items
    }

    /// What the attention line walks through, in the same order.
    pub fn attention(&self) -> impl Iterator<Item = &Notification> {
        self.items.iter().filter(|n| n.needs_answer())
    }

    pub fn unread_count(&self) -> usize {
        self.items
            .iter()
            .filter(|n| n.state == ReadState::Unread)
            .count()
    }

    pub fn has_unread_error(&self) -> bool {
        self.items
            .iter()
            .any(|n| n.state == ReadState::Unread && n.severity == Severity::Error)
    }
}

#[cfg(test)]
mod tests {
    use crate::domain::notification_center::*;

    fn failure(title: &str) -> Raise {
        Raise::new("app", "Git", Severity::Error, title)
    }

    fn retry() -> ActionRef {
        ActionRef::new("notification::retry", "Retry").default_action()
    }

    #[test]
    fn newest_comes_first_regardless_of_severity() {
        let mut c = NotificationCenter::default();
        c.raise(failure("old error"), 1);
        c.raise(Raise::new("app", "Git", Severity::Info, "newer info"), 2);
        let titles: Vec<_> = c.all().iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, ["newer info", "old error"]);
    }

    #[test]
    fn a_repeat_folds_counts_and_moves_to_the_front() {
        let mut c = NotificationCenter::default();
        let first = c.raise(failure("Pull failed").summary("a"), 1);
        c.raise(failure("Other"), 2);
        let again = c.raise(failure("Pull failed").summary("b"), 3);
        assert_eq!(first, again);
        assert_eq!(c.all().len(), 2);
        let n = &c.all()[0];
        assert_eq!((n.id, n.count, n.created, n.last), (first, 2, 1, 3));
        assert_eq!(n.summary, "b");
    }

    #[test]
    fn a_different_title_or_owner_does_not_fold() {
        let mut c = NotificationCenter::default();
        c.raise(failure("Pull failed"), 1);
        c.raise(failure("Push failed"), 2);
        c.raise(
            Raise::new("ext.a", "Git", Severity::Error, "Pull failed"),
            3,
        );
        assert_eq!(c.all().len(), 3);
    }

    #[test]
    fn a_key_keeps_two_causes_with_one_title_apart() {
        let mut c = NotificationCenter::default();
        c.raise(failure("Pull failed").key("repo:a"), 1);
        c.raise(failure("Pull failed").key("repo:b"), 2);
        assert_eq!(c.all().len(), 2);
        c.raise(failure("Pull failed").key("repo:a"), 3);
        assert_eq!(c.all().len(), 2);
        assert_eq!(c.all()[0].key.as_deref(), Some("repo:a"));
        assert_eq!(c.all()[0].count, 2);
    }

    #[test]
    fn a_repeat_of_a_read_notification_is_unread_again() {
        let mut c = NotificationCenter::default();
        let id = c.raise(failure("Pull failed"), 1);
        c.mark_read(id);
        assert_eq!(c.unread_count(), 0);
        c.raise(failure("Pull failed"), 2);
        assert_eq!(c.unread_count(), 1);
    }

    #[test]
    fn a_dismissed_notification_starts_over_at_one() {
        let mut c = NotificationCenter::default();
        let id = c.raise(failure("Pull failed"), 1);
        c.raise(failure("Pull failed"), 2);
        assert!(c.dismiss(id));
        let again = c.raise(failure("Pull failed"), 3);
        assert_ne!(id, again);
        assert_eq!(c.get(again).unwrap().count, 1);
    }

    #[test]
    fn progress_updates_replace_in_place_without_counting() {
        let mut c = NotificationCenter::default();
        let a = c.raise(
            Raise::new("app", "Git", Severity::Info, "Pulling")
                .key("pull")
                .progress(Progress::Percent(10)),
            1,
        );
        c.raise(Raise::new("app", "Git", Severity::Info, "Other"), 2);
        c.raise(
            Raise::new("app", "Git", Severity::Info, "Pulling")
                .key("pull")
                .progress(Progress::Percent(60)),
            3,
        );
        let n = c.get(a).unwrap();
        assert_eq!((n.count, n.progress), (1, Some(Progress::Percent(60))));
        // Position is kept: the other one is still first.
        assert_eq!(c.all()[0].title, "Other");
    }

    #[test]
    fn a_severity_change_under_a_key_replaces_without_counting() {
        let mut c = NotificationCenter::default();
        let a = c.raise(failure("Pull failed").key("pull"), 1);
        let b = c.raise(
            Raise::new("app", "Git", Severity::Success, "Pulled").key("pull"),
            2,
        );
        assert_eq!(a, b);
        let n = c.get(a).unwrap();
        assert_eq!((n.count, n.severity), (1, Severity::Success));
    }

    #[test]
    fn fields_are_bounded_and_extra_actions_dropped() {
        let mut c = NotificationCenter::default();
        let mut raise = failure(&"t".repeat(500)).details("d".repeat(MAX_DETAILS * 2));
        for i in 0..6 {
            raise = raise.action(ActionRef::new("a::b", format!("A{i}")));
        }
        let id = c.raise(raise, 1);
        let n = c.get(id).unwrap();
        assert!(n.title.len() <= MAX_TITLE);
        assert!(n.details.len() <= MAX_DETAILS);
        assert_eq!(n.actions.len(), MAX_ACTIONS);
    }

    #[test]
    fn only_notifications_with_an_action_or_progress_need_an_answer() {
        let mut c = NotificationCenter::default();
        c.raise(failure("plain"), 1);
        c.raise(failure("with action").action(retry()), 2);
        c.raise(
            Raise::new("app", "x", Severity::Info, "busy").progress(Progress::Indeterminate),
            3,
        );
        let titles: Vec<_> = c.attention().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, ["busy", "with action"]);
    }

    #[test]
    fn history_trimming_never_drops_one_that_needs_an_answer() {
        let mut c = NotificationCenter::default();
        c.raise(failure("keep me").action(retry()), 0);
        for i in 0..MAX_HISTORY + 20 {
            c.raise(failure(&format!("noise {i}")), i as u64 + 1);
        }
        assert_eq!(c.all().len(), MAX_HISTORY);
        assert!(c.all().iter().any(|n| n.title == "keep me"));
        // Oldest informational items left first.
        assert!(!c.all().iter().any(|n| n.title == "noise 0"));
    }

    #[test]
    fn nothing_that_needs_an_answer_is_dropped_even_over_the_limit() {
        let mut c = NotificationCenter::default();
        for i in 0..MAX_HISTORY + 5 {
            c.raise(failure(&format!("need {i}")).action(retry()), i as u64);
        }
        assert_eq!(c.all().len(), MAX_HISTORY + 5);
    }

    #[test]
    fn withdraw_is_scoped_to_the_owner() {
        let mut c = NotificationCenter::default();
        c.raise(failure("a").key("k"), 1);
        c.raise(Raise::new("ext.a", "A", Severity::Info, "b").key("k"), 2);
        assert!(!c.withdraw("ext.b", "k"));
        assert!(c.withdraw("ext.a", "k"));
        assert_eq!(c.all().len(), 1);
    }

    #[test]
    fn the_bell_shows_an_unread_error() {
        let mut c = NotificationCenter::default();
        let id = c.raise(failure("x"), 1);
        assert!(c.has_unread_error());
        c.mark_read(id);
        assert!(!c.has_unread_error());
    }
}
