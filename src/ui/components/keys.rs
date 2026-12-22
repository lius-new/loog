//! Arrow keys for a group whose members stand for one another.

use lgui::core::{KeyState, KeyboardEvent, LogicalKey, NamedKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Horizontal,
    Vertical,
}

/// The member a key press moves to from `current` of `len`, wrapping at the
/// ends. `None` for a key that does not move along `axis`.
pub(crate) fn step(event: &KeyboardEvent, axis: Axis, current: usize, len: usize) -> Option<usize> {
    let LogicalKey::Named(named) = event.key else {
        return None;
    };
    if event.state != KeyState::Down || len == 0 {
        return None;
    }
    let (back, forward) = match axis {
        Axis::Horizontal => (NamedKey::ArrowLeft, NamedKey::ArrowRight),
        Axis::Vertical => (NamedKey::ArrowUp, NamedKey::ArrowDown),
    };
    let current = current.min(len - 1);
    match named {
        key if key == back => Some((current + len - 1) % len),
        key if key == forward => Some((current + 1) % len),
        NamedKey::Home => Some(0),
        NamedKey::End => Some(len - 1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_wrap_and_other_keys_stay() {
        let press = |key| KeyboardEvent {
            state: KeyState::Down,
            key: LogicalKey::Named(key),
            ..Default::default()
        };
        let across = |key, at| step(&press(key), Axis::Horizontal, at, 3);
        assert_eq!(across(NamedKey::ArrowRight, 2), Some(0));
        assert_eq!(across(NamedKey::ArrowLeft, 0), Some(2));
        assert_eq!(across(NamedKey::End, 0), Some(2));
        assert_eq!(across(NamedKey::ArrowDown, 0), None);
        assert_eq!(
            step(&press(NamedKey::ArrowDown), Axis::Vertical, 0, 0),
            None
        );
    }
}
