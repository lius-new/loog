//! Conversations and code: C59 to C66.

use crate::core::{part, Behaviour, Id, Node, Ui};
use crate::display::{self, turning};
use crate::forms::{self, button, ButtonStyle, Entry, Size, Variant};
use crate::effects::{self, ScrollFade, Shimmer};
use crate::icons::Icon;
use crate::kit::*;
use crate::kit::chevron as chevron_at;
use crate::motion::{channel, MOVE, PANEL};
use loog_render::{Canvas, Color, Font, Image, ImageStyle, Key, Rect, Role};

// ---- C59 Attachment -----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Idle,
    /// Percent sent.
    Uploading(u8),
    Processing,
    Error,
    Done,
}

impl State {
    pub fn text(self) -> String {
        match self {
            State::Idle => "Waiting to upload".into(),
            State::Uploading(p) => format!("Uploading {p}%"),
            State::Processing => "Processing…".into(),
            State::Error => "Upload failed".into(),
            State::Done => "Uploaded".into(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Attachment<'a> {
    pub name: &'a str,
    pub image: Option<&'a Image>,
    pub state: State,
    pub size: Size,
    /// Media above the text rather than beside it.
    pub vertical: bool,
}

pub fn attachment_size(a: Attachment<'_>) -> (f32, f32) {
    let h = match a.size {
        Size::Xs => 36.0,
        Size::Sm => 48.0,
        _ => 60.0,
    };
    if a.vertical { (120.0, h + 84.0) } else { (240.0, h) }
}

/// A file card. The whole card opens it (\`part\` 0 fires); its remove button
/// (\`part(id, 1)\`) takes focus of its own. Returns \`(opened, removed)\`.
pub fn attachment(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, a: Attachment<'_>) -> (bool, bool) {
    let t = ui.theme;
    let (w, h) = attachment_size(a);
    let r = Rect::new(x, y, w, h);
    let open = ui.fired(id);
    let mut node = Node::new(id, Role::Button, a.name, r, Behaviour::Press);
    node.value = Some(a.state.text());
    let look = ui.add(node);
    let border = if a.state == State::Error { t.destructive } else { t.border };
    c.outline(r, t.radius, 1.0, t.card.mix(t.muted, look.glow), border);
    let side = if a.vertical { w - 16.0 } else { h - 12.0 };
    let media = if a.vertical {
        Rect::new(x + 8.0, y + 8.0, side, h - 72.0)
    } else {
        flip(ui, Rect::new(x + 6.0, y + 6.0, side, side), r)
    };
    c.round(media, 6.0, t.muted);
    match (a.state, a.image) {
        (State::Uploading(_) | State::Processing, _) => {
            let (cx, cy) = media.center();
            turning(c, ui, cx, cy, side.min(24.0) * 0.35, t.muted_foreground);
        }
        (_, Some(image)) => c.image(media, image, ImageStyle { radius: 6.0, ..Default::default() }),
        _ => icon(c, media, Icon::File, side.min(24.0) * 0.7, t.foreground),
    }
    let words = if a.vertical {
        Rect::new(x + 8.0, y + h - 60.0, w - 16.0, 50.0)
    } else {
        flip(ui, Rect::new(x + side + 14.0, y, w - side - 46.0, h), r)
    };
    let top = if a.vertical { words.y } else { words.y + h * 0.5 - if a.size == Size::Xs { 9.0 } else { 18.0 } };
    let name = Rect::new(words.x, top, words.w, 18.0);
    if matches!(a.state, State::Uploading(_) | State::Processing) {
        effects::label(c, ui, id, name, SMALL, t.muted_foreground, a.name, Shimmer::default());
    } else {
        label(c, ui, name, SMALL, t.foreground, a.name);
    }
    if a.size != Size::Xs {
        let ink = if a.state == State::Error { t.destructive } else { t.muted_foreground };
        label(c, ui, Rect::new(words.x, top + 18.0, words.w, 18.0), SMALL, ink, &a.state.text());
    }
    if let State::Uploading(percent) = a.state {
        let bar = Rect::new(r.x + 8.0, r.y + r.h - 5.0, r.w - 16.0, 3.0);
        c.round(bar, 1.5, t.muted);
        let at = ui.ease(id, channel::VALUE, f32::from(percent), PANEL);
        c.round(Rect::new(bar.x, bar.y, bar.w * at / 100.0, bar.h), 1.5, t.primary);
    }
    ring(c, ui, r, t.radius, look.ring);
    let remove = flip(ui, Rect::new(x + w - 28.0, y + 4.0, 24.0, 24.0), r);
    let removed = ui.fired(part(id, 1));
    let look = ui.add(Node::new(part(id, 1), Role::Button, &format!("Remove {}", a.name), remove, Behaviour::Press));
    if look.glow > 0.0 {
        c.round(remove, 6.0, t.muted.fade(look.glow));
    }
    icon(c, remove, Icon::Close, 12.0, t.muted_foreground);
    ring(c, ui, remove, 6.0, look.ring);
    (open, removed)
}

// ---- C60 Bubble ------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Default,
    Secondary,
    Muted,
    Tinted,
    Outline,
    Ghost,
    Destructive,
}

#[derive(Clone, Copy)]
pub struct Bubble<'a> {
    pub text: &'a str,
    pub tone: Tone,
    /// From the reader's own side.
    pub mine: bool,
    /// Emoji and how many chose it.
    pub reactions: &'a [(&'a str, u32)],
    /// Lines shown until asked for more; 0 for all.
    pub clamp: usize,
}

