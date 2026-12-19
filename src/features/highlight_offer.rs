//! Which highlight extension to offer for an open file whose language has no syntax.
//!
//! Pure: the application says what the file is called, whether its language has a
//! grammar, what the registry lists and what it already offered. Which extension
//! recognizes a file type comes only from the registry's data.

use super::highlight_menu::{Candidate, file_types};
use std::collections::BTreeSet;

/// The extension of `candidates` worth offering for `file_name`, or `None` when the
/// language already has syntax or the registry has nothing to install for the file.
///
/// An extension is skipped when it is installed, being installed, has no version for
/// this Loog and computer, or is in `offered`. Among the rest the one that recognizes
/// the longest file type wins (`d.ts` before `ts`), then the first by name.
pub fn extension_for<'a>(
    file_name: &str,
    has_grammar: bool,
    candidates: &'a [Candidate],
    offered: &BTreeSet<String>,
) -> Option<&'a Candidate> {
    if has_grammar {
        return None;
    }
    // Longest first, so a lower position is a longer file type.
    let types = file_types(file_name);
    candidates
        .iter()
        .filter(|candidate| {
            !candidate.installed
                && candidate.installable
                && !candidate.installing
                && !offered.contains(&candidate.extension)
        })
        .filter_map(|candidate| {
            let rank = types
                .iter()
                .position(|file_type| candidate.file_types.contains(file_type))?;
            Some((rank, candidate))
        })
        .min_by_key(|(rank, candidate)| (*rank, candidate.name.to_lowercase()))
        .map(|(_, candidate)| candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(extension: &str, name: &str, types: &[&str]) -> Candidate {
        Candidate {
            extension: extension.to_owned(),
            name: name.to_owned(),
            languages: vec![name.to_lowercase()],
            file_types: types.iter().map(|t| (*t).to_owned()).collect(),
            installed: false,
            installable: true,
            installing: false,
        }
    }

    fn pick<'a>(file: &str, candidates: &'a [Candidate]) -> Option<&'a str> {
        extension_for(file, false, candidates, &BTreeSet::new())
            .map(|candidate| candidate.extension.as_str())
    }

    #[test]
    fn a_file_type_picks_the_extension_that_recognizes_it() {
        let candidates = [
            candidate("x.go", "Go", &["go"]),
            candidate("x.rs", "Rust", &["rs"]),
        ];
        assert_eq!(pick("main.RS", &candidates), Some("x.rs"));
        assert_eq!(pick("notes.txt", &candidates), None);
    }

    #[test]
    fn a_language_that_has_syntax_is_never_offered_anything() {
        let candidates = [candidate("x.rs", "Rust", &["rs"])];
        assert!(extension_for("a.rs", true, &candidates, &BTreeSet::new()).is_none());
    }

    #[test]
    fn what_cannot_help_is_skipped() {
        let mut installed = candidate("x.a", "A", &["rs"]);
        installed.installed = true;
        let mut unavailable = candidate("x.b", "B", &["rs"]);
        unavailable.installable = false;
        let mut busy = candidate("x.c", "C", &["rs"]);
        busy.installing = true;
        let offered_before = candidate("x.d", "D", &["rs"]);
        let usable = candidate("x.e", "E", &["rs"]);
        let candidates = [installed, unavailable, busy, offered_before, usable];
        let offered = BTreeSet::from(["x.d".to_owned()]);
        let found = extension_for("a.rs", false, &candidates, &offered).unwrap();
        assert_eq!(found.extension, "x.e");
    }

    #[test]
    fn the_longest_file_type_wins_then_the_name() {
        let candidates = [
            candidate("x.script", "Script", &["ts"]),
            candidate("x.defs", "Definitions", &["d.ts"]),
            candidate("x.alpha", "Alpha", &["ts"]),
        ];
        assert_eq!(pick("types.d.ts", &candidates), Some("x.defs"));
        assert_eq!(pick("main.ts", &candidates), Some("x.alpha"));
    }
}
