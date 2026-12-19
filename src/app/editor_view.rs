//! Compose the pane scene and application intents; the viewport never sees root state.
use crate::app::context::AppContext;
use lgui::prelude::{State, UiRect};
use std::sync::Arc;

use super::{editor, state::AppState};
use crate::domain::identity::PaneId;
use crate::features::git::GitStoreSnapshot;
use crate::ui::editor_binding::{Binding, DocumentMeta, Event, Preedit, ViewDocument, ViewState};

pub(crate) fn menu(
    viewport: UiRect,
    editor_rect: UiRect,
    pos: (f32, f32),
    state: AppContext,
    focus: lgui::core::UiFocusHandle,
) -> lgui::prelude::Element {
    use crate::features::keymap::action::Action;
    use crate::ui::editor::menu::{self, Choice, Event, Item};
    use loog_editor_core::commands::Command;
    let app = state.get();
    let items = [
        ("Undo", Choice::Command(Command::Undo)),
        ("Redo", Choice::Command(Command::Redo)),
        ("Cut", Choice::Command(Command::Cut)),
        ("Copy", Choice::Command(Command::Copy)),
        ("Paste", Choice::Command(Command::Paste)),
        ("Select All", Choice::Command(Command::SelectAll)),
        ("Fold Selection", Choice::FoldSelection),
        ("Format Document", Choice::Format { selection: false }),
        ("Format Selection", Choice::Format { selection: true }),
    ]
    .into_iter()
    .map(|(label, choice)| Item {
        label,
        command: choice,
        shortcut: match choice {
            Choice::Command(command) => Action::for_editor_command(command),
            Choice::FoldSelection => Some(Action::FoldSelection),
            Choice::Format { selection: false } => Some(Action::Format),
            Choice::Format { selection: true } => Some(Action::FormatSelections),
        }
        .and_then(|action| crate::app::key_actions::editor_shortcut_label(&app, action))
        .unwrap_or_default(),
        enabled: app
            .workspace
            .active_editor()
            .is_some_and(|buffer| match choice {
                Choice::Command(Command::Undo) => buffer.can_undo(),
                Choice::Command(Command::Redo) => buffer.can_redo(),
                Choice::Command(Command::Copy | Command::Cut) => {
                    buffer.selections().iter().any(|s| s.range().is_some())
                        || matches!(
                            app.editor.vim.mode(),
                            loog_editor_core::vim::Mode::Visual(_)
                        )
                }
                // Only a selection over more than one line has lines to hide.
                Choice::FoldSelection => buffer.selections().iter().any(|s| {
                    s.range().is_some_and(|range| {
                        let text = buffer.buffer();
                        range.end <= text.len()
                            && text.line_of(range.start) < text.line_of(range.end - 1)
                    })
                }),
                Choice::Format { selection: true } => {
                    buffer.selections().iter().any(|s| s.range().is_some())
                }
                Choice::Format { selection: false } | Choice::Command(_) => true,
            }),
    })
    .collect();
    menu::render(
        viewport,
        pos,
        items,
        app.editor.menu_hover,
        std::sync::Arc::new(move |event| match event {
            Event::Close => state.update(|app| app.editor.menu = None),
            Event::Hover(index) => {
                state.try_update(|app| {
                    let changed = app.editor.menu_hover != Some(index);
                    app.editor.menu_hover = Some(index);
                    changed
                });
            }
            Event::Execute(choice, clipboard) => {
                match choice {
                    Choice::Command(command) => {
                        editor::execute_command(&state, command, editor_rect, clipboard)
                    }
                    Choice::FoldSelection => super::folding::command(
                        &state,
                        super::folding::FoldAction::FoldSelection,
                        editor_rect,
                    ),
                    Choice::Format { selection } => {
                        super::language_ui::refactor::format(&state, editor_rect, selection)
                    }
                }
                state.update(|app| app.editor.menu = None);
            }
        }),
        focus,
    )
}

fn view_document(app: &AppState, pane: PaneId, rect: UiRect) -> Option<ViewDocument> {
    let id = app.workspace.pane(pane)?.active()?;
    let document = app.workspace.view_document(id)?;
    let meta = app.workspace.meta(document)?;
    let value = app.workspace.editor(pane)?;
    Some(ViewDocument {
        folds: Arc::from([]),
        sticky: Arc::from([]),
        id,
        stamp: app.workspace.documents.get(&document)?.stamp(document),
        meta: DocumentMeta {
            resource: meta.resource.clone(),
            lang: meta.lang.clone(),
        },
        projection: super::editing::projection(app, id, rect),
        buffer: value.buffer().clone(),
        selection: value.selection_state(),
        secondary: value.secondary().to_vec(),
        scroll: app.workspace.scroll(pane),
    })
}

/// The source lines on screen, as a range.
fn visible_source_lines(rect: UiRect, doc: &ViewDocument) -> std::ops::Range<usize> {
    let left = rect.left
        + crate::ui::fonts::editor().gutter_w_for_lines(doc.buffer.line_count())
        + crate::ui::theme::CODE_PAD;
    let metrics = crate::ui::editor::projection::metrics(rect, left, &doc.buffer, &doc.projection);
    let rows = crate::ui::editor::view::visible_line_range(
        doc.scroll.1.clamp(0.0, metrics.max_y),
        rect.height(),
        doc.projection.len(),
    );
    if rows.is_empty() {
        0..0
    } else {
        doc.projection.source_line(rows.start)..doc.projection.source_line(rows.end - 1) + 1
    }
}

/// The headers pinned over the code at the document's scroll.
fn pinned_headers(rect: UiRect, doc: &ViewDocument) -> Arc<[crate::ui::editor::sticky::Slot]> {
    let left = rect.left
        + crate::ui::fonts::editor().gutter_w_for_lines(doc.buffer.line_count())
        + crate::ui::theme::CODE_PAD;
    let metrics = super::perf::stage("sticky.metrics", || {
        crate::ui::editor::projection::metrics(rect, left, &doc.buffer, &doc.projection)
    });
    super::sticky::pinned(
        doc.id,
        &doc.buffer,
        &doc.projection,
        doc.scroll.1.clamp(0.0, metrics.max_y),
        rect.height(),
    )
}

/// Whether the caret has a thousand bytes of word characters right before it or right after
/// it, so that the word it is in is longer than any name.
fn inside_a_long_word(buffer: &loog_editor_core::text::TextBuffer, caret: usize) -> bool {
    const REACH: usize = 1000;
    let word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let low = buffer.grapheme_floor(caret.saturating_sub(REACH));
    let high = buffer.grapheme_floor((caret + REACH).min(buffer.len()));
    (caret - low >= REACH - 8 && buffer.slice(low..caret).chars().all(word))
        || (high - caret >= REACH - 8 && buffer.slice(caret..high).chars().all(word))
}

