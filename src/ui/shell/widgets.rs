//! The views extensions describe: items of the status bar, panels over the
//! window and what they are made of. An extension owns what a view shows; this
//! lays it out, draws it and tells the extension what the person did to it.

use loog_ui::core::Ui;
use super::controls::{theme, button_face};
use loog_ui::display::virtual_list;
use loog_ui::forms::Variant;
use loog_ui::kit::Mark;
use super::super::kit::{text_top, Field};
use loog_ui::display::scroll_bar;
use super::*;
use crate::features::extensions::ui::{
    Alignment, Attachment, ButtonRole, CheckState, ControlRole, Family, Kind, Node, Origin,
    Payload, PointerKey, PointerPhase, Relation, Role, Spread, TextSize, Tint, Weight,
};
use loog_render::{Font, Image, ImageStyle};
use std::collections::HashMap;
use std::sync::Arc;

mod agent;
mod components;
mod form;
mod nav;
mod popup;

type Heights = HashMap<Arc<str>, f32>;

/// A node with what other roots placed beside and inside it.
pub(super) struct Item {
    node: Arc<Node>,
    children: Vec<Item>,
}

/// The roots sorted into the places of the window they ask for.
#[derive(Default)]
pub(super) struct Placed {
    /// Status bar, after what stands at its left end.
    pub(super) left_status: Vec<Item>,
    /// Status bar, before and after the right-hand text.
    pub(super) before_status: Vec<Item>,
    pub(super) after_status: Vec<Item>,
    /// The room between the two sides of the status bar.
    pub(super) middle: Vec<Item>,
    pub(super) overlays: Vec<Item>,
}

/// A part of a view that was drawn, for input to find.
pub(super) struct Spot {
    origin: Origin,
    rect: Rect,
    does: Does,
}

#[derive(Clone, Copy, PartialEq)]
enum Does {
    /// Takes clicks so that they do not fall through to the window.
    Block,
    Click,
    Row { index: u32, selected: bool },
    /// A list or scroll area and how far it can go.
    Scroll { most: f32 },
    Canvas { width: u32, height: u32 },
    Input,
}

#[derive(Default)]
pub(super) struct Widgets {
    pub(super) roots: Vec<Arc<Node>>,
    /// A bar dropdown that was pressed: what it is, where, and its rows.
    pub(super) menu: Option<(Origin, Rect, Vec<loog_extension_host::components::Entry>)>,
    spots: Vec<Spot>,
    pointer: (f32, f32),
    scrolls: HashMap<Arc<str>, f32>,
    /// The rows each list was last told are visible.
    ranges: HashMap<Arc<str>, (u32, u32)>,
    fields: HashMap<Arc<str>, Typed>,
    focused: Option<Origin>,
    images: HashMap<Arc<str>, (u64, Image)>,
    /// What to tell the extensions once the frame is drawn.
    pending: Vec<(Origin, Payload)>,
    /// What was told, for tests that have no extension to hear it.
    #[cfg(test)]
    pub(super) told: Vec<Payload>,
    /// The canvas the pointer was pressed on.
    dragging: Option<usize>,
    /// The height each component used, where it follows its words.
    heights: Heights,
    /// The parts of components drawn in this frame, with the node of each.
    pub(super) parts: Vec<(u64, usize)>,
    /// What each component that is filled in was given and holds.
    held: HashMap<std::sync::Arc<str>, Option<form::Held>>,
    /// The spots of components that scroll their own content.
    scrolling: Vec<usize>,
    /// The popups of the components drawn, by what opens them, in this frame
    /// and the one before.
    lists: Vec<u64>,
    listed: Vec<u64>,
}

#[derive(Default)]
struct Typed {
    field: Field,
    /// The text the extension last gave.
    given: String,
}

const BAR_GAP: f32 = 8.0;
const LINE: f32 = 18.0;
/// What one notch of the wheel is to a canvas, in pixels.
const NOTCH: f32 = 36.0;

