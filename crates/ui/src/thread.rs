//! AI Elements a conversation is made of: the turns, the field under them, and
//! what hangs off a reply.

use crate::display::{virtual_list, Heights, List, Placed, Shape};
use crate::kit::{row_fill, line_top, Mark};
use crate::agent::{host, unfold};
use crate::chat::{self, Bubble, Tone};
use crate::core::{part, Behaviour, Id, Node, Ui};
use crate::display;
use crate::forms::{self, button, ButtonStyle, Entry, Size, Variant};
use crate::effects::ScrollFade;
use crate::icons::Icon;
use crate::kit::*;
use crate::motion::{channel, MOVE};
use crate::overlay::Side;
use crate::rich::{self, Style};
use crate::surfaces::{self, Menu};
use loog_render::desktop::Request;
use loog_render::{Canvas, Color, Rect, Role};
use std::time::Duration;

/// A small square button with an icon, named for the screen reader and by its
/// tooltip. `on` makes it a toggle. Returns `true` when pressed.
#[allow(clippy::too_many_arguments)]
fn mark_button(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, name: &'static str, mark: Icon, on: Option<bool>) -> bool {
    let t = ui.theme;
    let fired = ui.fired(id);
    let behaviour = if on.is_some() { Behaviour::Toggle } else { Behaviour::Press };
    let mut node = Node::new(id, Role::Button, name, at, behaviour);
    node.checked = on;
    let look = ui.add(node);
    let lit = look.glow.max(f32::from(u8::from(on == Some(true))));
    if lit > 0.0 {
        c.round(at.inset(look.down), 6.0, t.muted.fade(lit));
    }
    let ink = if on == Some(true) { t.foreground } else { t.muted_foreground };
    icon(c, at, mark, 14.0, ink);
    ring(c, ui, at, 6.0, look.ring);
    surfaces::tooltip(c, ui, id, at, Side::Bottom, name, "");
    fired
}

// ---- Message ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Retry,
    /// Put the text back in the field.
    Edit,
}

/// The person's turn: a bubble at their end, with a button to edit it. Returns
/// the height.
pub fn user_turn(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, text: &str) -> (f32, Option<Act>) {
    let b = Bubble { text, tone: Tone::Default, mine: true, reactions: &[], clamp: 0 };
    let h = chat::bubble(c, ui, id, Rect::new(at.x, at.y, at.w, 2000.0), b) + 2.0;
    let edit = part(id, 30);
    let spot = flip(ui, Rect::new(at.x + at.w - 26.0, at.y + h, 26.0, 26.0), at);
    let pressed = mark_button(c, ui, edit, spot, "Edit", Icon::Pencil, None);
    (h + 30.0, pressed.then_some(Act::Edit))
}

/// The actions under a reply: copy, two ratings, and another try.
pub fn reply_actions(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, text: &str) -> (f32, Option<Act>) {
    let (copy, good, bad, retry) = (part(id, 10), part(id, 11), part(id, 12), part(id, 13));
    let stamp = part(id, 14);
    if ui.fired(copy) {
        c.set_clipboard(text);
        ui.set_number(stamp, ui.time as f32 + 1.0);
    }
    let since = ui.time - f64::from(ui.number(stamp) - 1.0);
    let fresh = ui.number(stamp) != 0.0 && since < 2.0;
    if fresh {
        c.animate_every(Duration::from_secs_f64((2.0 - since).max(0.05)));
    }
    // One rating takes the other back.
    if ui.fired(good) {
        ui.set_flag(bad, false);
    }
    if ui.fired(bad) {
        ui.set_flag(good, false);
    }
    let spot = |ui: &Ui, i: f32| flip(ui, Rect::new(at.x + i * 28.0, at.y, 26.0, 26.0), at);
    let r = spot(ui, 0.0);
    mark_button(c, ui, copy, r, "Copy", if fresh { Icon::Check } else { Icon::Copy }, None);
    if fresh {
        ui.add(Node::new(part(id, 15), Role::Text, "Copied", r, Behaviour::Still));
    }
    let (r, on) = (spot(ui, 1.0), ui.flag(good));
    mark_button(c, ui, good, r, "Helpful", Icon::ThumbUp, Some(on));
    let (r, on) = (spot(ui, 2.0), ui.flag(bad));
    mark_button(c, ui, bad, r, "Not helpful", Icon::ThumbDown, Some(on));
    let r = spot(ui, 3.0);
    let again = mark_button(c, ui, retry, r, "Regenerate", Icon::Retry, None);
    (28.0, again.then_some(Act::Retry))
}

