//! Completion: asking the servers as the person types, keeping the list while
//! typing continues, and turning the chosen item into an edit.
use super::snippet_session;
use super::{AppContext, AppState, Target, services, target};
use crate::app::ui_timer;
use crate::domain::identity::{FileId, PaneId, ViewId};
use crate::features::language_service::completion::{
    Completion, Entry, Shown, commits, filter, insertion, word_start,
};
use crate::features::language_service::reply;
use crate::features::language_service::request::Feature;
use crate::features::language_service::snippet;
use crate::features::providers::{RequestHandle, RequestSpec};
use loog_editor_core::text::{Assoc, Edit, EditKind, Selection};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

/// How long typing must pause before a word asks for suggestions. Asking on every
/// keystroke made the list pop up and vanish while typing quickly. Once a list is
/// showing it narrows at once, with no delay.
const TYPING_DELAY: Duration = Duration::from_millis(120);
/// A trigger character (a `.`) states that members are wanted, so it asks sooner.
const TRIGGER_DELAY: Duration = Duration::from_millis(30);

#[derive(Clone)]
pub struct Session {
    pub pane: PaneId,
    pub document: FileId,
    pub view: ViewId,
    pub input_generation: u64,
    pub incarnation: u64,
    pub language_generation: u64,
    /// The text the servers were asked about, to read their ranges in.
    pub requested: Arc<String>,
    local_identity: Option<usize>,
    pub manual: bool,
    /// Started by a trigger character (so an empty word is expected).
    triggered: bool,
    handle: Option<Arc<RequestHandle>>,
    pub data: Completion,
    pub shown: Vec<Shown>,
    pub selected: usize,
    pub scroll: usize,
    resolving: Option<(usize, Arc<RequestHandle>)>,
    last_cursor: usize,
    last_version: u64,
    /// Lists extensions offered for this session, by source. They are merged
    /// with every server answer, so neither replaces the other.
    external: Vec<(u64, usize, reply::CompletionList)>,
    /// Extension requests still in flight; the list is not closed as empty while
    /// one may still answer.
    external_pending: usize,
    /// Items already sent to their extension for resolving: (source, raw JSON).
    resolve_asked: Vec<(u64, String)>,
    /// The answers of the request in flight that were last read, by identity.
    last_parts: Vec<usize>,
}

impl Session {
    pub fn set_selected(&mut self, index: usize) {
        if !self.shown.is_empty() {
            self.selected = index.min(self.shown.len() - 1);
            keep_visible(self);
        }
    }

    pub fn scroll_by(&mut self, rows: isize) {
        let max = self.shown.len().saturating_sub(super::popup::VISIBLE) as isize;
        self.scroll = (self.scroll as isize + rows).clamp(0, max) as usize;
    }

    pub fn visible(&self) -> bool {
        !self.shown.is_empty()
    }

    fn selected_entry(&self) -> Option<&Entry> {
        self.shown
            .get(self.selected)
            .and_then(|shown| self.data.entries.get(shown.entry))
    }
}

/// Whether what was typed lines up with the start of a word of `label`: its first
/// letter, or one after a separator or a lower-to-upper change. A commit character
/// accepts the highlighted item without a key press, so it must not act on a match
/// that merely scatters the typed letters through the name (`console` is found in
/// `ondeviceorientationabsolute`), which would replace what was typed.
fn starts_a_word(label: &str, positions: &[usize]) -> bool {
    let Some(&first) = positions.first() else {
        return true;
    };
    if first == 0 {
        return true;
    }
    let mut chars = label.chars().skip(first - 1);
    match (chars.next(), chars.next()) {
        (Some(before), Some(at)) => {
            !before.is_alphanumeric() || (before.is_lowercase() && at.is_uppercase())
        }
        _ => false,
    }
}

/// Whether the character continues an identifier.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A key was typed into the document (not pasted, not an undo).
pub fn note_typed(app: &mut AppState, input: &str) {
    app.editor.language.typed = input.chars().last();
}

