//! Application editor commands preserve one shared Workspace transaction.
use super::editor_vim as vim_input;
use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::app::state::editor::{DragSelection, ImeSession, SelectionUnit};
use crate::ui::editor::projection as projected;
use crate::ui::editor::view::*;
use crate::ui::fonts;
use crate::ui::theme;
use lgui::core::PointerButton;
use lgui::prelude::UiRect;
use loog_editor_core::commands::{self, Command};
use loog_editor_core::normal;
use loog_editor_core::vim;
use std::ops::Range;
const CURSOR_REVEAL_MARGIN: f32 = 12.0;
pub fn drag_scrollbars(app: &mut AppState, rect: UiRect, pointer_x: f32, pointer_y: f32) -> bool {
    let projection = super::editing::active_projection(app, rect);
    if !app.editor.editor_vertical_scrollbar_dragging
        && !app.editor.editor_horizontal_scrollbar_dragging
    {
        return false;
    }

    let lines = app
        .workspace
        .active_editor()
        .map_or(1, |buffer| buffer.line_count());
    let code_left = rect.left + fonts::editor().gutter_w_for_lines(lines) + theme::CODE_PAD;
    let Some(metrics) = app
        .workspace
        .active_editor()
        .map(|buffer| projected::metrics(rect, code_left, &buffer, &projection))
    else {
        return finish_scrollbar_drag(app);
    };
    drag_scrollbars_with_metrics(app, rect, code_left, metrics, pointer_x, pointer_y)
}

pub(crate) fn drag_scrollbars_with_metrics(
    app: &mut AppState,
    rect: UiRect,
    code_left: f32,
    metrics: ScrollMetrics,
    pointer_x: f32,
    pointer_y: f32,
) -> bool {
    let (mut scroll_x, mut scroll_y) = app.workspace.active_scroll();

    if app.editor.editor_vertical_scrollbar_dragging && metrics.max_y > 0.0 {
        let corner = if metrics.max_x > 0.0 {
            SCROLLBAR_SIZE
        } else {
            0.0
        };
        let track_top = rect.top;
        let track_length = (rect.bottom - corner) - track_top;
        let geometry = thumb_geometry(
            track_top,
            track_length,
            metrics.viewport_h,
            metrics.content_h,
            scroll_y,
        );
        let travel = track_length - geometry.length;
        let thumb_start =
            (pointer_y - track_top - app.editor.editor_vertical_scrollbar_drag_offset)
                .clamp(0.0, travel);
        scroll_y = scroll_from_thumb(thumb_start, travel, metrics.max_y);
    }

    if app.editor.editor_horizontal_scrollbar_dragging && metrics.max_x > 0.0 {
        let corner = if metrics.max_y > 0.0 {
            SCROLLBAR_SIZE
        } else {
            0.0
        };
        let track_left = code_left;
        let track_length = (rect.right - corner) - track_left;
        let geometry = thumb_geometry(
            track_left,
            track_length,
            metrics.viewport_w,
            metrics.content_w,
            scroll_x,
        );
        let travel = track_length - geometry.length;
        let thumb_start =
            (pointer_x - track_left - app.editor.editor_horizontal_scrollbar_drag_offset)
                .clamp(0.0, travel);
        scroll_x = scroll_from_thumb(thumb_start, travel, metrics.max_x);
    }

    let previous = app.workspace.active_scroll();
    app.workspace.set_active_scroll(scroll_x, scroll_y);
    previous != app.workspace.active_scroll()
}

pub fn finish_scrollbar_drag(app: &mut AppState) -> bool {
    let changed = app.editor.editor_vertical_scrollbar_dragging
        || app.editor.editor_horizontal_scrollbar_dragging;
    app.editor.editor_vertical_scrollbar_dragging = false;
    app.editor.editor_horizontal_scrollbar_dragging = false;
    changed
}

/// What is at the top of the active view: where its first row starts in the text, and how
/// far down in that row the view begins.
#[derive(Clone, Copy)]
pub(crate) struct TopAnchor {
    offset: usize,
    within: f32,
}

