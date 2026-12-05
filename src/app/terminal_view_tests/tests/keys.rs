//! Cursor blink, key sequences, pointer cells and the PTY size.

use super::*;

#[test]
fn focused_terminal_cursor_follows_blink_phase() {
    assert!(cursor_is_drawn(true, true, true));
    assert!(!cursor_is_drawn(true, true, false));
    assert!(cursor_is_drawn(true, false, false));
    assert!(!cursor_is_drawn(false, true, true));
}

#[test]
fn modified_navigation_keys_use_xterm_sequences() {
    use lgui::core::KeyModifiers;
    let left = LogicalKey::Named(NamedKey::ArrowLeft);
    assert_eq!(
        key_bytes(&key(left.clone(), KeyModifiers::empty()), false).unwrap(),
        b"\x1b[D"
    );
    assert_eq!(
        key_bytes(&key(left.clone(), KeyModifiers::empty()), true).unwrap(),
        b"\x1bOD"
    );
    assert_eq!(
        key_bytes(&key(left, KeyModifiers::CONTROL), false).unwrap(),
        b"\x1b[1;5D"
    );
    assert_eq!(
        key_bytes(
            &key(LogicalKey::Named(NamedKey::Delete), KeyModifiers::CONTROL),
            false
        )
        .unwrap(),
        b"\x1b[3;5~"
    );
    assert_eq!(
        key_bytes(
            &key(
                LogicalKey::Named(NamedKey::Backspace),
                KeyModifiers::CONTROL
            ),
            false
        )
        .unwrap(),
        b"\x08"
    );
}

#[test]
fn pointer_maps_to_the_nearest_cell_boundary() {
    let content = UiRect::new(10.0, 20.0, 400.0, 200.0);
    let point = |x, y| Point { x, y };
    assert_eq!(cell_at(content, point(10.0, 20.0), 5, 40), (0, 0));
    assert_eq!(
        cell_at(
            content,
            point(
                10.0 + terminal_cell_width() * 2.6,
                20.0 + terminal_line_h() * 1.5
            ),
            5,
            40
        ),
        (1, 3)
    );
    assert_eq!(cell_at(content, point(-50.0, 900.0), 5, 40), (4, 0));
    assert_eq!(cell_at(content, point(9_000.0, 0.0), 5, 40), (0, 40));
}

#[test]
fn terminal_resize_height_is_clamped_to_its_allowed_range() {
    assert_eq!(resized_height(600.0, 450.0, 420.0), 150.0);
    assert_eq!(resized_height(600.0, 550.0, 420.0), theme::TERMINAL_MIN_H);
    assert_eq!(resized_height(600.0, 100.0, 420.0), 420.0);
}

#[test]
fn pty_size_tracks_the_visible_terminal_body() {
    let small = pty_size(UiRect::new(0.0, 0.0, 400.0, 160.0));
    let large = pty_size(UiRect::new(0.0, 0.0, 800.0, 320.0));
    assert!(large.cols > small.cols);
    assert!(large.rows > small.rows);
    assert!(small.rows > 0 && small.cols > 1);
}
