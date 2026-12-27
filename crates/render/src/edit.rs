//! Editing text: the caret, the selection, and what keys and the pointer do to
//! them. Drawing it, and saying where in the text a point on screen is, are up
//! to the application.

use crate::input::{Key, Modifiers};
use std::ops::Range;

/// What a drag extends the selection by, set by the press that began it.
#[derive(Clone, Default, Debug)]
enum Grain {
    #[default]
    Character,
    /// The word a double click picked stays selected.
    Word(Range<usize>),
    All,
}

/// One change, as needed to take it back or make it again.
#[derive(Clone, Debug)]
struct Step {
    at: usize,
    removed: String,
    inserted: String,
    /// Anchor and caret before the change.
    before: (usize, usize),
}

/// How many changes can be taken back.
const HISTORY: usize = 200;

/// Offsets are in bytes and always fall between characters.
#[derive(Clone, Default, Debug)]
pub struct TextEdit {
    text: String,
    /// The end of the selection that stays put.
    anchor: usize,
    /// The end that moves; equal to `anchor` when nothing is selected.
    caret: usize,
    grain: Grain,
    undone: Vec<Step>,
    redoable: Vec<Step>,
    /// Set once the caret moves: the next change starts a new step.
    sealed: bool,
}

impl TextEdit {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Empty when nothing is selected.
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }

    /// Empties the field and returns what was in it.
    pub fn take(&mut self) -> String {
        let text = std::mem::take(&mut self.text);
        *self = TextEdit::default();
        text
    }

    /// Types or pastes `text` over the selection.
    pub fn insert(&mut self, text: &str) {
        self.replace(self.selection(), text, (self.anchor, self.caret));
    }

    fn replace(&mut self, range: Range<usize>, text: &str, before: (usize, usize)) {
        if range.is_empty() && text.is_empty() {
            return;
        }
        let removed = self.text[range.clone()].to_string();
        self.text.replace_range(range.clone(), text);
        self.caret = range.start + text.len();
        self.anchor = self.caret;
        self.redoable.clear();
        let sealed = std::mem::take(&mut self.sealed);
        if let Some(last) = self.undone.last_mut().filter(|_| !sealed) {
            // A run of typed letters, or of deletions, is taken back at once.
            let one = |s: &str| s.chars().count() == 1 && !s.starts_with(char::is_whitespace);
            if removed.is_empty() && last.removed.is_empty() && one(text) {
                // A new word starts a new step.
                if last.at + last.inserted.len() == range.start && !last.inserted.ends_with(char::is_whitespace) {
                    last.inserted.push_str(text);
                    return;
                }
            } else if text.is_empty() && last.inserted.is_empty() && one(&removed) {
                if range.end == last.at {
                    last.removed.insert_str(0, &removed);
                    last.at = range.start;
                    return;
                }
            }
        }
        if self.undone.len() == HISTORY {
            self.undone.remove(0);
        }
        self.undone.push(Step { at: range.start, removed, inserted: text.to_string(), before });
    }

    /// Returns `false` if there is nothing to take back.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undone.pop() else {
            return false;
        };
        self.text.replace_range(step.at..step.at + step.inserted.len(), &step.removed);
        (self.anchor, self.caret) = step.before;
        self.redoable.push(step);
        self.sealed = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redoable.pop() else {
            return false;
        };
        self.text.replace_range(step.at..step.at + step.removed.len(), &step.inserted);
        self.caret = step.at + step.inserted.len();
        self.anchor = self.caret;
        self.undone.push(step);
        self.sealed = true;
        true
    }

    /// Returns `false` if nothing was selected.
    pub fn delete_selection(&mut self) -> bool {
        let any = self.anchor != self.caret;
        self.insert("");
        any
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// Moving, deleting and selecting all, with shift to select and ctrl to go
    /// by words. Returns `true` if the key is one of those, whether or not it
    /// changed anything; other keys are left to the caller.
    pub fn key(&mut self, key: Key, mods: Modifiers) -> bool {
        // Alt, and AltGr with it, are not editing keys.
        if mods.alt {
            return false;
        }
        if key == Key::Char('A') && (mods.ctrl || mods.meta) {
            self.select_all();
            return true;
        }
        if let Key::Char(c @ ('Z' | 'Y')) = key {
            if mods.ctrl || mods.meta {
                if c == 'Y' || mods.shift {
                    self.redo();
                } else {
                    self.undo();
                }
                return true;
            }
        }
        if mods.meta {
            return false;
        }
        let forward = matches!(key, Key::Right | Key::Delete);
        let next = if mods.ctrl {
            self.word_step(self.caret, forward)
        } else {
            self.step(self.caret, forward)
        };
        match key {
            Key::Left | Key::Right => {
                let selection = self.selection();
                // A plain arrow lands on that side of what is selected.
                let to = match (selection.is_empty() || mods.shift || mods.ctrl, forward) {
                    (true, _) => next,
                    (false, true) => selection.end,
                    (false, false) => selection.start,
                };
                self.move_to(to, mods.shift);
            }
            Key::Home => self.move_to(0, mods.shift),
            Key::End => self.move_to(self.text.len(), mods.shift),
            Key::Backspace | Key::Delete => {
                if !self.delete_selection() {
                    let range = self.caret.min(next)..self.caret.max(next);
                    self.replace(range, "", (self.anchor, self.caret));
                }
            }
            _ => return false,
        }
        true
    }

    /// A press at offset `at`. One click puts the caret there, or with `extend`
    /// (shift) stretches the selection to it; two pick the word starting there;
    /// three pick everything.
    pub fn press(&mut self, at: usize, clicks: u8, extend: bool) {
        let at = self.boundary(at);
        self.grain = match clicks {
            0 | 1 => {
                self.move_to(at, extend);
                Grain::Character
            }
            2 => {
                let word = self.word_at(at);
                self.anchor = word.start;
                self.caret = word.end;
                Grain::Word(word)
            }
            _ => {
                self.select_all();
                Grain::All
            }
        };
    }

    /// The pointer moved to offset `at` with the button still down.
    pub fn drag(&mut self, at: usize) {
        let at = self.boundary(at);
        match self.grain.clone() {
            Grain::Character => self.caret = at,
            Grain::Word(first) if at < first.start => {
                self.anchor = first.end;
                self.caret = self.word_at(at).start;
            }
            Grain::Word(first) => {
                self.anchor = first.start;
                self.caret = self.word_at(at).end.max(first.end);
            }
            Grain::All => {}
        }
    }

    fn move_to(&mut self, to: usize, extend: bool) {
        self.sealed = true;
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }

    fn boundary(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// One character from `from`.
    fn step(&self, from: usize, forward: bool) -> usize {
        if forward {
            from + self.text[from..].chars().next().map_or(0, char::len_utf8)
        } else {
            from - self.text[..from].chars().next_back().map_or(0, char::len_utf8)
        }
    }

    /// How far the run of characters of one kind starting at `from` reaches.
    fn run(&self, mut from: usize, forward: bool, kind: Kind) -> usize {
        loop {
            let next = if forward {
                self.text[from..].chars().next()
            } else {
                self.text[..from].chars().next_back()
            };
            if next.map(Kind::of) != Some(kind) {
                return from;
            }
            from = self.step(from, forward);
        }
    }

    /// As Ctrl+arrow moves on Windows: forward to where the next word starts,
    /// back to where this one does.
    fn word_step(&self, from: usize, forward: bool) -> usize {
        if forward {
            let past = match self.text[from..].chars().next() {
                Some(c) => self.run(from, true, Kind::of(c)),
                None => from,
            };
            self.run(past, true, Kind::Space)
        } else {
            let from = self.run(from, false, Kind::Space);
            match self.text[..from].chars().next_back() {
                Some(c) => self.run(from, false, Kind::of(c)),
                None => from,
            }
        }
    }

    /// The word holding the character after `at`, or the last one.
    fn word_at(&self, at: usize) -> Range<usize> {
        let here = self.text[at..].chars().next();
        match here.or_else(|| self.text[..at].chars().next_back()) {
            Some(c) => self.run(at, false, Kind::of(c))..self.run(at, true, Kind::of(c)),
            None => 0..0,
        }
    }
}

/// Words are runs of one kind. There is no dictionary, so a run of Chinese
/// counts as one word.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Space,
    Word,
    Ideograph,
    Punctuation,
}