/// The top of the active view, to be put back with [`restore_top`] after a change that adds
/// or removes rows above what is on screen, such as folding. Scrolling counts displayed rows
/// from the top of the text, so without this the text on screen moves with every such change.
pub(crate) fn top_anchor(app: &AppState, rect: UiRect) -> Option<TopAnchor> {
    let buffer = app.workspace.active_editor()?;
    let projection = super::editing::active_projection(app, rect);
    let line_h = fonts::editor().line_h;
    let (_, scroll_y) = app.workspace.active_scroll();
    let first = (scroll_y.max(0.0) / line_h).floor() as usize;
    let row = first.min(projection.len().saturating_sub(1));
    Some(TopAnchor {
        offset: projection.row(&buffer, row).range.start,
        within: if row == first {
            scroll_y.max(0.0) - row as f32 * line_h
        } else {
            0.0
        },
    })
}

/// Scrolls the active view so the text at `anchor` is where it was on screen. A line that is
/// hidden now stands for the row of the fold that hides it.
pub(crate) fn restore_top(app: &mut AppState, rect: UiRect, anchor: TopAnchor) {
    let projection = super::editing::active_projection(app, rect);
    let Some(buffer) = app.workspace.active_editor() else {
        return;
    };
    let code_left =
        rect.left + fonts::editor().gutter_w_for_lines(buffer.line_count()) + theme::CODE_PAD;
    let metrics = projected::metrics(rect, code_left, &buffer, &projection);
    let (scroll_x, _) = app.workspace.active_scroll();
    let row = projection.row_of(&buffer, anchor.offset);
    let scroll_y = row as f32 * fonts::editor().line_h + anchor.within;
    app.workspace
        .set_active_scroll(scroll_x, scroll_y.clamp(0.0, metrics.max_y));
}

pub(crate) fn reveal_cursor(app: &mut AppState, rect: UiRect) {
    super::folding::reveal(app);
    let projection = super::editing::active_projection(app, rect);
    let Some(buffer) = app.workspace.active_editor() else {
        return;
    };
    let line = projection.caret_row(
        &buffer,
        buffer.cursor(),
        buffer.selection_state().wrap_affinity,
    );
    let code_left =
        rect.left + fonts::editor().gutter_w_for_lines(buffer.line_count()) + theme::CODE_PAD;
    let metrics = projected::metrics(rect, code_left, &buffer, &projection);
    let (mut scroll_x, mut scroll_y) = app.workspace.active_scroll();

    let line_top = line as f32 * fonts::editor().line_h;
    let line_bottom = line_top + fonts::editor().line_h;
    // The headers pinned over the top of the code hide the rows beneath them.
    let covered = app.workspace.active().map_or(0.0, |view| {
        super::sticky::cover(view, &buffer, &projection, scroll_y, rect.height())
    });
    if line_top < scroll_y + covered {
        let target = app.workspace.active().map_or(line_top, |view| {
            super::sticky::scroll_for_row(view, &buffer, &projection, line, rect.height())
        });
        scroll_y = target.min(scroll_y);
    } else if line_bottom > scroll_y + metrics.viewport_h {
        scroll_y = line_bottom - metrics.viewport_h;
    }

    let caret = projected::caret(
        &buffer,
        &projection,
        buffer.selection_state(),
        code_left,
        rect.top,
        scroll_x,
        metrics.viewport_w,
    )
    .0 - code_left;
    if caret < scroll_x + CURSOR_REVEAL_MARGIN {
        scroll_x = (caret - CURSOR_REVEAL_MARGIN).max(0.0);
    } else if caret > scroll_x + metrics.viewport_w - CURSOR_REVEAL_MARGIN {
        scroll_x = caret - metrics.viewport_w + CURSOR_REVEAL_MARGIN;
    }

    app.workspace.set_active_scroll(
        scroll_x.clamp(0.0, metrics.max_x),
        scroll_y.clamp(0.0, metrics.max_y),
    );
}

