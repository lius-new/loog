//! Cards over a text: their surface, the rows of the lists on them and the bar
//! of keys and buttons under them.

use loog_render::{Canvas, Color, Font, Rect};

use crate::core::{part, Ui};
use crate::icons::{self, Icon};
use crate::kit::{framed, hot_row, line_top, place_id};
use crate::surfaces::Inks;

/// The corner radius of a card.
pub const RADIUS: f32 = 8.0;
/// The height of a row of a list.
pub const ROW: f32 = 24.0;
/// The height of the bar under a card, with its rule.
pub const FOOT: f32 = 28.0;
/// The size of the words that say less than the rest.
pub const SMALL: f32 = 10.0;
const PAD: f32 = 4.0;
const TITLE: f32 = 24.0;
const FIELD: f32 = 26.0;
const HEAD: f32 = 34.0;
const FILTER: f32 = 34.0;

/// The ground of a card.
pub fn card(c: &mut Canvas<'_>, ui: &Ui, r: Rect) {
    c.outline(r, RADIUS, 1.0, ui.theme.card, ui.theme.border);
}

/// A line across a card at `y`.
pub fn rule(c: &mut Canvas<'_>, ui: &Ui, card: Rect, y: f32) {
    c.fill(Rect::new(card.x + 1.0, y, card.w - 2.0, 1.0), ui.theme.border);
}

/// A short word on a ground tinted by its kind.
pub fn chip(c: &mut Canvas<'_>, r: Rect, radius: f32, tint: Color, word: &str) {
    c.round(r, radius, tint.with_alpha(41));
    c.font(Font::MONO, |c| {
        let wide = c.text_width(SMALL, word);
        c.text(r.x + (r.w - wide) * 0.5, line_top(r, SMALL), SMALL, tint, word);
    });
}

/// The width of a chip that names a kind of message.
pub fn chip_width(c: &mut Canvas<'_>, word: &str) -> f32 {
    c.font(Font::MONO, |c| c.text_width(SMALL, word)) + 14.0
}

/// The fill and the marker of the chosen row.
pub fn row_ground(c: &mut Canvas<'_>, ui: &Ui, r: Rect, chosen: bool) {
    if !chosen {
        return;
    }
    c.round(r, 5.0, ui.theme.selected);
    c.round(Rect::new(r.x + 1.0, r.y + 6.0, 2.0, r.h - 12.0), 1.0, ui.theme.primary);
}

/// One entry of a list.
#[derive(Clone, Copy, Default)]
pub struct Item<'a> {
    /// The word of the chip, in the column kept for chips when `column`.
    pub badge: &'a str,
    pub tint: Color,
    pub column: bool,
    pub title: &'a str,
    /// Characters of the title to light.
    pub matched: &'a [usize],
    /// An outlined word after the title.
    pub tag: &'a str,
    /// Faint words at the right end.
    pub detail: &'a str,
    pub dim: bool,
    pub chosen: bool,
}

/// Where the title starts in its row.
pub fn inset(column: bool) -> f32 {
    if column { 28.0 } else { 8.0 }
}

/// The width an entry wants, without the card's own padding.
pub fn item_width(c: &mut Canvas<'_>, one: &Item<'_>) -> f32 {
    c.font(Font::SANS, |c| {
        let tag = if one.tag.is_empty() { 0.0 } else { c.text_width(12.0, one.tag) + 18.0 };
        inset(one.column) + c.text_width(12.0, one.title) + tag + 20.0 + c.text_width(12.0, one.detail)
    })
}

