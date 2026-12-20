//! The pointer over the label of a folded block, in the situations a block is folded in.
use super::*;
use lgui::{
    application::{AppView, ApplicationContext},
    core::{InputEvent, Point, PointerData, UiScale},
    session::UiSession,
};
use std::sync::Arc;

struct Case {
    name: &'static str,
    source: String,
    rect: UiRect,
    wrap: bool,
    select_all: bool,
    /// Scrolled all the way to the right, where a long line ends.
    scroll_to_end: bool,
}

impl Case {
    fn new(name: &'static str, source: &str, width: f32) -> Self {
        Self {
            name,
            source: source.to_owned(),
            rect: UiRect::new(0.0, 0.0, width, 220.0),
            wrap: false,
            select_all: false,
            scroll_to_end: false,
        }
    }
}

/// Folds the first block of the case by its arrow, and reports every sampled point of the
/// "N lines" label where the pointer does not turn into the pointing hand.
fn misses(case: &Case) -> Vec<String> {
    let application = ApplicationContext::empty(Default::default());
    let _text = crate::ui::test_support::install_text_environment(&application);
    fonts::set(&fonts::FontSettings::EDITOR, &fonts::FontSettings::TERMINAL);
    let rect = case.rect;
    let (source, wrap) = (case.source.clone(), case.wrap);
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let view: AppView = Arc::new(move |cx| {
        let mut initial = document(&source);
        initial.editor.focused = true;
        initial.preferences.values_mut().editor.soft_wrap = wrap;
        initial.preferences.values_mut().smooth_caret = false;
        crate::app::editing::configure_all(&mut initial);
        let id = initial.workspace.active_document().unwrap();
        let doc = &initial.workspace.documents[&id];
        let stamp = doc.stamp(id);
        let range = 0..doc.buffer.line_start(3);
        crate::app::folding::publish_syntax(
            &mut initial,
            stamp,
            Some(Arc::from(std::slice::from_ref(&range))),
        );
        let state = AppContext::detached(cx.state(initial));
        let git = cx.state(GitStoreSnapshot::default());
        *output.lock().unwrap() = Some(state.clone());
        let id = UiId::new("fold-cursor-test");
        let focus = cx.focus_handle(id.clone());
        render(PaneId::new(1), rect, state, git, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let find = |session: &UiSession, name: &str| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|n| n.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
            .map(|n| n.layout_rect)
    };
    let arrow = find(&session, "Fold code at line 1").expect("the fold arrow");
    let pointer = PointerData::mouse(Point::new(
        (arrow.left + arrow.right) / 2.0,
        (arrow.top + arrow.bottom) / 2.0,
    ));
    for input in [
        InputEvent::PointerDown {
            pointer,
            button: PointerButton::Left,
        },
        InputEvent::PointerUp {
            pointer,
            button: PointerButton::Left,
        },
    ] {
        session.dispatch_input(
            input,
            &application,
            &lgui::window::WindowId::new("fold-cursor"),
        );
        session.render_view(&view, rect, UiScale::ONE);
    }
    if case.select_all {
        state.update(|app| {
            if let Some(mut editor) = app.workspace.active_editor_mut() {
                editor.select_all();
            }
        });
    }
    if case.scroll_to_end {
        state.update(|app| {
            let id = app.workspace.active().unwrap();
            let map = crate::app::editing::projection(app, id, rect);
            let buffer = app.workspace.active_editor().unwrap();
            let left = fonts::editor().gutter_w_for_lines(buffer.line_count()) + theme::CODE_PAD;
            let max_x = crate::ui::editor::projection::metrics(rect, left, &buffer, &map).max_x;
            let (_, y) = app.workspace.active_scroll();
            app.workspace.set_active_scroll(max_x, y);
        });
    }
    session.render_view(&view, rect, UiScale::ONE);
    let Some(label) = find(&session, "Expand folded lines") else {
        return vec![format!("{}: there is no label", case.name)];
    };
    let mut found = Vec::new();
    for share in [0.05, 0.25, 0.5, 0.75, 0.95] {
        let x = label.left + (label.right - label.left) * share;
        let point = Point::new(x, (label.top + label.bottom) / 2.0);
        if x < 0.0 || x >= rect.right || point.y >= rect.bottom {
            continue;
        }
        let cursor = session.tree().cursor_at(point);
        if cursor != Some(CursorIcon::Pointer) {
            // The nodes under the point, the frontmost last.
            let under: Vec<String> = session
                .tree()
                .nodes()
                .iter()
                .filter(|n| n.hit_rect.contains(point))
                .map(|n| {
                    format!(
                        "{:?} {:?} {:?} {:?}",
                        n.id,
                        n.hit_rect,
                        n.cursor,
                        n.semantics.as_ref().and_then(|s| s.name.as_deref())
                    )
                })
                .collect();
            found.push(format!(
                "{}: x={x:.0} of the label {:.0}..{:.0} gives {cursor:?}; under it:\n    {}",
                case.name,
                label.left,
                label.right,
                under.join("\n    ")
            ));
        }
    }
    found
}

#[test]
fn the_pointer_is_a_hand_over_the_label_of_a_folded_block_wherever_it_is() {
    let short = "fn short() {\n  hidden();\n}\nnext\n";
    let long_header = format!("fn {}() {{\n  hidden();\n}}\nnext\n", "n".repeat(120));
    let tall = format!("{short}{}", "more\n".repeat(80));
    let mut cases = vec![
        Case::new("short line", short, 420.0),
        Case::new(
            "wide characters",
            "fn 中文中文() {\n  hidden();\n}\nnext\n",
            420.0,
        ),
        Case::new(
            "a tab in the header",
            "\tfn tabbed() {\n  hidden();\n}\nnext\n",
            420.0,
        ),
        Case::new("tall, so a scrollbar", &tall, 300.0),
    ];
    let mut at_end = Case::new("long line, scrolled to its end", &long_header, 420.0);
    at_end.scroll_to_end = true;
    cases.push(at_end);
    let mut selected = Case::new("everything selected", short, 420.0);
    selected.select_all = true;
    cases.push(selected);
    let mut wrapped = Case::new("soft wrap", &long_header, 240.0);
    wrapped.wrap = true;
    cases.push(wrapped);
    let found: Vec<String> = cases.iter().flat_map(misses).collect();
    assert!(found.is_empty(), "\n{}", found.join("\n"));
}