/// A pinned header was clicked: the caret goes to the first character of its text
/// and the view scrolls to it. False when the view or text is no longer the one clicked.
pub(crate) fn jump_to_header(
    app: &mut AppState,
    pane: crate::domain::identity::PaneId,
    view: crate::domain::identity::ViewId,
    stamp: crate::domain::document::DocumentStamp,
    line: usize,
    rect: UiRect,
) -> bool {
    if app.workspace.pane(pane).and_then(|p| p.active()) != Some(view) {
        return false;
    }
    let Some(id) = app.workspace.view_document(view) else {
        return false;
    };
    if app
        .workspace
        .documents
        .get(&id)
        .is_none_or(|doc| doc.stamp(id) != stamp || line >= doc.buffer.line_count())
    {
        return false;
    }
    app.workspace.activate_pane(pane);
    app.editor.drag = None;
    let Some(mut editor) = app.workspace.active_editor_mut() else {
        return false;
    };
    let indent = editor
        .line_text(line)
        .bytes()
        .take_while(|&byte| byte == b' ' || byte == b'\t')
        .count();
    let at = editor.line_start(line) + indent;
    editor.set_cursor(at.min(editor.line_end(line)));
    reveal_cursor(app, rect);
    true
}

pub fn execute_command(
    state: &AppContext,
    command: Command,
    rect: UiRect,
    clipboard: lgui::services::ClipboardHandle,
) {
    state.update(|app| {
        app.editor.language.rect = Some(rect);
        if command == Command::Escape
            && (app.editor.menu.take().is_some()
                || app.editor.editor_hunk_peek.take().is_some()
                || super::language_ui::dismiss(app))
        {
            return;
        }
        app.editor.menu = None;
        app.editor.drag = None;
        // Text selected in a hover card or the list's documentation is what
        // the person means to copy.
        if command == Command::Copy
            && let Some(text) = super::language_ui::selected_text(app)
        {
            if let Err(error) = clipboard.write_text(&text) {
                app.show_error(format!("Clipboard: {error}"));
            }
            return;
        }
        // Copy and Cut of a Vim visual selection go through Vim's registers.
        if matches!(command, Command::Copy | Command::Cut)
            && vim_input::visual_clipboard(app, command == Command::Cut, rect, clipboard.as_ref())
        {
            return;
        }
        if matches!(
            command,
            Command::Line(..) | Command::ToggleComment | Command::Undo | Command::Redo
        ) || matches!(command, Command::Indent(..)) && !app.editor.vim.is_inserting()
        {
            vim_input::prepare_external(app);
        }
        if matches!(command, Command::Undo | Command::Redo) {
            super::language_ui::snippet_session::end(app);
        }
        if matches!(command, Command::Undo | Command::Redo)
            && let Some(outcome) =
                super::language_ui::edit::undo_redo(app, command == Command::Undo)
        {
            if let Err(error) = outcome {
                app.show_toast(error);
            }
            reveal_cursor(app, rect);
            return;
        }
        match apply_command(app, command, clipboard.as_ref()) {
            Ok(pasted) => vim_input::record_insert(app, insert_event(command, pasted)),
            Err(error) => app.show_error(format!("Clipboard: {error}")),
        }
        vim_input::after_command(app, matches!(command, Command::Undo | Command::Redo));
        reveal_cursor(app, rect);
    });
}

fn insert_event(command: Command, pasted: Option<String>) -> Option<vim::InsertEvent> {
    use vim::InsertEvent;
    Some(match command {
        Command::Delete(false, false) => InsertEvent::Backspace,
        Command::Delete(true, false) => InsertEvent::Delete,
        Command::Delete(false, true) => InsertEvent::DeleteWordBack,
        Command::Delete(true, true) => InsertEvent::DeleteWordForward,
        Command::Enter => InsertEvent::Newline,
        Command::Indent(false) => InsertEvent::Tab,
        Command::Indent(true) => InsertEvent::Backtab,
        Command::Paste => InsertEvent::Paste(pasted?),
        _ => return None,
    })
}

