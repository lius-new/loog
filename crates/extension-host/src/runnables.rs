//! Items an extension offers to run (`loog:tasks/runnables`): the sets it published, waiting
//! for the application to take them, and the choices waiting for the guest to poll.

use std::collections::VecDeque;

use crate::bindings::loog::tasks::runnables::{Chosen, Event, Runnable};

/// Most items in one set.
pub const MAX_ITEMS: usize = 1000;
/// Choices waiting for the guest.
const MAX_QUEUE: usize = 16;

/// A set the guest replaced, or took off the list when `items` is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnableChange {
    pub set: String,
    pub items: Option<Vec<RunnableItem>>,
}

/// One item, as the application shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnableItem {
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
    pub group: Vec<String>,
    pub kind: String,
}

#[derive(Default)]
pub(super) struct Runnables {
    changes: Vec<RunnableChange>,
    events: VecDeque<Event>,
}

fn check(item: &Runnable) -> Result<(), String> {
    let chars = |text: &str| text.chars().count();
    if item.id.is_empty() || item.id.len() > 128 {
        return Err("an item id is 1 to 128 bytes".to_owned());
    }
    if !(1..=120).contains(&chars(&item.label)) || item.label.chars().any(char::is_control) {
        return Err(format!(
            "{}: a label is 1 to 120 characters on one line",
            item.id
        ));
    }
    if item
        .detail
        .as_deref()
        .is_some_and(|d| chars(d) > 200 || d.chars().any(char::is_control))
    {
        return Err(format!(
            "{}: a detail is at most 200 characters on one line",
            item.id
        ));
    }
    if item.group.len() > 4
        || item
            .group
            .iter()
            .any(|name| name.is_empty() || chars(name) > 60 || name.chars().any(char::is_control))
    {
        return Err(format!(
            "{}: a group is at most 4 names of 1 to 60 characters",
            item.id
        ));
    }
    if chars(&item.kind) > 40 || item.kind.chars().any(char::is_control) {
        return Err(format!("{}: a kind is at most 40 characters", item.id));
    }
    Ok(())
}

impl Runnables {
    pub fn publish(&mut self, set: String, items: Vec<Runnable>) -> Result<(), String> {
        if items.len() > MAX_ITEMS {
            return Err(format!("a set has at most {MAX_ITEMS} items"));
        }
        let mut seen = std::collections::HashSet::new();
        for item in &items {
            check(item)?;
            if !seen.insert(item.id.as_str()) {
                return Err(format!("{}: the id is used twice", item.id));
            }
        }
        let items = items
            .into_iter()
            .map(|item| RunnableItem {
                id: item.id,
                label: item.label,
                detail: item.detail,
                group: item.group,
                kind: item.kind,
            })
            .collect();
        self.push(RunnableChange {
            set,
            items: Some(items),
        });
        Ok(())
    }

    pub fn withdraw(&mut self, set: String) {
        self.push(RunnableChange { set, items: None });
    }

    /// Only the last change of a set matters.
    fn push(&mut self, change: RunnableChange) {
        self.changes.retain(|known| known.set != change.set);
        self.changes.push(change);
    }

    pub fn take_changes(&mut self) -> Vec<RunnableChange> {
        std::mem::take(&mut self.changes)
    }

    pub fn choose(&mut self, set: String, id: String) {
        if self.events.len() >= MAX_QUEUE {
            self.events.pop_front();
        }
        self.events.push_back(Event::Run(Chosen { set, id }));
    }

    pub fn poll(&mut self) -> Vec<Event> {
        self.events.drain(..).collect()
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, label: &str) -> Runnable {
        Runnable {
            id: id.into(),
            label: label.into(),
            detail: None,
            group: vec![],
            kind: "test".into(),
        }
    }

    #[test]
    fn a_set_is_replaced_whole_and_bad_items_change_nothing() {
        let mut runnables = Runnables::default();
        runnables
            .publish("a.b.s".into(), vec![item("1", "One")])
            .unwrap();
        runnables
            .publish("a.b.s".into(), vec![item("1", "One"), item("2", "Two")])
            .unwrap();
        runnables
            .publish("a.b.t".into(), vec![item("x", "X")])
            .unwrap();
        runnables.withdraw("a.b.t".into());
        let changes = runnables.take_changes();
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert_eq!(changes[0].items.as_ref().unwrap().len(), 2);
        assert_eq!(
            changes[1],
            RunnableChange {
                set: "a.b.t".into(),
                items: None
            }
        );

        for bad in [
            vec![item("", "x")],
            vec![item("1", "")],
            vec![item("1", "two\nlines")],
            vec![item("1", "a"), item("1", "b")],
            vec![Runnable {
                group: vec!["a".into(); 5],
                ..item("1", "a")
            }],
            vec![Runnable {
                kind: "k".repeat(41),
                ..item("1", "a")
            }],
        ] {
            assert!(runnables.publish("a.b.s".into(), bad).is_err());
        }
        assert!(runnables.take_changes().is_empty());
        let many = (0..=MAX_ITEMS).map(|n| item(&n.to_string(), "x")).collect();
        assert!(runnables.publish("a.b.s".into(), many).is_err());
    }

    #[test]
    fn choices_wait_for_the_guest() {
        let mut runnables = Runnables::default();
        runnables.choose("a.b.s".into(), "1".into());
        assert!(runnables.has_events());
        assert_eq!(runnables.poll().len(), 1);
        assert!(!runnables.has_events());
    }
}
