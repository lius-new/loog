//! A menu built at run time: at the pointer or beside a control, with lists
//! opening beside their rows, more rows than the window holds, and the keys.

use crate::core::{part, Id, Ui};
use crate::display::scroll_bar;
use crate::kit::{backing, hot, row_fill, place_id};
use crate::icons::Icon;
use crate::surfaces::{block, menu_entry, menu_rule, Lead, MenuEntry, ENTRY_HEIGHT, RULE_HEIGHT};
use loog_render::{Canvas, Color, Key, Rect};

const PADDING: f32 = 4.0;
/// The room of the button that takes a row off its list.
const REMOVE: f32 = 22.0;
/// How far apart the positions of a long list's scrollbar are.
const STEP: f32 = 24.0;

/// What a row of a menu is. The caller keeps what choosing one does.
pub trait MenuItem: Clone + 'static {
    fn entry(&self) -> MenuEntry<'_>;
    /// A rule is drawn above this row.
    fn ruled(&self) -> bool {
        false
    }
    /// Whether pressing the row does anything.
    fn takes_press(&self) -> bool;
    /// Whether the row has a button that takes it off the list.
    fn removable(&self) -> bool {
        false
    }
    fn has_lead(&self) -> bool {
        false
    }
    /// What stands before the label, centred in `at`.
    fn lead(&self, _c: &mut Canvas<'_>, _at: Rect, _ink: Color) {}
}

/// The measures of a menu.
#[derive(Clone, Copy)]
pub struct Measures {
    pub width: f32,
    pub row: f32,
    pub rule: f32,
    /// What a row is in from the sides of the menu.
    pub side: f32,
    /// What a rule is in from them.
    pub rule_side: f32,
    /// How close to the edges of the window the menu may come.
    pub inset: f32,
    /// Turns to the other side of its point where it would not fit.
    pub flips: bool,
    /// The height of the window that is not for menus.
    pub reserved: f32,
}

impl Default for Measures {
    fn default() -> Self {
        Measures { width: 288.0, row: ENTRY_HEIGHT, rule: RULE_HEIGHT, side: PADDING, rule_side: PADDING, inset: 4.0, flips: false, reserved: 0.0 }
    }
}

/// A part of the menu on screen, so that the caller can tell what is pressed.
#[derive(Clone, Copy)]
pub enum MenuPart {
    Panel,
    Row(usize, usize),
    Remove(usize),
}

#[derive(Clone, Copy)]
pub struct MenuPlace {
    pub part: MenuPart,
    pub area: Rect,
    /// The name the part's component goes by.
    pub id: Id,
}

/// What a key did.
pub enum MenuKey {
    Unused,
    Used,
    /// The row at this depth and index was chosen.
    Press(usize, usize),
    /// The list beside this row was asked for.
    Expand(usize, usize),
    Close,
}

#[derive(Clone)]
pub struct PopupMenu<I> {
    pub measures: Measures,
    pub x: f32,
    pub y: f32,
    /// The lower edge the menu stands on, for one that opens upwards.
    pub above: Option<f32>,
    pub rows: Vec<I>,
    pub selected: Option<usize>,
    /// The first row shown, of a list longer than the window.
    scroll: usize,
    /// The row whose list is beside this menu, and that list.
    pub child: Option<(usize, Box<PopupMenu<I>>)>,
}

impl<I: MenuItem> PopupMenu<I> {
    pub fn new(x: f32, y: f32, rows: Vec<I>) -> Self {
        PopupMenu { measures: Measures::default(), x, y, above: None, rows, selected: None, scroll: 0, child: None }
    }

    pub fn measured(mut self, measures: Measures) -> Self {
        self.measures = measures;
        self
    }

    fn height_of(&self, rows: std::ops::Range<usize>) -> f32 {
        let m = self.measures;
        self.rows[rows].iter().map(|row| m.row + if row.ruled() { m.rule } else { 0.0 }).sum::<f32>() + PADDING * 2.0
    }

    /// The rows that fit in a window this high.
    fn fitting(&self, window: f32) -> std::ops::Range<usize> {
        let room = window - self.measures.reserved - PADDING * 2.0;
        let mut used = 0.0;
        let first = self.scroll.min(self.rows.len().saturating_sub(1));
        let mut end = first;
        for row in &self.rows[first..] {
            used += self.measures.row + if row.ruled() { self.measures.rule } else { 0.0 };
            if used > room {
                break;
            }
            end += 1;
        }
        first..end.max(first + 1).min(self.rows.len())
    }

