use super::*;

#[test]
fn keyboard_reveal_scrolls_to_the_document_end() {
    let mut app = document(&"long line\n".repeat(100));
    app.workspace
        .active_editor_mut()
        .unwrap()
        .select_to(usize::MAX, false);
    reveal_cursor(&mut app, UiRect::new(0.0, 0.0, 400.0, 100.0));
    assert_eq!(
        app.workspace.active_scroll().1,
        101.0 * fonts::editor().line_h - 100.0
    );
}

#[test]
fn visible_range_keeps_only_rows_around_the_viewport() {
    let line = fonts::editor().line_h;
    assert_eq!(visible_line_range(10.0 * line, 5.0 * line, 100), 9..16);
}

#[test]
fn thumb_geometry_maps_the_full_scroll_range_to_the_track() {
    let start = thumb_geometry(10.0, 100.0, 100.0, 400.0, 0.0);
    let end = thumb_geometry(10.0, 100.0, 100.0, 400.0, 300.0);

    assert_eq!(
        start,
        ThumbGeometry {
            start: 10.0,
            length: 28.0
        }
    );
    assert_eq!(
        end,
        ThumbGeometry {
            start: 82.0,
            length: 28.0
        }
    );
}

#[test]
fn visual_columns_expand_tabs_and_wide_characters() {
    assert_eq!(visual_columns("a\tb"), 5);
    assert_eq!(visual_columns("a界b"), 4);
}

#[test]
fn pointer_line_accounts_for_vertical_scroll_and_clamps_to_document() {
    assert_eq!(
        line_index_from_point(100.0, 100.0, fonts::editor().line_h * 2.0, 10),
        2
    );
    assert_eq!(line_index_from_point(50.0, 100.0, 0.0, 10), 0);
    assert_eq!(line_index_from_point(900.0, 100.0, 0.0, 10), 9);
}
