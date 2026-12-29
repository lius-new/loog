//! Writes to the focused document (`loog:editor/write`): requests waiting for the
//! application, and their outcomes waiting for the guest.

use std::collections::VecDeque;

use crate::bindings::loog::editor::write::{Action, Outcome, Request, Status};

/// Writes the application has not answered yet.
pub const MAX_PENDING: usize = 64;
pub const MAX_EDITS: usize = 256;
pub const MAX_SELECTIONS: usize = 256;
pub const MAX_HIGHLIGHTS: usize = 10_000;
const MAX_PATH: usize = 4096;
/// New text of one write, in bytes.
pub const MAX_TEXT: usize = 1 << 20;

#[derive(Default)]
pub(super) struct Writes {
    last: u64,
    unanswered: usize,
    requests: Vec<(u64, Request)>,
    outcomes: VecDeque<Outcome>,
}

impl Writes {
    pub fn submit(&mut self, request: Request) -> Result<u64, String> {
        if self.unanswered >= MAX_PENDING {
            return Err("too many writes are unanswered".into());
        }
        let too_large = match &request.action {
            Action::Change(change) => {
                let text: usize = change.edits.iter().map(|edit| edit.text.len()).sum();
                change.edits.len() > MAX_EDITS
                    || change.selections.len() > MAX_SELECTIONS
                    || text > MAX_TEXT
            }
            Action::Copy(text) => text.len() > MAX_TEXT,
            Action::Highlight(ranges) => ranges.len() > MAX_HIGHLIGHTS,
            Action::Open(place) => place.path.len() > MAX_PATH,
            Action::Undo
            | Action::Redo
            | Action::ReadClipboard
            | Action::Save
            | Action::SaveAll
            | Action::Close
            | Action::SaveAndClose
            | Action::DiscardAndClose => false,
        };
        if too_large {
            return Err("the write is too large".into());
        }
        self.last += 1;
        self.unanswered += 1;
        self.requests.push((self.last, request));
        Ok(self.last)
    }

    pub fn take_requests(&mut self) -> Vec<(u64, Request)> {
        std::mem::take(&mut self.requests)
    }

    pub fn answer(&mut self, ticket: u64, status: Status) {
        self.unanswered = self.unanswered.saturating_sub(1);
        self.outcomes.push_back(Outcome { ticket, status });
    }

    pub fn poll(&mut self) -> Vec<Outcome> {
        self.outcomes.drain(..).collect()
    }

    pub fn has_events(&self) -> bool {
        !self.outcomes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::loog::editor::write::{Applied, Change, Edit};
    use crate::bindings::loog::editor::selection::Range;

    fn request(action: Action) -> Request {
        Request { document: 1, lifecycle: 1, version: 0, action }
    }

    #[test]
    fn writes_are_bounded_until_the_application_answers() {
        let mut writes = Writes::default();
        let tickets: Vec<u64> = (0..MAX_PENDING)
            .map(|_| writes.submit(request(Action::Undo)).unwrap())
            .collect();
        assert_eq!(tickets[0], 1);
        assert!(writes.submit(request(Action::Undo)).is_err());
        assert_eq!(writes.take_requests().len(), MAX_PENDING);
        assert!(!writes.has_events());
        let applied = || Status::Applied(Applied { version: 3, selections: Vec::new(), rows: 0, top: 0, clipboard: None });
        writes.answer(1, applied());
        assert!(writes.has_events());
        assert_eq!(writes.poll().len(), 1);
        assert!(writes.submit(request(Action::Redo)).is_ok());

        let large = Edit { range: Range { start: 0, end: 0 }, text: "a".repeat(MAX_TEXT + 1) };
        let change = Change { edits: vec![large], selections: vec![], group: None, reveal: None };
        writes.answer(2, applied());
        assert!(writes.submit(request(Action::Change(change))).is_err());
    }
}
