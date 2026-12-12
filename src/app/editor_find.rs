//! Find and replace in the active document: composes the find box's state with the editor.
//!
//! The matches are the Search section's own (`Matcher`), found in the document's text and
//! counted again only when the text or the query changes. The current match is the editor's
//! selection, so stepping, replacing and the caret never disagree about where they are.
use super::context::AppContext;
use super::editor_find_large as large;
use super::state::AppState;
use crate::features::search::{MAX_MATCHES, Matcher, SearchSpec};
use crate::ui::components::input::InputState;
use crate::ui::components::state_access::StateAccess;
use crate::ui::editor::find::{Command, Commands, Count, FindState, Found};
use lgui::core::UiFocusHandle;
use lgui::prelude::UiRect;
use loog_editor_core::text::{Edit, EditKind};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// A selection longer than this does not seed the query.
const MAX_SEED: usize = 200;

fn spec(find: &FindState) -> SearchSpec {
    SearchSpec {
        query: find.query.text().into(),
        include: String::new(),
        exclude: String::new(),
        case_sensitive: find.case_sensitive,
        whole_word: find.whole_word,
        regex: find.regex,
        include_hidden: false,
        include_ignored: false,
    }
}

/// The matches in the active document, or `None` when no text is open.
pub fn found(app: &AppState) -> Option<Arc<Found>> {
    let find = &app.editor.find;
    let id = app.workspace.active_document()?;
    let document = app.workspace.documents.get(&id).filter(|d| d.is_text())?;
    let version = document.buffer.version();
    let query = (
        find.query.text().to_owned(),
        find.case_sensitive,
        find.whole_word,
        find.regex,
    );
    let mut cache = find.cache.lock().ok()?;
    if let Some(known) = cache.as_ref()
        && known.document == id
        && known.version == version
        && known.query == query
    {
        return Some(known.clone());
    }
    let mut result = Found {
        document: id,
        version,
        query,
        ranges: Vec::new(),
        invalid: false,
        large: false,
        visible: std::sync::Mutex::new(None),
    };
    if !find.query.text().is_empty() {
        if large::is_large(&document.buffer) {
            match Matcher::new(&spec(find)) {
                Ok(_) => result.large = true,
                Err(_) => result.invalid = true,
            }
        } else {
            match Matcher::new(&spec(find)) {
                Ok(matcher) => {
                    result.ranges = matcher
                        .matches(
                            &document.buffer.text_snapshot(),
                            &AtomicBool::new(false),
                            MAX_MATCHES,
                        )
                        .into_iter()
                        .map(|found| found.range)
                        .collect();
                }
                Err(_) => result.invalid = true,
            }
        }
    }
    let result = Arc::new(result);
    *cache = Some(result.clone());
    Some(result)
}

/// The selection of the active editor, or its caret as an empty range.
pub(super) fn selection(app: &AppState) -> Option<Range<usize>> {
    let editor = app.workspace.active_editor()?;
    Some(
        editor
            .selection()
            .unwrap_or(editor.cursor()..editor.cursor()),
    )
}

/// What the count area says now.
pub fn count(app: &AppState) -> Count {
    let find = &app.editor.find;
    if find.query.text().is_empty() {
        return Count::Nothing;
    }
    let Some(found) = found(app) else {
        return Count::Nothing;
    };
    if found.invalid {
        return Count::Invalid;
    }
    if found.large {
        if large::searching(app) {
            return Count::Searching;
        }
        return if large::missed(app, found.document, found.version, &found.query) {
            Count::NoResults
        } else {
            Count::Nothing
        };
    }
    if found.ranges.is_empty() {
        return Count::NoResults;
    }
    let total = found.ranges.len();
    match selection(app).and_then(|at| found.ranges.iter().position(|range| *range == at)) {
        Some(index) => Count::At {
            current: index + 1,
            total,
        },
        None => Count::Total(total),
    }
}

/// Where the active document's matches lie on the lines shown, to mark them.
pub fn highlights(
    app: &AppState,
    document: crate::domain::identity::FileId,
    lines: &Range<usize>,
) -> Vec<Range<usize>> {
    if !app.editor.find.open || app.workspace.active_document() != Some(document) {
        return Vec::new();
    }
    let Some(found) = found(app) else {
        return Vec::new();
    };
    let Some(buffer) = app
        .workspace
        .documents
        .get(&document)
        .map(|document| &document.buffer)
    else {
        return Vec::new();
    };
    if lines.is_empty() || buffer.line_count() == 0 {
        return Vec::new();
    }
    if found.large {
        return large::marks(&found, &spec(&app.editor.find), buffer, lines);
    }
    let top = buffer.line_start(lines.start.min(buffer.line_count() - 1));
    let bottom = buffer.line_end(lines.end.saturating_sub(1).min(buffer.line_count() - 1));
    let first = found.ranges.partition_point(|range| range.end < top);
    found.ranges[first..]
        .iter()
        .take_while(|range| range.start <= bottom)
        .cloned()
        .collect()
}

