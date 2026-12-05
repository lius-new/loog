use super::*;

#[test]
fn clipboard_cut_paste_and_undo_preserve_unicode_and_selection() {
    let mut app = document("你好 world");
    let clipboard = TestClipboard::default();
    app.workspace
        .active_editor_mut()
        .unwrap()
        .select_range(0..6);
    apply_command(&mut app, Command::Copy, &clipboard).unwrap();
    assert_eq!(clipboard.read_text().unwrap().as_deref(), Some("你好"));
    apply_command(&mut app, Command::Cut, &clipboard).unwrap();
    assert_eq!(app.workspace.active_editor().unwrap().text(), " world");
    apply_command(&mut app, Command::Undo, &clipboard).unwrap();
    assert_eq!(
        app.workspace.active_editor().unwrap().selected_text(),
        Some("你好")
    );
    clipboard.write_text("再见").unwrap();
    apply_command(&mut app, Command::Paste, &clipboard).unwrap();
    assert_eq!(app.workspace.active_editor().unwrap().text(), "再见 world");
}

#[test]
fn clipboard_failure_and_empty_clipboard_never_destroy_selection() {
    let mut app = document("keep this");
    app.workspace.active_editor_mut().unwrap().select_all();
    let unavailable = TestClipboard {
        fail: true,
        ..Default::default()
    };
    for command in [Command::Cut, Command::Copy, Command::Paste] {
        assert!(apply_command(&mut app, command, &unavailable).is_err());
        assert_eq!(
            app.workspace.active_editor().unwrap().selected_text(),
            Some("keep this")
        );
    }
    apply_command(&mut app, Command::Paste, &TestClipboard::default()).unwrap();
    assert_eq!(
        app.workspace.active_editor().unwrap().selected_text(),
        Some("keep this")
    );
    assert!(!app.workspace.active_editor().unwrap().can_undo());
}

#[test]
fn editing_commands_promote_a_preview_while_navigation_does_not() {
    let mut app = AppState::new();
    let preview = app
        .workspace
        .test_preview_view("preview.txt".into(), "hello".into());
    let clipboard = TestClipboard::default();

    apply_command(
        &mut app,
        Command::Move(normal::Movement::Right, false),
        &clipboard,
    )
    .unwrap();
    assert_eq!(app.workspace.preview(), Some(preview));
    apply_command(&mut app, Command::Undo, &clipboard).unwrap();
    assert_eq!(app.workspace.preview(), Some(preview));

    clipboard.write_text("!").unwrap();
    apply_command(&mut app, Command::Paste, &clipboard).unwrap();
    assert_ne!(app.workspace.preview(), Some(preview));
    assert_eq!(app.workspace.active_editor().unwrap().text(), "h!ello");
}

#[test]
fn a_failed_cut_does_not_promote_or_modify_a_preview() {
    let mut app = AppState::new();
    let preview = app
        .workspace
        .test_preview_view("preview.txt".into(), "hello".into());
    app.workspace.active_editor_mut().unwrap().select_all();
    let unavailable = TestClipboard {
        fail: true,
        ..Default::default()
    };

    assert!(apply_command(&mut app, Command::Cut, &unavailable).is_err());
    assert_eq!(app.workspace.preview(), Some(preview));
    assert_eq!(app.workspace.active_editor().unwrap().text(), "hello");
}

#[test]
fn tab_expansion_keeps_source_indices_and_visual_columns_in_sync() {
    let (display, mapping, width) = expand_tabs("a\t中\tb", 0);
    assert_eq!(display, "a   中  b");
    assert_eq!(mapping, vec![0, 1, 4, 5, 7, 8]);
    assert_eq!(width, 9);
    assert_eq!(
        fallback_hit_column("a\t中\tb", 5.9 * fonts::editor().char_w),
        3
    );
    assert_eq!(fallback_hit_column("👩‍💻x", 1.5 * fonts::editor().char_w), 3);
}