    /// Where the menu is drawn in a window of this size.
    pub fn area(&self, window: (f32, f32)) -> Rect {
        let m = self.measures;
        let height = self.height_of(self.fitting(window.1));
        let x = if m.flips && self.x + m.width > window.0 { self.x - m.width } else { self.x };
        let y = if m.flips && self.y + height > window.1 { self.y - height } else { self.y };
        let x = x.min(window.0 - m.width - m.inset).max(m.inset);
        let y = match self.above {
            Some(edge) => (edge - height).max(m.inset),
            None => y.min(window.1 - height - m.inset).max(m.inset),
        };
        Rect::new(x, y, m.width, height)
    }

    /// Scrolls so that `row` is in sight.
    pub fn reveal(&mut self, row: usize, window: f32) {
        self.scroll = self.scroll.min(row);
        while !self.fitting(window).contains(&row) && self.scroll < row {
            self.scroll += 1;
        }
    }

    pub fn level(&self, depth: usize) -> Option<&Self> {
        match depth {
            0 => Some(self),
            _ => self.child.as_ref()?.1.level(depth - 1),
        }
    }

    pub fn level_mut(&mut self, depth: usize) -> Option<&mut Self> {
        match depth {
            0 => Some(self),
            _ => self.child.as_mut()?.1.level_mut(depth - 1),
        }
    }

    /// The innermost list, which the keys move in.
    pub fn depth(&self) -> usize {
        self.child.as_ref().map_or(0, |(_, child)| 1 + child.depth())
    }

    /// Lists `rows` beside the row at `index` of the list at `depth`.
    pub fn open_beside(&mut self, depth: usize, index: usize, rows: Vec<I>, window: (f32, f32)) {
        let Some(level) = self.level_mut(depth) else { return };
        let area = level.area(window);
        let m = level.measures;
        let before = level.height_of(level.fitting(window.1).start..index) - PADDING * 2.0;
        let right = area.x + area.w - 2.0;
        let x = if right + m.width + m.inset <= window.0 { right } else { area.x - m.width + 2.0 };
        level.child = Some((index, Box::new(PopupMenu::new(x, area.y + before, rows).measured(m))));
    }

    pub fn key(&mut self, key: Key, window: f32) -> MenuKey {
        let depth = self.depth();
        // A list opened by the pointer takes the keys once one of its rows is chosen.
        let depth = if depth > 0 && self.level(depth).is_some_and(|p| p.selected.is_none()) && key != Key::Right {
            depth - 1
        } else {
            depth
        };
        let Some(level) = self.level_mut(depth) else { return MenuKey::Unused };
        let count = level.rows.len();
        match key {
            Key::Down | Key::Up => {
                let down = key == Key::Down;
                let mut at = level.selected.unwrap_or(if down { count - 1 } else { 0 });
                for _ in 0..count {
                    at = if down { (at + 1) % count } else { (at + count - 1) % count };
                    if level.rows[at].takes_press() {
                        level.selected = Some(at);
                        level.reveal(at, window);
                        break;
                    }
                }
                MenuKey::Used
            }
            Key::Right => level.selected.map_or(MenuKey::Used, |index| MenuKey::Expand(depth, index)),
            Key::Left => {
                if let Some(outer) = depth.checked_sub(1).and_then(|d| self.level_mut(d)) {
                    outer.child = None;
                }
                MenuKey::Used
            }
            Key::Enter => level.selected.map_or(MenuKey::Used, |index| MenuKey::Press(depth, index)),
            Key::Escape => MenuKey::Close,
            _ => MenuKey::Unused,
        }
    }

    /// Turns the wheel over the list under the point.
    pub fn wheel(&mut self, x: f32, y: f32, rows: isize, window: (f32, f32)) {
        for depth in (0..=self.depth()).rev() {
            let Some(level) = self.level_mut(depth) else { continue };
            if !level.area(window).contains(x, y) {
                continue;
            }
            let shown = level.fitting(window.1).len();
            let most = level.rows.len().saturating_sub(shown) as isize;
            level.scroll = (level.scroll as isize + rows).clamp(0, most) as usize;
            level.child = None;
            break;
        }
    }