/// One message bubble inside \`lane\`. Returns the height used.
pub fn bubble(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, lane: Rect, b: Bubble<'_>) -> f32 {
    let t = ui.theme;
    let blue = ui.accent(Color::rgb(0x2563eb));
    let (fill, ink, border) = match b.tone {
        Tone::Default => (t.primary, t.primary_foreground, None),
        Tone::Secondary => (t.muted, t.foreground, None),
        Tone::Muted => (t.muted, t.muted_foreground, None),
        Tone::Tinted if ui.high_contrast => (t.muted, t.foreground, Some(t.primary)),
        Tone::Tinted => (t.background.mix(blue, 0.18), t.foreground, None),
        Tone::Outline => (t.background, t.foreground, Some(t.border)),
        Tone::Ghost => (Color::TRANSPARENT, t.foreground, None),
        Tone::Destructive => (t.destructive, t.destructive_foreground, None),
    };
    let most = lane.w * 0.75;
    let w = (c.text_width(TEXT, b.text) + 24.0).min(most).max(40.0);
    let lines = wrapped(c, b.text, w - 24.0);
    let open = part(id, 1);
    let long = b.clamp > 0 && lines.len() > b.clamp;
    // Asked for more, it grows line by line.
    let p = if long { ui.ease(open, channel::SIZE, f32::from(u8::from(ui.flag(open))), MOVE) } else { 1.0 };
    let count = if long { b.clamp as f32 + (lines.len() - b.clamp) as f32 * p } else { lines.len() as f32 };
    let words = (count * 20.0).round();
    let h = words + 16.0 + if long { 22.0 } else { 0.0 };
    let right = b.mine != ui.rtl;
    let r = Rect::new(if right { lane.x + lane.w - w } else { lane.x }, lane.y, w, h);
    c.round(r, 14.0, fill);
    if let Some(border) = border {
        c.outline(r, 14.0, 1.0, fill, border);
    }
    // The words can be selected; the whole bubble takes the press.
    let inside = Rect::new(r.x + 12.0, r.y + 8.0, w - 24.0, words);
    let who = if b.mine { "Me" } else { "Them" };
    let ends = if long && ui.flag(open) { lines.len() } else if long { b.clamp } else { lines.len() };
    let frame = Rect::new(r.x, r.y, r.w, ends as f32 * 20.0 + 16.0 + if long { 22.0 } else { 0.0 });
    selectable_in(c, ui, id, Some(frame), inside, TEXT, ink, loog_render::Align::Start, b.text, Some(who));
    if long {
        let at = Rect::new(r.x + 12.0, r.y + r.h - 26.0, r.w - 24.0, 20.0);
        let expanded = ui.flag(open);
        let mut node = Node::new(open, Role::Button, if expanded { "Show less" } else { "Show more" }, at, Behaviour::Toggle);
        node.expanded = Some(expanded);
        let look = ui.add(node);
        label(c, ui, at, SMALL, ink.fade(0.75), if expanded { "Show less" } else { "Show more" });
        ring(c, ui, at, 4.0, look.ring);
    }
    let mut used = h;
    if !b.reactions.is_empty() {
        let mut x = if right { r.x + r.w - 46.0 * b.reactions.len() as f32 } else { r.x };
        for (i, &(emoji, count)) in b.reactions.iter().enumerate() {
            let item = part(id, 10 + i);
            let on = ui.flag(item);
            let strip = Rect::new(x - 46.0 * i as f32, r.y, 46.0 * b.reactions.len() as f32, r.h);
            let at = flip(ui, Rect::new(x, r.y + r.h + 2.0, 42.0, 22.0), strip);
            x += 46.0;
            let text = format!("{emoji} {}", count + u32::from(on));
            let mut node = Node::new(item, Role::Button, &format!("React {emoji}"), at, Behaviour::Toggle);
            (node.checked, node.value) = (Some(on), Some(text.clone()));
            let look = ui.add(node);
            let v = ui.ease(item, channel::VALUE, f32::from(u8::from(on)), MOVE);
            c.outline(at.inset(look.down), 11.0, 1.0, t.background.mix(t.muted, v.max(look.glow)), t.border);
            centered(c, at, SMALL, t.foreground, &text);
            ring(c, ui, at, 11.0, look.ring);
        }
        used += 26.0;
    }
    used
}