#[test]
fn held_pointer_scrolls_and_extends_selection_without_mouse_movement() {
    let mut app = document(&(0..100).map(|i| format!("line {i}\n")).collect::<String>());
    let rect = UiRect::new(0.0, 0.0, 400.0, 100.0);
    app.editor.drag = Some(DragSelection {
        document: app.workspace.active().unwrap(),
        origin: 0..0,
        unit: SelectionUnit::Character,
        point: (100.0, 150.0),
    });
    assert!(drag_scroll_tick(&mut app, rect));
    let first = app.workspace.active_scroll().1;
    let first_selection = app.workspace.active_editor().unwrap().selection().unwrap();
    assert!(drag_scroll_tick(&mut app, rect));
    assert!(app.workspace.active_scroll().1 > first);
    assert!(
        app.workspace
            .active_editor()
            .unwrap()
            .selection()
            .unwrap()
            .end
            > first_selection.end
    );
    app.editor.drag = None;
    assert!(!drag_scroll_tick(&mut app, rect));
}

#[test]
fn scrollbar_drag_uses_window_pointer_outside_the_scrollbar_strip() {
    let mut app = document(&(0..100).map(|i| format!("line {i}\n")).collect::<String>());
    let rect = UiRect::new(0.0, 0.0, 400.0, 100.0);
    app.editor.editor_vertical_scrollbar_dragging = true;
    app.editor.editor_vertical_scrollbar_drag_offset = 4.0;

    assert!(drag_scrollbars(&mut app, rect, 40.0, 500.0));
    let bottom = app.workspace.active_scroll().1;
    assert!(bottom > 0.0);

    assert!(drag_scrollbars(&mut app, rect, 40.0, rect.top));
    assert_eq!(app.workspace.active_scroll().1, 0.0);
    assert!(finish_scrollbar_drag(&mut app));
    assert!(!app.editor.editor_vertical_scrollbar_dragging);
    assert!(!finish_scrollbar_drag(&mut app));

    let mut app = document(&"x".repeat(1_000));
    app.editor.editor_horizontal_scrollbar_dragging = true;
    app.editor.editor_horizontal_scrollbar_drag_offset = 4.0;

    assert!(drag_scrollbars(&mut app, rect, 1_000.0, 40.0));
    assert!(app.workspace.active_scroll().0 > 0.0);
    assert!(drag_scrollbars(&mut app, rect, rect.left, 40.0));
    assert_eq!(app.workspace.active_scroll().0, 0.0);
    assert!(finish_scrollbar_drag(&mut app));
    assert!(!app.editor.editor_horizontal_scrollbar_dragging);
}

#[test]
fn gutter_drag_selects_whole_lines_in_both_directions() {
    let mut app = document("one\ntwo\nthree");
    let rect = UiRect::new(0.0, 0.0, 400.0, 300.0);
    app.editor.drag = Some(DragSelection {
        document: app.workspace.active().unwrap(),
        origin: 4..8,
        unit: SelectionUnit::Line,
        point: (5.0, 1.0),
    });
    update_drag_selection(&mut app, rect);
    assert_eq!(
        app.workspace.active_editor().unwrap().selected_text(),
        Some("one\ntwo\n")
    );
    app.editor.drag.as_mut().unwrap().point.1 = fonts::editor().line_h * 2.0 + 1.0;
    update_drag_selection(&mut app, rect);
    assert_eq!(
        app.workspace.active_editor().unwrap().selected_text(),
        Some("two\nthree")
    );
}

#[test]
fn switching_documents_cancels_drag_and_keeps_undo_histories_independent() {
    let mut app = document("first");
    let first = app.workspace.active().unwrap();
    normal::insert(&mut app.workspace.active_editor_mut().unwrap(), "A");
    app.editor.drag = Some(DragSelection {
        document: first,
        origin: 0..0,
        unit: SelectionUnit::Character,
        point: (100.0, 500.0),
    });
    app.workspace
        .test_open_view("second.txt".into(), "second".into());
    normal::insert(&mut app.workspace.active_editor_mut().unwrap(), "B");
    assert!(drag_scroll_tick(
        &mut app,
        UiRect::new(0.0, 0.0, 400.0, 100.0)
    ));
    assert!(app.editor.drag.is_none());
    app.workspace.active_editor_mut().unwrap().undo();
    assert_eq!(app.workspace.active_editor().unwrap().text(), "second");
    app.workspace.set_active(first);
    assert_eq!(app.workspace.active_editor().unwrap().text(), "Afirst");
    app.workspace.active_editor_mut().unwrap().undo();
    assert_eq!(app.workspace.active_editor().unwrap().text(), "first");
}
