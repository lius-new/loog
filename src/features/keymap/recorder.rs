//! Collects the keystrokes a person presses to name a binding.
//!
//! One keystroke is a chord. A second one pressed soon after joins the first
//! into a sequence (`Ctrl+K Ctrl+S`); a later one starts again.

use std::time::{Duration, Instant};

use super::keystroke::Keystroke;

/// How long after a keystroke the next one still continues the sequence.
pub const SEQUENCE_WINDOW: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Default)]
pub struct Recorder {
    keys: Vec<Keystroke>,
    last: Option<Instant>,
}

impl Recorder {
    pub fn push(&mut self, key: Keystroke, now: Instant) {
        let continues = self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) <= SEQUENCE_WINDOW);
        if !continues {
            self.keys.clear();
        }
        self.keys.push(key);
        self.last = Some(now);
    }

    pub fn keys(&self) -> &[Keystroke] {
        &self.keys
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.last = None;
    }

    /// The keystrokes as the page shows them, e.g. `Ctrl+K Ctrl+S`.
    pub fn label(&self) -> String {
        Keystroke::sequence_label(&self.keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> Keystroke {
        Keystroke::parse(text).unwrap()
    }

    #[test]
    fn a_quick_second_keystroke_makes_a_sequence() {
        let start = Instant::now();
        let mut recorder = Recorder::default();
        recorder.push(key("ctrl-k"), start);
        recorder.push(key("ctrl-s"), start + Duration::from_millis(400));
        assert_eq!(recorder.keys().len(), 2);
    }

    #[test]
    fn a_late_keystroke_starts_over() {
        let start = Instant::now();
        let mut recorder = Recorder::default();
        recorder.push(key("ctrl-k"), start);
        recorder.push(
            key("ctrl-s"),
            start + SEQUENCE_WINDOW + Duration::from_millis(1),
        );
        assert_eq!(recorder.keys(), [key("ctrl-s")]);
    }
}
