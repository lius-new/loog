use super::*;

#[test]
fn a_late_composition_commit_lands_in_the_view_it_started_in() {
    let rect = UiRect::new(0.0, 0.0, 400.0, 300.0);
    let mut app = document("first");
    let first = app.workspace.active().unwrap();
    let left = app.workspace.active_pane();
    update_composition(&mut app, "ni", None);
    assert!(app.editor.preedit_for(left, first).is_some());

    let second = app
        .workspace
        .test_open_view("second.txt".into(), "second".into());
    assert!(app.editor.preedit_for(left, second).is_none());
    insert_text(&mut app, "你", rect);
    assert_eq!(app.workspace.active(), Some(second));
    assert_eq!(app.workspace.active_editor().unwrap().text(), "second");
    app.workspace.set_active(first);
    assert_eq!(app.workspace.active_editor().unwrap().text(), "你first");
    assert!(app.editor.ime.is_none());

    // Plain typing without a composition goes to the active view.
    insert_text(&mut app, "x", rect);
    assert_eq!(app.workspace.active_editor().unwrap().text(), "你xfirst");
}

#[test]
fn a_commit_for_a_closed_view_is_dropped() {
    let rect = UiRect::new(0.0, 0.0, 400.0, 300.0);
    let mut app = document("first");
    let first = app.workspace.active().unwrap();
    update_composition(&mut app, "ni", None);
    app.workspace
        .test_open_view("second.txt".into(), "second".into());
    app.workspace.test_close_document(first);
    insert_text(&mut app, "你", rect);
    assert_eq!(app.workspace.active_editor().unwrap().text(), "second");
}

#[test]
fn an_emptied_composition_moves_to_the_view_that_starts_the_next_one() {
    let mut app = document("first");
    let left = app.workspace.active_pane();
    let first = app.workspace.active().unwrap();
    update_composition(&mut app, "ni", None);
    update_composition(&mut app, "", None);
    let right = app
        .workspace
        .split(left, crate::domain::pane_layout::Direction::Right)
        .unwrap();
    let copied = app.workspace.active().unwrap();
    assert_ne!(copied, first);
    update_composition(&mut app, "hao", None);
    assert!(app.editor.preedit_for(right, copied).is_some());
    assert!(app.editor.preedit_for(left, first).is_none());
}

#[test]
fn p1_late_ime_commit_targets_its_source_view_even_after_a_pane_move() {
    let mut app = document("abc");
    let left = app.workspace.active_pane();
    let source = app.workspace.active().unwrap();
    update_composition(&mut app, "ni", None);
    let right = app
        .workspace
        .split(left, crate::domain::pane_layout::Direction::Right)
        .unwrap();
    let copied = app.workspace.active().unwrap();
    app.workspace.editor_mut(right).unwrap().set_cursor(3);
    app.workspace.move_item(left, source, right, 0);
    app.workspace.activate(right, copied);
    insert_text(&mut app, "你", UiRect::new(0.0, 0.0, 600.0, 400.0));
    assert_eq!(
        app.workspace.view(source).unwrap().source.selection.cursor,
        3
    );
    assert_eq!(
        app.workspace.view(copied).unwrap().source.selection.cursor,
        6
    );
    assert_eq!(app.workspace.active_editor().unwrap().text(), "你abc");
    assert_eq!(app.workspace.active(), Some(copied));
}

#[test]
fn p1_ime_commit_is_rejected_after_source_reader_source_round_trip() {
    use crate::domain::view::Presentation;
    let mut app = document("abc");
    let source = app.workspace.active().unwrap();
    update_composition(&mut app, "ni", None);
    app.workspace
        .set_presentation(source, Presentation::Markdown);
    app.workspace.set_presentation(source, Presentation::Source);
    insert_text(&mut app, "你", UiRect::new(0.0, 0.0, 600.0, 400.0));
    assert_eq!(app.workspace.active_editor().unwrap().text(), "abc");
    assert!(!app.workspace.active_editor().unwrap().can_undo());
}