/// Looks at what changed in the document since the last update and starts,
/// follows or ends a completion accordingly. Runs after every state update, so
/// it is cheap when nothing relevant changed.
pub fn observe(ctx: &AppContext, app: &mut AppState, typed: Option<char>) {
    flush_commands(ctx, app);
    if app
        .workspace
        .active_meta()
        .is_some_and(|meta| meta.read_only)
        || (crate::app::editor_vim::is_active(app) && !app.editor.vim.is_inserting())
    {
        close(app);
        return;
    }
    if app
        .workspace
        .active_editor()
        .is_some_and(|e| !e.secondary().is_empty())
    {
        close(app);
        return;
    }
    let pane = app.workspace.active_pane();
    let Some(t) = target(app, pane) else {
        close(app);
        return;
    };
    if typed.is_some() {
        // Any intervening input invalidates an outstanding answer. A following
        // typed identifier schedules a fresh, debounced request below.
        close_words(&mut app.editor.language);
    }
    let committing = typed.filter(|c| commit_character(app, &t, *c));
    let (ended, refresh_incomplete) = follow_session(app, &t, typed, committing);
    if ended {
        app.editor.language.completion = None;
    } else if refresh_incomplete {
        // Deleting a prefix or moving left may reveal candidates omitted from
        // an incomplete response, including a manual list with an empty prefix.
        schedule(ctx, app, None);
    }
    let Some(c) = typed else { return };
    super::refactor::on_type(ctx, app, c);
    // A commit character accepts the highlighted item and is then kept.
    let commit = committing.is_some() && app.editor.language.completion.is_some();
    if commit {
        accept(app, Some(c));
        flush_commands(ctx, app);
        return;
    }
    if !is_word(c) && app.editor.language.completion.is_some() {
        app.editor.language.completion = None;
    }
    let triggers = trigger_characters(ctx, app);
    let is_trigger = triggers.iter().any(|trigger| trigger.chars().eq([c]));
    // A list the servers called complete, already answered, is narrowed here as the
    // word grows; asking again would only bring back the same list.
    let answered = app
        .editor
        .language
        .completion
        .as_ref()
        .is_some_and(|session| {
            session.handle.is_none()
                && !session.data.incomplete
                && session.local_identity.is_none()
                && session.external_pending == 0
        });
    if (is_word(c) || is_trigger)
        && !(answered && !is_trigger)
        && app.preferences.values().language_features.completion.auto
    {
        schedule(ctx, app, is_trigger.then_some(c));
    }
}

/// Whether the typed `c` is exactly the next character after the session's last
/// cursor, commits the highlighted entry, and that entry starts a word.
fn commit_character(app: &AppState, t: &Target, c: char) -> bool {
    app.editor
        .language
        .completion
        .as_ref()
        .is_some_and(|session| {
            session.last_version.checked_add(1) == Some(t.stamp.version)
                && session.last_cursor.checked_add(c.len_utf8()) == Some(t.cursor)
                && t.text
                    .get(session.last_cursor..t.cursor)
                    .is_some_and(|text| text.chars().eq([c]))
                && session
                    .selected_entry()
                    .is_some_and(|entry| commits(entry, c))
                && session.shown.get(session.selected).is_some_and(|shown| {
                    starts_a_word(
                        &session.data.entries[shown.entry].item.label,
                        &shown.positions,
                    )
                })
        })
}

/// Keeps the open session in step with the document. Returns whether it ended
/// and whether an incomplete list should be asked for again.
fn follow_session(
    app: &mut AppState,
    t: &Target,
    typed: Option<char>,
    committing: Option<char>,
) -> (bool, bool) {
    let mut ended = false;
    let mut refresh_incomplete = false;
    if let Some(session) = &app.editor.language.completion {
        if session.document != t.document
            || session.view != t.view
            || session.input_generation != t.input_generation
            || session.incarnation != t.stamp.incarnation
            || session.language_generation != t.stamp.language_generation
        {
            ended = true;
        } else if session.last_version != t.stamp.version || session.last_cursor != t.cursor {
            refresh_incomplete = typed.is_none() && session.data.incomplete;
            let mut followed = t.clone();
            if let Some(c) = committing {
                followed.cursor -= c.len_utf8();
            }
            ended = !follow(app, &followed);
        }
    }
    (ended, refresh_incomplete)
}

fn flush_commands(ctx: &AppContext, app: &mut AppState) {
    let commands = std::mem::take(&mut app.editor.language.completion_commands);
    if let Some(host) = ctx.services().and_then(|runtime| runtime.extensions()) {
        for (source, item) in commands {
            host.execute_provider_command(source, &item);
        }
    }
}

/// The characters any running server wants completion after.
fn trigger_characters(ctx: &AppContext, app: &AppState) -> Vec<String> {
    services(ctx)
        .map(|s| {
            s.capability_sources(
                app.workspace
                    .active_document()
                    .and_then(|id| app.workspace.documents.get(&id))
                    .map(|d| &d.meta.resource),
            )
            .iter()
            .filter_map(|info| info.providers.completion.as_ref())
            .flat_map(|options| options.trigger_characters.clone())
            .collect()
        })
        .unwrap_or_default()
}