    /// Shows the menu over everything, dropping into place. Returns where its
    /// parts are.
    pub fn show(&mut self, ui: &mut Ui, id: Id, window: (f32, f32)) -> Vec<MenuPlace> {
        // It goes only when the caller says so, not by a press beside it.
        ui.set_modal(id);
        ui.open(id);
        let mut places = Vec::new();
        self.lay(ui, id, window, 0, true, &mut places);
        places
    }

    /// Draws a menu that was closed while it goes. Says whether any is left.
    pub fn leave(&mut self, ui: &mut Ui, id: Id, window: (f32, f32)) -> bool {
        ui.close(id);
        if !ui.showing(id) {
            return false;
        }
        self.lay(ui, id, window, 0, false, &mut Vec::new());
        true
    }

    fn lay(&mut self, ui: &mut Ui, id: Id, window: (f32, f32), depth: usize, open: bool, places: &mut Vec<MenuPlace>) {
        let m = self.measures;
        // Where the scrollbar was dragged to in the last frame.
        let dragged = part(id, 900_000 + depth);
        if ui.flag(dragged) {
            ui.set_flag(dragged, false);
            let top = ui.number(dragged) as usize;
            if top != self.scroll {
                (self.scroll, self.child) = (top, None);
            }
        }
        let area = self.area(window);
        let shown = self.fitting(window.1);
        places.push(MenuPlace { part: MenuPart::Panel, area, id: part(id, 800_000 + depth) });
        let marked = [self.selected, self.child.as_ref().map(|(index, _)| *index)];
        let mut rows = Vec::new();
        let mut y = area.y + PADDING;
        for index in shown.clone() {
            let row = &self.rows[index];
            let rule = (row.ruled() && m.rule > 0.0).then(|| Rect::new(area.x + m.rule_side, y, area.w - m.rule_side * 2.0, m.rule));
            y += rule.map_or(0.0, |r| r.h);
            let r = Rect::new(area.x + m.side, y, area.w - m.side * 2.0, m.row);
            y += m.row;
            // The row keeps its width for the pointer; its words stop short of the button.
            let words = Rect::new(r.x, r.y, r.w - if row.removable() { REMOVE } else { 0.0 }, r.h);
            let name = part(id, depth * 100_000 + index * 2);
            if row.takes_press() {
                places.push(MenuPlace { part: MenuPart::Row(depth, index), area: words, id: name });
            }
            let cross = row.removable().then(|| Rect::new(r.x + r.w - REMOVE, r.y + 2.0, REMOVE, r.h - 4.0));
            if let Some(cross) = cross {
                places.push(MenuPlace { part: MenuPart::Remove(index), area: cross, id: place_id(cross, 21) });
            }
            rows.push((row.clone(), rule, words, name, cross, marked.contains(&Some(index))));
        }
        let most = self.rows.len().saturating_sub(shown.len());
        let (top, height) = (self.scroll.min(most), area.h);
        let paint = move |ui: &mut Ui, c: &mut Canvas<'_>| {
            if depth == 0 && open {
                block(ui, part(id, 950_000));
            }
            backing(c, ui, part(id, 800_000 + depth), area);
            for (row, rule, words, name, cross, marked) in rows {
                if let Some(rule) = rule {
                    menu_rule(c, ui, rule);
                }
                let mut draw = |c: &mut Canvas<'_>, at: Rect, ink: Color| row.lead(c, at, ink);
                let lead: Option<Lead<'_>> = if row.has_lead() { Some(&mut draw) } else { None };
                menu_entry(c, ui, name, words, row.entry(), marked, lead);
                if let Some(cross) = cross {
                    let look = hot(ui, place_id(cross, 21), "", cross);
                    row_fill(c, ui, cross, 4.0, look, None);
                    let ink = ui.theme.muted_foreground;
                    crate::kit::icon(c, cross, Icon::Close, 12.0, ink);
                }
            }
            if most > 0 {
                let offset = top as f32 * STEP;
                let next = scroll_bar(c, ui, part(id, 850_000 + depth), area, height + most as f32 * STEP, offset, false);
                if next != offset {
                    ui.set_number(dragged, (next / STEP).round());
                    ui.set_flag(dragged, true);
                    c.animate();
                }
            }
        };
        let level = if depth == 0 { id } else { part(id, 700_000 + depth) };
        if depth > 0 && open {
            ui.set_modal(level);
            ui.open(level);
        }
        ui.popup(if open { level } else { id }, area, paint);
        if let Some((_, child)) = &mut self.child {
            child.lay(ui, id, window, depth + 1, open, places);
        }
    }
}