/// Puts every root in the place it names, or inside the root it names.
pub(super) fn place(roots: &[Arc<Node>]) -> Placed {
    let mut placed = Placed::default();
    let mut waiting: Vec<(Arc<str>, Relation, i32, Arc<Node>)> = Vec::new();
    let mut free: Vec<(i32, &'static str, Item)> = Vec::new();
    for root in roots.iter().filter(|root| root.properties.visible) {
        let attachment = match &root.attachment {
            Attachment::Shared { placement, .. } => placement.as_ref(),
            attachment => attachment,
        };
        match attachment {
            Attachment::Legacy => free.push((0, "statusbar.extensions", item(root))),
            Attachment::Relative { target, relation, order } => {
                let spot = match (&**target, relation) {
                    ("window.overlays", _) => "window.overlays",
                    ("statusbar.extensions", _) => "statusbar.extensions",
                    ("statusbar.left", _) => "left",
                    ("statusbar.right", Relation::Append | Relation::After) => "after",
                    ("statusbar.cursor-position", Relation::After) => "after",
                    (target, _) if target.starts_with("statusbar") => "before",
                    _ => {
                        waiting.push((target.clone(), *relation, *order, root.clone()));
                        continue;
                    }
                };
                free.push((*order, spot, item(root)));
            }
            Attachment::Detached | Attachment::Shared { .. } => {}
        }
    }
    free.sort_by_key(|(order, _, _)| *order);
    for (_, spot, item) in free {
        match spot {
            "window.overlays" => placed.overlays.push(item),
            "statusbar.extensions" => placed.middle.push(item),
            "after" => placed.after_status.push(item),
            "left" => placed.left_status.push(item),
            _ => placed.before_status.push(item),
        }
    }
    waiting.sort_by_key(|(_, _, order, _)| *order);
    for (target, relation, _, node) in waiting {
        for list in [
            &mut placed.left_status,
            &mut placed.before_status,
            &mut placed.after_status,
            &mut placed.middle,
            &mut placed.overlays,
        ] {
            if beside(list, &target, relation, &node) {
                break;
            }
        }
    }
    placed
}

fn item(node: &Arc<Node>) -> Item {
    let children = node.children.iter().filter(|child| child.properties.visible).map(item).collect();
    Item { node: node.clone(), children }
}

fn beside(list: &mut Vec<Item>, target: &str, relation: Relation, node: &Arc<Node>) -> bool {
    for at in 0..list.len() {
        if *list[at].node.origin.public_id() == *target {
            match relation {
                Relation::Append => list[at].children.push(item(node)),
                Relation::Before => list.insert(at, item(node)),
                Relation::After => list.insert(at + 1, item(node)),
            }
            return true;
        }
        if beside(&mut list[at].children, target, relation, node) {
            return true;
        }
    }
    false
}

fn role(role: Role) -> Color {
    let palette = c();
    match role {
        Role::Background => palette.bg,
        Role::Panel => palette.sidebar,
        Role::Surface => palette.surface,
        Role::Foreground | Role::SelectionForeground => palette.text,
        Role::MutedForeground => palette.text_dim,
        Role::Border => palette.border,
        Role::Hover => palette.active_line,
        Role::Selection => palette.selection,
        Role::Accent => palette.accent,
        Role::AccentHover => palette.accent_hover,
        Role::OnAccent => palette.on_accent,
        Role::Scrollbar => palette.scrollbar,
        Role::Warning => palette.warning,
        Role::Error => palette.error,
    }
}

fn tint(style: Option<Tint>, plain: Option<u32>) -> Option<Color> {
    Some(match style.or(plain.map(Tint::Rgb))? {
        Tint::Rgb(rgb) => Color::rgb(rgb),
        Tint::Role(of) => role(of),
    })
}

/// The size and face of a node's text.
fn face(node: &Node) -> (f32, Font) {
    let style = &node.properties.style;
    let size = match style.size {
        Some(TextSize::Normal) => UI_SIZE,
        _ => 12.0,
    };
    let font = Font {
        bold: matches!(style.weight, Some(Weight::Bold | Weight::Semibold)),
        // Extension views are set in the code face unless they ask otherwise.
        mono: style.family != Some(Family::Sans),
        ..Font::default()
    };
    (size, font)
}

fn advance(canvas: &mut Canvas<'_>, node: &Node, text: &str) -> f32 {
    let (size, font) = face(node);
    canvas.font(font, |canvas| canvas.text_width(size, text))
}

fn control_size(canvas: &mut Canvas<'_>, control: ControlRole, label: &str) -> (f32, f32) {
    let text = canvas.text_width(12.0, label);
    match control {
        ControlRole::Button(_) => (canvas.text_width(UI_SIZE, label) + 24.0, 28.0),
        ControlRole::Checkbox(_) | ControlRole::Radio(_) => (18.0, 18.0),
        ControlRole::Switch(_) => (32.0, 18.0),
        ControlRole::Badge => (text + 12.0, 18.0),
        ControlRole::KeyCap => ((text + 10.0).max(18.0), 18.0),
        ControlRole::Progress(_) => (120.0, 4.0),
        ControlRole::Spinner => (16.0, 16.0),
        ControlRole::Separator => (120.0, 1.0),
    }
}

/// The room a node takes when nothing stretches or squeezes it.
fn measure(canvas: &mut Canvas<'_>, heights: &Heights, item: &Item) -> (f32, f32) {
    let node = &*item.node;
    let p = &node.properties;
    let text = p.text.as_deref().unwrap_or_default();
    let (width, height) = if let Some(component) = &p.component {
        let (width, height) = components::size(canvas, component, heights.get(&node.origin.public_id()).copied());
        (width, height)
    } else if let Some(control) = p.control {
        control_size(canvas, control.role, text)
    } else if let Some(windowed) = p.list.windowed {
        (300.0, (windowed.count as f32 * windowed.row_height).min(300.0))
    } else if let Some(content) = p.list.scroll {
        let inner = stacked(canvas, heights, item, true);
        (inner.0 + p.padding * 2.0, content.min(300.0))
    } else if let Some(surface) = &p.list.canvas {
        (surface.width as f32, surface.height as f32)
    } else {
        match p.kind {
            Kind::Text => {
                let wide = advance(canvas, node, text);
                match p.width {
                    Some(width) if p.style.wrap_text == Some(true) => {
                        let lines = (wide / width.max(1.0)).ceil().max(1.0);
                        (width, lines * LINE)
                    }
                    _ => (wide.ceil(), LINE),
                }
            }
            Kind::Icon => (16.0, 16.0),
            Kind::Button if item.children.is_empty() && p.padding == 0.0 => {
                (advance(canvas, node, text).ceil() + 12.0, 22.0)
            }
            Kind::TextInput => (200.0, 28.0),
            Kind::Block | Kind::Row | Kind::Column | Kind::Button => {
                let column = p.kind == Kind::Column;
                let (mut width, mut height) = stacked(canvas, heights, item, column);
                if !text.is_empty() {
                    let wide = advance(canvas, node, text).ceil();
                    if column {
                        (width, height) = (width.max(wide), height + LINE);
                    } else {
                        width += wide + if item.children.is_empty() { 0.0 } else { p.gap };
                        height = height.max(LINE);
                    }
                }
                (width + p.padding * 2.0, height + p.padding * 2.0)
            }
        }
    };
    (p.width.unwrap_or(width), p.height.unwrap_or(height))
}

/// The room the children take, one after another.
fn stacked(canvas: &mut Canvas<'_>, heights: &Heights, item: &Item, column: bool) -> (f32, f32) {
    let gaps = item.node.properties.gap * item.children.len().saturating_sub(1) as f32;
    let (mut along, mut across) = (gaps, 0.0_f32);
    for child in &item.children {
        let (width, height) = measure(canvas, heights, child);
        let (a, b) = if column { (height, width) } else { (width, height) };
        along += a;
        across = across.max(b);
    }
    if column { (across, along) } else { (along, across) }
}

impl Widgets {
    /// The field of the input the keys go to.
    pub(super) fn field(&mut self) -> Option<&mut Field> {
        let key = self.focused.as_ref()?.public_id();
        self.fields.get_mut(&key).map(|typed| &mut typed.field)
    }

    fn spot(&mut self, node: &Node, rect: Rect, does: Does) {
        self.spots.push(Spot { origin: node.origin.clone(), rect, does });
    }

    fn draw(&mut self, canvas: &mut Canvas<'_>, ui: &mut Ui, item: &Item, r: Rect, hits: &mut Hits<Hit>) {
        let node = item.node.clone();
        let p = &node.properties;
        let text = p.text.as_deref().unwrap_or_default();
        let color = tint(p.style.foreground, p.foreground).unwrap_or(c().text);
        if let Some(background) = tint(p.style.background, p.background) {
            canvas.fill(r, background);
        }
        if matches!(p.kind, Kind::Block | Kind::Button) && p.control.is_none() && p.component.is_none() {
            self.spot(&node, r, Does::Click);
            hits.push(r, Hit::Widget(self.spots.len() - 1));
        }
        if let Some(component) = &p.component {
            self.component(canvas, ui, &node, r, component, hits);
            return;
        }
        if let Some(control) = p.control {
            self.control(canvas, ui, &node, r, control.role, control.enabled, hits);
            return;
        }
        if p.list.windowed.is_some() {
            self.list(canvas, ui, item, r, hits);
            return;
        }
        if let Some(content) = p.list.scroll {
            let most = (content - r.h).max(0.0);
            let offset = self.scrolls.entry(node.origin.public_id()).or_default();
            *offset = offset.min(most);
            let offset = *offset;
            self.spot(&node, r, Does::Scroll { most });
            hits.push(r, Hit::Widget(self.spots.len() - 1));
            let inner = Rect::new(r.x, r.y - offset, r.w, content.max(r.h));
            canvas.clip(r, |canvas| self.flow(canvas, ui, item, inner, true, hits));
            let name = loog_ui::core::id(&format!("bar widget {}", node.origin.public_id()));
            let next = scroll_bar(canvas, ui, name, r, content, offset, false);
            self.scrolls.insert(node.origin.public_id(), next);
            return;
        }
        if let Some(surface) = &p.list.canvas {
            self.surface(canvas, &node, r, surface, hits);
            return;
        }
        let (size, font) = face(&node);
        match p.kind {
            Kind::Text => canvas.font(font, |canvas| {
                if p.style.wrap_text == Some(true) {
                    canvas.paragraph(r, size, color, loog_render::Align::Start, text);
                } else {
                    canvas.text_fit(r.x, text_top(r, size), r.w + 1.0, size, color, text);
                }
            }),
            // No icon set comes with the renderer: the first letter of its name stands in.
            Kind::Icon => {
                let letter: String = p.icon.as_deref().unwrap_or("·").chars().take(1).collect();
                canvas.text(r.x + 3.0, text_top(r, 12.0), 12.0, color, &letter.to_uppercase());
            }
            Kind::Button if item.children.is_empty() && p.padding == 0.0 => {
                let style = loog_ui::forms::ButtonStyle { hover: Some(ui.theme.selected), ..super::controls::quiet() };
                super::controls::styled_face(canvas, ui, r, "", style);
                canvas.font(font, |canvas| {
                    canvas.text_fit(r.x + 6.0, text_top(r, size), r.w - 11.0, size, color, text);
                });
            }
            Kind::TextInput => self.input(canvas, ui, &node, r, hits),
            Kind::Block | Kind::Row | Kind::Column | Kind::Button => {
                self.flow(canvas, ui, item, r, p.kind == Kind::Column, hits);
            }
        }
    }

    /// Lays the text and children of a block out in a row or a column.
    fn flow(
        &mut self,
        canvas: &mut Canvas<'_>,
        ui: &mut Ui,
        item: &Item,
        r: Rect,
        column: bool,
        hits: &mut Hits<Hit>,
    ) {
        let node = &*item.node;
        let p = &node.properties;
        let pad = p.padding;
        let inner = Rect::new(r.x + pad, r.y + pad, (r.w - pad * 2.0).max(0.0), (r.h - pad * 2.0).max(0.0));
        let mut start = 0.0;
        if let Some(text) = p.text.as_deref().filter(|text| !text.is_empty()) {
            let (size, font) = face(node);
            let color = tint(p.style.foreground, p.foreground).unwrap_or(c().text);
            let line = Rect::new(inner.x, inner.y, inner.w, if column { LINE } else { inner.h });
            let wide = canvas.font(font, |canvas| {
                canvas.text_fit(line.x, text_top(line, size), line.w + 1.0, size, color, text);
                canvas.text_width(size, text).ceil()
            });
            start = if column { LINE } else { wide + p.gap };
        }
        let room = if column { inner.h } else { inner.w } - start;
        let sizes: Vec<(f32, f32)> = item.children.iter().map(|child| measure(canvas, &self.heights, child)).collect();
        let along = |size: (f32, f32)| if column { size.1 } else { size.0 };
        let gaps = p.gap * sizes.len().saturating_sub(1) as f32;
        let used: f32 = sizes.iter().map(|&size| along(size)).sum::<f32>() + gaps;
        let free = room - used;
        let grows: f32 = item.children.iter().map(|c| c.node.properties.style.grow.unwrap_or(0.0)).sum();
        let shrinks: f32 = item.children.iter().map(|c| c.node.properties.style.shrink.unwrap_or(0.0)).sum();
        let count = item.children.len() as f32;
        let spare = if grows > 0.0 { 0.0 } else { free.max(0.0) };
        let (mut at, between) = match p.style.justify {
            Some(Spread::Center) => (spare / 2.0, 0.0),
            Some(Spread::End) => (spare, 0.0),
            Some(Spread::Between) if count > 1.0 => (0.0, spare / (count - 1.0)),
            Some(Spread::Around) if count > 0.0 => (spare / count / 2.0, spare / count),
            Some(Spread::Evenly) => (spare / (count + 1.0), spare / (count + 1.0)),
            _ => (0.0, 0.0),
        };
        at += start;
        let across_room = if column { inner.w } else { inner.h };
        for (child, size) in item.children.iter().zip(sizes) {
            let style = &child.node.properties.style;
            let mut length = along(size);
            if free > 0.0 && grows > 0.0 {
                length += free * style.grow.unwrap_or(0.0) / grows;
            } else if free < 0.0 && shrinks > 0.0 {
                length = (length + free * style.shrink.unwrap_or(0.0) / shrinks).max(0.0);
            }
            let natural = if column { size.0 } else { size.1 };
            let align = style.align_self.or(p.style.align_items).unwrap_or(if column {
                Alignment::Stretch
            } else {
                Alignment::Center
            });
            let (offset, across) = match align {
                Alignment::Start => (0.0, natural),
                Alignment::Center => (((across_room - natural) / 2.0).max(0.0), natural),
                Alignment::End => ((across_room - natural).max(0.0), natural),
                Alignment::Stretch => (0.0, across_room),
            };
            let at_rect = if column {
                Rect::new(inner.x + offset, inner.y + at, across, length)
            } else {
                Rect::new(inner.x + at, inner.y + offset, length, across)
            };
            self.draw(canvas, ui, child, at_rect, hits);
            at += length + p.gap + between;
        }
    }

    fn control(
        &mut self,
        canvas: &mut Canvas<'_>,
        ui: &mut Ui,
        node: &Node,
        r: Rect,
        control: ControlRole,
        enabled: bool,
        hits: &mut Hits<Hit>,
    ) {
        let label = node.properties.text.as_deref().unwrap_or_default();
        let palette = c();
        let mut clicks = false;
        match control {
            ControlRole::Button(kind) => {
                clicks = true;
                let variant = match kind {
                    ButtonRole::Primary => Variant::Default,
                    ButtonRole::Destructive => Variant::Destructive,
                    ButtonRole::Secondary | ButtonRole::Compact => Variant::Secondary,
                    ButtonRole::Quiet => Variant::Ghost,
                };
                button_face(canvas, ui, r, label, variant);
            }
            ControlRole::Checkbox(state) => {
                clicks = true;
                let on = match state {
                    CheckState::Off => Some(false),
                    CheckState::On => Some(true),
                    CheckState::Partial => None,
                };
                let look = loog_ui::kit::hot(ui, loog_ui::kit::place_id(r, 20), label, r);
                loog_ui::forms::check_mark(canvas, ui, loog_ui::kit::place_id(r, 16), r, on, look);
            }
            ControlRole::Radio(on) => {
                clicks = true;
                let look = loog_ui::kit::hot(ui, loog_ui::kit::place_id(r, 20), label, r);
                loog_ui::forms::radio_mark(canvas, ui, loog_ui::kit::place_id(r, 17), r, on, look);
            }
            ControlRole::Switch(on) => {
                clicks = true;
                let look = loog_ui::kit::hot(ui, loog_ui::kit::place_id(r, 20), label, r);
                loog_ui::forms::switch_mark(canvas, ui, loog_ui::kit::place_id(r, 18), r, on, look);
            }
            ControlRole::Badge => {
                let tag = loog_ui::display::Badge { variant: Variant::Secondary, small: true, most: Some(r.w), ..Default::default() };
                let y = r.y + (r.h - 16.0) * 0.5;
                loog_ui::display::badge(canvas, ui, loog_ui::kit::place_id(r, 17), r.x, y, label, tag);
            }
            ControlRole::KeyCap => {
                loog_ui::kit::framed(canvas, &theme(), r, 4.0, palette.surface);
                canvas.text(r.x + 6.0, text_top(r, 12.0), 12.0, palette.text_soft, label);
            }
            ControlRole::Progress(done) => loog_ui::display::progress_bar(canvas, ui, loog_ui::kit::place_id(r, 19), r, done, 2.0, c().border),
            ControlRole::Spinner => {
                loog_ui::display::turning(canvas, ui, r.x + 7.0, r.y + r.h * 0.5, 5.0, palette.accent);
            }
            ControlRole::Separator => {
                loog_ui::display::rule(canvas, Rect::new(r.x, r.y + r.h / 2.0, r.w, 1.0), c().border);
            }
        }
        if clicks && enabled {
            self.spot(node, r, Does::Click);
            hits.push(r, Hit::Widget(self.spots.len() - 1));
        }
    }

    fn component(
        &mut self,
        canvas: &mut Canvas<'_>,
        ui: &mut Ui,
        node: &Node,
        r: Rect,
        component: &loog_extension_host::components::Component,
        hits: &mut Hits<Hit>,
    ) {
        // Presses on it stay on it, whether or not one of its parts takes them.
        self.spot(node, r, Does::Block);
        let spot = self.spots.len() - 1;
        hits.push(r, Hit::Widget(spot));
        let key = node.origin.public_id();
        let id = loog_ui::core::id(&format!("component {key}"));
        self.lists.extend(form::lists(id, component));
        if nav::scrolls(component) {
            self.scrolling.push(spot);
        }
        let held = self.held.entry(node.origin.public_id()).or_default();
        let mut changes: Vec<_> = form::give(held, ui, id, component).into_iter().collect();
        let before = ui.nodes().len();
        let (done, used) = components::draw(canvas, ui, id, r, component);
        // Some are changed by being drawn: a calendar takes its day then.
        changes.extend(held.as_mut().and_then(|held| form::take(held, ui, id, component)));
        for value in changes {
            let payload = Payload::Component { action: "change", value: value.to_string() };
            self.pending.push((node.origin.clone(), payload));
        }
        self.parts.extend(ui.nodes()[before..].iter().map(|part| (part.id, spot)));
        if let Some(height) = used
            && self.heights.insert(key, height) != Some(height)
        {
            canvas.animate();
        }
        match (done, component) {
            (Some(("menu", _)), loog_extension_host::components::Component::Dropdown { items, .. }) => {
                self.menu = Some((node.origin.clone(), r, items.clone()));
            }
            (Some((action, value)), _) => {
                self.pending.push((node.origin.clone(), Payload::Component { action, value }));
            }
            (None, _) => {}
        }
    }

    /// A windowed list: the window keeps the offset and tells the extension
    /// which rows to make.
    fn list(&mut self, canvas: &mut Canvas<'_>, ui: &mut Ui, item: &Item, r: Rect, hits: &mut Hits<Hit>) {
        let node = item.node.clone();
        let Some(spec) = node.properties.list.windowed else { return };
        let row_height = spec.row_height.max(1.0);
        let total = spec.count as f32 * row_height;
        let most = (total - r.h).max(0.0);
        let key = node.origin.public_id();
        let offset = self.scrolls.entry(key.clone()).or_default();
        *offset = offset.min(most);
        let offset = *offset;
        let first = ((offset / row_height) as u32).min(spec.count);
        let last = (((offset + r.h) / row_height).ceil() as u32 + 1).min(spec.count);
        if self.ranges.insert(key, (first, last)) != Some((first, last)) {
            self.pending.push((node.origin.clone(), Payload::Range(first, last)));
        }
        self.spot(&node, r, Does::Scroll { most });
        hits.push(r, Hit::Widget(self.spots.len() - 1));
        let o = loog_ui::display::List {
            area: r,
            rows: loog_ui::display::Heights::Even(spec.count as usize, row_height),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: true,
        };
        let chosen = |index: u32| spec.selected == Some(index);
        let mark = |index: usize| chosen(index as u32).then_some(Mark::Selected);
        let mut scroll = offset;
        let name = loog_ui::core::id(&format!("windowed {}", node.origin.public_id()));
        virtual_list(canvas, ui, name, o, &mut scroll, mark, |canvas, ui, row| {
            let index = row.index as u32;
            if let Some(child) = item.children.iter().find(|c| c.node.properties.list.row == Some(index)) {
                self.draw(canvas, ui, child, row.at, hits);
            }
            // Above its content: a row is chosen wherever it is pressed.
            self.spot(&node, row.seen, Does::Row { index, selected: chosen(index) });
            hits.push(row.seen, Hit::Widget(self.spots.len() - 1));
        });
        self.scrolls.insert(node.origin.public_id(), scroll);
    }

    fn surface(
        &mut self,
        canvas: &mut Canvas<'_>,
        node: &Node,
        r: Rect,
        surface: &crate::features::extensions::ui::Surface,
        hits: &mut Hits<Hit>,
    ) {
        let key = node.origin.public_id();
        if let Some(pixels) = &surface.bgra {
            let stale = self.images.get(&key).is_none_or(|(at, _)| *at != surface.revision);
            if stale {
                let pixels = pixels.clone();
                let image = Image::rgba(surface.width, surface.height, move || {
                    let mut rgba = pixels.to_vec();
                    rgba.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                    rgba
                });
                self.images.insert(key.clone(), (surface.revision, image));
            }
        }
        if let Some((_, image)) = self.images.get(&key) {
            canvas.image(r, image, ImageStyle { fit: loog_render::Fit::Fill, ..ImageStyle::default() });
        }
        self.spot(node, r, Does::Canvas { width: surface.width, height: surface.height });
        hits.push(r, Hit::Widget(self.spots.len() - 1));
    }

    fn input(&mut self, canvas: &mut Canvas<'_>, ui: &mut Ui, node: &Node, r: Rect, hits: &mut Hits<Hit>) {
        let key = node.origin.public_id();
        let given = node.properties.text.clone().unwrap_or_default();
        let typed = self.fields.entry(key).or_default();
        // The extension's own text replaces what was typed only when it changes.
        if typed.given != given {
            if typed.field.text() != given {
                typed.field.set(&given);
            }
            typed.given = given;
        }
        let focused = self.focused.as_ref() == Some(&node.origin);
        typed.field.draw_box(canvas, ui, r, node.properties.label.as_deref().unwrap_or_default(), focused);
        self.spot(node, r, Does::Input);
        hits.push(r, Hit::Widget(self.spots.len() - 1));
    }
}

impl Shell {
    /// Reads what extensions show now.
    pub(super) fn read_widgets(&mut self) {
        let Some(services) = &self.language.services else { return };
        let context = self
            .workspace
            .active()
            .and_then(|view| self.workspace.view_meta(view))
            .map(|meta| meta.context_key());
        self.widgets.roots = services.extension_views(context.as_deref());
    }

    /// Lays the status bar items out from `left` to `right`, returning how far
    /// each side reached.
    pub(super) fn draw_status_widgets(
        &mut self,
        canvas: &mut Canvas<'_>,
        placed: &[Item],
        bar: Rect,
        right_edge: f32,
    ) -> f32 {
        let mut right = right_edge;
        for item in placed.iter().rev() {
            let (width, height) = measure(canvas, &self.widgets.heights, item);
            let height = height.min(bar.h);
            right -= width;
            let at = Rect::new(right, bar.y + (bar.h - height) / 2.0, width, height);
            self.widgets.draw(canvas, &mut self.controls.ui, item, at, &mut self.hits);
            right -= BAR_GAP;
        }
        right
    }

    /// Draws `placed` from `left` on; returns where the next thing may start.
    pub(super) fn draw_left_status_widgets(
        &mut self,
        canvas: &mut Canvas<'_>,
        placed: &[Item],
        bar: Rect,
        mut left: f32,
    ) -> f32 {
        for item in placed {
            let (width, height) = measure(canvas, &self.widgets.heights, item);
            let height = height.min(bar.h);
            let at = Rect::new(left, bar.y + (bar.h - height) / 2.0, width, height);
            self.widgets.draw(canvas, &mut self.controls.ui, item, at, &mut self.hits);
            left += width + BAR_GAP;
        }
        left
    }

    /// The row `text` of a bar dropdown was chosen.
    pub(super) fn chose(&mut self, origin: Origin, text: &str) {
        let value = serde_json::json!(text).to_string();
        self.widgets.pending.push((origin, Payload::Component { action: "press", value }));
    }

    /// Panels extensions put over the window, stacked in its middle.
    pub(super) fn draw_overlays(&mut self, canvas: &mut Canvas<'_>, placed: &[Item]) {
        if placed.is_empty() {
            return;
        }
        let (width, height) = self.window;
        let sizes: Vec<(f32, f32)> = placed.iter().map(|item| measure(canvas, &self.widgets.heights, item)).collect();
        let total: f32 = sizes.iter().map(|s| s.1).sum::<f32>() + 12.0 * (sizes.len() - 1) as f32;
        let mut y = ((height - total) / 2.0).max(16.0);
        for (item, (w, h)) in placed.iter().zip(sizes) {
            let w = w.min(width - 32.0);
            let at = Rect::new((width - w) / 2.0, y, w, h);
            // What lies under a panel is not reached through it.
            self.widgets.spot(&item.node, at, Does::Block);
            self.hits.push(at, Hit::Widget(self.widgets.spots.len() - 1));
            if item.node.properties.background.is_none() && item.node.properties.style.background.is_none() {
                loog_ui::kit::framed(canvas, &theme(), at, 8.0, c().surface);
            }
            self.widgets.draw(canvas, &mut self.controls.ui, item, at, &mut self.hits);
            y += h + 12.0;
        }
    }

    /// Starts and ends the record of what views were drawn.
    pub(super) fn begin_widgets(&mut self) {
        self.widgets.spots.clear();
        self.widgets.parts.clear();
        self.widgets.listed = std::mem::take(&mut self.widgets.lists);
        self.widgets.scrolling.clear();
        self.widgets.pointer = self.pointer;
    }

    /// Gives the library the presses of the parts it drew for components.
    pub(super) fn name_parts(&mut self) {
        for &list in &self.widgets.lists {
            self.controls.list_of(list);
        }
        // What opened a popup is gone, so the popup goes too: left open it
        // would keep every event, with nothing shown to take them.
        for &list in &self.widgets.listed {
            if !self.widgets.lists.contains(&list) {
                self.controls.ui.close(loog_ui::core::part(list, 100));
            }
        }
        // The buttons of a component's notices are pressed like its parts.
        for button in self.controls.ui.toast_controls() {
            self.controls.named(button, Hit::Panel);
        }
        for &(part, spot) in &self.widgets.parts {
            self.controls.named(part, Hit::Widget(spot));
        }
    }

    /// Whether a part of a component has the keys.
    pub(super) fn component_focused(&self) -> bool {
        let focused = self.controls.ui.focused();
        focused.is_some_and(|at| self.widgets.parts.iter().any(|(part, _)| *part == at))
    }

    /// Gives a key to the component that has them, and takes them from it on a
    /// press elsewhere or Escape. True when the event is used up.
    pub(super) fn component_keys(&mut self, event: Event) -> bool {
        // A menu opens on the other button, which the window keeps otherwise.
        if let Event::PointerDown { x, y, button: Button::Secondary, .. } = event {
            let under = self.controls.ui.under(x, y);
            if under.is_some_and(|at| self.widgets.parts.iter().any(|(part, _)| *part == at))
                && self.controls.ui.event(event)
            {
                return true;
            }
        }
        if !self.component_focused() {
            return false;
        }
        match event {
            Event::Key { key: loog_render::Key::Escape, .. } => {
                self.controls.ui.blur();
                true
            }
            Event::Key { .. } | Event::Text(_) => self.controls.ui.event(event),
            Event::PointerDown { x, y, .. } => {
                let under = self.controls.ui.under(x, y);
                if !under.is_some_and(|at| self.widgets.parts.iter().any(|(part, _)| *part == at)) {
                    self.controls.ui.blur();
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn tell_widgets(&mut self) {
        let pending = std::mem::take(&mut self.widgets.pending);
        #[cfg(test)]
        self.widgets.told.extend(pending.iter().map(|(_, payload)| payload.clone()));
        let Some(services) = &self.language.services else { return };
        for (origin, payload) in pending {
            services.widget_event(origin, payload);
        }
    }

    fn widget_says(&mut self, origin: Origin, payload: Payload) {
        self.widgets.pending.push((origin, payload));
        self.tell_widgets();
    }

    pub(super) fn focus_widget(&mut self, origin: Option<Origin>) {
        if self.widgets.focused == origin {
            return;
        }
        if let Some(old) = std::mem::replace(&mut self.widgets.focused, origin.clone()) {
            self.widget_says(old, Payload::Focus(false));
        }
        if let Some(new) = origin {
            self.widget_says(new, Payload::Focus(true));
        }
    }

    /// The pointer went down on the part `spot` of a view.
    pub(super) fn press_widget(&mut self, spot: usize, x: f32, y: f32, button: Button) {
        let Some(Spot { origin, rect, does }) = self.widgets.spots.get(spot) else { return };
        let (origin, rect, does) = (origin.clone(), *rect, *does);
        if does != Does::Input {
            self.focus_widget(None);
        }
        let primary = button == Button::Primary;
        match does {
            Does::Click if primary => self.widget_says(origin, Payload::Click),
            // The first press selects; a press on the selected row activates it.
            Does::Row { index, selected } if primary => {
                let payload = if selected { Payload::Activated(index) } else { Payload::Selected(index) };
                self.widget_says(origin, payload);
            }
            Does::Input => {
                self.focus_widget(Some(origin));
                self.focus = Focus::Widget;
            }
            Does::Canvas { width, height } => {
                self.widgets.dragging = Some(spot);
                let key = match button {
                    Button::Primary => PointerKey::Primary,
                    Button::Middle => PointerKey::Middle,
                    _ => PointerKey::Secondary,
                };
                let (x, y) = in_surface(rect, width, height, x, y);
                self.widget_says(origin, Payload::Pointer { x, y, phase: PointerPhase::Down, button: Some(key) });
            }
            _ => {}
        }
    }

    /// The pointer moved over a canvas with nothing held down.
    pub(super) fn hover_widget(&mut self, x: f32, y: f32) {
        if self.widgets.dragging.is_some() || self.drag.is_some() {
            return;
        }
        let Some(Hit::Widget(spot)) = self.hits.at(x, y) else { return };
        let Some(Spot { origin, rect, does: Does::Canvas { width, height } }) = self.widgets.spots.get(spot) else {
            return;
        };
        let (origin, (x, y)) = (origin.clone(), in_surface(*rect, *width, *height, x, y));
        self.widget_says(origin, Payload::Pointer { x, y, phase: PointerPhase::Move, button: None });
    }

    /// The pointer moved, or was let go after a press on a canvas.
    pub(super) fn drag_widget(&mut self, x: f32, y: f32, phase: PointerPhase) -> bool {
        let Some(spot) = self.widgets.dragging else { return false };
        if phase == PointerPhase::Up {
            self.widgets.dragging = None;
        }
        let Some(Spot { origin, rect, does: Does::Canvas { width, height } }) = self.widgets.spots.get(spot) else {
            return false;
        };
        let (origin, (x, y)) = (origin.clone(), in_surface(*rect, *width, *height, x, y));
        self.widget_says(origin, Payload::Pointer { x, y, phase, button: None });
        true
    }

    pub(super) fn wheel_widget(&mut self, spot: usize, across: f32, down: f32) -> bool {
        // A component that scrolls keeps the wheel, at its ends too.
        if self.widgets.scrolling.contains(&spot) {
            let (x, y) = self.pointer;
            return self.controls.ui.event(Event::Wheel { x, y, delta: down });
        }
        // A row or a button inside a list scrolls the list behind it.
        let Some(under) = self.widgets.spots.get(spot).map(|s| (s.rect.x + s.rect.w / 2.0, s.rect.y + s.rect.h / 2.0)) else {
            return false;
        };
        let found = self.widgets.spots.iter().rev().find(|s| {
            s.rect.contains(under.0, under.1) && matches!(s.does, Does::Scroll { .. } | Does::Canvas { .. })
        });
        let Some(Spot { origin, does, .. }) = found else { return false };
        match *does {
            Does::Scroll { most } => {
                let offset = self.widgets.scrolls.entry(origin.public_id()).or_default();
                let next = (*offset + down * ROW_H * 3.0).clamp(0.0, most);
                std::mem::replace(offset, next) != next
            }
            _ => {
                let origin = origin.clone();
                self.widget_says(origin, Payload::Wheel(across * NOTCH, down * NOTCH));
                true
            }
        }
    }

    pub(super) fn widget_typed(&mut self) {
        let Some(origin) = self.widgets.focused.clone() else { return };
        let Some(text) = self.widgets.field().map(|field| field.text().to_owned()) else { return };
        self.widget_says(origin, Payload::Input(text));
    }
}

fn in_surface(r: Rect, width: u32, height: u32, x: f32, y: f32) -> (f32, f32) {
    (
        (x - r.x) * width as f32 / r.w.max(1.0),
        (y - r.y) * height as f32 / r.h.max(1.0),
    )
}