pub(crate) fn apply_command(
    app: &mut AppState,
    command: Command,
    clipboard: &dyn lgui::services::Clipboard,
) -> Result<Option<String>, lgui::services::ClipboardError> {
    if app.workspace.active_editor().is_none() {
        return Ok(None);
    }
    if let Some(view) = app.workspace.active() {
        super::editing::configure(app, view);
    }
    if super::editing::move_displayed(app, command) {
        return Ok(None);
    }
    match command {
        Command::Copy | Command::Cut => {
            let selected = app
                .workspace
                .active_editor()
                .and_then(|buffer| buffer.selected_texts());
            if let Some(value) = selected {
                // A failed copy must leave the source text and selection untouched.
                clipboard.write_text(&value)?;
                if command == Command::Cut {
                    app.workspace.promote_active_preview();
                }
                if let Some(mut buffer) = app.workspace.active_editor_mut() {
                    buffer.break_undo_group();
                    if command == Command::Cut {
                        buffer.cut_selections();
                        buffer.break_undo_group();
                    }
                }
            }
        }
        Command::Paste => {
            if let Some(value) = clipboard.read_text()? {
                let changes_text = !value.is_empty()
                    || app
                        .workspace
                        .active_editor()
                        .is_some_and(|buffer| buffer.selection().is_some());
                if changes_text {
                    app.workspace.promote_active_preview();
                }
                if let Some(mut buffer) = app.workspace.active_editor_mut() {
                    normal::paste(&mut buffer, &value);
                }
                return Ok(Some(value));
            }
        }
        Command::ToggleComment => {
            let prefix = app
                .workspace
                .active()
                .and_then(|id| app.workspace.view_meta(id))
                .and_then(|m| m.lang.definition().comments.line.clone());
            if let Some(prefix) = prefix {
                app.workspace.promote_active_preview();
                if let Some(mut buffer) = app.workspace.active_editor_mut() {
                    normal::comment(&mut buffer, &prefix);
                }
            } else {
                app.show_toast("This language has no line comment marker");
            }
        }
        Command::Line(..)
        | Command::Delete(..)
        | Command::Enter
        | Command::Indent(..)
        | Command::Undo
        | Command::Redo => {
            let changes_text = match command {
                Command::Undo => app
                    .workspace
                    .active_editor()
                    .is_some_and(|editor| editor.can_undo()),
                Command::Redo => app
                    .workspace
                    .active_editor()
                    .is_some_and(|editor| editor.can_redo()),
                _ => true,
            };
            if changes_text {
                app.workspace.promote_active_preview();
            }
            if let Some(mut buffer) = app.workspace.active_editor_mut() {
                commands::apply(&mut buffer, command);
            }
        }
        _ => {
            if let Some(mut buffer) = app.workspace.active_editor_mut() {
                commands::apply(&mut buffer, command);
            }
        }
    }
    Ok(None)
}

/// The word under the pointer. A hit lands on the nearest character boundary,
/// so the right half of `(` would otherwise pick the `)` after it, and a small
/// wobble across the half would grow a double click to both. `caret_x` is where
/// a boundary is drawn; a pointer left of the nearest boundary is over the
/// character before it.
fn pointer_word(
    buffer: &loog_editor_core::text::TextBuffer,
    nearest: usize,
    pointer_x: f32,
    caret_x: f32,
) -> Range<usize> {
    if pointer_x < caret_x && nearest > 0 {
        buffer.word_range(buffer.prev_grapheme(nearest))
    } else {
        buffer.word_range(nearest)
    }
}

pub(crate) fn update_drag_selection(app: &mut AppState, rect: UiRect) {
    let projection = super::editing::active_projection(app, rect);
    let Some(drag) = app.editor.drag.clone() else {
        return;
    };
    if app.workspace.active() != Some(drag.document) {
        app.editor.drag = None;
        return;
    }
    let (sx, sy) = app.workspace.active_scroll();
    let lines = app
        .workspace
        .active_editor()
        .map_or(1, |buffer| buffer.line_count());
    let left = rect.left + fonts::editor().gutter_w_for_lines(lines) + theme::CODE_PAD;
    if let Some(mut buffer) = app.workspace.active_editor_mut() {
        let metrics = projected::metrics(rect, left, &buffer, &projection);
        let (cursor, affinity) = projected::hit(
            &buffer,
            &projection,
            rect,
            left,
            metrics,
            (sx, sy),
            (drag.point.0, drag.point.1),
        );
        match drag.unit {
            SelectionUnit::Rectangle { row, column } => {
                let head = projection.caret_row(&buffer, cursor, affinity);
                let col = buffer
                    .display_column(cursor)
                    .saturating_sub(projection.row(&buffer, head).column);
                let (primary, others) = super::multicursor::rectangle_at(
                    &buffer,
                    &projection,
                    (row, column),
                    (head, col),
                );
                buffer.set_selections(primary, others);
            }
            SelectionUnit::Character => {
                buffer.set_cursor(drag.origin.start);
                buffer.select_to(cursor, true);
                buffer.set_wrap_affinity(affinity);
            }
            SelectionUnit::Word | SelectionUnit::Line => {
                let range = if drag.unit == SelectionUnit::Word {
                    pointer_word(
                        &buffer,
                        cursor,
                        drag.point.0 + sx,
                        projected::caret(
                            &buffer,
                            &projection,
                            loog_editor_core::text::Selection::caret(cursor),
                            left,
                            rect.top,
                            sx,
                            metrics.viewport_w,
                        )
                        .0,
                    )
                } else {
                    buffer.line_range_with_break(projection.source_line(projected::point_row(
                        &projection,
                        rect,
                        sy,
                        drag.point.1,
                    )))
                };
                if range.start < drag.origin.start {
                    buffer.set_cursor(drag.origin.end);
                    buffer.select_to(range.start, true);
                } else {
                    buffer.set_cursor(drag.origin.start);
                    buffer.select_to(range.end.max(drag.origin.end), true);
                }
            }
        }
    }
    vim_input::after_pointer(app);
}

