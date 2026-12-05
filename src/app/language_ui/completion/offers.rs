//! Candidates offered by extensions and snippets, and their resolution.

use super::*;

/// Ask the extensions with a completion provider for this language. Their
/// answers arrive later through [`offer_external`].
pub(super) fn ask_extensions(
    ctx: &AppContext,
    app: &mut AppState,
    start: usize,
    cursor: usize,
    trigger: Option<char>,
) {
    let Some(host) = ctx.services().and_then(|runtime| runtime.extensions()) else {
        return;
    };
    let _ = (cursor, trigger); // Provider answers travel through the common request handle.
    // Snippets of packages need no waiting: they join the list at once.
    host.offer_snippets(app, start);
}

/// An extension answered a completion request (or could not in time:
/// `items` is `None`). The answer serves the session while it is the same
/// document life and the same word is being completed; typing since is handled
/// by the ordinary filter.
pub fn offer_external(
    app: &mut AppState,
    file: FileId,
    incarnation: u64,
    word_start: usize,
    source: u64,
    rank: usize,
    items: Option<(Vec<serde_json::Value>, bool)>,
) {
    offer(
        app,
        Offer {
            file,
            incarnation,
            word_start,
            source,
            rank,
        },
        items,
        true,
    );
}

/// Items that were not asked for, such as a package's snippets: they join the
/// list like an answer but no answer was owed for them.
pub fn offer_snippets(
    app: &mut AppState,
    file: FileId,
    incarnation: u64,
    word_start: usize,
    source: u64,
    rank: usize,
    items: Vec<serde_json::Value>,
) {
    offer(
        app,
        Offer {
            file,
            incarnation,
            word_start,
            source,
            rank,
        },
        Some((items, false)),
        false,
    );
}

/// Where an offer of completion items comes from: the document state it answers, its source and its rank.
pub(super) struct Offer {
    pub(super) file: FileId,
    pub(super) incarnation: u64,
    pub(super) word_start: usize,
    pub(super) source: u64,
    pub(super) rank: usize,
}

pub(super) fn offer(
    app: &mut AppState,
    from: Offer,
    items: Option<(Vec<serde_json::Value>, bool)>,
    answers_a_request: bool,
) {
    let Offer {
        file,
        incarnation,
        word_start,
        source,
        rank,
    } = from;
    let text = app_text(app);
    let Some(session) = app.editor.language.completion.as_mut() else {
        return;
    };
    if session.document != file
        || session.incarnation != incarnation
        || session.data.word_start != word_start
    {
        return;
    }
    if answers_a_request {
        session.external_pending = session.external_pending.saturating_sub(1);
    }
    let mut data = session.data.clone();
    if let Some((json, incomplete)) = items {
        let list = reply::CompletionList {
            items: json
                .iter()
                .filter_map(|item| {
                    reply::completion_item(
                        item,
                        crate::features::language_service::capabilities::PositionEncoding::Utf8,
                    )
                })
                .collect(),
            incomplete,
        };
        session.external.retain(|(known, ..)| *known != source);
        session.external.push((source, rank, list.clone()));
        // A new answer from this source replaces its earlier items.
        std::sync::Arc::make_mut(&mut data.entries).retain(|entry| entry.instance != source);
        data.add(source, rank, list);
    }
    let typed = typed_prefix(text, session);
    replace_candidates(session, data, &typed);
    if session.shown.is_empty()
        && session.handle.is_none()
        && !session.data.incomplete
        && session.external_pending == 0
    {
        app.editor.language.completion = None;
    }
}

/// The extension that offered an item completed it (documentation, detail).
pub fn offer_resolved(
    app: &mut AppState,
    source: u64,
    raw: &serde_json::Value,
    item: &serde_json::Value,
) {
    let Some(session) = app.editor.language.completion.as_mut() else {
        return;
    };
    let Some(mut resolved) = reply::completion_item(
        item,
        crate::features::language_service::capabilities::PositionEncoding::Utf8,
    ) else {
        return;
    };
    let Some(entry) = std::sync::Arc::make_mut(&mut session.data.entries)
        .iter_mut()
        .find(|entry| entry.instance == source && entry.item.raw == *raw)
    else {
        return;
    };
    // Keep the original identity so later lists still match this entry.
    resolved.raw = entry.item.raw.clone();
    entry.item = resolved;
    entry.resolved = true;
}