fn offers_completion(ctx: &AppContext, app: &AppState) -> bool {
    services(ctx).is_some_and(|s| {
        s.capability_sources(
            app.workspace
                .active_document()
                .and_then(|id| app.workspace.documents.get(&id))
                .map(|d| &d.meta.resource),
        )
        .iter()
        .any(|info| info.providers.completion.is_some())
    })
}

/// Asks for completions soon, unless more typing comes first.
fn schedule(ctx: &AppContext, app: &mut AppState, trigger: Option<char>) {
    if !offers_completion(ctx, app) {
        if app
            .preferences
            .values()
            .language_features
            .completion
            .words_fallback
            && trigger.is_none()
            && app
                .editor
                .language
                .completion
                .as_ref()
                .is_none_or(|s| s.local_identity.is_none())
        {
            schedule_words(ctx, app);
        }
        return;
    }
    let Some(application) = ctx.services().and_then(|r| r.application()) else {
        return;
    };
    let timed = ctx.clone();
    app.editor.language.completion_timer = Some(Arc::new(ui_timer::after(
        application,
        if trigger.is_some() {
            TRIGGER_DELAY
        } else {
            TYPING_DELAY
        },
        move || {
            timed.update(|app| request(&timed, app, false, trigger));
        },
    )));
}

/// Settles the editor for a request; false when completion must not start.
fn begin_request(app: &mut AppState, manual: bool) -> bool {
    if app
        .workspace
        .active_meta()
        .is_some_and(|meta| meta.read_only)
    {
        close(app);
        return false;
    }
    close_words(&mut app.editor.language);
    if manual {
        if crate::app::editor_vim::is_active(app) && !app.editor.vim.is_inserting() {
            crate::app::editor_vim::start_multi(app);
        }
        crate::app::multicursor::primary_only(app);
    } else if app
        .workspace
        .active_editor()
        .is_some_and(|e| !e.secondary().is_empty())
    {
        return false;
    }
    app.editor.language.completion_timer = None;
    manual || !snippet_session::choice_visible(app)
}

