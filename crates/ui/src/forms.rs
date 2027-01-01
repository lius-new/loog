//! Forms and input: C01 to C19.

use crate::surfaces::tooltip;
use crate::theme::Theme;
use crate::kit::{row_fill, Mark};
use crate::core::{id as name_id, part, Behaviour, Filter, Id, Look, Node, Ui};
use crate::icons::Icon;
use crate::kit::*;
use crate::motion::{channel, MOVE, PANEL};
use crate::overlay::Side;
use loog_render::{Canvas, Color, Key, Rect, Role, Shadow, TextEdit};

// ---- C01 Button -------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Variant {
    #[default]
    Default,
    Outline,
    Secondary,
    Ghost,
    Destructive,
    Link,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Size {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
}

impl Size {
    pub fn height(self) -> f32 {
        match self {
            Size::Xs => 24.0,
            Size::Sm => 30.0,
            Size::Md => 36.0,
            Size::Lg => 42.0,
        }
    }

    fn text(self) -> f32 {
        if self == Size::Xs { SMALL } else { TEXT }
    }
}

#[derive(Clone, Copy, Default)]
pub struct ButtonStyle {
    pub variant: Variant,
    pub size: Size,
    pub icon: Option<Icon>,
    pub disabled: bool,
    pub loading: bool,
    /// Icon and words from the left edge instead of the middle.
    pub leading: bool,
    /// The icon after the words instead of before them.
    pub trailing: bool,
    /// The size of the words and of the icon, when not those of `size`.
    pub text: Option<f32>,
    pub mark: Option<f32>,
    /// Between the icon and the words.
    pub gap: Option<f32>,
    /// The icon's colour, when not that of the words.
    pub icon_ink: Option<Color>,
    /// The face's colour at rest, when not the variant's.
    pub fill: Option<Color>,
    /// The colour the face takes under the pointer, when not the theme's.
    pub hover: Option<Color>,
    /// The words' colour, when not the variant's.
    pub ink: Option<Color>,
    /// The corners, when not the theme's: none for a face against an edge.
    pub radius: Option<f32>,
    pub joined: Joined,
}

/// Where a button stands in a pair made into one shape, as a button and the
/// arrow of its options. Each is placed against the other and keeps only the
/// corners of the whole; the last draws the line between them.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Joined {
    #[default]
    Alone,
    First,
    Last,
}

pub fn button_width(c: &mut Canvas<'_>, label: &str, style: ButtonStyle) -> f32 {
    let h = style.size.height();
    let extra = if style.loading || style.icon.is_some() { style.mark.map_or(20.0, |mark| mark + 6.0) } else { 0.0 };
    if label.is_empty() {
        h
    } else {
        (c.text_width(style.text.unwrap_or(style.size.text()), label) + extra + h * 0.8).ceil()
    }
}

/// The colours of a variant: fill, text and border.
pub fn colours(ui: &Ui, variant: Variant, look: Look) -> (Color, Color, Color) {
    let t = &ui.theme;
    let none = Color::TRANSPARENT;
    let tint = |c: Color| c.mix(t.background, 0.1 * look.glow + 0.12 * look.down);
    let soft = if look.glow > 0.0 { t.muted.fade(look.glow) } else { none };
    match variant {
        Variant::Default => (tint(t.primary), t.primary_foreground, none),
        Variant::Destructive => (tint(t.destructive), t.destructive_foreground, none),
        Variant::Secondary => (tint(t.muted), t.foreground, none),
        Variant::Outline => (t.background.mix(t.muted, look.glow), t.foreground, t.border),
        Variant::Ghost => (soft, t.foreground, none),
        Variant::Link => (none, t.foreground, none),
    }
}

/// Draws the face of a button that is already a node.
pub fn face(c: &mut Canvas<'_>, ui: &mut Ui, r: Rect, label: &str, style: ButtonStyle, look: Look) {
    face_with(c, ui, r, label, style, look, None);
}

/// A mark of the caller's own, drawn about a point in a colour.
pub type Drawn<'a> = &'a dyn Fn(&mut Canvas<'_>, f32, f32, Color);

/// [`face`] with `drawn` where the icon goes, for icons the library has no
/// name for. `style.mark` is the room it takes.
pub fn face_with(c: &mut Canvas<'_>, ui: &mut Ui, r: Rect, label: &str, style: ButtonStyle, look: Look, drawn: Option<Drawn<'_>>) {
    let (mut fill, ink, border) = colours(ui, style.variant, look);
    let ink = style.ink.unwrap_or(ink);
    let radius = style.radius.unwrap_or(ui.theme.radius);
    match (style.fill, style.hover) {
        (Some(rest), hover) => fill = rest.mix(hover.unwrap_or(ui.theme.muted), look.glow),
        (None, Some(hover)) => fill = hover.fade(look.glow),
        (None, None) => {}
    }
    let fade = if style.disabled { 0.5 } else { 1.0 };
    c.opacity(fade, |c| {
        // Pressing pushes the face in; the words stay put.
        let edge = if border == Color::TRANSPARENT { fill } else { border };
        if style.joined == Joined::Alone {
            c.outline(r.inset(look.down), radius, 1.0, fill, edge);
        } else {
            // Drawn on past the side it joins and cut off there, so that side
            // is square. It does not push in, which would part the two.
            let first = (style.joined == Joined::First) != ui.rtl;
            let past = radius + 1.0;
            let whole = Rect::new(if first { r.x } else { r.x - past }, r.y, r.w + past, r.h);
            c.clip(r, |c| c.outline(whole, radius, 1.0, fill, edge));
        }
        if style.joined == Joined::Last {
            let x = if ui.rtl { r.x + r.w - 1.0 } else { r.x };
            c.fill(Rect::new(x, r.y, 1.0, r.h), ink.fade(0.25));
        }
        let size = style.text.unwrap_or(if style.size == Size::Md { ui.theme.text } else { style.size.text() });
        let marked = style.loading || style.icon.is_some() || drawn.is_some();
        let spot = if marked { style.mark.unwrap_or(14.0) } else { 0.0 };
        let gap = if spot > 0.0 && !label.is_empty() { style.gap.unwrap_or(6.0) } else { 0.0 };
        let text = c.text_width(size, label).min(r.w);
        let start = if style.leading { r.x + 12.0 } else { r.x + (r.w - spot - gap - text) * 0.5 };
        let after = ui.rtl != style.trailing;
        let (ix, tx) = if after { (start + text + gap, start) } else { (start, start + spot + gap) };
        let mark = Rect::new(ix, r.y, spot, r.h);
        if style.loading {
            let (x, y) = mark.center();
            let turn = if ui.reduced_motion { 0.0 } else { (ui.time * 360.0 % 360.0) as f32 };
            c.stroke_path(&loog_render::Path::new().arc(x, y, 6.0, turn, turn + 270.0), 2.0, ink);
            if !ui.reduced_motion {
                c.animate();
            }
        } else if let Some(drawn) = drawn {
            let (x, y) = mark.center();
            drawn(c, x, y, style.icon_ink.unwrap_or(ink));
        } else if let Some(which) = style.icon {
            icon(c, mark, which, style.mark.unwrap_or(16.0), style.icon_ink.unwrap_or(ink));
        }
        let y = r.y + (r.h - size * 1.45) * 0.5;
        c.text(tx, y, size, ink, label);
        let line = if look.ring { 1.0 } else { look.glow };
        if style.variant == Variant::Link && line > 0.0 {
            c.fill(Rect::new(tx + text * (1.0 - line) * 0.5, y + size * 1.25, text * line, 1.0), ink);
        }
    });
    ring(c, ui, r, radius, look.ring);
}

/// A mark alone that brightens under the pointer and never fills behind it,
/// for a control that lies on a row or in a field, its name shown as the
/// pointer rests. `on` draws it in the accent.
#[allow(clippy::too_many_arguments)]
pub fn mark_button(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &'static str,
    on: bool,
    mark: impl FnOnce(&mut Canvas<'_>, f32, f32, Color),
) {
    let look = hot(ui, id, name, r);
    let t = ui.theme;
    let ink = if on { t.primary } else { t.muted_foreground.mix(t.foreground, look.glow) };
    let (x, y) = r.center();
    mark(c, x, y, ink);
    ring(c, ui, r, t.radius, look.ring);
    tooltip(c, ui, id, r, Side::Bottom, name, "");
}

/// A ghost button that is only a mark, tinted while `on`, its name shown as the
/// pointer rests. `mark` draws about the point and in the colour given. For who
/// takes its presses, as with [`face`].
#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &'static str,
    on: bool,
    mark: impl FnOnce(&mut Canvas<'_>, f32, f32, Color),
) {
    let look = hot(ui, id, name, r);
    let t = ui.theme;
    let style = ButtonStyle {
        variant: Variant::Ghost,
        size: Size::Xs,
        fill: on.then(|| t.primary.with_alpha(40)),
        ..Default::default()
    };
    face(c, ui, r, "", style, look);
    let (x, y) = r.center();
    mark(c, x, y, if on { t.primary } else { t.foreground });
    tooltip(c, ui, id, r, Side::Bottom, name, "");
}

/// Returns `true` when pressed.
pub fn button(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, label: &str, style: ButtonStyle) -> bool {
    let fired = ui.fired(id);
    let role = if style.variant == Variant::Link { Role::Link } else { Role::Button };
    let name = if label.is_empty() { style.icon.map_or(String::new(), |i| format!("{i:?}")) } else { label.to_string() };
    let mut node = Node::new(id, role, &name, r, Behaviour::Press);
    node.disabled = style.disabled || style.loading;
    let look = ui.add(node);
    face(c, ui, r, label, style, look);
    fired
}

// ---- C02 Button Group --------------------------------------------------------

/// Where item `i` of `n` in a joined bar is filled, inside the bar's frame and
/// short of the dividers, and which of its corners round: only those that are
/// corners of the whole bar.
fn segment(ui: &Ui, r: Rect, i: usize, n: usize, vertical: bool) -> (Rect, [f32; 4]) {
    let (first, last) = (i == 0, i + 1 == n);
    let end = f32::from(u8::from(last));
    let round = (ui.theme.radius - 1.0).max(0.0);
    let pick = |on: bool| if on { round } else { 0.0 };
    if vertical {
        let fill = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 1.0 - end);
        (fill, [pick(first), pick(first), pick(last), pick(last)])
    } else {
        let (left, right) = if ui.rtl { (last, first) } else { (first, last) };
        let x = if ui.rtl { r.x + end } else { r.x + 1.0 };
        (Rect::new(x, r.y + 1.0, r.w - 1.0 - end, r.h - 2.0), [pick(left), pick(right), pick(right), pick(left)])
    }
}

/// Buttons joined into one bar or column. Returns the one pressed.
pub fn button_group(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, labels: &[&str], vertical: bool) -> Option<usize> {
    let widths: Vec<f32> = labels.iter().map(|l| button_width(c, l, ButtonStyle::default()).max(36.0)).collect();
    let across = widths.iter().copied().fold(0.0, f32::max);
    let total = if vertical {
        Rect::new(at.x, at.y, across, 36.0 * labels.len() as f32)
    } else {
        Rect::new(at.x, at.y, widths.iter().sum(), 36.0)
    };
    let total = flip(ui, total, at);
    ui.add(Node::new(id, Role::Group, "button group", total, Behaviour::Still));
    c.outline(total, ui.theme.radius, 1.0, ui.theme.background, ui.theme.border);
    let mut pressed = None;
    let mut offset = 0.0;
    for (i, label) in labels.iter().enumerate() {
        let r = if vertical {
            Rect::new(total.x, total.y + 36.0 * i as f32, across, 36.0)
        } else {
            flip(ui, Rect::new(total.x + offset, total.y, widths[i], 36.0), total)
        };
        offset += widths[i];
        let item = part(id, i);
        if ui.fired(item) {
            pressed = Some(i);
        }
        let look = ui.add(Node::new(item, Role::Button, label, r, Behaviour::Press));
        // The fill takes the bar's shape, so pressing darkens it and does not
        // push it in as it would a button on its own.
        let (fill, corners) = segment(ui, r, i, labels.len(), vertical);
        if look.glow > 0.0 || look.down > 0.0 {
            let tone = ui.theme.muted.mix(ui.theme.border, look.down).fade(look.glow.max(look.down));
            c.corners(fill, corners, &loog_render::Paint::Solid(tone));
        }
        let style = ButtonStyle { variant: Variant::Ghost, ..Default::default() };
        face(c, ui, r, label, style, Look { glow: 0.0, down: 0.0, ..look });
        if i > 0 {
            let line = if vertical {
                Rect::new(r.x, r.y, r.w, 1.0)
            } else {
                Rect::new(if ui.rtl { r.x + r.w - 1.0 } else { r.x }, r.y, 1.0, r.h)
            };
            c.fill(line, ui.theme.border);
        }
    }
    pressed
}

// ---- C11 Label ---------------------------------------------------------------

/// Text that stands for `target`: pressing it focuses or toggles the control.
pub fn field_label(c: &mut Canvas<'_>, ui: &mut Ui, r: Rect, text: &str, target: Id) {
    let mut node = Node::new(part(target, 7777), Role::Text, text, r, Behaviour::Press);
    node.forward = Some(target);
    let look = ui.add(node);
    label(c, ui, r, TEXT, ui.theme.foreground, text);
    ring(c, ui, r, 4.0, look.ring);
}

// ---- C04 Checkbox, C16 Switch, C13 Radio Group ------------------------------

#[derive(Clone, Copy, Default)]
pub struct Tick<'a> {
    pub description: &'a str,
    pub disabled: bool,
    pub invalid: bool,
    /// Framed as a card.
    pub card: bool,
    pub small: bool,
}