fn wrapped<'a>(c: &mut Canvas<'_>, text: &'a str, width: f32) -> Vec<&'a str> {
    let widths: std::collections::HashMap<char, f32> =
        text.chars().map(|ch| (ch, c.text_width(TEXT, ch.encode_utf8(&mut [0; 4])))).collect();
    loog_render::text::wrap(text, width + 0.5, |ch| widths.get(&ch).copied().unwrap_or(0.0))
        .into_iter()
        .map(|r| text[r].trim_end())
        .collect()
}

// ---- C61 Code Block -----------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Code<'a> {
    pub title: &'a str,
    pub source: &'a str,
    /// Number of the first line; 0 for none.
    pub first_line: usize,
    /// Lines to mark, from 1.
    pub highlight: &'a [usize],
    /// Lines beginning with + or - are tinted.
    pub diff: bool,
    /// Lines shown until expanded; 0 for all.
    pub most: usize,
}

/// Returns the height used. The copy button puts the source on the clipboard;
/// long lines scroll, or wrap when asked.
pub fn code_block(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, o: Code<'_>) -> f32 {
    let t = ui.theme;
    let (copy, wrap, more) = (part(id, 1), part(id, 2), part(id, 3));
    let copied = part(id, 4);
    if ui.fired(copy) {
        c.set_clipboard(o.source);
        ui.set_number(copied, ui.time as f32 + 1.0);
    }
    let since = ui.time - f64::from(ui.number(copied) - 1.0);
    let fresh = ui.number(copied) != 0.0 && since < 1.5;
    if fresh {
        c.animate_every(std::time::Duration::from_secs_f64((1.5 - since).max(0.05)));
    }
    let gutter = if o.first_line > 0 { 36.0 } else { 0.0 };
    let width = at.w - 24.0 - gutter;
    let wrapping = ui.flag(wrap);
    // Display lines with the source line each comes from.
    let mut lines: Vec<(usize, &str)> = Vec::new();
    for (n, line) in o.source.lines().enumerate() {
        if wrapping {
            lines.extend(c.font(Font::MONO, |c| wrapped(c, line, width)).into_iter().map(|piece| (n, piece)));
        } else {
            lines.push((n, line));
        }
    }
    let long = o.most > 0 && lines.len() > o.most;
    let open = ui.flag(more);
    let p = if long { ui.ease(more, channel::SIZE, f32::from(u8::from(open)), MOVE) } else { 1.0 };
    let count = if long { o.most as f32 + (lines.len() - o.most) as f32 * p } else { lines.len() as f32 };
    let shown = count.ceil() as usize;
    let tall = (count * 20.0).round();
    let h = 34.0 + tall + 12.0 + if long { 28.0 } else { 0.0 };
    let r = Rect::new(at.x, at.y, at.w, h);
    c.outline(r, t.radius, 1.0, t.card, t.border);
    // The block is as big as it is going to be; only what is drawn grows.
    let ends = if long && !open { o.most } else { lines.len() };
    let frame = Rect::new(r.x, r.y, r.w, 34.0 + ends as f32 * 20.0 + 12.0 + if long { 28.0 } else { 0.0 });
    ui.add(Node::new(id, Role::Group, o.title, frame, Behaviour::Still));
    c.fill(Rect::new(r.x, r.y + 33.0, r.w, 1.0), t.border);
    label(c, ui, Rect::new(r.x + 12.0, r.y, r.w - 200.0, 33.0), SMALL, t.muted_foreground, o.title);
    let style = ButtonStyle { size: Size::Xs, variant: Variant::Ghost, ..Default::default() };
    let copy_at = flip(ui, Rect::new(r.x + r.w - 72.0, r.y + 5.0, 64.0, 24.0), r);
    let look = ui.add(Node::new(copy, Role::Button, "Copy", copy_at, Behaviour::Press));
    forms::face(c, ui, copy_at, if fresh { "Copied" } else { "Copy" }, style, look);
    if fresh {
        ui.add(Node::new(part(id, 5), Role::Text, "Copied", copy_at, Behaviour::Still));
    }
    let wrap_at = flip(ui, Rect::new(r.x + r.w - 146.0, r.y + 5.0, 70.0, 24.0), r);
    let mut node = Node::new(wrap, Role::Button, "Wrap", wrap_at, Behaviour::Toggle);
    node.checked = Some(wrapping);
    let look = ui.add(node);
    let on = ui.ease(wrap, channel::VALUE, f32::from(u8::from(wrapping)), MOVE).max(look.glow);
    if on > 0.0 {
        c.round(wrap_at, 6.0, t.muted.fade(on));
    }
    centered(c, wrap_at, SMALL, t.foreground, "Wrap");
    ring(c, ui, wrap_at, 6.0, look.ring);

    let body = Rect::new(r.x + 1.0, r.y + 40.0, r.w - 2.0, tall);
    // Code reads left to right whatever the language of the interface.
    let longest = c.font(Font::MONO, |c| {
        if wrapping { 0.0 } else { o.source.lines().map(|l| c.text_width(SMALL, l)).fold(0.0, f32::max) }
    });
    let scroll_id = part(id, 6);
    let offset = ui.region_across(scroll_id, body, longest + gutter + 32.0);
    let look = ui.add(Node::new(scroll_id, Role::Group, "Code", body, Behaviour::Press));
    c.clip(body, |c| {
        for (row, &(n, line)) in lines.iter().take(shown).enumerate() {
            let y = body.y + row as f32 * 20.0;
            let across = Rect::new(body.x, y, body.w, 20.0);
            if o.highlight.contains(&(n + 1)) {
                c.fill(across, ui.accent(Color::rgb(0xf59e0b)).fade(0.18));
            }
            if o.diff && line.starts_with('+') {
                c.fill(across, ui.accent(Color::rgb(0x16a34a)).fade(0.18));
            }
            if o.diff && line.starts_with('-') {
                c.fill(across, ui.accent(Color::rgb(0xdc2626)).fade(0.18));
            }
            c.font(Font::MONO, |c| c.text(body.x + 11.0 + gutter - offset, y + 1.5, SMALL, t.foreground, line));
            if o.first_line > 0 {
                c.fill(Rect::new(body.x, y, gutter + 6.0, 20.0), t.card);
                if row == 0 || lines[row - 1].0 != n {
                    c.text(body.x + 8.0, y + 1.5, SMALL, t.muted_foreground, &(o.first_line + n).to_string());
                }
            }
        }
    });
    ring(c, ui, body, 4.0, look.ring);
    if long {
        let at = Rect::new(r.x + r.w * 0.5 - 60.0, r.y + r.h - 30.0, 120.0, 24.0);
        let text = if open { "Collapse code" } else { "Show all" };
        let mut node = Node::new(more, Role::Button, text, at, Behaviour::Toggle);
        node.expanded = Some(open);
        let look = ui.add(node);
        forms::face(c, ui, at, text, ButtonStyle { size: Size::Xs, variant: Variant::Outline, ..Default::default() }, look);
    }
    h
}