/// The text whose other occurrences are tinted: the one selection or, with
/// none, the word the caret is in or just after, as VS Code does. The flag is
/// whether it is the caret's word.
fn occurrence_target(
    doc: &ViewDocument,
    selections: &[std::ops::Range<usize>],
) -> Option<(std::ops::Range<usize>, bool)> {
    match selections.len() {
        1 => Some((selections[0].clone(), false)),
        0 => {
            let buffer = &doc.buffer;
            let caret = doc.editor().cursor();
            // A "word" of a thousand characters or more is no name to look for elsewhere, and
            // finding out how long it is costs as much as it is long, on every frame.
            if inside_a_long_word(buffer, caret) {
                return None;
            }
            let is_word = |range: &std::ops::Range<usize>| {
                !range.is_empty()
                    && buffer
                        .slice(range.clone())
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_')
            };
            let here = buffer.word_range(caret);
            let word = if is_word(&here) {
                here
            } else {
                let before = buffer.word_range(buffer.prev_grapheme(caret));
                if before.end == caret && is_word(&before) {
                    before
                } else {
                    return None;
                }
            };
            Some((word, true))
        }
        _ => None,
    }
}

fn in_vim_view(app: &AppState, pane: PaneId, doc: &ViewDocument) -> bool {
    app.editor.vim.is_enabled()
        && app.editor.vim.view()
            == Some(loog_editor_core::vim::ViewKey {
                pane,
                document: doc.stamp.document,
                view: doc.id,
                input_generation: app.workspace.view(doc.id).map_or(0, |v| v.input_generation),
            })
}

fn in_repository(git: &GitStoreSnapshot, doc: &ViewDocument) -> bool {
    crate::features::git::location::git_path(&doc.meta.resource).is_some_and(|path| {
        git.repository_for_path(&path)
            .is_some_and(|value| value.relative_path(&path).is_some())
    })
}

fn selection_ranges(
    state: &super::state::editor::EditorState,
    doc: &ViewDocument,
    vim_view: bool,
) -> Vec<std::ops::Range<usize>> {
    vim_view
        .then(|| state.vim.highlights(&doc.buffer, doc.selection))
        .flatten()
        .unwrap_or_else(|| {
            doc.editor()
                .selections()
                .into_iter()
                .filter_map(|s| s.range())
                .collect()
        })
}

fn search_matches(
    state: &super::state::editor::EditorState,
    doc: &ViewDocument,
    visible_lines: &std::ops::Range<usize>,
) -> Vec<std::ops::Range<usize>> {
    if state.vim.is_enabled()
        && doc.buffer.len() <= 4 * 1024 * 1024
        && doc.buffer.max_line_display_width() <= 4096
    {
        state.vim.search_matches(&doc.buffer, visible_lines.clone())
    } else {
        Vec::new()
    }
}

/// Where the workspace search found its text in this document, for the lines on screen. They
/// are marked while the results stand, not only for the result that was clicked. A document
/// edited since the search is not marked: its results are about to be replaced, and their
/// offsets no longer fit.
fn workspace_matches(
    app: &AppState,
    doc: &ViewDocument,
    visible_lines: &std::ops::Range<usize>,
) -> Vec<std::ops::Range<usize>> {
    workspace_matches_of(
        app,
        (&doc.meta.resource, doc.stamp.document),
        (doc.buffer.version(), doc.buffer.len()),
        visible_lines,
    )
}

fn workspace_matches_of(
    app: &AppState,
    (resource, id): (
        &loog_workspace_api::ResourceRef,
        crate::domain::document::FileId,
    ),
    (version, len): (u64, usize),
    visible_lines: &std::ops::Range<usize>,
) -> Vec<std::ops::Range<usize>> {
    let status = app.search.model.status();
    let Some(applied) = status.applied_key.as_ref() else {
        return Vec::new();
    };
    if applied.spec.query.is_empty() || status.error.is_some() {
        return Vec::new();
    }
    let Some(file) = status
        .results
        .files
        .iter()
        .find(|file| file.path == *resource)
    else {
        return Vec::new();
    };
    let dirty = app
        .workspace
        .documents
        .get(&id)
        .is_some_and(|document| document.is_dirty());
    if dirty
        && !applied
            .versions
            .iter()
            .any(|(seen, seen_version)| seen == resource && *seen_version == version)
    {
        return Vec::new();
    }
    // Matches are in line order, so the lines on screen are a slice of them.
    let first = file
        .matches
        .partition_point(|found| found.line < visible_lines.start);
    file.matches[first..]
        .iter()
        .take_while(|found| found.line < visible_lines.end)
        .map(|found| found.range.clone())
        .filter(|range| range.end <= len)
        .collect()
}

/// Where the target appears in the whole document (the overview ruler shows
/// them all, and a lone word is not tinted; found once per caret move or
/// edit), and the other places it appears on screen, tinted as the symbol
/// under the caret is. A caret's own word is tinted too, once there is another.
fn occurrences(
    doc: &ViewDocument,
    pane: PaneId,
    (target, caret_word): &(std::ops::Range<usize>, bool),
    visible_lines: &std::ops::Range<usize>,
) -> (Arc<[usize]>, Arc<[std::ops::Range<usize>]>) {
    let lines: Arc<[usize]> = occurrence_lines(&doc.buffer, pane, target, *caret_word);
    let mut found = doc
        .buffer
        .other_occurrences(target.clone(), visible_lines.clone());
    if *caret_word && !lines.is_empty() {
        found.push(target.clone());
        found.sort_by_key(|range| range.start);
    }
    (lines, found.into())
}

type Changes = (
    std::collections::BTreeMap<usize, crate::domain::line_change::LineChange>,
    Vec<crate::ui::editor_binding::OverviewMark>,
);

fn change_marks(
    doc: &ViewDocument,
    git: &GitStoreSnapshot,
    visible_lines: &std::ops::Range<usize>,
) -> Option<Changes> {
    let changes = git
        .line_changes
        .get(&crate::features::git::location::git_path(
            &doc.meta.resource,
        )?)?;
    let line_changes = changes
        .range(visible_lines.start + 1..visible_lines.end + 1)
        .map(|(line, change)| (*line, *change))
        .collect();
    let marks = if changes.len() <= 10_000 {
        crate::ui::editor::view::change_marks(changes, doc.buffer.line_count())
    } else {
        Default::default()
    };
    Some((line_changes, marks))
}

fn conflicts_in_place(
    app: &AppState,
    git: &GitStoreSnapshot,
    doc: &ViewDocument,
) -> Option<Arc<[crate::features::git::conflict::ConflictRegion]>> {
    let regions = git
        .conflicts
        .get(&crate::features::git::location::git_path(
            &doc.meta.resource,
        )?)?;
    let saved = app.workspace.documents.get(&doc.stamp.document)?;
    let found = if saved.is_dirty() {
        crate::features::git::conflict::shifted(
            regions,
            &saved.saved_text,
            &doc.buffer.text_snapshot(),
        )
    } else {
        regions.to_vec()
    };
    let lines = doc.buffer.line_count();
    Some(
        found
            .into_iter()
            .filter(|region| {
                crate::features::git::conflict::markers_in_place(region, |n| {
                    ((1..=lines).contains(&n) && !doc.buffer.is_file_backed())
                        .then(|| doc.buffer.line(n - 1))
                })
            })
            .collect::<Vec<_>>()
            .into(),
    )
}

fn preedit_of(app: &AppState, pane: PaneId) -> Option<Preedit> {
    app.editor
        .ime
        .clone()
        .filter(|value| {
            app.workspace.pane_of(value.document) == Some(pane)
                && app.workspace.view(value.document).is_some_and(|v| {
                    v.accepts_text() && v.input_generation == value.input_generation
                })
        })
        .map(|value| Preedit {
            pane,
            document: value.document,
            text: value.text,
            cursor: value.cursor,
        })
}