pub fn drag_scroll_tick(app: &mut AppState, rect: UiRect) -> bool {
    let projection = super::editing::active_projection(app, rect);
    let Some(drag) = app.editor.drag.as_ref() else {
        return false;
    };
    if app.workspace.active() != Some(drag.document) {
        app.editor.drag = None;
        return true;
    }
    let lines = app
        .workspace
        .active_editor()
        .map_or(1, |buffer| buffer.line_count());
    let left = rect.left + fonts::editor().gutter_w_for_lines(lines) + theme::CODE_PAD;
    let speed = |p: f32, low: f32, high: f32| {
        if p < low {
            -(low - p).clamp(4.0, 80.0)
        } else if p > high {
            (p - high).clamp(4.0, 80.0)
        } else {
            0.0
        }
    };
    let dx = if drag.unit == SelectionUnit::Line {
        0.0
    } else {
        speed(drag.point.0, left, rect.right - SCROLLBAR_SIZE)
    };
    let dy = speed(drag.point.1, rect.top, rect.bottom - SCROLLBAR_SIZE);
    if dx == 0.0 && dy == 0.0 {
        return false;
    }
    let Some(buffer) = app.workspace.active_editor() else {
        return false;
    };
    let metrics = projected::metrics(rect, left, &buffer, &projection);
    let (x, y) = app.workspace.active_scroll();
    let next = (
        (x + dx).clamp(0.0, metrics.max_x),
        (y + dy).clamp(0.0, metrics.max_y),
    );
    if next == (x, y) {
        return false;
    }
    app.workspace.set_active_scroll(next.0, next.1);
    update_drag_selection(app, rect);
    true
}

pub(crate) fn update_composition(app: &mut AppState, text: &str, cursor: Option<Range<usize>>) {
    let pane = app.workspace.active_pane();
    let Some(document) = app.workspace.active() else {
        return;
    };
    let Some(view) = app.workspace.view(document).filter(|v| v.accepts_text()) else {
        return;
    };
    let input_generation = view.input_generation;
    match app.editor.ime.as_mut() {
        Some(session) => {
            // An emptied composition has ended; a new one starts where the
            // focus is now.
            if session.text.is_empty() {
                (session.pane, session.document) = (pane, document);
                session.input_generation = input_generation;
            }
            session.text = text.to_owned();
            session.cursor = cursor;
        }
        None if !text.is_empty() => {
            app.editor.ime = Some(ImeSession {
                pane,
                input_generation,
                document,
                text: text.to_owned(),
                cursor,
            });
        }
        None => {}
    }
}

