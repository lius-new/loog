//! Overlays and navigation: C20 to C36.

use std::rc::Rc;
use crate::kit::{cross, framed, hot, row_fill, line_top, place_id, Mark};
use loog_render::Font;
use crate::core::{Look, part, Behaviour, Id, Node, Ui};
use crate::forms::{self, button, ButtonStyle, Entry, Size, Variant};
use crate::icons::Icon;
use crate::kit::*;
use crate::motion::{channel, MOVE, PANEL};
use crate::overlay::{place, Side};
use loog_render::{Canvas, Color, EdgeFade, Key, Rect, Role};
use crate::effects::ScrollFade;
use crate::theme::Theme;

/// How fast a tab stands aside for one dragged past it.
const ASIDE: f32 = 0.12;

// ---- menus: C23, C26, C28 -----------------------------------------------------

#[derive(Clone, Copy)]
pub enum Menu<'a> {
    /// Label and the shortcut shown beside it.
    Item(&'a str, &'a str),
    Danger(&'a str),
    Disabled(&'a str),
    /// Label and the flag it turns on and off.
    Check(&'a str, &'a str),
    /// Label, the number it sets and its value.
    Radio(&'a str, &'a str, usize),
    Sub(&'a str, &'a [Menu<'a>]),
    Label(&'a str),
    Separator,
}

/// A [`Menu`] that the panel, drawn after the frame's other work, can keep.
enum Row {
    Item(String, String),
    Danger(String),
    Disabled(String),
    Check(String, String),
    Radio(String, String, usize),
    Sub(String, Rc<[Row]>),
    Label(String),
    Separator,
}

fn rows_of(items: &[Menu<'_>]) -> Rc<[Row]> {
    items
        .iter()
        .map(|item| match *item {
            Menu::Item(text, hint) => Row::Item(text.into(), hint.into()),
            Menu::Danger(text) => Row::Danger(text.into()),
            Menu::Disabled(text) => Row::Disabled(text.into()),
            Menu::Check(text, flag) => Row::Check(text.into(), flag.into()),
            Menu::Radio(text, number, value) => Row::Radio(text.into(), number.into(), value),
            Menu::Sub(text, children) => Row::Sub(text.into(), rows_of(children)),
            Menu::Label(text) => Row::Label(text.into()),
            Menu::Separator => Row::Separator,
        })
        .collect()
}

fn menu_height(separators: impl Iterator<Item = bool>) -> f32 {
    separators.map(|separator| if separator { 9.0 } else { 30.0 }).sum::<f32>() + 8.0
}

fn height_of(items: &[Menu<'_>]) -> f32 {
    menu_height(items.iter().map(|i| matches!(i, Menu::Separator)))
}

fn rows_height(rows: &[Row]) -> f32 {
    menu_height(rows.iter().map(|i| matches!(i, Row::Separator)))
}

/// Draws the menu `popup` at `at`. The label of the chosen item is stored as
/// the text of `root`, and choosing closes `root` with all its submenus.
/// \`beside\` adds keys to every item, to move on to a neighbouring menu.
fn menu_panel(ui: &mut Ui, popup: Id, root: Id, at: Rect, items: Rc<[Row]>, beside_keys: Vec<(Key, Id)>) {
    ui.popup(popup, at, move |ui, c| {
        backing(c, ui, popup, at);
        let t = ui.theme;
        let mut y = at.y + 4.0;
        for (i, item) in items.iter().enumerate() {
            if let Row::Separator = item {
                c.fill(Rect::new(at.x + 4.0, y + 4.0, at.w - 8.0, 1.0), t.border);
                y += 9.0;
                continue;
            }
            let r = Rect::new(at.x + 4.0, y, at.w - 8.0, 30.0);
            y += 30.0;
            let (text, hint, behaviour, checked, disabled, danger) = match item {
                Row::Label(text) => {
                    label(c, ui, r.inset(6.0), SMALL, t.muted_foreground, text);
                    continue;
                }
                Row::Item(text, hint) => (text.as_str(), hint.as_str(), Behaviour::Press, None, false, false),
                Row::Danger(text) => (text.as_str(), "", Behaviour::Press, None, false, true),
                Row::Disabled(text) => (text.as_str(), "", Behaviour::Press, None, true, false),
                Row::Check(text, flag) => {
                    let flag = crate::core::id(flag);
                    (text.as_str(), "", Behaviour::Press, Some(ui.flag(flag)), false, false)
                }
                Row::Radio(text, number, value) => {
                    let value = *value;
                    let number = crate::core::id(number);
                    let on = ui.number(number) as usize == value;
                    (text.as_str(), "", Behaviour::Pick(number, value), Some(on), false, false)
                }
                Row::Sub(text, _) => (text.as_str(), "", Behaviour::Open(part(popup, 500 + i)), None, false, false),
                Row::Separator => continue,
            };
            let item_id = match item {
                Row::Check(_, flag) => crate::core::id(flag),
                _ => part(popup, 600 + i),
            };
            let behaviour = if matches!(item, Row::Check(..)) { Behaviour::Toggle } else { behaviour };
            let role = Role::MenuItem;
            let mut node = Node::new(item_id, role, text, r, behaviour);
            (node.checked, node.disabled) = (checked, disabled);
            node.keys = beside_keys.clone();
            if popup != root {
                node.left_closes = Some(popup);
                node.keys.retain(|k| k.0 != Key::Left);
            }
            let sub = matches!(item, Row::Sub(..)).then(|| part(popup, 500 + i));
            if let Some(sub) = sub {
                node.keys.retain(|k| k.0 != Key::Right);
                node.keys.push((Key::Right, item_id));
                node.expanded = Some(ui.is_open(sub));
            } else {
                node.closes = Some(root);
            }
            node.records = sub.is_none().then(|| part(root, 2));
            let look = ui.add(node);
            let strength = if look.focused { 1.0 } else { look.glow };
            if strength > 0.0 && !disabled {
                c.round(r, 6.0, t.muted.fade(strength));
            }
            let ink = if danger { t.destructive } else { t.foreground };
            let (mark, rest) = lead(ui, r.inset(6.0), 16.0, 6.0);
            c.opacity(if disabled { 0.45 } else { 1.0 }, |c| {
                if checked == Some(true) {
                    let which = if matches!(item, Row::Radio(..)) { Icon::Circle } else { Icon::Check };
                    icon(c, mark, which, 12.0, t.foreground);
                }
                label(c, ui, rest, TEXT, ink, text);
                if !hint.is_empty() {
                    let w = c.text_width(SMALL, hint);
                    let x = if ui.rtl { r.x + 6.0 } else { r.x + r.w - w - 6.0 };
                    c.text(x, r.y + 6.0, SMALL, t.muted_foreground, hint);
                }
            });
            if let Row::Sub(_, children) = item {
                let chevron = Rect::new(if ui.rtl { r.x + 2.0 } else { r.x + r.w - 18.0 }, r.y, 16.0, r.h);
                icon(c, chevron, if ui.rtl { Icon::ChevronLeft } else { Icon::ChevronRight }, 14.0, t.muted_foreground);
                let sub = part(popup, 500 + i);
                if look.hover && ui.moved() && !ui.is_open(sub) {
                    ui.open(sub);
                    c.animate();
                }
                if ui.showing(sub) {
                    let size = (190.0, rows_height(children));
                    let side = if ui.rtl { Side::Left } else { Side::Right };
                    let (area, _) = place(r, size, ui.screen, side, 2.0);
                    menu_panel(ui, sub, root, area, children.clone(), Vec::new());
                }
            } else if look.hover && ui.moved() {
                // Moving on to another item folds an open submenu away.
                for (j, other) in items.iter().enumerate() {
                    if matches!(other, Row::Sub(..)) && ui.is_open(part(popup, 500 + j)) {
                        ui.close(part(popup, 500 + j));
                        c.animate();
                    }
                }
            }
        }
    });
}

/// Draws the open menu `popup` under `anchor`, for a button the caller drew.
pub fn menu_at(ui: &mut Ui, popup: Id, anchor: Rect, items: &[Menu<'_>]) {
    let area = beside(ui, anchor, (200.0, height_of(items)), Side::Bottom);
    menu_panel(ui, popup, popup, area, rows_of(items), Vec::new());
}

/// What was last chosen in the menu of `popup`.
pub fn last_choice(ui: &Ui, popup: Id) -> &str {
    ui.text(part(popup, 2))
}

/// C26: a button with a menu under it. Its popup is `part(id, 100)`.
pub fn dropdown(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, style: ButtonStyle, items: &[Menu<'_>]) {
    let popup = part(id, 100);
    let mut node = Node::new(id, Role::Button, text, r, Behaviour::Open(popup));
    node.expanded = Some(ui.is_open(popup));
    let look = ui.add(node);
    forms::face(c, ui, r, text, style, look);
    if ui.showing(popup) {
        let area = beside(ui, r, (220.0, height_of(items)), Side::Bottom);
        menu_panel(ui, popup, popup, area, rows_of(items), Vec::new());
    }
}

/// C23: an area whose secondary press opens a menu there.
pub fn context_menu(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, items: &[Menu<'_>]) {
    let popup = part(id, 100);
    let t = ui.theme;
    let mut node = Node::new(id, Role::Group, text, r, Behaviour::Press);
    node.context = Some(popup);
    let look = ui.add(node);
    c.dashed(r, t.radius, 1.0, 5.0, 4.0, 0.0, &loog_render::Paint::Solid(t.border));
    centered(c, r, TEXT, t.muted_foreground, text);
    ring(c, ui, r, t.radius, look.ring);
    if ui.showing(popup) {
        let (x, y) = ui.context_point(popup);
        let size = (220.0, height_of(items));
        let (area, _) = place(Rect::new(x, y, 0.0, 0.0), size, ui.screen, Side::Bottom, 0.0);
        menu_panel(ui, popup, popup, area, rows_of(items), Vec::new());
    }
}

/// C28: several menus side by side; left and right move between them.
pub fn menubar(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, menus: &[(&str, &[Menu<'_>])]) {
    let t = ui.theme;
    let count = menus.len();
    let triggers: Vec<Id> = (0..count).map(|i| part(id, i)).collect();
    let popups: Vec<Id> = triggers.iter().map(|&i| part(i, 100)).collect();
    // Only one is open: the one just asked for.
    if let Some(wanted) = (0..count).find(|&i| ui.fired(triggers[i])) {
        if ui.is_open(popups[wanted]) {
            (0..count).for_each(|i| ui.close(popups[i]));
            ui.set_focus(triggers[wanted]);
            ui.open(popups[wanted]);
        }
    }
    let widths: Vec<f32> = menus.iter().map(|m| c.text_width(TEXT, m.0) + 24.0).collect();
    let bar = flip(ui, Rect::new(at.x, at.y, widths.iter().sum::<f32>() + 8.0, 36.0), at);
    c.outline(bar, t.radius, 1.0, t.background, t.border);
    let mut x = bar.x + 4.0;
    for (i, &(name, items)) in menus.iter().enumerate() {
        let r = flip(ui, Rect::new(x, bar.y + 4.0, widths[i], 28.0), bar);
        x += widths[i];
        let mut node = Node::new(triggers[i], Role::MenuItem, name, r, Behaviour::Open(popups[i]));
        node.expanded = Some(ui.is_open(popups[i]));
        node.columns = count.max(2);
        node.through = true;
        let look = ui.add(node);
        let strength = if ui.is_open(popups[i]) { 1.0 } else { look.glow };
        if strength > 0.0 {
            c.round(r, 6.0, t.muted.fade(strength));
        }
        centered(c, r, TEXT, t.foreground, name);
        ring(c, ui, r, 6.0, look.ring);
        if ui.showing(popups[i]) {
            let next = triggers[(i + 1) % count];
            let previous = triggers[(i + count - 1) % count];
            let (right, left) = if ui.rtl { (previous, next) } else { (next, previous) };
            let area = beside(ui, r, (220.0, height_of(items)), Side::Bottom);
            menu_panel(ui, popups[i], popups[i], area, rows_of(items), vec![(Key::Right, right), (Key::Left, left)]);
        }
    }
}

/// One row of a menu whose items the caller holds: `marked` is the one the
/// keyboard is on.
pub fn menu_row(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, marked: bool) {
    let look = ui.add(Node::new(id, Role::MenuItem, text, r, Behaviour::Press));
    let t = ui.theme;
    row_fill(c, ui, r, t.radius, look, (marked || look.focused).then_some(Mark::Current));
    label(c, ui, Rect::new(r.x + 10.0, r.y, r.w - 20.0, r.h), t.text, t.foreground, text);
}

/// The height of a row of a menu built at run time, and of the rule between
/// two groups of rows.
pub const ENTRY_HEIGHT: f32 = 26.0;
pub const RULE_HEIGHT: f32 = 9.0;

/// What a row of a menu built at run time shows.
#[derive(Clone, Copy, Default)]
pub struct MenuEntry<'a> {
    pub label: &'a str,
    /// Quiet text at the right: a shortcut, or what the row is.
    pub hint: &'a str,
    /// A row of a group of choices: the chosen one is checked at its start, and
    /// the others keep the room, so that the labels line up.
    pub checked: Option<bool>,
    pub disabled: bool,
    /// A chevron at the right: the row opens a list beside this one.
    pub submenu: bool,
    /// The compact look of a menu at the pointer: the label closer in, and a
    /// highlight with smaller corners.
    pub tight: bool,
}

/// What a caller draws at the start of a row, in the colour of its ink.
pub type Lead<'a> = &'a mut dyn FnMut(&mut Canvas<'_>, Rect, Color);

/// A row of a menu built at run time. `marked` holds its fill, for a row the
/// keys are on or one whose list is open.
pub fn menu_entry(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, entry: MenuEntry<'_>, marked: bool, lead: Option<Lead<'_>>) {
    let mut node = Node::new(id, Role::MenuItem, entry.label, r, Behaviour::Press);
    (node.checked, node.disabled) = (entry.checked, entry.disabled);
    let look = ui.add(node);
    let t = ui.theme;
    if !entry.disabled {
        let radius = if entry.tight { 4.0 } else { t.radius };
        row_fill(c, ui, r, radius, look, marked.then_some(Mark::Current));
    }
    let ink = if entry.disabled { t.muted_foreground.fade(0.55) } else { t.foreground };
    let mut x = r.x + if entry.tight { 6.0 } else { 10.0 };
    if let Some(checked) = entry.checked {
        if checked {
            icon(c, Rect::new(r.x + 6.0, r.y, 16.0, r.h), Icon::Check, 12.0, ink);
        }
        x = r.x + 28.0;
    }
    if let Some(lead) = lead {
        lead(c, Rect::new(x - 2.0, r.y, 18.0, r.h), ink);
        x += 24.0;
    }
    let mut end = r.x + r.w - 8.0;
    if entry.submenu {
        icon(c, Rect::new(end - 14.0, r.y, 16.0, r.h), Icon::ChevronRight, 14.0, t.muted_foreground);
        end -= 18.0;
    }
    if !entry.hint.is_empty() {
        let wide = c.text_width(SMALL, entry.hint);
        c.text(end - wide, line_top(r, SMALL), SMALL, t.muted_foreground, entry.hint);
        end -= wide + 12.0;
    }
    label(c, ui, Rect::new(x, r.y, (end - x).max(0.0), r.h), t.text, ink, entry.label);
}

/// The rule between two groups of rows, in a room `RULE_HEIGHT` high.
pub fn menu_rule(c: &mut Canvas<'_>, ui: &Ui, r: Rect) {
    c.fill(Rect::new(r.x + 2.0, (r.y + r.h * 0.5).round(), r.w - 4.0, 1.0), ui.theme.border);
}

/// Keeps the pointer off everything drawn before it: what an overlay that the
/// caller shows and hides itself puts over the window.
pub fn block(ui: &mut Ui, id: Id) {
    let mut node = Node::new(id, Role::Group, "", ui.screen, Behaviour::Block);
    node.disabled = true;
    ui.add(node);
}

// ---- C20 Alert Dialog, C24 Dialog, C25 Drawer, C32 Sheet ----------------------

/// Dims the window and keeps the pointer off it.
fn scrim(c: &mut Canvas<'_>, ui: &mut Ui, popup: Id, p: f32) {
    c.fill(ui.screen, Color::BLACK.fade(0.45 * p));
    let mut node = Node::new(part(popup, 9998), Role::Group, "", ui.screen, Behaviour::Block);
    node.disabled = true;
    ui.add(node);
}

fn close_button(c: &mut Canvas<'_>, ui: &mut Ui, popup: Id, panel: Rect) {
    let x = if ui.rtl { panel.x + 8.0 } else { panel.x + panel.w - 36.0 };
    let r = Rect::new(x, panel.y + 8.0, 28.0, 28.0);
    let id = part(popup, 9997);
    let node = Node::new(id, Role::Button, "Close", r, Behaviour::Close(popup));
    let look = ui.add(node);
    if look.glow > 0.0 {
        c.round(r, 6.0, ui.theme.muted.fade(look.glow));
    }
    icon(c, r, Icon::Close, 16.0, ui.theme.muted_foreground);
    ring(c, ui, r, 6.0, look.ring);
}

/// The title of a panel over the window, with what it asks under it.
pub fn heading(c: &mut Canvas<'_>, ui: &Ui, r: Rect, title: &str, description: &str) {
    let t = ui.theme;
    label(c, ui, Rect::new(r.x, r.y, r.w, 24.0), 17.0, t.foreground, title);
    if !description.is_empty() {
        c.paragraph(Rect::new(r.x, r.y + 30.0, r.w, 60.0), TEXT, t.muted_foreground, Default::default(), description);
    }
}

/// A dialog's button: opens `popup`.
pub fn opener(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, popup: Id) {
    let mut node = Node::new(id, Role::Button, text, r, Behaviour::Open(popup));
    node.expanded = Some(ui.is_open(popup));
    let look = ui.add(node);
    forms::face(c, ui, r, text, ButtonStyle { variant: Variant::Outline, ..Default::default() }, look);
}

pub type Body = Box<dyn FnOnce(&mut Ui, &mut Canvas<'_>, Rect)>;

#[derive(Clone, Copy)]
pub struct Dialog<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub size: (f32, f32),
    pub close: bool,
}

/// C24: a modal panel in the middle. `body` draws what is under the heading.
pub fn dialog(ui: &mut Ui, popup: Id, d: Dialog<'_>, body: Body) {
    if !ui.showing(popup) {
        return;
    }
    let (w, h) = d.size;
    let panel = Rect::new(((ui.screen.w - w) * 0.5).round(), ((ui.screen.h - h) * 0.5).round(), w, h);
    let (title, description, close) = (d.title.to_string(), d.description.to_string(), d.close);
    ui.floating(popup, panel, MOVE, move |ui, c, p| {
        scrim(c, ui, popup, p);
        // The panel grows to its size while what is on it rises into place.
        backing(c, ui, popup, panel.inset((12.0 * (1.0 - p)).round()));
        ui.arriving(c, p, 0.0, 14.0, |ui, c| {
            let inner = panel.inset(20.0);
            heading(c, ui, inner, &title, &description);
            let below = Rect::new(inner.x, inner.y + 76.0, inner.w, inner.h - 76.0);
            body(ui, c, below);
            if close {
                close_button(c, ui, popup, panel);
            }
        });
    });
}

/// A panel over the window that the caller shows and hides itself, and fills
/// where it draws: what it covers takes no presses, and it comes and goes as a
/// dialog does. Returns how far in it is, for the caller to draw what is on it
/// that far in; `None` once it has gone. While it goes, `open` is false.
pub fn modal(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, panel: Rect, dim: bool, open: bool) -> Option<f32> {
    if open {
        ui.set_modal(id);
        ui.open(id);
    } else {
        ui.close(id);
    }
    if !ui.showing(id) {
        return None;
    }
    let p = ui.shown(id, MOVE);
    if open {
        block(ui, part(id, 9996));
    }
    if dim {
        c.fill(ui.screen, Color::BLACK.fade(0.45 * p));
    }
    c.opacity(p, |c| surface(c, ui, panel.inset((12.0 * (1.0 - p)).round())));
    Some(p)
}

/// [`modal`] for a panel that leaves the rest of the window in use: it comes
/// and goes the same way, and neither holds the keys nor covers anything.
pub fn floating_panel(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, panel: Rect, open: bool) -> Option<f32> {
    let p = ui.fade(id, channel::SHOW, open, MOVE);
    if !open && p <= 0.0 {
        return None;
    }
    c.opacity(p, |c| surface(c, ui, panel.inset((12.0 * (1.0 - p)).round())));
    Some(p)
}

#[derive(Clone, Copy)]
pub struct Alert<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub action: &'a str,
    pub small: bool,
    pub icon: bool,
    pub destructive: bool,
}

/// C20: asks, and stays until answered. The answer is `text(popup)`, the label
/// of the button pressed.
pub fn alert_dialog(ui: &mut Ui, popup: Id, a: Alert<'_>) {
    ui.set_modal(popup);
    let size = if a.small { (300.0, 190.0) } else { (440.0, if a.icon { 220.0 } else { 180.0 }) };
    if !ui.showing(popup) {
        return;
    }
    let panel = Rect::new(((ui.screen.w - size.0) * 0.5).round(), ((ui.screen.h - size.1) * 0.5).round(), size.0, size.1);
    let [title, description, action] = [a.title, a.description, a.action].map(str::to_string);
    let (small, has_icon, destructive) = (a.small, a.icon, a.destructive);
    ui.floating(popup, panel, MOVE, move |ui, c, p| {
        scrim(c, ui, popup, p);
        backing(c, ui, popup, panel.inset((12.0 * (1.0 - p)).round()));
        let a = Alert { title: &title, description: &description, action: &action, small, icon: has_icon, destructive };
        ui.arriving(c, p, 0.0, 14.0, |ui, c| alert_panel(c, ui, popup, a, panel));
    });
}

fn alert_panel(c: &mut Canvas<'_>, ui: &mut Ui, popup: Id, a: Alert<'_>, panel: Rect) {
    let mut inner = panel.inset(20.0);
    if a.icon {
        let spot = Rect::new(inner.x, inner.y, 36.0, 36.0);
        c.round(spot, 8.0, ui.theme.muted);
        icon(c, spot, Icon::Alert, 20.0, ui.theme.destructive);
        inner.y += 44.0;
        inner.h -= 44.0;
    }
    heading(c, ui, inner, a.title, a.description);
    let y = panel.y + panel.h - 56.0;
    let (cancel, confirm) = (part(popup, 1), part(popup, 2));
    let row = Rect::new(panel.x + panel.w - 216.0, y, 196.0, 36.0);
    for (id, x, text, variant) in [
        (cancel, row.x, "Cancel", Variant::Outline),
        (confirm, row.x + 102.0, a.action, if a.destructive { Variant::Destructive } else { Variant::Default }),
    ] {
        let r = flip(ui, Rect::new(x, y, 94.0, 36.0), row);
        let mut node = Node::new(id, Role::Button, text, r, Behaviour::Close(popup));
        node.records = Some(popup);
        let look = ui.add(node);
        forms::face(c, ui, r, text, ButtonStyle { variant, ..Default::default() }, look);
    }
}

/// The way off the window from a panel along one of its sides.
fn off_screen(panel: Rect, screen: Rect) -> (f32, f32) {
    match (panel.w >= screen.w, panel.x > 0.0, panel.y > 0.0) {
        (false, true, _) => (panel.w, 0.0),
        (false, false, _) => (-panel.w, 0.0),
        (true, _, true) => (0.0, panel.h),
        (true, _, false) => (0.0, -panel.h),
    }
}

fn edge(ui: &Ui, side: Side, extent: f32) -> Rect {
    let s = ui.screen;
    let side = match (ui.rtl, side) {
        (true, Side::Left) => Side::Right,
        (true, Side::Right) => Side::Left,
        (_, side) => side,
    };
    match side {
        Side::Top => Rect::new(0.0, 0.0, s.w, extent),
        Side::Bottom => Rect::new(0.0, s.h - extent, s.w, extent),
        Side::Left => Rect::new(0.0, 0.0, extent, s.h),
        Side::Right => Rect::new(s.w - extent, 0.0, extent, s.h),
    }
}

/// C32: a panel along one side of the window.
pub fn sheet(ui: &mut Ui, popup: Id, side: Side, close: bool, title: &str, body: Body) {
    if !ui.showing(popup) {
        return;
    }
    let panel = edge(ui, side, if matches!(side, Side::Top | Side::Bottom) { 220.0 } else { 320.0 });
    let (dx, dy) = off_screen(panel, ui.screen);
    let title = title.to_string();
    ui.floating(popup, panel, PANEL, move |ui, c, p| {
        scrim(c, ui, popup, p);
        c.shifted(dx * (1.0 - p), dy * (1.0 - p), |c| {
            backing(c, ui, popup, panel);
            let inner = panel.inset(20.0);
            heading(c, ui, inner, &title, "Press Esc or click outside to close.");
            body(ui, c, Rect::new(inner.x, inner.y + 76.0, inner.w, (inner.h - 76.0).max(0.0)));
            if close {
                close_button(c, ui, popup, panel);
            }
        });
    });
}

/// C25: a sheet with a handle, dragged back to its edge to dismiss it.
pub fn drawer(ui: &mut Ui, popup: Id, side: Side, title: &str) {
    let dragged = part(popup, 3);
    if !ui.showing(popup) {
        ui.set_number(dragged, 0.0);
        return;
    }
    let open = ui.is_open(popup);
    let handle = part(popup, 4);
    let vertical = matches!(side, Side::Top | Side::Bottom);
    let extent = if vertical { 220.0 } else { 300.0 };
    let sign = if matches!(side, Side::Bottom | Side::Right) { 1.0 } else { -1.0 };
    // How far it has been pulled towards its edge.
    let slid = part(popup, 5);
    let held = open && ui.pressed() == Some(handle);
    let pulled = match (held, ui.drag()) {
        (true, Some((from, to))) => {
            let by = if vertical { to.1 - from.1 } else { to.0 - from.0 };
            if by.abs() > 4.0 {
                ui.set_flag(slid, true);
            }
            let by = (by * sign).clamp(0.0, extent);
            ui.set_number(dragged, by);
            by
        }
        // Let go far enough, or closing already: it leaves from where it is.
        _ if !open || ui.number(dragged) > extent * 0.35 => {
            ui.close(popup);
            ui.number(dragged)
        }
        _ => {
            ui.set_number(dragged, 0.0);
            0.0
        }
    };
    // Let go short of that, it springs back.
    let pulled = ui.ease(popup, channel::X, pulled, if held { 0.0 } else { MOVE });
    let rest = edge(ui, side, extent);
    let panel = if vertical { rest.offset(0.0, pulled * sign) } else { rest.offset(pulled * sign, 0.0) };
    let away = (extent - pulled) * sign;
    let (dx, dy) = if vertical { (0.0, away) } else { (away, 0.0) };
    let title = title.to_string();
    ui.floating(popup, panel, PANEL, move |ui, c, p| {
        scrim(c, ui, popup, p);
        c.shifted(dx * (1.0 - p), dy * (1.0 - p), |c| drawer_panel(c, ui, popup, handle, side, panel, &title));
    });
}

fn drawer_panel(c: &mut Canvas<'_>, ui: &mut Ui, popup: Id, handle: Id, side: Side, panel: Rect, title: &str) {
    let vertical = matches!(side, Side::Top | Side::Bottom);
    let slid = part(popup, 5);
    backing(c, ui, popup, panel);
    let t = ui.theme;
    let grip = match side {
        Side::Bottom => Rect::new(panel.x + panel.w * 0.5 - 40.0, panel.y + 4.0, 80.0, 18.0),
        Side::Top => Rect::new(panel.x + panel.w * 0.5 - 40.0, panel.y + panel.h - 22.0, 80.0, 18.0),
        Side::Left => Rect::new(panel.x + panel.w - 22.0, panel.y + panel.h * 0.5 - 40.0, 18.0, 80.0),
        Side::Right => Rect::new(panel.x + 4.0, panel.y + panel.h * 0.5 - 40.0, 18.0, 80.0),
    };
    let node = Node::new(handle, Role::Button, "Drag handle", grip, Behaviour::Press);
    let look = ui.add(node);
    // A click closes; letting go after a pull does not count as one.
    if ui.fired(handle) && !ui.flag(slid) {
        ui.close(popup);
        c.animate();
    }
    if ui.pressed() != Some(handle) {
        ui.set_flag(slid, false);
    }
    let bar = if vertical { Rect::new(grip.x + 16.0, grip.y + 7.0, 48.0, 5.0) } else { Rect::new(grip.x + 7.0, grip.y + 16.0, 5.0, 48.0) };
    c.round(bar, 2.5, t.border);
    ring(c, ui, bar, 2.5, look.ring);
    heading(c, ui, Rect::new(panel.x + 30.0, panel.y + 30.0, panel.w - 60.0, 70.0), title, "Drag the handle to the edge to dismiss.");
}

// ---- C31 Popover, C27 Hover Card, C36 Tooltip ----------------------------------

/// A step of `by` from `area` towards what it belongs to.
fn towards(area: Rect, anchor: Rect, by: f32) -> (f32, f32) {
    let ((x, y), (ax, ay)) = (area.center(), anchor.center());
    if area.y >= anchor.y + anchor.h || area.y + area.h <= anchor.y {
        (0.0, by.copysign(ay - y))
    } else {
        (by.copysign(ax - x), 0.0)
    }
}

/// C31: a panel beside its button. `align` is 0 for the start, 0.5 for the
/// middle and 1 for the end.
pub fn popover(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str, align: f32, size: (f32, f32), body: Body) {
    let popup = part(id, 100);
    opener(c, ui, id, r, text, popup);
    if ui.showing(popup) {
        let (mut area, _) = place(r, size, ui.screen, Side::Bottom, 6.0);
        area.x = (r.x + (r.w - size.0) * align).clamp(0.0, (ui.screen.w - size.0).max(0.0));
        ui.popup(popup, area, move |ui, c| {
            backing(c, ui, popup, area);
            body(ui, c, area.inset(14.0));
        });
    }
}

/// C36: a line of help beside `target` while the pointer rests on it, or the
/// keyboard is on it.
pub fn tooltip(c: &mut Canvas<'_>, ui: &mut Ui, target: Id, anchor: Rect, side: Side, text: &str, keys: &str) {
    let hinted = ui.hinted(c, target, 0.4);
    let p = ui.fade(part(target, 8100), channel::SHOW, hinted, MOVE);
    // Gone at once, not fading out beside what took its place.
    if p <= 0.0 || ui.hushed(target) {
        return;
    }
    let w = c.text_width(SMALL, text) + if keys.is_empty() { 0.0 } else { c.text_width(SMALL, keys) + 14.0 } + 20.0;
    let (area, _) = place(anchor, (w, 28.0), ui.screen, side, 6.0);
    let (dx, dy) = towards(area, anchor, 5.0);
    let (text, keys) = (text.to_string(), keys.to_string());
    ui.later(move |ui, c| {
        let was = ui.ghost;
        ui.ghost |= !hinted;
        ui.arriving(c, p, dx, dy, |ui, c| {
            let t = ui.theme;
            c.round(area, 6.0, t.primary);
            let mut node = Node::new(part(target, 8888), Role::Text, &text, area, Behaviour::Still);
            node.value = Some(keys.clone());
            ui.add(node);
            c.text(area.x + 10.0, area.y + 5.0, SMALL, t.primary_foreground, &text);
            if !keys.is_empty() {
                let kw = c.text_width(SMALL, &keys);
                c.text(area.x + area.w - kw - 10.0, area.y + 5.0, SMALL, t.primary_foreground.fade(0.7), &keys);
            }
        });
        ui.ghost = was;
    });
}

/// C27: a card that shows after resting on `target` and lingers a moment after
/// leaving, or while the pointer is on the card.
pub fn hover_card(c: &mut Canvas<'_>, ui: &mut Ui, target: Id, anchor: Rect, side: Side, title: &str, body: &str) {
    let (name, text) = (title.to_string(), body.to_string());
    hover_panel(c, ui, target, anchor, side, (260.0, 90.0), title, move |ui, c, area| {
        let t = ui.theme;
        label(c, ui, Rect::new(area.x + 14.0, area.y + 10.0, area.w - 28.0, 22.0), TEXT, t.foreground, &name);
        c.paragraph(Rect::new(area.x + 14.0, area.y + 36.0, area.w - 28.0, 44.0), SMALL, t.muted_foreground, Default::default(), &text);
    });
}

/// A hover card of `size` with whatever `draw` puts on it, named `name`.
#[allow(clippy::too_many_arguments)]
pub fn hover_panel(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    target: Id,
    anchor: Rect,
    side: Side,
    size: (f32, f32),
    name: &str,
    draw: impl FnOnce(&mut Ui, &mut Canvas<'_>, Rect) + 'static,
) {
    const OPEN: f64 = 0.5;
    const CLOSE: f64 = 0.3;
    let (shown, left) = (part(target, 8001), part(target, 8002));
    let (area, _) = place(anchor, size, ui.screen, side, 6.0);
    let (x, y) = ui.hover_at();
    // There is one card at a time: the one that has been taken over is gone at
    // once, and what lies under an open card opens none of its own.
    if ui.panel.is_some_and(|(owner, held)| owner != target && held.inset(-8.0).contains(x, y)) {
        ui.set_flag(shown, false);
        return;
    }
    if ui.flag(shown) && ui.panel.is_some_and(|(owner, _)| owner != target) {
        ui.set_flag(shown, false);
        return;
    }
    let on_card = ui.flag(shown) && area.inset(-8.0).contains(x, y);
    // A press on the card itself leaves it; a press elsewhere, or anything
    // that comes over it, takes it away at once.
    if ui.hushed_by_surface() || (ui.hushed(target) && !on_card) {
        ui.set_flag(shown, false);
        ui.fade(part(target, 8100), channel::SHOW, false, MOVE);
        return;
    }
    let wanted = ui.resting(target).is_some() || on_card || ui.focus_ring(target);
    if wanted {
        ui.set_number(left, 0.0);
        if !ui.flag(shown) && (ui.focus_ring(target) || ui.hinted(c, target, OPEN)) {
            ui.set_flag(shown, true);
            ui.panel = Some((target, area));
            // The one before it may already have been drawn.
            c.animate();
        }
    } else if ui.flag(shown) {
        if ui.number(left) == 0.0 {
            ui.set_number(left, ui.time as f32);
        }
        let gone = ui.time - f64::from(ui.number(left));
        if gone >= CLOSE {
            ui.set_flag(shown, false);
        } else {
            c.animate_every(std::time::Duration::from_secs_f64(CLOSE - gone));
        }
    }
    let on = ui.flag(shown);
    if on {
        ui.panel = Some((target, area));
        ui.panel_seen = true;
    } else if ui.panel.is_some_and(|(owner, _)| owner == target) {
        ui.panel = None;
    }
    let p = ui.fade(part(target, 8100), channel::SHOW, on, MOVE);
    if p > 0.0 {
        let name = name.to_string();
        let (dx, dy) = towards(area, anchor, 6.0);
        ui.later(move |ui, c| {
            // Another opened later in this frame.
            if ui.panel.is_some_and(|(owner, _)| owner != target) {
                return;
            }
            let was = ui.ghost;
            ui.ghost |= !on;
            ui.arriving(c, p, dx, dy, |ui, c| {
                surface(c, ui, area);
                ui.overlay(part(target, 8004), area);
                ui.add(Node::new(part(target, 8003), Role::Group, &name, area, Behaviour::Still));
                draw(ui, c, area);
            });
            ui.ghost = was;
        });
    }
}

// ---- C34 Tabs, C30 Pagination, C21 Breadcrumb ----------------------------------

#[derive(Clone, Copy, Default)]
pub struct TabStyle {
    pub line: bool,
    pub vertical: bool,
}

/// Returns the chosen tab. A label starting with `!` is disabled.
pub fn tabs(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, items: &[(&str, Option<Icon>)], o: TabStyle) -> usize {
    let t = ui.theme;
    let chosen = ui.number(id) as usize;
    let widths: Vec<f32> = items
        .iter()
        .map(|i| c.text_width(TEXT, i.0.trim_start_matches('!')) + if i.1.is_some() { 46.0 } else { 26.0 })
        .collect();
    let across = widths.iter().copied().fold(0.0, f32::max);
    let bar = if o.vertical {
        Rect::new(at.x, at.y, across + 8.0, items.len() as f32 * 32.0 + 8.0)
    } else {
        Rect::new(at.x, at.y, widths.iter().sum::<f32>() + 8.0, 36.0)
    };
    let bar = flip(ui, bar, at);
    if !o.line {
        c.round(bar, t.radius, t.muted);
    }
    let places: Vec<Rect> = (0..items.len())
        .map(|i| {
            if o.vertical {
                Rect::new(bar.x + 4.0, bar.y + 4.0 + 32.0 * i as f32, across, 30.0)
            } else {
                let before: f32 = widths[..i].iter().sum();
                flip(ui, Rect::new(bar.x + 4.0 + before, bar.y + 4.0, widths[i], 28.0), bar)
            }
        })
        .collect();
    // The mark of the chosen one travels from tab to tab.
    if let Some(&to) = places.get(chosen) {
        let mark = travelling(ui, id, bar, to);
        if o.line {
            let under = if o.vertical {
                Rect::new(if ui.rtl { mark.x } else { mark.x + mark.w - 2.0 }, mark.y, 2.0, mark.h)
            } else {
                Rect::new(mark.x, mark.y + mark.h + 2.0, mark.w, 2.0)
            };
            c.fill(under, t.foreground);
        } else {
            forms::lift(c, mark, 6.0);
            c.round(mark, 6.0, t.background);
        }
    }
    for (i, &(name, mark)) in items.iter().enumerate() {
        let disabled = name.starts_with('!');
        let name = name.trim_start_matches('!');
        let r = places[i];
        let on = chosen == i;
        let mut node = Node::new(part(id, i), Role::Tab, name, r, Behaviour::Pick(id, i));
        (node.selected, node.disabled) = (on, disabled);
        node.columns = if o.vertical { 1 } else { items.len().max(2) };
        let look = ui.add(node);
        let v = ui.ease(part(id, i), channel::VALUE, f32::from(u8::from(on)), MOVE);
        let ink = t.muted_foreground.mix(t.foreground, v.max(look.glow));
        c.opacity(if disabled { 0.45 } else { 1.0 }, |c| {
            if let Some(which) = mark {
                let (spot, rest) = lead(ui, r.inset(6.0), 16.0, 4.0);
                icon(c, spot, which, 15.0, ink);
                centered(c, rest, TEXT, ink, name);
            } else {
                centered(c, r, TEXT, ink, name);
            }
        });
        ring(c, ui, r, 6.0, look.ring);
    }
    chosen
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pages {
    Numbers,
    /// Previous and next only.
    Arrows,
}

/// Returns the current page, from 1.
pub fn pagination(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, count: usize, style: Pages) -> usize {
    let t = ui.theme;
    let mut page = ui.number_or(id, 1.0) as usize;
    let (previous, next) = (part(id, 9001), part(id, 9002));
    if ui.fired(previous) {
        page = page.saturating_sub(1).max(1);
    }
    if ui.fired(next) {
        page = (page + 1).min(count);
    }
    ui.set_number(id, page as f32);
    let mut shown: Vec<Option<usize>> = Vec::new();
    if style == Pages::Numbers {
        for n in 1..=count {
            if n == 1 || n == count || n.abs_diff(page) <= 1 {
                shown.push(Some(n));
            } else if shown.last() != Some(&None) {
                shown.push(None);
            }
        }
    }
    let width = 72.0 * 2.0 + shown.len() as f32 * 36.0;
    let row = flip(ui, Rect::new(at.x, at.y, width, 36.0), at);
    ui.add(Node::new(part(id, 9003), Role::Group, "Pagination", row, Behaviour::Still));
    let mut x = row.x;
    let mut place_next = |ui: &Ui, w: f32| {
        let r = flip(ui, Rect::new(x, row.y, w, 36.0), row);
        x += w;
        r
    };
    let quiet = ButtonStyle { variant: Variant::Ghost, ..Default::default() };
    // The frame of the current page travels along the numbers.
    if let Some(at) = shown.iter().position(|&n| n == Some(page)) {
        let to = 72.0 + 36.0 * at as f32;
        let along = ui.ease(id, channel::X, to, MOVE);
        let frame = flip(ui, Rect::new(row.x + along, row.y, 36.0, 36.0), row);
        c.outline(frame.inset(2.0), t.radius, 1.0, t.background, t.border);
    }
    let r = place_next(ui, 72.0);
    button(c, ui, previous, r, "Previous", ButtonStyle { disabled: page == 1, ..quiet });
    for (i, n) in shown.iter().enumerate() {
        let r = place_next(ui, 36.0);
        match *n {
            Some(n) => {
                let on = n == page;
                let name = format!("Page {n}");
                let mut node = Node::new(part(id, n), Role::Link, &name, r, Behaviour::Pick(id, n));
                node.selected = on;
                let look = ui.add(node);
                if look.glow > 0.0 {
                    let edge = t.border.fade(look.glow);
                    c.outline(r.inset(2.0), t.radius, 1.0, t.muted.fade(look.glow), edge);
                }
                centered(c, r, TEXT, t.foreground, &n.to_string());
                ring(c, ui, r, t.radius, look.ring);
            }
            None => {
                ui.add(Node::new(part(id, 9100 + i), Role::Text, "More pages", r, Behaviour::Still));
                icon(c, r, Icon::Dots, 16.0, t.muted_foreground);
            }
        }
    }
    let r = place_next(ui, 72.0);
    button(c, ui, next, r, "Next", ButtonStyle { disabled: page == count, ..quiet });
    page
}

/// Links to where one is, the last being the current page. A step named \`…\`
/// opens `hidden`. Returns the link pressed.
pub fn breadcrumb(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, steps: &[&str], slash: bool, hidden: &[Menu<'_>]) -> Option<usize> {
    let t = ui.theme;
    ui.add(Node::new(part(id, 9003), Role::Group, "Breadcrumb", Rect::new(at.x, at.y, at.w, 28.0), Behaviour::Still));
    let mut pressed = None;
    let mut x = at.x;
    for (i, &name) in steps.iter().enumerate() {
        let last = i + 1 == steps.len();
        let w = if name == "…" { 28.0 } else { c.text_width(TEXT, name) + 8.0 };
        let r = flip(ui, Rect::new(x, at.y, w, 28.0), at);
        x += w;
        if name == "…" {
            let popup = part(id, 100);
            let mut node = Node::new(part(id, i), Role::Button, "Show hidden levels", r, Behaviour::Open(popup));
            node.expanded = Some(ui.is_open(popup));
            let look = ui.add(node);
            icon(c, r, Icon::Dots, 16.0, t.muted_foreground);
            ring(c, ui, r, 4.0, look.ring);
            if ui.showing(popup) {
                let area = beside(ui, r, (180.0, height_of(hidden)), Side::Bottom);
                menu_panel(ui, popup, popup, area, rows_of(hidden), Vec::new());
            }
        } else if last {
            let mut node = Node::new(part(id, i), Role::Text, name, r, Behaviour::Still);
            node.selected = true;
            ui.add(node);
            centered(c, r, TEXT, t.foreground, name);
        } else {
            if ui.fired(part(id, i)) {
                pressed = Some(i);
            }
            let look = ui.add(Node::new(part(id, i), Role::Link, name, r, Behaviour::Press));
            centered(c, r, TEXT, t.muted_foreground.mix(t.foreground, look.glow), name);
            ring(c, ui, r, 4.0, look.ring);
        }
        if !last {
            let gap = flip(ui, Rect::new(x, at.y, 20.0, 28.0), at);
            x += 20.0;
            if slash {
                centered(c, gap, TEXT, t.muted_foreground, "/");
            } else {
                icon(c, gap, if ui.rtl { Icon::ChevronLeft } else { Icon::ChevronRight }, 14.0, t.muted_foreground);
            }
        }
    }
    pressed
}

// ---- C29 Navigation Menu --------------------------------------------------------

pub type Links<'a> = &'a [(&'a str, &'a str)];

/// A row of entries; those with links open a panel of them. The text of `id`
/// is the link last followed.
pub fn navigation_menu(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, entries: &[(&str, Links<'_>)]) {
    let t = ui.theme;
    let mut x = at.x;
    for (i, &(name, links)) in entries.iter().enumerate() {
        let w = c.text_width(TEXT, name) + if links.is_empty() { 24.0 } else { 44.0 };
        let r = flip(ui, Rect::new(x, at.y, w, 36.0), at);
        x += w + 4.0;
        let trigger = part(id, i);
        let popup = part(trigger, 100);
        let behaviour = if links.is_empty() { Behaviour::Press } else { Behaviour::Open(popup) };
        let role = if links.is_empty() { Role::Link } else { Role::Button };
        let mut node = Node::new(trigger, role, name, r, behaviour);
        node.expanded = (!links.is_empty()).then(|| ui.is_open(popup));
        if links.is_empty() && ui.fired(trigger) {
            ui.set_text(id, name);
        }
        let look = ui.add(node);
        let strength = if ui.is_open(popup) { 1.0 } else { look.glow };
        if strength > 0.0 {
            c.round(r, t.radius, t.muted.fade(strength));
        }
        if links.is_empty() {
            centered(c, r, TEXT, t.foreground, name);
        } else {
            let (words, chevron) = lead(ui, r.inset(8.0), w - 36.0, 4.0);
            centered(c, words, TEXT, t.foreground, name);
            let turn = ui.ease(trigger, channel::VALUE, f32::from(u8::from(ui.is_open(popup))), MOVE);
            crate::kit::chevron(c, chevron, 14.0, t.muted_foreground, turn);
        }
        ring(c, ui, r, t.radius, look.ring);
        if ui.showing(popup) {
            let links: Vec<(String, String)> = links.iter().map(|l| (l.0.to_string(), l.1.to_string())).collect();
            let area = beside(ui, r, (300.0, links.len() as f32 * 52.0 + 12.0), Side::Bottom);
            ui.popup(popup, area, move |ui, c| {
                backing(c, ui, popup, area);
                for (j, (title, about)) in links.iter().enumerate() {
                    let r = Rect::new(area.x + 6.0, area.y + 6.0 + j as f32 * 52.0, area.w - 12.0, 50.0);
                    let link = part(popup, j);
                    let mut node = Node::new(link, Role::ListItem, title, r, Behaviour::Press);
                    (node.closes, node.records) = (Some(popup), Some(id));
                    let look = ui.add(node);
                    let strength = if look.focused { 1.0 } else { look.glow };
                    if strength > 0.0 {
                        c.round(r, 6.0, ui.theme.muted.fade(strength));
                    }
                    label(c, ui, Rect::new(r.x + 8.0, r.y + 4.0, r.w - 16.0, 22.0), TEXT, ui.theme.foreground, title);
                    label(c, ui, Rect::new(r.x + 8.0, r.y + 26.0, r.w - 16.0, 18.0), SMALL, ui.theme.muted_foreground, about);
                }
            });
        }
    }
}

// ---- C22 Command ----------------------------------------------------------------

/// A group of commands: its heading, and each name with its shortcut.
pub type Commands<'a> = &'a [(&'a str, &'a [(&'a str, &'a str)])];

/// A search box over a list of commands. The text of `id` is the one run;
/// `closes` is the dialog it is in, if any.
pub fn command(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, groups: Commands<'_>, closes: Option<Id>) {
    let t = ui.theme;
    framed(c, &t, r, t.radius, t.card);
    let search = part(id, 1);
    let query = ui.text(search).to_lowercase();
    let mut rows: Vec<(usize, String, bool, bool)> = Vec::new();
    let mut hints = Vec::new();
    let mut names = Vec::new();
    let mut number = 0;
    for (g, &(title, commands)) in groups.iter().enumerate() {
        let fitting: Vec<_> = commands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.0.to_lowercase().contains(&query))
            .collect();
        if !fitting.is_empty() {
            if g > 0 && !rows.is_empty() {
                rows.push((0, String::new(), true, true));
                hints.push("");
            }
            rows.push((0, title.to_string(), true, true));
            hints.push("");
            for (i, &(name, keys)) in fitting {
                rows.push((number + i, name.to_string(), false, false));
                hints.push(keys);
                names.push((number + i, name));
            }
        }
        number += commands.len();
    }
    let store = part(id, 2);
    let list: Vec<Id> = names.iter().map(|n| part(store, n.0)).collect();
    let field = flip(ui, Rect::new(r.x + 36.0, r.y + 6.0, r.w - 48.0, 28.0), r);
    let glass = flip(ui, Rect::new(r.x + 10.0, r.y + 6.0, 20.0, 28.0), r);
    icon(c, glass, Icon::Search, 15.0, t.muted_foreground);
    let entry = Entry { name: "Command", placeholder: "Type a command…", ..Default::default() };
    forms::editable(c, ui, search, field, entry, list.clone());
    let shown = ui.focus_ring(search);
    ring(c, ui, field, 4.0, shown);
    c.fill(Rect::new(r.x, r.y + 40.0, r.w, 1.0), t.border);
    let below = Rect::new(r.x + 4.0, r.y + 44.0, r.w - 8.0, r.h - 48.0);
    let marked = (ui.number(part(search, 1)) as usize).min(names.len().saturating_sub(1));
    let marked_row = names.get(marked).and_then(|m| rows.iter().position(|row| !row.3 && row.0 == m.0));
    if names.is_empty() {
        centered(c, Rect::new(below.x, below.y, below.w, 40.0), TEXT, t.muted_foreground, "No results");
    }
    let shown = rows.clone();
    forms::choices(c, ui, store, below, &shown, closes, false, 0, marked_row);
    ui.record(&list, id);
    let offset = ui.scroll(store).offset;
    c.clip(below, |c| {
        for (row, hint) in hints.iter().enumerate() {
            if !hint.is_empty() {
                let w = c.text_width(SMALL, hint);
                let y = below.y + row as f32 * 30.0 - offset + 6.0;
                let x = if ui.rtl { below.x + 8.0 } else { below.x + below.w - w - 8.0 };
                c.text(x, y, SMALL, t.muted_foreground, hint);
            }
        }
    });
}

// ---- C33 Sidebar ------------------------------------------------------------------

// ---- Docked panel -------------------------------------------------------------

/// A side of the window that the content makes room for, sliding in and out.
/// What is in it is drawn by whoever owns it, always at its full size.
#[derive(Clone, Copy, Default)]
pub struct Docked {
    /// How much of it shows now; the content beside it gives up this much.
    pub shown: f32,
    /// The part of the window it may draw on.
    pub window: Rect,
    /// How far it is from the place it has when open.
    pub shift: (f32, f32),
    /// Whether it is open or on its way there. When not, it is only looked at.
    pub open: bool,
}

impl Docked {
    /// Draws the panel, laid out as it is when open.
    pub fn draw(&self, c: &mut Canvas<'_>, content: impl FnOnce(&mut Canvas<'_>)) {
        if self.shift == (0.0, 0.0) {
            return content(c);
        }
        c.clip(self.window, |c| c.shifted(self.shift.0, self.shift.1, content));
    }
}

/// A panel `size` deep along `side` of `area`.
pub fn docked(ui: &mut Ui, id: Id, area: Rect, side: Side, open: bool, size: f32) -> Docked {
    let p = ui.ease(id, channel::SIZE, f32::from(u8::from(open)), PANEL);
    let shown = (size * p).round();
    let away = size - shown;
    let (window, shift) = match side {
        Side::Left => (Rect::new(area.x, area.y, shown, area.h), (-away, 0.0)),
        Side::Right => (Rect::new(area.x + area.w - shown, area.y, shown, area.h), (away, 0.0)),
        Side::Top => (Rect::new(area.x, area.y, area.w, shown), (0.0, -away)),
        Side::Bottom => (Rect::new(area.x, area.y + area.h - shown, area.w, shown), (0.0, away)),
    };
    Docked { shown, window, shift, open }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Collapse {
    /// Down to a strip of icons.
    Icons,
    /// Out of the way altogether.
    Away,
    Never,
}

pub struct Section<'a> {
    pub title: &'a str,
    /// Name, icon, badge, and what folds out under it.
    pub items: &'a [(&'a str, Icon, &'a str, &'a [&'a str])],
}

/// A navigation column inside `area`; Ctrl+B folds it. Returns what is left of
/// `area`. The text of `id` is the entry chosen.
pub fn sidebar(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, area: Rect, sections: &[Section<'_>], collapse: Collapse, right: bool) -> Rect {
    let t = ui.theme;
    let toggle = part(id, 1);
    let folded = collapse != Collapse::Never && ui.flag(toggle);
    let width = match (folded, collapse) {
        (false, _) => 200.0,
        (true, Collapse::Icons) => 44.0,
        _ => 0.0,
    };
    if collapse != Collapse::Never {
        ui.shortcut(Key::Char('B'), true, toggle);
    }
    // The column widens and narrows; its words go once there is no room. What
    // can be pressed is where it is going to be.
    let lands = width;
    let width = ui.ease(toggle, channel::W, width, PANEL);
    let folded = collapse == Collapse::Icons && width < 110.0;
    let at_right = right != ui.rtl;
    let column = Rect::new(if at_right { area.x + area.w - width } else { area.x }, area.y, width, area.h);
    let settled = move |r: Rect| {
        let x = if at_right { r.x + (width - lands) } else { r.x };
        Rect::new(x, r.y, (r.w - (width - lands)).max(0.0), r.h)
    };
    let was = ui.ghost;
    // On its way out of the way altogether, it is only looked at.
    let going = lands == 0.0;
    let mut rest = area;
    rest.w -= width;
    if !at_right {
        rest.x += width;
    }
    if width > 1.0 {
        c.outline(column, t.radius, 1.0, t.card, t.border);
        ui.add(Node::new(part(id, 3), Role::Group, "Sidebar", column, Behaviour::Still));
    }
    let mut y = column.y + 6.0;
    let mut index = 0;
    ui.ghost |= going;
    for section in sections {
        if width <= 1.0 {
            break;
        }
        if !folded {
            label(c, ui, Rect::new(column.x + 12.0, y, column.w - 24.0, 24.0), SMALL, t.muted_foreground, section.title);
            y += 26.0;
        }
        for &(name, mark, badge, children) in section.items {
            index += 1;
            let entry = part(id, 100 + index);
            let open = part(entry, 1);
            if ui.fired(entry) {
                ui.set_text(id, name);
                if !children.is_empty() {
                    let was = ui.flag(open);
                    ui.set_flag(open, !was);
                }
            }
            let r = Rect::new(column.x + 6.0, y, column.w - 12.0, 30.0);
            y += 32.0;
            let on = ui.text(id) == name;
            let mut node = Node::new(entry, Role::MenuItem, name, settled(r), Behaviour::Press);
            node.selected = on;
            node.expanded = (!children.is_empty()).then(|| ui.flag(open));
            let look = ui.add(node);
            let strength = ui.ease(entry, channel::VALUE, f32::from(u8::from(on)), MOVE).max(look.glow);
            if strength > 0.0 {
                c.round(r, 6.0, t.muted.fade(strength));
            }
            if folded {
                icon(c, r, mark, 16.0, t.foreground);
            } else {
                let (spot, words) = lead(ui, r.inset(6.0), 16.0, 8.0);
                icon(c, spot, mark, 16.0, t.foreground);
                label(c, ui, words, TEXT, t.foreground, name);
                if !badge.is_empty() {
                    let w = c.text_width(SMALL, badge) + 10.0;
                    let x = if ui.rtl { r.x + 6.0 } else { r.x + r.w - w - 6.0 };
                    forms::kbd(c, ui, Rect::new(x, r.y + 6.0, w, 18.0), badge);
                }
            }
            ring(c, ui, r, 6.0, look.ring);
            let unfolding = !children.is_empty() && !folded;
            let p = if unfolding {
                ui.ease(open, channel::SIZE, f32::from(u8::from(ui.flag(open))), MOVE)
            } else {
                0.0
            };
            if p > 0.0 {
                let all = 30.0 * children.len() as f32;
                let was = ui.ghost;
                ui.ghost |= !ui.flag(open);
                let window = Ui::unfolded(Rect::new(column.x + 6.0, y, column.w - 12.0, all), p);
                ui.clipped(c, window, |ui, c| {
                    let mut y = y;
                    for &child in children {
                        index += 1;
                        let sub = part(id, 100 + index);
                        if ui.fired(sub) {
                            ui.set_text(id, child);
                        }
                        let r = Rect::new(column.x + 30.0, y, column.w - 36.0, 28.0);
                        y += 30.0;
                        let on = ui.text(id) == child;
                        let mut node = Node::new(sub, Role::MenuItem, child, settled(r), Behaviour::Press);
                        node.selected = on;
                        let look = ui.add(node);
                        let strength = ui.ease(sub, channel::VALUE, f32::from(u8::from(on)), MOVE).max(look.glow);
                        if strength > 0.0 {
                            c.round(r, 6.0, t.muted.fade(strength));
                        }
                        label(c, ui, r.inset(5.0), TEXT, t.foreground, child);
                        ring(c, ui, r, 6.0, look.ring);
                    }
                });
                ui.ghost = was;
                y += all * p;
            }
        }
    }
    ui.ghost = was;
    if collapse != Collapse::Never {
        let x = if at_right { rest.x + rest.w - 36.0 } else { rest.x + 8.0 };
        let r = Rect::new(x, rest.y + 4.0, 28.0, 28.0);
        let mut node = Node::new(toggle, Role::Button, "Collapse sidebar", r, Behaviour::Toggle);
        node.checked = Some(folded);
        let look = ui.add(node);
        if look.glow > 0.0 {
            c.round(r, 6.0, t.muted.fade(look.glow));
        }
        icon(c, r, Icon::Panel, 16.0, t.foreground);
        ring(c, ui, r, 6.0, look.ring);
    }
    rest
}

// ---- C35 Toast --------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Plain,
    Success,
    Info,
    Warning,
    Error,
    Loading,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub serial: u32,
    pub kind: Kind,
    pub text: String,
    pub action: String,
    /// Seconds left before it goes; loading ones stay.
    pub left: f64,
}

/// How long a toast stays.
pub const TOAST_SECONDS: f64 = 4.0;

/// Draws the stack in the corner and counts it down, except under the pointer.
pub fn toaster(c: &mut Canvas<'_>, ui: &mut Ui) {
    let elapsed = (ui.time - ui.toast_clock).max(0.0);
    ui.toast_clock = ui.time;
    let screen = ui.screen;
    let area = move |ui: &Ui, i: usize| {
        let x = if ui.rtl { 16.0 } else { screen.w - 336.0 };
        Rect::new(x, screen.h - 66.0 - i as f32 * 58.0, 320.0, 50.0)
    };
    let (x, y) = ui.hover_at();
    let held = ui.toasts.iter().any(|t| {
        let serial = Id::from(t.serial);
        ui.focused() == Some(part(serial, 1)) || ui.focused() == Some(part(serial, 2))
    });
    let resting = held || (0..ui.toasts.len()).any(|i| area(ui, i).contains(x, y));
    if !resting {
        for toast in &mut ui.toasts {
            if toast.kind != Kind::Loading {
                toast.left -= elapsed;
            }
        }
    }
    // Buttons pressed since the last frame.
    let gone: Vec<u32> = ui
        .toasts
        .iter()
        .filter(|t| t.left <= 0.0 || ui.fired(part(t.serial.into(), 1)) || ui.fired(part(t.serial.into(), 2)))
        .map(|t| t.serial)
        .collect();
    let acted: Vec<String> =
        ui.toasts.iter().filter(|t| ui.fired(part(t.serial.into(), 2))).map(|t| t.action.to_string()).collect();
    if let Some(action) = acted.first() {
        ui.set_text(crate::core::id("toast.action"), action);
    }
    // Those that go are drawn a moment longer, sliding out.
    for (slot, toast) in ui.toasts.iter().enumerate() {
        if gone.contains(&toast.serial) {
            ui.leaving.push((toast.clone(), slot));
        }
    }
    ui.toasts.retain(|t| !gone.contains(&t.serial));
    let next = ui.toasts.iter().filter(|t| t.kind != Kind::Loading).map(|t| t.left).fold(f64::MAX, f64::min);
    if next < f64::MAX && !resting {
        c.animate_every(std::time::Duration::from_secs_f64(next.max(0.016)));
    }
    let mut shown: Vec<(Toast, usize, bool)> =
        ui.toasts.iter().cloned().enumerate().map(|(i, t)| (t, i, true)).collect();
    shown.extend(ui.leaving.iter().cloned().map(|(t, i)| (t, i, false)));
    if shown.is_empty() {
        return;
    }
    let away = if ui.rtl { -340.0 } else { 340.0 };
    ui.later(move |ui, c| {
        for (toast, i, here) in &shown {
            let key = part(toast.serial.into(), 4);
            let p = ui.fade(key, channel::SHOW, *here, PANEL);
            if p <= 0.0 && !here {
                ui.leaving.retain(|l| l.0.serial != toast.serial);
                continue;
            }
            // The ones that stay move down to fill the gap.
            let mut r = area(ui, *i);
            r.y = ui.ease(key, channel::Y, r.y, MOVE);
            let was = ui.ghost;
            ui.ghost |= !here;
            c.opacity(p, |c| c.shifted(away * (1.0 - p), 0.0, |c| toast_card(c, ui, toast, r)));
            ui.ghost = was;
        }
    });
}

fn toast_card(c: &mut Canvas<'_>, ui: &mut Ui, toast: &Toast, r: Rect) {
    let t = ui.theme;
    surface(c, ui, r);
    let serial = Id::from(toast.serial);
    ui.overlay(part(serial, 4), r);
    ui.add(Node::new(part(serial, 3), Role::Text, &toast.text, r, Behaviour::Still));
    let (mark, tint) = match toast.kind {
        Kind::Plain => (None, t.foreground),
        Kind::Success => (Some(Icon::Check), ui.accent(Color::rgb(0x16a34a))),
        Kind::Info => (Some(Icon::Info), ui.accent(Color::rgb(0x2563eb))),
        Kind::Warning => (Some(Icon::Alert), ui.accent(Color::rgb(0xd97706))),
        Kind::Error => (Some(Icon::Close), t.destructive),
        Kind::Loading => (None, t.muted_foreground),
    };
    let spot = Rect::new(r.x + 10.0, r.y, 20.0, r.h);
    if let Some(mark) = mark {
        icon(c, spot, mark, 16.0, tint);
    }
    if toast.kind == Kind::Loading {
        let (x, y) = spot.center();
        let turn = if ui.reduced_motion { 0.0 } else { (ui.time * 360.0 % 360.0) as f32 };
        c.stroke_path(&loog_render::Path::new().arc(x, y, 6.0, turn, turn + 270.0), 2.0, tint);
        if !ui.reduced_motion {
            c.animate();
        }
    }
    label(c, ui, Rect::new(r.x + 36.0, r.y, 160.0, r.h), TEXT, t.foreground, &toast.text);
    if !toast.action.is_empty() {
        let at = Rect::new(r.x + 200.0, r.y + 11.0, 72.0, 28.0);
        let style = ButtonStyle { size: Size::Sm, variant: Variant::Outline, ..Default::default() };
        button(c, ui, part(serial, 2), at, &toast.action, style);
    }
    let at = Rect::new(r.x + r.w - 36.0, r.y + 11.0, 28.0, 28.0);
    let look = ui.add(Node::new(part(serial, 1), Role::Button, "Dismiss notification", at, Behaviour::Press));
    icon(c, at, Icon::Close, 14.0, t.muted_foreground);
    ring(c, ui, at, 6.0, look.ring);
}

/// Where the mark of the chosen one is on its way to `to`, kept relative to
/// `bar` so that it does not trail a bar that moves.
fn travelling(ui: &mut Ui, id: Id, bar: Rect, to: Rect) -> Rect {
    let x = bar.x + ui.ease(id, channel::X, to.x - bar.x, MOVE);
    let y = bar.y + ui.ease(id, channel::Y, to.y - bar.y, MOVE);
    Rect::new(x, y, ui.ease(id, channel::W, to.w, MOVE), to.h)
}

// ---- editor tabs -------------------------------------------------------------

/// Room kept inside a tab before its icon, for the icon and for the close mark.
const PAD: f32 = 12.0;
const ICON: f32 = 20.0;
const CLOSE: f32 = 20.0;

#[derive(Default)]
pub struct Tab<'a> {
    pub label: &'a str,
    pub chosen: bool,
    pub dirty: bool,
    /// Underlined: it gives way to the next one opened.
    pub provisional: bool,
}

pub struct Inks {
    pub strong: Color,
    pub soft: Color,
    pub dim: Color,
    pub faint: Color,
}

/// Where a tab landed, clipped to the strip.
pub struct TabPlace {
    pub index: usize,
    pub body: Rect,
    pub close: Option<Rect>,
}

/// A tab being dragged along its own strip: it follows the pointer while the
/// others stand aside for it.
pub struct Floating {
    pub index: usize,
    /// Where its left edge is, in the window.
    pub left: f32,
    /// The place it would be put down at.
    pub to: usize,
}

/// What a caller may take over of a strip.
#[derive(Default)]
pub struct StripOptions<'a> {
    /// How far the strip is scrolled, kept by the caller and held to the tabs'
    /// length here; `true` brings the chosen tab into sight. Without it the
    /// strip slides so that the chosen one shows.
    pub scroll: Option<(&'a mut f32, bool)>,
    pub floating: Option<Floating>,
    /// Where something from elsewhere would be put in: before this tab.
    pub marker: Option<usize>,
}

/// How wide each tab of a strip is.
pub fn tab_widths(c: &mut Canvas<'_>, ui: &Ui, tabs: &[Tab<'_>]) -> Vec<f32> {
    tabs.iter().map(|tab| (c.text_width(ui.theme.text, tab.label) + PAD + ICON + CLOSE + 8.0).clamp(80.0, 240.0)).collect()
}

/// A strip of closable tabs that slides so that the chosen one shows.
#[allow(clippy::too_many_arguments)]
pub fn tab_strip(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    name: Id,
    inks: &Inks,
    strip: Rect,
    focused: bool,
    tabs: &[Tab<'_>],
    icon: impl FnMut(&mut Canvas<'_>, usize, f32, f32, Color),
) -> Vec<TabPlace> {
    tab_strip_with(c, ui, name, inks, strip, focused, tabs, StripOptions::default(), icon)
}

/// [`tab_strip`] with its scrolling and what is dragged over it given.
#[allow(clippy::too_many_arguments)]
pub fn tab_strip_with(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    name: Id,
    inks: &Inks,
    strip: Rect,
    focused: bool,
    tabs: &[Tab<'_>],
    options: StripOptions<'_>,
    mut icon: impl FnMut(&mut Canvas<'_>, usize, f32, f32, Color),
) -> Vec<TabPlace> {
    let t = ui.theme;
    c.fill(strip, t.side);
    c.fill(Rect::new(strip.x, strip.y + strip.h - 1.0, strip.w, 1.0), t.border);
    let widths = tab_widths(c, ui, tabs);
    let total: f32 = widths.iter().sum();
    let chosen = tabs.iter().position(|tab| tab.chosen);
    let mut fade = EdgeFade::default();
    let offset = match options.scroll {
        Some((scroll, reveal)) => {
            if let Some(at) = chosen.filter(|_| reveal) {
                let left: f32 = widths[..at].iter().sum();
                *scroll = scroll.min(left).max(left + widths[at] - strip.w);
            }
            *scroll = scroll.clamp(0.0, (total - strip.w).max(0.0));
            let (start, end) = ScrollFade::BOTH.edges(*scroll, total, strip.w);
            (fade.left, fade.right) = (start, end);
            *scroll
        }
        None => {
            let end: f32 = widths[..chosen.map_or(widths.len(), |i| i + 1)].iter().sum();
            (end - strip.w).max(0.0)
        }
    };
    let floating = options.floating.filter(|one| one.index < tabs.len());
    let mut x = strip.x - offset;
    let mut places = Vec::new();
    let mut mark = None;
    let mut lifted = None;
    for (index, (tab, &width)) in tabs.iter().zip(&widths).enumerate() {
        let rest = x;
        x += width;
        let one = part(name, index);
        // The others make way for the one that is dragged past them.
        let aside = floating.as_ref().map_or(0.0, |moved| {
            let by = widths[moved.index];
            let (stands, sign) = if index > moved.index {
                (index <= moved.to, -1.0)
            } else {
                (index >= moved.to && index < moved.index, 1.0)
            };
            sign * by * ui.fade(one, 9, stands, ASIDE)
        });
        let r = Rect::new(rest + aside, strip.y, width, strip.h - 1.0);
        if floating.as_ref().is_some_and(|moved| moved.index == index) {
            lifted = Some((index, width));
            continue;
        }
        let (left, right) = (r.x.max(strip.x), (r.x + r.w).min(strip.x + strip.w));
        if right <= left {
            continue;
        }
        let (cx, cy) = (r.x + r.w - CLOSE * 0.5 - 2.0, r.y + r.h * 0.5);
        let body = hot(ui, one, tab.label, Rect::new(left, r.y, right - left, r.h));
        let cross_at = Rect::new(cx - 8.0, cy - 8.0, 16.0, 16.0);
        let on_close = hot(ui, part(one, 1), "", cross_at).glow;
        let glow = body.glow.max(on_close);
        c.clip_fade(strip, fade, |c| draw_tab(c, t, inks, strip, r, tab, focused, body, glow, on_close, |c, x, y, color| icon(c, index, x, y, color)));
        let close = Rect::new(r.x + r.w - CLOSE - 2.0, r.y, CLOSE, r.h);
        let close = (close.x >= strip.x && close.x + close.w <= strip.x + strip.w).then_some(close);
        places.push(TabPlace { index, body: Rect::new(left, r.y, right - left, r.h), close });
        if tab.chosen {
            mark = Some(r);
        }
    }
    let color = if focused { t.primary } else { t.border };
    if let Some(((index, width), moved)) = lifted.zip(floating.as_ref()) {
        let r = Rect::new(moved.left, strip.y, width, strip.h - 1.0);
        c.clip(strip, |c| {
            c.fill(r, t.side);
            draw_tab(c, t, inks, strip, r, &tabs[index], focused, Look::default(), 0.0, 0.0, |c, x, y, color| icon(c, index, x, y, color));
            c.fill(Rect::new(r.x, r.y, r.w, 2.0), color);
        });
    } else if let Some(to) = mark {
        // The line over the chosen tab travels from one to the next; the accent
        // while the pane has the keyboard.
        let line = travelling(ui, name, strip, to);
        c.clip_fade(strip, fade, |c| c.fill(Rect::new(line.x, to.y, line.w, 2.0), color));
    }
    if let Some(before) = options.marker {
        let at: f32 = widths.iter().take(before).sum();
        let x = (strip.x - offset + at - 1.0).clamp(strip.x, strip.x + strip.w - 2.0);
        c.fill(Rect::new(x, strip.y + 4.0, 2.0, strip.h - 8.0), t.primary);
    }
    places
}

#[allow(clippy::too_many_arguments)]
fn draw_tab(
    c: &mut Canvas<'_>,
    t: Theme,
    inks: &Inks,
    strip: Rect,
    r: Rect,
    tab: &Tab<'_>,
    focused: bool,
    body: Look,
    glow: f32,
    on_close: f32,
    mut icon: impl FnMut(&mut Canvas<'_>, f32, f32, Color),
) {
    let (cx, cy) = (r.x + r.w - CLOSE * 0.5 - 2.0, r.y + r.h * 0.5);
    let cross_at = Rect::new(cx - 8.0, cy - 8.0, 16.0, 16.0);
    if tab.chosen {
        c.fill(Rect::new(r.x, r.y, r.w, strip.h), t.background);
    } else {
        if glow > 0.0 {
            c.fill(r, t.muted.fade(Look { glow, ..body }.glow));
        }
    }
    c.fill(Rect::new(r.x + r.w - 1.0, r.y, 1.0, r.h), t.border);
    let color = match (tab.chosen, focused) {
        (true, true) => inks.strong,
        (true, false) => inks.soft,
        _ => inks.dim,
    };
    let from = r.x + PAD + ICON;
    let max = r.w - PAD - ICON - CLOSE;
    icon(c, r.x + PAD + 7.0, r.y + r.h * 0.5, color);
    c.text_fit(from, line_top(r, t.text), max, t.text, color, tab.label);
    if tab.provisional {
        let used = c.text_width(t.text, tab.label).min(max);
        c.fill(Rect::new(from, r.y + r.h - 6.0, used, 1.0), inks.faint);
    }
    if on_close > 0.0 {
        c.round(cross_at, 3.0, t.border.fade(on_close));
    }
    let shown = if tab.chosen && !tab.dirty { 1.0 } else { glow };
    if shown > 0.0 {
        cross(c, cx, cy, t.muted_foreground.fade(shown));
    }
    if tab.dirty && shown < 1.0 {
        c.circle(cx, cy, 3.5, inks.soft.fade(1.0 - shown));
    }
}

// ---- a path of crumbs ---------------------------------------------------------

pub struct Crumb<'a> {
    pub name: &'a str,
    /// Room before the name for a mark of the caller's.
    pub lead: f32,
    pub ink: Color,
}

/// A [`breadcrumb`] of the caller's own steps, as far as they fit before
/// `limit`: each lights under the pointer, and `mark` draws in the room before
/// a name, centred on the point. Returns where each that fits lies, to be
/// pressed or right-pressed by the caller.
#[allow(clippy::too_many_arguments)]
pub fn crumbs(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    at: Rect,
    size: f32,
    limit: f32,
    steps: &[Crumb<'_>],
    between: Color,
    mut mark: impl FnMut(&mut Canvas<'_>, usize, f32, f32),
) -> Vec<Rect> {
    const BETWEEN: f32 = 18.0;
    let mut x = at.x;
    let mut places = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let wide = c.text_width(size, step.name);
        let apart = if index == 0 { 0.0 } else { BETWEEN };
        if x + apart + wide + step.lead > limit {
            break;
        }
        if index > 0 {
            icon(c, Rect::new(x + 3.0, at.y, 12.0, at.h), Icon::ChevronRight, 12.0, between);
            x += BETWEEN;
        }
        x += step.lead;
        let area = Rect::new(x - step.lead - 4.0, at.y, wide + 8.0 + step.lead, at.h);
        let look = hot(ui, place_id(area, 9), step.name, area);
        let style = ButtonStyle { variant: Variant::Ghost, ..Default::default() };
        forms::face(c, ui, area, "", style, look);
        mark(c, index, x - step.lead + 7.0, at.y + at.h * 0.5);
        c.text(x, line_top(at, size), size, step.ink, step.name);
        places.push(area);
        x += wide;
    }
    places
}

// ---- switcher ----------------------------------------------------------------

/// The looks of a row of choices.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Switcher {
    /// Heavy words, the chosen one on a soft fill in the accent.
    Sections,
    /// Small words, the chosen one filled.
    Chips,
    /// Words alone.
    Words,
}

pub struct Choice<'a> {
    pub label: &'a str,
    pub chosen: bool,
    /// The words' colour when not chosen.
    pub ink: Color,
}

/// How wide one choice is, words and padding.
pub fn choice_width(c: &mut Canvas<'_>, size: f32, kind: Switcher, label: &str, closable: bool) -> f32 {
    let pad = match kind {
        Switcher::Sections => 20.0,
        Switcher::Chips if closable => 36.0,
        Switcher::Chips => 16.0,
        Switcher::Words => 0.0,
    };
    match kind {
        Switcher::Sections => c.font(Font::BOLD, |c| c.text_width(size, label)) + pad,
        _ => c.text_width(size, label) + pad,
    }
}

/// Where a choice landed.
pub struct ChoicePlace {
    pub body: Rect,
    pub close: Option<Rect>,
}

/// One choice drawn at `r`.
pub fn choice(c: &mut Canvas<'_>, ui: &mut Ui, inks: &Inks, r: Rect, size: f32, kind: Switcher, one: &Choice<'_>, closable: bool) -> ChoicePlace {
    choice_led(c, ui, inks, r, size, kind, one, closable, 0.0)
}

/// [`choice`] with `lead` of room before the words, for a mark of the caller's.
/// Add it to [`choice_width`] too.
#[allow(clippy::too_many_arguments)]
pub fn choice_led(c: &mut Canvas<'_>, ui: &mut Ui, inks: &Inks, r: Rect, size: f32, kind: Switcher, one: &Choice<'_>, closable: bool, lead: f32) -> ChoicePlace {
    let t = ui.theme;
    if kind != Switcher::Words {
        let look = hot(ui, place_id(r, 7), one.label, r);
        let mark = one.chosen.then_some(Mark::Current);
        row_fill(c, ui, r, t.radius, look, mark);
    }
    let color = match (one.chosen, kind) {
        (true, Switcher::Sections) => t.primary,
        (true, _) => inks.strong,
        _ => one.ink,
    };
    let y = line_top(r, size);
    match kind {
        Switcher::Sections => {
            c.font(Font::BOLD, |c| c.text(r.x + 10.0, y, size, color, one.label));
        }
        Switcher::Chips => {
            c.text(r.x + lead + if closable { 10.0 } else { 8.0 }, y, size, color, one.label);
        }
        Switcher::Words => {
            c.text(r.x, y, size, color, one.label);
        }
    }
    let close = closable.then(|| Rect::new(r.x + r.w - 22.0, r.y + 2.0, 18.0, r.h - 4.0));
    if let Some(close) = close {
        c.text(close.x + 5.0, line_top(close, size), size, inks.dim, "×");
    }
    ChoicePlace { body: r, close }
}

// ---- command palette ---------------------------------------------------------

const PALETTE_ROW: f32 = 26.0;
const QUERY: f32 = 40.0;
const HEADER: f32 = 22.0;
const LIST_PAD: f32 = 4.0;
const HINTS: f32 = 28.0;
const EMPTY: f32 = 64.0;
const NOTE: f32 = 24.0;

#[derive(Default)]
pub struct Command<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub dim: bool,
    pub marked: bool,
    /// How far it is indented, in steps.
    pub depth: u8,
    /// The colour of the initial.
    pub tint: Option<Color>,
    /// The characters of the title the query matched.
    pub matched: &'a [usize],
    /// Room for a mark of the caller's own, in place of an initial.
    pub slot: bool,
    /// Whether the word at the end stands out.
    pub accented: bool,
    /// Whether it is unfolded, if it folds.
    pub open: Option<bool>,
    /// The initial of where it comes from.
    pub source: Option<&'a str>,
    /// The name of the group this row begins, on a line above it.
    pub header: Option<&'a str>,
    /// A word at the row's end, for a row without keys.
    pub trailing: Option<&'a str>,
    /// A button at the end of the row.
    pub action: Option<&'a str>,
    /// The keys that run it, in the order pressed.
    pub keys: Vec<&'a str>,
}

pub struct Palette<'a> {
    pub window: (f32, f32),
    pub top: f32,
    pub tags: &'a [String],
    pub rows: &'a [Command<'a>],
    pub note: Option<&'a str>,
    pub hint: &'a str,
    pub count: &'a str,
    /// Said in place of a list nothing matched.
    pub empty: Option<&'a str>,
    /// Whether there is no list at all: the field is the whole answer.
    pub bare: bool,
}

pub struct PalettePlace {
    pub area: Rect,
    /// Where the words are typed; nothing frames it.
    pub field: Rect,
    pub rows: Vec<Rect>,
    /// The row and place of each button drawn.
    pub actions: Vec<(usize, Rect)>,
    /// The row and centre of each slot and each fold arrow left to the caller.
    pub slots: Vec<(usize, f32, f32)>,
    pub arrows: Vec<(usize, f32, f32)>,
    /// Where the count ends, for a mark drawn in its place.
    pub end: (f32, f32),
}

/// The palette: what was chosen so far, a field and the count, the rows that fit
/// under the names of their groups, and a strip of keys. `lead` draws the mark
/// before the field, centred on the point given.
pub fn palette(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    inks: &Inks,
    o: Palette<'_>,
    lead: impl FnOnce(&mut Canvas<'_>, f32, f32),
) -> PalettePlace {
    let t = ui.theme;
    let size = t.text;
    let width = 620.0_f32.min(o.window.0 - 24.0);
    let x = (o.window.0 - width) * 0.5;
    let top = o.top;
    let foot = if o.note.is_some() { NOTE } else { 0.0 };
    let headers = o.rows.iter().filter(|one| one.header.is_some()).count();
    let list = if o.bare {
        0.0
    } else if o.rows.is_empty() {
        EMPTY
    } else {
        LIST_PAD * 2.0 + o.rows.len() as f32 * PALETTE_ROW + headers as f32 * HEADER
    };
    let area = Rect::new(x, top, width, QUERY + 1.0 + list + foot + HINTS);
    framed(c, &t, area, 8.0, t.card);
    let hints = Rect::new(x, area.y + area.h - HINTS, width, HINTS);
    c.fill(Rect::new(x, hints.y, width, 1.0), t.border);
    c.text(x + 14.0, line_top(hints, 11.0), 11.0, inks.dim, o.hint);
    let query = Rect::new(x, top, width, QUERY);
    let taken = c.text_width(11.0, o.count);
    c.text(x + width - 14.0 - taken, line_top(query, 11.0), 11.0, inks.dim, o.count);
    c.fill(Rect::new(x, top + QUERY, width, 1.0), t.border);
    lead(c, x + 22.0, top + QUERY * 0.5);
    let mut left = x + 38.0;
    for tag in o.tags {
        let w = c.text_width(12.0, tag).min(width / 4.0);
        let r = Rect::new(left, top + 8.0, w + 16.0, 30.0);
        framed(c, &t, r, t.radius, t.background);
        c.text_fit(r.x + 8.0, line_top(r, 12.0), w + 1.0, 12.0, inks.dim, tag);
        left += r.w + 4.0;
    }
    let field = Rect::new(left, top + 5.0, x + width - 24.0 - taken - left, 30.0);
    if let Some(note) = o.note {
        c.text_fit(x + 18.0, hints.y - foot + 4.0, width - 36.0, 12.0, inks.dim, note);
    }
    let mut rows = Vec::new();
    let mut actions = Vec::new();
    let mut slots = Vec::new();
    let mut arrows = Vec::new();
    if let Some(empty) = o.empty.filter(|_| o.rows.is_empty()) {
        let line = Rect::new(x, top + QUERY + 1.0, width, EMPTY);
        let wide = c.text_width(size, empty).min(width - 28.0);
        c.text_fit(x + (width - wide) * 0.5, line_top(line, size), wide + 1.0, size, inks.dim, empty);
    }
    let mut down = top + QUERY + 1.0 + LIST_PAD;
    for (index, one) in o.rows.iter().enumerate() {
        if let Some(header) = one.header {
            let line = Rect::new(x, down + 2.0, width, HEADER - 2.0);
            c.font(Font::BOLD, |c| {
                c.text_fit(x + 14.0, line_top(line, 11.0), width - 28.0, 11.0, inks.faint, &header.to_uppercase());
            });
            down += HEADER;
        }
        let r = Rect::new(x + 1.0, down, width - 2.0, PALETTE_ROW);
        down += PALETTE_ROW;
        rows.push(r);
        let drawn = command_row(c, ui, inks, r, one);
        actions.extend(drawn.action.map(|at| (index, at)));
        slots.extend(drawn.slot.map(|(x, y)| (index, x, y)));
        arrows.extend(drawn.arrow.map(|(x, y)| (index, x, y)));
    }
    let end = (x + width - 14.0, top + QUERY * 0.5);
    PalettePlace { area, field, rows, actions, slots, arrows, end }
}

/// Where a row of [`command_row`] left room for the caller's own marks.
#[derive(Default)]
pub struct CommandPlace {
    pub action: Option<Rect>,
    pub slot: Option<(f32, f32)>,
    pub arrow: Option<(f32, f32)>,
}

/// One row of a list of commands: its mark, chip, title with the matched
/// characters lit, tag, detail and what stands at its end.
pub fn command_row(c: &mut Canvas<'_>, ui: &mut Ui, inks: &Inks, r: Rect, one: &Command<'_>) -> CommandPlace {
    let t = ui.theme;
    let size = t.text;
    let mut drawn = CommandPlace::default();
    let look = hot(ui, place_id(r, 8), one.title, r);
    row_fill(c, ui, r, 0.0, look, one.marked.then_some(Mark::Selected));
    if one.marked {
        c.round(Rect::new(r.x, r.y + 3.0, 2.0, r.h - 6.0), 1.0, t.primary);
    }
    let y = line_top(r, size);
    let mut left = r.x + 13.0 + f32::from(one.depth) * 14.0;
    if let Some(open) = one.open {
        let _ = open;
        drawn.arrow = Some((left + 6.0, r.y + r.h * 0.5));
        left += 18.0;
    }
    let mut right = r.x + r.w - 13.0;
    if let Some(source) = one.source {
        let chip = Rect::new(left, r.y + 5.0, 16.0, 16.0);
        let tint = one.tint.unwrap_or(t.primary);
        c.round(chip, t.radius, tint.with_alpha(40));
        let wide = c.text_width(10.0, source);
        c.text(chip.x + (16.0 - wide) * 0.5, line_top(chip, 10.0), 10.0, tint, source);
        left += 26.0;
    } else if one.slot {
        drawn.slot = Some((left + 8.0, r.y + r.h * 0.5));
        left += 26.0;
    }
    // It comes and goes with the pointer on the row.
    if let Some(hint) = one.action.filter(|_| look.glow > 0.0) {
        let w = c.text_width(12.0, hint) + 16.0;
        let at = Rect::new(right - w + 6.0, r.y + 3.0, w, r.h - 6.0);
        c.opacity(look.glow, |c| {
            framed(c, &t, at, t.radius, t.card);
            c.text(at.x + 8.0, y, 12.0, inks.dim, hint);
        });
        right = at.x - 8.0;
        drawn.action = Some(at);
    }
    // Each key of a shortcut on its own cap.
    if !one.keys.is_empty() {
        for key in one.keys.iter().rev() {
            let wide = c.text_width(11.0, key) + 10.0;
            let cap = Rect::new(right - wide, r.y + 4.0, wide, 18.0);
            framed(c, &t, cap, t.radius, t.background);
            c.text(cap.x + 5.0, line_top(cap, 11.0), 11.0, t.muted_foreground, key);
            right -= wide + 4.0;
        }
        right -= 8.0;
    }
    if let Some(word) = one.trailing.filter(|word| !word.is_empty() && one.keys.is_empty()) {
        let w = c.text_width(11.0, word).min((right - left) * 0.6);
        let ink = if one.accented { t.primary } else { inks.faint };
        c.text_fit(right - w, line_top(r, 11.0), w + 1.0, 11.0, ink, word);
        right -= w + 12.0;
    }
    let room = right - left;
    let color = if one.dim { inks.faint } else { t.foreground };
    if one.matched.is_empty() || c.text_width(size, one.title) > room {
        c.text_fit(left, y, room, size, color, one.title);
    } else {
        // The matched characters are drawn apart from the rest.
        let (mut x, mut from) = (left, 0);
        let ends: Vec<(usize, bool)> = one.title.char_indices().enumerate().map(|(place, (at, _))| (at, one.matched.contains(&place))).collect();
        for (place, &(at, lit)) in ends.iter().enumerate() {
            let to = ends.get(place + 1).map_or(one.title.len(), |next| next.0);
            if ends.get(place + 1).is_some_and(|next| next.1 == lit) {
                continue;
            }
            let _ = at;
            let run = &one.title[from..to];
            if lit {
                c.font(Font::BOLD, |c| c.text(x, y, size, t.primary, run));
            } else {
                c.text(x, y, size, color, run);
            }
            x += c.text_width(size, run);
            from = to;
        }
    }
    let mut used = c.text_width(size, one.title);
    used += 16.0;
    if room - used > 40.0 {
        c.text_fit(left + used, y, room - used, 12.0, inks.faint, one.detail);
    }
    drawn
}

#[cfg(test)]
mod hover_panel_tests {
    use super::*;
    use loog_render::platform::win32::{GpuPreference, Offscreen};
    use loog_render::{App, Color, Event, FrameInfo, Role};

    /// Rows one under the other, each with a card that opens above it.
    struct Rows(Ui);

    impl App for Rows {
        fn event(&mut self, event: Event) -> bool {
            self.0.event(event)
        }

        fn draw(&mut self, c: &mut Canvas<'_>, info: &FrameInfo<'_>) {
            self.0.begin(info);
            for (row, name) in ["first", "second", "third"].into_iter().enumerate() {
                let at = Rect::new(20.0, 200.0 + row as f32 * 20.0, 160.0, 20.0);
                let id = crate::core::id(name);
                crate::kit::hot(&mut self.0, id, "", at);
                hover_panel(c, &mut self.0, id, at, Side::Top, (200.0, 100.0), name, |_, c, a| c.fill(a, Color::WHITE));
            }
            self.0.end(c);
        }
    }

    #[test]
    fn one_hover_card_is_open_at_a_time() {
        let mut rows = Rows(Ui::new(Theme::dark()));
        let mut view = Offscreen::new(400, 400, 1.0, GpuPreference::default()).unwrap();
        let mut time = 0.0;
        view.frame(&mut rows, time).unwrap();
        let mut at = |rows: &mut Rows, x: f32, y: f32| {
            rows.event(Event::PointerMove { x, y });
            for _ in 0..20 {
                time += 0.1;
                view.frame(rows, time).unwrap();
            }
            let mut nodes = Vec::new();
            rows.0.access(&mut nodes);
            nodes.into_iter().filter(|n| n.role == Role::Group).map(|n| n.name).collect::<Vec<_>>()
        };
        assert_eq!(at(&mut rows, 100.0, 230.0), ["second"]);
        // Onto the card, where it lies over the row above.
        assert_eq!(at(&mut rows, 100.0, 180.0), ["second"]);
        assert_eq!(at(&mut rows, 100.0, 250.0), ["third"]);
        // Over the rows its card covers: it stays the only one.
        assert_eq!(at(&mut rows, 100.0, 210.0), ["third"]);
        assert_eq!(at(&mut rows, 100.0, 190.0), ["third"]);
    }

    /// Rows that light up by where the pointer is, a card above the second and
    /// a menu over the third.
    struct Covered {
        ui: Ui,
        glows: [f32; 3],
    }

    impl App for Covered {
        fn event(&mut self, event: Event) -> bool {
            self.ui.event(event)
        }

        fn draw(&mut self, c: &mut Canvas<'_>, info: &FrameInfo<'_>) {
            self.ui.begin(info);
            for (row, name) in ["first", "second", "third"].into_iter().enumerate() {
                let at = Rect::new(20.0, 200.0 + row as f32 * 20.0, 160.0, 20.0);
                let id = crate::core::id(name);
                self.glows[row] = crate::kit::hot_row(&mut self.ui, id, "", at).glow;
                if row == 1 {
                    hover_panel(c, &mut self.ui, id, at, Side::Top, (200.0, 100.0), name, |_, c, a| c.fill(a, Color::WHITE));
                }
            }
            let menu = Rect::new(20.0, 240.0, 80.0, 60.0);
            crate::kit::backing(c, &mut self.ui, crate::core::id("menu"), menu);
            self.ui.end(c);
        }
    }

    #[test]
    fn a_surface_keeps_the_rows_under_it_dark() {
        let mut rows = Covered { ui: Ui::new(Theme::dark()), glows: [0.0; 3] };
        let mut view = Offscreen::new(400, 400, 1.0, GpuPreference::default()).unwrap();
        let mut time = 0.0;
        view.frame(&mut rows, time).unwrap();
        let mut at = |rows: &mut Covered, x: f32, y: f32| {
            rows.event(Event::PointerMove { x, y });
            for _ in 0..20 {
                time += 0.1;
                view.frame(rows, time).unwrap();
            }
            rows.glows.map(|glow| glow > 0.0)
        };
        // Under the menu, and beside it.
        assert_eq!(at(&mut rows, 60.0, 250.0), [false, false, false]);
        assert_eq!(at(&mut rows, 150.0, 250.0), [false, false, true]);
        // The second row's card opens over the first.
        assert_eq!(at(&mut rows, 100.0, 230.0), [false, true, false]);
        assert_eq!(at(&mut rows, 100.0, 210.0), [false, false, false]);
    }
}