// ---- C62 Marker -----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Marker {
    Inline,
    /// Text between two rules.
    Separator,
    /// A row with a line under it.
    Bordered,
}

/// A line of status. With a press it is a button. Returns \`true\` when pressed.
#[allow(clippy::too_many_arguments)]
pub fn marker(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, kind: Marker, mark: Option<Icon>, busy: bool, pressable: bool) -> bool {
    let t = ui.theme;
    let fired = pressable && ui.fired(id);
    let behaviour = if pressable { Behaviour::Press } else { Behaviour::Still };
    let look = ui.add(Node::new(id, if pressable { Role::Button } else { Role::Text }, text, r, behaviour));
    let ink = t.muted_foreground.mix(t.foreground, look.glow);
    let extra = if mark.is_some() || busy { 20.0 } else { 0.0 };
    let w = c.text_width(SMALL, text) + extra;
    let x = match kind {
        Marker::Separator => r.x + (r.w - w) * 0.5,
        _ if ui.rtl => r.x + r.w - w,
        _ => r.x,
    };
    let (cx, cy) = (x + 7.0, r.y + r.h * 0.5);
    if busy {
        turning(c, ui, cx, cy, 6.0, ink);
    } else if let Some(mark) = mark {
        crate::icons::draw(c, mark, cx, cy, 14.0, ink);
    }
    let (tx, ty) = (x + extra, r.y + (r.h - 17.0) * 0.5);
    if busy {
        effects::shimmer(c, ui, id, tx, ty, SMALL, ink, text, Shimmer::default());
    } else {
        c.text(tx, ty, SMALL, ink, text);
    }
    if kind == Marker::Separator {
        c.fill(Rect::new(r.x, cy, (x - r.x - 10.0).max(0.0), 1.0), t.border);
        c.fill(Rect::new(x + w + 10.0, cy, (r.x + r.w - x - w - 10.0).max(0.0), 1.0), t.border);
    }
    if kind == Marker::Bordered {
        c.fill(Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0), t.border);
    }
    ring(c, ui, r, 4.0, look.ring);
    fired
}

// ---- C63 Message ------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Message<'a> {
    pub who: &'a str,
    pub when: &'a str,
    pub text: &'a str,
    pub mine: bool,
    /// Show who wrote it; follow-ups in a group leave it out.
    pub head: bool,
    /// Buttons under the bubble.
    pub actions: &'a [(&'a str, Icon)],
    pub status: &'a str,
}