pub fn item_row(c: &mut Canvas<'_>, ui: &Ui, inks: &Inks, r: Rect, one: &Item<'_>) {
    let t = ui.theme;
    row_ground(c, ui, r, one.chosen);
    let ink = if one.dim {
        inks.faint
    } else if one.chosen {
        inks.strong
    } else {
        inks.soft
    };
    if one.column && !one.badge.is_empty() {
        chip(c, Rect::new(r.x + 6.0, r.y + (r.h - 16.0) * 0.5, 20.0, 16.0), 4.0, one.tint, one.badge);
    }
    let left = r.x + inset(one.column);
    let right = r.x + r.w - 8.0;
    let y = line_top(r, t.text);
    let mut x = c.font(Font::SANS, |c| c.text_width(t.text, one.title));
    // The title in runs, the matched characters bold and lit.
    c.clip(Rect::new(left, r.y, (right - left).max(0.0), r.h), |c| {
        let mut at = left;
        let mut run = String::new();
        let mut lit = false;
        let mut runs = Vec::new();
        for (place, ch) in one.title.chars().enumerate() {
            let matched = one.matched.contains(&place);
            if !run.is_empty() && matched != lit {
                runs.push((std::mem::take(&mut run), lit));
            }
            lit = matched;
            run.push(ch);
        }
        runs.push((run, lit));
        for (piece, lit) in runs {
            let (font, ink) = if lit { (Font::SANS_BOLD, t.primary) } else { (Font::SANS, ink) };
            c.font(font, |c| {
                c.text(at, y, t.text, ink, &piece);
                at += c.text_width(t.text, &piece);
            });
        }
        x = at - left;
    });
    let mut end = left + x;
    c.font(Font::SANS, |c| {
        if !one.tag.is_empty() {
            let wide = c.text_width(SMALL, one.tag) + 10.0;
            let at = Rect::new(end + 8.0, r.y + (r.h - 16.0) * 0.5, wide, 16.0);
            if at.x + at.w < right {
                framed(c, &t, at, 4.0, t.card);
                c.text(at.x + 5.0, line_top(at, SMALL), SMALL, inks.dim, one.tag);
                end = at.x + at.w - 4.0;
            }
        }
        if !one.detail.is_empty() {
            let from = end + 12.0;
            if from < right {
                let wide = c.text_width(SMALL, one.detail).min(right - from);
                let ink = if one.chosen { t.muted_foreground } else { inks.faint };
                c.text_fit(right - wide, line_top(r, SMALL), wide + 1.0, SMALL, ink, one.detail);
            }
        }
    });
}

/// The row heading a file's places; returns where its arrow goes.
pub fn group_row(c: &mut Canvas<'_>, ui: &Ui, inks: &Inks, r: Rect, name: &str, folders: &str, count: &str, chosen: bool) -> (f32, f32) {
    let t = ui.theme;
    row_ground(c, ui, r, chosen);
    let ink = if chosen { inks.strong } else { inks.soft };
    let left = r.x + 30.0;
    let mut x = c.font(Font::SANS_BOLD, |c| {
        c.text(left, line_top(r, t.text), t.text, ink, name);
        left + c.text_width(t.text, name) + 8.0
    });
    c.font(Font::SANS, |c| {
        if !folders.is_empty() {
            let wide = c.text_width(11.0, folders).min((r.x + r.w - x - 60.0).max(0.0));
            c.text_fit(x, line_top(r, 11.0), wide + 1.0, 11.0, inks.dim, folders);
            x += wide + 8.0;
        }
        if !count.is_empty() {
            let wide = c.text_width(SMALL, count);
            let pill = Rect::new(x, r.y + (r.h - 16.0) * 0.5, wide + 14.0, 16.0);
            c.round(pill, 8.0, inks.dim.with_alpha(51));
            c.text(pill.x + 7.0, line_top(pill, SMALL), SMALL, inks.dim, count);
        }
    });
    (r.x + 17.0, r.y + r.h * 0.5)
}

/// A line of code a symbol is used on: its number, then the line with the
/// symbol marked.
pub fn code_row(c: &mut Canvas<'_>, ui: &Ui, inks: &Inks, r: Rect, number: &str, text: &str, symbol: &str, chosen: bool, dim: bool) {
    let t = ui.theme;
    row_ground(c, ui, r, chosen);
    let base = if dim {
        inks.faint
    } else if chosen {
        inks.strong
    } else {
        inks.soft
    };
    c.font(Font::MONO, |c| {
        let y = line_top(r, t.text);
        let wide = c.text_width(t.text, number);
        c.text(r.x + 46.0 - wide, y, t.text, inks.dim, number);
        let text = text.replace('\t', " ");
        let text = text.trim_start();
        let limit = r.x + r.w - 12.0;
        let mut x = r.x + 58.0;
        let mut pieces = Vec::new();
        let mut from = 0;
        if !symbol.is_empty() {
            for (at, found) in text.match_indices(symbol) {
                pieces.push((&text[from..at], false));
                pieces.push((found, true));
                from = at + found.len();
            }
        }
        pieces.push((&text[from..], false));
        for (piece, lit) in pieces {
            if piece.is_empty() || x >= limit {
                continue;
            }
            let pad = if lit { 3.0 } else { 0.0 };
            let wide = c.text_width(t.text, piece).min((limit - x - pad * 2.0).max(0.0));
            if lit {
                c.round(Rect::new(x, r.y + 4.0, wide + pad * 2.0, r.h - 8.0), 3.0, t.primary.with_alpha(51));
            }
            c.text_fit(x + pad, y, wide + 1.0, t.text, if lit { t.primary } else { base }, piece);
            x += wide + pad * 2.0;
        }
    });
}