pub(crate) fn snapshot(
    app: AppState,
    git: GitStoreSnapshot,
    pane: PaneId,
    rect: UiRect,
) -> ViewState {
    let focused_pane = app.workspace.active_pane() == pane;
    let mut document = super::perf::stage("snapshot.document", || view_document(&app, pane, rect));
    let has_repository = document
        .as_ref()
        .is_some_and(|doc| in_repository(&git, doc));
    let visible_lines = document
        .as_ref()
        .map(|doc| visible_source_lines(rect, doc))
        .unwrap_or(0..0);
    if let Some(doc) = document.as_mut() {
        doc.folds = super::perf::stage("snapshot.folds", || {
            super::folding::markers(&app, doc.id, &visible_lines)
        });
        doc.sticky = super::perf::stage("snapshot.sticky", || pinned_headers(rect, doc));
    }
    let state = &app.editor;
    let vim_view = document
        .as_ref()
        .is_some_and(|doc| in_vim_view(&app, pane, doc));
    let selections = document
        .as_ref()
        .map(|doc| selection_ranges(state, doc, vim_view))
        .unwrap_or_default();
    let search_matches = super::perf::stage("snapshot.search", || {
        document
            .as_ref()
            .map(|doc| {
                let mut found = search_matches(state, doc, &visible_lines);
                found.extend(workspace_matches(&app, doc, &visible_lines));
                found.extend(super::editor_find::highlights(
                    &app,
                    doc.stamp.document,
                    &visible_lines,
                ));
                found
            })
            .unwrap_or_default()
    });
    let ((occurrence_lines, selection_occurrences), (line_changes, overview_marks)) =
        super::perf::stage("snapshot.marks", || {
            let occurrences = document
                .as_ref()
                .and_then(|doc| {
                    let target = occurrence_target(doc, &selections)?;
                    Some(occurrences(doc, pane, &target, &visible_lines))
                })
                .unwrap_or_default();
            let changes = document
                .as_ref()
                .and_then(|doc| change_marks(doc, &git, &visible_lines))
                .unwrap_or_default();
            (occurrences, changes)
        });
    // Git read the saved file, so unsaved edits move the conflicts it found. A
    // saved edit changes the file before Git has read it again, so keep only
    // the conflicts whose markers are still where Git said.
    let conflicts = document
        .as_ref()
        .and_then(|doc| conflicts_in_place(&app, &git, doc))
        .unwrap_or_default();
    let peek_visible = state.editor_hunk_peek.as_ref().is_some_and(|peek| {
        document.as_ref().is_some_and(|doc| {
            peek.pane == pane
                && crate::features::git::location::git_path(&doc.meta.resource).as_deref()
                    == Some(peek.path.as_path())
        })
    });
    ViewState {
        pane,
        document,
        focused_pane,
        focused: state.focused,
        accepts_text: !state.vim.is_enabled() || state.vim.accepts_text(),
        cursor_shape: if vim_view {
            state.vim.cursor_shape()
        } else {
            loog_editor_core::vim::CursorShape::Bar
        },
        selections,
        search_matches,
        diagnostics: Arc::from(Vec::new()),
        smooth_caret: app.preferences.values().smooth_caret,
        dragging: state.drag.is_some(),
        caret_dragging: state.caret_dragging,
        preedit: preedit_of(&app, pane),
        editor_gutter_hover: state.editor_gutter_hover,
        editor_diagnostic_hover: state.editor_diagnostic_hover.clone(),
        editor_hovered: state.editor_hovered,
        scrollbar_revealed: state.scrollbar_reveal.shown,
        editor_vertical_scrollbar_dragging: state.editor_vertical_scrollbar_dragging,
        editor_horizontal_scrollbar_dragging: state.editor_horizontal_scrollbar_dragging,
        line_changes,
        overview_marks,
        conflicts,
        has_repository,
        peek_visible,
        hover: None,
        popup: None,
        snippet_choices: None,
        lightbulb: None,
        quickfix: None,
        language_peek: None,
        signature: None,
        symbol_highlights: selection_occurrences,
        occurrence_lines,
        link: None,
        inlay_hints: Arc::from(Vec::new()),
        inline_blame: None,
    }
}

/// What to show after the caret's line about the commit that last changed it.
///
/// Git blames the file on disk, so a file with unsaved edits shows nothing: its
/// lines no longer match what Git numbered.
fn inline_blame(
    reader: &AppContext,
    git: &GitStoreSnapshot,
    view: &ViewState,
) -> Option<(usize, Arc<str>)> {
    let document = view.document.as_ref().filter(|_| view.focused_pane)?;
    let app = reader.get();
    if !app.git.ui.inline_blame
        || app
            .workspace
            .documents
            .get(&document.stamp.document)?
            .is_dirty()
    {
        return None;
    }
    let path = crate::features::git::location::git_path(&document.meta.resource)?;
    let repository = git.repository_for_path(&path)?;
    let relative = repository.relative_path(&path)?;
    if relative.as_os_str().is_empty() {
        return None;
    }
    let key = crate::features::git::blame::BlameKey {
        path,
        head: repository.head_oid.clone(),
        revision: (document.stamp.incarnation, document.stamp.version),
    };
    let Some(lines) = app.git.model.blame(&key) else {
        super::git::request_blame(reader, key, repository.worktree_root.clone(), relative);
        return None;
    };
    let buffer = document.editor();
    let line = buffer.line_of(buffer.cursor());
    let found = lines.get(line)?;
    let label = if crate::features::git::blame::is_uncommitted(found) {
        crate::features::localization::tr("Not committed yet").to_string()
    } else {
        format!(
            "{}, {} · {}",
            found.author,
            crate::ui::git::panel::relative_time(found.author_time),
            found.summary
        )
    };
    Some((line, label.into()))
}

/// The pane's state with the language overlays (hover, popups, hints,
/// diagnostics) laid over the editor snapshot.
fn view(
    reader: &AppContext,
    git: &State<GitStoreSnapshot>,
    pane: PaneId,
    rect: UiRect,
) -> ViewState {
    let mut view = super::perf::stage("view.snapshot", || {
        snapshot(reader.get(), git.get(), pane, rect)
    });
    if let Some(document) = &view.document {
        view.hover = reader
            .get()
            .editor
            .language
            .hover
            .card_for(pane, &document.stamp)
            .map(|card| crate::ui::editor_binding::HoverView {
                anchor: card.anchor.clone(),
                name: card.name.clone(),
                kind: card.kind,
                server: card.server.clone(),
                docs: card.documentation.clone().into(),
            });
        view.link = super::language_ui::link::word_for(&reader.get(), pane, &document.stamp);
    }
    if view.document.is_some() {
        language_overlays(&mut view, reader, pane);
    }
    view.inline_blame = inline_blame(reader, &git.get(), &view);
    if let Some(document) = &view.document
        && let Some(services) = reader.services().and_then(|r| r.language_services())
        && let Some(found) = super::perf::stage("view.diagnostics", || {
            services
                .results(&document.meta.resource, &document.stamp)
                .diagnostics
        })
    {
        view.diagnostics = found;
    }
    bind_cards(&mut view, reader);
    view
}

