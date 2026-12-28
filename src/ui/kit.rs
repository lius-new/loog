//! What every part of the window is made of: places that can be clicked, a
//! one-line text field and a scrollbar.

use super::shell::controls::theme;
use super::theme::*;
use loog_render::{Canvas, Key, Modifiers, Rect, TextEdit};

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

    pub(crate) fn push(&mut self, rect: Rect, target: T) {
        self.0.push((rect, target));
    }

    pub(crate) fn at(&self, x: f32, y: f32) -> Option<T> {
        self.0.iter().rev().find(|(r, _)| contains(*r, x, y)).map(|(_, t)| t.clone())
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
#[derive(Default)]
pub(crate) struct Field {
    pub(crate) edit: TextEdit,
    pub(crate) composing: String,
    /// What is typed is drawn as dots.
    pub(crate) masked: bool,
}

impl Field {
    pub(crate) fn text(&self) -> &str {
        self.edit.text()
    }

    pub(crate) fn set(&mut self, text: &str) {
        self.edit = TextEdit::default();
        self.edit.insert(text);
    }

    /// Returns whether the field took the key.
    pub(crate) fn key(&mut self, key: Key, mods: Modifiers) -> bool {
        self.edit.key(key, mods)
    }

    pub(crate) fn draw(&self, canvas: &mut Canvas<'_>, r: Rect, placeholder: &str) {
        loog_ui::forms::input_box(canvas, &theme(), r);
        self.draw_bare(canvas, r, placeholder);
    }

    /// The text alone, for a field set into a surface.
    /// Text of several lines from the top of `r`, scrolled to keep the caret
    /// in sight; with `keys` the caret shows.
    pub(crate) fn draw_lines(&self, canvas: &mut Canvas<'_>, r: Rect, placeholder: &str, keys: bool) {
        const LINE: f32 = 16.0;
        let size = UI_SIZE;
        let inner = Rect::new(r.x + 8.0, r.y + 4.0, (r.w - 16.0).max(0.0), (r.h - 8.0).max(0.0));
        // One line sits in the middle of the box.
        let text = self.edit.text();
        let lines = text.split('\n').count();
        let top = if lines == 1 { r.y + (r.h.min(36.0) - LINE) * 0.5 } else { inner.y };
        let caret = self.edit.caret().min(text.len());
        let row = text[..caret].matches('\n').count();
        let fitting = (inner.h / LINE).floor().max(1.0) as usize;
        let first = (row + 1).saturating_sub(fitting);
        let selection = self.edit.selection();
        canvas.clip(inner, |canvas| {
            if text.is_empty() && self.composing.is_empty() {
                canvas.text(inner.x, text_top(Rect::new(inner.x, top, inner.w, LINE), size), size, c().text_faint, placeholder);
            }
            let mut start = 0;
            for (at, line) in text.split('\n').enumerate() {
                let end = start + line.len();
                if at >= first {
                    let slot = Rect::new(inner.x, top + (at - first) as f32 * LINE, inner.w, LINE);
                    let y = text_top(slot, size);
                    let here = keys && at == row;
                    let split = if here { caret - start } else { line.len() };
                    let before = canvas.text_width(size, &line[..split]);
                    let typed = if here { canvas.text_width(size, &self.composing) } else { 0.0 };
                    let shift = if here { (before + typed - inner.w + 2.0).max(0.0) } else { 0.0 };
                    let x = inner.x - shift;
                    let (from, to) = (selection.start.clamp(start, end), selection.end.clamp(start, end));
                    if keys && from < to {
                        let left = canvas.text_width(size, &line[..from - start]);
                        let right = canvas.text_width(size, &line[..to - start]);
                        canvas.fill(Rect::new(x + left, slot.y, right - left, LINE), c().selection);
                    }
                    canvas.text(x, y, size, c().text, &line[..split]);
                    if here {
                        canvas.text(x + before, y, size, c().text, &self.composing);
                        canvas.text(x + before + typed, y, size, c().text, &line[split..]);
                        let shape = Rect::new(x + before + typed, slot.y + 1.0, 1.5, LINE - 2.0);
                        canvas.fill(shape, c().text_bright);
                        canvas.text_input(shape);
                    }
                }
                start = end + 1;
            }
        });
    }

    pub(crate) fn draw_bare(&self, canvas: &mut Canvas<'_>, r: Rect, placeholder: &str) {
        let size = UI_SIZE;
        let inner = Rect::new(r.x + 8.0, r.y, r.w - 16.0, r.h);
        let y = text_top(r, size);
        let typed_text = self.edit.text();
        let at = self.edit.caret().min(typed_text.len());
        let selection = self.edit.selection();
        // A masked field shows a dot for each character and keeps its places.
        let dots = self.masked.then(|| "•".repeat(typed_text.chars().count()));
        let place = |byte: usize| match &dots {
            Some(_) => typed_text[..byte].chars().count() * "•".len(),
            None => byte,
        };
        let text = dots.as_deref().unwrap_or(typed_text);
        let caret = place(at);
        let selection = place(selection.start)..place(selection.end);
        let before = canvas.text_width(size, &text[..caret]);
        let typed = canvas.text_width(size, &self.composing);
        // Keeps the caret in view when the text is wider than the field.
        let shift = (before + typed - inner.w + 2.0).max(0.0);
        let x = inner.x - shift;
        canvas.clip(inner, |canvas| {
            if text.is_empty() && self.composing.is_empty() {
                canvas.text(inner.x, y, size, c().text_faint, placeholder);
            }
            if !selection.is_empty() {
                let from = canvas.text_width(size, &text[..selection.start]);
                let to = canvas.text_width(size, &text[..selection.end]);
                canvas.fill(Rect::new(x + from, r.y + 4.0, to - from, r.h - 8.0), c().selection);
            }
            if self.composing.is_empty() {
                canvas.text(x, y, size, c().text, text);
            } else {
                canvas.text(x, y, size, c().text, &text[..caret]);
                canvas.text(x + before, y, size, c().text, &self.composing);
                canvas.fill(Rect::new(x + before, r.y + r.h - 6.0, typed, 1.0), c().text);
                canvas.text(x + before + typed, y, size, c().text, &text[caret..]);
            }
            let shape = Rect::new(x + before + typed, r.y + 5.0, 1.5, r.h - 10.0);
            canvas.fill(shape, c().text_bright);
            canvas.text_input(shape);
        });
    }
}

/// The thumb of a vertical scrollbar in `track`, when `content` does not fit.
pub(crate) fn thumb(track: Rect, content: f32, offset: f32) -> Option<Rect> {
    if content <= track.h || track.h <= 0.0 {
        return None;
    }
    let height = (track.h * track.h / content).max(28.0).min(track.h);
    let top = (track.h - height) * (offset / (content - track.h)).clamp(0.0, 1.0);
    Some(Rect::new(track.x + track.w - 8.0, track.y + top, 6.0, height))
}

/// The offset that puts a thumb held `held` below its top under the pointer.
pub(crate) fn thumb_offset(track: Rect, content: f32, y: f32, held: f32) -> f32 {
    let height = (track.h * track.h / content).max(28.0).min(track.h);
    let travel = (track.h - height).max(1.0);
    ((y - held - track.y) / travel * (content - track.h)).clamp(0.0, (content - track.h).max(0.0))
}