// ---- Checkpoint ----------------------------------------------------------------

/// A point to return to. Returns the height and whether to restore it.
pub fn checkpoint(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, text: &str) -> (f32, bool) {
    let t = ui.theme;
    let r = Rect::new(at.x, at.y, at.w, 30.0);
    let (mark, rest) = lead(ui, r, 16.0, 8.0);
    icon(c, mark, Icon::Restore, 14.0, t.muted_foreground);
    let wide = c.text_width(SMALL, text).min(rest.w - 110.0);
    let words = flip(ui, Rect::new(rest.x, r.y, wide, r.h), rest);
    label(c, ui, words, SMALL, t.muted_foreground, text);
    ui.add(Node::new(part(id, 1), Role::Text, text, words, Behaviour::Still));
    let line = flip(ui, Rect::new(rest.x + wide + 10.0, r.y + 15.0, (rest.w - wide - 116.0).max(0.0), 1.0), rest);
    c.fill(line, t.border);
    let spot = flip(ui, Rect::new(rest.x + rest.w - 96.0, r.y + 3.0, 96.0, 24.0), rest);
    let style = ButtonStyle { size: Size::Xs, variant: Variant::Ghost, ..Default::default() };
    let pressed = button(c, ui, id, spot, "Restore here", style);
    (30.0, pressed)
}

// ---- Suggestion --------------------------------------------------------------

/// A row of prompts to send with one press; it scrolls sideways when they do
/// not fit, fading the edge that has more. Returns the one pressed.
pub fn suggestions(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, prompts: &[&str]) -> (f32, Option<usize>) {
    let t = ui.theme;
    let style = ButtonStyle { size: Size::Sm, variant: Variant::Outline, ..Default::default() };
    let widths: Vec<f32> = prompts.iter().map(|p| forms::button_width(c, p, style)).collect();
    let content = widths.iter().map(|w| w + 8.0).sum::<f32>() - 8.0;
    let view = Rect::new(at.x - 4.0, at.y, at.w + 8.0, 38.0);
    let most = (content - at.w).max(0.0);
    let starts: Vec<f32> = (0..prompts.len()).map(|i| widths[..i].iter().map(|w| w + 8.0).sum()).collect();
    // The one the keyboard is on is brought into sight.
    if let Some(i) = (0..prompts.len()).find(|&i| ui.focused() == Some(part(id, i))) {
        if ui.number(part(id, 100)) != (i + 1) as f32 {
            ui.set_number(part(id, 100), (i + 1) as f32);
            ui.scroll(id).reveal(starts[i], starts[i] + widths[i], most + view.h, view.h);
        }
    }
    // A region measures against its height, so ask for that much more.
    let offset = ui.region(id, view, most + view.h);
    let mut pressed = None;
    ui.clipped(c, view, |ui, c| {
        for (i, prompt) in prompts.iter().enumerate() {
            let r = flip(ui, Rect::new(at.x + starts[i] - offset, at.y + 4.0, widths[i], 30.0), at);
            if button(c, ui, part(id, i), r, prompt, style) {
                pressed = Some(i);
            }
        }
    });
    let clear = t.background.fade(0.0);
    for (there, side) in [(offset > 0.5, 0.0), (offset < most - 0.5, 1.0)] {
        if there {
            let edge = flip(ui, Rect::new(at.x + side * (at.w - 28.0), at.y + 3.0, 28.0, 32.0), at);
            let leading = (side == 0.0) != ui.rtl;
            let (from, to) = if leading { (t.background, clear) } else { (clear, t.background) };
            c.gradient(edge, 0.0, from, to, 0.0);
        }
    }
    (38.0, pressed)
}

// ---- Context ------------------------------------------------------------------