fn language_overlays(view: &mut ViewState, reader: &AppContext, pane: PaneId) {
    let Some(document) = &view.document else {
        return;
    };
    let app = reader.get();
    view.popup = super::perf::stage("view.popup", || {
        super::language_ui::popup_view(&app, pane, &document.stamp)
    });
    view.snippet_choices = super::language_ui::snippet_session::choice_view(&app, pane);
    view.signature = super::language_ui::signature_view(&app, pane);
    view.lightbulb = super::language_ui::lightbulb::for_view(reader, &app, pane);
    view.quickfix = super::language_ui::quickfix::view(reader, &app, pane);
    view.language_peek = super::language_ui::peek::view(&app, pane);
    view.inlay_hints = app
        .editor
        .language
        .inlay
        .for_view(pane, &document.stamp)
        .unwrap_or_else(|| Arc::from(Vec::new()));
    // The servers' tint only exists with no selection; a selection keeps its
    // own occurrences.
    if let Some(found) = app
        .editor
        .language
        .highlights
        .for_view(pane, &document.stamp)
    {
        view.symbol_highlights = found;
    }
}

/// Hands the cards' markdown to the service, which keeps it rendered.
fn bind_cards(view: &mut ViewState, reader: &AppContext) {
    let Some(document) = &view.document else {
        return;
    };
    let Some(service) = reader.services().and_then(|runtime| runtime.markdown()) else {
        return;
    };
    let generation = reader
        .get()
        .workspace
        .view(document.id)
        .map_or(0, |view| view.input_generation);
    let mut slots = std::collections::HashSet::new();
    if let Some(hover) = view.hover.as_mut() {
        slots.insert(1);
        hover.docs = service.bind_card(document.id, generation, 1, hover.docs.clone());
    }
    if let Some((_, signature)) = view.signature.as_mut()
        && let Some(docs) = signature.docs.take()
    {
        slots.insert(3);
        signature.docs = Some(service.bind_card(document.id, generation, 3, docs));
    }
    service.retain_cards(document.id, &slots);
}

pub(crate) fn binding(
    state: AppContext,
    git: State<GitStoreSnapshot>,
    pane: PaneId,
    rect: UiRect,
) -> Binding {
    // A link that placed the caret scrolls to it once the pane's size is known.
    super::deeplink::reveal(&state, pane, rect);
    let input_owner = state
        .get()
        .workspace
        .pane(pane)
        .and_then(|p| p.active())
        .and_then(|id| {
            state
                .get()
                .workspace
                .view(id)
                .map(|v| (id, v.input_generation))
        });
    let reader = state.clone();
    let read_git = git.clone();
    let dispatcher = state.clone();
    let overlay_git = git.clone();
    let syntax_state = state.clone();
    let binding = Binding::new(
        move || view(&reader, &read_git, pane, rect),
        move |event| on_event(&dispatcher, &git, input_owner, pane, rect, event),
        move |placement| hunk_peek_overlay(&state, &overlay_git, pane, placement),
    )
    .with_highlights(move |document, windows| {
        syntax_state
            .services()
            .and_then(|runtime| runtime.highlighter())
            .map_or_else(Vec::new, |highlighter| {
                let mut tokens = if super::syntax_window::is_windowed(&document.buffer) {
                    highlighter
                        .chunks
                        .query(&highlighter.worker, pane, document, windows)
                } else {
                    super::perf::stage("view.syntax-query", || {
                        highlighter.worker.query(
                            pane,
                            document.stamp,
                            crate::features::syntax::Source::new(&document.buffer),
                            document.meta.lang.clone(),
                            windows,
                        )
                    })
                };
                overlay_semantic(&syntax_state, document, &mut tokens);
                tokens
            })
    });
    #[cfg(feature = "editor-bench")]
    let binding = if super::editor_bench::timing::enabled() {
        use crate::ui::editor_binding::RenderStage;
        binding.with_render_timing(|stage, elapsed| {
            let name = match stage {
                RenderStage::Geometry => "view.geometry",
                RenderStage::CodeLayout => "view.code-layout",
                RenderStage::CodeRow => "code.row",
                RenderStage::CodeDecor => "code.decor",
                RenderStage::CodeSpans => "code.spans",
                RenderStage::CodeShape => "code.shape",
            };
            super::editor_bench::timing::record(name, elapsed);
        })
    } else {
        binding
    };
    binding
}

/// The server's semantic tokens, when they describe exactly this text, are
/// drawn over the syntax tree's classes.
fn overlay_semantic(
    state: &AppContext,
    document: &ViewDocument,
    tokens: &mut [crate::features::syntax::WindowTokens],
) {
    if state
        .get()
        .preferences
        .values()
        .language_features
        .semantic_highlighting
        == "combined"
        && let Some(semantic) = state
            .services()
            .and_then(|runtime| runtime.language_services())
            .and_then(|services| {
                services.semantic_colours(
                    &document.meta.resource,
                    &document.stamp,
                    &crate::features::syntax::Source::new(&document.buffer),
                )
            })
            .filter(|spans| !spans.is_empty())
    {
        for window in tokens {
            let composed = crate::features::language_service::semantic::compose(
                &window.spans,
                &semantic,
                window.range.clone(),
            );
            window.spans = composed.into();
        }
    }
}

/// Git loading and navigation stay in application composition.
fn hunk_peek_overlay(
    state: &AppContext,
    git: &State<GitStoreSnapshot>,
    pane: PaneId,
    placement: crate::ui::editor_binding::PeekPlacement,
) -> Option<lgui::prelude::Element> {
    let app = state.get();
    let meta = app
        .workspace
        .pane(pane)
        .and_then(|value| value.active())
        .and_then(|id| app.workspace.view_meta(id))?;
    let path = &crate::features::git::location::git_path(&meta.resource)?;
    let peek = app
        .editor
        .editor_hunk_peek
        .as_ref()
        .filter(|peek| peek.pane == pane && peek.path == *path)?;
    let store = git.get();
    let repo = store.repository_for_path(path)?;
    let relative = repo.relative_path(path)?;
    Some(crate::ui::git::hunk_peek::render(
        peek,
        crate::ui::git::hunk_peek::PeekContext {
            pane,
            rect: placement.rect,
            code_left: placement.code_left,
            code_right: placement.rect.right - crate::ui::editor::view::SCROLLBAR_SIZE,
            scroll_y: placement.scroll_y,
            max_y: placement.metrics.max_y,
            viewport_h: placement.metrics.viewport_h,
            path,
            root: &repo.worktree_root,
            relative: &relative,
            changes: store.line_changes.get(path),
        },
        &super::git_view::binding(state, git),
    ))
}

fn on_event(
    dispatcher: &AppContext,
    git: &State<GitStoreSnapshot>,
    input_owner: Option<(crate::domain::identity::ViewId, u64)>,
    pane: PaneId,
    rect: UiRect,
    event: Event,
) {
    let current = dispatcher
        .get()
        .workspace
        .pane(pane)
        .and_then(|p| p.active())
        .and_then(|id| {
            dispatcher
                .get()
                .workspace
                .view(id)
                .filter(|v| v.presentation == crate::domain::view::Presentation::Source)
                .map(|v| (id, v.input_generation))
        });
    if current != input_owner || current.is_none() {
        return;
    }
    if let Event::Peek { line } = event {
        toggle_hunk_peek(dispatcher, git, pane, line);
        return;
    }
    // A click on the word shown as a link goes to where it is defined.
    if let Event::PointerDown {
        point,
        button: lgui::core::PointerButton::Left,
        code_left,
        metrics,
        ..
    } = &event
    {
        let app = dispatcher.get();
        if let Some(offset) = hover_offset(&app, pane, rect, *code_left, *metrics, *point)
            && let Some(goal) = super::language_ui::link::click_target(&app, offset)
        {
            drop(app);
            super::language_ui::link::follow(dispatcher, goal, offset, rect);
            return;
        }
    }
    language_event(dispatcher, pane, rect, event);
}