impl Kind {
    fn of(c: char) -> Kind {
        match c {
            _ if c.is_whitespace() => Kind::Space,
            // Kana, Chinese characters and Hangul.
            '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{ac00}'..='\u{d7af}'
            | '\u{f900}'..='\u{faff}'
            | '\u{20000}'..='\u{3ffff}' => Kind::Ideograph,
            _ if c.is_alphanumeric() || c == '_' => Kind::Word,
            _ => Kind::Punctuation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, meta: false };
    const SHIFT: Modifiers = Modifiers { shift: true, ..NONE };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };

    fn typed(text: &str) -> TextEdit {
        let mut edit = TextEdit::default();
        edit.insert(text);
        edit
    }

    #[test]
    fn typing_and_keys_act_on_the_selection() {
        let mut edit = typed("ab你𠮷");
        edit.key(Key::Left, SHIFT);
        edit.key(Key::Left, SHIFT);
        assert_eq!(edit.selected(), "你𠮷");
        edit.insert("c");
        assert_eq!((edit.text(), edit.caret()), ("abc", 3));
        edit.key(Key::Backspace, NONE);
        edit.key(Key::Home, NONE);
        edit.key(Key::Delete, NONE);
        assert_eq!(edit.text(), "b");
        edit.key(Key::Char('A'), CTRL);
        assert_eq!(edit.selected(), "b");
        edit.key(Key::Right, NONE);
        assert_eq!((edit.selection(), edit.caret()), (1..1, 1));
        assert!(!edit.key(Key::Enter, NONE));
        assert!(!edit.key(Key::Left, Modifiers { alt: true, ..CTRL }));
    }