/// The height a ticked row needs.
pub fn tick_height(o: Tick<'_>) -> f32 {
    let inner = if o.description.is_empty() { 24.0 } else { 42.0 };
    if o.card { inner + 20.0 } else { inner }
}

/// The frame, label and description of a ticked row; returns where the mark
/// goes, `w` wide.
fn row(c: &mut Canvas<'_>, ui: &Ui, r: Rect, w: f32, text: &str, o: Tick<'_>, on: f32) -> Rect {
    let t = ui.theme;
    let mut inner = r;
    if o.card {
        c.outline(r, t.radius, 1.0, t.background.mix(t.muted, on), t.border);
        inner = r.inset(10.0);
    }
    let (mark, rest) = lead(ui, inner, w, 10.0);
    let ink = if o.invalid { t.destructive } else { t.foreground };
    label(c, ui, Rect::new(rest.x, rest.y, rest.w, 24.0), ui.theme.text, ink, text);
    if !o.description.is_empty() {
        label(c, ui, Rect::new(rest.x, rest.y + 22.0, rest.w, 18.0), SMALL, t.muted_foreground, o.description);
    }
    Rect::new(mark.x, mark.y, w, 24.0)
}

pub fn checkbox(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, o: Tick<'_>) -> bool {
    let on = ui.flag(id);
    let mut node = Node::new(id, Role::Checkbox, text, r, Behaviour::Toggle);
    (node.checked, node.disabled) = (Some(on), o.disabled);
    let look = ui.add(node);
    checkbox_face(c, ui, id, r, text, on, o, look);
    on
}

/// A check box as it looks, for who presses it and keeps its value.
#[allow(clippy::too_many_arguments)]
pub fn checkbox_face(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, on: bool, o: Tick<'_>, look: Look) {
    let v = ui.ease(id, channel::VALUE, f32::from(u8::from(on)), MOVE);
    c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
        let spot = row(c, ui, r, 16.0, text, o, v);
        check_box(c, ui, Rect::new(spot.x, spot.y + 4.0, 16.0, 16.0), v, Icon::Check, look, o.invalid);
    });
}

/// The box alone, filling `b`, ticked `v` of the way; [`Icon::Minus`] for one
/// that is partly on.
pub fn check_box(c: &mut Canvas<'_>, ui: &Ui, b: Rect, v: f32, mark: Icon, look: Look, invalid: bool) {
    let t = ui.theme;
    let idle = t.border.mix(t.foreground, 0.25 + 0.25 * look.glow);
    let border = if invalid { t.destructive } else { idle.mix(t.primary, v) };
    c.outline(b.inset(look.down), 4.0, 1.0, t.background.mix(t.primary, v), border);
    if v > 0.0 {
        // The mark grows into the box.
        c.opacity(v, |c| icon(c, b, mark, (b.w - 3.0) * (0.4 + 0.6 * v), t.primary_foreground));
    }
    ring(c, ui, b, 4.0, look.ring);
}

pub fn switch(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, o: Tick<'_>) -> bool {
    let on = ui.flag(id);
    let mut node = Node::new(id, Role::Switch, text, r, Behaviour::Toggle);
    (node.checked, node.disabled) = (Some(on), o.disabled);
    let look = ui.add(node);
    let (w, h) = if o.small { (28.0, 16.0) } else { (36.0, 20.0) };
    let v = ui.ease(id, channel::VALUE, f32::from(u8::from(on)), MOVE);
    c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
        let spot = row(c, ui, r, w, text, o, v);
        let t = ui.theme;
        let track = Rect::new(spot.x, spot.y + (24.0 - h) * 0.5, w, h);
        let at = if ui.rtl { 1.0 - v } else { v };
        switch_track(c, &t, track, v, at, look.down, t.background);
        if o.invalid {
            c.outline(track, h * 0.5, 1.0, Color::TRANSPARENT, t.destructive);
        }
        ring(c, ui, track, h * 0.5, look.ring);
    });
    on
}

/// Returns the chosen index.
pub fn radio_group(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, items: &[(&str, &str)], o: Tick<'_>) -> usize {
    let chosen = ui.number(id) as usize;
    let mut y = at.y;
    for (i, &(text, description)) in items.iter().enumerate() {
        let o = Tick { description, ..o };
        let r = Rect::new(at.x, y, at.w, tick_height(o));
        y += r.h + 8.0;
        let on = chosen == i;
        let mut node = Node::new(part(id, i), Role::Radio, text, r, Behaviour::Pick(id, i));
        (node.checked, node.disabled, node.selected) = (Some(on), o.disabled, on);
        let look = ui.add(node);
        let v = ui.ease(part(id, i), channel::VALUE, f32::from(u8::from(on)), MOVE);
        c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
            let spot = row(c, ui, r, 16.0, text, o, v);
            radio_dot(c, ui, (spot.x + 8.0, spot.y + 12.0), v, look, o.invalid);
        });
    }
    chosen
}

