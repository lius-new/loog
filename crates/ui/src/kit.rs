//! Drawing shared by the components.

use crate::core::{Id, Ui};
use crate::icons::{self, Icon};
use crate::overlay::{place, Side};
use loog_render::{Align, Canvas, Color, Rect, Shadow, Transform};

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
    let (x, y) = r.center();
    c.transform(Transform::rotate(180.0 * p).about(x, y), |c| icons::draw(c, Icon::ChevronDown, x, y, size, color));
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
    c.outline(r, ui.theme.radius, 1.0, ui.theme.card, ui.theme.border);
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
