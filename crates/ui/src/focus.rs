//! Which control the keyboard is on.
//!
//! Controls are listed in the order they are drawn. A scope, such as a dialog,
//! keeps Tab inside itself until it closes.

use loog_render::{Event, Key};

pub type Id = u64;

#[derive(Default)]
pub struct Focus {
    /// The controls of the last frame and the scope each is in.
    order: Vec<(Id, u32)>,
    current: Option<Id>,
    /// Open scopes, innermost last, with what had focus before each and
    /// whether it showed.
    scopes: Vec<(u32, Option<Id>, bool)>,
    /// The ring shows only when the keyboard put focus there.
    visible: bool,
}

impl Focus {
    /// Start of a frame.
    pub fn begin(&mut self) {
        self.order.clear();
    }

    /// Lists a control that can take focus, in scope 0 or an open one.
    pub fn add(&mut self, id: Id, scope: u32) {
        self.order.push((id, scope));
    }

    pub fn current(&self) -> Option<Id> {
        self.current
    }

    pub fn has(&self, id: Id) -> bool {
        self.current == Some(id)
    }

    /// Whether to draw the focus ring on `id`.
    pub fn ring(&self, id: Id) -> bool {
        self.visible && self.has(id)
    }

    /// A pointer press on a control.
    pub fn click(&mut self, id: Option<Id>) {
        self.current = id;
        self.visible = false;
    }

    /// Moves focus there as the keyboard would, ring and all.
    pub fn show(&mut self, id: Id) {
        self.current = Some(id);
        self.visible = true;
    }

    pub fn open(&mut self, scope: u32) {
        self.scopes.push((scope, self.current, self.visible));
        self.current = None;
    }

    /// Closes a scope and those opened after it, giving focus back.
    pub fn close(&mut self, scope: u32) {
        if let Some(at) = self.scopes.iter().position(|s| s.0 == scope) {
            (self.current, self.visible) = (self.scopes[at].1, self.scopes[at].2);
            self.scopes.truncate(at);
        }
    }

    /// Tab and Shift+Tab. Returns `true` if focus moved.
    pub fn event(&mut self, event: Event) -> bool {
        let Event::Key { key: Key::Tab, mods } = event else {
            return false;
        };
        if mods.ctrl || mods.alt || mods.meta {
            return false;
        }
        self.step(if mods.shift { -1 } else { 1 })
    }

    /// Moves `by` controls within the innermost scope, wrapping around.
    pub fn step(&mut self, by: isize) -> bool {
        let scope = self.scopes.last().map_or(0, |s| s.0);
        let ids: Vec<Id> = self.order.iter().filter(|c| c.1 == scope).map(|c| c.0).collect();
        if ids.is_empty() {
            return false;
        }
        let count = ids.len() as isize;
        let from = ids.iter().position(|&i| Some(i) == self.current);
        let to = match from {
            Some(at) => (at as isize + by).rem_euclid(count),
            None if by < 0 => count - 1,
            None => 0,
        };
        self.current = Some(ids[to as usize]);
        self.visible = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loog_render::Modifiers;

    fn tab(shift: bool) -> Event {
        Event::Key { key: Key::Tab, mods: Modifiers { shift, ..Default::default() } }
    }

    fn frame(focus: &mut Focus, controls: &[(Id, u32)]) {
        focus.begin();
        controls.iter().for_each(|&(id, scope)| focus.add(id, scope));
    }

    #[test]
    fn closing_a_scope_gives_focus_back_as_it_looked() {
        let mut f = Focus::default();
        f.click(Some(1));
        f.open(7);
        f.show(2);
        f.close(7);
        assert!(f.has(1) && !f.ring(1), "what was clicked gets no ring from what the popup showed");
        f.show(1);
        f.open(7);
        f.click(Some(2));
        f.close(7);
        assert!(f.ring(1));
    }

    #[test]
    fn tab_goes_round_in_drawing_order() {
        let mut f = Focus::default();
        frame(&mut f, &[(1, 0), (2, 0), (3, 0)]);
        f.event(tab(true));
        assert!(f.ring(3));
        f.event(tab(false));
        assert!(f.ring(1));
        f.click(Some(2));
        assert!(f.has(2) && !f.ring(2), "a click shows no ring");
        f.event(tab(false));
        assert!(f.ring(3));
        assert!(!f.event(Event::key(Key::Enter)));
    }

    #[test]
    fn a_scope_traps_focus_and_gives_it_back() {
        let mut f = Focus::default();
        frame(&mut f, &[(1, 0)]);
        f.event(tab(false));
        f.open(7);
        frame(&mut f, &[(1, 0), (10, 7), (11, 7)]);
        for expected in [10, 11, 10] {
            f.event(tab(false));
            assert_eq!(f.current(), Some(expected));
        }
        f.close(7);
        assert_eq!(f.current(), Some(1));
    }
}