// ---- C18 Toggle, C19 Toggle Group -------------------------------------------

#[allow(clippy::too_many_arguments)]
fn pill(
    c: &mut Canvas<'_>,
    ui: &Ui,
    r: Rect,
    text: &str,
    mark: Option<Icon>,
    on: f32,
    outline: bool,
    look: Look,
    // Set for an item of a joined bar, which draws the frame itself.
    joined: Option<(Rect, [f32; 4])>,
) {
    let t = ui.theme;
    c.opacity(if look.disabled { 0.5 } else { 1.0 }, |c| {
        let fill = t.background.mix(t.muted, on.max(look.glow));
        match joined {
            Some((inside, corners)) => c.corners(inside, corners, &loog_render::Paint::Solid(fill)),
            None => c.outline(r.inset(look.down), t.radius, 1.0, fill, if outline { t.border } else { fill }),
        }
        let ink = t.foreground.mix(t.muted_foreground, look.glow * (1.0 - on));
        match mark {
            Some(which) if text.is_empty() => icon(c, r, which, 16.0, ink),
            Some(which) => {
                let (spot, rest) = lead(ui, r.inset(8.0), 16.0, 4.0);
                icon(c, spot, which, 16.0, ink);
                centered(c, rest, ui.theme.text, ink, text);
            }
            None => centered(c, r, ui.theme.text, ink, text),
        }
    });
    ring(c, ui, r, t.radius, look.ring);
}

#[derive(Clone, Copy, Default)]
pub struct ToggleStyle {
    pub outline: bool,
    pub size: Size,
    pub icon: Option<Icon>,
    pub disabled: bool,
}

pub fn toggle(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, name: &str, text: &str, o: ToggleStyle) -> bool {
    let on = ui.flag(id);
    let mut node = Node::new(id, Role::Button, name, r, Behaviour::Toggle);
    (node.checked, node.disabled) = (Some(on), o.disabled);
    let look = ui.add(node);
    toggle_face(c, ui, id, r, text, on, o, look);
    on
}

/// A toggle as it looks, for who presses it and keeps its value.
#[allow(clippy::too_many_arguments)]
pub fn toggle_face(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, on: bool, o: ToggleStyle, look: Look) {
    let v = ui.ease(id, channel::VALUE, f32::from(u8::from(on)), MOVE);
    pill(c, ui, r, text, o.icon, v, o.outline, look, None);
}

#[derive(Clone, Copy, Default)]
pub struct Group {
    pub multiple: bool,
    pub outline: bool,
    pub joined: bool,
    pub vertical: bool,
    pub disabled: bool,
}

/// Returns the chosen ones as bits.
pub fn toggle_group(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    at: Rect,
    items: &[(&str, Option<Icon>)],
    o: Group,
) -> u32 {
    let value = ui.number(id) as u32;
    let mask = if o.multiple { value } else { 1 << value };
    let gap = if o.joined { 0.0 } else { 4.0 };
    if o.joined && o.outline {
        let whole = if o.vertical {
            Rect::new(at.x, at.y, at.w, 36.0 * items.len() as f32)
        } else {
            let shown = items.iter().map(|&(t, m)| if m.is_some() { "" } else { t });
            let w = shown.map(|t| (c.text_width(TEXT, t) + 24.0).max(36.0)).sum();
            flip(ui, Rect::new(at.x, at.y, w, 36.0), at)
        };
        let t = ui.theme;
        c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| c.outline(whole, t.radius, 1.0, t.background, t.border));
    }
    for (i, &(text, mark)) in items.iter().enumerate() {
        let shown = if mark.is_some() { "" } else { text };
        let w = if o.vertical { at.w } else { (c.text_width(TEXT, shown) + 24.0).max(36.0) };
        let before: f32 = items[..i]
            .iter()
            .map(|&(t, m)| (c.text_width(TEXT, if m.is_some() { "" } else { t }) + 24.0).max(36.0) + gap)
            .sum();
        let r = if o.vertical {
            Rect::new(at.x, at.y + (36.0 + gap) * i as f32, w, 36.0)
        } else {
            flip(ui, Rect::new(at.x + before, at.y, w, 36.0), at)
        };
        let on = mask & (1 << i) != 0;
        let behaviour = if o.multiple { Behaviour::Multi(id, i) } else { Behaviour::Pick(id, i) };
        let mut node = Node::new(part(id, i), Role::Button, text, r, behaviour);
        (node.checked, node.disabled, node.selected) = (Some(on), o.disabled, on);
        let look = ui.add(node);
        let v = ui.ease(part(id, i), channel::VALUE, f32::from(u8::from(on)), MOVE);
        let joined = o.joined.then(|| segment(ui, r, i, items.len(), o.vertical));
        pill(c, ui, r, shown, mark, v, o.outline, look, joined);
        if o.joined && o.outline && i > 0 {
            let line = if o.vertical {
                Rect::new(r.x, r.y, r.w, 1.0)
            } else {
                Rect::new(if ui.rtl { r.x + r.w - 1.0 } else { r.x }, r.y, 1.0, r.h)
            };
            c.fill(line, ui.theme.border);
        }
    }
    mask
}

// ---- C15 Slider -------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Range {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub vertical: bool,
    pub disabled: bool,
}

impl Default for Range {
    fn default() -> Range {
        Range { min: 0.0, max: 100.0, step: 1.0, vertical: false, disabled: false }
    }
}

/// One thumb for each of `ids`; with two, they cannot pass each other. `r` is
/// the whole slider.
pub fn slider(c: &mut Canvas<'_>, ui: &mut Ui, ids: &[Id], name: &str, r: Rect, o: Range) {
    let t = ui.theme;
    let mut values: Vec<f32> = ids.iter().map(|&i| ui.number_or(i, o.min).clamp(o.min, o.max)).collect();
    if values.len() == 2 && values[0] > values[1] {
        // The one being moved stops at the other.
        let moving = usize::from(ui.pressed() == Some(ids[1]) || ui.focused() == Some(ids[1]));
        values[moving] = values[1 - moving];
        ui.set_number(ids[moving], values[moving]);
    }
    let along = |v: f32| (v - o.min) / (o.max - o.min).max(f32::EPSILON);
    // Where each thumb is drawn: under the pointer while dragged, and gliding
    // there when the value jumps.
    let drawn: Vec<f32> = ids
        .iter()
        .zip(&values)
        .map(|(&i, &v)| ui.ease(i, channel::X, along(v), if ui.pressed() == Some(i) { 0.0 } else { MOVE }))
        .collect();
    let spot = |ui: &Ui, at: f32| {
        if o.vertical {
            (r.x + r.w * 0.5, r.y + r.h * (1.0 - at))
        } else {
            let a = if ui.rtl { 1.0 - at } else { at };
            (r.x + r.w * a, r.y + r.h * 0.5)
        }
    };
    let rail = if o.vertical {
        Rect::new(r.x + r.w * 0.5 - 3.0, r.y, 6.0, r.h)
    } else {
        Rect::new(r.x, r.y + r.h * 0.5 - 3.0, r.w, 6.0)
    };
    c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
        c.round(rail, 3.0, t.muted);
        let from = spot(ui, if drawn.len() == 2 { drawn[0] } else { 0.0 });
        let to = spot(ui, drawn[drawn.len() - 1]);
        let filled = if o.vertical {
            Rect::new(rail.x, to.1, rail.w, from.1 - to.1)
        } else {
            Rect::new(from.0.min(to.0), rail.y, (to.0 - from.0).abs(), rail.h)
        };
        c.round(filled, 3.0, t.primary);
    });
    for (i, &id) in ids.iter().enumerate() {
        let (x, y) = spot(ui, along(values[i]));
        // A lone thumb can be dragged from anywhere on the rail.
        let area = if ids.len() == 1 { r } else { Rect::new(x - 10.0, y - 10.0, 20.0, 20.0) };
        let behaviour = Behaviour::Slide { min: o.min, max: o.max, step: o.step, vertical: o.vertical };
        let label = if ids.len() == 1 { name.to_string() } else { format!("{name} {}", i + 1) };
        let mut node = Node::new(id, Role::Slider, &label, area, behaviour);
        (node.value, node.disabled, node.track) = (Some(format!("{}", values[i])), o.disabled, Some(r));
        let look = ui.add(node);
        let (x, y) = spot(ui, drawn[i]);
        let grown = 8.0 + 2.0 * look.glow.max(look.down);
        c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
            c.circle(x, y, grown, t.primary);
            c.circle(x, y, grown - 2.0, t.background);
            ring(c, ui, Rect::new(x - grown, y - grown, grown * 2.0, grown * 2.0), grown, look.ring);
        });
    }
}

// ---- C08 Input, C17 Textarea -------------------------------------------------