pub fn insert_text(app: &mut AppState, input: &str, rect: UiRect) {
    app.editor.language.rect = Some(rect);
    app.editor.drag = None;
    app.editor.menu = None;
    let session = app.editor.ime.take();
    let pane = session
        .as_ref()
        .map_or(app.workspace.active_pane(), |session| session.pane);
    let Some(document) = session
        .as_ref()
        .map(|session| session.document)
        .or_else(|| app.workspace.active())
    else {
        return;
    };
    if app.workspace.view(document).is_none_or(|v| {
        !v.accepts_text()
            || session
                .as_ref()
                .is_some_and(|s| s.input_generation != v.input_generation)
    }) {
        return;
    }
    let pane = app.workspace.pane_of(document).unwrap_or(pane);
    let in_active_view =
        app.workspace.active_pane() == pane && app.workspace.active() == Some(document);
    if in_active_view
        && !input.is_empty()
        && app
            .workspace
            .view_meta(document)
            .is_some_and(|meta| !meta.read_only)
        && (!vim_input::is_active(app) || app.editor.vim.is_inserting())
    {
        super::language_ui::completion::note_typed(app, input);
    }
    if in_active_view && vim_input::is_active(app) {
        let handled = if session.is_some() {
            vim_input::handle_commit(app, input, rect)
        } else {
            vim_input::handle_text(app, input, rect)
        };
        if handled {
            return;
        }
        // Text in Normal or Visual mode is not a command. Only a composition
        // the input method commits late is still typed.
        if session.is_none() {
            return;
        }
    }
    if !input.is_empty() {
        app.workspace.promote_preview(pane, document);
    }
    super::editing::configure(app, document);
    let language = app
        .workspace
        .view_meta(document)
        .map(|m| m.lang.shared_name());
    if let Some(mut editor) = app.workspace.view_editor_mut(pane, document) {
        // A composition commit is an undo step of its own.
        if session.is_some() {
            editor.break_undo_group();
        }
        if session.is_some() {
            normal::insert(&mut editor, input);
        } else {
            normal::type_text(&mut editor, input, language.as_deref().unwrap_or("text"));
        }
        if session.is_some() {
            editor.break_undo_group();
        }
    }
    if app.workspace.active_pane() == pane && app.workspace.active() == Some(document) {
        reveal_cursor(app, rect);
    }
}

#[cfg(test)]
#[path = "editor_view_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "editor_focus_tests.rs"]
mod focus_tests;

/// What a press selects: a line in the gutter or on a triple click, a word on a double.
fn press_unit(clicks: u8, in_gutter: bool) -> SelectionUnit {
    if in_gutter || clicks == 3 {
        SelectionUnit::Line
    } else if clicks == 2 {
        SelectionUnit::Word
    } else {
        SelectionUnit::Character
    }
}

/// Alt-click adds or removes a caret; with Shift it starts a rectangular selection.
fn add_cursor(
    app: &mut AppState,
    id: crate::domain::identity::ViewId,
    projection: &loog_editor_core::text::DisplayMap,
    (cursor, affinity): (usize, loog_editor_core::text::Assoc),
    point: lgui::core::Point,
) {
    let rectangle = app.editor.modifiers.shift();
    super::multicursor::prepare(app);
    if let Some(mut buffer) = app.workspace.active_editor_mut() {
        let mut states = buffer.selections();
        let mut primary = loog_editor_core::text::Selection::caret(cursor);
        primary.wrap_affinity = affinity;
        if rectangle {
            buffer.set_selection(primary);
        } else if let Some(index) = states
            .iter()
            .position(|s| s.cursor == cursor && s.range().is_none())
        {
            if states.len() > 1 {
                states.remove(index);
                let first = states.remove(0);
                buffer.set_selections(first, states);
            }
        } else {
            buffer.set_selections(primary, states);
        }
    }
    if rectangle {
        app.editor.drag = Some(DragSelection {
            document: id,
            origin: cursor..cursor,
            unit: {
                let buffer = app.workspace.active_editor().unwrap();
                let row = projection.caret_row(&buffer, cursor, affinity);
                let column = buffer
                    .display_column(cursor)
                    .saturating_sub(projection.row(&buffer, row).column);
                SelectionUnit::Rectangle { row, column }
            },
            point: (point.x, point.y),
        });
    }
}

fn open_context_menu(
    editor: &mut crate::app::state::editor::EditorState,
    explorer: &mut crate::ui::explorer::state::ExplorerPanelState,
    point: lgui::core::Point,
) {
    editor.menu = Some((point.x, point.y));
    editor.menu_hover = None;
    editor.drag = None;
    editor.tabs.tab_context_menu = None;
    explorer.ui.menu = None;
    explorer.ui.menu_target = None;
    explorer.ui.menu_hover = None;
}