/// How much of the model's window the conversation has used, with the numbers on
/// a card on hover. `x` is the leading edge. Returns the width.
pub fn context_meter(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, input: u32, output: u32, limit: u32) -> f32 {
    let t = ui.theme;
    let used = input + output;
    let share = used as f32 * 100.0 / limit.max(1) as f32;
    let text = format!("{share:.0}%");
    let w = c.text_width(SMALL, &text).ceil() + 34.0;
    let r = Rect::new(if ui.rtl { x - w } else { x }, y, w, 28.0);
    let look = ui.add(Node::new(id, Role::Button, &format!("Context used {text}"), r, Behaviour::Press));
    if look.glow > 0.0 {
        c.round(r, 6.0, t.muted.fade(look.glow));
    }
    let (mark, words) = lead(ui, r.inset(6.0), 14.0, 6.0);
    let (mx, my) = mark.center();
    c.stroke_path(&loog_render::Path::new().arc(mx, my, 6.0, 0.0, 360.0), 2.0, t.border);
    if share > 0.0 {
        let turn = 360.0 * (share / 100.0).min(1.0);
        c.stroke_path(&loog_render::Path::new().arc(mx, my, 6.0, -90.0, turn - 90.0), 2.0, t.foreground);
    }
    label(c, ui, words, SMALL, t.muted_foreground, &text);
    ring(c, ui, r, 6.0, look.ring);
    let amount = |n: u32| if n < 1000 { n.to_string() } else { format!("{:.1}K", n as f32 / 1000.0) };
    let total = format!("{} / {}", amount(used), amount(limit));
    let parts = format!("In {} · out {}", amount(input), amount(output));
    surfaces::hover_panel(c, ui, id, r, Side::Bottom, (240.0, 96.0), "Context used", move |ui, c, a| {
        let t = ui.theme;
        let line = |y: f32| Rect::new(a.x + 14.0, a.y + y, a.w - 28.0, 20.0);
        label(c, ui, line(10.0), TEXT, t.foreground, &format!("{share:.1}%"));
        let w = c.text_width(SMALL, &total);
        label(c, ui, flip(ui, Rect::new(a.x + a.w - 14.0 - w, a.y + 10.0, w, 20.0), line(10.0)), SMALL, t.muted_foreground, &total);
        display::progress(c, ui, part(id, 1), Rect::new(a.x + 14.0, a.y + 40.0, a.w - 28.0, 8.0), "Share used", share);
        label(c, ui, line(62.0), SMALL, t.muted_foreground, &parts);
        ui.add(Node::new(part(id, 2), Role::Text, &format!("Used {total}, {parts}"), line(62.0), Behaviour::Still));
    });
    w
}

// ---- File Tree -----------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct TreeEntry<'a> {
    pub name: &'a str,
    /// A folder has these; a file has none.
    pub inside: Option<&'a [TreeEntry<'a>]>,
}

