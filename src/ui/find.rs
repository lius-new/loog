//! Looking for text in the document of the active pane.

use super::kit::Field;
use crate::domain::identity::FileId;
use crate::features::search::{Matcher, SearchSpec};
use std::ops::Range;
use std::sync::atomic::AtomicBool;

/// Past this many matches the count stops.
pub(crate) const MOST: usize = 10_000;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) regex: bool,
}

impl Options {
    pub(crate) fn spec(&self, query: &str) -> SearchSpec {
        SearchSpec {
            query: query.to_owned(),
            include: String::new(),
            exclude: String::new(),
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            regex: self.regex,
        }
    }
}

#[derive(Default)]
pub(crate) struct Find {
    pub(crate) query: Field,
    pub(crate) replacement: Field,
    pub(crate) replacing: bool,
    pub(crate) options: Options,
    pub(crate) matches: Vec<Range<usize>>,
    /// Why the pattern is not one.
    pub(crate) problem: Option<String>,
    /// What `matches` were found in and for.
    searched: Option<(FileId, u64, String, Options)>,
}

impl Find {
    /// Finds the matches again if the text or what is looked for changed.
    pub(crate) fn update(&mut self, document: FileId, version: u64, text: &str) {
        let key = (document, version, self.query.text().to_owned(), self.options);
        if self.searched.as_ref() == Some(&key) {
            return;
        }
        self.matches.clear();
        self.problem = None;
        if !key.2.is_empty() {
            match Matcher::new(&self.options.spec(&key.2)) {
                Ok(matcher) => {
                    let found = matcher.matches(text, &AtomicBool::new(false), MOST);
                    self.matches = found.into_iter().map(|found| found.range).collect();
                }
                Err(error) => self.problem = Some(error),
            }
        }
        self.searched = Some(key);
    }

    /// The match after the selection, or before it, going round the ends.
    pub(crate) fn step(&self, selection: Range<usize>, forward: bool) -> Option<Range<usize>> {
        let count = self.matches.len();
        if count == 0 {
            return None;
        }
        let index = if forward {
            let after = self.matches.partition_point(|m| m.start < selection.end);
            after % count
        } else {
            let before = self.matches.partition_point(|m| m.end <= selection.start);
            (before + count - 1) % count
        };
        Some(self.matches[index].clone())
    }

    /// Which match, counted from one, the selection is.
    pub(crate) fn position(&self, selection: &Range<usize>) -> Option<usize> {
        let index = self.matches.partition_point(|m| m.start < selection.start);
        (self.matches.get(index) == Some(selection)).then_some(index + 1)
    }

    /// The new text of the match `range`.
    pub(crate) fn replacement_of(&self, text: &str, range: &Range<usize>) -> Option<String> {
        let matcher = Matcher::new(&self.options.spec(self.query.text())).ok()?;
        matcher.replacement(text, range, self.replacement.text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepping_goes_round_and_counts() {
        let mut find = Find::default();
        find.query.set("a");
        find.update(FileId::new(1), 1, "a b a b a");
        assert_eq!(find.matches.len(), 3);
        assert_eq!(find.step(0..0, true), Some(0..1));
        assert_eq!(find.step(0..1, true), Some(4..5));
        assert_eq!(find.step(8..9, true), Some(0..1));
        assert_eq!(find.step(0..1, false), Some(8..9));
        assert_eq!(find.position(&(4..5)), Some(2));
    }
}