    #[test]
    fn goal_b02_undo_and_redo_in_runs() {
        let mut edit = TextEdit::default();
        for c in "hi there".chars() {
            edit.insert(c.encode_utf8(&mut [0; 4]));
        }
        edit.key(Key::Backspace, NONE);
        edit.key(Key::Backspace, NONE);
        assert_eq!(edit.text(), "hi the");
        edit.key(Key::Char('Z'), CTRL);
        assert_eq!((edit.text(), edit.caret()), ("hi there", 8), "both deletions at once");
        edit.key(Key::Char('Z'), CTRL);
        assert_eq!(edit.text(), "hi ", "then the last word typed");
        edit.key(Key::Char('Y'), CTRL);
        assert_eq!(edit.text(), "hi there");
        edit.key(Key::Char('A'), CTRL);
        edit.insert("x");
        edit.key(Key::Char('Z'), CTRL);
        assert_eq!((edit.text(), edit.selected()), ("hi there", "hi there"));
        edit.key(Key::Char('Z'), Modifiers { shift: true, ..CTRL });
        assert_eq!(edit.text(), "x");
        edit.key(Key::Home, NONE);
        edit.insert("y");
        assert!(!edit.redo(), "a new change drops what was undone");
    }

    #[test]
    fn ctrl_moves_and_deletes_by_words() {
        let mut edit = typed("hello, 世界 foo_1");
        edit.key(Key::Left, CTRL);
        assert_eq!(&edit.text()[edit.caret()..], "foo_1");
        edit.key(Key::Left, CTRL);
        assert_eq!(&edit.text()[edit.caret()..], "世界 foo_1");
        edit.key(Key::Home, NONE);
        edit.key(Key::Right, CTRL);
        assert_eq!(&edit.text()[..edit.caret()], "hello");
        edit.key(Key::Delete, CTRL);
        assert_eq!(edit.text(), "hello世界 foo_1");
        edit.key(Key::End, NONE);
        edit.key(Key::Backspace, CTRL);
        assert_eq!(edit.text(), "hello世界 ");
    }

    #[test]
    fn clicks_and_drags_select() {
        let mut edit = typed("one two 三四");
        edit.press(1, 1, false);
        edit.drag(5);
        assert_eq!(edit.selected(), "ne t");
        edit.press(9, 1, true);
        assert_eq!(edit.selected(), "ne two ", "9 is inside a character, so before it");
        edit.press(11, 1, true);
        assert_eq!(edit.selected(), "ne two 三", "shift extends");
        edit.press(5, 2, false);
        assert_eq!(edit.selected(), "two");
        edit.drag(8);
        assert_eq!(edit.selected(), "two 三四");
        edit.drag(0);
        assert_eq!((edit.selected(), edit.caret()), ("one two", 0));
        edit.press(2, 3, false);
        edit.drag(0);
        assert_eq!(edit.selected(), "one two 三四");
        assert_eq!(edit.take(), "one two 三四");
        edit.press(7, 2, false);
        assert_eq!(edit.selection(), 0..0);
    }
}