#[allow(clippy::too_many_arguments)]
fn branch(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    at: Rect,
    y: f32,
    depth: f32,
    path: &str,
    entries: &[TreeEntry<'_>],
    chosen: &str,
    picked: &mut Option<String>,
) -> f32 {
    let t = ui.theme;
    let mut used = 0.0;
    for entry in entries {
        let full = if path.is_empty() { entry.name.to_string() } else { format!("{path}/{}", entry.name) };
        let item = crate::core::id(&full) ^ id;
        let r = flip(ui, Rect::new(at.x + depth * 16.0, y + used, at.w - depth * 16.0, 26.0), at);
        let folder = entry.inside.is_some();
        // A folder's flag says that it was closed: they start open.
        let closed = ui.flag(item);
        if !folder && ui.fired(item) {
            *picked = Some(full.clone());
        }
        let behaviour = if folder { Behaviour::Toggle } else { Behaviour::Press };
        let mut node = Node::new(item, Role::Button, entry.name, r, behaviour);
        node.expanded = folder.then_some(!closed);
        node.selected = !folder && chosen == full;
        let look = ui.add(node);
        row_fill(c, ui, r, 6.0, look, (!folder && chosen == full).then_some(Mark::Current));
        let (turn, rest) = lead(ui, r.inset(4.0), 12.0, 4.0);
        let (mark, words) = lead(ui, rest, 14.0, 6.0);
        let p = if folder { ui.ease(item, channel::SIZE, f32::from(u8::from(!closed)), MOVE) } else { 0.0 };
        if folder {
            chevron(c, turn, 12.0, t.muted_foreground, p);
        }
        icon(c, mark, if folder { Icon::Folder } else { Icon::File }, 14.0, t.muted_foreground);
        label(c, ui, words, TEXT, t.foreground, entry.name);
        ring(c, ui, r, 6.0, look.ring);
        used += 26.0;
        if let Some(inside) = entry.inside {
            let area = Rect::new(at.x, y + used, at.w, at.h);
            used += unfold(c, ui, item, area, !closed, p, |ui, c, a| {
                branch(c, ui, id, at, a.y, depth + 1.0, &full, inside, chosen, picked)
            });
        }
    }
    used
}

/// Files as a folder tree. Returns the height; `text(part(id, 1))` is the path
/// of the file last pressed.
pub fn file_tree(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, entries: &[TreeEntry<'_>]) -> f32 {
    let chosen = ui.text(part(id, 1)).to_string();
    let mut picked = None;
    let h = branch(c, ui, id, at, at.y, 0.0, "", entries, &chosen, &mut picked);
    if let Some(path) = picked {
        ui.set_text(part(id, 1), &path);
        c.animate();
    }
    h
}

// ---- Inline Citation -------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Piece<'a> {
    Words(&'a str),
    Source { title: &'a str, url: &'a str, quote: &'a str },
}

/// A sentence with its sources in it, each a chip that shows a card on hover and
/// opens the page on a press. Returns the height.
pub fn cited(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, pieces: &[Piece<'_>]) -> f32 {
    let t = ui.theme;
    let mut spans = Vec::new();
    let mut plain = String::new();
    for (i, piece) in pieces.iter().enumerate() {
        match *piece {
            Piece::Words(words) => {
                spans.push((words, Style::Plain));
                plain.push_str(words);
            }
            Piece::Source { url, .. } => spans.push((host(url), Style::Chip(i))),
        }
    }
    let (h, chips) = rich::flow(c, ui, at.x, at.y, at.w, TEXT, t.foreground, &spans);
    ui.add(Node::new(part(id, 0), Role::Text, &plain, Rect::new(at.x, at.y, at.w, h), Behaviour::Still));
    for (i, r) in chips {
        let Piece::Source { title, url, quote } = pieces[i] else { continue };
        let item = part(id, 10 + i);
        if ui.fired(item) {
            c.request(Request::OpenLink(url.to_string()));
        }
        let mut node = Node::new(item, Role::Link, &format!("Source: {title}"), r, Behaviour::Press);
        node.value = Some(url.to_string());
        let look = ui.add(node);
        if look.glow > 0.0 {
            c.outline(r, r.h * 0.5, 1.0, Color::TRANSPARENT, t.foreground.fade(look.glow));
        }
        ring(c, ui, r, r.h * 0.5, look.ring);
        let (title, address, quote) = (title.to_string(), url.to_string(), quote.to_string());
        surfaces::hover_panel(c, ui, item, r, Side::Bottom, (300.0, 112.0), "Source", move |ui, c, a| {
            let t = ui.theme;
            let line = |y: f32, h: f32| Rect::new(a.x + 14.0, a.y + y, a.w - 28.0, h);
            label(c, ui, line(10.0, 20.0), TEXT, t.foreground, &title);
            label(c, ui, line(32.0, 18.0), SMALL, t.muted_foreground, &address);
            c.paragraph(line(56.0, 48.0), SMALL, t.foreground, Default::default(), &quote);
            ui.add(Node::new(part(item, 1), Role::Text, &format!("{title}: {quote}"), line(56.0, 48.0), Behaviour::Still));
        });
    }
    h
}

// ---- Model Selector, Prompt Input ----------------------------------------------

/// What the radio items of `menu` have chosen.
fn chosen<'a>(ui: &Ui, menu: &[Menu<'a>]) -> &'a str {
    let mut first = "";
    for item in menu {
        if let Menu::Radio(text, group, value) = *item {
            if ui.number(crate::core::id(group)) as usize == value {
                return text;
            }
            if first.is_empty() {
                first = text;
            }
        }
    }
    first
}

fn picker(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, name: &str, menu: &[Menu<'_>]) -> f32 {
    let t = ui.theme;
    let text = chosen(ui, menu);
    let w = c.text_width(SMALL, text).ceil() + 30.0;
    let r = Rect::new(if ui.rtl { x - w } else { x }, y, w, 28.0);
    let popup = part(id, 100);
    let mut node = Node::new(id, Role::Button, &format!("{name}: {text}"), r, Behaviour::Open(popup));
    node.expanded = Some(ui.is_open(popup));
    let look = ui.add(node);
    if look.glow > 0.0 {
        c.round(r, 6.0, t.muted.fade(look.glow));
    }
    let (words, side) = lead(ui, r.inset(6.0), w - 30.0, 4.0);
    label(c, ui, words, SMALL, t.foreground, text);
    icon(c, side, Icon::ChevronDown, 12.0, t.muted_foreground);
    ring(c, ui, r, 6.0, look.ring);
    if ui.showing(popup) {
        surfaces::menu_at(ui, popup, r, menu);
    }
    w
}

/// Two menus, the model and how hard it thinks, from the leading edge `x`.
/// Each menu is radio items. Returns the width.
#[allow(clippy::too_many_arguments)]
pub fn model_selector(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    x: f32,
    y: f32,
    models: &[Menu<'_>],
    efforts: &[Menu<'_>],
) -> f32 {
    let along = |ui: &Ui, from: f32| if ui.rtl { x - from } else { x + from };
    let first = picker(c, ui, part(id, 1), x, y, "Model", models);
    let at = along(ui, first + 4.0);
    let second = picker(c, ui, part(id, 2), at, y, "Effort", efforts);
    first + 4.0 + second
}

#[derive(Clone, PartialEq, Debug)]
pub enum PromptAct {
    Send(String),
    Stop,
    Attach,
    Remove(usize),
}

#[derive(Clone, Copy)]
pub struct Prompt<'a> {
    pub placeholder: &'a str,
    pub files: &'a [&'a str],
    /// A reply is arriving: the send button stops it.
    pub busy: bool,
    pub models: &'a [Menu<'a>],
    pub efforts: &'a [Menu<'a>],
}

