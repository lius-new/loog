//! More than one caret: adding one above or below, and taking the next place
//! that reads like the selection.

use loog_editor_core::text::{EditorMut, Selection};

const MOST: usize = 256;

/// Selects the word at the caret, or else the next occurrence of the selection.
pub(crate) fn select_next(editor: &mut EditorMut<'_>) {
    let states = editor.selections();
    if states.len() >= MOST {
        return;
    }
    let primary = states[0];
    let Some(range) = primary.range() else {
        let word = editor.word_range(primary.cursor);
        editor.set_selection(Selection::spanning(word.start, word.end));
        return;
    };
    let needle = editor.text()[range.clone()].to_owned();
    if needle.is_empty() {
        return;
    }
    let whole_word = editor.word_range(range.start) == range;
    let start = states.iter().filter_map(|s| s.range()).map(|r| r.end).max().unwrap_or(range.end);
    let text = editor.text();
    let after = text[start..].match_indices(&needle).map(|(at, _)| at + start);
    let before = text[..start].match_indices(&needle).map(|(at, _)| at);
    let found = after.chain(before).find(|&at| {
        let end = at + needle.len();
        editor.is_grapheme_boundary(at)
            && editor.is_grapheme_boundary(end)
            && (!whole_word || editor.word_range(at) == (at..end))
            && states.iter().all(|s| s.range().is_none_or(|r| r.end <= at || r.start >= end))
    });
    if let Some(at) = found {
        editor.set_selections(Selection::spanning(at, at + needle.len()), states);
    }
}

/// Adds a caret on the line below the primary one, or above it.
pub(crate) fn add_caret(editor: &mut EditorMut<'_>, down: bool) {
    let mut states = editor.selections();
    if states.len() >= MOST {
        return;
    }
    let primary = states[0];
    let line = editor.line_of(primary.cursor);
    let target = if down {
        (line + 1).min(editor.line_count() - 1)
    } else {
        line.saturating_sub(1)
    };
    if target == line {
        return;
    }
    let column = editor.display_column(primary.cursor);
    let mut at = editor.line_start(target);
    let end = editor.line_range(target).end;
    while at < end && editor.display_column(at) < column {
        at += editor.text()[at..].chars().next().map_or(1, char::len_utf8);
    }
    if states.iter().any(|s| s.cursor == at) {
        return;
    }
    states[0].preferred_column = None;
    editor.set_selections(Selection::caret(at), states);
}
