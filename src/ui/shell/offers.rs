//! What completion offers besides the servers' answers: the snippets of
//! packages, and, where nothing else does, the words of the text.

use std::collections::BTreeSet;

use super::*;
use crate::features::language_service::capabilities::PositionEncoding;
use crate::features::language_service::completion::Entry;
use crate::features::language_service::reply;

/// How far on either side of the caret words are read.
const REACH: usize = 64 * 1024;
const MOST_WORDS: usize = 500;
/// The place of these behind what a server says.
const RANK: usize = usize::MAX / 2;
/// The number the words of the text answer to, which no server has.
const WORDS: u64 = u64::MAX;

fn entry(value: &serde_json::Value, instance: u64) -> Option<Entry> {
    let item = reply::completion_item(value, PositionEncoding::Utf8)?;
    // Nothing more is asked about these.
    Some(Entry { item, instance, rank: RANK, resolved: true })
}

/// The words of `text` around `cursor`, but for the one being typed there.
fn words_around(text: &str, cursor: usize) -> BTreeSet<&str> {
    let mut from = cursor.saturating_sub(REACH);
    let mut to = (cursor + REACH).min(text.len());
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    while !text.is_char_boundary(to) {
        to += 1;
    }
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let mut found = BTreeSet::new();
    let mut start = None;
    for (at, c) in text[from..to].char_indices().chain([(to - from, ' ')]) {
        match (start, part(c)) {
            (None, true) => start = Some(at),
            (Some(begun), false) => {
                let word = &text[from + begun..from + at];
                let typing = from + begun <= cursor && cursor <= from + at;
                if !typing && word.chars().count() > 2 && !word.starts_with(|c: char| c.is_numeric()) {
                    found.insert(word);
                    if found.len() == MOST_WORDS {
                        break;
                    }
                }
                start = None;
            }
            _ => {}
        }
    }
    found
}

impl Shell {
    /// Adds to the servers' `entries` for the caret at `cursor` of `pane`.
    pub(super) fn offer_locally(&self, pane: PaneId, cursor: usize, entries: &mut Vec<Entry>) {
        let Some(file) = self.workspace.pane_document(pane) else { return };
        let Some(document) = self.workspace.core.documents.get(&file) else { return };
        let served = !entries.is_empty();
        if let Some(services) = &self.language.services {
            let language = document.meta.lang.definition().name.to_string();
            for (source, items) in services.snippets(&language) {
                entries.extend(items.iter().filter_map(|item| entry(item, source)));
            }
        }
        if !served && self.settings.language_features.completion.words_fallback {
            let text = document.buffer.text_snapshot();
            entries.extend(words_around(&text, cursor).into_iter().filter_map(|word| {
                entry(&serde_json::json!({ "label": word, "kind": 1 }), WORDS)
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::words_around;

    #[test]
    fn words_are_those_around_the_caret_but_the_one_being_typed() {
        let text = "alpha beta_2 42nd ab 中文词 al";
        let found: Vec<_> = words_around(text, text.len()).into_iter().collect();
        assert_eq!(found, ["alpha", "beta_2", "中文词"]);
    }
}
