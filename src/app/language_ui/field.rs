//! Editing of the one-line filter a list over the code has: where the caret is,
//! what is selected, and what each key does to the text. The text itself stays
//! in the list; these functions take it as an argument so they can be tested
//! without any window.
use std::ops::Range;

/// Where the caret is, and the other end of the selection when there is one.
/// Offsets are bytes on character boundaries of the text they belong to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    pub cursor: usize,
    pub anchor: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

/// A key that changes the caret or the text without bringing new text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Backspace { word: bool },
    Delete { word: bool },
    Move { motion: Motion, extend: bool },
    SelectAll,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn previous(text: &str, at: usize) -> usize {
    text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn next(text: &str, at: usize) -> usize {
    text[at..]
        .chars()
        .next()
        .map_or(text.len(), |c| at + c.len_utf8())
}

/// The start of the word before `at`, skipping separators first.
fn word_start(text: &str, mut at: usize) -> usize {
    while at > 0 && text[..at].chars().next_back().is_some_and(|c| !is_word(c)) {
        at = previous(text, at);
    }
    while at > 0 && text[..at].chars().next_back().is_some_and(is_word) {
        at = previous(text, at);
    }
    at
}

/// The end of the word after `at`, skipping separators first.
fn word_end(text: &str, mut at: usize) -> usize {
    while at < text.len() && text[at..].chars().next().is_some_and(|c| !is_word(c)) {
        at = next(text, at);
    }
    while at < text.len() && text[at..].chars().next().is_some_and(is_word) {
        at = next(text, at);
    }
    at
}

/// `text` as one line: breaks and other control characters become a space or go.
pub fn one_line(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

impl Caret {
    pub fn at_end(text: &str) -> Self {
        Self {
            cursor: text.len(),
            anchor: None,
        }
    }

    /// Keeps the caret inside `text` after the text was replaced from outside.
    pub fn clamp(&mut self, text: &str) {
        let fit = |at: usize| {
            let mut at = at.min(text.len());
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        let [cursor, anchor] = [Some(self.cursor), self.anchor].map(|at| at.map(fit));
        self.cursor = cursor.unwrap_or(self.cursor);
        self.anchor = anchor.filter(|anchor| *anchor != self.cursor);
    }

    /// The selected bytes, if any.
    pub fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor?;
        Some(anchor.min(self.cursor)..anchor.max(self.cursor)).filter(|range| !range.is_empty())
    }

    pub fn selected<'a>(&self, text: &'a str) -> Option<&'a str> {
        self.selection().map(|range| &text[range])
    }

    fn collapse(&mut self, at: usize) {
        self.cursor = at;
        self.anchor = None;
    }

    /// Removes the selection and puts the caret where it was.
    fn delete_selection(&mut self, text: &mut String) -> bool {
        let Some(range) = self.selection() else {
            return false;
        };
        text.replace_range(range.clone(), "");
        self.collapse(range.start);
        true
    }

    /// Types `typed` over the selection, or at the caret.
    pub fn insert(&mut self, text: &mut String, typed: &str) {
        self.clamp(text);
        self.delete_selection(text);
        text.insert_str(self.cursor, typed);
        self.collapse(self.cursor + typed.len());
    }

    /// Removes the selection, or what one Backspace removes. Returns whether the
    /// text changed.
    pub fn backspace(&mut self, text: &mut String, word: bool) -> bool {
        self.clamp(text);
        if self.delete_selection(text) {
            return true;
        }
        let start = if word {
            word_start(text, self.cursor)
        } else {
            previous(text, self.cursor)
        };
        if start == self.cursor {
            return false;
        }
        text.replace_range(start..self.cursor, "");
        self.collapse(start);
        true
    }

    /// Removes the selection, or what one Delete removes.
    pub fn delete(&mut self, text: &mut String, word: bool) -> bool {
        self.clamp(text);
        if self.delete_selection(text) {
            return true;
        }
        let end = if word {
            word_end(text, self.cursor)
        } else {
            next(text, self.cursor)
        };
        if end == self.cursor {
            return false;
        }
        text.replace_range(self.cursor..end, "");
        true
    }

    /// Moves the caret; with `extend` the selection grows from where it started.
    pub fn go(&mut self, text: &str, motion: Motion, extend: bool) {
        self.clamp(text);
        let selection = self.selection();
        let target = match (motion, selection.as_ref(), extend) {
            // Left and Right with a selection end it at that side.
            (Motion::Left, Some(range), false) => range.start,
            (Motion::Right, Some(range), false) => range.end,
            (Motion::Left, ..) => previous(text, self.cursor),
            (Motion::Right, ..) => next(text, self.cursor),
            (Motion::WordLeft, ..) => word_start(text, self.cursor),
            (Motion::WordRight, ..) => word_end(text, self.cursor),
            (Motion::Home, ..) => 0,
            (Motion::End, ..) => text.len(),
        };
        if extend {
            let anchor = self.anchor.unwrap_or(self.cursor);
            self.cursor = target;
            self.anchor = Some(anchor).filter(|anchor| *anchor != target);
        } else {
            self.collapse(target);
        }
    }

    pub fn select_all(&mut self, text: &str) {
        self.cursor = text.len();
        self.anchor = (!text.is_empty()).then_some(0);
    }

    /// Does `edit`. Returns whether the text changed.
    pub fn apply(&mut self, text: &mut String, edit: Edit) -> bool {
        match edit {
            Edit::Backspace { word } => self.backspace(text, word),
            Edit::Delete { word } => self.delete(text, word),
            Edit::Move { motion, extend } => {
                self.go(text, motion, extend);
                false
            }
            Edit::SelectAll => {
                self.select_all(text);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caret(text: &str, cursor: usize) -> Caret {
        let mut caret = Caret {
            cursor,
            anchor: None,
        };
        caret.clamp(text);
        caret
    }

    #[test]
    fn typing_goes_at_the_caret_and_replaces_the_selection() {
        let mut text = "abcd".to_owned();
        let mut c = caret(&text, 2);
        c.insert(&mut text, "XY");
        assert_eq!((text.as_str(), c.cursor), ("abXYcd", 4));
        c.select_all(&text);
        c.insert(&mut text, "z");
        assert_eq!((text.as_str(), c.cursor, c.anchor), ("z", 1, None));
    }

    #[test]
    fn backspace_and_delete_remove_one_character_or_the_selection() {
        let mut text = "变量ab".to_owned();
        let mut c = Caret::at_end(&text);
        assert!(c.backspace(&mut text, false));
        assert_eq!(text, "变量a");
        c.go(&text, Motion::Home, false);
        assert!(c.delete(&mut text, false));
        assert_eq!(text, "量a", "a whole character, not a byte");
        assert!(!caret("", 0).backspace(&mut String::new(), false));
        c.select_all(&text);
        assert!(c.backspace(&mut text, false));
        assert_eq!(text, "");
    }

    #[test]
    fn words_are_skipped_by_motion_and_deletion() {
        let mut text = "foo_bar  baz".to_owned();
        let mut c = Caret::at_end(&text);
        c.go(&text, Motion::WordLeft, false);
        assert_eq!(c.cursor, 9);
        c.go(&text, Motion::WordLeft, false);
        assert_eq!(c.cursor, 0, "foo_bar is one word");
        c.go(&text, Motion::WordRight, false);
        assert_eq!(c.cursor, 7);
        assert!(c.backspace(&mut text, true));
        assert_eq!(text, "  baz");
        c.go(&text, Motion::Home, false);
        assert!(c.delete(&mut text, true));
        assert_eq!(text, "");
    }

    #[test]
    fn extending_grows_the_selection_and_plain_moves_end_it() {
        let text = "hello";
        let mut c = caret(text, 2);
        c.go(text, Motion::Right, true);
        c.go(text, Motion::Right, true);
        assert_eq!(c.selection(), Some(2..4));
        c.go(text, Motion::Left, true);
        assert_eq!(c.selection(), Some(2..3));
        c.go(text, Motion::Left, true);
        c.go(text, Motion::Left, true);
        assert_eq!(c.selection(), Some(1..2), "past the anchor it flips sides");
        c.go(text, Motion::Right, false);
        assert_eq!((c.cursor, c.anchor), (2, None), "ends at the right edge");
        c.go(text, Motion::End, true);
        assert_eq!(c.selection(), Some(2..5));
        c.go(text, Motion::Left, false);
        assert_eq!(c.cursor, 2, "ends at the left edge");
    }

    #[test]
    fn a_caret_outside_the_text_is_pulled_back_to_a_boundary() {
        let mut c = Caret {
            cursor: 99,
            anchor: Some(1),
        };
        c.clamp("变量");
        assert_eq!(c.cursor, "变量".len());
        assert_eq!(c.anchor, Some(0), "inside a character: back to its start");
        assert_eq!(c.selected("变量"), Some("变量"));
    }

    #[test]
    fn pasted_text_becomes_one_line() {
        assert_eq!(one_line("a\r\nb\tc\u{7}"), "a  b c");
    }
}