/// Opens the box, putting a one-line selection in the query, and asks for the keyboard.
pub fn open(app: &mut AppState, replace: bool) {
    let seed = app
        .workspace
        .active_editor()
        .and_then(|editor| editor.selected_text().map(str::to_owned))
        .filter(|text| !text.is_empty() && text.len() <= MAX_SEED && !text.contains('\n'));
    let find = &mut app.editor.find;
    find.open = true;
    find.replace_open |= replace;
    match seed {
        Some(seed) => find.query = InputState::new_selected(seed),
        None => {
            // What was searched before is kept, and selected so typing starts over.
            let previous = find.query.text().to_owned();
            find.query = InputState::new_selected(previous);
        }
    }
    if replace {
        find.replace_focus_request += 1;
    } else {
        find.focus_request += 1;
    }
}

pub fn close(app: &mut AppState) {
    let find = &mut app.editor.find;
    find.open = false;
    for input in [&mut find.query, &mut find.replace] {
        input.focused = false;
        input.preedit.clear();
        input.preedit_cursor = None;
    }
}

pub(super) fn select(app: &mut AppState, range: Range<usize>, rect: UiRect) {
    if let Some(mut editor) = app.workspace.active_editor_mut() {
        editor.select_range(range);
    }
    super::editor::reveal_cursor(app, rect);
}

/// After the query or an option changed: the first match from the caret, wrapping round.
pub fn changed(app: &mut AppState, rect: UiRect) {
    if !app.editor.find.open {
        return;
    }
    let Some(found) = found(app) else { return };
    let Some(at) = selection(app) else { return };
    if found.large {
        large::start(
            app,
            spec(&app.editor.find),
            large::from_selection(&at, 1, true),
            rect,
        );
        return;
    }
    // A match under the selection keeps it, so typing more of the query does not move away.
    let index = found
        .ranges
        .iter()
        .position(|range| range.start >= at.start)
        .or(if found.ranges.is_empty() {
            None
        } else {
            Some(0)
        });
    if let Some(index) = index {
        select(app, found.ranges[index].clone(), rect);
    }
}

/// The next (1) or previous (-1) match from the selection, wrapping round.
pub fn step(app: &mut AppState, direction: isize, rect: UiRect) {
    let Some(found) = found(app) else { return };
    let Some(at) = selection(app) else { return };
    if found.large {
        let kind = large::from_selection(&at, direction, false);
        large::start(app, spec(&app.editor.find), kind, rect);
        return;
    }
    let ranges = &found.ranges;
    if ranges.is_empty() {
        return;
    }
    let index = match ranges.iter().position(|range| *range == at) {
        Some(current) => (current as isize + direction).rem_euclid(ranges.len() as isize) as usize,
        None if direction >= 0 => ranges
            .iter()
            .position(|range| range.start >= at.end)
            .unwrap_or(0),
        None => ranges
            .iter()
            .rposition(|range| range.end <= at.start)
            .unwrap_or(ranges.len() - 1),
    };
    select(app, ranges[index].clone(), rect);
}

/// What `found` becomes under the replacement, for the matches in `ranges`.
fn replacements(app: &AppState, ranges: &[Range<usize>]) -> Option<Vec<(Range<usize>, String)>> {
    let find = &app.editor.find;
    let matcher = Matcher::new(&spec(find)).ok()?;
    let text = app.workspace.active_editor()?.text().to_owned();
    ranges
        .iter()
        .map(|range| {
            matcher
                .replacement(&text, range, find.replace.text())
                .map(|new| (range.clone(), new))
        })
        .collect()
}

/// Replaces the selected match and moves on to the next; with no match selected, only selects one.
pub fn replace_current(app: &mut AppState, rect: UiRect) {
    let Some(found) = found(app) else { return };
    let Some(at) = selection(app) else { return };
    if found.large {
        large::replace_current(app, &spec(&app.editor.find), rect);
        return;
    }
    if !found.ranges.contains(&at) {
        step(app, 1, rect);
        return;
    }
    let Some(changes) = replacements(app, std::slice::from_ref(&at)) else {
        return;
    };
    let Some((range, new)) = changes.into_iter().next() else {
        return;
    };
    let replaced = app
        .workspace
        .active_editor_mut()
        .is_some_and(|mut editor| editor.replace(range, &new, EditKind::Other).is_ok());
    if replaced {
        step(app, 1, rect);
    } else {
        app.show_error("This file is read-only");
    }
}

