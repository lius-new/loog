//! Word completion from the open text: scanning, windows and publishing.

use super::*;

/// The words of the document, as completions, for when no server offers any.
#[cfg(test)]
pub fn words(app: &mut AppState) {
    if crate::app::editor_vim::is_active(app) && !app.editor.vim.is_inserting() {
        crate::app::editor_vim::start_multi(app);
    }
    crate::app::multicursor::primary_only(app);
    let pane = app.workspace.active_pane();
    let Some(t) = target(app, pane) else { return };
    let Some(start) = local_start(&t.text, t.cursor) else {
        return;
    };
    let Some(seen) = collect_words(&t.text, t.cursor, &|| false) else {
        return;
    };
    publish_words(app, t, start, seen);
}

pub(in super::super) fn close_words(language: &mut super::super::LanguageUi) {
    if language.words_request.take().is_some() {
        language.completion_timer = None;
    }
}

pub(super) fn schedule_words(ctx: &AppContext, app: &mut AppState) {
    let Some(application) = ctx.services().and_then(|r| r.application()) else {
        return;
    };
    let Some(t) = target(app, app.workspace.active_pane()) else {
        return;
    };
    let Some(start) = local_start(&t.text, t.cursor) else {
        return;
    };
    let token = Arc::new(());
    app.editor.language.words_request = Some(token.clone());
    let state = ctx.clone();
    // Retain only a bounded window while debouncing and scanning. Keeping an
    // Arc of the entire source here would force a full copy on the next key.
    let window = word_window(&t.text, t.cursor);
    let truncated_start = window.start > 0;
    let truncated_end = window.end < t.text.len();
    let local_cursor = t.cursor - window.start;
    let text = t.text[window].to_owned();
    let cursor = t.cursor;
    // Keep only metadata in the UI callback: do not retain the source after scanning.
    let stamp = t.stamp;
    let view = t.view;
    let generation = t.input_generation;
    app.editor.language.completion_timer = Some(Arc::new(ui_timer::background_after(
        application,
        TYPING_DELAY,
        move |cancelled| {
            collect_window(
                &text,
                local_cursor,
                truncated_start,
                truncated_end,
                cancelled,
            )
        },
        move |seen| {
            state.try_update(|app| {
                if !app
                    .editor
                    .language
                    .words_request
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, &token))
                {
                    return false;
                }
                let Some(current) = target(app, app.workspace.active_pane()) else {
                    return false;
                };
                if current.stamp != stamp
                    || current.view != view
                    || current.input_generation != generation
                    || current.cursor != cursor
                {
                    return false;
                }
                close_words(&mut app.editor.language);
                publish_words(app, current, start, seen);
                true
            });
        },
    )));
}

pub(super) const WORD_BYTES: usize = 256 * 1024;
pub(super) const IDENTIFIER_BYTES: usize = 128;

pub(super) fn local_start(text: &str, cursor: usize) -> Option<usize> {
    let mut start = cursor;
    for c in text.get(..cursor)?.chars().rev() {
        if !is_word(c) {
            break;
        }
        start -= c.len_utf8();
        if cursor - start > IDENTIFIER_BYTES {
            return None;
        }
    }
    Some(start)
}

pub(super) fn word_window(text: &str, cursor: usize) -> std::ops::Range<usize> {
    let mut from = cursor.saturating_sub(WORD_BYTES / 2);
    let mut to = (from + WORD_BYTES).min(text.len());
    from = from.min(to.saturating_sub(WORD_BYTES));
    while !text.is_char_boundary(from) {
        from += 1;
    }
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    from..to
}

#[cfg(test)]
pub(super) fn collect_words(
    text: &str,
    cursor: usize,
    cancelled: &dyn Fn() -> bool,
) -> Option<std::collections::BTreeSet<String>> {
    local_start(text, cursor)?;
    let window = word_window(text, cursor);
    collect_window(
        &text[window.clone()],
        cursor - window.start,
        window.start > 0,
        window.end < text.len(),
        cancelled,
    )
}

pub(super) fn collect_window(
    text: &str,
    cursor: usize,
    truncated_start: bool,
    truncated_end: bool,
    cancelled: &dyn Fn() -> bool,
) -> Option<std::collections::BTreeSet<String>> {
    let skip = local_start(text, cursor)?..cursor;
    let mut seen = std::collections::BTreeSet::new();
    for (at, word) in words_of(text) {
        if cancelled() {
            return None;
        }
        // Never offer fragments cut off by the scan window, or the current word.
        if (at == 0 && truncated_start)
            || (at + word.len() == text.len() && truncated_end)
            || (at <= skip.end && at + word.len() >= skip.start)
        {
            continue;
        }
        if word.len() <= IDENTIFIER_BYTES
            && word.chars().take(3).count() == 3
            && !seen.contains(word)
        {
            seen.insert(word.to_owned());
        }
        if seen.len() == 5000 {
            break;
        }
    }
    (!cancelled()).then_some(seen)
}

pub(super) fn publish_words(
    app: &mut AppState,
    t: Target,
    start: usize,
    seen: std::collections::BTreeSet<String>,
) {
    let pane = t.pane;
    let list = reply::CompletionList {
        items: seen
            .into_iter()
            .map(|word| reply::CompletionItem {
                label: word,
                label_detail: None,
                kind: None,
                detail: None,
                documentation: None,
                deprecated: false,
                preselect: false,
                sort_text: None,
                filter_text: None,
                insert_text: None,
                snippet: false,
                as_is: false,
                edit: None,
                additional_edits: Vec::new(),
                commit_characters: Vec::new(),
                command: None,
                raw: serde_json::Value::Null,
            })
            .collect(),
        incomplete: false,
    };
    let data = Completion::merge(start, t.cursor, vec![(0, usize::MAX, list)]);
    app.editor.language.completion = Some(Session {
        pane,
        document: t.document,
        view: t.view,
        input_generation: t.input_generation,
        incarnation: t.stamp.incarnation,
        language_generation: t.stamp.language_generation,
        requested: Arc::default(),
        local_identity: Some(t.stamp.snapshot_identity),
        manual: false,
        triggered: false,
        handle: None,
        data,
        shown: Vec::new(),
        selected: 0,
        scroll: 0,
        resolving: None,
        last_cursor: t.cursor,
        last_version: t.stamp.version,
        external: Vec::new(),
        external_pending: 0,
        resolve_asked: Vec::new(),
        last_parts: Vec::new(),
    });
    let typed = t.text[start..t.cursor].to_owned();
    if let Some(session) = app.editor.language.completion.as_mut() {
        refilter(session, &typed);
        if session.shown.is_empty() {
            app.editor.language.completion = None;
        }
    }
}

/// Identifiers in `text` with where each starts.
pub fn words_of(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split(|c: char| !is_word(c)).filter_map(move |word| {
        let at = word.as_ptr() as usize - text.as_ptr() as usize;
        (!word.is_empty() && !word.starts_with(|c: char| c.is_ascii_digit())).then_some((at, word))
    })
}
