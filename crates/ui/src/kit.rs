//! Drawing shared by the components.

use crate::core::{Behaviour, Id, Look, Node, Ui};
use crate::motion::{channel, HOVER, MOVE};
use crate::theme::Theme;
use crate::icons::{self, Icon};
use crate::overlay::{place, Side};
use loog_render::{Role, Align, Canvas, Color, Rect, Shadow, Transform};

pub const TEXT: f32 = 14.0;
pub const SMALL: f32 = 12.0;

/// The keyboard focus ring around a control.
pub fn ring(c: &mut Canvas<'_>, ui: &Ui, r: Rect, radius: f32, show: bool) {
    if show {
        c.outline(r.inset(-3.0), radius + 3.0, 2.0, Color::TRANSPARENT, ui.theme.ring);
    }
}

/// Text on a line `r`, starting at its leading edge.
pub fn label(c: &mut Canvas<'_>, ui: &Ui, r: Rect, size: f32, color: Color, text: &str) {
    let w = c.text_width(size, text).min(r.w);
    let x = if ui.rtl { r.x + r.w - w } else { r.x };
    c.text_fit(x, r.y + (r.h - size * 1.45) * 0.5, r.w + 0.5, size, color, text);
}

/// Text wrapped to `r` that can be selected and copied: by dragging, by
/// double and triple click, and by keys. Returns the height it takes.
pub fn selectable(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    r: Rect,
    size: f32,
    color: Color,
    align: Align,
    text: &str,
) -> f32 {
    selectable_in(c, ui, id, None, r, size, color, align, text, None)
}

/// As [`selectable`], for text that sits in something larger: `frame` is what
/// is pressed and described, and `value` what is said of it besides.
#[allow(clippy::too_many_arguments)]
pub fn selectable_in(
    c: &mut Canvas<'_>,
    ui: &mut Ui,
    id: Id,
    frame: Option<Rect>,
    r: Rect,
    size: f32,
    color: Color,
    align: Align,
    text: &str,
    value: Option<&str>,
) -> f32 {
    use crate::core::{Behaviour, Node};
    if ui.edit(id).text() != text {
        ui.set_text(id, text);
        ui.edit(id).press(0, 1, false);
    }
    let widths: std::collections::HashMap<char, f32> =
        text.chars().map(|ch| (ch, c.text_width(size, ch.encode_utf8(&mut [0; 4])))).collect();
    let width = |ch: char| widths.get(&ch).copied().unwrap_or(0.0);
    let lines = loog_render::text::wrap(text, r.w + 0.5, width);
    let step = (size * 1.45).round();
    let selection = if ui.focused() == Some(id) { ui.edit(id).selection() } else { 0..0 };
    let mut stops = Vec::new();
    for (row, line) in lines.iter().enumerate() {
        let y = r.y + row as f32 * step;
        let shown = text[line.clone()].trim_end();
        let mut x = r.x + align.offset(r.w - c.text_width(size, shown));
        let start = x;
        stops.push((x, y + step * 0.5, line.start));
        for (i, ch) in shown.char_indices() {
            x += width(ch);
            stops.push((x, y + step * 0.5, line.start + i + ch.len_utf8()));
        }
        if y + step > r.y + r.h + 0.5 {
            continue;
        }
        let from = selection.start.clamp(line.start, line.start + shown.len()) - line.start;
        let to = selection.end.clamp(line.start, line.start + shown.len()) - line.start;
        if to > from {
            let a = c.text_width(size, &shown[..from]);
            let b = c.text_width(size, &shown[..to]);
            let mark = if ui.high_contrast { ui.theme.primary } else { ui.theme.ring.fade(0.35) };
            c.fill(Rect::new(start + a, y, b - a, step), mark);
        }
        c.text(start, y, size, color, shown);
    }
    let height = lines.len() as f32 * step;
    let area = frame.unwrap_or(Rect::new(r.x, r.y, r.w, height));
    let ring_shown = ui.focus_ring(id);
    let mut node = Node::new(id, loog_render::Role::Text, text, area, Behaviour::Selectable);
    node.stops = stops;
    node.value = value.map(str::to_string);
    ui.add(node);
    ring(c, ui, area, 4.0, ring_shown);
    height
}