/// Replaces every match, as one undo step.
pub fn replace_all(app: &mut AppState, rect: UiRect) {
    let Some(found) = found(app) else { return };
    if found.large {
        let kind = large::Kind::ReplaceAll(app.editor.find.replace.text().to_owned());
        large::start(app, spec(&app.editor.find), kind, rect);
        return;
    }
    if found.ranges.is_empty() {
        return;
    }
    let Some(changes) = replacements(app, &found.ranges) else {
        return;
    };
    apply_replacements(app, changes, rect);
}

/// Replaces `changes`, ascending ranges of the active document, as one undo step.
pub(super) fn apply_replacements(
    app: &mut AppState,
    changes: Vec<(Range<usize>, String)>,
    rect: UiRect,
) {
    if changes.is_empty() {
        return;
    }
    let count = changes.len();
    let Some(mut editor) = app.workspace.active_editor_mut() else {
        return;
    };
    let before = editor.selection_state();
    let result = editor.edit(
        EditKind::Other,
        changes
            .into_iter()
            .map(|(range, new)| Edit::replace(range, &new))
            .collect(),
        move |changes, _| {
            let mut selection = before;
            selection.transform(changes);
            selection
        },
    );
    editor.break_undo_group();
    drop(editor);
    match result {
        Ok(_) => {
            super::editor::reveal_cursor(app, rect);
            app.show_success(format!(
                "Replaced {count} {}",
                if count == 1 { "match" } else { "matches" }
            ));
        }
        Err(_) => app.show_error("This file is read-only"),
    }
}

pub fn command(app: &mut AppState, command: Command, rect: UiRect) {
    match command {
        Command::Changed => changed(app, rect),
        Command::Step(direction) => step(app, direction, rect),
        Command::Submit => {
            let direction = if app.editor.modifiers.shift() { -1 } else { 1 };
            step(app, direction, rect);
        }
        Command::Close => close(app),
        Command::ToggleReplace => {
            let find = &mut app.editor.find;
            find.replace_open = !find.replace_open;
            if find.replace_open {
                find.replace_focus_request += 1;
            } else {
                find.replace.focused = false;
                find.focus_request += 1;
            }
        }
        Command::ToggleCase => app.editor.find.case_sensitive = !app.editor.find.case_sensitive,
        Command::ToggleWord => app.editor.find.whole_word = !app.editor.find.whole_word,
        Command::ToggleRegex => app.editor.find.regex = !app.editor.find.regex,
        Command::ReplaceOne => replace_current(app, rect),
        Command::ReplaceAll => replace_all(app, rect),
    }
}

/// Tells the box's searches of large texts how to reach the interface when they are done:
/// they post the answer's delivery to the application.
fn install_wake(state: &AppContext, find: &FindState, body: UiRect) {
    let Some(application) = state.services().and_then(|services| services.application()) else {
        return;
    };
    let background = find.background.clone();
    let owner = state.clone();
    let wake: crate::ui::editor::find::Wake = Arc::new(move || {
        let owner = owner.clone();
        application.post(move || owner.update(|app| large::take(app, body)));
    });
    *background.wake.lock().unwrap() = Some(wake);
}

