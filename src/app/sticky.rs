//! Sticky scroll on the application side: which headers are pinned over a view's
//! code, and the scroll that keeps the caret clear of them.

use crate::domain::identity::ViewId;
use crate::ui::editor::sticky::{self, Slot};
use loog_editor_core::text::{DisplayMap, TextBuffer};
use std::sync::Arc;

/// The headers pinned over `view`'s code when it is scrolled to `scroll_y`.
pub(crate) fn pinned(
    view: ViewId,
    buffer: &TextBuffer,
    projection: &DisplayMap,
    scroll_y: f32,
    height: f32,
) -> Arc<[Slot]> {
    if !buffer.options().sticky_scroll {
        return Arc::from([]);
    }
    let most = sticky::limit(buffer, height);
    sticky::slots(view, buffer, projection, scroll_y, most).into()
}

/// How far the pinned headers reach below the top of the code at `scroll_y`.
pub(crate) fn cover(
    view: ViewId,
    buffer: &TextBuffer,
    projection: &DisplayMap,
    scroll_y: f32,
    height: f32,
) -> f32 {
    sticky::cover(&pinned(view, buffer, projection, scroll_y, height))
}

/// The scroll that puts display row `row` just under the headers pinned for it.
pub(crate) fn scroll_for_row(
    view: ViewId,
    buffer: &TextBuffer,
    projection: &DisplayMap,
    row: usize,
    height: f32,
) -> f32 {
    if !buffer.options().sticky_scroll {
        return row as f32 * crate::ui::fonts::editor().line_h;
    }
    let most = sticky::limit(buffer, height);
    sticky::scroll_for_row(view, buffer, projection, row, most)
}

/// The text the tests scroll through: a call that continues over several lines.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::state::AppState;
    use crate::ui::fonts;
    use lgui::prelude::UiRect;

    /// A function with a call chain in it, thirty lines of body at the bottom.
    fn nested() -> String {
        let mut text = String::from(
            "fn f(\n) -> T {\n    layer = layer.child(\n        control\n            .on_click(|| {\n",
        );
        for n in 0..28 {
            text.push_str(&format!("                body {n};\n"));
        }
        text.push_str("            })\n    );\n}\n");
        text
    }

    fn open(text: &str) -> (AppState, ViewId) {
        let mut app = AppState::new();
        let view = app.workspace.test_open_view("a.rs".into(), text.into());
        (app, view)
    }

    fn pinned_lines(app: &AppState, view: ViewId, row: usize) -> Vec<usize> {
        let id = app.workspace.view_document(view).unwrap();
        let buffer = &app.workspace.documents[&id].buffer;
        let projection = DisplayMap::new(buffer, None, &[]);
        let scroll = row as f32 * fonts::editor().line_h;
        pinned(view, buffer, &projection, scroll, 1000.0)
            .iter()
            .map(|slot| slot.line)
            .collect()
    }

    /// The call chain of a real file: seven lines each open a level.
    fn deep() -> String {
        let mut text = String::new();
        for line in [
            ") -> Element {",
            "    if let Some(block) = blocks.get(index) {",
            "        for item in actions.iter() {",
            "            layer = layer.child(",
            "                control",
            "                    .on_click(move |cx| {",
            "                        if action == Discard {",
        ] {
            text.push_str(line);
            text.push('\n');
        }
        for n in 0..30 {
            text.push_str(&format!("                            body {n};\n"));
        }
        text
    }

    #[test]
    fn every_level_of_a_call_chain_is_pinned_up_to_the_setting() {
        let (app, view) = open(&deep());
        // `.on_click(` and the `control` it is called on are both there.
        assert_eq!(pinned_lines(&app, view, 12), [0, 1, 2, 3, 4, 5, 6]);
        let id = app.workspace.view_document(view).unwrap();
        let buffer = &app.workspace.documents[&id].buffer;
        let projection = DisplayMap::new(buffer, None, &[]);
        let scroll = 12.0 * fonts::editor().line_h;
        // A short editor gives up rows to the code before the setting is reached.
        let short = pinned(
            view,
            buffer,
            &projection,
            scroll,
            5.0 * fonts::editor().line_h,
        );
        assert_eq!(short.len(), 2);
        // The setting caps it when there is room.
        assert_eq!(sticky::limit(buffer, 1000.0), 7);
    }

    #[test]
    fn a_call_over_several_lines_pins_each_line_that_opens_a_level() {
        let (app, view) = open(&nested());
        assert!(pinned_lines(&app, view, 0).is_empty());
        // `fn f(` is not one of them: `) -> T {` is the line the body is under.
        assert_eq!(pinned_lines(&app, view, 12), [1, 2, 3, 4]);
        // The call has ended; the function still holds the top.
        assert_eq!(pinned_lines(&app, view, 34), [1]);
    }

    #[test]
    fn the_caret_is_revealed_below_the_headers_pinned_over_it() {
        let (mut app, view) = open(&nested());
        let rect = UiRect::new(0.0, 0.0, 600.0, 300.0);
        let line_h = fonts::editor().line_h;
        let place = |app: &mut AppState, line: usize| {
            let at = app.workspace.active_editor().unwrap().line_start(line);
            app.workspace.active_editor_mut().unwrap().set_cursor(at);
        };
        assert_eq!(app.workspace.active(), Some(view));
        // At row 12 four headers are pinned, so row 16 is the first one clear of them.
        app.workspace.set_active_scroll(0.0, 12.0 * line_h);
        place(&mut app, 16);
        super::super::editor::reveal_cursor(&mut app, rect);
        assert_eq!(app.workspace.active_scroll().1, 12.0 * line_h);
        // A caret under them moves the text down until it is clear.
        place(&mut app, 15);
        super::super::editor::reveal_cursor(&mut app, rect);
        assert_eq!(app.workspace.active_scroll().1, 11.0 * line_h);
        // A caret above the viewport lands under its own headers too.
        app.workspace.set_active_scroll(0.0, 25.0 * line_h);
        place(&mut app, 8);
        super::super::editor::reveal_cursor(&mut app, rect);
        assert_eq!(app.workspace.active_scroll().1, 4.0 * line_h);
    }
}