/// Asks the servers now. `manual` is the person pressing the key.
pub fn request(ctx: &AppContext, app: &mut AppState, manual: bool, trigger: Option<char>) {
    if !begin_request(app, manual) {
        return;
    }
    let pane = app.workspace.active_pane();
    let Some(t) = target(app, pane) else { return };
    let Some(services) = services(ctx) else {
        return;
    };
    crate::app::perf::stage("completion.sync", || services.sync(app));
    if !offers_completion(ctx, app)
        && app
            .preferences
            .values()
            .language_features
            .completion
            .words_fallback
    {
        schedule_words(ctx, app);
        return;
    }
    let start = if trigger.is_some() {
        t.cursor
    } else {
        word_start(&t.text, t.cursor)
    };
    let context = match trigger {
        Some(c) => json!({ "triggerKind": 2, "triggerCharacter": c.to_string() }),
        None if manual => json!({ "triggerKind": 1 }),
        None => json!({ "triggerKind": 1 }),
    };
    let handle = Arc::new(
        services.request(
            RequestSpec::new(
                Feature::Completion,
                t.resource.clone(),
                t.lsp_stamp(),
                t.cursor,
            )
            .extra(json!({ "context": context })),
        ),
    );
    let same = app.editor.language.completion.as_ref().is_some_and(|s| {
        s.document == t.document
            && s.view == t.view
            && s.input_generation == t.input_generation
            && s.data.word_start == start
    });
    if same {
        if let Some(session) = app.editor.language.completion.as_mut() {
            session.resolving = None;
            session.handle = Some(handle);
            session.last_parts = Vec::new();
            session.requested = t.text.clone();
            session.local_identity = None;
            session.data.cursor = t.cursor;
        }
        ask_extensions(ctx, app, start, t.cursor, trigger);
        return;
    }
    app.editor.language.completion = Some(Session {
        pane,
        document: t.document,
        view: t.view,
        input_generation: t.input_generation,
        incarnation: t.stamp.incarnation,
        language_generation: t.stamp.language_generation,
        requested: t.text.clone(),
        local_identity: None,
        manual,
        triggered: trigger.is_some(),
        handle: Some(handle),
        data: Completion {
            word_start: start,
            cursor: t.cursor,
            ..Completion::default()
        },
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
    ask_extensions(ctx, app, start, t.cursor, trigger);
}

/// Keeps the list in step with the text. Returns false when the list should go.
fn follow(app: &mut AppState, t: &Target) -> bool {
    let Some(session) = app.editor.language.completion.as_mut() else {
        return false;
    };
    let start = session.data.word_start;
    // The text before the word is what the list was asked about; the cursor must
    // still be in the word.
    let prefix_same = if let Some(identity) = session.local_identity {
        local_start(&t.text, t.cursor) == Some(start)
            && app
                .workspace
                .documents
                .get(&t.document)
                .and_then(|doc| doc.buffer.revisions_since(session.last_version, identity))
                .is_some_and(|revisions| {
                    revisions
                        .iter()
                        .all(|r| r.edits.iter().all(|e| e.old.start >= start))
                })
    } else {
        t.text.len() >= start
            && session.requested.len() >= start
            && t.text.is_char_boundary(start)
            && t.text.as_bytes()[..start] == session.requested.as_bytes()[..start]
    };
    if !prefix_same || t.cursor < start || !t.text.is_char_boundary(t.cursor) {
        return false;
    }
    let typed = &t.text[start..t.cursor];
    if !typed.chars().all(is_word) {
        return false;
    }
    if typed.is_empty() && !session.manual && !session.triggered {
        return false;
    }
    if session.local_identity.is_some() {
        session.local_identity = Some(t.stamp.snapshot_identity);
    }
    session.last_cursor = t.cursor;
    let version_changed = session.last_version != t.stamp.version;
    session.last_version = t.stamp.version;
    refilter(session, typed);
    // Typing past the start of a list the servers called incomplete asks again.
    if version_changed && session.data.incomplete && !typed.is_empty() {
        session.data.cursor = t.cursor;
    }
    !(session.shown.is_empty() && session.handle.is_none() && !session.data.incomplete)
}

fn refilter(session: &mut Session, typed: &str) {
    let before = session
        .selected_entry()
        .map(|entry| (entry.item.label.clone(), entry.item.kind));
    session.shown = filter(&session.data, typed);
    session.selected = before
        .and_then(|(label, kind)| {
            session.shown.iter().position(|s| {
                let item = &session.data.entries[s.entry].item;
                item.label == label && item.kind == kind
            })
        })
        .unwrap_or(0);
    session.scroll = 0;
    keep_visible(session);
}

fn keep_visible(session: &mut Session) {
    let rows = super::popup::VISIBLE;
    if session.selected < session.scroll {
        session.scroll = session.selected;
    } else if session.selected >= session.scroll + rows {
        session.scroll = session.selected + 1 - rows;
    }
}

/// Replace candidates and their display indices together. Old indices must
/// never be used to read a shorter or reordered response.
fn replace_candidates(session: &mut Session, mut data: Completion, typed: &str) {
    let selected = session
        .selected_entry()
        .map(|entry| (entry.item.label.clone(), entry.item.kind));
    let resolved: std::collections::HashMap<_, _> = session
        .data
        .entries
        .iter()
        .filter(|entry| entry.resolved)
        .map(|entry| {
            (
                (entry.instance, entry.item.label.clone(), entry.item.kind),
                &entry.item,
            )
        })
        .collect();
    let resolving = session.resolving.take().and_then(|(index, handle)| {
        let old = session.data.entries.get(index)?;
        let index = data
            .entries
            .iter()
            .position(|entry| entry.instance == old.instance && entry.item.raw == old.item.raw)?;
        Some((index, handle))
    });
    for entry in std::sync::Arc::make_mut(&mut data.entries).iter_mut() {
        if let Some(item) =
            resolved.get(&(entry.instance, entry.item.label.clone(), entry.item.kind))
            && item.raw == entry.item.raw
        {
            entry.item = (*item).clone();
            entry.resolved = true;
        }
    }
    session.shown.clear();
    session.data = data;
    session.resolving = resolving;
    refilter(session, typed);
    if let Some((label, kind)) = selected
        && let Some(at) = session.shown.iter().position(|shown| {
            let item = &session.data.entries[shown.entry].item;
            item.label == label && item.kind == kind
        })
    {
        session.selected = at;
        keep_visible(session);
    }
}

/// Folds in what the servers answered so far.
pub fn tick(app: &mut AppState) -> bool {
    let text = app_text(app);
    let Some(session) = app.editor.language.completion.as_mut() else {
        return false;
    };
    let mut changed = false;
    if let Some(handle) = session.handle.clone() {
        let progress = handle.poll();
        // A tick comes with every message of every server. Nothing is read again
        // while the answers are the ones already read and the request goes on.
        let parts: Vec<usize> = progress
            .parts
            .iter()
            .map(|part| Arc::as_ptr(part) as usize)
            .collect();
        let unchanged = parts == session.last_parts && !progress.finished;
        let server_sources: Vec<(u64, usize, reply::CompletionList)> = if unchanged {
            Vec::new()
        } else {
            crate::app::perf::stage("completion.parse", || {
                progress
                    .parts
                    .iter()
                    .map(|part| {
                        (
                            part.instance,
                            part.rank,
                            reply::completion(&part.value, part.encoding),
                        )
                    })
                    .collect()
            })
        };
        if !unchanged && (!server_sources.is_empty() || progress.finished) {
            session.last_parts = parts;
            let mut sources = server_sources;
            sources.extend(session.external.iter().cloned());
            let word_start = session.data.word_start;
            let cursor = session.data.cursor;
            let merged = crate::app::perf::stage("completion.merge", || {
                Completion::merge(word_start, cursor, sources)
            });
            if progress.finished {
                session.handle = None;
            }
            let typed = typed_prefix(text, session);
            let count = merged.entries.len();
            crate::app::perf::stage_named(
                std::borrow::Cow::Owned(format!("completion.replace[{count} items]")),
                || replace_candidates(session, merged, &typed),
            );
            if session.shown.is_empty()
                && session.handle.is_none()
                && !session.data.incomplete
                && session.external_pending == 0
            {
                app.editor.language.completion = None;
            }
            changed = true;
        }
    }
    changed |= tick_resolve(app);
    changed
}

fn app_text(app: &AppState) -> Option<(Arc<String>, usize)> {
    let pane = app.workspace.active_pane();
    target(app, pane).map(|t| (t.text, t.cursor))
}

fn typed_prefix(text: Option<(Arc<String>, usize)>, session: &Session) -> String {
    text.and_then(|(text, cursor)| {
        let start = session.data.word_start;
        (start <= cursor && text.is_char_boundary(start) && text.is_char_boundary(cursor))
            .then(|| text[start..cursor].to_owned())
    })
    .unwrap_or_default()
}

fn tick_resolve(app: &mut AppState) -> bool {
    let Some(session) = app.editor.language.completion.as_mut() else {
        return false;
    };
    let Some((index, handle)) = session.resolving.clone() else {
        return false;
    };
    let progress = handle.poll();
    if !progress.finished {
        return false;
    }
    session.resolving = None;
    if let Some(part) = progress.parts.first()
        && let Some(mut item) = reply::completion_item(&part.value, part.encoding)
        && let Some(entry) = std::sync::Arc::make_mut(&mut session.data.entries).get_mut(index)
    {
        // Keep the unresolved source identity for matching later snapshots.
        item.raw = entry.item.raw.clone();
        entry.item = item;
        entry.resolved = true;
    }
    true
}

/// Moves the highlight by `delta` rows, wrapping.
pub fn move_selection(app: &mut AppState, delta: isize) {
    if let Some(session) = app.editor.language.completion.as_mut() {
        let len = session.shown.len() as isize;
        if len > 0 {
            session.selected = (session.selected as isize + delta).rem_euclid(len) as usize;
            keep_visible(session);
        }
    }
}

pub fn page(app: &mut AppState, delta: isize) {
    if let Some(session) = app.editor.language.completion.as_mut() {
        let len = session.shown.len() as isize;
        if len > 0 {
            session.selected = (session.selected as isize + delta).clamp(0, len - 1) as usize;
            keep_visible(session);
        }
    }
}

/// Asks the server of the highlighted item for its documentation, once.
pub fn resolve_selected(ctx: &AppContext, app: &mut AppState) {
    let pane = app.workspace.active_pane();
    let Some(t) = target(app, pane) else { return };
    let Some(session) = app.editor.language.completion.as_mut() else {
        return;
    };
    if session.resolving.is_some() {
        return;
    }
    let Some(shown) = session.shown.get(session.selected) else {
        return;
    };
    let index = shown.entry;
    let Some(entry) = session.data.entries.get(index) else {
        return;
    };
    if entry.resolved || entry.item.documentation.is_some() {
        return;
    }
    let Some(services) = services(ctx) else {
        return;
    };
    let handle = Arc::new(
        services.request(
            RequestSpec::new(
                Feature::CompletionResolve,
                t.resource.clone(),
                t.lsp_stamp(),
                0,
            )
            .extra(entry.item.raw.clone())
            .target(entry.instance),
        ),
    );
    session.resolving = Some((index, handle));
}

#[cfg(test)]
mod tests;
mod words;
pub use self::words::*;
mod offers;
pub use self::offers::*;
mod popup_view;
pub use self::popup_view::*;
mod accepting;
pub use self::accepting::*;