fn toggle_hunk_peek(
    dispatcher: &AppContext,
    git: &State<GitStoreSnapshot>,
    pane: PaneId,
    line: usize,
) {
    let app = dispatcher.get();
    let Some(meta) = app
        .workspace
        .pane(pane)
        .and_then(|value| value.active())
        .and_then(|id| app.workspace.view_meta(id))
    else {
        return;
    };
    let store = git.get();
    if let Some(path) = crate::features::git::location::git_path(&meta.resource)
        && let Some(repo) = store.repository_for_path(&path)
        && let Some(relative) = repo.relative_path(&path)
    {
        super::git_peek::toggle(
            dispatcher,
            pane,
            path.clone(),
            repo.worktree_root.clone(),
            relative,
            line,
        );
    }
}

fn hover_move(
    dispatcher: &AppContext,
    pane: PaneId,
    rect: UiRect,
    code_left: f32,
    metrics: crate::ui::editor::view::ScrollMetrics,
    point: (f32, f32),
) {
    // Selecting in the card: moving off it must not take it away.
    if dispatcher.get().editor.language.hover.pressing {
        return;
    }
    let mut armed = None;
    dispatcher.try_update(|app| {
        let offset = hover_offset(app, pane, rect, code_left, metrics, point);
        let had = !app.editor.language.hover.is_idle();
        armed = super::language_ui::hover::pointer_over(app, pane, offset);
        had != !app.editor.language.hover.is_idle() || armed.is_some()
    });
    if let Some(rest) = armed {
        super::language_ui::hover::arm(dispatcher, rest);
    }
}

fn open_diagnostic_link(dispatcher: &AppContext, pane: PaneId, url: String) {
    let app = dispatcher.get();
    let valid = super::language_ui::target(&app, pane)
        .and_then(|t| {
            super::language_ui::services(dispatcher)
                .and_then(|s| s.results(&t.resource, &t.stamp).diagnostics)
        })
        .is_some_and(|ds| {
            ds.iter()
                .any(|d| d.documentation_url.as_deref() == Some(url.as_str()))
        });
    if valid
        && (url.starts_with("https://") || url.starts_with("http://"))
        && !url.contains('\0')
        && let Err(error) = crate::infrastructure::update::open_page(&url)
    {
        dispatcher.update(|app| {
            app.show_error(format!("Could not open diagnostic documentation: {error}"))
        });
    }
}

/// The events the language overlays answer; the rest go to [`dispatch`].
fn language_event(dispatcher: &AppContext, pane: PaneId, rect: UiRect, event: Event) {
    match event {
        Event::HoverMove {
            point,
            code_left,
            metrics,
        } => hover_move(dispatcher, pane, rect, code_left, metrics, point),
        Event::Popup(popup_event) => super::language_ui::popup_event(dispatcher, popup_event, rect),
        Event::SnippetChoice { revision, event } => {
            dispatcher.try_update(|app| {
                super::language_ui::snippet_session::choice_event(app, revision, event)
            });
        }
        Event::ResolveConflict { region, resolution } => {
            super::git_conflict::resolve(dispatcher, pane, rect, &region, resolution)
        }
        Event::CodeActions { revision } => {
            dispatcher.try_update(|app| {
                super::language_ui::lightbulb::open(dispatcher, app, pane, revision)
            });
        }
        Event::QuickFix { revision, index } => {
            super::language_ui::quickfix::choose(dispatcher, pane, revision, index, rect)
        }
        Event::PeekOpen { revision } => super::language_ui::peek::jump(dispatcher, revision, rect),
        Event::DiagnosticLink(url) => open_diagnostic_link(dispatcher, pane, url),
        Event::HoverPress(pressing) => {
            dispatcher.try_update(|app| {
                let hover = &mut app.editor.language.hover;
                let changed = hover.pressing != pressing;
                hover.pressing = pressing;
                changed
            });
        }
        Event::HoverSelect(text) => {
            dispatcher.try_update(|app| {
                let hover = &mut app.editor.language.hover;
                let changed = hover.selection != text;
                hover.selection = text;
                changed
            });
        }
        Event::SignatureSelect { revision, text } => {
            dispatcher.try_update(|app| {
                let next = text.map(|text| (revision, text));
                let changed = app.editor.language.signature_selection != next;
                app.editor.language.signature_selection = next;
                changed
            });
        }
        Event::HoverCopy(clipboard) => {
            let text = dispatcher
                .get()
                .editor
                .language
                .hover
                .card
                .as_ref()
                .and_then(|card| super::language_ui::hover::signature(&card.documentation.text));
            copy_signature(dispatcher, &clipboard, text);
        }
        Event::DiagnosticCopy(clipboard, messages) => {
            copy_signature(dispatcher, &clipboard, Some(messages));
        }
        Event::HoverAction(action) => super::language_ui::hover::run(dispatcher, action, rect),
        Event::SignatureCopy(clipboard) => {
            let text = super::language_ui::signature::active_label(&dispatcher.get(), pane);
            copy_signature(dispatcher, &clipboard, text);
        }
        Event::SignatureAction(action) => {
            super::language_ui::signature::run(dispatcher, action, rect)
        }
        Event::OpenLink(url) => super::language_ui::open_link(dispatcher, url),
        Event::PeekClose { revision } => {
            dispatcher.update(|app| {
                if super::language_ui::peek::view(app, pane).is_some_and(|v| v.revision == revision)
                {
                    super::language_ui::peek::close(app);
                }
            });
        }
        Event::Text(text) if super::language_ui::keys::takes_text(&dispatcher.get()) => {
            super::language_ui::keys::type_text(dispatcher, &text, rect);
        }
        Event::HoverLeave => {
            if !dispatcher.get().editor.language.hover.pressing {
                dispatcher.try_update(super::language_ui::hover::clear);
            }
        }
        event => {
            dispatcher.try_update(|app| dispatch(app, pane, rect, event));
        }
    }
}