/// A pointer press in a pane's code area.
pub(crate) struct Press {
    pub pane: crate::domain::identity::PaneId,
    pub id: crate::domain::identity::ViewId,
    pub point: (f32, f32),
    pub button: PointerButton,
}

pub(crate) fn pointer_down(
    app: &mut AppState,
    rect: UiRect,
    code_left: f32,
    metrics: ScrollMetrics,
    press: Press,
) {
    let Press {
        pane,
        id,
        point,
        button,
    } = press;
    let point = lgui::core::Point::new(point.0, point.1);

    app.editor.caret_dragging = false;
    app.editor.editor_hunk_peek = None;
    app.workspace.activate_pane(pane);
    let (scroll_x, scroll_y) = app.workspace.scroll(pane);
    let projection = super::editing::projection(app, id, rect);
    let cursor = app.workspace.active_editor().map(|buffer| {
        projected::hit(
            &buffer,
            &projection,
            rect,
            code_left,
            metrics,
            (scroll_x, scroll_y),
            (point.x, point.y),
        )
    });
    if button == PointerButton::Left && app.editor.modifiers.alt() {
        if let Some(hit) = cursor {
            add_cursor(app, id, &projection, hit, point);
        }
        reveal_cursor(app, rect);
        return;
    }
    if let Some((cursor, affinity)) = cursor
        && let Some(mut buffer) = app.workspace.active_editor_mut()
    {
        if button == PointerButton::Right {
            if !buffer
                .selections()
                .iter()
                .any(|s| s.range().is_some_and(|r| r.contains(&cursor)))
            {
                buffer.set_cursor(cursor);
                buffer.set_wrap_affinity(affinity);
            }
            open_context_menu(&mut app.editor, &mut app.explorer, point);
        } else {
            app.editor.menu = None;
            let clicks = app.editor.click_count(id, point.x, point.y);
            let shift = app.editor.modifiers.shift();
            let unit = press_unit(clicks, point.x < code_left);
            let origin = match unit {
                SelectionUnit::Line => {
                    let row = projected::point_row(&projection, rect, scroll_y, point.y);
                    buffer.line_range_with_break(projection.source_line(row))
                }
                SelectionUnit::Word => pointer_word(
                    &buffer,
                    cursor,
                    point.x + scroll_x,
                    projected::caret(
                        &buffer,
                        &projection,
                        loog_editor_core::text::Selection::caret(cursor),
                        code_left,
                        rect.top,
                        scroll_x,
                        metrics.viewport_w,
                    )
                    .0,
                ),
                SelectionUnit::Rectangle { .. } => unreachable!(),
                SelectionUnit::Character => {
                    buffer.select_to(cursor, shift);
                    buffer.set_wrap_affinity(affinity);
                    // Dragging extends from where the selection is anchored.
                    let anchor = buffer.selection_state().anchor.unwrap_or(cursor);
                    anchor..anchor
                }
            };
            if unit != SelectionUnit::Character {
                buffer.select_range(origin.clone());
            }
            app.editor.drag = Some(DragSelection {
                document: id,
                origin,
                unit,
                point: (point.x, point.y),
            });
        }
    }
    vim_input::after_pointer(app);
    reveal_cursor(app, rect);
}

#[cfg(test)]
fn ime_cursor_rect(app: &AppState, rect: UiRect) -> UiRect {
    let view = super::editor_view::snapshot(
        app.clone(),
        crate::features::git::GitStoreSnapshot::default(),
        app.workspace.active_pane(),
        rect,
    );
    crate::ui::editor::view::ime_cursor_rect(&view, rect)
}

#[cfg(test)]
mod pointer_word_tests {
    use super::*;

    #[test]
    fn the_character_under_the_pointer_picks_the_word_not_the_nearest_boundary() {
        let buffer = loog_editor_core::text::TextBuffer::new("ab cd\"");
        // The boundary after `cd` is at x = 40. A pointer left of it is over
        // `d`, however close it is to that boundary.
        assert_eq!(pointer_word(&buffer, 5, 38.0, 40.0), 3..5);
        // Right of it, the pointer is over the quote.
        assert_eq!(pointer_word(&buffer, 5, 42.0, 40.0), 5..6);
        // The start of the line has no character before it.
        assert_eq!(pointer_word(&buffer, 0, -1.0, 0.0), 0..2);
    }
}
