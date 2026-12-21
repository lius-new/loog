//! The selection of the focused document (`loog:editor/selection`): changes the
//! application reports, a generation for each distinct selection, and leases on generations
//! that make a stale edit refusable.

use std::collections::VecDeque;

use crate::bindings::loog::editor::selection::{Caret, Event, Range, State};
use crate::host_state::host_error;
use crate::{ErrorKind, HostError};

/// Events waiting for the guest to read them.
const MAX_QUEUE: usize = 16;
/// Most carets one state carries.
pub const MAX_CARETS: usize = 256;
/// Most leases held at once.
const MAX_LEASES: usize = 8;

#[derive(Default)]
pub(super) struct Selections {
    current: Option<State>,
    generation: u64,
    leases: VecDeque<u64>,
    events: VecDeque<Event>,
}

impl Selections {
    /// The application reports the focused text document and its selections `(start, end,
    /// reversed)`. A report that changes nothing is ignored; one that does moves the
    /// generation on.
    pub fn observe(&mut self, document: Option<u64>, mut carets: Vec<(u64, u64, bool)>) {
        carets.truncate(MAX_CARETS);
        let state = document.map(|document| State {
            document,
            generation: 0,
            selections: carets
                .into_iter()
                .map(|(start, end, reversed)| Caret {
                    range: Range {
                        start: start.min(end),
                        end: end.max(start),
                    },
                    reversed,
                })
                .collect(),
        });
        let previous = self.current.as_ref().map(|state| state.document);
        let moved_document = previous != state.as_ref().map(|state| state.document);
        let same = match (&self.current, &state) {
            (Some(old), Some(new)) => {
                old.document == new.document
                    && old.selections.len() == new.selections.len()
                    && old.selections.iter().zip(&new.selections).all(|(a, b)| {
                        a.range.start == b.range.start
                            && a.range.end == b.range.end
                            && a.reversed == b.reversed
                    })
            }
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.generation += 1;
        let state = state.map(|mut state| {
            state.generation = self.generation;
            state
        });
        if moved_document {
            self.push(Event::Focused(state.as_ref().map(|state| state.document)));
        }
        if let Some(state) = &state {
            // Only the latest selection matters to a guest that has not read the last one.
            self.events
                .retain(|event| !matches!(event, Event::Changed(_)));
            self.push(Event::Changed(state.clone()));
        }
        self.current = state;
    }

    fn push(&mut self, event: Event) {
        if self.events.len() >= MAX_QUEUE {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    pub fn acquire(&mut self) -> Option<u64> {
        let generation = self.current.as_ref()?.generation;
        if !self.leases.contains(&generation) {
            if self.leases.len() >= MAX_LEASES {
                self.leases.pop_front();
            }
            self.leases.push_back(generation);
        }
        Some(generation)
    }

    pub fn release(&mut self, token: u64) {
        self.leases.retain(|lease| *lease != token);
    }

    /// Check the precondition of an edit. A token this extension leased must still be the
    /// current generation; anything else is not ours to judge.
    pub fn check(&self, precondition: Option<u64>) -> Result<(), HostError> {
        // COMPAT(selection-precondition-opaque): Before `loog:editor/selection` the
        // precondition was an opaque number nothing validated, and guests pass such
        // numbers. A number that was never leased keeps passing through unchecked. Retire
        // this when the original `selection-precondition` field is retired with the base
        // ABI; no removal version is scheduled.
        let Some(token) = precondition.filter(|token| self.leases.contains(token)) else {
            return Ok(());
        };
        match &self.current {
            Some(state) if state.generation == token => Ok(()),
            _ => Err(host_error(
                ErrorKind::StaleSnapshot,
                "the selection changed since it was leased",
            )),
        }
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

    fn read(selections: &mut Selections) -> Vec<Event> {
        selections.poll()
    }

    #[test]
    fn a_change_moves_the_generation_on_and_an_unchanged_report_is_ignored() {
        let mut selections = Selections::default();
        selections.observe(Some(7), vec![(0, 0, false)]);
        selections.observe(Some(7), vec![(0, 0, false)]);
        selections.observe(Some(7), vec![(2, 5, true)]);
        let events = read(&mut selections);
        // One focus, then only the latest selection of the two unread changes.
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(matches!(&events[0], Event::Focused(Some(7))));
        assert!(matches!(&events[1], Event::Changed(s)
            if s.generation == 2 && s.selections[0].range.end == 5 && s.selections[0].reversed));
        selections.observe(Some(7), vec![(2, 5, true)]);
        assert!(!selections.has_events());
    }

    #[test]
    fn focus_leaving_every_text_document_is_told_and_its_selection_is_dropped() {
        let mut selections = Selections::default();
        selections.observe(Some(1), vec![(0, 0, false)]);
        read(&mut selections);
        selections.observe(None, vec![]);
        let events = read(&mut selections);
        assert!(matches!(&events[..], [Event::Focused(None)]));
        assert!(selections.acquire().is_none());
    }

    #[test]
    fn an_edit_with_a_stale_lease_is_refused_a_current_or_released_or_foreign_one_is_not() {
        let mut selections = Selections::default();
        selections.observe(Some(1), vec![(0, 0, false)]);
        let token = selections.acquire().unwrap();
        assert!(selections.check(Some(token)).is_ok());
        selections.observe(Some(1), vec![(3, 3, false)]);
        let error = selections.check(Some(token)).unwrap_err();
        assert_eq!(format!("{:?}", error.kind), "ErrorKind::StaleSnapshot");
        assert!(selections.check(None).is_ok());
        assert!(
            selections.check(Some(99)).is_ok(),
            "never leased: not judged"
        );
        selections.release(token);
        assert!(
            selections.check(Some(token)).is_ok(),
            "a released lease is not judged"
        );
    }

    #[test]
    fn leases_are_bounded_and_the_oldest_is_dropped() {
        let mut selections = Selections::default();
        let mut tokens = Vec::new();
        for offset in 0..(MAX_LEASES as u64 + 1) {
            selections.observe(Some(1), vec![(offset, offset, false)]);
            tokens.push(selections.acquire().unwrap());
        }
        assert_eq!(selections.leases.len(), MAX_LEASES);
        assert!(!selections.leases.contains(&tokens[0]));
    }
}