pub(crate) fn dispatch(app: &mut AppState, pane: PaneId, rect: UiRect, event: Event) -> bool {
    match event {
        Event::Fold { view, stamp, start } => {
            return super::folding::toggle(app, view, stamp, start, rect);
        }
        Event::StickyJump { view, stamp, line } => {
            return editor::jump_to_header(app, pane, view, stamp, line, rect);
        }
        Event::Signature { revision, forward } => {
            return super::language_ui::signature::step(app, forward, Some(revision));
        }
        Event::PointerDown {
            document,
            point,
            button,
            code_left,
            metrics,
        } => {
            if app.workspace.pane(pane).and_then(|value| value.active()) != Some(document) {
                return false;
            }
            // The references panel has no close button: a press in the code ends it.
            if app
                .editor
                .language
                .popup
                .as_ref()
                .is_some_and(|p| p.kind == super::language_ui::popup::Kind::References)
            {
                app.editor.language.close_popups();
            }
            let press = editor::Press {
                pane,
                id: document,
                point,
                button,
            };
            editor::pointer_down(app, rect, code_left, metrics, press);
        }
        Event::PointerDrag(point) => {
            if let Some(drag) = app.editor.drag.as_mut() {
                app.editor.caret_dragging = true;
                drag.point = point;
            }
            editor::update_drag_selection(app, rect);
        }
        Event::PointerUp => app.editor.drag = None,
        Event::Wheel { x, y, metrics } => wheel(app, pane, (x, y), metrics),
        Event::Zoom(steps) => app.zoom_editor_steps(steps),
        Event::GutterHover(hovered) => {
            let changed = app.editor.editor_gutter_hover != hovered;
            app.editor.editor_gutter_hover = hovered;
            return changed;
        }
        Event::DiagnosticHover(hovered) => {
            // A selection started in the card is finished first.
            if app.editor.language.hover.pressing {
                return false;
            }
            let changed = app.editor.editor_diagnostic_hover != hovered;
            if changed {
                app.editor.language.hover.selection = None;
            }
            app.editor.editor_diagnostic_hover = hovered;
            return changed;
        }
        Event::Text(text) => {
            app.editor.editor_diagnostic_hover = None;
            super::language_ui::hover::clear(app);
            editor::insert_text(app, &text, rect)
        }
        Event::Composition { text, cursor } => editor::update_composition(app, &text, cursor),
        Event::CompositionEnd => app.editor.ime = None,
        Event::Focus => app.editor.focused = true,
        Event::Blur => {
            app.editor.focused = false;
            app.editor.drag = None;
            app.editor.ime = None;
            if let Some(mut value) = app.workspace.active_editor_mut() {
                value.break_undo_group();
            }
        }
        event @ (Event::ScrollbarDown { .. }
        | Event::ScrollbarDrag { .. }
        | Event::ScrollbarUp { .. }) => scrollbar(app, pane, event),
        Event::Peek { .. }
        | Event::HoverMove { .. }
        | Event::HoverLeave
        | Event::Popup(_)
        | Event::SnippetChoice { .. }
        | Event::CodeActions { .. }
        | Event::ResolveConflict { .. }
        | Event::QuickFix { .. }
        | Event::PeekOpen { .. }
        | Event::PeekClose { .. }
        | Event::DiagnosticLink(_)
        | Event::OpenLink(_)
        | Event::HoverAction(_)
        | Event::HoverCopy(_)
        | Event::DiagnosticCopy(..)
        | Event::SignatureAction(_)
        | Event::SignatureCopy(_)
        | Event::HoverSelect(_)
        | Event::SignatureSelect { .. }
        | Event::HoverPress(_) => {
            return false;
        }
    }
    true
}

fn wheel(
    app: &mut AppState,
    pane: PaneId,
    (x, y): (f32, f32),
    metrics: crate::ui::editor::view::ScrollMetrics,
) {
    // The card belongs to where the pointer was; scrolling moves the text.
    app.editor.editor_diagnostic_hover = None;
    super::language_ui::hover::clear(app);
    let (x, y) = if app.editor.modifiers.shift() {
        (x + y, 0.0)
    } else {
        (x, y)
    };
    let (sx, sy) = app.workspace.scroll(pane);
    app.workspace.set_scroll(
        pane,
        (sx - x).clamp(0.0, metrics.max_x),
        (sy - y).clamp(0.0, metrics.max_y),
    );
}

fn scrollbar(app: &mut AppState, pane: PaneId, event: Event) {
    match event {
        Event::ScrollbarDown {
            vertical,
            offset,
            position,
        } => {
            app.workspace.activate_pane(pane);
            if vertical {
                app.editor.editor_vertical_scrollbar_dragging = true;
                app.editor.editor_vertical_scrollbar_drag_offset = offset;
            } else {
                app.editor.editor_horizontal_scrollbar_dragging = true;
                app.editor.editor_horizontal_scrollbar_drag_offset = offset;
            }
            if let Some(value) = position {
                let (x, y) = app.workspace.scroll(pane);
                app.workspace.set_scroll(
                    pane,
                    if vertical { x } else { value },
                    if vertical { value } else { y },
                );
            }
        }
        Event::ScrollbarDrag {
            vertical,
            pointer,
            start,
            travel,
            max,
        } => {
            let offset = if vertical {
                app.editor.editor_vertical_scrollbar_drag_offset
            } else {
                app.editor.editor_horizontal_scrollbar_drag_offset
            };
            let value = crate::ui::editor::view::scroll_from_thumb(
                (pointer - start - offset).clamp(0.0, travel),
                travel,
                max,
            );
            let (x, y) = app.workspace.scroll(pane);
            app.workspace.set_scroll(
                pane,
                if vertical { x } else { value },
                if vertical { value } else { y },
            );
        }
        Event::ScrollbarUp { vertical } => {
            if vertical {
                app.editor.editor_vertical_scrollbar_dragging = false;
            } else {
                app.editor.editor_horizontal_scrollbar_dragging = false;
            }
        }
        _ => {}
    }
}

/// Puts a card's signature on the clipboard. The card's button then reads
/// "Copied" for a moment, and is drawn again once that has run out.
fn copy_signature(
    state: &AppContext,
    clipboard: &lgui::services::ClipboardHandle,
    text: Option<String>,
) {
    let Some(text) = text else { return };
    if let Err(error) = clipboard.write_text(&text) {
        state.update(|app| app.show_error(format!("Clipboard: {error}")));
        return;
    }
    crate::ui::editor::chrome::mark_copied();
    state.try_update(|_| true);
    let refresh = state.clone();
    std::thread::spawn(move || {
        std::thread::sleep(
            crate::ui::editor::chrome::COPIED_FOR + std::time::Duration::from_millis(50),
        );
        refresh.try_update(|_| true);
    });
}

/// The text offset under the pointer, if it is over the text of a line and not
/// the empty space beyond its end.
fn hover_offset(
    app: &AppState,
    pane: PaneId,
    rect: UiRect,
    code_left: f32,
    metrics: crate::ui::editor::view::ScrollMetrics,
    point: (f32, f32),
) -> Option<usize> {
    use crate::ui::editor::projection as projected;
    if point.0 < code_left {
        return None;
    }
    let (sx, sy) = app.workspace.scroll(pane);
    let buffer = app.workspace.editor(pane)?;
    let view = app.workspace.pane(pane)?.active()?;
    let map = super::editing::projection(app, view, rect);
    let (offset, _) = projected::hit(
        &buffer,
        &map,
        rect,
        code_left,
        metrics,
        (sx, sy),
        (point.0, point.1),
    );
    let row = projected::point_row(&map, rect, sy, point.1);
    let end = map.row(&buffer, row).range.end;
    if offset >= end {
        let edge = projected::caret(
            &buffer,
            &map,
            loog_editor_core::text::Selection {
                cursor: end,
                wrap_affinity: loog_editor_core::text::Assoc::Before,
                ..Default::default()
            },
            code_left,
            rect.top,
            sx,
            metrics.viewport_w,
        )
        .0 - sx;
        if point.0 > edge + 1.0 {
            return None;
        }
    }
    Some(offset)
}

