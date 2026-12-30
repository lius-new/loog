//! Layout and display: C37 to C58.

use crate::core::Look;
use crate::kit::{hot, row_fill, Mark};
use crate::core::{part, Behaviour, Id, Node, Ui};
use crate::forms::{self, button, ButtonStyle, Size, Tick, Variant};
use crate::effects::ScrollFade;
use crate::icons::Icon;
use crate::kit::*;
use crate::kit::chevron as chevron_at;
use crate::motion::{channel, HOVER, MOVE, PANEL};
use crate::surfaces::{self, Menu};
use loog_render::{Canvas, Color, Cursor, EdgeFade, Font, Image, ImageStyle, Key, Path, Rect, Role};
use std::time::Duration;

fn still(ui: &mut Ui, id: Id, role: Role, name: &str, r: Rect) {
    ui.add(Node::new(id, role, name, r, Behaviour::Still));
}

/// A turning arc, or a resting one when motion is to be reduced.
pub fn turning(c: &mut Canvas<'_>, ui: &Ui, x: f32, y: f32, radius: f32, color: Color) {
    let turn = if ui.reduced_motion { 0.0 } else { (ui.time * 360.0 % 360.0) as f32 };
    c.stroke_path(&Path::new().arc(x, y, radius, turn, turn + 270.0), (radius / 3.0).max(1.5), color);
    if !ui.reduced_motion {
        c.animate();
    }
}

// ---- C37 Accordion, C45 Collapsible ----------------------------------------------

/// Title, what it reveals, and whether it is disabled.
pub type Fold<'a> = (&'a str, &'a str, bool);

/// Returns the height used. Without \`multiple\`, opening one closes the rest.
pub fn accordion(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, items: &[Fold], multiple: bool, bordered: bool) -> f32 {
    let t = ui.theme;
    if !multiple {
        if let Some(wanted) = (0..items.len()).find(|&i| ui.fired(part(id, i)) && ui.flag(part(id, i))) {
            (0..items.len()).filter(|&i| i != wanted).for_each(|i| ui.set_flag(part(id, i), false));
        }
    }
    // How far each one is unfolded.
    let unfolded: Vec<f32> =
        (0..items.len()).map(|i| ui.ease(part(id, i), channel::SIZE, f32::from(u8::from(ui.flag(part(id, i)))), MOVE)).collect();
    let height: f32 = unfolded.iter().map(|p| (40.0 + 36.0 * p).round()).sum();
    if bordered {
        c.outline(Rect::new(at.x, at.y, at.w, height), t.radius, 1.0, t.background, t.border);
    }
    let pad = if bordered { 12.0 } else { 0.0 };
    let mut y = at.y;
    for (i, &(title, body, disabled)) in items.iter().enumerate() {
        let item = part(id, i);
        let open = ui.flag(item);
        let r = Rect::new(at.x + pad, y, at.w - pad * 2.0, 40.0);
        let mut node = Node::new(item, Role::Button, title, r, Behaviour::Toggle);
        (node.expanded, node.disabled) = (Some(open), disabled);
        let look = ui.add(node);
        let (words, chevron) = lead(ui, r, r.w - 24.0, 8.0);
        c.opacity(if disabled { 0.45 } else { 1.0 }, |c| {
            label(c, ui, words, TEXT, t.foreground, title);
            chevron_at(c, chevron, 16.0, t.muted_foreground, unfolded[i]);
        });
        if look.glow > 0.0 {
            let w = c.text_width(TEXT, title);
            c.fill(Rect::new(words.x, r.y + 30.0, w * look.glow, 1.0), t.foreground);
        }
        ring(c, ui, r, 6.0, look.ring);
        y += 40.0;
        let p = unfolded[i];
        if p > 0.0 {
            let text = Rect::new(r.x, y, r.w, 32.0);
            if open {
                still(ui, part(item, 1), Role::Text, body, text);
            }
            c.clip(Ui::unfolded(Rect::new(r.x, y, r.w, 36.0), p), |c| {
                c.opacity(p, |c| label(c, ui, text, TEXT, t.muted_foreground, body));
            });
            y += (40.0 + 36.0 * p).round() - 40.0;
        }
        if i + 1 < items.len() {
            c.fill(Rect::new(at.x, y - 1.0, at.w, 1.0), t.border);
        }
    }
    height
}

/// How tall an [`accordion_item`] is for now, for who lays out around it.
pub fn item_height(ui: &mut Ui, id: Id, open: bool, head: f32, body: f32) -> f32 {
    head + (body * opened(ui, part(id, 1), open)).round()
}