/// The field of the prompt, for putting text back into it.
pub fn draft(id: Id) -> Id {
    part(id, 0)
}

/// The height the prompt will take at width `w`.
pub fn prompt_height(c: &mut Canvas<'_>, ui: &Ui, id: Id, w: f32, files: usize) -> f32 {
    let text = ui.text(draft(id));
    let widths: std::collections::HashMap<char, f32> =
        text.chars().map(|ch| (ch, c.text_width(TEXT, ch.encode_utf8(&mut [0; 4])))).collect();
    let lines = loog_render::text::wrap(text, w - 24.0, |ch| widths.get(&ch).copied().unwrap_or(0.0)).len().clamp(1, 5);
    lines as f32 * 20.0 + 58.0 + if files > 0 { 36.0 } else { 0.0 }
}

/// A message field with its attachments, model menus and send button. Enter
/// sends and Shift+Enter adds a line. Returns the height and what was asked.
pub fn prompt_input(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, o: Prompt<'_>) -> (f32, Option<PromptAct>) {
    let t = ui.theme;
    let (field, attach, send) = (draft(id), part(id, 1), part(id, 2));
    let mut act = None;
    if (ui.fired(field) || ui.fired(send)) && !o.busy {
        let text = ui.text(field).trim().to_string();
        if !text.is_empty() || !o.files.is_empty() {
            ui.set_text(field, "");
            act = Some(PromptAct::Send(text));
        }
    } else if ui.fired(send) {
        act = Some(PromptAct::Stop);
    }
    let h = prompt_height(c, ui, id, at.w, o.files.len());
    let r = Rect::new(at.x, at.y, at.w, h);
    let entry = Entry { name: "Message", placeholder: o.placeholder, multiline: true, submit: true, ..Default::default() };
    let focused = ui.focused() == Some(field);
    forms::field_frame(c, ui, field, r, entry, focused);
    let mut y = r.y + 8.0;
    if !o.files.is_empty() {
        let mut pen = 10.0;
        for (i, name) in o.files.iter().enumerate() {
            let wide = c.text_width(SMALL, name).ceil().min(160.0) + 52.0;
            let chip = flip(ui, Rect::new(r.x + pen, y, wide, 28.0), r);
            c.outline(chip, 6.0, 1.0, t.card, t.border);
            let (mark, rest) = lead(ui, chip.inset(6.0), 14.0, 6.0);
            let (words, close) = lead(ui, rest, rest.w - 20.0, 4.0);
            icon(c, mark, Icon::File, 12.0, t.muted_foreground);
            label(c, ui, words, SMALL, t.foreground, name);
            ui.add(Node::new(part(id, 200 + i), Role::Text, name, words, Behaviour::Still));
            let remove = part(id, 100 + i);
            if ui.fired(remove) {
                act = Some(PromptAct::Remove(i));
            }
            let spot = Rect::new(close.x, chip.y + 5.0, 18.0, 18.0);
            let look = ui.add(Node::new(remove, Role::Button, &format!("Remove {name}"), spot, Behaviour::Press));
            if look.glow > 0.0 {
                c.round(spot, 4.0, t.muted.fade(look.glow));
            }
            icon(c, spot, Icon::Close, 10.0, t.muted_foreground);
            ring(c, ui, spot, 4.0, look.ring);
            pen += wide + 6.0;
        }
        y += 36.0;
    }
    let bottom = r.y + h - 36.0;
    forms::editable(c, ui, field, Rect::new(r.x + 12.0, y, r.w - 24.0, bottom - y - 2.0), entry, Vec::new());
    let clip_at = flip(ui, Rect::new(r.x + 8.0, bottom, 28.0, 28.0), r);
    if mark_button(c, ui, attach, clip_at, "Attach files", Icon::Paperclip, None) {
        act = Some(PromptAct::Attach);
    }
    let from = if ui.rtl { r.x + r.w - 40.0 } else { r.x + 40.0 };
    model_selector(c, ui, part(id, 3), from, bottom, o.models, o.efforts);
    let go = flip(ui, Rect::new(r.x + r.w - 40.0, bottom - 2.0, 32.0, 30.0), r);
    let idle = !o.busy && ui.text(field).trim().is_empty() && o.files.is_empty();
    let mut node = Node::new(send, Role::Button, if o.busy { "Stop" } else { "Send" }, go, Behaviour::Press);
    node.disabled = idle;
    let look = ui.add(node);
    let style = ButtonStyle { disabled: idle, icon: (!o.busy).then_some(Icon::ArrowUp), ..Default::default() };
    forms::face(c, ui, go, "", style, look);
    if o.busy {
        let (x, y) = go.center();
        c.round(Rect::new(x - 5.0, y - 5.0, 10.0, 10.0), 2.0, t.primary_foreground);
    }
    (h, act)
}