/// The source lines where `target` appears in the whole document, plus its own
/// line for a caret's word, or none when it appears nowhere else. Documents
/// above 4 MiB and file-backed ones are skipped. The last answer is kept, so a
/// repaint with the caret where it was costs nothing.
fn occurrence_lines(
    buffer: &loog_editor_core::text::TextBuffer,
    pane: loog_editor_core::identity::PaneId,
    target: &std::ops::Range<usize>,
    caret_word: bool,
) -> Arc<[usize]> {
    type Key = (loog_editor_core::identity::PaneId, u64, usize, usize);
    thread_local! {
        static LAST: std::cell::RefCell<Option<(Key, Arc<[usize]>)>> =
            const { std::cell::RefCell::new(None) };
    }
    if buffer.len() > 4 * 1024 * 1024 {
        return Arc::from(Vec::new());
    }
    let key = (pane, buffer.version(), target.start, target.end);
    if let Some((cached, lines)) = LAST.with(|last| last.borrow().clone())
        && cached == key
    {
        return lines;
    }
    let others = buffer.other_occurrences(target.clone(), 0..buffer.line_count());
    let mut lines: Vec<usize> = others
        .iter()
        .map(|range| buffer.line_of(range.start))
        .collect();
    if !lines.is_empty() && caret_word {
        lines.push(buffer.line_of(target.start));
    }
    lines.sort_unstable();
    lines.dedup();
    let lines: Arc<[usize]> = lines.into();
    LAST.with(|last| *last.borrow_mut() = Some((key, lines.clone())));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::line_change::LineChange;
    use crate::domain::pane_layout::Direction;
    use lgui::core::PointerButton;
    use std::collections::BTreeMap;

    const RECT: UiRect = UiRect {
        left: 0.0,
        top: 0.0,
        right: 500.0,
        bottom: 120.0,
    };
    fn document(contents: &str) -> AppState {
        let mut app = AppState::new();
        app.workspace.open_path("first.txt".into(), contents.into());
        app
    }

    #[test]
    fn inactive_pane_snapshot_keeps_its_own_selection_scroll_and_ime() {
        let mut app = document(&"some text\n".repeat(120));
        let left = app.workspace.active_pane();
        let id = app.workspace.active().unwrap();
        app.workspace.editor_mut(left).unwrap().select_range(0..3);
        app.workspace.set_scroll(left, 17.0, 48.0);
        let right = app.workspace.split(left, Direction::Right).unwrap();
        let right_view = app.workspace.active().unwrap();
        app.workspace.editor_mut(right).unwrap().select_range(5..9);
        app.workspace.set_scroll(right, 30.0, 200.0);
        dispatch(
            &mut app,
            right,
            RECT,
            Event::Composition {
                text: "ni".into(),
                cursor: Some(0..0),
            },
        );
        let scene = snapshot(app.clone(), GitStoreSnapshot::default(), left, RECT);
        assert!(!scene.focused_pane);
        let doc = scene.document.as_ref().unwrap();
        assert_eq!(doc.id, id);
        assert_eq!(doc.editor().selection(), Some(0..3));
        assert_eq!(doc.scroll, (17.0, 48.0));
        assert!(scene.preedit_for(left, id).is_none());
        let scene = snapshot(app, GitStoreSnapshot::default(), right, RECT);
        assert!(scene.focused_pane);
        assert_eq!(
            scene.document.as_ref().unwrap().editor().selection(),
            Some(5..9)
        );
        assert!(scene.preedit_for(right, right_view).is_some());
    }

    #[test]
    fn snapshot_bounds_gutter_changes_but_keeps_the_full_overview() {
        let app = document(&"line\n".repeat(400));
        let pane = app.workspace.active_pane();
        let git = GitStoreSnapshot {
            line_changes: BTreeMap::from([
                (
                    "first.txt".into(),
                    (1..=400).map(|line| (line, LineChange::Added)).collect(),
                ),
                (
                    "unrelated.txt".into(),
                    BTreeMap::from([(1, LineChange::Deleted)]),
                ),
            ])
            .into(),
            ..Default::default()
        };
        let scene = snapshot(app, git, pane, RECT);
        assert!(!scene.line_changes.is_empty());
        assert!(scene.line_changes.len() < 20);
        assert!(
            scene
                .line_changes
                .values()
                .all(|value| *value == LineChange::Added)
        );
        assert_eq!(scene.overview_marks.len(), 1);
        assert_eq!(scene.overview_marks[0].lines, 400);
    }

    #[test]
    fn the_word_under_the_caret_is_tinted_with_its_other_occurrences_and_marked_on_the_ruler() {
        // Offsets: "let length" is 0..10, so 6 is inside `length` and 10 is just after it.
        let text = "let length = 1;\nlet other = length + 2;\nlength;\nlet solo = 3;\n";
        let words: Vec<std::ops::Range<usize>> = text
            .match_indices("length")
            .map(|(start, found)| start..start + found.len())
            .collect();
        for caret in [6, 10] {
            let mut app = document(text);
            app.workspace.active_editor_mut().unwrap().set_cursor(caret);
            let pane = app.workspace.active_pane();
            let scene = snapshot(app, GitStoreSnapshot::default(), pane, RECT);
            assert_eq!(&*scene.symbol_highlights, &words[..], "caret {caret}");
            assert_eq!(&*scene.occurrence_lines, &[0, 1, 2], "caret {caret}");
        }

        // A word that appears once has nothing to match, and its own tint alone
        // would say nothing.
        let mut app = document(text);
        let solo = text.find("solo").unwrap() + 1;
        app.workspace.active_editor_mut().unwrap().set_cursor(solo);
        let pane = app.workspace.active_pane();
        let scene = snapshot(app, GitStoreSnapshot::default(), pane, RECT);
        assert!(scene.symbol_highlights.is_empty());
        assert!(scene.occurrence_lines.is_empty());

        // In the space between `length` and `=` there is no word to follow.
        let mut app = document(text);
        app.workspace.active_editor_mut().unwrap().set_cursor(11);
        let pane = app.workspace.active_pane();
        let scene = snapshot(app, GitStoreSnapshot::default(), pane, RECT);
        assert!(scene.symbol_highlights.is_empty());
    }
    #[test]
    fn snapshot_moves_git_conflicts_for_unsaved_edits() {
        use crate::features::git::conflict::ConflictRegion;
        let mut app = document(
            "a
<<<<<<< x
L
=======
R
>>>>>>> y
",
        );
        let pane = app.workspace.active_pane();
        let region = ConflictRegion {
            start: 2,
            current: 3..4,
            separator: 4,
            incoming: 5..6,
            end: 6,
        };
        let git = || GitStoreSnapshot {
            conflicts: BTreeMap::from([(
                "first.txt".into(),
                std::sync::Arc::from(vec![region.clone()]),
            )])
            .into(),
            ..Default::default()
        };
        let saved = snapshot(app.clone(), git(), pane, RECT);
        assert_eq!(saved.conflicts.as_ref(), std::slice::from_ref(&region));

        // A line typed above moves the conflict down; one typed inside drops it.
        app.workspace
            .editor_mut(pane)
            .unwrap()
            .replace(
                0..0,
                "new
",
                loog_editor_core::text::EditKind::Other,
            )
            .unwrap();
        let above = snapshot(app.clone(), git(), pane, RECT);
        assert_eq!(above.conflicts[0].start, 3);
        let inside = app.workspace.editor(pane).unwrap().buffer().line_start(4);
        app.workspace
            .editor_mut(pane)
            .unwrap()
            .replace(inside..inside, "x", loog_editor_core::text::EditKind::Other)
            .unwrap();
        assert!(snapshot(app, git(), pane, RECT).conflicts.is_empty());
    }

    #[test]
    fn a_saved_resolution_hides_the_conflict_before_git_has_looked_again() {
        use crate::features::git::conflict::ConflictRegion;
        let mut app = document("x\n<<<<<<< a\nL\n=======\nR\n>>>>>>> b\nz\n");
        let pane = app.workspace.active_pane();
        let id = app.workspace.active().unwrap();
        let git = || GitStoreSnapshot {
            conflicts: BTreeMap::from([(
                "first.txt".into(),
                std::sync::Arc::from(vec![ConflictRegion {
                    start: 2,
                    current: 3..4,
                    separator: 4,
                    incoming: 5..6,
                    end: 6,
                }]),
            )])
            .into(),
            ..Default::default()
        };
        assert_eq!(snapshot(app.clone(), git(), pane, RECT).conflicts.len(), 1);

        // Accepting the current side and saving: the text matches the disk
        // again, but the snapshot still holds the positions Git found before.
        let resolved = "x\nL\nz\n";
        let length = app.workspace.editor(pane).unwrap().buffer().len();
        app.workspace
            .editor_mut(pane)
            .unwrap()
            .replace(0..length, resolved, loog_editor_core::text::EditKind::Other)
            .unwrap();
        let document = app.workspace.view_document(id).unwrap();
        let saved = app.workspace.editor(pane).unwrap().buffer().text_snapshot();
        app.workspace
            .documents
            .get_mut(&document)
            .unwrap()
            .saved_text = saved;
        assert!(snapshot(app, git(), pane, RECT).conflicts.is_empty());
    }

    #[test]
    fn a_pointer_event_from_a_replaced_document_cannot_move_the_new_selection() {
        let mut app = document("first");
        let pane = app.workspace.active_pane();
        let old = app.workspace.active().unwrap();
        app.workspace
            .open_path("second.txt".into(), "second".into());
        app.workspace
            .active_editor_mut()
            .unwrap()
            .select_range(1..4);
        let before = app.workspace.active_editor().unwrap().selection_state();
        let metrics = crate::ui::editor::view::scroll_metrics(
            RECT,
            80.0,
            app.workspace.active_editor().unwrap().buffer(),
        );
        assert!(!dispatch(
            &mut app,
            pane,
            RECT,
            Event::PointerDown {
                document: old,
                point: (400.0, 100.0),
                button: PointerButton::Left,
                code_left: 80.0,
                metrics,
            }
        ));
        assert_eq!(
            app.workspace.active_editor().unwrap().selection_state(),
            before
        );
        assert!(app.editor.drag.is_none());
    }

    #[test]
    fn a_late_ime_event_commits_to_its_original_pane_and_undo_history() {
        let mut app = document("first");
        let left = app.workspace.active_pane();
        dispatch(
            &mut app,
            left,
            RECT,
            Event::Composition {
                text: "ni".into(),
                cursor: None,
            },
        );
        let right = app.workspace.split(left, Direction::Right).unwrap();
        app.workspace
            .open_path("second.txt".into(), "second".into());
        dispatch(&mut app, right, RECT, Event::Text("你".into()));
        assert_eq!(app.workspace.active_pane(), right);
        assert_eq!(app.workspace.editor(right).unwrap().text(), "second");
        assert_eq!(app.workspace.editor(left).unwrap().text(), "你first");
        assert!(app.editor.ime.is_none());
        app.workspace.editor_mut(left).unwrap().undo();
        assert_eq!(app.workspace.editor(left).unwrap().text(), "first");
        assert_eq!(app.workspace.editor(right).unwrap().text(), "second");
    }

    #[test]
    fn blur_cancels_transients_and_separates_typing_undo_groups() {
        let mut app = document("");
        let pane = app.workspace.active_pane();
        dispatch(&mut app, pane, RECT, Event::Text("ab".into()));
        dispatch(
            &mut app,
            pane,
            RECT,
            Event::Composition {
                text: "ni".into(),
                cursor: None,
            },
        );
        dispatch(&mut app, pane, RECT, Event::Blur);
        assert!(!app.editor.focused);
        assert!(app.editor.ime.is_none());
        dispatch(&mut app, pane, RECT, Event::Focus);
        dispatch(&mut app, pane, RECT, Event::Text("c".into()));
        app.workspace.active_editor_mut().unwrap().undo();
        assert_eq!(app.workspace.active_editor().unwrap().text(), "ab");
        app.workspace.active_editor_mut().unwrap().undo();
        assert_eq!(app.workspace.active_editor().unwrap().text(), "");
    }
}