/// Text in the middle of `r`.
pub fn centered(c: &mut Canvas<'_>, r: Rect, size: f32, color: Color, text: &str) {
    let w = c.text_width(size, text).min(r.w);
    c.text_fit(r.x + (r.w - w) * 0.5, r.y + (r.h - size * 1.45) * 0.5, r.w + 0.5, size, color, text);
}

pub fn icon(c: &mut Canvas<'_>, r: Rect, which: Icon, size: f32, color: Color) {
    let (x, y) = r.center();
    icons::draw(c, which, x, y, size, color);
}

/// A downward chevron that turns over as `p` goes from 0 to 1.
pub fn chevron(c: &mut Canvas<'_>, r: Rect, size: f32, color: Color, p: f32) {
    if p <= 0.0 || p >= 1.0 {
        return icon(c, r, if p <= 0.0 { Icon::ChevronDown } else { Icon::ChevronUp }, size, color);
    }
    turned(c, r, Icon::ChevronDown, size, color, 180.0 * p);
}

/// An icon turned `degrees` clockwise about the middle of `r`.
fn turned(c: &mut Canvas<'_>, r: Rect, which: Icon, size: f32, color: Color, degrees: f32) {
    let (x, y) = r.center();
    c.transform(Transform::rotate(degrees).about(x, y), |c| icons::draw(c, which, x, y, size, color));
}

/// The arrow of what can be folded: right while shut, turning to point down as
/// `open` goes from 0 to 1.
pub fn disclosure(c: &mut Canvas<'_>, r: Rect, size: f32, color: Color, open: f32) {
    if open <= 0.0 || open >= 1.0 {
        return icon(c, r, if open <= 0.0 { Icon::ChevronRight } else { Icon::ChevronDown }, size, color);
    }
    turned(c, r, Icon::ChevronRight, size, color, 90.0 * open);
}

/// [`disclosure`] that turns when `open` changes.
pub fn disclosure_of(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect, size: f32, color: Color, open: bool) {
    let p = ui.ease(id, channel::SIZE, f32::from(u8::from(open)), MOVE);
    disclosure(c, r, size, color, p);
}

/// Splits `w` off the leading side of `r`, honouring the direction.
pub fn lead(ui: &Ui, r: Rect, w: f32, gap: f32) -> (Rect, Rect) {
    let rest = (r.w - w - gap).max(0.0);
    if ui.rtl {
        (Rect::new(r.x + r.w - w, r.y, w, r.h), Rect::new(r.x, r.y, rest, r.h))
    } else {
        (Rect::new(r.x, r.y, w, r.h), Rect::new(r.x + w + gap, r.y, rest, r.h))
    }
}

/// `r` mirrored inside `within` when laying out from the right.
pub fn flip(ui: &Ui, r: Rect, within: Rect) -> Rect {
    if ui.rtl {
        Rect::new(within.x + within.x + within.w - r.x - r.w, r.y, r.w, r.h)
    } else {
        r
    }
}

/// The panel floating things sit on.
pub fn surface(c: &mut Canvas<'_>, ui: &Ui, r: Rect) {
    c.shadow(r, ui.theme.radius, Shadow::new(0.0, 6.0, 18.0, Color::BLACK.fade(0.18)));
    framed(c, &ui.theme, r, ui.theme.radius, ui.theme.card);
}

/// A surface with a frame and no shadow: a menu, a palette, a dialog, or with
/// a smaller `radius` a chip or a key cap.
pub fn framed(c: &mut Canvas<'_>, t: &Theme, r: Rect, radius: f32, fill: Color) {
    c.outline(r, radius, 1.0, fill, t.border);
}

