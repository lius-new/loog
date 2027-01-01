//! What every part of the window is made of: places that can be clicked, a
//! one-line text field and a scrollbar.

use super::theme::*;
use loog_ui::core::{id, nearest_stop, Ui};
use loog_ui::forms::{input_face, text_face, Entry, Typed};
use loog_ui::icons::Icon;
use loog_ui::kit::place_id;
use loog_render::{Canvas, Key, Modifiers, Rect, TextEdit};
use std::cell::RefCell;

pub(crate) fn contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// The clickable places of the last frame. A later one covers an earlier one.
pub(crate) struct Hits<T>(Vec<(Rect, T)>);

impl<T> Default for Hits<T> {
    fn default() -> Self {
        Hits(Vec::new())
    }
}

impl<T: Clone + PartialEq> Hits<T> {
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// Drops what was pushed since there were `len`.
    pub(crate) fn truncate(&mut self, len: usize) {
        self.0.truncate(len);
    }

    /// Drops what was pushed since there were `len` and lies wholly from `y`
    /// down, where it was clipped away.
    pub(crate) fn cut_below(&mut self, len: usize, y: f32) {
        let mut at = 0;
        self.0.retain(|(rect, _)| {
            at += 1;
            at <= len || rect.y < y
        });
    }

    /// Drops the places of the targets `keep` turns down.
    pub(crate) fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        self.0.retain(|(_, target)| keep(target));
    }

    pub(crate) fn push(&mut self, rect: Rect, target: T) {
        self.0.push((rect, target));
    }

    pub(crate) fn at(&self, x: f32, y: f32) -> Option<T> {
        self.0.iter().rev().find(|(r, _)| contains(*r, x, y)).map(|(_, t)| t.clone())
    }

    /// The area of what answers at a point.
    pub(crate) fn rect_at(&self, x: f32, y: f32) -> Option<Rect> {
        self.0.iter().rev().find(|(r, _)| contains(*r, x, y)).map(|(r, _)| *r)
    }

    /// Every place, in the order drawn.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (Rect, &T)> {
        self.0.iter().map(|(r, t)| (*r, t))
    }

    pub(crate) fn rect_of(&self, target: &T) -> Option<Rect> {
        self.0.iter().rev().find(|(_, t)| t == target).map(|(r, _)| *r)
    }
}

/// The top of a line of `size` text centred in a row.
pub(crate) fn text_top(row: Rect, size: f32) -> f32 {
    row.y + (row.h - size * 1.45) * 0.5
}

/// One line of editable text.
#[derive(Clone, Default)]
pub(crate) struct Field {
    pub(crate) edit: TextEdit,
    pub(crate) composing: String,
    /// What is typed is drawn as dots.
    pub(crate) masked: bool,
    /// Where it was drawn last, and where the caret can stand in it.
    places: RefCell<(Rect, Vec<(f32, f32, usize)>)>,
}

impl Field {
    pub(crate) fn text(&self) -> &str {
        self.edit.text()
    }

    pub(crate) fn set(&mut self, text: &str) {
        self.edit = TextEdit::default();
        self.edit.insert(text);
    }

    /// The button went down: puts the caret there, when it is on the field.
    /// A second and third press take the word and all of it.
    pub(crate) fn press(&mut self, x: f32, y: f32, clicks: u8, extend: bool) -> bool {
        let places = self.places.borrow();
        if !contains(places.0, x, y) {
            return false;
        }
        self.edit.press(nearest_stop(&places.1, (x, y)), clicks, extend);
        true
    }

    /// The held button moved: selects up to there, also from beside the field.
    pub(crate) fn drag(&mut self, x: f32, y: f32) {
        self.edit.drag(nearest_stop(&self.places.borrow().1, (x, y)));
    }

    /// Returns whether the field took the key.
    pub(crate) fn key(&mut self, key: Key, mods: Modifiers) -> bool {
        self.edit.key(key, mods)
    }

    pub(crate) fn draw(&self, canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect, placeholder: &str) {
        self.draw_box(canvas, ui, r, placeholder, true);
    }

    /// The field with its box, lit while it has the keys.
    pub(crate) fn draw_box(&self, canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect, placeholder: &str, focused: bool) {
        let entry = Entry { placeholder, secret: self.masked, ..Default::default() };
        self.draw_entry(canvas, ui, r, entry, focused);
    }

    /// The field with a magnifier before what is sought.
    pub(crate) fn draw_search(&self, canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect, placeholder: &str) {
        let entry = Entry { placeholder, icon: Some(Icon::Search), ..Default::default() };
        self.draw_entry(canvas, ui, r, entry, true);
    }

    fn draw_entry(&self, canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect, entry: Entry<'_>, focused: bool) {
        let stops = input_face(canvas, ui, place_id(r, 27), r, self.typed(focused), entry);
        *self.places.borrow_mut() = (r, stops);
    }

    fn typed(&self, focused: bool) -> Typed<'_> {
        let compose = if focused { self.composing.as_str() } else { "" };
        Typed { edit: &self.edit, compose, focused }
    }

    /// Text of several lines filling `r`, the box of which the caller draws.
    pub(crate) fn draw_lines(&self, canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect, placeholder: &str, focused: bool) {
        let entry = Entry { placeholder, multiline: true, ..Default::default() };
        // The first line sits in the middle of a box one line high.
        let inset = ((r.h.min(36.0) - (UI_SIZE * 1.4).round()) * 0.5).floor().max(0.0);
        let text = Rect::new(r.x + 8.0, r.y + inset, (r.w - 16.0).max(0.0), (r.h - inset - 4.0).max(0.0));
        let stops = text_face(canvas, ui, id("git message text"), text, self.typed(focused), entry);
        *self.places.borrow_mut() = (r, stops);
    }

    /// The text alone, for a field set into a surface.
    pub(crate) fn draw_bare(&self, canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect, placeholder: &str, focused: bool) {
        let entry = Entry { placeholder, secret: self.masked, ..Default::default() };
        let text = Rect::new(r.x + 8.0, r.y, (r.w - 16.0).max(0.0), r.h);
        let stops = text_face(canvas, ui, place_id(r, 28), text, self.typed(focused), entry);
        *self.places.borrow_mut() = (r, stops);
    }
}