/// Avatar, header, bubble and footer. Returns the height and the action pressed.
pub fn message(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, lane: Rect, m: Message<'_>) -> (f32, Option<usize>) {
    let t = ui.theme;
    let right = m.mine != ui.rtl;
    let inner = Rect::new(if right { lane.x } else { lane.x + 40.0 }, lane.y, lane.w - 40.0, lane.h);
    let mut y = lane.y;
    if m.head {
        let x = if right { lane.x + lane.w - 32.0 } else { lane.x };
        display::avatar(c, ui, part(id, 1), x, y, display::Avatar { name: m.who, image: None, size: 32.0, badge: false });
        let head = format!("{} · {}", m.who, m.when);
        let w = c.text_width(SMALL, &head);
        let at = if right { inner.x + inner.w - w } else { inner.x };
        c.text(at, y, SMALL, t.muted_foreground, &head);
        ui.add(Node::new(part(id, 2), Role::Text, &head, Rect::new(at, y, w, 18.0), Behaviour::Still));
        y += 20.0;
    }
    let tone = if m.mine { Tone::Default } else { Tone::Secondary };
    let b = Bubble { text: m.text, tone, mine: m.mine, reactions: &[], clamp: 0 };
    // \`bubble\` aligns by the reader's side itself.
    y += bubble(c, ui, id, Rect::new(inner.x, y, inner.w, lane.h), b) + 2.0;
    let mut pressed = None;
    let width = m.actions.len() as f32 * 28.0;
    let mut x = if right { inner.x + inner.w - width } else { inner.x };
    for (i, &(name, mark)) in m.actions.iter().enumerate() {
        let action = part(id, 20 + i);
        if ui.fired(action) {
            pressed = Some(i);
        }
        // In order from the leading edge of the strip.
        let strip = Rect::new(x - 28.0 * i as f32, y, width, 26.0);
        let at = flip(ui, Rect::new(x, y, 26.0, 26.0), strip);
        x += 28.0;
        let look = ui.add(Node::new(action, Role::Button, name, at, Behaviour::Press));
        if look.glow > 0.0 {
            c.round(at.inset(look.down), 6.0, t.muted.fade(look.glow));
        }
        icon(c, at, mark, 14.0, t.muted_foreground);
        ring(c, ui, at, 6.0, look.ring);
    }
    if !m.actions.is_empty() {
        y += 28.0;
    }
    if !m.status.is_empty() {
        let w = c.text_width(SMALL, m.status);
        let at = if right { inner.x + inner.w - w } else { inner.x };
        c.text(at, y, SMALL, t.muted_foreground, m.status);
        ui.add(Node::new(part(id, 3), Role::Text, m.status, Rect::new(at, y, w, 18.0), Behaviour::Still));
        y += 18.0;
    }
    (y - lane.y + 8.0, pressed)
}

// ---- C64 Message Scroller ------------------------------------------------------------

/// A transcript that stays at the newest message until scrolled away from, keeps
/// its place when older ones arrive above, and can jump to one. \`messages\` are
/// (number, from me, text); numbers stay with their message.
pub fn message_scroller(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, messages: &[(i32, bool, String)]) {
    let t = ui.theme;
    let (follow, latest, first) = (part(id, 1), part(id, 2), part(id, 3));
    let jump = part(id, 4);
    let mut heights: Vec<f32> = Vec::with_capacity(messages.len());
    for m in messages {
        let width = (c.text_width(TEXT, &m.2) + 24.0).min((r.w - 24.0) * 0.75) - 24.0;
        heights.push(wrapped(c, &m.2, width).len() as f32 * 20.0 + 24.0);
    }
    let content: f32 = heights.iter().sum::<f32>() + 8.0;
    let view = r.inset(1.0);
    let most = (content - view.h).max(0.0);
    ui.flag_or(follow, true);
    // Older messages went in above: move down by their height.
    let oldest = messages.first().map_or(0, |m| m.0);
    let known = ui.number_or(first, oldest as f32) as i32;
    if oldest < known {
        let added: f32 = heights.iter().zip(messages).take_while(|(_, m)| m.0 < known).map(|(h, _)| h).sum();
        ui.scroll(id).offset += added;
    }
    ui.set_number(first, oldest as f32);
    // Has the reader moved since the last frame?
    let now = ui.scroll(id).offset;
    let before = ui.number(latest);
    if now + 1.0 < before {
        ui.set_flag(follow, false);
    } else if now >= most - 1.0 {
        ui.set_flag(follow, true);
    }
    // Jumping back glides from where the reader was.
    let (glided, from) = (part(id, 6), part(id, 7));
    if ui.fired(jump) {
        ui.set_flag(follow, true);
        ui.set_number(from, now);
        let times = ui.number(glided) + 1.0;
        ui.set_number(glided, times);
    }
    // A requested message, its number plus one.
    let target = ui.number(part(id, 5)) as i32;
    if target != 0 {
        let top: f32 = heights.iter().zip(messages).take_while(|(_, m)| m.0 != target - 1).map(|(h, _)| h).sum();
        ui.scroll(id).offset = top.min(most);
        ui.set_flag(follow, top >= most);
        ui.set_number(part(id, 5), 0.0);
    } else if ui.flag(follow) {
        ui.scroll(id).offset = most;
    }
    c.outline(r, t.radius, 1.0, t.background, t.border);
    let offset = ui.region(id, view, content);
    ui.set_number(latest, offset);
    // A new message at the foot pushes the others up and rises into place.
    let newest = messages.last().map_or(0, |m| m.0);
    let (arrived, way) = ui.changed(part(id, 8), newest as f32, PANEL);
    let rising = if way > 0.0 { arrived } else { 1.0 };
    let back = ui.changed(part(id, 9), ui.number(glided), PANEL).0;
    let mut drawn = offset;
    if back < 1.0 {
        drawn = ui.number(from) + (offset - ui.number(from)) * back;
    } else if rising < 1.0 && ui.flag(follow) {
        drawn = (offset - heights.last().copied().unwrap_or(0.0) * (1.0 - rising)).max(0.0);
    }
    let look = ui.add(Node::new(id, Role::Group, "Messages", r, Behaviour::Press));
    // As shadcn's message scroller: only the end fades.
    let fade = ScrollFade::END.edges(drawn, content, view.h);
    ui.faded(c, view, false, fade, |ui, c| {
        let mut y = view.y + 8.0 - drawn;
        for (m, &h) in messages.iter().zip(&heights) {
            if y + h >= view.y && y <= view.y + view.h {
                let tone = if m.1 { Tone::Default } else { Tone::Secondary };
                let b = Bubble { text: &m.2, tone, mine: m.1, reactions: &[], clamp: 0 };
                let p = if m.0 == newest { rising } else { 1.0 };
                let item = part(id, 100 + m.0.rem_euclid(10_000) as usize);
                c.opacity(p, |c| {
                    bubble(c, ui, item, Rect::new(view.x + 12.0, y, view.w - 24.0, h), b);
                });
            }
            y += h;
        }
    });
    ring(c, ui, r, t.radius, look.ring);
    let away = offset < most - 1.0;
    let p = ui.fade(jump, channel::SHOW, away, MOVE);
    if p > 0.0 {
        let was = ui.ghost;
        ui.ghost |= !away;
        ui.arriving(c, p, 0.0, 10.0, |ui, c| {
            let at = Rect::new(r.x + r.w * 0.5 - 16.0, r.y + r.h - 40.0, 32.0, 32.0);
            let look = ui.add(Node::new(jump, Role::Button, "Scroll to the end", at, Behaviour::Press));
            let style = ButtonStyle { variant: Variant::Outline, icon: Some(Icon::ArrowDown), ..Default::default() };
            forms::face(c, ui, at, "", style, look);
        });
        ui.ghost = was;
    }
}