#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub name: &'a str,
    pub placeholder: &'a str,
    pub disabled: bool,
    pub invalid: bool,
    pub multiline: bool,
    pub max: usize,
    pub filter: Filter,
    /// Shown as dots.
    pub secret: bool,
    /// Enter sends a multiline one; Shift+Enter adds a line.
    pub submit: bool,
    /// Drawn before the words, by [`input_face`].
    pub icon: Option<Icon>,
}

impl Default for Entry<'_> {
    fn default() -> Self {
        Entry {
            name: "",
            placeholder: "",
            disabled: false,
            invalid: false,
            multiline: false,
            max: 4000,
            filter: Filter::Any,
            secret: false,
            submit: false,
            icon: None,
        }
    }
}

pub fn field_frame(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, o: Entry<'_>, focused: bool) {
    let t = ui.theme;
    let f = ui.fade(id, channel::FOCUS, focused, MOVE);
    let border = if o.invalid { t.destructive } else { t.border.mix(t.ring, f) };
    c.outline(r, t.radius, 1.0, t.background, border);
    if f > 0.0 {
        // The halo closes in on the field.
        let out = 2.0 + 3.0 * (1.0 - f);
        c.outline(r.inset(-out), t.radius + out, 2.0, Color::TRANSPARENT, border.fade(0.45 * f));
    }
}

/// The text of a field whose words and keys the caller keeps.
#[derive(Clone, Copy)]
pub struct Typed<'a> {
    pub edit: &'a TextEdit,
    /// What an input method is composing at the caret.
    pub compose: &'a str,
    pub focused: bool,
}

/// The editable text inside `r`. `list` are the items the arrow keys choose
/// among, if it filters a list.
pub fn editable(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, o: Entry<'_>, list: Vec<Id>) {
    let focused = ui.focused() == Some(id);
    let (compose, compose_caret) = if focused { ui.compose() } else { ("", 0) };
    let compose = compose.to_string();
    let edit = ui.edit(id).clone();
    let stops = text_area(c, ui, id, r, &edit, &compose, compose_caret, focused, o);
    let display = |s: &str| if o.secret { "•".repeat(s.chars().count()) } else { s.to_string() };
    let behaviour = Behaviour::Field { multiline: o.multiline, max: o.max };
    let name = if o.name.is_empty() { o.placeholder } else { o.name };
    let mut node = Node::new(id, Role::TextField, name, r.inset(-6.0), behaviour);
    node.value = Some(display(edit.text()));
    (node.disabled, node.stops, node.filter, node.list) = (o.disabled, stops, o.filter, list);
    node.submits = o.submit;
    ui.add(node);
}

/// The text of a field alone, for who keeps it: nothing here takes the keys or
/// the pointer.
/// Returns where the caret can stand, for [`crate::core::nearest_stop`].
pub fn text_face(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, typed: Typed<'_>, o: Entry<'_>) -> Vec<(f32, f32, usize)> {
    text_area(c, ui, id, r, typed.edit, typed.compose, typed.compose.len(), typed.focused, o)
}

/// A field as [`input`] shows it, for who keeps its words.
pub fn input_face(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, typed: Typed<'_>, o: Entry<'_>) -> Vec<(f32, f32, usize)> {
    let mut stops = Vec::new();
    c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
        field_frame(c, ui, id, r, o, typed.focused);
        let mut start = 10.0;
        if let Some(which) = o.icon {
            icon(c, Rect::new(r.x + 8.0, r.y, 14.0, r.h), which, 14.0, ui.theme.muted_foreground);
            start = 28.0;
        }
        stops = text_face(c, ui, id, Rect::new(r.x + start, r.y, r.w - start - 10.0, r.h), typed, o);
    });
    stops
}

/// Draws the text and returns where the caret can stand in it.
#[allow(clippy::too_many_arguments)]
fn text_area(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    edit: &TextEdit,
    compose: &str,
    compose_caret: usize,
    focused: bool,
    o: Entry<'_>,
) -> Vec<(f32, f32, usize)> {
    let t = ui.theme;
    let line = (t.text * 1.4).round();
    let (real, caret, selection) = (edit.text().to_string(), edit.caret(), edit.selection());
    let mut shown = real.clone();
    shown.insert_str(caret, compose);
    let caret_shown = caret + compose_caret.min(compose.len());

    // Lines of the shown text.
    let lines: Vec<std::ops::Range<usize>> = if o.multiline {
        let widths: std::collections::HashMap<char, f32> = shown
            .chars()
            .map(|ch| (ch, c.text_width(t.text, ch.encode_utf8(&mut [0; 4]))))
            .collect();
        loog_render::text::wrap(&shown, r.w, |ch| widths.get(&ch).copied().unwrap_or(0.0))
    } else {
        vec![0..shown.len()]
    };
    let line_of = |at: usize| lines.iter().rposition(|l| l.start <= at).unwrap_or(0);
    let display = |s: &str| if o.secret { "•".repeat(s.chars().count()) } else { s.to_string() };

    // Scroll so that the caret shows.
    let caret_line = line_of(caret_shown);
    let before_caret = display(&shown[lines[caret_line].start..caret_shown]);
    let caret_x = c.text_width(t.text, &before_caret);
    let moved = ui.number(part(id, 2)) as usize != caret_shown + 1;
    ui.set_number(part(id, 2), (caret_shown + 1) as f32);
    let content = lines.len() as f32 * line;
    let (mut scroll_x, scroll_y) = if o.multiline {
        if moved {
            let top = caret_line as f32 * line;
            ui.scroll(id).reveal(top, top + line, content, r.h);
        }
        (0.0, ui.region(id, r, content))
    } else {
        (ui.number(part(id, 3)), 0.0)
    };
    if !o.multiline {
        scroll_x = scroll_x.min(caret_x).max(caret_x - r.w + 2.0).max(0.0);
        ui.set_number(part(id, 3), scroll_x);
    }
    let top = if o.multiline { r.y - scroll_y } else { r.y + (r.h - line) * 0.5 };

    // Where the caret can stand.
    let mut stops = Vec::new();
    for (row, span) in lines.iter().enumerate() {
        let y = top + row as f32 * line + line * 0.5;
        let text = &shown[span.clone()];
        let mut x = r.x - scroll_x;
        stops.push((x, y, span.start));
        for (i, ch) in text.char_indices() {
            x += c.text_width(t.text, display(ch.encode_utf8(&mut [0; 4])).as_str());
            stops.push((x, y, span.start + i + ch.len_utf8()));
        }
    }
    // Offsets are in the text itself, not counting what is being composed.
    for stop in &mut stops {
        if stop.2 > caret {
            stop.2 = stop.2.saturating_sub(compose.len()).max(caret);
        }
    }

    let area = Rect::new(r.x - 2.0, r.y, r.w + 4.0, r.h);
    c.clip(area, |c| {
        if shown.is_empty() {
            c.text_fit(r.x, top, r.w, t.text, t.muted_foreground, o.placeholder);
        }
        for (row, span) in lines.iter().enumerate() {
            let y = top + row as f32 * line;
            if y + line < r.y || y > r.y + r.h {
                continue;
            }
            let x = r.x - scroll_x;
            let text = &shown[span.clone()];
            if focused && compose.is_empty() && !selection.is_empty() {
                let from = selection.start.clamp(span.start, span.end) - span.start;
                let to = selection.end.clamp(span.start, span.end) - span.start;
                if to > from {
                    let a = c.text_width(t.text, &display(&text[..from]));
                    let b = c.text_width(t.text, &display(&text[..to]));
                    c.fill(Rect::new(x + a, y, b - a, line), t.ring.fade(0.35));
                }
            }
            if focused || o.multiline {
                c.text(x, y, t.text, t.foreground, &display(text));
            } else {
                c.text_fit(r.x, y, r.w, t.text, t.foreground, &display(text));
            }
        }
        if focused {
            let x = r.x - scroll_x + caret_x;
            let y = top + caret_line as f32 * line;
            c.fill(Rect::new(x, y + 2.0, 1.5, line - 4.0), t.foreground);
            c.text_input(Rect::new(x, y, 1.0, line));
            // What is being composed is underlined up to the caret.
            if !compose.is_empty() {
                let wide = c.text_width(t.text, &compose[..compose_caret.min(compose.len())]);
                c.fill(Rect::new(x - wide, y + line - 2.0, wide, 1.0), t.foreground);
            }
        }
    });
    stops
}

pub fn input(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, o: Entry<'_>) {
    let focused = ui.focused() == Some(id);
    c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
        field_frame(c, ui, id, r, o, focused);
        editable(c, ui, id, Rect::new(r.x + 10.0, r.y + 4.0, r.w - 20.0, r.h - 8.0), o, Vec::new());
    });
}

pub fn textarea(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, o: Entry<'_>) {
    let o = Entry { multiline: true, ..o };
    input(c, ui, id, r, o);
}