/// One item of an accordion whose title and content the caller draws: the row
/// that opens it, its arrow, the unfolding and the rule above. `r` is that row;
/// `title` draws in what of it the arrow leaves, `content` in the `body`
/// high block below. Who calls keeps which is open and takes the presses.
/// Returns the height it takes for now.
#[allow(clippy::too_many_arguments)]
pub fn accordion_item(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &str,
    open: bool,
    body: f32,
    title: impl FnOnce(&mut Canvas<'_>, &mut Ui, Rect),
    content: impl FnOnce(&mut Canvas<'_>, &mut Ui, Rect),
) -> f32 {
    let t = ui.theme;
    let look = hot(ui, id, name, r);
    row_fill(c, ui, r, 0.0, look, None);
    c.fill(Rect::new(r.x, r.y, r.w, 1.0), t.border);
    let p = opened(ui, part(id, 1), open);
    chevron_at(c, Rect::new(r.x + r.w - 26.0, r.y, 16.0, r.h), 14.0, t.muted_foreground, p);
    title(c, ui, Rect::new(r.x, r.y, r.w - 24.0, r.h));
    let area = Rect::new(r.x, r.y + r.h, r.w, body);
    folding(c, ui, part(id, 1), open, area, |c, ui| content(c, ui, area));
    r.h + (body * p).round()
}

/// A button that shows or hides what follows. Returns whether it is open.
pub fn collapsible(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, text: &str) -> bool {
    let t = ui.theme;
    let open = ui.flag(id);
    let mut node = Node::new(id, Role::Button, text, r, Behaviour::Toggle);
    node.expanded = Some(open);
    let look = ui.add(node);
    if look.glow > 0.0 {
        c.round(r, 6.0, t.muted.fade(look.glow));
    }
    let (words, chevron) = lead(ui, r.inset(6.0), r.w - 36.0, 8.0);
    label(c, ui, words, TEXT, t.foreground, text);
    icon(c, chevron, Icon::ChevronsUpDown, 14.0, t.muted_foreground);
    ring(c, ui, r, 6.0, look.ring);
    open
}

/// For content that draws itself: how much of a block that has just opened, or
/// with `closing` shut, shows now, 0 to 1. `id` names this one change.
pub fn fold_progress(ui: &mut Ui, id: Id, closing: bool) -> f32 {
    let done = ui.fade(id, channel::SIZE, true, MOVE);
    if closing {
        1.0 - done
    } else {
        done
    }
}

/// A fold in the middle of content that draws itself whole: the block of
/// `height` starting at `top` of `view` shows `p` of the way, and what follows
/// it moves up to meet it. `content` draws everything, the block open, as far
/// below `view` as it is told.
pub fn folding_within(
    c: &mut Canvas<'_>,
    view: Rect,
    top: f32,
    height: f32,
    p: f32,
    mut content: impl FnMut(&mut Canvas<'_>, f32),
) {
    let hidden = height * (1.0 - p);
    let edge = |y: f32| y.clamp(view.y, view.y + view.h);
    let span = |from: f32, to: f32| Rect::new(view.x, edge(from), view.w, edge(to) - edge(from));
    let cut = top + height * p;
    c.clip(span(view.y, top), |c| content(c, hidden));
    c.clip(span(top, cut), |c| c.opacity(p, |c| content(c, hidden)));
    c.clip(span(cut, view.y + view.h), |c| c.shifted(0.0, -hidden, |c| content(c, hidden)));
}

/// A fold of a block that may be far taller than the view. Only what of it is
/// in view moves, so that a long block neither rushes past nor leaves the view
/// blank: what follows rises from the bottom of the view to the block's `top`.
/// `content` draws everything, with the block open or shut as it is told.
pub fn folding_between(
    c: &mut Canvas<'_>,
    view: Rect,
    top: f32,
    height: f32,
    p: f32,
    mut content: impl FnMut(&mut Canvas<'_>, bool),
) {
    let shown = height.min(view.y + view.h - top).max(0.0) * p;
    let edge = |y: f32| y.clamp(view.y, view.y + view.h);
    let span = |from: f32, to: f32| Rect::new(view.x, edge(from), view.w, edge(to) - edge(from));
    let cut = (top + shown).round();
    c.clip(span(view.y, top), |c| content(c, true));
    c.clip(span(top, cut), |c| c.opacity(p, |c| content(c, true)));
    c.clip(span(cut, view.y + view.h), |c| c.shifted(0.0, cut - top, |c| content(c, false)));
}

/// How far something that folds has opened, 0 to 1, moving as `open` changes;
/// for who lays out around it.
pub fn opened(ui: &mut Ui, id: Id, open: bool) -> f32 {
    ui.ease(id, channel::SIZE, f32::from(u8::from(open)), MOVE)
}

/// What a collapsible shows: `content`, which fills `area`, opening and closing
/// as `open` changes. Returns the height it takes for now.
pub fn folding(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    open: bool,
    area: Rect,
    content: impl FnOnce(&mut Canvas<'_>, &mut Ui),
) -> f32 {
    let p = opened(ui, id, open);
    if p <= 0.0 {
        return 0.0;
    }
    let was = ui.ghost;
    ui.ghost |= !open;
    if p >= 1.0 {
        content(c, ui);
    } else {
        ui.clipped(c, Ui::unfolded(area, p), |ui, c| c.opacity(p, |c| content(c, ui)));
    }
    ui.ghost = was;
    (area.h * p).round()
}

// ---- rows of a panel -----------------------------------------------------------

/// The arrow a section or a group of rows folds behind.
fn fold_mark(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, open: bool) {
    let color = ui.theme.muted_foreground;
    disclosure_of(c, ui, id, Rect::new(x - 8.0, y - 8.0, 16.0, 16.0), 14.0, color, open);
}

/// The bar of a section of a panel: arrow, title and a figure after it. `r` is
/// what presses it; who calls takes the press.
#[allow(clippy::too_many_arguments)]
pub fn section_bar(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, title: &str, figure: &str, size: f32, open: bool) {
    let t = ui.theme;
    hot(ui, id, title, r);
    fold_mark(c, ui, part(id, 1), r.x + 14.0, r.y + r.h * 0.5, open);
    let room = (r.w - 30.0).max(0.0);
    c.text_fit(r.x + 26.0, line_top(r, size), room, size, t.muted_foreground, title);
    let x = r.x + 26.0 + c.text_width(size, title) + 6.0;
    if !figure.is_empty() && x + 8.0 < r.x + r.w {
        c.text(x, line_top(r, 10.0), 10.0, t.muted_foreground.fade(0.7), figure);
    }
}

/// The row that heads a group in a list: arrow, the caller's icon, a name, what
/// is said of it in passing and how many are in the group.
pub struct Heading<'a> {
    pub name: &'a str,
    pub detail: &'a str,
    pub count: &'a str,
    pub open: bool,
}

pub fn heading_row(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    o: Heading<'_>,
    mark: impl FnOnce(&mut Canvas<'_>, f32, f32),
) {
    let t = ui.theme;
    let y = r.y + r.h * 0.5;
    fold_mark(c, ui, id, r.x + 15.0, y, o.open);
    mark(c, r.x + 32.0, y);
    let style = Badge { variant: Variant::Secondary, small: true, ..Default::default() };
    let wide = badge_width(c, o.count, style);
    let right = r.x + r.w - 12.0;
    badge(c, ui, part(id, 1), right - wide, y - 8.0, o.count, style);
    let left = r.x + 45.0;
    let room = (right - wide - 8.0 - left).max(0.0);
    c.text_fit(left, line_top(r, t.text), room, t.text, t.foreground, o.name);
    let used = c.text_width(t.text, o.name).min(room);
    if r.w > 260.0 && room - used > 20.0 {
        c.text_fit(left + used + 8.0, line_top(r, 10.0), room - used - 8.0, 10.0, t.muted_foreground, o.detail);
    }
}

/// A numbered line of a list with the part `found` of it lit and kept in sight,
/// however far along the line it is. The chosen one is barred at its start.
pub struct Excerpt<'a> {
    pub number: &'a str,
    pub text: &'a str,
    pub found: std::ops::Range<usize>,
    pub lit: Color,
    pub chosen: bool,
    /// Room left at the end for a button of the caller's.
    pub reserve: f32,
}

pub fn excerpt_row(c: &mut Canvas<'_>, ui: &mut Ui, r: Rect, o: Excerpt<'_>) {
    let t = ui.theme;
    if o.chosen {
        c.fill(Rect::new(r.x, r.y, 2.0, r.h), t.primary);
    }
    let wide = c.text_width(10.0, o.number);
    c.text(r.x + 52.0 - wide, line_top(r, 10.0), 10.0, t.muted_foreground, o.number);

    let raw = o.text.replace('\t', " ");
    let indent = raw.len() - raw.trim_start().len();
    // The indentation goes, unless what was found is in it.
    let cut = if indent <= o.found.start { indent } else { 0 };
    let line = &raw[cut..];
    let from = o.found.start.saturating_sub(cut).min(line.len());
    let to = o.found.end.saturating_sub(cut).min(line.len()).max(from);
    if !line.is_char_boundary(from) || !line.is_char_boundary(to) {
        return;
    }
    let area = Rect::new(r.x + 62.0, r.y, (r.w - 62.0 - o.reserve).max(0.0), r.h);
    // A long line starts far enough back for the find to be a quarter in.
    let mut start = 0;
    if c.text_width(t.text, line) > area.w {
        let target = c.text_width(t.text, &line[..from]) - area.w * 0.25;
        if target > 0.0 {
            for (at, _) in line[..from].char_indices() {
                if c.text_width(t.text, &line[..at]) > target {
                    break;
                }
                start = at;
            }
        }
    }
    // Where words fade, the start fades too and needs no dots.
    let faded = c.fades_overflow() && start > 0;
    let lead = if start > 0 && !faded { "…" } else { "" };
    let shown = format!("{lead}{}", &line[start..]);
    let left = c.text_width(t.text, lead) + c.text_width(t.text, &line[start..from]);
    let wide = c.text_width(t.text, &line[from..to]).max(2.0);
    let start_fade = EdgeFade { left: if faded { 16.0 } else { 0.0 }, ..Default::default() };
    c.clip_fade(area, start_fade, |c| {
        c.fill(Rect::new(area.x + left, r.y + 3.0, wide, r.h - 6.0), o.lit);
        c.text_fit(area.x, line_top(r, t.text), area.w, t.text, t.foreground, &shown);
    });
}

// ---- C38 Alert --------------------------------------------------------------------

/// Returns \`true\` when its action is pressed.
pub fn alert(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, title: &str, text: &str, destructive: bool, action: &str) -> bool {
    let t = ui.theme;
    c.outline(r, t.radius, 1.0, t.card, t.border);
    still(ui, id, Role::Group, title, r);
    let ink = if destructive { t.destructive } else { t.foreground };
    let (mark, rest) = lead(ui, r.inset(12.0), 18.0, 10.0);
    icon(c, Rect::new(mark.x, mark.y, 18.0, 20.0), if destructive { Icon::Alert } else { Icon::Info }, 17.0, ink);
    let room = if action.is_empty() { rest.w } else { rest.w - 90.0 };
    let (words, side) = lead(ui, rest, room, if action.is_empty() { 0.0 } else { 10.0 });
    label(c, ui, Rect::new(words.x, words.y, words.w, 20.0), TEXT, ink, title);
    label(c, ui, Rect::new(words.x, words.y + 22.0, words.w, 18.0), SMALL, t.muted_foreground, text);
    if action.is_empty() {
        return false;
    }
    let style = ButtonStyle { size: Size::Sm, variant: Variant::Outline, ..Default::default() };
    button(c, ui, part(id, 1), Rect::new(side.x, side.y, 80.0, 30.0), action, style)
}

// ---- C39 Aspect Ratio --------------------------------------------------------------

/// The box of \`ratio\` (width over height) that is \`width\` wide.
pub fn aspect_ratio(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, width: f32, ratio: f32, image: &Image, name: &str) -> Rect {
    let r = Rect::new(x, y, width, width / ratio);
    still(ui, id, Role::Image, name, r);
    c.image(r, image, ImageStyle { radius: ui.theme.radius, ..Default::default() });
    r
}

// ---- C40 Avatar ----------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Avatar<'a> {
    pub name: &'a str,
    /// Without one, the initials show.
    pub image: Option<&'a Image>,
    pub size: f32,
    pub badge: bool,
}

pub fn initials(name: &str) -> String {
    name.split_whitespace().take(2).filter_map(|w| w.chars().next()).flat_map(char::to_uppercase).collect()
}

pub fn avatar(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, a: Avatar<'_>) {
    let t = ui.theme;
    let r = Rect::new(x, y, a.size, a.size);
    still(ui, id, Role::Image, a.name, r);
    match a.image {
        Some(image) => c.image(r, image, ImageStyle { radius: a.size * 0.5, ..Default::default() }),
        None => {
            c.round(r, a.size * 0.5, t.muted);
            centered(c, r, a.size * 0.38, t.foreground, &initials(a.name));
        }
    }
    if a.badge {
        let d = a.size * 0.3;
        let (bx, by) = (x + a.size - d * 0.5, y + a.size - d * 0.5);
        c.circle(bx, by, d * 0.5 + 1.5, t.background);
        c.circle(bx, by, d * 0.5, ui.accent(Color::rgb(0x16a34a)));
    }
}

/// Overlapping avatars, the ones past \`most\` counted.
/// `x` is the leading edge: the right one when laying out from the right.
pub fn avatar_group(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, names: &[&str], most: usize) {
    let rtl = ui.rtl;
    let place = |i: usize| if rtl { x - 36.0 - i as f32 * 28.0 } else { x + i as f32 * 28.0 };
    let t = ui.theme;
    let shown = names.len().min(most);
    for (i, name) in names.iter().take(shown).enumerate() {
        let at = place(i);
        let (px, py) = ui.hover_at();
        let over = Rect::new(at, y, 28.0, 36.0).contains(px, py);
        let lift = -5.0 * ui.fade(part(id, i), channel::HOVER, over, HOVER);
        c.shifted(0.0, lift, |c| {
            c.circle(at + 18.0, y + 18.0, 20.0, t.background);
            avatar(c, ui, part(id, i), at, y, Avatar { name, image: None, size: 36.0, badge: false });
        });
    }
    if names.len() > shown {
        let r = Rect::new(place(shown), y, 36.0, 36.0);
        let more = format!("+{}", names.len() - shown);
        c.circle(r.x + 18.0, y + 18.0, 20.0, t.background);
        c.round(r, 18.0, t.muted);
        centered(c, r, SMALL, t.foreground, &more);
        still(ui, part(id, 999), Role::Text, &more, r);
    }
}

// ---- C41 Badge ----------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
pub struct Badge {
    pub variant: Variant,
    pub icon: Option<Icon>,
    pub spinner: bool,
    /// Sixteen tall, for a count set into a row.
    pub small: bool,
    /// A colour of the owner's in place of the variant's: the words in it, on
    /// a soft wash of it.
    pub tint: Option<Color>,
    /// Room before the words for a mark the owner draws over it, such as one
    /// from another set of icons: around 14 from the start, half way down.
    pub lead: bool,
    /// The widest it may be; longer words are cut.
    pub most: Option<f32>,
}

/// How wide [`badge`] is.
pub fn badge_width(c: &mut Canvas<'_>, text: &str, o: Badge) -> f32 {
    let mark = if o.icon.is_some() || o.spinner || o.lead { 16.0 } else { 0.0 };
    let (size, padding, least) = if o.small { (10.0, 10.0, 16.0) } else { (SMALL, 18.0, 0.0) };
    let wide = (c.text_width(size, text).ceil() + mark + padding).max(least);
    o.most.map_or(wide, |most| wide.min(most))
}

/// Returns its width; a \`Link\` one can be pressed.
pub fn badge(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, text: &str, o: Badge) -> f32 {
    let mark = if o.icon.is_some() || o.spinner || o.lead { 16.0 } else { 0.0 };
    let w = badge_width(c, text, o);
    let (size, height) = if o.small { (10.0, 16.0) } else { (SMALL, 22.0) };
    let r = Rect::new(if ui.rtl { x - w } else { x }, y, w, height);
    let link = o.variant == Variant::Link;
    let behaviour = if link { Behaviour::Press } else { Behaviour::Still };
    let look = ui.add(Node::new(id, if link { Role::Link } else { Role::Text }, text, r, behaviour));
    let (mut fill, mut ink, mut border) = forms::colours(ui, o.variant, look);
    if let Some(tint) = o.tint {
        (fill, ink, border) = (ui.theme.background.mix(tint, 0.18), tint, Color::TRANSPARENT);
    }
    c.outline(r, height * 0.5, 1.0, fill, if border == Color::TRANSPARENT { fill } else { border });
    let spot = flip(ui, Rect::new(r.x + 7.0, r.y, 14.0, 22.0), r);
    if o.spinner {
        turning(c, ui, spot.x + 6.0, spot.y + 11.0, 5.0, ink);
    } else if let Some(which) = o.icon {
        icon(c, spot, which, 12.0, ink);
    }
    let (left, top) = if o.small { ((w - mark - c.text_width(size, text)) * 0.5, (height - size * 1.45) * 0.5) } else { (9.0, 2.5) };
    let (x, y) = (r.x + left.max(5.0) + if ui.rtl { 0.0 } else { mark }, r.y + top);
    if o.most.is_some_and(|most| w >= most) {
        c.text_fit(x, y, (w - mark - 10.0).max(0.0), size, ink, text);
    } else {
        c.text(x, y, size, ink, text);
    }
    ring(c, ui, r, height * 0.5, look.ring);
    w
}

// ---- C42 Card -------------------------------------------------------------------------

/// Frame, heading, optional action and footer. Returns where the content goes.
pub fn card(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, title: &str, description: &str, action: &str, footer: &[&str], small: bool) -> Rect {
    let t = ui.theme;
    let pad = if small { 10.0 } else { 18.0 };
    forms::lift(c, r, t.radius + 2.0);
    c.outline(r, t.radius + 2.0, 1.0, t.card, t.border);
    still(ui, id, Role::Group, title, r);
    let inner = r.inset(pad);
    let room = if action.is_empty() { inner.w } else { inner.w - 70.0 };
    let (words, side) = lead(ui, Rect::new(inner.x, inner.y, inner.w, 40.0), room, 0.0);
    label(c, ui, Rect::new(words.x, words.y, words.w, 22.0), if small { TEXT } else { 16.0 }, t.foreground, title);
    label(c, ui, Rect::new(words.x, words.y + 22.0, words.w, 18.0), SMALL, t.muted_foreground, description);
    if !action.is_empty() {
        let style = ButtonStyle { size: Size::Sm, variant: Variant::Link, ..Default::default() };
        button(c, ui, part(id, 1), Rect::new(side.x, side.y, 70.0, 30.0), action, style);
    }
    let mut bottom = inner.y + inner.h;
    if !footer.is_empty() {
        bottom -= 34.0;
        let mut x = inner.x;
        for (i, text) in footer.iter().enumerate() {
            let variant = if i == 0 { Variant::Default } else { Variant::Outline };
            let style = ButtonStyle { size: Size::Sm, variant, ..Default::default() };
            let w = forms::button_width(c, text, style).max(72.0);
            button(c, ui, part(id, 10 + i), flip(ui, Rect::new(x, bottom + 4.0, w, 30.0), inner), text, style);
            x += w + 8.0;
        }
    }
    Rect::new(inner.x, inner.y + 48.0, inner.w, (bottom - inner.y - 56.0).max(0.0))
}

// ---- C43 Carousel ----------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
pub struct Carousel {
    pub vertical: bool,
    pub wraps: bool,
}

/// One slide at a time out of \`count\`. Returns the one shown.
pub fn carousel(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, count: usize, o: Carousel) -> usize {
    let t = ui.theme;
    let (previous, next, area, slid) = (part(id, 1), part(id, 2), part(id, 3), part(id, 4));
    let mut index = ui.number(id) as usize;
    let back = |i: usize| if i > 0 { i - 1 } else if o.wraps { count - 1 } else { 0 };
    let forward = |i: usize| if i + 1 < count { i + 1 } else if o.wraps { 0 } else { i };
    if ui.fired(previous) {
        index = back(index);
    }
    if ui.fired(next) {
        index = forward(index);
    }
    // A pull of a fifth of the slide turns the page.
    let pulled = match (ui.pressed() == Some(area), ui.drag()) {
        (true, Some((from, to))) => {
            let by = if o.vertical { to.1 - from.1 } else { to.0 - from.0 };
            ui.set_number(slid, by);
            by
        }
        _ => {
            let by = ui.number(slid) * if ui.rtl && !o.vertical { -1.0 } else { 1.0 };
            let extent = if o.vertical { r.h } else { r.w };
            if by.abs() > extent * 0.2 {
                index = if by < 0.0 { forward(index) } else { back(index) };
            }
            ui.set_number(slid, 0.0);
            0.0
        }
    };
    ui.set_number(id, index as f32);

    let mut node = Node::new(area, Role::Group, "Carousel", r, Behaviour::Press);
    node.value = Some(format!("Slide {} of {count}", index + 1));
    let (before, after) = match (o.vertical, ui.rtl) {
        (true, _) => (Key::Up, Key::Down),
        (false, false) => (Key::Left, Key::Right),
        (false, true) => (Key::Right, Key::Left),
    };
    node.keys = vec![(before, previous), (after, next)];
    let look = ui.add(node);
    // Where the strip stands, in slides: under the finger while pulled, and
    // gliding to its place when let go.
    let sign = if ui.rtl && !o.vertical { -1.0 } else { 1.0 };
    let extent = if o.vertical { r.h } else { r.w };
    let held = ui.pressed() == Some(area);
    let goal = index as f32 - pulled * sign / extent.max(1.0);
    let stands = ui.ease(area, channel::X, goal, if held { 0.0 } else { PANEL });
    c.clip_round(r, t.radius, |c| {
        c.fill(r, t.muted);
        let from = (stands.floor() - 1.0).max(0.0) as usize;
        for near in from..(stands.ceil() as usize + 2).min(count) {
            let step = (near as f32 - stands) * sign * extent;
            let (dx, dy) = if o.vertical { (0.0, step) } else { (step, 0.0) };
            let slide = r.offset(dx, dy).inset(6.0);
            c.outline(slide, t.radius, 1.0, t.card, t.border);
            centered(c, slide, 36.0, t.foreground, &(near + 1).to_string());
        }
    });
    ring(c, ui, r, t.radius, look.ring);
    let rtl = ui.rtl;
    let side = move |first: bool| {
        if o.vertical {
            Rect::new(r.x + r.w * 0.5 - 16.0, if first { r.y - 38.0 } else { r.y + r.h + 6.0 }, 32.0, 32.0)
        } else {
            let left = first != rtl;
            Rect::new(if left { r.x - 38.0 } else { r.x + r.w + 6.0 }, r.y + r.h * 0.5 - 16.0, 32.0, 32.0)
        }
    };
    let arrows = match (o.vertical, ui.rtl) {
        (true, _) => [Icon::ChevronUp, Icon::ChevronDown],
        (false, false) => [Icon::ChevronLeft, Icon::ChevronRight],
        (false, true) => [Icon::ChevronRight, Icon::ChevronLeft],
    };
    for (first, button_id, name, mark) in [(true, previous, "Previous slide", arrows[0]), (false, next, "Next slide", arrows[1])] {
        let stuck = !o.wraps && if first { index == 0 } else { index + 1 == count };
        let at = side(first);
        let mut node = Node::new(button_id, Role::Button, name, at, Behaviour::Press);
        node.disabled = stuck;
        let look = ui.add(node);
        let style = ButtonStyle { variant: Variant::Outline, icon: Some(mark), disabled: stuck, ..Default::default() };
        forms::face(c, ui, at, "", style, look);
    }
    for i in 0..count {
        let spacing = 12.0;
        let x = r.x + r.w * 0.5 + (i as f32 - (count as f32 - 1.0) * 0.5) * spacing;
        let v = ui.ease(part(id, 100 + i), channel::VALUE, f32::from(u8::from(i == index)), MOVE);
        c.circle(x, r.y + r.h - 14.0, 3.0 + v, t.border.mix(t.foreground, v));
    }
    index
}

// ---- C44 Chart -------------------------------------------------------------------------

/// Grouped bars with a grid, axes, legend, and a readout for the bar pointed
/// at or walked to with the arrows.
pub fn chart(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, labels: &[&str], series: &[(&str, &[f32])]) {
    let t = ui.theme;
    let colours = [t.primary, ui.accent(Color::rgb(0x2563eb)), ui.accent(Color::rgb(0x16a34a))];
    still(ui, id, Role::Group, "Bar chart", r);
    let top = series.iter().flat_map(|s| s.1.iter()).copied().fold(1.0, f32::max);
    let top = (top / 100.0).ceil() * 100.0;
    let plot = Rect::new(r.x + 40.0, r.y + 8.0, r.w - 48.0, r.h - 52.0);
    for step in 0..=4 {
        let y = plot.y + plot.h - plot.h * step as f32 / 4.0;
        c.fill(flip(ui, Rect::new(plot.x, y, plot.w, 1.0), r), t.border);
        let scale = flip(ui, Rect::new(r.x, y - 9.0, 36.0, 18.0), r);
        label(c, ui, scale, SMALL, t.muted_foreground, &format!("{}", top * step as f32 / 4.0));
    }
    let group = plot.w / labels.len() as f32;
    let bar = (group * 0.7) / series.len() as f32;
    let mut readout = None;
    // The bars rise from the axis when the chart turns up.
    let risen = ui.fade(id, channel::SIZE, true, PANEL * 1.5);
    for (i, name) in labels.iter().enumerate() {
        let x = plot.x + group * i as f32 + group * 0.15;
        let under = flip(ui, Rect::new(x, plot.y + plot.h + 4.0, group * 0.7, 18.0), r);
        centered(c, under, SMALL, t.muted_foreground, name);
        for (s, &(series_name, values)) in series.iter().enumerate() {
            let value = values[i];
            let h = plot.h * value / top;
            let shape = flip(ui, Rect::new(x + bar * s as f32 + 1.0, plot.y + plot.h - h, bar - 2.0, h), r);
            let item = part(id, s * 100 + i);
            let mut node = Node::new(item, Role::ListItem, &format!("{name} {series_name}"), shape, Behaviour::Press);
            node.value = Some(format!("{value}"));
            // One row: the arrows walk the bars in order.
            node.columns = (labels.len() * series.len()).max(2);
            let look = ui.add(node);
            let fill = colours[s % colours.len()];
            let tall = (shape.h * risen).round();
            let bar_now = Rect::new(shape.x, shape.y + shape.h - tall, shape.w, tall);
            c.corners(bar_now, [4.0, 4.0, 0.0, 0.0], &loog_render::Paint::Solid(fill.fade(1.0 - 0.25 * look.glow)));
            if look.hover || look.focused {
                readout = Some((shape, format!("{name} {series_name}: {value}")));
            }
            ring(c, ui, shape, 4.0, look.ring);
        }
    }
    let mut x = plot.x;
    for (s, &(name, _)) in series.iter().enumerate() {
        let swatch = flip(ui, Rect::new(x, r.y + r.h - 14.0, 10.0, 10.0), r);
        c.round(swatch, 2.0, colours[s % colours.len()]);
        let w = c.text_width(SMALL, name);
        let words = flip(ui, Rect::new(x + 16.0, r.y + r.h - 18.0, w, 18.0), r);
        c.text(words.x, words.y, SMALL, t.foreground, name);
        x += w + 40.0;
    }
    let p = ui.fade(part(id, 9001), channel::SHOW, readout.is_some(), MOVE);
    if let Some((shape, text)) = readout {
        let w = c.text_width(SMALL, &text) + 20.0;
        let at = Rect::new((shape.x + shape.w * 0.5 - w * 0.5).max(r.x), (shape.y - 30.0).max(r.y), w, 26.0);
        ui.later(move |ui, c| {
            ui.arriving(c, p, 0.0, 6.0, |ui, c| {
                surface(c, ui, at);
                still(ui, part(id, 9000), Role::Text, &text, at);
                c.text(at.x + 10.0, at.y + 4.0, SMALL, ui.theme.foreground, &text);
            });
        });
    }
}

// ---- C46 Data Table, C57 Table -------------------------------------------------------

/// The wash behind the row the pointer is on, over one `chosen` as far as that.
fn under_pointer(c: &mut Canvas<'_>, ui: &mut Ui, row: Id, r: Rect, chosen: f32) {
    let (x, y) = ui.hover_at();
    let glow = ui.fade(row, channel::HOVER, r.contains(x, y), HOVER);
    let strength = chosen.max(0.6 * glow);
    if strength > 0.0 {
        c.fill(r, ui.theme.muted.fade(strength));
    }
}

/// A plain table with a caption, a header, rows and a footer.
pub fn table(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, caption: &str, head: &[&str], rows: &[&[&str]], footer: (&str, &str), actions: &[Menu<'_>]) {
    let t = ui.theme;
    let extra = if actions.is_empty() { 0.0 } else { 40.0 };
    let width = (at.w - extra) / head.len() as f32;
    let height = 30.0 * (rows.len() + 2) as f32;
    still(ui, id, Role::Group, caption, Rect::new(at.x, at.y, at.w, height));
    let cell = |ui: &Ui, col: usize, y: f32| flip(ui, Rect::new(at.x + 8.0 + width * col as f32, y, width - 16.0, 30.0), at);
    for (i, name) in head.iter().enumerate() {
        label(c, ui, cell(ui, i, at.y), SMALL, t.muted_foreground, name);
    }
    for (row, cells) in rows.iter().enumerate() {
        let y = at.y + 30.0 * (row + 1) as f32;
        under_pointer(c, ui, part(id, 2000 + row), Rect::new(at.x, y, at.w, 30.0), 0.0);
        c.fill(Rect::new(at.x, y, at.w, 1.0), t.border);
        for (i, text) in cells.iter().enumerate() {
            label(c, ui, cell(ui, i, y), TEXT, t.foreground, text);
        }
        still(ui, part(id, row), Role::ListItem, &cells.join(" "), flip(ui, Rect::new(at.x, y, at.w - extra, 30.0), at));
        if !actions.is_empty() {
            let trigger = part(id, 500 + row);
            let popup = part(trigger, 100);
            let spot = flip(ui, Rect::new(at.x + at.w - 32.0, y + 2.0, 26.0, 26.0), at);
            let mut node = Node::new(trigger, Role::Button, &format!("Actions for {}", cells[0]), spot, Behaviour::Open(popup));
            node.expanded = Some(ui.is_open(popup));
            let look = ui.add(node);
            icon(c, spot, Icon::Dots, 16.0, t.foreground);
            ring(c, ui, spot, 6.0, look.ring);
            if ui.showing(popup) {
                surfaces::menu_at(ui, popup, spot, actions);
            }
        }
    }
    let mut y = at.y + 30.0 * (rows.len() + 1) as f32;
    if footer != ("", "") {
        c.fill(Rect::new(at.x, y, at.w, 30.0), t.muted);
        label(c, ui, cell(ui, 0, y), TEXT, t.foreground, footer.0);
        label(c, ui, cell(ui, head.len() - 1, y), TEXT, t.foreground, footer.1);
        y += 30.0;
    }
    let note = Rect::new(at.x, y + 4.0, at.w, 20.0);
    centered(c, note, SMALL, t.muted_foreground, caption);
}

pub struct Row<'a> {
    pub cells: [&'a str; 3],
    pub amount: f32,
}

/// Filtering, sorting by a header, paging, hiding columns, choosing rows and a
/// menu on each row.
pub fn data_table(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, at: Rect, head: [&str; 3], rows: &[Row<'_>], actions: &[Menu<'_>]) {
    let t = ui.theme;
    let filter = part(id, 1);
    let query = ui.text(filter).to_lowercase();
    let entry = forms::Entry { name: "Filter", placeholder: "Filter…", ..Default::default() };
    forms::input(c, ui, filter, flip(ui, Rect::new(at.x, at.y, 220.0, 34.0), at), entry);

    // Which columns show.
    let columns = part(id, 2);
    let popup = part(columns, 100);
    let r = flip(ui, Rect::new(at.x + at.w - 90.0, at.y, 90.0, 34.0), at);
    surfaces::opener(c, ui, columns, r, "Columns", popup);
    let hidden: Vec<bool> = (0..3).map(|i| ui.flag(part(id, 10 + i))).collect();
    if ui.showing(popup) {
        let area = beside(ui, r, (160.0, 100.0), crate::overlay::Side::Bottom);
        let names = head.map(str::to_string);
        ui.popup(popup, area, move |ui, c| {
            backing(c, ui, popup, area);
            for (i, name) in names.iter().enumerate() {
                let item = part(id, 10 + i);
                let r = Rect::new(area.x + 8.0, area.y + 6.0 + i as f32 * 30.0, area.w - 16.0, 28.0);
                let on = !ui.flag(item);
                let mut node = Node::new(item, Role::MenuItem, &format!("Show {name}"), r, Behaviour::Toggle);
                node.checked = Some(on);
                let look = ui.add(node);
                let strength = if look.focused { 1.0 } else { look.glow };
                if strength > 0.0 {
                    c.round(r, 6.0, ui.theme.muted.fade(strength));
                }
                if on {
                    icon(c, Rect::new(r.x, r.y, 22.0, r.h), Icon::Check, 12.0, ui.theme.foreground);
                }
                label(c, ui, Rect::new(r.x + 26.0, r.y, r.w - 26.0, r.h), TEXT, ui.theme.foreground, name);
            }
        });
    }

    let mut shown: Vec<usize> =
        (0..rows.len()).filter(|&i| rows[i].cells[0].to_lowercase().contains(&query)).collect();
    // Sorting: column + 1, negative when descending.
    let order = part(id, 3);
    for i in 0..3 {
        if ui.fired(part(id, 20 + i)) {
            let now = ui.number(order);
            ui.set_number(order, if now == (i + 1) as f32 { -now } else { (i + 1) as f32 });
        }
    }
    let by = ui.number(order);
    if by != 0.0 {
        let col = by.abs() as usize - 1;
        shown.sort_by(|&a, &b| {
            let o = if col == 2 { rows[a].amount.total_cmp(&rows[b].amount) } else { rows[a].cells[col].cmp(rows[b].cells[col]) };
            if by < 0.0 { o.reverse() } else { o }
        });
    }

    // Paging.
    let per = part(id, 4);
    let size = [10usize, 20, 50][(ui.number(part(per, 101)) as usize).saturating_sub(1).min(2)];
    let pages = shown.len().div_ceil(size).max(1);
    let page_id = part(id, 5);
    let (previous, next) = (part(id, 6), part(id, 7));
    let mut page = ui.number(page_id) as usize;
    if ui.fired(previous) {
        page = page.saturating_sub(1);
    }
    if ui.fired(next) {
        page += 1;
    }
    page = page.min(pages - 1);
    ui.set_number(page_id, page as f32);
    let visible: Vec<usize> = shown.iter().skip(page * size).take(size).copied().collect();

    // Choosing rows.
    let all = part(id, 8);
    if ui.fired(all) {
        let on = ui.flag(all);
        visible.iter().for_each(|&i| ui.set_flag(part(id, 1000 + i), on));
    } else {
        let every = !visible.is_empty() && visible.iter().all(|&i| ui.flag(part(id, 1000 + i)));
        ui.set_flag(all, every);
    }

    let top = at.y + 44.0;
    let cols: Vec<usize> = (0..3).filter(|&i| !hidden[i]).collect();
    let width = (at.w - 80.0) / cols.len().max(1) as f32;
    let cell = |ui: &Ui, col: usize, y: f32| flip(ui, Rect::new(at.x + 36.0 + width * col as f32, y, width - 8.0, 28.0), at);
    let tick = |ui: &Ui, y: f32| flip(ui, Rect::new(at.x + 4.0, y + 2.0, 24.0, 24.0), at);
    forms::checkbox(c, ui, all, tick(ui, top), "", Tick::default());
    ui.rename(all, "Choose all");
    for (n, &i) in cols.iter().enumerate() {
        let r = cell(ui, n, top);
        let header = part(id, 20 + i);
        let mut node = Node::new(header, Role::Button, head[i], r, Behaviour::Press);
        node.value = (by.abs() as usize == i + 1).then(|| if by > 0.0 { "ascending".into() } else { "descending".into() });
        let look = ui.add(node);
        label(c, ui, r, SMALL, t.muted_foreground.mix(t.foreground, look.glow), head[i]);
        if by.abs() as usize == i + 1 {
            let w = c.text_width(SMALL, head[i]);
            let mark = flip(ui, Rect::new(r.x + w + 4.0, r.y, 14.0, r.h), r);
            icon(c, mark, if by > 0.0 { Icon::ArrowUp } else { Icon::ArrowDown }, 12.0, t.foreground);
        }
        ring(c, ui, r, 4.0, look.ring);
    }
    // The rows scroll if the page is longer than the space.
    let body = Rect::new(at.x, top + 30.0, at.w, (at.h - 116.0).max(60.0));
    let offset = ui.region(part(id, 9), body, visible.len() as f32 * 28.0);
    ui.clipped(c, body, |ui, c| {
        for (row, &i) in visible.iter().enumerate() {
            let y = body.y + row as f32 * 28.0 - offset;
            if y + 28.0 < body.y || y > body.y + body.h {
                continue;
            }
            let item = part(id, 1000 + i);
            let chosen = ui.ease(item, channel::VALUE, f32::from(u8::from(ui.flag(item))), MOVE);
            under_pointer(c, ui, part(id, 4000 + i), Rect::new(at.x, y, at.w, 28.0), chosen);
            c.fill(Rect::new(at.x, y, at.w, 1.0), t.border);
            forms::checkbox(c, ui, item, tick(ui, y), "", Tick::default());
            ui.rename(item, &format!("Choose {}", rows[i].cells[0]));
            for (n, &col) in cols.iter().enumerate() {
                label(c, ui, cell(ui, n, y), TEXT, t.foreground, rows[i].cells[col]);
            }
            still(ui, part(id, 2000 + i), Role::ListItem, &rows[i].cells.join(" "), flip(ui, Rect::new(at.x + 36.0, y, at.w - 80.0, 28.0), at));
            let trigger = part(id, 3000 + i);
            let popup = part(trigger, 100);
            let spot = flip(ui, Rect::new(at.x + at.w - 32.0, y + 1.0, 26.0, 26.0), at);
            let mut node = Node::new(trigger, Role::Button, &format!("Actions for {}", rows[i].cells[0]), spot, Behaviour::Open(popup));
            node.expanded = Some(ui.is_open(popup));
            let look = ui.add(node);
            icon(c, spot, Icon::Dots, 16.0, t.foreground);
            ring(c, ui, spot, 6.0, look.ring);
            if ui.showing(popup) {
                surfaces::menu_at(ui, popup, spot, actions);
            }
        }
    });

    let y = at.y + at.h - 34.0;
    let chosen = (0..rows.len()).filter(|&i| ui.flag(part(id, 1000 + i))).count();
    let summary = format!("{chosen}/{} chosen · {}/{pages}", shown.len(), page + 1);
    label(c, ui, flip(ui, Rect::new(at.x, y, (at.w - 308.0).min(240.0), 34.0), at), SMALL, t.muted_foreground, &summary);
    let sizes = [forms::Item::Option("10 a page"), forms::Item::Option("20 a page"), forms::Item::Option("50 a page")];
    if ui.number(part(per, 101)) == 0.0 {
        ui.set_number(part(per, 101), 1.0);
    }
    let r = flip(ui, Rect::new(at.x + at.w - 300.0, y, 120.0, 32.0), at);
    forms::select(c, ui, per, r, "Rows a page", "", &sizes, forms::Entry::default());
    for (i, (button_id, text, off)) in
        [(previous, "Previous", page == 0), (next, "Next", page + 1 >= pages)].into_iter().enumerate()
    {
        let r = flip(ui, Rect::new(at.x + at.w - 170.0 + i as f32 * 86.0, y, 80.0, 32.0), at);
        let style = ButtonStyle { size: Size::Sm, variant: Variant::Outline, disabled: off, ..Default::default() };
        button(c, ui, button_id, r, text, style);
    }
}

// ---- C48 Empty, C49 Item, C50 Kbd ------------------------------------------------------

/// How the top of an [`empty`] state looks, for one whose actions the caller
/// lays out itself.
#[derive(Clone, Copy)]
pub struct EmptyHead {
    /// The side of the square under the mark, and its corners and colours.
    pub spot: f32,
    pub radius: f32,
    pub fill: Color,
    pub border: Color,
    /// The size, colour and face of the title.
    pub title: (f32, Color, Font),
    /// The size and colour of the lines under it.
    pub text: (f32, Color),
    /// How far below the square's top the title and the first line begin, and
    /// how far apart the lines are.
    pub rows: (f32, f32, f32),
}

/// The mark, the title and the lines of an empty state, centred in `r`.
/// `mark` draws about the middle of the square.
pub fn empty_head(c: &mut Canvas<'_>, r: Rect, head: EmptyHead, mark: impl FnOnce(&mut Canvas<'_>, f32, f32), title: &str, lines: &[&str]) {
    let spot = Rect::new(r.x + r.w * 0.5 - head.spot * 0.5, r.y, head.spot, head.spot);
    c.outline(spot, head.radius, 1.0, head.fill, head.border);
    let (x, y) = spot.center();
    mark(c, x, y);
    let (size, ink, face) = head.title;
    let (at, first, step) = head.rows;
    c.font(face, |c| centered(c, Rect::new(r.x, r.y + at, r.w, step.max(size + 4.0)), size, ink, title));
    for (i, line) in lines.iter().enumerate() {
        centered(c, Rect::new(r.x, r.y + first + i as f32 * step, r.w, step), head.text.0, head.text.1, line);
    }
}

/// What to show where there is nothing: media, words and what to do about it.
pub fn empty(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, mark: Icon, title: &str, text: &str, actions: &[&str], filled: bool) -> Option<usize> {
    let t = ui.theme;
    if filled {
        c.round(r, t.radius, t.muted);
    } else {
        c.dashed(r, t.radius, 1.0, 5.0, 4.0, 0.0, &loog_render::Paint::Solid(t.border));
    }
    still(ui, id, Role::Group, title, r);
    let ground = if filled { t.background } else { t.muted };
    let head = EmptyHead {
        spot: 40.0,
        radius: 8.0,
        fill: ground,
        border: ground,
        title: (16.0, t.foreground, Font::default()),
        text: (SMALL, t.muted_foreground),
        rows: (64.0, 88.0, 18.0),
    };
    let top = Rect::new(r.x, r.y + 16.0, r.w, r.h - 16.0);
    empty_head(c, top, head, |c, x, y| crate::icons::draw(c, mark, x, y, 20.0, t.foreground), title, &[text]);
    let mut pressed = None;
    let widths: Vec<f32> = actions.iter().map(|a| c.text_width(TEXT, a) + 28.0).collect();
    let mut x = r.x + (r.w - widths.iter().sum::<f32>() - 8.0 * actions.len().saturating_sub(1) as f32) * 0.5;
    for (i, action) in actions.iter().enumerate() {
        let variant = if i == 0 { Variant::Default } else { Variant::Outline };
        let style = ButtonStyle { size: Size::Sm, variant, ..Default::default() };
        let at = flip(ui, Rect::new(x, r.y + 130.0, widths[i], 30.0), r);
        if button(c, ui, part(id, i), at, action, style) {
            pressed = Some(i);
        }
        x += widths[i] + 8.0;
    }
    pressed
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Surface {
    #[default]
    Plain,
    Outline,
    Muted,
}

pub enum Media<'a> {
    Icon(Icon),
    Avatar(&'a str),
    Image(&'a Image),
}

/// A row of media, title, description and an action. As a link the whole row
/// can be pressed. Returns \`true\` when it, or its action, was.
pub fn item(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, media: Media<'_>, title: &str, text: &str, surface_kind: Surface, action: &str, link: bool) -> bool {
    let t = ui.theme;
    let behaviour = if link { Behaviour::Press } else { Behaviour::Still };
    let fired = link && ui.fired(id);
    let look = ui.add(Node::new(id, if link { Role::Link } else { Role::ListItem }, title, r, behaviour));
    match surface_kind {
        Surface::Plain => {}
        Surface::Outline => c.outline(r, t.radius, 1.0, t.background, t.border),
        Surface::Muted => c.round(r, t.radius, t.muted),
    }
    if look.glow > 0.0 && link {
        c.round(r, t.radius, t.muted.fade(look.glow));
    }
    let small = r.h < 48.0;
    let size = if small { 20.0 } else { 36.0 };
    let (spot, rest) = lead(ui, r.inset(if small { 6.0 } else { 10.0 }), size, 10.0);
    let spot = Rect::new(spot.x, r.y + (r.h - size) * 0.5, size, size);
    match media {
        Media::Icon(which) => icon(c, spot, which, size * 0.55, t.foreground),
        Media::Avatar(name) => {
            c.round(spot, size * 0.5, t.muted);
            centered(c, spot, size * 0.4, t.foreground, &initials(name));
        }
        Media::Image(image) => c.image(spot, image, ImageStyle { radius: 6.0, ..Default::default() }),
    }
    let room = if action.is_empty() { rest.w } else { rest.w - 80.0 };
    let (words, side) = lead(ui, rest, room, 0.0);
    let two = !small && !text.is_empty();
    let title_at = Rect::new(words.x, if two { r.y + r.h * 0.5 - 19.0 } else { r.y }, words.w, if two { 20.0 } else { r.h });
    label(c, ui, title_at, TEXT, t.foreground, title);
    if two {
        label(c, ui, Rect::new(words.x, r.y + r.h * 0.5 + 1.0, words.w, 18.0), SMALL, t.muted_foreground, text);
    }
    ring(c, ui, r, t.radius, look.ring);
    if action.is_empty() {
        return fired;
    }
    let style = ButtonStyle { size: Size::Xs, variant: Variant::Outline, ..Default::default() };
    let at = Rect::new(side.x + side.w - 70.0, r.y + (r.h - 24.0) * 0.5, 70.0, 24.0);
    button(c, ui, part(id, 1), flip(ui, at, side), action, style) || fired
}

/// Key caps side by side, a chord. Returns the width.
/// `x` is the leading edge. Returns the width.
pub fn kbd_group(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, keys: &[&str]) -> f32 {
    let rtl = ui.rtl;
    let place = |from: f32, w: f32| if rtl { x + x - from - w } else { from };
    let mut at = x;
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            let w = c.text_width(SMALL, "+");
            c.text(place(at, w), y + 2.0, SMALL, ui.theme.muted_foreground, "+");
            at += w + 4.0;
        }
        let w = (c.text_width(SMALL, key) + 10.0).max(22.0);
        forms::kbd(c, ui, Rect::new(place(at, w), y, w, 22.0), key);
        at += w + 4.0;
    }
    still(ui, id, Role::Text, &keys.join("+"), Rect::new(place(x, at - x), y, at - x, 22.0));
    at - x
}

/// The keys of a shortcut such as `Ctrl+Shift+P`, each on a cap of its own,
/// ending at `right` and centred on the line `middle`. Returns the width.
pub fn kbd_caps(c: &mut Canvas<'_>, ui: &Ui, right: f32, middle: f32, shortcut: &str) -> f32 {
    let mut at = right;
    for key in shortcut.split(['+', ' ']).filter(|key| !key.is_empty()).rev() {
        let wide = (c.text_width(SMALL, key) + 10.0).max(18.0);
        forms::kbd(c, ui, Rect::new(at - wide, middle - 9.0, wide, 18.0), key);
        at -= wide + 4.0;
    }
    (right - at - 4.0).max(0.0)
}

/// [`kbd_caps`] starting at `x`, the strokes of a chord such as
/// `Ctrl+K Ctrl+S` set further apart than the keys of one. Returns the width.
pub fn kbd_caps_from(c: &mut Canvas<'_>, ui: &Ui, x: f32, middle: f32, shortcut: &str, ink: Color) -> f32 {
    let mut at = x;
    for (stroke, keys) in shortcut.split(' ').filter(|stroke| !stroke.is_empty()).enumerate() {
        if stroke > 0 {
            at += 6.0;
        }
        for key in keys.split('+').filter(|key| !key.is_empty()) {
            let wide = (c.text_width(SMALL, key) + 10.0).max(18.0);
            forms::kbd_inked(c, ui, Rect::new(at, middle - 9.0, wide, 18.0), key, ink);
            at += wide + 4.0;
        }
    }
    (at - x - 4.0).max(0.0)
}

// ---- C51 Progress, C52 Resizable ----------------------------------------------------

pub fn progress(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, name: &str, value: f32) {
    let t = ui.theme;
    let value = value.clamp(0.0, 100.0);
    let bar = Rect::new(r.x, r.y + r.h - 8.0, r.w, 8.0);
    let mut node = Node::new(id, Role::ProgressBar, name, bar, Behaviour::Still);
    node.value = Some(format!("{value:.0}%"));
    ui.add(node);
    if r.h > 16.0 {
        let line = Rect::new(r.x, r.y, r.w, r.h - 12.0);
        label(c, ui, line, TEXT, t.foreground, name);
        let text = format!("{value:.0}%");
        let w = c.text_width(TEXT, &text);
        c.text(if ui.rtl { r.x } else { r.x + r.w - w }, r.y, TEXT, t.muted_foreground, &text);
    }
    progress_bar(c, ui, id, bar, value / 100.0, 4.0, t.muted);
}

/// The line between two panes of `span` and the bar on its middle, as
/// [`resizable`] draws them, for a split the caller drags. `at` is where the
/// line's middle lies, and `held` how far the pointer has hold of it, 0 to 1.
/// Returns where the bar rests, or with [`Ui::plain_splits`], which draws the
/// line alone, where the line lies.
pub fn split_grip(c: &mut Canvas<'_>, ui: &Ui, span: Rect, at: f32, vertical: bool, held: f32) -> Rect {
    let t = ui.theme;
    // Measured in whole pixels of the screen, so that as much of the bar shows
    // on either side of the line at any scale.
    let scale = c.scale();
    let dots = |v: f32| (v * scale).round().max(1.0);
    let (thick, side) = (dots(1.0), dots(2.0));
    // Where a separator drawn at the same place has its pixels.
    let at = ((at - 0.5) * scale).round() / scale;
    let (thin, wide) = (thick / scale, (thick + side * 2.0) / scale);
    let line = if vertical { Rect::new(span.x, at, span.w, thin) } else { Rect::new(at, span.y, thin, span.h) };
    if ui.plain_splits {
        c.fill(line, t.border.mix(t.primary, held));
        return line;
    }
    c.fill(line, t.border);
    // A slim bar: the handle around it, not the bar, is what takes hold.
    let (cx, cy) = span.center();
    let across = at - side / scale;
    let grip = if vertical {
        Rect::new(cx - 14.0, across, 28.0f32.min(span.w), wide)
    } else {
        Rect::new(across, cy - 14.0, wide, 28.0f32.min(span.h))
    };
    let shown = grip.inset(-held);
    c.round(shown, shown.w.min(shown.h) * 0.5, t.border.mix(t.muted_foreground, held));
    grip
}

/// Two panes and the handle between them. Returns both.
pub fn resizable(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, name: &str, vertical: bool) -> (Rect, Rect) {
    let t = ui.theme;
    let value = ui.number_or(id, 50.0);
    // A slider counts upwards, the split downwards.
    let split = if vertical { 100.0 - value } else { value } / 100.0;
    let (first, second, handle) = if vertical {
        let at = r.y + r.h * split;
        (
            Rect::new(r.x, r.y, r.w, at - r.y - 3.0),
            Rect::new(r.x, at + 3.0, r.w, r.y + r.h - at - 3.0),
            Rect::new(r.x, at - 5.0, r.w, 10.0),
        )
    } else {
        let at = r.x + r.w * split;
        let a = Rect::new(r.x, r.y, at - r.x - 3.0, r.h);
        let b = Rect::new(at + 3.0, r.y, r.x + r.w - at - 3.0, r.h);
        (flip(ui, a, r), flip(ui, b, r), flip(ui, Rect::new(at - 5.0, r.y, 10.0, r.h), r))
    };
    c.outline(r, t.radius, 1.0, t.background, t.border);
    let behaviour = Behaviour::Slide { min: 15.0, max: 85.0, step: 1.0, vertical };
    let mut node = Node::new(id, Role::Slider, name, handle, behaviour);
    (node.value, node.track) = (Some(format!("{value:.0}")), Some(r));
    let look = ui.add(node);
    if look.hover || look.pressed {
        ui.set_cursor(if vertical { Cursor::ResizeVertical } else { Cursor::ResizeHorizontal });
    }
    let (cx, cy) = handle.center();
    let held = look.glow.max(look.down);
    let grip = split_grip(c, ui, r, if vertical { cy } else { cx }, vertical, held);
    ring(c, ui, grip, 2.0, look.ring);
    (first, second)
}

// ---- Fade Box --------------------------------------------------------------------------

/// What a [`fade_box`] holds.
#[derive(Clone, Copy)]
pub struct FadeBox {
    /// The width and height the content takes, however little of it shows.
    pub content: (f32, f32),
    pub fade: ScrollFade,
    /// Whether the wheel moves through what runs past. It goes down where the
    /// content is too tall, and across where it is only too wide.
    pub scrolls: bool,
}

impl FadeBox {
    pub fn new(width: f32, height: f32) -> FadeBox {
        FadeBox { content: (width, height), fade: ScrollFade::BOTH, scrolls: true }
    }

    /// Cut off where it is: nothing moves.
    pub fn still(self) -> FadeBox {
        FadeBox { scrolls: false, ..self }
    }

    pub fn fade(self, fade: ScrollFade) -> FadeBox {
        FadeBox { fade, ..self }
    }
}

/// A container with no looks of its own, for anything that may not fit, words
/// and controls alike: what runs past it fades out at that edge, to the sides,
/// above and below, instead of being cut off hard. An edge with nothing beyond
/// it stays sharp, and what is out of sight cannot be pressed.
///
/// `content` draws into the rect it is given, at least as large as `r`, which
/// lies as far off as the box is scrolled.
pub fn fade_box(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    how: FadeBox,
    content: impl FnOnce(&mut Canvas<'_>, &mut Ui, Rect),
) {
    let (width, height) = how.content;
    let (wide, tall) = (width > r.w + 0.5, height > r.h + 0.5);
    let offset = match (how.scrolls, tall, wide) {
        (true, true, _) => (0.0, ui.region(id, r, height)),
        (true, false, true) => (ui.region_across(id, r, width), 0.0),
        _ => (0.0, 0.0),
    };
    // A fade comes and goes within what there is to scroll, so that even a
    // little too much is faded in full.
    let edges = |offset: f32, content: f32, view: f32| {
        let reveal = how.fade.reveal.min(content - view);
        ScrollFade { reveal, ..how.fade }.edges(offset, content, view)
    };
    let (across, down) = (edges(offset.0, width, r.w), edges(offset.1, height, r.h));
    let width = width.max(r.w);
    let x = if ui.rtl { r.x + r.w - width + offset.0 } else { r.x - offset.0 };
    let at = Rect::new(x, r.y - offset.1, width, height.max(r.h));
    let outer = ui.sought.take();
    ui.faded(c, r, false, down, |ui, c| {
        ui.faded(c, r, true, across, |ui, c| content(c, ui, at));
    });
    // What the keyboard is on is brought into sight.
    let inner = std::mem::replace(&mut ui.sought, outer);
    let Some(seek) = inner.filter(|_| how.scrolls && (tall || wide)) else { return };
    let (from, size, length, view) = if tall {
        (seek.y - at.y, seek.h, at.h, r.h)
    } else {
        let from = if ui.rtl { at.x + at.w - (seek.x + seek.w) } else { seek.x - at.x };
        (from, seek.w, at.w, r.w)
    };
    let shown = if tall { offset.1 } else { offset.0 };
    if (from < shown || from + size > shown + view) && ui.scroll(id).reveal(from - 8.0, from + size + 8.0, length, view) {
        c.animate();
    }
}

/// One line of words in `r` which, where it does not fit, fades out at its
/// end: neither cut off hard nor ending in dots. Returns whether it ran over,
/// for a caller that offers the whole of it some other way.
pub fn fade_text(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, size: f32, color: Color, text: &str) -> bool {
    let width = c.text_width(size, text);
    still(ui, id, Role::Text, text, r);
    // Where nothing may fade, the dots say that there is more.
    let before = c.fade_overflow(!ui.high_contrast);
    c.text_fit(r.x, line_top(r, size), r.w, size, color, text);
    c.fade_overflow(before);
    width > r.w + 0.5
}

// ---- C53 Scroll Area -------------------------------------------------------------------

/// Draws \`content\` (handed its top left corner) through a window that scrolls,
/// with a bar that can be dragged and arrow keys while focused.
#[allow(clippy::too_many_arguments)]
pub fn scroll_area(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &str,
    length: f32,
    across: bool,
    content: impl FnOnce(&mut Canvas<'_>, &mut Ui, f32, f32),
) {
    scroll_area_faded(c, ui, id, r, name, length, across, ScrollFade::NONE, content);
}

/// A [`scroll_area`] whose content fades at the ends there is more behind.
#[allow(clippy::too_many_arguments)]
pub fn scroll_area_faded(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    name: &str,
    length: f32,
    across: bool,
    fade: ScrollFade,
    content: impl FnOnce(&mut Canvas<'_>, &mut Ui, f32, f32),
) {
    let t = ui.theme;
    let view = if across { r.w } else { r.h };
    let thumb_id = part(id, 1);
    let most = (length - view).max(0.0);
    let size = (view * view / length.max(view)).max(24.0);
    // Dragging the thumb, measured from where it was when taken hold of.
    if let (true, Some((from, to))) = (ui.pressed() == Some(thumb_id), ui.drag()) {
        let held = part(id, 2);
        if ui.number(held) == 0.0 {
            let now = ui.scroll(id).offset;
            ui.set_number(held, now + 1.0);
        }
        let start = ui.number(held) - 1.0;
        let by = match across {
            true if ui.rtl => from.0 - to.0,
            true => to.0 - from.0,
            false => to.1 - from.1,
        };
        ui.scroll(id).offset = (start + by * most / (view - size).max(1.0)).clamp(0.0, most);
    } else {
        ui.set_number(part(id, 2), 0.0);
    }
    c.outline(r, t.radius, 1.0, t.background, t.border);
    let offset = if across { ui.region_across(id, r, length) } else { ui.region(id, r, length) };
    let mut node = Node::new(id, Role::Group, name, r, Behaviour::Press);
    node.value = Some(format!("{offset:.0}"));
    let look = ui.add(node);
    ui.faded(c, r.inset(1.0), across, fade.edges(offset, length, view), |ui, c| {
        let (x, y) = if across { (r.x - offset, r.y) } else { (r.x, r.y - offset) };
        content(c, ui, x, y);
    });
    ring(c, ui, r, t.radius, look.ring);
    if most > 0.0 {
        let thumb = thumb_of(r, length, offset, across);
        let shown = bar_shown(ui, thumb_id, r);
        let thumb = flip(ui, thumb, r);
        let mut node = Node::new(thumb_id, Role::Slider, &format!("{name} scrollbar"), thumb, Behaviour::Press);
        // The keys that scroll belong to the region.
        node.forward = Some(id);
        let look = ui.add(node);
        let held = look.glow.max(look.down);
        c.opacity(shown, |c| paint_thumb(c, t.border.mix(t.muted_foreground, held), thumb, across, held));
    }
}

/// How far a bar of `view` shows: always, or with [`Ui::bars_on_hover`] only
/// while the pointer is over the view or has hold of the thumb, fading between.
fn bar_shown(ui: &mut Ui, id: Id, view: Rect) -> f32 {
    if !ui.bars_on_hover {
        return 1.0;
    }
    ui.watch(view);
    // While the button is held a bar stays as it was when it went down, however
    // the pointer travels and the view is resized under it.
    let was = part(id, 4);
    if !ui.holding() {
        let (x, y) = ui.pointer();
        ui.set_flag(was, view.contains(x, y));
    }
    let wanted = ui.flag(was) || ui.pressed() == Some(id);
    ui.fade(part(id, 3), channel::SHOW, wanted, MOVE)
}

/// How wide the strip along the edge of a view is, in which its bar is taken
/// hold of.
const SCROLL_STRIP: f32 = 12.0;

/// Where the thumb of `view` lies with `length` of content scrolled by `offset`.
fn thumb_of(view: Rect, length: f32, offset: f32, across: bool) -> Rect {
    let extent = if across { view.w } else { view.h };
    let most = (length - extent).max(1.0);
    let size = (extent * extent / length.max(extent)).max(24.0).min(extent);
    let at = (extent - size) * (offset / most).clamp(0.0, 1.0);
    if across {
        Rect::new(view.x + at, view.y + view.h - 8.0, size, 6.0)
    } else {
        Rect::new(view.x + view.w - 8.0, view.y + at, 6.0, size)
    }
}

/// The thumb, thicker and darker while the pointer has it.
fn paint_thumb(c: &mut Canvas<'_>, fill: Color, thumb: Rect, across: bool, held: f32) {
    let wide = if across {
        Rect::new(thumb.x, thumb.y - held, thumb.w, thumb.h + held)
    } else {
        Rect::new(thumb.x - held, thumb.y, thumb.w + held, thumb.h)
    };
    c.round(wide, 3.0, fill);
}

/// The bar of a view whose owner keeps the offset, looking as that of
/// [`scroll_area`]. Dragging the thumb moves the offset, and so does pressing
/// the strip beside it, which brings the thumb there. Returns where the offset
/// is now; nothing is drawn while all of it fits.
///
/// Its node is a [`Role::Slider`], for an owner that hands presses on.
#[allow(clippy::too_many_arguments)]
pub fn scroll_bar(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    view: Rect,
    length: f32,
    offset: f32,
    across: bool,
) -> f32 {
    bar(c, ui, id, view, length, offset, across, false)
}

/// [`scroll_bar`] for a view that marks its edge, as an editor does: the thumb
/// is seen through, so what lies under it can still be made out.
#[allow(clippy::too_many_arguments)]
pub fn scroll_bar_over(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    view: Rect,
    length: f32,
    offset: f32,
    across: bool,
) -> f32 {
    bar(c, ui, id, view, length, offset, across, true)
}

#[allow(clippy::too_many_arguments)]
fn bar(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, view: Rect, length: f32, offset: f32, across: bool, over: bool) -> f32 {
    let t = ui.theme;
    let extent = if across { view.w } else { view.h };
    if extent <= 0.0 || length <= extent + 0.5 {
        return offset;
    }
    let strip = if across {
        Rect::new(view.x, view.y + view.h - SCROLL_STRIP, view.w, SCROLL_STRIP)
    } else {
        Rect::new(view.x + view.w - SCROLL_STRIP, view.y, SCROLL_STRIP, view.h)
    };
    let mut node = Node::new(id, Role::Slider, "Scrollbar", strip, Behaviour::Press);
    node.value = Some(format!("{offset:.0}"));
    let look = ui.add(node);
    let (most, held) = (length - extent, part(id, 2));
    let mut next = offset.clamp(0.0, most);
    if ui.pressed() == Some(id) {
        let (x, y) = ui.pointer();
        let (pointer, start) = if across { (x, view.x) } else { (y, view.y) };
        let thumb = thumb_of(view, length, next, across);
        let (from, size) = if across { (thumb.x, thumb.w) } else { (thumb.y, thumb.h) };
        // How far down the thumb it was taken, kept one above nothing.
        if ui.number(held) == 0.0 {
            let grab = if pointer >= from && pointer < from + size { pointer - from } else { size * 0.5 };
            ui.set_number(held, grab + 1.0);
        }
        let grab = ui.number(held) - 1.0;
        next = ((pointer - grab - start) / (extent - size).max(1.0) * most).clamp(0.0, most);
    } else {
        ui.set_number(held, 0.0);
    }
    if look.hover || look.pressed {
        c.cursor(Cursor::Arrow);
    }
    let shown = bar_shown(ui, id, view);
    let held = look.glow.max(look.down);
    let thumb = thumb_of(view, length, next, across);
    let fill = if over {
        t.muted_foreground.fade(0.3 + (0.15 * look.glow).max(0.3 * look.down))
    } else {
        t.border.mix(t.muted_foreground, held)
    };
    c.opacity(shown, |c| paint_thumb(c, fill, thumb, across, held));
    // What lies under the bar was drawn where it was: draw it again.
    if (next - offset).abs() > 0.01 {
        c.animate();
    }
    next
}

// ---- C54 Separator, C55 Skeleton, C56 Spinner -------------------------------------------

pub fn separator(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect) {
    still(ui, id, Role::Separator, "Divider", r);
    let line = if r.w >= r.h { Rect::new(r.x, r.y, r.w, 1.0) } else { Rect::new(r.x, r.y, 1.0, r.h) };
    rule(c, line, ui.theme.border);
}

/// The line of a [`separator`], for one that is only a part of how something
/// else looks and is not told of by name.
pub fn rule(c: &mut Canvas<'_>, line: Rect, color: Color) {
    c.fill(line, color);
}

/// The first letter of a name on a square of its own, where there is no
/// picture of what it names.
pub fn tile(c: &mut Canvas<'_>, r: Rect, radius: f32, name: &str, size: f32, fill: Color, ink: Color) {
    c.round(r, radius, fill);
    let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    centered(c, r, size, ink, &initial);
}

/// A placeholder that breathes while the real thing loads.
pub fn skeleton(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, radius: f32) {
    still(ui, id, Role::ProgressBar, "Loading", r);
    let phase = if ui.reduced_motion { 1.0 } else { 0.65 + 0.35 * (ui.time * 3.0).cos() as f32 };
    // High contrast has no in-between shades to breathe through.
    let fill = if ui.high_contrast { ui.theme.muted } else { ui.theme.muted.mix(ui.theme.border, phase) };
    c.round(r, radius, fill);
    if !ui.reduced_motion {
        c.animate_every(Duration::from_millis(66));
    }
}

pub fn spinner(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, size: f32) {
    still(ui, id, Role::ProgressBar, "Loading", Rect::new(x, y, size, size));
    let color = ui.theme.foreground;
    turning(c, ui, x + size * 0.5, y + size * 0.5, size * 0.42, color);
}

// ---- C58 Typography ------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Block<'a> {
    Heading(u8, &'a str),
    Paragraph(&'a str),
    Lead(&'a str),
    Quote(&'a str),
    Bullet(&'a str),
    Code(&'a str),
}

/// Lays blocks of prose down \`r\`, wrapping. Returns the height used.
pub fn typography(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, blocks: &[Block<'_>]) -> f32 {
    let t = ui.theme;
    let mut y = r.y;
    for (i, &block) in blocks.iter().enumerate() {
        let (text, size, ink, indent) = match block {
            Block::Heading(level, s) => (s, [28.0, 22.0, 18.0][usize::from(level.clamp(1, 3)) - 1], t.foreground, 0.0),
            Block::Paragraph(s) => (s, TEXT, t.foreground, 0.0),
            Block::Lead(s) => (s, 17.0, t.muted_foreground, 0.0),
            Block::Quote(s) => (s, TEXT, t.muted_foreground, 14.0),
            Block::Bullet(s) => (s, TEXT, t.foreground, 18.0),
            Block::Code(s) => (s, SMALL, t.foreground, 8.0),
        };
        let area = flip(ui, Rect::new(r.x + indent, y, r.w - indent, (r.y + r.h - y).max(0.0)), r);
        let align = if ui.rtl { loog_render::Align::End } else { loog_render::Align::Start };
        if let Block::Code(s) = block {
            let w = c.font(Font::MONO, |c| c.text_width(size, s)) + 16.0;
            c.round(flip(ui, Rect::new(r.x, y - 1.0, w, 22.0), r), 4.0, t.muted);
        }
        let font = match block {
            Block::Heading(..) => Font::BOLD,
            Block::Quote(_) => Font::ITALIC,
            Block::Code(_) => Font::MONO,
            _ => Font::default(),
        };
        let used = c.font(font, |c| selectable(c, ui, part(id, i), area, size, ink, align, text));
        match block {
            Block::Quote(_) => c.fill(flip(ui, Rect::new(r.x, y, 3.0, used), r), t.border),
            Block::Bullet(_) => {
                let dot = flip(ui, Rect::new(r.x + 4.0, y + size * 0.6, 5.0, 5.0), r);
                c.round(dot, 2.5, t.foreground);
            }
            _ => {}
        }
        y += used + 8.0;
    }
    y - r.y
}

/// The bar of a progress, filling `r`, `done` of 0 to 1. It runs to a new value.
pub fn progress_bar(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, done: f32, radius: f32, track: Color) {
    let at = ui.ease(id, channel::VALUE, done.clamp(0.0, 1.0), PANEL);
    c.round(r, radius, track);
    c.round(flip(ui, Rect::new(r.x, r.y, r.w * at, r.h), r), radius, ui.theme.primary);
}

// ---- long list ---------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Heights<'a> {
    /// `count` rows of one height.
    Even(usize, f32),
    Each(&'a [f32]),
}

/// How the highlight of a row is shaped.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Edge,
    Pill,
}

pub struct List<'a> {
    pub area: Rect,
    pub rows: Heights<'a>,
    pub shape: Shape,
    pub scrollbar: bool,
}

/// A row that shows: which, where it lies, and the part of it inside the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub at: Rect,
    pub seen: Rect,
    /// How far the pointer's highlight of it has come.
    pub glow: f32,
}

fn within(r: Rect, view: Rect) -> Option<Rect> {
    let top = r.y.max(view.y);
    let bottom = (r.y + r.h).min(view.y + view.h);
    (bottom > top).then(|| Rect::new(r.x, top, r.w, bottom - top))
}

/// The thumb of a list `content` tall scrolled by `offset`, if it needs one.
pub fn scrollbar(track: Rect, content: f32, offset: f32) -> Option<Rect> {
    if content <= track.h || track.h <= 0.0 {
        return None;
    }
    let height = (track.h * track.h / content).max(28.0).min(track.h);
    let top = (track.h - height) * (offset / (content - track.h)).clamp(0.0, 1.0);
    Some(Rect::new(track.x + track.w - 8.0, track.y + top, 6.0, height))
}

/// The rows that show in `area` and how tall all of them are, `scroll` kept
/// inside the content.
fn showing(area: Rect, rows: Heights<'_>, scroll: &mut f32) -> (Vec<Placed>, f32) {
    let total = match rows {
        Heights::Even(count, h) => count as f32 * h,
        Heights::Each(all) => all.iter().sum(),
    };
    *scroll = scroll.min(total - area.h).max(0.0);
    let scroll = *scroll;
    let mut shown = Vec::new();
    let mut place = |index: usize, top: f32, h: f32| {
        let at = Rect::new(area.x, area.y + top - scroll, area.w, h);
        if let Some(seen) = within(at, area) {
            shown.push(Placed { index, at, seen, glow: 0.0 });
        }
    };
    match rows {
        Heights::Even(count, h) => {
            let first = (scroll / h).floor() as usize;
            let last = (((scroll + area.h) / h).ceil() as usize).min(count);
            (first..last).for_each(|i| place(i, i as f32 * h, h));
        }
        Heights::Each(all) => {
            let mut top = 0.0;
            for (i, &h) in all.iter().enumerate() {
                place(i, top, h);
                top += h;
            }
        }
    }
    (shown, total)
}

/// Draws the rows of a list that show, and nothing of the others. `scroll` is
/// kept inside the content.
pub fn virtual_list(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    name: Id,
    o: List<'_>,
    scroll: &mut f32,
    mark: impl Fn(usize) -> Option<Mark>,
    mut row: impl FnMut(&mut Canvas<'_>, &mut Ui, Placed),
) -> Vec<Placed> {
    let area = o.area;
    let (shown, total) = showing(area, o.rows, scroll);
    let offset = *scroll;
    c.clip(area, |c| {
        for &one in &shown {
            // Named by its number, so that a fade keeps going while the list scrolls.
            let mark = mark(one.index);
            let look = match mark {
                Some(Mark::Still) => Look::default(),
                _ => crate::kit::hot_row(ui, part(name, one.index), "", one.seen),
            };
            row_fill(c, ui, one.at, ui.theme.radius, look, mark);
            row(c, ui, Placed { glow: look.glow, ..one });
        }
    });
    if o.scrollbar {
        *scroll = scroll_bar(c, ui, part(name, usize::MAX), area, total, offset, false);
    }
    shown
}


#[cfg(test)]
mod virtual_list_tests {
    use super::*;

    #[test]
    fn a_long_list_places_only_what_shows() {
        let area = Rect::new(0.0, 0.0, 200.0, 100.0);
        let mut scroll = 1_000_000.0;
        let (shown, total) = showing(area, Heights::Even(10_000, 20.0), &mut scroll);
        assert_eq!((scroll, total), (199_900.0, 200_000.0));
        let indices: Vec<usize> = shown.iter().map(|row| row.index).collect();
        assert_eq!(indices, [9995, 9996, 9997, 9998, 9999]);
        // Rows of their own heights, the first one half out.
        let mut scroll = 10.0;
        let (shown, _) = showing(area, Heights::Each(&[20.0, 90.0, 20.0, 20.0]), &mut scroll);
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].seen, Rect::new(0.0, 0.0, 200.0, 10.0));
    }
}