/// Asks the scroller to show message \`number\`.
pub fn scroll_to_message(ui: &mut Ui, scroller: Id, number: i32) {
    ui.set_number(part(scroller, 5), (number + 1) as f32);
}

// ---- C65 Questionnaire ------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Ask<'a> {
    One(&'a [&'a str]),
    Many(&'a [&'a str]),
    Text,
}

#[derive(Clone, Copy)]
pub struct Question<'a> {
    pub title: &'a str,
    pub ask: Ask<'a>,
    pub optional: bool,
}

/// The answer to question \`i\` as text, empty if none.
pub fn answer(ui: &Ui, id: Id, i: usize, q: &Question) -> String {
    let store = part(id, 100 + i);
    let n = ui.number(store) as u32;
    match q.ask {
        Ask::One(options) => n.checked_sub(1).and_then(|i| options.get(i as usize)).map_or(String::new(), |s| s.to_string()),
        Ask::Many(options) => {
            options.iter().enumerate().filter(|(i, _)| n & (1 << i) != 0).map(|(_, s)| *s).collect::<Vec<_>>().join(", ")
        }
        Ask::Text => ui.text(store).trim().to_string(),
    }
}

/// One question at a time, with progress, checking and number-key shortcuts.
/// Returns \`true\` once sent.
pub fn questionnaire(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, questions: &[Question<'_>]) -> bool {
    let t = ui.theme;
    let (step, missing, done) = (part(id, 1), part(id, 2), part(id, 3));
    let (back, skip, next, again) = (part(id, 4), part(id, 5), part(id, 6), part(id, 7));
    let mut at = (ui.number(step) as usize).min(questions.len() - 1);
    let mut arrived = false;
    if ui.fired(again) {
        ui.set_flag(done, false);
        at = 0;
        arrived = true;
    }
    if ui.fired(back) {
        at = at.saturating_sub(1);
        arrived = true;
    }
    if ui.fired(next) || ui.fired(skip) {
        let skipping = ui.fired(skip);
        let store = part(id, 100 + at);
        if skipping {
            ui.set_number(store, 0.0);
            ui.set_text(store, "");
        }
        if !skipping && !questions[at].optional && answer(ui, id, at, &questions[at]).is_empty() {
            ui.set_flag(missing, true);
            let first = match questions[at].ask {
                Ask::Text => store,
                _ => part(store, 0),
            };
            ui.set_focus(first);
        } else if at + 1 == questions.len() {
            ui.set_flag(done, true);
            ui.set_flag(missing, false);
        } else {
            at += 1;
            arrived = true;
            ui.set_flag(missing, false);
        }
    }
    ui.set_number(step, at as f32);
    c.outline(r, t.radius, 1.0, t.card, t.border);
    ui.add(Node::new(id, Role::Group, "Questionnaire", r, Behaviour::Still));
    let inner = r.inset(18.0);
    if ui.flag(done) {
        centered(c, Rect::new(inner.x, inner.y, inner.w, 30.0), 16.0, t.foreground, "Sent. Thank you.");
        for (i, q) in questions.iter().enumerate() {
            let text = format!("{}: {}", q.title, answer(ui, id, i, q));
            label(c, ui, Rect::new(inner.x, inner.y + 40.0 + i as f32 * 24.0, inner.w, 22.0), SMALL, t.muted_foreground, &text);
        }
        let style = ButtonStyle { size: Size::Sm, variant: Variant::Outline, ..Default::default() };
        button(c, ui, again, Rect::new(inner.x, inner.y + inner.h - 30.0, 90.0, 30.0), "Start over", style);
        return true;
    }
    let q = &questions[at];
    let progress = (at + 1) as f32 / questions.len() as f32 * 100.0;
    let name = format!("Question {} of {}", at + 1, questions.len());
    display::progress(c, ui, part(id, 8), Rect::new(inner.x, inner.y, inner.w, 30.0), &name, progress);
    let (p, way) = ui.changed(step, at as f32, PANEL);
    let way = if ui.rtl { -way } else { way };
    let store = part(id, 100 + at);
    ui.arriving(c, p, 36.0 * way, 0.0, |ui, c| question(c, ui, id, store, inner, q, missing, arrived));
    if ui.flag(missing) && !answer(ui, id, at, q).is_empty() {
        ui.set_flag(missing, false);
    }
    if ui.flag(missing) {
        let at = Rect::new(inner.x, inner.y + inner.h - 56.0, inner.w, 18.0);
        ui.add(Node::new(part(id, 10), Role::Text, "Answer this one first", at, Behaviour::Still));
        let p = ui.fade(part(id, 10), channel::SHOW, true, MOVE);
        ui.arriving(c, p, 0.0, -6.0, |ui, c| label(c, ui, at, SMALL, t.destructive, "Answer this one first"));
    }
    let y = inner.y + inner.h - 32.0;
    let style = ButtonStyle { size: Size::Sm, variant: Variant::Outline, ..Default::default() };
    button(c, ui, back, flip(ui, Rect::new(inner.x, y, 76.0, 30.0), inner), "Back", ButtonStyle { disabled: at == 0, ..style });
    if q.optional {
        button(c, ui, skip, flip(ui, Rect::new(inner.x + inner.w - 162.0, y, 76.0, 30.0), inner), "Skip", style);
    }
    let text = if at + 1 == questions.len() { "Submit" } else { "Next" };
    let primary = ButtonStyle { size: Size::Sm, ..Default::default() };
    button(c, ui, next, flip(ui, Rect::new(inner.x + inner.w - 76.0, y, 76.0, 30.0), inner), text, primary);
    false
}

/// The title and the ways to answer one question.
#[allow(clippy::too_many_arguments)]
fn question(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, store: Id, inner: Rect, q: &Question, missing: Id, arrived: bool) {
    let t = ui.theme;
    ui.add(Node::new(part(id, 9), Role::Group, q.title, Rect::new(inner.x, inner.y + 40.0, inner.w, 24.0), Behaviour::Still));
    let title = if q.optional { format!("{} (optional)", q.title) } else { q.title.to_string() };
    label(c, ui, Rect::new(inner.x, inner.y + 40.0, inner.w, 24.0), 16.0, t.foreground, &title);
    let options = match q.ask {
        Ask::One(o) | Ask::Many(o) => o,
        Ask::Text => &[],
    };
    for (i, &option) in options.iter().enumerate() {
        let item = part(store, i);
        let row = Rect::new(inner.x, inner.y + 72.0 + i as f32 * 30.0, inner.w, 26.0);
        let mask = ui.number(store) as u32;
        let (role, behaviour, on) = match q.ask {
            Ask::One(_) => (Role::Radio, Behaviour::Pick(store, i + 1), mask == i as u32 + 1),
            _ => (Role::Checkbox, Behaviour::Multi(store, i), mask & (1 << i) != 0),
        };
        let digit = char::from(b'1' + i.min(8) as u8);
        ui.shortcut(Key::Char(digit), false, item);
        let mut node = Node::new(item, role, option, row, behaviour);
        node.checked = Some(on);
        let look = ui.add(node);
        if look.glow > 0.0 {
            c.round(row, 6.0, t.muted.fade(look.glow));
        }
        let (mark, words) = lead(ui, row.inset(4.0), 18.0, 8.0);
        let shape = Rect::new(mark.x, mark.y + 1.0, 16.0, 16.0);
        let round = if role == Role::Radio { 8.0 } else { 4.0 };
        let v = ui.ease(item, channel::VALUE, f32::from(u8::from(on)), MOVE);
        c.outline(shape, round, 1.0, t.background.mix(t.primary, v), t.border.mix(t.primary, v));
        if v > 0.0 {
            c.opacity(v, |c| icon(c, shape, Icon::Check, 12.0 * (0.4 + 0.6 * v), t.primary_foreground));
        }
        label(c, ui, words, TEXT, t.foreground, option);
        let w = c.text_width(SMALL, &digit.to_string()) + 10.0;
        let cap = Rect::new(row.x + row.w - w - 4.0, row.y + 4.0, w, 18.0);
        forms::kbd(c, ui, flip(ui, cap, row), &digit.to_string());
        ring(c, ui, row, 6.0, look.ring);
    }
    if matches!(q.ask, Ask::Text) {
        let entry = Entry { name: q.title, placeholder: "Your answer…", invalid: ui.flag(missing), ..Default::default() };
        forms::textarea(c, ui, store, Rect::new(inner.x, inner.y + 72.0, inner.w, 70.0), entry);
        if arrived {
            ui.set_focus(store);
        }
    } else if arrived {
        ui.set_focus(part(store, 0));
    }
}

// ---- C66 Trace ------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Done,
    Running,
    Failed,
    Pending,
}