// ---- C09 Input Group ----------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Addon<'a> {
    Icon(Icon),
    Text(&'a str),
    /// Its id and label.
    Button(Id, &'a str),
    Keys(&'a str),
    Spinner,
}

/// A field with things attached: before and after it in the line, or above and
/// below it.
pub fn input_group(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    o: Entry<'_>,
    start: &[Addon<'_>],
    end: &[Addon<'_>],
    block: (&str, &str),
) {
    let focused = ui.focused() == Some(id);
    field_frame(c, ui, id, r, o, focused);
    let t = ui.theme;
    let mut inner = r.inset(8.0);
    for (text, above) in [(block.0, true), (block.1, false)] {
        if !text.is_empty() {
            let y = if above { inner.y } else { inner.y + inner.h - 18.0 };
            label(c, ui, Rect::new(inner.x, y, inner.w, 18.0), SMALL, t.muted_foreground, text);
            inner.h -= 22.0;
            if above {
                inner.y += 22.0;
            }
        }
    }
    let place = |c: &mut Canvas<'_>, ui: &mut Ui, addon: Addon<'_>, inner: &mut Rect, leading: bool| {
        let w = match addon {
            Addon::Icon(_) | Addon::Spinner => 16.0,
            Addon::Text(s) => c.text_width(TEXT, s).ceil(),
            Addon::Keys(s) => c.text_width(SMALL, s).ceil() + 10.0,
            Addon::Button(_, s) => c.text_width(SMALL, s).ceil() + 16.0,
        };
        let left = leading != ui.rtl;
        let x = if left { inner.x } else { inner.x + inner.w - w };
        if left {
            inner.x += w + 8.0;
        }
        inner.w -= w + 8.0;
        let h = inner.h.min(24.0);
        let at = Rect::new(x, inner.y + (inner.h - h) * 0.5, w, h);
        match addon {
            Addon::Icon(which) => icon(c, at, which, 16.0, t.muted_foreground),
            Addon::Text(s) => label(c, ui, at, TEXT, t.muted_foreground, s),
            Addon::Keys(s) => kbd(c, ui, at, s),
            Addon::Button(button_id, s) => {
                let style = ButtonStyle { size: Size::Xs, variant: Variant::Secondary, ..Default::default() };
                button(c, ui, button_id, at, s, style);
            }
            Addon::Spinner => {
                let (x, y) = at.center();
                let turn = if ui.reduced_motion { 0.0 } else { (ui.time * 360.0 % 360.0) as f32 };
                c.stroke_path(&loog_render::Path::new().arc(x, y, 6.0, turn, turn + 270.0), 2.0, t.muted_foreground);
                if !ui.reduced_motion {
                    c.animate();
                }
            }
        }
    };
    for &addon in start {
        place(c, ui, addon, &mut inner, true);
    }
    for &addon in end.iter().rev() {
        place(c, ui, addon, &mut inner, false);
    }
    editable(c, ui, id, inner, o, Vec::new());
}

/// A key cap, used here and by C50.
pub fn kbd(c: &mut Canvas<'_>, ui: &Ui, r: Rect, text: &str) {
    kbd_inked(c, ui, r, text, ui.theme.muted_foreground);
}

/// A [`kbd`] cap with its key in a colour of the caller's.
pub fn kbd_inked(c: &mut Canvas<'_>, ui: &Ui, r: Rect, text: &str, ink: Color) {
    c.round(r, 4.0, ui.theme.muted);
    centered(c, r, SMALL, ink, text);
}

// ---- C10 Input OTP -------------------------------------------------------------

/// One box per character, in groups of `group`. Returns `true` once all are in.
pub fn input_otp(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, length: usize, group: usize, o: Entry<'_>) -> bool {
    let t = ui.theme;
    let text = ui.text(id).to_string();
    let focused = ui.focused() == Some(id);
    let groups = length.div_ceil(group.max(1));
    // Boxes stand apart, and further still where the dash goes between groups.
    let (step, extra) = (44.0, 16.0);
    let width = length as f32 * step - (step - 36.0) + (groups - 1) as f32 * extra;
    // The boxes keep the order digits are read in; the row as a whole mirrors.
    let area = flip(ui, Rect::new(at.x, at.y, width, 40.0), at);
    let mut node = Node::new(id, Role::TextField, o.name, area, Behaviour::Field { multiline: false, max: length });
    (node.value, node.disabled, node.filter) = (Some(text.clone()), o.disabled, o.filter);
    node.stops = vec![(area.x, area.y + 20.0, text.len())];
    ui.add(node);
    // Typing goes to the end, wherever the box was clicked.
    let end = text.len();
    if ui.edit(id).caret() != end && ui.edit(id).selected().is_empty() {
        ui.edit(id).press(end, 1, false);
    }
    let chars: Vec<char> = text.chars().collect();
    // The box being filled lights up, and each character drops into its box.
    let lit: Vec<(f32, f32)> = (0..length)
        .map(|i| {
            let here = focused && i == chars.len().min(length - 1);
            let lit = ui.fade(part(id, 300 + i), channel::FOCUS, here, MOVE);
            (lit, ui.changed(part(id, 400 + i), f32::from(u8::from(i < chars.len())), MOVE).0)
        })
        .collect();
    c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
        for i in 0..length {
            let x = area.x + i as f32 * step + (i / group.max(1)) as f32 * extra;
            let slot = Rect::new(x, area.y, 36.0, 40.0);
            let (lit, arrived) = lit[i];
            let border = if o.invalid { t.destructive } else { t.border.mix(t.ring, lit) };
            c.outline(slot, 6.0, 1.0 + lit, t.background, border);
            if let Some(&ch) = chars.get(i) {
                c.opacity(arrived, |c| {
                    c.shifted(0.0, 6.0 * (1.0 - arrived), |c| {
                        centered(c, slot, 16.0, t.foreground, ch.encode_utf8(&mut [0; 4]));
                    });
                });
            }
            if i > 0 && i % group.max(1) == 0 {
                c.fill(Rect::new(x - 16.0, area.y + 19.0, 8.0, 2.0), t.muted_foreground);
            }
        }
        if focused {
            c.text_input(area);
        }
    });
    chars.len() == length
}

// ---- C12 Native Select, C14 Select ----------------------------------------------

/// An entry of a list to choose from.
#[derive(Clone, Copy)]
pub enum Item<'a> {
    Option(&'a str),
    Disabled(&'a str),
    /// The heading of a group.
    Heading(&'a str),
    Separator,
}

impl<'a> Item<'a> {
    pub fn text(self) -> &'a str {
        match self {
            Item::Option(s) | Item::Disabled(s) => s,
            _ => "",
        }
    }
}

/// A button showing a value, which opens something below.
pub fn trigger(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &str,
    shown: Option<&str>,
    placeholder: &str,
    mark: Icon,
    o: Entry<'_>,
) {
    let popup = part(id, 100);
    let mut node = Node::new(id, Role::ComboBox, name, r, Behaviour::Open(popup));
    node.value = shown.map(str::to_string);
    (node.expanded, node.disabled) = (Some(ui.is_open(popup)), o.disabled);
    let look = ui.add(node);
    let turn = ui.ease(id, channel::VALUE, f32::from(u8::from(ui.is_open(popup))), MOVE);
    trigger_face(c, ui, r, shown, placeholder, mark, turn, o, look);
}

/// A select's closed field as it looks.
#[allow(clippy::too_many_arguments)]
pub fn trigger_face(
    c: &mut Canvas<'_>,
    ui: &Ui,
    r: Rect,
    shown: Option<&str>,
    placeholder: &str,
    mark: Icon,
    turn: f32,
    o: Entry<'_>,
    look: Look,
) {
    let t = ui.theme;
    c.opacity(if o.disabled { 0.5 } else { 1.0 }, |c| {
        let border = if o.invalid { t.destructive } else { t.border };
        c.outline(r, t.radius, 1.0, t.background.mix(t.muted, look.glow), border);
        let (spot, rest) = lead(ui, Rect::new(r.x + 10.0, r.y, r.w - 20.0, r.h), r.w - 44.0, 8.0);
        let ink = if shown.is_some() { t.foreground } else { t.muted_foreground };
        label(c, ui, spot, t.text, ink, shown.unwrap_or(placeholder));
        if mark == Icon::ChevronDown {
            chevron(c, rest, 16.0, t.muted_foreground, turn);
        } else {
            icon(c, rest, mark, 16.0, t.muted_foreground);
        }
    });
    ring(c, ui, r, t.radius, look.ring);
}

/// A scrolling list of choices inside `area`. `behaviour` says what each does.
#[allow(clippy::too_many_arguments)]
pub fn choices(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    area: Rect,
    items: &[(usize, String, bool, bool)],
    closes: Option<Id>,
    multiple: bool,
    value: u32,
    marked: Option<usize>,
) {
    let t = ui.theme;
    let content = items.len() as f32 * 30.0;
    // Follow the keyboard: bring a newly marked or focused row into view.
    let at_row = marked.or_else(|| {
        items.iter().position(|i| !i.3 && ui.focused() == Some(part(id, i.0)))
    });
    if let Some(row) = at_row {
        if ui.number(part(id, 5001)) as usize != row + 1 {
            ui.set_number(part(id, 5001), (row + 1) as f32);
            let top = row as f32 * 30.0;
            ui.scroll(id).reveal(top, top + 30.0, content, area.h);
        }
    }
    let offset = ui.region(id, area, content);
    ui.clipped(c, area, |ui, c| {
        for (row, (index, text, disabled, heading)) in items.iter().enumerate() {
            let r = Rect::new(area.x, area.y + row as f32 * 30.0 - offset, area.w, 30.0);
            if *heading {
                if text.is_empty() {
                    c.fill(Rect::new(r.x, r.y + 14.0, r.w, 1.0), t.border);
                } else {
                    label(c, ui, r.inset(6.0), SMALL, t.muted_foreground, text);
                }
                continue;
            }
            let on = if multiple { value & (1 << index) != 0 } else { value == *index as u32 + 1 };
            let behaviour = if multiple { Behaviour::Multi(id, *index) } else { Behaviour::Pick(id, *index + 1) };
            let item = part(id, *index);
            let mut node = Node::new(item, Role::ListItem, text, r, behaviour);
            (node.selected, node.disabled, node.closes) = (on, *disabled, closes);
            let look = ui.add(node);
            row_fill(c, ui, r, 6.0, look, (look.focused || marked == Some(row)).then_some(Mark::Current));
            ring(c, ui, r.inset(3.0), 4.0, look.ring);
            let (words, check) = lead(ui, r.inset(6.0), r.w - 40.0, 8.0);
            c.opacity(if *disabled { 0.45 } else { 1.0 }, |c| {
                label(c, ui, words, TEXT, t.foreground, text);
            });
            let v = ui.ease(item, channel::VALUE, f32::from(u8::from(on)), MOVE);
            if v > 0.0 {
                c.opacity(v, |c| icon(c, check, Icon::Check, 14.0 * (0.4 + 0.6 * v), t.foreground));
            }
        }
    });
}

fn rows(items: &[Item<'_>]) -> Vec<(usize, String, bool, bool)> {
    let mut index = 0;
    items
        .iter()
        .map(|item| match *item {
            Item::Option(s) | Item::Disabled(s) => {
                index += 1;
                (index - 1, s.to_string(), matches!(item, Item::Disabled(_)), false)
            }
            Item::Heading(s) => (0, s.to_string(), true, true),
            Item::Separator => (0, String::new(), true, true),
        })
        .collect()
}

/// Returns the chosen option, counting options only.
pub fn select(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &str,
    placeholder: &str,
    items: &[Item<'_>],
    o: Entry<'_>,
) -> Option<usize> {
    let popup = part(id, 100);
    let list = rows(items);
    // Zero means nothing chosen, so the stored number is one more.
    let value = ui.number(part(id, 101)) as usize;
    let chosen = list.iter().find(|i| !i.3 && i.0 + 1 == value);
    let shown = chosen.map(|i| i.1.clone());
    trigger(c, ui, id, r, name, shown.as_deref(), placeholder, Icon::ChevronDown, o);
    if ui.showing(popup) {
        let height = (list.len() as f32 * 30.0).min(240.0) + 8.0;
        let area = beside(ui, r, (r.w, height), Side::Bottom);
        ui.popup(popup, area, move |ui, c| {
            backing(c, ui, popup, area);
            let value = ui.number(part(id, 101)) as u32;
            choices(c, ui, part(id, 101), area.inset(4.0), &list, Some(popup), false, value, None);
        });
    }
    value.checked_sub(1)
}

/// [`select`] for who keeps the value: shows `chosen` and returns what was
/// just picked instead of it.
#[allow(clippy::too_many_arguments)]
pub fn select_held(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &str,
    items: &[Item<'_>],
    chosen: Option<usize>,
    o: Entry<'_>,
) -> Option<usize> {
    // What the list holds, and what it was last told, each one more than it is.
    let (value, told) = (part(id, 101), part(id, 102));
    let (now, was) = (ui.number(value) as usize, ui.number(told) as usize);
    let picked = (was != 0 && now + 1 != was).then(|| now.checked_sub(1)).flatten();
    let shown = picked.or(chosen).map_or(0, |at| at + 1);
    ui.set_number(value, shown as f32);
    ui.set_number(told, (shown + 1) as f32);
    select(c, ui, id, r, name, "", items, o);
    picked
}

/// The plain one: what a platform's own select looks like.
pub fn native_select(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &str,
    items: &[Item<'_>],
    o: Entry<'_>,
) -> Option<usize> {
    if ui.number(part(id, 101)) == 0.0 {
        ui.set_number(part(id, 101), 1.0);
    }
    select(c, ui, id, r, name, "", items, o)
}

// ---- C05 Combobox ------------------------------------------------------------

/// A list that narrows as one types. With `multiple`, the chosen ones show as
/// chips. Returns the chosen options as bits.
#[allow(clippy::too_many_arguments)]
pub fn combobox(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &str,
    placeholder: &str,
    items: &[Item<'_>],
    multiple: bool,
    o: Entry<'_>,
) -> u32 {
    let popup = part(id, 100);
    let store = part(id, 101);
    let all = rows(items);
    let number = ui.number(store) as u32;
    let mask = if multiple { number } else if number == 0 { 0 } else { 1 << (number - 1) };
    let picked: Vec<String> =
        all.iter().filter(|i| !i.3 && mask & (1 << i.0) != 0).map(|i| i.1.clone()).collect();
    let shown = (!picked.is_empty()).then(|| picked.join(", "));
    trigger(c, ui, id, r, name, shown.as_deref(), placeholder, Icon::ChevronsUpDown, o);
    if !picked.is_empty() && !o.disabled {
        let clear = Rect::new(if ui.rtl { r.x + 30.0 } else { r.x + r.w - 52.0 }, r.y + (r.h - 20.0) * 0.5, 20.0, 20.0);
        let style = ButtonStyle { variant: Variant::Ghost, size: Size::Xs, icon: Some(Icon::Close), ..Default::default() };
        if button(c, ui, part(id, 102), clear, "", style) {
            ui.set_number(store, 0.0);
        }
    }
    if ui.showing(popup) {
        let area = beside(ui, r, (r.w, 250.0), Side::Bottom);
        ui.popup(popup, area, move |ui, c| {
            backing(c, ui, popup, area);
            let search = part(id, 103);
            let query = ui.text(search).to_lowercase();
            let fits: Vec<_> = all
                .iter()
                .filter(|i| if query.is_empty() { true } else { !i.3 && i.1.to_lowercase().contains(&query) })
                .cloned()
                .collect();
            let options: Vec<&(usize, String, bool, bool)> = fits.iter().filter(|i| !i.3 && !i.2).collect();
            let marked = (ui.number(part(search, 1)) as usize).min(options.len().saturating_sub(1));
            let list: Vec<Id> = options.iter().map(|i| part(store, i.0)).collect();
            let field = Rect::new(area.x + 12.0, area.y + 6.0, area.w - 24.0, 28.0);
            let entry = Entry { name: "Search", placeholder: "Search…", ..Default::default() };
            editable(c, ui, search, field, entry, list);
            c.fill(Rect::new(area.x, area.y + 40.0, area.w, 1.0), ui.theme.border);
            let below = Rect::new(area.x + 4.0, area.y + 44.0, area.w - 8.0, area.h - 48.0);
            let marked_row = options.get(marked).and_then(|m| fits.iter().position(|f| !f.3 && f.0 == m.0));
            if fits.is_empty() {
                centered(c, below, TEXT, ui.theme.muted_foreground, "No matches");
            }
            let value = ui.number(store) as u32;
            choices(c, ui, store, below, &fits, (!multiple).then_some(popup), multiple, value, marked_row);
        });
    } else {
        let search = part(id, 103);
        if !ui.text(search).is_empty() {
            ui.set_text(search, "");
        }
    }
    mask
}

// ---- searched lists ----------------------------------------------------------

/// What a [`search_list`] says. The caller narrows the rows by
/// [`search_query`] and draws each one itself.
pub struct Listing {
    pub placeholder: String,
    /// How many rows what has been typed leaves.
    pub rows: usize,
    /// Said in place of the rows when there are none.
    pub empty: String,
    /// Said at the foot, beside the button that closes the list.
    pub foot: String,
    pub cancel: String,
}

/// What has been typed into the search of the list `id`.
pub fn search_query(ui: &Ui, id: Id) -> String {
    ui.text(part(id, 103)).to_string()
}

/// A button that opens the list `id`.
pub fn opener(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, label: &str, style: ButtonStyle) {
    let popup = part(id, 100);
    let mut node = Node::new(id, Role::ComboBox, label, r, Behaviour::Open(popup));
    node.expanded = Some(ui.is_open(popup));
    let look = ui.add(node);
    face(c, ui, r, label, style, look);
}

/// A search box over rows of the caller's own, beside `anchor`, opened by an
/// [`opener`] of the same name. Returns the row just picked.
pub fn search_list(
    _c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    anchor: Rect,
    o: Listing,
    row: impl Fn(&mut Canvas<'_>, &mut Ui, Rect, usize) + 'static,
) -> Option<usize> {
    const ROW: f32 = 28.0;
    const HEAD: f32 = 42.0;
    const FOOT: f32 = 32.0;
    const SEEN: usize = 8;
    let (popup, store, search) = (part(id, 100), part(id, 101), part(id, 103));
    let picked = (ui.number(store) as usize).checked_sub(1);
    if picked.is_some() {
        ui.set_number(store, 0.0);
    }
    if !ui.showing(popup) {
        if !ui.text(search).is_empty() {
            ui.set_text(search, "");
        }
        if ui.number(part(search, 1)) != 0.0 {
            ui.set_number(part(search, 1), 0.0);
        }
        return picked;
    }
    let tall = HEAD + o.rows.clamp(1, SEEN) as f32 * ROW + FOOT;
    let area = beside(ui, anchor, (anchor.w, tall), Side::Bottom);
    ui.popup(popup, area, move |ui, c| {
        backing(c, ui, popup, area);
        let marked = (ui.number(part(search, 1)) as usize).min(o.rows.saturating_sub(1));
        let list: Vec<Id> = (0..o.rows).map(|at| part(store, at)).collect();
        let frame = Rect::new(area.x + 12.0, area.y + 8.0, area.w - 24.0, 26.0);
        input_box(c, &ui.theme, frame);
        let entry = Entry { name: &o.placeholder, placeholder: &o.placeholder, ..Default::default() };
        editable(c, ui, search, Rect::new(frame.x + 8.0, frame.y + 3.0, frame.w - 16.0, 20.0), entry, list);
        let below = Rect::new(area.x + 1.0, area.y + HEAD, area.w - 2.0, area.h - HEAD - FOOT);
        if o.rows == 0 {
            let words = Rect::new(below.x + 12.0, below.y, below.w - 24.0, ROW);
            label(c, ui, words, ui.theme.text, ui.theme.muted_foreground, &o.empty);
        } else {
            let content = o.rows as f32 * ROW;
            // The marked row is brought into view when the keys move it.
            if ui.number(part(id, 105)) as usize != marked + 1 {
                ui.set_number(part(id, 105), (marked + 1) as f32);
                let top = marked as f32 * ROW;
                ui.scroll(part(id, 104)).reveal(top, top + ROW, content, below.h);
            }
            let offset = ui.region(part(id, 104), below, content);
            ui.clipped(c, below, |ui, c| {
                for at in 0..o.rows {
                    let r = Rect::new(below.x, below.y + at as f32 * ROW - offset, below.w, ROW);
                    if r.y + r.h < below.y || r.y > below.y + below.h {
                        continue;
                    }
                    let item = part(store, at);
                    let mut node = Node::new(item, Role::ListItem, &o.placeholder, r, Behaviour::Pick(store, at + 1));
                    node.closes = Some(popup);
                    let look = ui.add(node);
                    row_fill(c, ui, r, 0.0, look, (look.focused || marked == at).then_some(Mark::Current));
                    row(c, ui, r, at);
                }
            });
        }
        let foot = Rect::new(area.x, area.y + area.h - FOOT, area.w, FOOT);
        c.fill(Rect::new(foot.x, foot.y, foot.w, 1.0), ui.theme.border);
        let words = Rect::new(foot.x + 12.0, foot.y, foot.w - 100.0, foot.h);
        label(c, ui, words, SMALL, ui.theme.muted_foreground, &o.foot);
        let r = Rect::new(foot.x + foot.w - 80.0, foot.y + 5.0, 68.0, 22.0);
        let node = Node::new(part(id, 106), Role::Button, &o.cancel, r, Behaviour::Close(popup));
        let look = ui.add(node);
        let style = ButtonStyle { variant: Variant::Ghost, size: Size::Sm, ..Default::default() };
        face(c, ui, r, &o.cancel, style, look);
    });
    picked
}

// ---- C07 Field ---------------------------------------------------------------

/// Label, description and error around a control drawn by `control` in the
/// rectangle given to it. Returns the height used.
#[allow(clippy::too_many_arguments)]
pub fn field(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    at: Rect,
    target: Id,
    text: &str,
    description: &str,
    error: &str,
    horizontal: bool,
    control: impl FnOnce(&mut Canvas<'_>, &mut Ui, Rect),
) -> f32 {
    let t = ui.theme;
    let (label_at, control_at) = if horizontal {
        let (a, b) = lead(ui, Rect::new(at.x, at.y, at.w, 36.0), at.w * 0.35, 12.0);
        (a, b)
    } else {
        (Rect::new(at.x, at.y, at.w, 20.0), Rect::new(at.x, at.y + 26.0, at.w, 36.0))
    };
    field_label(c, ui, label_at, text, target);
    control(c, ui, control_at);
    let mut y = control_at.y + control_at.h + 4.0;
    for (slot, (message, color)) in [(description, t.muted_foreground), (error, t.destructive)].into_iter().enumerate() {
        if !message.is_empty() {
            let r = Rect::new(control_at.x, y, control_at.w, 18.0);
            // An error slides out from under its control when it turns up.
            let p = if slot == 1 { ui.fade(part(target, 9200), channel::SHOW, true, MOVE) } else { 1.0 };
            ui.arriving(c, p, 0.0, -6.0, |ui, c| label(c, ui, r, SMALL, color, message));
            y += 20.0;
        }
    }
    y - at.y
}

/// A titled set of fields.
pub fn fieldset(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, legend: &str) -> Rect {
    ui.add(Node::new(id, Role::Group, legend, r, Behaviour::Still));
    let t = ui.theme;
    label(c, ui, Rect::new(r.x, r.y, r.w, 22.0), TEXT, t.foreground, legend);
    c.fill(Rect::new(r.x, r.y + 28.0, r.w, 1.0), t.border);
    Rect::new(r.x, r.y + 38.0, r.w, (r.h - 38.0).max(0.0))
}

// ---- C03 Calendar, C06 Date Picker ---------------------------------------------

/// Days since 1970-01-01.
pub fn days(year: i32, month: u32, day: u32) -> i32 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month as i32 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn date(days: i32) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i32::from(m <= 2), m, d)
}

fn month_length(year: i32, month: u32) -> u32 {
    let next = if month == 12 { days(year + 1, 1, 1) } else { days(year, month + 1, 1) };
    (next - days(year, month, 1)) as u32
}

pub fn format_date(day: i32) -> String {
    let (y, m, d) = date(day);
    format!("{y}-{m:02}-{d:02}")
}

#[derive(Clone, Copy)]
pub struct CalendarStyle<'a> {
    /// The month first shown.
    pub start: (i32, u32),
    pub range: bool,
    /// Days that cannot be chosen, and days taken by others.
    pub disabled: &'a [i32],
    pub booked: &'a [i32],
    /// Choose month and year from lists.
    pub dropdowns: bool,
}

impl Default for CalendarStyle<'_> {
    fn default() -> Self {
        CalendarStyle { start: (2026, 12), range: false, disabled: &[], booked: &[], dropdowns: false }
    }
}

pub const CALENDAR: (f32, f32) = (268.0, 292.0);

/// The chosen day, or the two ends of the chosen range.
pub fn chosen(ui: &Ui, id: Id) -> (Option<i32>, Option<i32>) {
    let get = |n: usize| {
        let v = ui.number(part(id, n));
        (v != 0.0).then_some(v as i32)
    };
    (get(201), get(202))
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn calendar(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, o: CalendarStyle<'_>) {
    let t = ui.theme;
    let month_id = part(id, 200);
    let mut month = ui.number_or(month_id, (o.start.0 * 12 + o.start.1 as i32 - 1) as f32) as i32;
    let (previous, next) = (part(id, 203), part(id, 204));
    if ui.fired(previous) {
        month -= 1;
    }
    if ui.fired(next) {
        month += 1;
    }
    ui.set_number(month_id, month as f32);
    let (year, mon) = (month.div_euclid(12), month.rem_euclid(12) as u32 + 1);

    // A press on a day, seen before the days are drawn.
    let first = days(year, mon, 1);
    let length = month_length(year, mon);
    for day in first..first + length as i32 {
        if ui.fired(part(id, 1000 + day.rem_euclid(1000) as usize)) {
            let (from, to) = chosen(ui, id);
            match (o.range, from, to) {
                (true, Some(a), None) if day >= a => ui.set_number(part(id, 202), day as f32),
                _ => {
                    ui.set_number(part(id, 201), day as f32);
                    ui.set_number(part(id, 202), 0.0);
                }
            }
        }
    }

    ui.add(Node::new(id, Role::Group, "Calendar", r, Behaviour::Still));
    let head = Rect::new(r.x, r.y, r.w, 32.0);
    let arrow = |ui: &Ui, leading: bool| {
        let x = if leading != ui.rtl { head.x } else { head.x + head.w - 30.0 };
        Rect::new(x, head.y + 1.0, 30.0, 30.0)
    };
    for (button_id, leading, which) in [(previous, true, Icon::ChevronLeft), (next, false, Icon::ChevronRight)] {
        let at = arrow(ui, leading);
        let mut node = Node::new(button_id, Role::Button, if leading { "Previous month" } else { "Next month" }, at, Behaviour::Press);
        node.columns = 1;
        let look = ui.add(node);
        let which = match (ui.rtl, which) {
            (true, Icon::ChevronLeft) => Icon::ChevronRight,
            (true, _) => Icon::ChevronLeft,
            (false, w) => w,
        };
        face(c, ui, at, "", ButtonStyle { variant: Variant::Ghost, icon: Some(which), ..Default::default() }, look);
    }
    if o.dropdowns {
        let months: Vec<String> = (1..=12).map(|m| MONTHS[m - 1].to_string()).collect();
        let years: Vec<String> = (1950..=2035).map(|y| y.to_string()).collect();
        let months: Vec<Item<'_>> = months.iter().map(|s| Item::Option(s)).collect();
        let years: Vec<Item<'_>> = years.iter().map(|s| Item::Option(s)).collect();
        let (month_pick, year_pick) = (part(id, 205), part(id, 206));
        // The lists hold what was last shown until one of them is used.
        let seen = part(id, 207);
        let listed = |ui: &Ui| {
            (ui.number(part(year_pick, 101)) as i32 + 1949) * 12 + ui.number(part(month_pick, 101)) as i32 - 1
        };
        if ui.number(part(month_pick, 101)) != 0.0 && listed(ui) != ui.number(seen) as i32 {
            month = listed(ui);
            ui.set_number(month_id, month as f32);
            c.animate();
        }
        let (year, mon) = (month.div_euclid(12), month.rem_euclid(12) as u32 + 1);
        ui.set_number(part(month_pick, 101), mon as f32);
        ui.set_number(part(year_pick, 101), (year - 1949) as f32);
        ui.set_number(seen, month as f32);
        let left = flip(ui, Rect::new(head.x + 36.0, head.y, 80.0, 32.0), head);
        let right = flip(ui, Rect::new(head.x + 122.0, head.y, 100.0, 32.0), head);
        select(c, ui, month_pick, left, "Month", "", &months, Entry::default());
        select(c, ui, year_pick, right, "Year", "", &years, Entry::default());
    } else {
        centered(c, head, TEXT, t.foreground, &format!("{} {year}", MONTHS[mon as usize - 1]));
    }
    // Another month slides in from the side it was asked for on.
    let (p, way) = ui.changed(month_id, month as f32, PANEL);
    let way = if ui.rtl { -way } else { way };
    c.opacity(p, |c| {
        c.shifted(32.0 * way * (1.0 - p), 0.0, |c| days_of(c, ui, id, r, o, (first, length), (previous, next)));
    });
}

/// The names of the weekdays and the days of one month, under the heading.
fn days_of(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    o: CalendarStyle<'_>,
    (first, length): (i32, u32),
    (previous, next): (Id, Id),
) {
    let t = ui.theme;

    let cell = r.w / 7.0;
    let column = |ui: &Ui, col: u32| {
        let col = if ui.rtl { 6 - col } else { col };
        r.x + col as f32 * cell
    };
    for (i, name) in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"].iter().enumerate() {
        centered(c, Rect::new(column(ui, i as u32), r.y + 36.0, cell, 24.0), SMALL, t.muted_foreground, name);
    }
    // 1970-01-01 was a Thursday.
    let start = (first + 4).rem_euclid(7) as u32;
    let (from, to) = chosen(ui, id);
    for day in first..first + length as i32 {
        let slot = start + (day - first) as u32;
        let at = Rect::new(column(ui, slot % 7), r.y + 62.0 + (slot / 7) as f32 * 38.0, cell, 36.0);
        let ends = from == Some(day) || to == Some(day);
        let between = matches!((from, to), (Some(a), Some(b)) if day > a && day < b);
        let booked = o.booked.contains(&day);
        let off = booked || o.disabled.contains(&day);
        let node_id = part(id, 1000 + day.rem_euclid(1000) as usize);
        let mut node = Node::new(node_id, Role::ListItem, &format_date(day), at, Behaviour::Press);
        (node.selected, node.disabled, node.columns) = (ends || between, off, 7);
        node.keys = vec![(Key::PageUp, previous), (Key::PageDown, next)];
        let look = ui.add(node);
        let square = at.inset(2.0);
        let v = ui.fade(node_id, channel::VALUE, ends, MOVE);
        let soft = if between { 1.0 } else { look.glow };
        if soft > 0.0 && !ends {
            c.round(square, t.radius, t.muted.fade(soft));
        }
        if v > 0.0 {
            c.round(square.inset(8.0 * (1.0 - v)), t.radius, t.primary.fade(v));
        }
        let plain = if off { t.muted_foreground } else { t.foreground };
        let ink = plain.mix(t.primary_foreground, v);
        let number = (day - first + 1).to_string();
        c.opacity(if off { 0.5 } else { 1.0 }, |c| centered(c, at, TEXT, ink, &number));
        if booked {
            let (x, y) = at.center();
            c.fill(Rect::new(x - 10.0, y, 20.0, 1.0), t.muted_foreground);
        }
        ring(c, ui, square, t.radius, look.ring);
    }
}

/// A button that opens a calendar.
pub fn date_picker(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, name: &str, o: CalendarStyle<'static>) {
    let popup = part(id, 100);
    let cal = part(id, 110);
    let (from, to) = chosen(ui, cal);
    let shown = match (from, to) {
        (Some(a), Some(b)) => Some(format!("{} to {}", format_date(a), format_date(b))),
        (Some(a), None) => Some(format_date(a)),
        _ => None,
    };
    trigger(c, ui, id, r, name, shown.as_deref(), "Pick a date", Icon::Calendar, Entry::default());
    if ui.showing(popup) {
        let area = beside(ui, r, (CALENDAR.0 + 16.0, CALENDAR.1 + 16.0), Side::Bottom);
        ui.popup(popup, area, move |ui, c| {
            backing(c, ui, popup, area);
            calendar(c, ui, cal, area.inset(8.0), o);
            // A single date is all there is to choose.
            if !o.range && chosen(ui, cal).0 != from {
                ui.close(popup);
                c.animate();
            }
        });
    }
}

/// The soft shadow under raised controls.
pub fn lift(c: &mut Canvas<'_>, r: Rect, radius: f32) {
    c.shadow(r, radius, Shadow::new(0.0, 1.0, 3.0, Color::BLACK.fade(0.12)));
}

/// The id of a control by name.
pub fn key(name: &str) -> Id {
    name_id(name)
}

// ---- marks, for those who place and press them themselves ---------------------

/// A switch's track filling `r`, `on` of the way on, its thumb at `at`.
fn switch_track(c: &mut Canvas<'_>, t: &Theme, r: Rect, on: f32, at: f32, down: f32, thumb: Color) {
    c.round(r, r.h * 0.5, t.border.mix(t.primary, on));
    // The thumb stretches towards where it can go while held.
    let stretch = 3.0 * down;
    let x = r.x + 2.0 + (r.w - r.h - stretch) * at;
    c.round(Rect::new(x, r.y + 2.0, r.h - 4.0 + stretch, r.h - 4.0), r.h * 0.5 - 2.0, thumb);
}

/// A switch alone at the start of `r`, for who presses it and keeps its value:
/// the small one where `r` is too narrow for the other.
pub fn switch_mark(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, on: bool, look: Look) {
    let v = ui.ease(id, channel::VALUE, f32::from(u8::from(on)), MOVE);
    let t = ui.theme;
    let (w, h) = if r.w < 36.0 { (28.0, 16.0) } else { (36.0, 20.0) };
    let track = Rect::new(r.x, r.y + (r.h - h) * 0.5, w, h);
    let at = if ui.rtl { 1.0 - v } else { v };
    switch_track(c, &t, track, v, at, look.down, t.background);
    ring(c, ui, track, h * 0.5, look.ring);
}

/// The dot of a radio button alone, centred on `at`, chosen `v` of the way.
pub fn radio_dot(c: &mut Canvas<'_>, ui: &Ui, (x, y): (f32, f32), v: f32, look: Look, invalid: bool) {
    let t = ui.theme;
    let idle = t.border.mix(t.foreground, 0.25 + 0.25 * look.glow);
    c.circle(x, y, 8.0, if invalid { t.destructive } else { idle });
    c.circle(x, y, 7.0 - look.down, t.background);
    if v > 0.0 {
        c.circle(x, y, 4.0 * v, t.primary);
    }
    ring(c, ui, Rect::new(x - 8.0, y - 8.0, 16.0, 16.0), 8.0, look.ring);
}

/// A tick box filling `r` that shows on, off or, with `None`, partly on.
pub fn check_mark(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, on: Option<bool>, look: Look) {
    let v = ui.ease(id, channel::VALUE, f32::from(u8::from(on != Some(false))), MOVE);
    let mark = if on.is_none() { Icon::Minus } else { Icon::Check };
    let (x, y) = r.center();
    check_box(c, ui, Rect::new(x - 8.0, y - 8.0, 16.0, 16.0), v, mark, look, false);
}

/// A radio button's dot in the middle of `r`.
pub fn radio_mark(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, on: bool, look: Look) {
    let v = ui.ease(id, channel::VALUE, f32::from(u8::from(on)), MOVE);
    radio_dot(c, ui, r.center(), v, look, false);
}

/// The box text is typed into, for who draws the text.
pub fn input_box(c: &mut Canvas<'_>, t: &Theme, r: Rect) {
    c.outline(r, t.radius, 1.0, t.background, t.border);
}
