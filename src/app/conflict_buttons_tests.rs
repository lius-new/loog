//! The buttons over a Git conflict keep the side they name.
use super::*;
use crate::features::git::conflict::ConflictRegion;
use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};

const FILE: &str = "a\n<<<<<<< x\nL\n=======\nR\n>>>>>>> y\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\nn\no\np\nq\nr\ns\nt\nu\nv\nw\nx\ny\nz\n1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";

/// Opens a conflicted file in the real editor view, clicks the button named `label`
/// and returns the text of the file afterwards.
fn text_after_clicking(label: &str) -> String {
    clicked_in(label, FILE)
}

fn clicked_in(label: &str, file: &str) -> String {
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let fonts_handle = crate::ui::test_support::install_text_environment(&context);
    std::mem::forget(fonts_handle);
    fonts::set(&fonts::FontSettings::EDITOR, &fonts::FontSettings::TERMINAL);
    let path = std::env::temp_dir().join(format!(
        "loog-conflict-buttons-{}-{}.txt",
        std::process::id(),
        LANGUAGE_CASES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut app = AppState::new();
    app.workspace.open_path(path.clone(), file.into());
    app.editor.focused = true;
    let region = ConflictRegion {
        start: 2,
        current: 3..4,
        separator: 4,
        incoming: 5..6,
        end: 6,
    };
    // Where an editor sits beside a sidebar and under a title bar, not at the origin.
    let rect = UiRect::new(260.0, 90.0, 1060.0, 490.0);
    let viewport = UiRect::new(0.0, 0.0, 1100.0, 520.0);
    let initial = Arc::new(Mutex::new(Some(app)));
    let exposed = Arc::new(Mutex::new(None));
    let output = exposed.clone();
    let tasks = crate::app::test_support::UiTasks::default();
    let runtime = Arc::new(crate::app::runtime::AppRuntime::default());
    runtime.set_application(tasks.application());
    let view_runtime = runtime.clone();
    let view: lgui::application::AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| initial.lock().unwrap().take().unwrap()))
            .with_runtime(&view_runtime);
        let git = cx.state_with(|| GitStoreSnapshot {
            conflicts: BTreeMap::from([(path.clone(), Arc::from(vec![region.clone()]))]).into(),
            ..Default::default()
        });
        *output.lock().unwrap() = Some(state.clone());
        let id = UiId::new("conflict-buttons-test");
        let focus = cx.focus_handle(id.clone());
        render(PaneId::new(1), rect, state, git, id, focus)
    });
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state: AppContext = exposed.lock().unwrap().clone().unwrap();
    session.render_view(&view, viewport, UiScale::ONE);

    let bounds = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.semantics
                .as_ref()
                .and_then(|s| s.name.as_deref())
                .is_some_and(|name| name.starts_with(label))
        })
        .unwrap_or_else(|| panic!("no button named {label}"))
        .paint_bounds;
    let point = Point::new(
        (bounds.left + bounds.right) / 2.0,
        (bounds.top + bounds.bottom) / 2.0,
    );
    for input in [
        InputEvent::PointerMove(PointerData::mouse(point)),
        InputEvent::PointerDown {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        },
        InputEvent::PointerUp {
            pointer: PointerData::mouse(point),
            button: PointerButton::Left,
        },
    ] {
        let events = session.handle_input(input);
        session.dispatch_output(
            events,
            &context,
            &lgui::window::WindowId::new("conflict-buttons-test"),
        );
        tasks.run_all();
        session.render_view(&view, viewport, UiScale::ONE);
    }
    let app = state.get();
    app.workspace
        .active_editor()
        .unwrap()
        .text_snapshot()
        .to_string()
}

#[test]
fn accept_current_keeps_the_current_side() {
    assert!(text_after_clicking("Accept Current").starts_with("a\nL\nb\n"));
}

#[test]
fn accept_incoming_keeps_the_incoming_side() {
    assert!(text_after_clicking("Accept Incoming").starts_with("a\nR\nb\n"));
}

#[test]
fn accept_both_keeps_both_sides() {
    assert!(text_after_clicking("Accept Both").starts_with("a\nL\nR\nb\n"));
}

#[test]
fn every_button_works_in_a_file_with_windows_line_endings() {
    let file = FILE.replace('\n', "\r\n");
    assert!(clicked_in("Accept Current", &file).starts_with("a\r\nL\r\nb\r\n"));
    assert!(clicked_in("Accept Incoming", &file).starts_with("a\r\nR\r\nb\r\n"));
    assert!(clicked_in("Accept Both", &file).starts_with("a\r\nL\r\nR\r\nb\r\n"));
}
