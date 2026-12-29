//! The places a jump left from, walked by the back and forward commands.

use std::path::PathBuf;

/// Positions kept for going back.
const MAX: usize = 100;

/// A place by line and byte column, so an edit elsewhere in the file does not
/// leave it pointing into the middle of something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) path: PathBuf,
    pub(crate) line: usize,
    pub(crate) column: usize,
}

#[derive(Default)]
pub(crate) struct History {
    back: Vec<Mark>,
    forward: Vec<Mark>,
}

impl History {
    /// Remembers a place to come back to. Going somewhere new forgets what was ahead.
    pub(crate) fn visit(&mut self, mark: Mark) {
        self.forward.clear();
        if self.back.last() != Some(&mark) {
            self.back.push(mark);
            if self.back.len() > MAX {
                self.back.remove(0);
            }
        }
    }

    /// The place to go back to, given where the person is now.
    pub(crate) fn back(&mut self, here: Mark) -> Option<Mark> {
        step(&mut self.back, &mut self.forward, here)
    }

    pub(crate) fn forward(&mut self, here: Mark) -> Option<Mark> {
        step(&mut self.forward, &mut self.back, here)
    }
}

fn step(from: &mut Vec<Mark>, to: &mut Vec<Mark>, here: Mark) -> Option<Mark> {
    let mark = loop {
        let mark = from.pop()?;
        if mark != here {
            break mark;
        }
    };
    if to.last() != Some(&here) {
        to.push(here);
    }
    Some(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(line: usize) -> Mark {
        Mark {
            path: "a".into(),
            line,
            column: 0,
        }
    }

    #[test]
    fn going_back_and_forward_walks_the_places_visited() {
        let mut history = History::default();
        history.visit(mark(1));
        history.visit(mark(2));
        assert_eq!(history.back(mark(3)), Some(mark(2)));
        assert_eq!(history.back(mark(2)), Some(mark(1)));
        assert_eq!(history.back(mark(1)), None);
        assert_eq!(history.forward(mark(1)), Some(mark(2)));
        assert_eq!(history.forward(mark(2)), Some(mark(3)));
        history.visit(mark(9));
        assert_eq!(history.forward(mark(9)), None);
    }
}
