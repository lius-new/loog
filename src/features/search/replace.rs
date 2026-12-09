//! Replacing what a search found: which ranges change and what they become. Pure; applying the
//! result to a document or a file is the caller's.
use super::{FileMatches, Matcher, hash};
use std::ops::Range;

/// One change: the range of the text read and the text that takes its place.
pub type Change = (Range<usize>, String);

pub const CHANGED: &str = "File changed; searching again to update these results.";

/// The changes that replace match `only`, or every match of `file`, in `text`.
///
/// Matches replace only where they were found: a single match that moved is located again by its
/// line, but a text that changed is never replaced wholesale, as that would replace what the user
/// did not see in the results. The changes are ascending and do not overlap.
pub fn plan(
    matcher: &Matcher,
    text: &str,
    file: &FileMatches,
    only: Option<usize>,
    template: &str,
) -> Result<Vec<Change>, String> {
    let unchanged = hash(text) == file.content_hash;
    let ranges = match only {
        Some(index) => {
            let found = file.matches.get(index).ok_or(CHANGED)?;
            let range = if unchanged {
                found.range.clone()
            } else {
                matcher
                    .locate(text, file.content_hash, found)
                    .ok_or(CHANGED)?
            };
            vec![range]
        }
        None if unchanged => file
            .matches
            .iter()
            .map(|found| found.range.clone())
            .collect(),
        None => return Err(CHANGED.into()),
    };
    ranges
        .into_iter()
        .map(|range| {
            let new = matcher.replacement(text, &range, template).ok_or(CHANGED)?;
            Ok((range, new))
        })
        .collect()
}

/// `text` with `changes` made.
pub fn apply(text: &str, changes: &[Change]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, new) in changes {
        out.push_str(&text[at..range.start]);
        out.push_str(new);
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::search::SearchSpec;
    use std::sync::atomic::AtomicBool;

    fn fixture(query: &str, regex: bool, text: &str) -> (Matcher, FileMatches) {
        let matcher = Matcher::new(&SearchSpec {
            query: query.into(),
            include: String::new(),
            exclude: String::new(),
            case_sensitive: true,
            whole_word: false,
            regex,
            include_hidden: false,
            include_ignored: false,
        })
        .unwrap();
        let file = FileMatches {
            path: loog_workspace_api::ResourceRef::local("a.txt"),
            root: std::path::PathBuf::new().into(),
            provider: None,
            matches: matcher.matches(text, &AtomicBool::new(false), 100),
            content_hash: hash(text),
        };
        (matcher, file)
    }

    #[test]
    fn replaces_every_match_or_just_one() {
        let text = "one two one\none\n";
        let (matcher, file) = fixture("one", false, text);
        let all = plan(&matcher, text, &file, None, "1").unwrap();
        assert_eq!(apply(text, &all), "1 two 1\n1\n");
        let single = plan(&matcher, text, &file, Some(1), "1").unwrap();
        assert_eq!(apply(text, &single), "one two 1\none\n");
    }

    #[test]
    fn regex_groups_and_empty_replacements_work() {
        let text = "a=1\nb=2\n";
        let (matcher, file) = fixture(r"(\w)=(\d)", true, text);
        let swapped = plan(&matcher, text, &file, None, "$2=$1").unwrap();
        assert_eq!(apply(text, &swapped), "1=a\n2=b\n");
        let removed = plan(&matcher, text, &file, None, "").unwrap();
        assert_eq!(apply(text, &removed), "\n\n");
    }

    #[test]
    fn a_changed_text_is_not_replaced_wholesale_but_a_moved_match_is_found() {
        let text = "x\nneedle\n";
        let (matcher, file) = fixture("needle", false, text);
        let moved = "new first line\nx\nneedle\n";
        assert!(plan(&matcher, moved, &file, None, "n").is_err());
        let single = plan(&matcher, moved, &file, Some(0), "n").unwrap();
        assert_eq!(apply(moved, &single), "new first line\nx\nn\n");
        let edited = "x\nneedle changed line\n";
        assert!(plan(&matcher, edited, &file, Some(0), "n").is_err());
    }
}