/// A part of the bar under a card.
#[derive(Clone, Copy)]
pub enum Part<'a> {
    /// A key on a cap.
    Cap(&'a str),
    Up,
    Down,
    /// What the keys before it do.
    Word(&'a str),
    /// A button, with the key that does the same.
    Button { label: &'a str, key: &'a str },
}

fn cap_width(c: &mut Canvas<'_>, key: &str) -> f32 {
    (c.text_width(SMALL, key) + 10.0).max(16.0)
}

/// The width the parts and the note need.
pub fn bar_width(c: &mut Canvas<'_>, parts: &[Part<'_>], note: &str) -> f32 {
    c.font(Font::SANS, |c| {
        let parts: f32 = parts
            .iter()
            .map(|one| match *one {
                Part::Cap(key) => cap_width(c, key) + 5.0,
                Part::Up | Part::Down => 23.0,
                Part::Word(word) => c.text_width(SMALL, word) + 14.0,
                Part::Button { label, key } => {
                    let key = if key.is_empty() { 0.0 } else { cap_width(c, key) + 5.0 };
                    c.text_width(SMALL, label) + key + 20.0
                }
            })
            .sum();
        let note = if note.is_empty() { 0.0 } else { c.text_width(SMALL, note) + 16.0 };
        parts + note + 20.0
    })
}

/// The bar along the foot of `card`; returns where each button is, in order.
pub fn bar(c: &mut Canvas<'_>, ui: &mut Ui, inks: &Inks, card: Rect, parts: &[Part<'_>], note: &str) -> Vec<Rect> {
    let t = ui.theme;
    let line = Rect::new(card.x + 1.0, card.y + card.h - 1.0 - FOOT, card.w - 2.0, FOOT);
    rule(c, ui, card, line.y);
    let mut buttons = Vec::new();
    c.font(Font::SANS, |c| {
        let mut x = line.x + 10.0;
        let y = line_top(line, SMALL);
        let key_cap = |c: &mut Canvas<'_>, at: Rect, ink: Color, key: &str| {
            framed(c, &t, at, 4.0, t.background);
            let wide = c.text_width(SMALL, key);
            c.text(at.x + (at.w - wide) * 0.5, line_top(at, SMALL), SMALL, ink, key);
        };
        for one in parts {
            match *one {
                Part::Cap(key) => {
                    let at = Rect::new(x, line.y + 6.0, cap_width(c, key), 16.0);
                    key_cap(c, at, t.muted_foreground, key);
                    x += at.w + 5.0;
                }
                Part::Up | Part::Down => {
                    let at = Rect::new(x, line.y + 6.0, 18.0, 16.0);
                    framed(c, &t, at, 4.0, t.background);
                    let which = if matches!(one, Part::Up) { Icon::ArrowUp } else { Icon::ArrowDown };
                    icons::draw(c, which, at.x + 9.0, at.y + 8.0, 10.0, t.muted_foreground);
                    x += 23.0;
                }
                Part::Word(word) => {
                    c.text(x, y, SMALL, inks.faint, word);
                    x += c.text_width(SMALL, word) + 14.0;
                }
                Part::Button { label, key } => {
                    let keyed = if key.is_empty() { 0.0 } else { cap_width(c, key) + 5.0 };
                    let at = Rect::new(x, line.y + 3.0, c.text_width(SMALL, label) + keyed + 16.0, FOOT - 5.0);
                    if at.x + at.w <= line.x + line.w - 6.0 {
                        let look = hot_row(ui, part(place_id(card, 29), buttons.len()), label, at);
                        if look.glow > 0.0 {
                            c.round(at, 5.0, t.muted.fade(look.glow));
                        }
                        c.text(at.x + 8.0, line_top(at, SMALL), SMALL, t.muted_foreground, label);
                        if !key.is_empty() {
                            let wide = cap_width(c, key);
                            let cap = Rect::new(at.x + at.w - 6.0 - wide, at.y + (at.h - 16.0) * 0.5, wide, 16.0);
                            key_cap(c, cap, inks.faint, key);
                        }
                        buttons.push(at);
                    }
                    x += at.w + 4.0;
                }
            }
        }
        if !note.is_empty() {
            let wide = c.text_width(SMALL, note);
            let at = line.x + line.w - 10.0 - wide;
            if at >= x {
                c.text(at, y, SMALL, inks.faint, note);
            }
        }
    });
    buttons
}

/// A list on a card where the caller puts it: its head, room for a field and
/// for its rows, and the bar under it. The caller draws the rows and the field.
#[derive(Clone, Copy, Default)]
pub struct List<'a> {
    /// Faint words above the list, or the name beside `chip`.
    pub title: &'a str,
    /// A kind's word before the title, which then heads the card, with
    /// `heading` at the far end; the field below is a filter.
    pub chip: &'a str,
    pub heading: &'a str,
    pub field: bool,
    pub closable: bool,
    pub rows: usize,
    /// Said when there are no rows.
    pub empty: &'a str,
    pub parts: &'a [Part<'a>],
    pub note: &'a str,
}