/// Where a popup of `size` goes beside `anchor`.
pub fn beside(ui: &Ui, anchor: Rect, size: (f32, f32), side: Side) -> Rect {
    let (mut r, _) = place(anchor, size, ui.screen, side, 4.0);
    if ui.rtl && matches!(side, Side::Top | Side::Bottom) {
        r.x = (anchor.x + anchor.w - size.0).max(ui.screen.x);
    }
    r
}

/// Marks a popup as open by drawing its surface and taking the pointer.
pub fn backing(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, r: Rect) {
    use crate::core::{part, Behaviour, Node};
    surface(c, ui, r);
    // Swallows presses on the surface itself.
    let mut node = Node::new(part(id, 9999), loog_render::Role::Group, "", r, Behaviour::Block);
    node.disabled = true;
    ui.add(node);
}

// ---- highlights ---------------------------------------------------------------

/// How a row stands besides having the pointer on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    /// The one being shown, without the keyboard being in its list.
    Current,
    /// The one the keyboard acts on.
    Selected,
    /// A heading or a line of output: nothing to point at.
    Still,
}

/// A name for what lies at `r`, for what has no other; `salt` tells apart what
/// shares a place.
pub fn place_id(r: Rect, salt: u64) -> Id {
    [r.x, r.y, r.w, r.h]
        .iter()
        .fold(salt ^ 0xcbf2_9ce4_8422_2325, |h, v| (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3))
}

/// Something that answers the pointer, for who handles its clicks itself.
pub fn hot(ui: &mut Ui, id: Id, name: &str, r: Rect) -> Look {
    ui.add(Node::new(id, Role::Button, name, r, Behaviour::Press))
}

/// [`hot`] for a row with controls of its own on it: it stays lit while the
/// pointer is on any of them, which would otherwise take the hover from it.
pub fn hot_row(ui: &mut Ui, id: Id, name: &str, r: Rect) -> Look {
    let mut look = hot(ui, id, name, r);
    let (x, y) = ui.hover_at();
    look.glow = ui.fade(crate::core::part(id, 1), channel::HOVER, r.contains(x, y), HOVER);
    look
}

/// What every row of the library stands on: muted, coming and going with the
/// pointer, or the fill of its mark.
pub fn row_fill(c: &mut Canvas<'_>, ui: &Ui, r: Rect, radius: f32, look: Look, mark: Option<Mark>) {
    let fill = match mark {
        Some(Mark::Current) => ui.theme.muted,
        Some(Mark::Selected) => ui.theme.selected,
        _ => ui.theme.muted.fade(look.glow),
    };
    if look.glow > 0.0 || matches!(mark, Some(Mark::Current | Mark::Selected)) {
        c.round(r, radius, fill);
    }
}

/// The top of a line of `size` words centred in `r`.
pub fn line_top(r: Rect, size: f32) -> f32 {
    r.y + (r.h - size * 1.45) * 0.5
}

/// The cross that closes something, centred on `(x, y)`.
pub fn cross(c: &mut Canvas<'_>, x: f32, y: f32, color: Color) {
    c.line(x - 3.5, y - 3.5, x + 3.5, y + 3.5, 1.0, color);
    c.line(x - 3.5, y + 3.5, x + 3.5, y - 3.5, 1.0, color);
}

// ---- what comes and goes, for those who take their own events -------------------

/// How far something has come into view, from the first frame it is asked for.
pub fn appearing(ui: &mut Ui, id: Id) -> f32 {
    ui.once(id, channel::SHOW, MOVE)
}

/// Draws what is `p` of the way into view: fading in, and settling down from
/// `rise` above its place.
pub fn settle(c: &mut Canvas<'_>, p: f32, rise: f32, draw: impl FnOnce(&mut Canvas<'_>)) {
    if p >= 1.0 {
        return draw(c);
    }
    c.opacity(p, |c| c.shifted(0.0, -rise * (1.0 - p), draw));
}