/// The box over the editor `body`.
pub fn render(
    body: UiRect,
    state: AppContext,
    editor_focus: UiFocusHandle,
) -> lgui::prelude::Element {
    let snapshot = state.get();
    let count = count(&snapshot);
    install_wake(&state, &snapshot.editor.find, body);
    let access = StateAccess::project(
        state.model(),
        |app| &app.editor.find,
        |app| &mut app.editor.find,
    );
    let commands = Commands::new(move |action| {
        state.update(|app| command(app, action, body));
    });
    crate::ui::editor::find::render(body, access, count, commands, editor_focus)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn app_with(text: &str) -> AppState {
        let mut app = AppState::new();
        app.workspace
            .open_path(PathBuf::from("project/find.txt"), text.into());
        app
    }

    fn rect() -> UiRect {
        UiRect::new(0.0, 0.0, 600.0, 400.0)
    }

    #[test]
    fn typing_selects_the_first_match_from_the_caret_and_stepping_wraps() {
        let mut app = app_with("one two one\none\n");
        open(&mut app, false);
        app.editor.find.query.set_text("one");
        changed(&mut app, rect());
        assert_eq!(selection(&app), Some(0..3));
        assert_eq!(
            count(&app),
            Count::At {
                current: 1,
                total: 3
            }
        );
        step(&mut app, 1, rect());
        assert_eq!(selection(&app), Some(8..11));
        step(&mut app, 1, rect());
        step(&mut app, 1, rect());
        assert_eq!(selection(&app), Some(0..3), "after the last, the first");
        step(&mut app, -1, rect());
        assert_eq!(selection(&app), Some(12..15), "before the first, the last");
    }

    #[test]
    fn replacing_the_current_match_moves_on_and_replace_all_is_one_undo_step() {
        let mut app = app_with("a1 a2 a3\n");
        open(&mut app, true);
        app.editor.find.regex = true;
        app.editor.find.query.set_text(r"a(\d)");
        app.editor.find.replace.set_text("b$1");
        changed(&mut app, rect());
        replace_current(&mut app, rect());
        assert_eq!(app.workspace.active_editor().unwrap().text(), "b1 a2 a3\n");
        assert_eq!(selection(&app), Some(3..5), "the next match is selected");
        replace_all(&mut app, rect());
        assert_eq!(app.workspace.active_editor().unwrap().text(), "b1 b2 b3\n");
        let id = app.workspace.active_document().unwrap();
        app.workspace.document_editor_mut(id).unwrap().undo();
        assert_eq!(app.workspace.active_editor().unwrap().text(), "b1 a2 a3\n");
    }

    #[test]
    fn a_bad_pattern_and_an_empty_query_say_so_and_the_selection_seeds_the_query() {
        let mut app = app_with("word other\n");
        app.workspace
            .active_editor_mut()
            .unwrap()
            .select_range(0..4);
        open(&mut app, false);
        assert_eq!(app.editor.find.query.text(), "word");
        app.editor.find.regex = true;
        app.editor.find.query.set_text("(");
        assert_eq!(count(&app), Count::Invalid);
        app.editor.find.query.set_text("");
        assert_eq!(count(&app), Count::Nothing);
    }

    #[test]
    fn matches_on_the_lines_shown_are_marked_only_while_the_box_is_open() {
        let mut app = app_with("x\nneedle\nx\nneedle\n");
        let id = app.workspace.active_document().unwrap();
        app.editor.find.query.set_text("needle");
        assert!(highlights(&app, id, &(0..4)).is_empty());
        open(&mut app, false);
        assert_eq!(highlights(&app, id, &(0..4)), vec![2..8, 11..17]);
        assert_eq!(highlights(&app, id, &(2..4)), vec![11..17]);
        close(&mut app);
        assert!(highlights(&app, id, &(0..4)).is_empty());
    }

    /// A text over the size matched whole: 5 MiB of lines, the query on the first, the
    /// 40,000th and the last.
    fn large_app() -> (AppState, [usize; 3]) {
        let mut text = String::new();
        let mut starts = [0; 3];
        for line in 0..200_000 {
            let marked = line == 0 || line == 40_000 || line == 199_999;
            if marked {
                let slot = [0, 40_000, 199_999]
                    .iter()
                    .position(|n| *n == line)
                    .unwrap();
                starts[slot] = text.len() + 4;
                text.push_str("aaa NEEDLE bbb padding padding\n");
            } else {
                text.push_str("filler filler filler filler\n");
            }
        }
        assert!(text.len() > large::MAX_WHOLE_BYTES);
        (app_with(&text), starts)
    }

    #[test]
    fn a_large_text_is_searched_from_the_caret_and_marks_the_lines_shown() {
        let (mut app, hits) = large_app();
        let id = app.workspace.active_document().unwrap();
        open(&mut app, false);
        app.editor.find.query.set_text("NEEDLE");
        app.editor.find.case_sensitive = true;
        changed(&mut app, rect());
        assert_eq!(selection(&app), Some(hits[0]..hits[0] + 6));
        step(&mut app, 1, rect());
        assert_eq!(selection(&app), Some(hits[1]..hits[1] + 6));
        step(&mut app, 1, rect());
        step(&mut app, 1, rect());
        assert_eq!(
            selection(&app),
            Some(hits[0]..hits[0] + 6),
            "after the last, the first"
        );
        step(&mut app, -1, rect());
        assert_eq!(
            selection(&app),
            Some(hits[2]..hits[2] + 6),
            "before the first, the last"
        );
        assert_eq!(
            highlights(&app, id, &(40_000..40_002)),
            vec![hits[1]..hits[1] + 6]
        );
        assert!(highlights(&app, id, &(100..120)).is_empty());
        assert_eq!(count(&app), Count::Nothing, "a large text is not counted");
        app.editor.find.query.set_text("absent");
        changed(&mut app, rect());
        assert_eq!(count(&app), Count::NoResults);
    }

    #[test]
    fn replace_all_in_a_large_text_replaces_every_match_as_one_undo_step() {
        let (mut app, hits) = large_app();
        open(&mut app, true);
        app.editor.find.query.set_text("NEEDLE");
        app.editor.find.case_sensitive = true;
        app.editor.find.replace.set_text("hay");
        replace_all(&mut app, rect());
        let editor = app.workspace.active_editor().unwrap();
        assert_eq!(editor.text().matches("hay").count(), 3);
        // Each replacement is three bytes shorter, so the last match moved back by six.
        assert_eq!(&editor.text()[hits[2] - 6..hits[2] - 3], "hay");
        let id = app.workspace.active_document().unwrap();
        app.workspace.document_editor_mut(id).unwrap().undo();
        assert_eq!(
            app.workspace
                .active_editor()
                .unwrap()
                .text()
                .matches("NEEDLE")
                .count(),
            3
        );
    }

    #[test]
    fn the_box_renders_with_both_rows_and_opening_it_selects_the_first_match() {
        use lgui::application::AppView;
        use lgui::core::UiScale;
        use lgui::session::UiSession;
        use std::sync::Mutex;
        let viewport = UiRect::new(0.0, 0.0, 600.0, 400.0);
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = app_with(
                    "x needle x needle
",
                );
                app.editor.find.query.set_text("needle");
                open(&mut app, true);
                app
            }));
            *output.lock().unwrap() = Some(state.clone());
            let focus = cx.focus_handle(lgui::core::UiId::new("find-test-editor"));
            render(viewport, state, focus)
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        let app = state.get();
        assert_eq!(selection(&app), Some(2..8));
        assert_eq!(
            count(&app),
            Count::At {
                current: 1,
                total: 2
            }
        );
    }

    /// How many presses in the box reach a stand-in for the editor. Events reach every ancestor
    /// of the element they land on, and the editor acts on any press, key or focus that does.
    fn editor_focuses(box_inside_editor: bool) -> usize {
        use lgui::application::AppView;
        use lgui::core::{EventPolicy, UiElement, UiScale};
        use lgui::prelude::{Element, VisualStyle, panel};
        use lgui::session::UiSession;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let viewport = UiRect::new(0.0, 0.0, 600.0, 400.0);
        let focused = Arc::new(AtomicUsize::new(0));
        let counter = focused.clone();
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = app_with(
                    "needle
",
                );
                open(&mut app, false);
                app
            }));
            let focus = cx.focus_handle(lgui::core::UiId::new("find-test-editor"));
            let seen = counter.clone();
            let editor = Element::new(move |cx| {
                UiElement::panel(
                    lgui::core::UiId::new("find-test-surface"),
                    viewport,
                    VisualStyle::default(),
                )
                .children(cx.children)
            })
            .event_policy(EventPolicy::INTERACTIVE)
            .on_event_capture(lgui::core::UiEventKind::PointerDown, move |_, _| {
                seen.fetch_add(1, Ordering::SeqCst);
            });
            let card = render(viewport, state, focus);
            if box_inside_editor {
                editor.child(card)
            } else {
                panel(viewport, VisualStyle::default())
                    .child(editor)
                    .child(card)
            }
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        session.render_view(&view, viewport, UiScale::ONE);
        let before = focused.load(Ordering::SeqCst);
        // Pressing in the query field gives it the keyboard.
        let field = crate::ui::editor::find::card(viewport, false);
        let at = lgui::core::Point::new(field.left + 60.0, field.top + 15.0);
        let pointer = lgui::core::PointerData::mouse(at);
        let context = lgui::application::ApplicationContext::empty(Default::default());
        for input in [
            lgui::core::InputEvent::PointerDown {
                pointer,
                button: lgui::core::PointerButton::Left,
            },
            lgui::core::InputEvent::PointerUp {
                pointer,
                button: lgui::core::PointerButton::Left,
            },
        ] {
            let output = session.handle_input(input);
            session.dispatch_output(output, &context, &lgui::window::WindowId::new("find-test"));
            session.render_view(&view, viewport, UiScale::ONE);
        }
        focused.load(Ordering::SeqCst) - before
    }

    #[test]
    fn the_box_beside_the_editor_does_not_pass_its_events_to_it() {
        assert!(
            editor_focuses(true) > 0,
            "inside the editor, what happens in the box would reach it"
        );
        assert_eq!(editor_focuses(false), 0);
    }
}