#[cfg(test)]
mod workspace_match_tests {
    use super::*;
    use crate::features::search::{FileMatches, Matcher, Results, SearchSpec, hash};
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    fn searched(app: &mut AppState, path: &PathBuf, text: &str) -> loog_workspace_api::ResourceRef {
        app.search.ui.query.set_text("needle");
        let matcher = Matcher::new(&SearchSpec {
            query: "needle".into(),
            include: String::new(),
            exclude: String::new(),
            case_sensitive: true,
            whole_word: false,
            regex: false,
        })
        .unwrap();
        let resource = loog_workspace_api::ResourceRef::local(path);
        let matches = matcher.matches(text, &AtomicBool::new(false), 100);
        let count = matches.len();
        let key = crate::app::search::key(app);
        let status = app.search.model.fixture_status();
        status.results = Arc::new(Results {
            files: vec![Arc::new(FileMatches {
                path: resource.clone(),
                root: PathBuf::new().into(),
                provider: None,
                matches,
                content_hash: hash(text),
            })],
            matches: count,
            complete: true,
            ..Default::default()
        });
        status.applied_key = Some(key);
        resource
    }

    #[test]
    fn every_found_match_on_screen_is_marked_until_the_document_is_edited() {
        let path = PathBuf::from("project/marked.txt");
        let text = "needle\nplain\nneedle needle\n";
        let mut app = AppState::new();
        app.explorer
            .model
            .restore(vec![PathBuf::from("project")], Vec::new());
        app.workspace.open_path(path.clone(), text.into());
        let resource = searched(&mut app, &path, text);
        let id = app.workspace.file_id_for_path(&path).unwrap();
        let version = app.workspace.documents[&id].buffer.version();
        let marked = |app: &AppState, lines: std::ops::Range<usize>, version| {
            workspace_matches_of(app, (&resource, id), (version, text.len()), &lines)
        };
        assert_eq!(marked(&app, 0..3, version), vec![0..6, 13..19, 20..26]);
        assert_eq!(marked(&app, 2..3, version), vec![13..19, 20..26]);
        app.workspace
            .document_editor_mut(id)
            .unwrap()
            .replace(6..6, "x", loog_editor_core::text::EditKind::Other)
            .unwrap();
        let edited = app.workspace.documents[&id].buffer.version();
        assert!(marked(&app, 0..3, edited).is_empty());
        app.search.ui.query.set_text("");
        app.search.model.fixture_status().applied_key = Some(crate::app::search::key(&app));
        assert!(marked(&app, 0..3, version).is_empty());
    }
}