#[derive(Default)]
pub struct ListPlace {
    pub field: Option<Rect>,
    pub rows: Vec<Rect>,
    pub close: Option<Rect>,
}

impl List<'_> {
    fn head(&self) -> f32 {
        if !self.chip.is_empty() {
            HEAD + if self.field { FILTER } else { 0.0 }
        } else {
            let title = if self.title.is_empty() { 0.0 } else { TITLE };
            title + if self.field { FIELD } else { 0.0 }
        }
    }

    fn foot(&self) -> f32 {
        if self.parts.is_empty() && self.note.is_empty() { 0.0 } else { FOOT }
    }

    pub fn height(&self) -> f32 {
        let rows = if self.rows == 0 && self.empty.is_empty() { 0 } else { self.rows.max(1) };
        self.head() + rows as f32 * ROW + PAD * 2.0 + self.foot()
    }

    /// How many rows fit in a card `height` tall.
    pub fn room(&self, height: f32) -> usize {
        (((height - self.head() - PAD * 2.0 - self.foot()) / ROW).floor() as usize).max(1)
    }
}

pub fn list(c: &mut Canvas<'_>, ui: &mut Ui, inks: &Inks, area: Rect, o: List<'_>) -> ListPlace {
    let t = ui.theme;
    card(c, ui, area);
    let mut place = ListPlace::default();
    let mut down = area.y;
    if !o.chip.is_empty() {
        let at = Rect::new(area.x + 12.0, area.y + 7.0, 28.0, 20.0);
        framed(c, &t, at, 5.0, t.card);
        chip(c, at, 5.0, t.primary, o.chip);
        let line = Rect::new(area.x, area.y + 1.0, area.w, HEAD - 1.0);
        let left = at.x + at.w + 10.0;
        c.font(Font::SANS_BOLD, |c| {
            c.text_fit(left, line_top(line, 13.0), (area.x + area.w - 120.0 - left).max(0.0), 13.0, inks.strong, o.title);
        });
        c.font(Font::SANS, |c| {
            let wide = c.text_width(SMALL, o.heading);
            c.text(area.x + area.w - 12.0 - wide, line_top(line, SMALL), SMALL, inks.faint, o.heading);
        });
        rule(c, ui, area, area.y + HEAD - 1.0);
        down += HEAD;
        if o.field {
            icons::draw(c, Icon::Search, area.x + 19.0, down + FILTER * 0.5, 14.0, inks.dim);
            place.field = Some(Rect::new(area.x + 26.0, down, area.w - 30.0, FILTER - 1.0));
            rule(c, ui, area, down + FILTER - 1.0);
            down += FILTER;
        }
    } else {
        down += PAD;
        if o.closable {
            let at = Rect::new(area.x + area.w - 26.0, area.y + 4.0, 22.0, 22.0);
            let look = hot_row(ui, place_id(at, 30), "", at);
            if look.glow > 0.0 {
                c.round(at, 5.0, t.muted.fade(look.glow));
            }
            icons::draw(c, Icon::Close, at.x + 11.0, at.y + 11.0, 12.0, inks.soft);
            place.close = Some(at);
        }
        if !o.title.is_empty() {
            let line = Rect::new(area.x, down, area.w, TITLE);
            c.font(Font::SANS, |c| {
                c.text_fit(area.x + 8.0, line_top(line, SMALL), area.w - 40.0, SMALL, inks.faint, o.title);
            });
            down += TITLE;
        }
        if o.field {
            let at = Rect::new(area.x + PAD, down, area.w - PAD * 2.0, FIELD - 4.0);
            c.round(at, 3.0, t.background);
            place.field = Some(Rect::new(at.x - 2.0, at.y, at.w + 4.0, at.h));
            down += FIELD;
        }
        down -= PAD;
    }
    down += PAD;
    let bottom = area.y + area.h - o.foot() - PAD;
    for _ in 0..o.rows {
        if down + ROW > bottom + 0.5 {
            break;
        }
        place.rows.push(Rect::new(area.x + PAD, down, area.w - PAD * 2.0, ROW));
        down += ROW;
    }
    if o.rows == 0 && !o.empty.is_empty() {
        let line = Rect::new(area.x, down, area.w, ROW);
        c.font(Font::SANS, |c| c.text_fit(area.x + 8.0, line_top(line, t.text), area.w - 16.0, t.text, t.muted_foreground, o.empty));
    }
    if o.foot() > 0.0 {
        bar(c, ui, inks, area, o.parts, o.note);
    }
    place
}