#[derive(Clone, Copy)]
pub struct Line<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub state: Step,
    /// What folds out under it.
    pub more: &'a [&'a str],
    /// Indented under the line above.
    pub depth: u8,
}

/// A list of steps. Lines with more are buttons that fold it out. A running
/// title shimmers. Returns the height used.
pub fn trace(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, lines: &[Line]) -> f32 {
    let t = ui.theme;
    let mut y = at.y;
    for (i, line) in lines.iter().enumerate() {
        let item = part(id, i);
        let folds = !line.more.is_empty();
        let open = folds && ui.flag(item);
        let p = if folds { ui.ease(item, channel::SIZE, f32::from(u8::from(open)), MOVE) } else { 0.0 };
        let indent = f32::from(line.depth) * 22.0;
        let r = flip(ui, Rect::new(at.x + indent, y, at.w - indent, 28.0), at);
        let mut node = if folds {
            Node::new(item, Role::Button, line.title, r, Behaviour::Toggle)
        } else {
            Node::new(item, Role::ListItem, line.title, r, Behaviour::Still)
        };
        node.expanded = folds.then_some(open);
        node.value = Some(match line.state {
            Step::Done => "Done".into(),
            Step::Running => "Running".into(),
            Step::Failed => "Failed".into(),
            Step::Pending => "Waiting".into(),
        });
        let look = ui.add(node);
        if folds && look.glow > 0.0 {
            c.round(r, 6.0, t.muted.fade(look.glow));
        }
        let (mark, words) = lead(ui, r.inset(4.0), 18.0, 8.0);
        let (mx, my) = mark.center();
        match line.state {
            Step::Done => crate::icons::draw(c, Icon::Check, mx, my, 14.0, ui.accent(Color::rgb(0x16a34a))),
            Step::Running => turning(c, ui, mx, my, 6.0, t.foreground),
            Step::Failed => crate::icons::draw(c, Icon::Close, mx, my, 14.0, t.destructive),
            Step::Pending => crate::icons::draw(c, Icon::Circle, mx, my, 12.0, t.muted_foreground),
        }
        // A running title is quieter, so that the shimmer shows on it in the
        // dark theme as well.
        let ink = match line.state {
            Step::Pending | Step::Running => t.muted_foreground,
            Step::Failed => t.destructive,
            _ => t.foreground,
        };
        if line.state == Step::Running {
            effects::label(c, ui, item, words, TEXT, ink, line.title, Shimmer::default());
        } else {
            label(c, ui, words, TEXT, ink, line.title);
        }
        let w = c.text_width(SMALL, line.detail);
        let detail = Rect::new(words.x + words.w - w - 20.0, words.y, w, words.h);
        label(c, ui, flip(ui, detail, words), SMALL, t.muted_foreground, line.detail);
        if folds {
            let chevron = flip(ui, Rect::new(words.x + words.w - 14.0, words.y, 14.0, words.h), words);
            chevron_at(c, chevron, 12.0, t.muted_foreground, p);
        }
        ring(c, ui, r, 6.0, look.ring);
        y += 30.0;
        if p > 0.0 {
            let all = 22.0 * line.more.len() as f32;
            let window = Ui::unfolded(Rect::new(at.x + indent, y, at.w - indent, all), p);
            c.clip(window, |c| {
                for (j, text) in line.more.iter().enumerate() {
                    let y = y + 22.0 * j as f32;
                    let r = flip(ui, Rect::new(at.x + indent + 30.0, y, at.w - indent - 30.0, 22.0), at);
                    c.opacity(p, |c| label(c, ui, r, SMALL, t.muted_foreground, text));
                    if open {
                        ui.add(Node::new(part(item, j), Role::Text, text, r, Behaviour::Still));
                    }
                }
            });
            y += (all * p).round();
        }
    }
    y - at.y
}