// ---- Chat ---------------------------------------------------------------------

/// A conversation that follows the reply while the person stays at its live
/// edge. `draw` is handed where to start and how wide to be, and says how tall
/// the turns are and how far down the turn to settle at the top is, or 0.
pub fn thread(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    at: Rect,
    draw: impl FnOnce(&mut Ui, &mut Canvas<'_>, f32, f32, f32) -> (f32, f32),
) {
    let t = ui.theme;
    let (follow, latest, tall, anchor, jump) = (part(id, 1), part(id, 2), part(id, 3), part(id, 4), part(id, 5));
    let view = at.inset(1.0);
    let content = (ui.number(tall) + 16.0).max(ui.number(anchor) + view.h);
    let most = (content - view.h).max(0.0);
    ui.flag_or(follow, true);
    // Has the reader moved since the last frame?
    let now = ui.scroll(id).offset;
    if now + 1.0 < ui.number(latest) {
        ui.set_flag(follow, false);
    } else if now >= most - 1.0 {
        ui.set_flag(follow, true);
    }
    if ui.fired(jump) {
        ui.set_flag(follow, true);
    }
    if ui.flag(follow) {
        ui.scroll(id).offset = most;
    }
    c.outline(at, t.radius, 1.0, t.background, t.border);
    let offset = ui.region(id, view, content);
    ui.set_number(latest, offset);
    let look = ui.add(Node::new(id, Role::Group, "Conversation", at, Behaviour::Press));
    ui.sought = None;
    let mut measured = (0.0, 0.0);
    let fade = ScrollFade::END.edges(offset, content, view.h);
    ui.faded(c, view, false, fade, |ui, c| measured = draw(ui, c, view.x + 12.0, view.y + 8.0 - offset, view.w - 24.0));
    if (ui.number(tall), ui.number(anchor)) != measured {
        ui.set_number(tall, measured.0);
        ui.set_number(anchor, measured.1);
        c.animate();
    }
    // Bring what the keyboard is on into sight.
    if let Some(r) = ui.sought.take() {
        if r.y < view.y || r.y + r.h > view.y + view.h {
            let from = r.y - view.y + offset;
            if ui.scroll(id).reveal(from - 8.0, from + r.h + 8.0, content, view.h) {
                let moved = ui.scroll(id).offset;
                ui.set_number(latest, moved);
                ui.set_flag(follow, false);
                c.animate();
            }
        }
    }
    ring(c, ui, at, t.radius, look.ring);
    let away = offset < most - 1.0;
    let p = ui.fade(jump, channel::SHOW, away, MOVE);
    if p > 0.0 {
        let was = ui.ghost;
        ui.ghost |= !away;
        ui.arriving(c, p, 0.0, 10.0, |ui, c| {
            let r = Rect::new(at.x + at.w * 0.5 - 16.0, at.y + at.h - 40.0, 32.0, 32.0);
            let look = ui.add(Node::new(jump, Role::Button, "Scroll to the end", r, Behaviour::Press));
            let style = ButtonStyle { variant: Variant::Outline, icon: Some(Icon::ArrowDown), ..Default::default() };
            forms::face(c, ui, r, "", style, look);
        });
        ui.ghost = was;
    }
}

// ---- a tree given row by row ---------------------------------------------------

pub struct Branch<'a> {
    pub depth: usize,
    pub name: &'a str,
    pub color: Color,
    /// A letter at the end of the row.
    pub letter: Option<(&'a str, Color)>,
    /// Room left before the name for more than one mark of the caller's.
    pub lead: f32,
    /// Said faintly after the name, as far as there is room.
    pub detail: &'a str,
}

/// The lines of a tree's row: one under each of the `levels` it is inside, a
/// `step` apart, in the colour `guide` gives it.
pub fn guides(c: &mut Canvas<'_>, row: Rect, levels: usize, step: f32, guide: impl Fn(usize) -> Option<Color>) {
    for level in 0..levels {
        if let Some(color) = guide(level) {
            c.fill(Rect::new(row.x + 14.0 + level as f32 * step, row.y, 1.0, row.h), color);
        }
    }
}

/// A tree given as its rows from the top, unfolded ones already listed. `icon`
/// draws what stands before a name, centred on the point.
#[allow(clippy::too_many_arguments)]
pub fn tree_rows<'a>(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    name: Id,
    area: Rect,
    height: f32,
    count: usize,
    scroll: &mut f32,
    mark: impl Fn(usize) -> Option<Mark>,
    branch: impl Fn(usize) -> Branch<'a>,
    icon: impl FnMut(&mut Canvas<'_>, &mut Ui, usize, f32, f32),
) -> Vec<Placed> {
    let border = ui.theme.border;
    tree_rows_guided(c, ui, name, area, height, count, scroll, mark, branch, icon, |_, _| Some(border))
}

/// [`tree_rows`] with its guides chosen by the caller: `guide` gives the colour
/// of the one at a level beside a row, or `None` to leave it out.
#[allow(clippy::too_many_arguments)]
pub fn tree_rows_guided<'a>(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    name: Id,
    area: Rect,
    height: f32,
    count: usize,
    scroll: &mut f32,
    mark: impl Fn(usize) -> Option<Mark>,
    branch: impl Fn(usize) -> Branch<'a>,
    mut icon: impl FnMut(&mut Canvas<'_>, &mut Ui, usize, f32, f32),
    guide: impl Fn(usize, usize) -> Option<Color>,
) -> Vec<Placed> {
    let o = List { area, rows: Heights::Even(count, height), shape: Shape::Edge, scrollbar: false };
    virtual_list(c, ui, name, o, scroll, mark, |c, ui, row| {
        let t = ui.theme;
        let (r, one) = (row.at, branch(row.index));
        guides(c, r, one.depth + 1, 12.0, |level| guide(row.index, level));
        let x = r.x + 18.0 + one.depth as f32 * 12.0;
        icon(c, ui, row.index, x + 8.0, r.y + r.h * 0.5);
        if let Some((letter, tint)) = one.letter {
            c.text(r.x + r.w - 18.0, line_top(r, 11.0), 11.0, tint, letter);
        }
        let from = x + 20.0 + one.lead;
        let room = r.x + r.w - from - 22.0;
        c.text_fit(from, line_top(r, t.text), room, t.text, one.color, one.name);
        let used = c.text_width(t.text, one.name) + 8.0;
        if !one.detail.is_empty() && room - used > 16.0 {
            let faint = t.muted_foreground.fade(0.7);
            c.text_fit(from + used, line_top(r, t.text), room - used, t.text, faint, one.detail);
        }
    })
}

