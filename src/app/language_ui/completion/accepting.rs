//! Accepting a candidate: insertion parsing, indentation and closing.

use super::*;

/// The snippet an accepted item inserts, with variables resolved and lines
/// indented and ended the way the document does. `place` is the cursor, the
/// line's indent and the line ending.
pub(super) fn parse_insertion(
    app: &AppState,
    t: &Target,
    plan: &crate::features::language_service::completion::Insertion,
    entry: &Entry,
    place: (usize, &str, &str),
) -> snippet::Snippet {
    let (cursor, indent, ending) = place;
    let resolve = snippet::resource_insertion_variables(
        &t.resource,
        &app.workspace.documents[&t.document].meta.name,
        t.selection
            .as_ref()
            .map_or("", |range| &t.text[range.clone()]),
        &t.text,
        cursor,
    );
    let mut parsed = snippet::parse(&plan.text, &resolve);
    if !entry.item.as_is {
        snippet::indent_lines(&mut parsed, indent);
    }
    snippet::normalize_endings(&mut parsed, ending);
    parsed
}

/// Accepts the highlighted item. `then` is a character typed to commit it; it is
/// inserted after the item.
pub fn accept(app: &mut AppState, then: Option<char>) -> bool {
    let Some(session) = app.editor.language.completion.take() else {
        return false;
    };
    let Some(entry) = session.selected_entry().cloned() else {
        return false;
    };
    let pane = session.pane;
    let Some(t) = target(app, pane) else {
        return false;
    };
    if t.view != session.view || t.input_generation != session.input_generation {
        return false;
    }
    // A committing character is already in the text; the item replaces the word
    // before it and the character goes back after.
    let cursor = match then {
        Some(c) => t.cursor.saturating_sub(c.len_utf8()),
        None => t.cursor,
    };
    let plan = insertion(
        &session.data,
        &entry,
        &session.requested,
        &t.text,
        cursor,
        false,
    );
    let ending = app
        .workspace
        .editor(session.pane)
        .map(|e| e.line_ending())
        .unwrap_or("\n");
    let indent = line_indent(&t.text, plan.range.start);
    let mut snippet = plan
        .snippet
        .then(|| parse_insertion(app, &t, &plan, &entry, (cursor, &indent, ending)));
    let text = snippet.as_ref().map_or_else(
        || loog_editor_core::text::normalize_endings(&plan.text, ending),
        |s| s.text.clone(),
    );
    let mut edits: Vec<Edit> = plan
        .additional
        .iter()
        .map(|(range, new_text)| {
            Edit::replace(
                range.clone(),
                loog_editor_core::text::normalize_endings(new_text, ending),
            )
        })
        .collect();
    edits.push(Edit::replace(plan.range.clone(), text.clone()));
    if let Some(c) = then {
        // Put the committing character back where it was typed.
        edits.push(Edit::replace(cursor..t.cursor, c.to_string()));
    }
    let start = plan.range.start;
    let Some(mut editor) = app.workspace.editor_mut(pane) else {
        return false;
    };
    let mut origin = 0;
    let applied = editor.edit(EditKind::Other, edits, |changes, _| {
        origin = changes
            .changes()
            .iter()
            .find(|change| change.old == plan.range)
            .map(|change| change.new_start)
            .unwrap_or_else(|| changes.map(start, Assoc::After));
        let end = origin + text.len();
        Selection::caret(if then.is_some() {
            changes.map(t.cursor, Assoc::Before)
        } else {
            end
        })
    });
    if applied.is_err() {
        return false;
    }
    let version = editor.version();
    drop(editor);
    if let Some(snippet) = snippet.take() {
        snippet_session::begin(app, pane, origin, &snippet, version);
    }
    if let Some(command) = entry.item.command {
        let mut raw = entry.item.raw;
        raw["command"] = json!({"title": command.title, "command": command.command, "arguments": command.arguments});
        app.editor
            .language
            .completion_commands
            .push((entry.instance, raw));
    }
    true
}

/// The whitespace at the start of the line holding `offset`.
pub(super) fn line_indent(text: &str, offset: usize) -> String {
    let start = text[..offset.min(text.len())]
        .rfind('\n')
        .map_or(0, |at| at + 1);
    text[start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

pub fn close(app: &mut AppState) {
    close_words(&mut app.editor.language);
    app.editor.language.completion = None;
    app.editor.language.completion_timer = None;
}
