//! The state behind every component: what is on screen, what has focus, what is
//! open, and one way of acting on a control whether the pointer, the keyboard or
//! assistive technology asked.

use crate::effects::ScrollFade;
use crate::focus::Focus;
use crate::layout::Scroll;
use crate::motion::{channel, Motions, HOVER, MOVE, PRESS};
use crate::overlay::Overlays;
use crate::surfaces::{Kind, Toast, TOAST_SECONDS};
use crate::theme::Theme;
use loog_render::{
    AccessNode, Action, Button, Canvas, Color, Cursor, EdgeFade, Event, FrameInfo, Key, Rect, Role, TextEdit,
};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub type Id = u64;

/// A stable number for a name.
pub fn id(name: &str) -> Id {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// The number of the `n`th part of something.
pub fn part(of: Id, n: usize) -> Id {
    // Spread `of` out first, so that small numbers with small parts cannot meet.
    let spread = of.wrapping_add(1).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (spread ^ (n as u64).wrapping_add(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0x94d0_49bb_1331_11eb)
}

#[cfg(test)]
mod tests {
    use super::part;

    #[test]
    fn parts_of_small_numbers_do_not_collide() {
        let mut seen = std::collections::HashSet::new();
        for of in 0..500 {
            for n in 0..500 {
                assert!(seen.insert(part(of, n) as u32), "{of} {n}");
            }
        }
    }
}

/// The byte offset nearest to a point, of the places a caret can stand in a
/// field: each as where it is and which offset it is.
pub fn nearest_stop(stops: &[(f32, f32, usize)], (x, y): (f32, f32)) -> usize {
    let far = |s: &(f32, f32, usize)| ((s.1 - y).abs(), (s.0 - x).abs());
    stops
        .iter()
        .min_by(|a, b| far(a).partial_cmp(&far(b)).unwrap_or(std::cmp::Ordering::Equal))
        .map_or(0, |s| s.2)
}

/// Which characters a field takes.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Filter {
    #[default]
    Any,
    Digits,
    Alphanumeric,
}

impl Filter {
    fn takes(self, c: char) -> bool {
        match self {
            Filter::Any => true,
            Filter::Digits => c.is_ascii_digit(),
            Filter::Alphanumeric => c.is_alphanumeric(),
        }
    }
}

/// What acting on a control does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Behaviour {
    /// Shown to assistive technology, but cannot be acted on.
    Still,
    /// Only reports that it was pressed.
    Press,
    /// Flips `flag(id)`.
    Toggle,
    /// Sets `number(group)` to the index. Arrows move between the members.
    Pick(Id, usize),
    /// Flips one bit of `number(group)`.
    Multi(Id, usize),
    /// `number(id)` between two ends, by drag or arrows.
    Slide { min: f32, max: f32, step: f32, vertical: bool },
    /// Typed into; the text is `text(id)`.
    Field { multiline: bool, max: usize },
    /// Read only, but can be selected and copied.
    Selectable,
    /// Opens or closes the popup of that number.
    Open(Id),
    /// Closes it.
    Close(Id),
    /// Covers what is under a modal surface.
    Block,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: Id,
    pub role: Role,
    pub name: String,
    pub value: Option<String>,
    pub checked: Option<bool>,
    pub expanded: Option<bool>,
    pub selected: bool,
    pub disabled: bool,
    pub rect: Rect,
    pub behaviour: Behaviour,
    /// The popup to close once this was activated.
    pub closes: Option<Id>,
    /// Where the caret can stand, for fields: x of every character boundary,
    /// with its line and byte offset.
    pub stops: Vec<(f32, f32, usize)>,
    /// Which popup this is inside of, or 0.
    pub scope: u32,
    /// Members of a grid say how wide it is, for the up and down keys.
    pub columns: usize,
    /// Keys that, while this has focus, activate another control.
    pub keys: Vec<(Key, Id)>,
    /// What a slider thumb is measured along, when not its own area.
    pub track: Option<Rect>,
    /// A label passes activation and focus on to this control.
    pub forward: Option<Id>,
    /// The items a field's up, down and Enter keys choose among.
    pub list: Vec<Id>,
    pub filter: Filter,
    /// Enter sends what a multiline field holds; Shift+Enter adds a line.
    pub submits: bool,
    /// The popup a secondary press, or Shift+F10, opens.
    pub context: Option<Id>,
    /// The popup the left arrow closes: a submenu.
    pub left_closes: Option<Id>,
    /// Activating it stores its name as the text of this, which outlives the
    /// popup it is in.
    pub records: Option<Id>,
    /// A press on it closes open popups and still counts.
    pub through: bool,
}

impl Node {
    pub fn new(id: Id, role: Role, name: &str, rect: Rect, behaviour: Behaviour) -> Node {
        Node {
            id,
            role,
            name: name.to_string(),
            value: None,
            checked: None,
            expanded: None,
            selected: false,
            disabled: false,
            rect,
            behaviour,
            closes: None,
            stops: Vec::new(),
            scope: 0,
            columns: 1,
            keys: Vec::new(),
            track: None,
            forward: None,
            list: Vec::new(),
            filter: Filter::Any,
            submits: false,
            context: None,
            left_closes: None,
            records: None,
            through: false,
        }
    }

    fn focusable(&self) -> bool {
        !self.disabled && !matches!(self.behaviour, Behaviour::Still | Behaviour::Block)
    }
}

/// How a control should look right now.
#[derive(Clone, Copy, Default, Debug)]
pub struct Look {
    pub hover: bool,
    pub pressed: bool,
    /// Draw the focus ring.
    pub ring: bool,
    pub focused: bool,
    pub disabled: bool,
    /// `hover` and `pressed` as fills should show them: 0 to 1, on the way.
    pub glow: f32,
    pub down: f32,
}

type Deferred = Box<dyn FnOnce(&mut Ui, &mut Canvas<'_>)>;

pub struct Ui {
    pub theme: Theme,
    /// Lay out from right to left.
    pub rtl: bool,
    pub reduced_motion: bool,
    /// Scrollbars show only while the pointer is over their view, or has hold
    /// of them, coming and going with a fade.
    pub bars_on_hover: bool,
    /// Dividers carry no bar on their middle: the line itself lights up under
    /// the pointer.
    pub plain_splits: bool,
    /// The views of such bars, as drawn in this frame.
    watched: Vec<Rect>,
    /// Where the primary button went down, while it is held.
    held_from: Option<(f32, f32)>,
    /// What lay under it then.
    held_on: Option<Id>,
    /// The button was pressed since the pointer came onto what it is on.
    spent: bool,
    /// What is drawn now lies under a surface the owner shows.
    under: bool,
    /// Draw with the system's high contrast colours alone.
    pub high_contrast: bool,
    /// The hover card that is open and where it is, and whether it was asked
    /// for in this frame.
    pub(crate) panel: Option<(Id, Rect)>,
    pub(crate) panel_seen: bool,
    /// What the system last said about motion.
    system_still: bool,
    /// Seconds since the application started, and the size of the window.
    pub time: f64,
    pub screen: Rect,
    nodes: Vec<Node>,
    /// The controls of the frame before, which say what is still to be drawn
    /// over what this one draws.
    last: Vec<Node>,
    overlaid: Vec<Rect>,
    focus: Focus,
    popups: Overlays,
    /// Popups that stay until answered or closed.
    modal: HashSet<Id>,
    flags: HashMap<Id, bool>,
    numbers: HashMap<Id, f32>,
    texts: HashMap<Id, TextEdit>,
    scrolls: HashMap<Id, Scroll>,
    /// Scroll regions of this frame: id, area and content height.
    regions: Vec<(Id, Rect, f32)>,
    fired: Vec<Id>,
    hover: Option<(Id, f64)>,
    pressed: Option<Id>,
    pointer: (f32, f32),
    /// Where a press started, and where the pointer is, while the button is down.
    drag: Option<((f32, f32), (f32, f32))>,
    scope: u32,
    /// Controls added now are cut off by this.
    clip: Option<Rect>,
    deferred: Vec<Deferred>,
    pub(crate) motion: Motions,
    /// Set while what is drawn is on its way out: it shows, and nothing more.
    pub(crate) ghost: bool,
    /// Where the control with the focus ring is, though clipped from sight.
    pub(crate) sought: Option<Rect>,
    /// Toasts on their way out, each with its place in the stack.
    pub(crate) leaving: Vec<(Toast, usize)>,
    /// Give focus to the first control of a popup that just opened.
    enter: Option<u32>,
    cursor: Cursor,
    compose: (String, usize),
    /// Keys that act wherever focus is, with whether Ctrl is held.
    shortcuts: Vec<(Key, bool, Id)>,
    pub toasts: Vec<Toast>,
    pub(crate) toast_clock: f64,
    toast_serial: u32,
    /// The pointer moved since the last frame, so hovering means something.
    moved: bool,
}

impl Default for Ui {
    fn default() -> Ui {
        Ui::new(Theme::light())
    }
}

impl Ui {
    pub fn new(theme: Theme) -> Ui {
        Ui {
            theme,
            rtl: false,
            reduced_motion: false,
            bars_on_hover: false,
            plain_splits: false,
            watched: Vec::new(),
            held_from: None,
            held_on: None,
            spent: false,
            under: false,
            high_contrast: false,
            panel: None,
            panel_seen: false,
            system_still: false,
            time: 0.0,
            screen: Rect::default(),
            nodes: Vec::new(),
            last: Vec::new(),
            overlaid: Vec::new(),
            focus: Focus::default(),
            popups: Overlays::default(),
            modal: HashSet::new(),
            flags: HashMap::new(),
            numbers: HashMap::new(),
            texts: HashMap::new(),
            scrolls: HashMap::new(),
            regions: Vec::new(),
            fired: Vec::new(),
            hover: None,
            pressed: None,
            pointer: (-1.0, -1.0),
            drag: None,
            scope: 0,
            clip: None,
            deferred: Vec::new(),
            motion: Motions::default(),
            ghost: false,
            sought: None,
            leaving: Vec::new(),
            enter: None,
            cursor: Cursor::Arrow,
            compose: (String::new(), 0),
            shortcuts: Vec::new(),
            toasts: Vec::new(),
            toast_clock: 0.0,
            toast_serial: 0,
            moved: false,
        }
    }

    // ---- values -----------------------------------------------------------

    pub fn flag(&self, id: Id) -> bool {
        self.flags.get(&id).copied().unwrap_or(false)
    }

    pub fn set_flag(&mut self, id: Id, on: bool) {
        self.flags.insert(id, on);
    }

    /// The value, set to `initial` the first time it is asked for.
    pub fn flag_or(&mut self, id: Id, initial: bool) -> bool {
        *self.flags.entry(id).or_insert(initial)
    }

    pub fn number(&self, id: Id) -> f32 {
        self.numbers.get(&id).copied().unwrap_or(0.0)
    }

    pub fn number_or(&mut self, id: Id, initial: f32) -> f32 {
        *self.numbers.entry(id).or_insert(initial)
    }

    pub fn set_number(&mut self, id: Id, value: f32) {
        self.numbers.insert(id, value);
    }

    pub fn text(&self, id: Id) -> &str {
        self.texts.get(&id).map_or("", |t| t.text())
    }

    pub fn edit(&mut self, id: Id) -> &mut TextEdit {
        self.texts.entry(id).or_default()
    }

    pub fn set_text(&mut self, id: Id, text: &str) {
        let edit = self.edit(id);
        edit.select_all();
        edit.insert(text);
    }

    pub fn scroll(&mut self, id: Id) -> &mut Scroll {
        self.scrolls.entry(id).or_default()
    }

    /// The primary button went down at a point, on a control or on something
    /// the owner drags itself. Until [`Ui::let_go`] nothing but what was
    /// pressed answers to the pointer passing over it.
    pub fn hold(&mut self, at: (f32, f32)) {
        self.held_from = Some(at);
        self.held_on = self.hit(at);
        self.spent = true;
    }

    /// The button is up again: what lies under the pointer answers to it.
    pub fn let_go(&mut self) {
        if self.held_from.take().is_some() {
            let over = self.hit(self.pointer);
            self.spent &= over == self.hover.map(|h| h.0);
            self.hover = over.map(|id| (id, self.time));
        }
    }

    /// Whether the primary button is held.
    pub fn holding(&self) -> bool {
        self.held_from.is_some()
    }

    /// Where the pointer is as far as hovering goes: where it was pressed,
    /// while the button is held.
    pub fn hover_at(&self) -> (f32, f32) {
        self.held_from.unwrap_or(self.pointer)
    }

    /// Whether the pointer is on `area`, as a control there would be told, for
    /// an owner that paints and presses it by itself. The cursor is left alone.
    pub fn pointed(&mut self, id: Id, name: &str, area: Rect) -> bool {
        let cursor = self.cursor;
        let look = self.add(Node::new(id, Role::Button, name, area, Behaviour::Press));
        self.cursor = cursor;
        look.hover
    }

    /// Whether this control may answer to the pointer now.
    fn answers(&self, id: Id) -> bool {
        self.held_from.is_none() || self.pressed == Some(id) || self.held_on == Some(id)
    }

    /// Remembers a view the pointer's coming and going matters to.
    pub(crate) fn watch(&mut self, view: Rect) {
        self.watched.push(view);
    }

    /// Whether the pointer, going from one place to another, has come into or
    /// left a view whose bar shows only under it. For an owner that redraws
    /// only when something changes.
    pub fn crossed_view(&self, from: (f32, f32), to: (f32, f32)) -> bool {
        !self.holding() && self.watched.iter().any(|view| view.contains(from.0, from.1) != view.contains(to.0, to.1))
    }

    /// Whether the control was activated since the last frame.
    /// The controls activated since the last frame, the newest last.
    pub fn activations(&self) -> &[Id] {
        &self.fired
    }

    pub fn fired(&self, id: Id) -> bool {
        !self.ghost && self.fired.contains(&id)
    }

    pub fn compose(&self) -> (&str, usize) {
        (&self.compose.0, self.compose.1)
    }

    // ---- toasts -----------------------------------------------------------

    /// Shows a toast and returns its number.
    pub fn toast(&mut self, kind: Kind, text: &str, action: &str) -> u32 {
        self.toast_serial += 1;
        let serial = self.toast_serial;
        self.toasts.push(Toast { serial, kind, text: text.to_string(), action: action.to_string(), left: TOAST_SECONDS });
        serial
    }

    /// The buttons of the toasts shown, for a host that routes presses itself.
    pub fn toast_controls(&self) -> Vec<Id> {
        let ids = self.toasts.iter().map(|t| Id::from(t.serial));
        ids.flat_map(|serial| [part(serial, 1), part(serial, 2)]).collect()
    }

    /// Turns one (a loading one, say) into how it came out.
    pub fn resolve_toast(&mut self, serial: u32, kind: Kind, text: &str) {
        if let Some(t) = self.toasts.iter_mut().find(|t| t.serial == serial) {
            (t.kind, t.text, t.left) = (kind, text.to_string(), TOAST_SECONDS);
        }
    }

    /// Whether the focus ring is on the control.
    pub fn focus_ring(&self, id: Id) -> bool {
        self.focus.ring(id)
    }

    // ---- popups -----------------------------------------------------------

    pub fn is_open(&self, popup: Id) -> bool {
        self.popups.is_open(popup as u32)
    }

    pub fn open(&mut self, popup: Id) {
        if !self.is_open(popup) {
            // Its area arrives with the first frame it is drawn in.
            self.popups.open(popup as u32, self.screen, !self.modal.contains(&popup));
            self.focus.open(popup as u32);
            self.enter = Some(popup as u32);
        }
    }

    pub fn close(&mut self, popup: Id) {
        if self.is_open(popup) {
            for scope in self.popups.close_from(popup as u32) {
                self.focus.close(scope);
            }
        }
    }

    /// Makes Ctrl (or not) and `key` activate `target` wherever focus is.
    pub fn shortcut(&mut self, key: Key, ctrl: bool, target: Id) {
        if !self.ghost {
            self.shortcuts.push((key, ctrl, target));
        }
    }

    /// Makes each of these controls record its name in `into`.
    pub fn record(&mut self, controls: &[Id], into: Id) {
        for node in self.nodes.iter_mut().filter(|n| controls.contains(&n.id)) {
            node.records = Some(into);
        }
    }

    /// Where the last context menu was asked for.
    pub fn context_point(&self, popup: Id) -> (f32, f32) {
        (self.number(part(popup, 1)), self.number(part(popup, 2)))
    }

    fn open_context(&mut self, popup: Id, (x, y): (f32, f32)) {
        self.close(popup);
        self.set_number(part(popup, 1), x);
        self.set_number(part(popup, 2), y);
        self.open(popup);
    }

    /// Makes a popup one that pressing outside and Escape leave open.
    pub fn set_modal(&mut self, popup: Id) {
        self.modal.insert(popup);
    }

    /// Draws `f` over everything else. Controls in it belong to `popup`.
    pub fn popup(
        &mut self,
        popup: Id,
        area: Rect,
        f: impl FnOnce(&mut Ui, &mut Canvas<'_>) + 'static,
    ) {
        // It drops into place from the control it belongs to.
        self.floating(popup, area, MOVE, move |ui, c, p| ui.arriving(c, p, 0.0, -6.0, f));
    }

    /// As [`Ui::popup`], for one that arrives in its own way: `f` is handed
    /// how far in it is, 0 to 1. Called for as long as [`Ui::showing`].
    pub fn floating(
        &mut self,
        popup: Id,
        area: Rect,
        seconds: f32,
        f: impl FnOnce(&mut Ui, &mut Canvas<'_>, f32) + 'static,
    ) {
        let ghost = self.ghost || !self.is_open(popup);
        if !ghost {
            self.popups.moved(popup as u32, area);
        }
        self.deferred.push(Box::new(move |ui, c| {
            let p = ui.shown(popup, seconds);
            if p <= 0.0 && ghost {
                return;
            }
            let scope = std::mem::replace(&mut ui.scope, popup as u32);
            let outer = std::mem::replace(&mut ui.ghost, ghost);
            f(ui, c, p);
            (ui.scope, ui.ghost) = (scope, outer);
        }));
    }

    /// Draws `f` over everything else, in the current scope.
    pub fn later(&mut self, f: impl FnOnce(&mut Ui, &mut Canvas<'_>) + 'static) {
        let (scope, ghost) = (self.scope, self.ghost);
        self.deferred.push(Box::new(move |ui, c| {
            let outer = (std::mem::replace(&mut ui.scope, scope), std::mem::replace(&mut ui.ghost, ghost));
            f(ui, c);
            (ui.scope, ui.ghost) = outer;
        }));
    }

    /// From here on, what is drawn lies under a surface of the owner's own, or
    /// with `false` no longer does: what lies under one gives no hints. Returns
    /// how it was, to be given back. The library's popups need no telling.
    pub fn cover(&mut self, under: bool) -> bool {
        std::mem::replace(&mut self.under, under)
    }

    /// Whether a popup or another surface lies over what is drawn now.
    pub fn hushed_by_surface(&self) -> bool {
        self.under || self.popups.top().is_some_and(|top| top != self.scope)
    }

    /// Whether a hint for the control `id`, drawn now, would be in the way: a
    /// popup or another surface lies over it, or the button was pressed on it
    /// and the pointer has not left since. A hint and what a press opens are
    /// never up together.
    pub fn hushed(&self, id: Id) -> bool {
        self.hushed_by_surface() || (!self.focus.ring(id) && (self.spent || self.holding()))
    }

    /// From here on, what is added is only looked at, or with `false` can be
    /// used again. Returns how it was, to be given back.
    pub fn look_only(&mut self, only: bool) -> bool {
        std::mem::replace(&mut self.ghost, only)
    }

    // ---- a frame ----------------------------------------------------------

    pub fn begin(&mut self, info: &FrameInfo<'_>) {
        self.time = info.time;
        // A card whose owner is no longer drawn holds nothing.
        if !std::mem::take(&mut self.panel_seen) {
            self.panel = None;
        }
        self.watched.clear();
        // A change of the system's setting wins over what was chosen before.
        if info.preferences.reduced_motion != self.system_still {
            self.system_still = info.preferences.reduced_motion;
            self.reduced_motion = self.system_still;
        }
        self.high_contrast = info.preferences.contrast.is_some();
        self.screen = Rect::new(0.0, 0.0, info.width, info.height);
        std::mem::swap(&mut self.last, &mut self.nodes);
        self.nodes.clear();
        self.overlaid.clear();
        self.regions.clear();
        self.shortcuts.clear();
        self.scope = 0;
        self.cursor = Cursor::Arrow;
        self.motion.begin();
        self.ghost = false;
        self.under = false;
        self.sought = None;
    }

    /// Draws what was put off, and settles focus for the next event.
    pub fn end(&mut self, c: &mut Canvas<'_>) {
        while !self.deferred.is_empty() {
            for f in std::mem::take(&mut self.deferred) {
                f(self, c);
            }
        }
        self.focus.begin();
        // A scrollbar's thumb is no stop: the region it belongs to takes the keys.
        for n in self.nodes.iter().filter(|n| n.focusable() && !(n.forward.is_some() && n.role == Role::Slider)) {
            self.focus.add(n.id, n.scope);
        }
        if let Some(scope) = self.enter.take() {
            // A list opens on what is chosen in it.
            let inside = |n: &&Node| n.scope == scope && n.focusable();
            let first = self.nodes.iter().find(|n| inside(n) && n.selected);
            if let Some(id) = first.or_else(|| self.nodes.iter().find(inside)).map(|n| n.id) {
                self.focus.show(id);
                c.animate();
            }
        }
        // What was drawn before a control was activated shows the old state.
        if !self.fired.is_empty() {
            self.fired.clear();
            c.animate();
        }
        self.motion.end();
        if self.motion.moving {
            c.animate();
        }
        // The pointer is left as it is over what is not a control.
        if self.cursor != Cursor::Arrow {
            c.cursor(self.cursor);
        }
        self.moved = false;
    }

    /// Puts a control on screen and says how to draw it.
    pub fn add(&mut self, mut node: Node) -> Look {
        node.scope = self.scope;
        if self.clip.is_some() && !self.ghost && self.focus.ring(node.id) {
            self.sought = Some(node.rect);
        }
        if let Some(c) = self.clip {
            let r = node.rect;
            let (x, y) = (r.x.max(c.x), r.y.max(c.y));
            let w = ((r.x + r.w).min(c.x + c.w) - x).max(0.0);
            let h = ((r.y + r.h).min(c.y + c.h) - y).max(0.0);
            node.rect = Rect::new(x, y, w, h);
        }
        if self.ghost {
            let at = |ch| self.motion.peek(node.id, ch, self.time);
            return Look { disabled: node.disabled, glow: at(channel::HOVER), down: at(channel::PRESS), ..Look::default() };
        }
        let hover = !node.disabled && self.answers(node.id) && self.hit(self.pointer) == Some(node.id);
        let mut look = Look {
            hover: hover || (!node.disabled && self.hover.is_some_and(|h| h.0 == node.id)),
            pressed: self.pressed == Some(node.id),
            ring: self.focus.ring(node.id),
            focused: self.focus.has(node.id),
            disabled: node.disabled,
            glow: 0.0,
            down: 0.0,
        };
        if !matches!(node.behaviour, Behaviour::Still | Behaviour::Block) {
            look.glow = self.fade(node.id, channel::HOVER, look.hover, HOVER);
            look.down = self.fade(node.id, channel::PRESS, look.pressed, PRESS);
        }
        if look.hover {
            self.cursor = match node.behaviour {
                Behaviour::Field { .. } | Behaviour::Selectable => Cursor::Text,
                Behaviour::Still | Behaviour::Block => self.cursor,
                _ => Cursor::Pointer,
            };
        }
        self.nodes.push(node);
        look
    }

    /// A region that the wheel scrolls. Returns how far it is scrolled.
    pub fn region(&mut self, id: Id, area: Rect, content: f32) -> f32 {
        if self.ghost {
            return self.scrolls.get(&id).map_or(0.0, |s| s.offset);
        }
        self.regions.push((id, area, content));
        let scroll = self.scrolls.entry(id).or_default();
        scroll.by(0.0, content, area.h);
        scroll.offset
    }

    /// Draws `f` cut off at `area`, for the eye and for the pointer alike.
    pub fn clipped(
        &mut self,
        c: &mut Canvas<'_>,
        area: Rect,
        f: impl FnOnce(&mut Ui, &mut Canvas<'_>),
    ) {
        self.faded(c, area, false, (0.0, 0.0), f);
    }

    /// [`Ui::clipped`] with the two ends of `area` fading out, that far in: the
    /// top and bottom, or with `across` the sides, the start first. See
    /// [`crate::effects::ScrollFade::edges`].
    pub fn faded(
        &mut self,
        c: &mut Canvas<'_>,
        area: Rect,
        across: bool,
        (start, end): (f32, f32),
        f: impl FnOnce(&mut Ui, &mut Canvas<'_>),
    ) {
        // Nothing is to be hard to read in high contrast.
        let (start, end) = if self.high_contrast { (0.0, 0.0) } else { (start, end) };
        let fade = match (across, self.rtl) {
            (false, _) => EdgeFade { top: start, bottom: end, ..Default::default() },
            (true, false) => EdgeFade { left: start, right: end, ..Default::default() },
            (true, true) => EdgeFade { right: start, left: end, ..Default::default() },
        };
        let outer = self.clip;
        // Inside another clip, only what both leave can be pressed.
        self.clip = Some(outer.map_or(area, |o| {
            let (x, y) = (area.x.max(o.x), area.y.max(o.y));
            let w = ((area.x + area.w).min(o.x + o.w) - x).max(0.0);
            let h = ((area.y + area.h).min(o.y + o.h) - y).max(0.0);
            Rect::new(x, y, w, h)
        }));
        c.clip_fade(area, fade, |c| f(self, c));
        self.clip = outer;
    }

    /// What `fade` does to a view `offset` into its content, for an owner that
    /// clips the view itself. Nothing is faded in high contrast.
    pub fn edge_fade(&self, fade: ScrollFade, offset: f32, content: f32, view: f32) -> EdgeFade {
        if self.high_contrast {
            return EdgeFade::default();
        }
        let (top, bottom) = fade.edges(offset, content, view);
        EdgeFade { top, bottom, ..Default::default() }
    }

    /// A colour that carries meaning of its own, unless only the system's may
    /// be used.
    pub fn accent(&self, color: Color) -> Color {
        if self.high_contrast { self.theme.primary } else { color }
    }

    /// Seconds the pointer has rested on the control, if it is on it.
    pub fn resting(&self, id: Id) -> Option<f64> {
        self.hover.filter(|h| h.0 == id).map(|h| self.time - h.1)
    }

    /// `true` once the pointer or keyboard has been on the control long enough;
    /// asks to be drawn again when it will have been.
    pub fn hinted(&mut self, c: &mut Canvas<'_>, id: Id, delay: f64) -> bool {
        if self.ghost || self.hushed(id) {
            return false;
        }
        if self.focus.ring(id) {
            return true;
        }
        match self.resting(id) {
            Some(rested) if rested >= delay => true,
            Some(rested) => {
                c.animate_every(Duration::from_secs_f64(delay - rested));
                false
            }
            None => false,
        }
    }

    pub fn focused(&self) -> Option<Id> {
        self.focus.current()
    }

    /// Takes the keys away from whatever has them.
    pub fn blur(&mut self) {
        self.focus.click(None);
    }

    pub fn set_focus(&mut self, id: Id) {
        self.focus.click(Some(id));
    }

    /// Whether the pointer has moved since the last frame.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Names a control already added, for one drawn without visible text.
    pub fn rename(&mut self, id: Id, name: &str) {
        if let Some(node) = self.nodes.iter_mut().rev().find(|n| n.id == id) {
            node.name = name.to_string();
        }
    }

    pub fn set_cursor(&mut self, cursor: Cursor) {
        if !self.ghost {
            self.cursor = cursor;
        }
    }

    /// Like `region`, for content wider than its area. The wheel moves it
    /// sideways.
    pub fn region_across(&mut self, id: Id, area: Rect, content: f32) -> f32 {
        self.region(id, area, content - area.w + area.h)
    }

    /// Arrows, page keys, Home and End on a focused scrolling region.
    fn scroll_keys(&mut self, id: Id, key: Key) -> bool {
        let Some(&(_, area, content)) = self.regions.iter().find(|r| r.0 == id) else {
            return false;
        };
        let by = match key {
            Key::Down | Key::Right => 40.0,
            Key::Up | Key::Left => -40.0,
            Key::PageDown => area.h,
            Key::PageUp => -area.h,
            Key::End => content,
            Key::Home => -content,
            _ => return false,
        };
        self.scroll(id).by(by, content, area.h)
    }

    pub fn drag(&self) -> Option<((f32, f32), (f32, f32))> {
        self.drag
    }

    pub fn pressed(&self) -> Option<Id> {
        self.pressed
    }

    pub fn pointer(&self) -> (f32, f32) {
        self.pointer
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    fn hit(&self, (x, y): (f32, f32)) -> Option<Id> {
        // A disabled control lets the pointer through to what frames it.
        let node = self.nodes.iter().rev().find(|n| {
            n.rect.contains(x, y)
                && n.behaviour != Behaviour::Still
                && (!n.disabled || n.behaviour == Behaviour::Block)
        })?;
        (node.behaviour != Behaviour::Block).then_some(node.id)
    }

    /// The control that takes the pointer at this place.
    pub fn under(&self, x: f32, y: f32) -> Option<Id> {
        self.hit((x, y))
    }

    /// Whether a control takes the pointer at this place.
    pub fn covers(&self, x: f32, y: f32) -> bool {
        self.hit((x, y)).is_some()
    }

    /// The surfaces the components put over the window by themselves, hover
    /// cards and toasts, once the frame that drew them has ended: a window with
    /// hit testing of its own keeps the pointer off what is under them.
    pub fn overlaid(&self) -> &[Rect] {
        &self.overlaid
    }

    /// Keeps the pointer off what lies under a surface of the library's own.
    pub(crate) fn overlay(&mut self, id: Id, r: Rect) {
        if !self.ghost {
            self.overlaid.push(r);
        }
        self.add(Node::new(id, Role::Group, "", r, Behaviour::Block));
    }

    /// Whether the pointer is on `r` with no surface over it. Whatever lights
    /// up by where the pointer is, rather than as a control of its own, asks
    /// this, so that a menu or a card over it keeps it dark.
    pub fn points_at(&self, r: Rect) -> bool {
        let (x, y) = self.hover_at();
        r.contains(x, y) && !self.shielded((x, y))
    }

    /// Whether a surface lies over what is drawn now at this place. One already
    /// drawn in this frame is under it; one of the frame before that is yet to
    /// be drawn is over it.
    fn shielded(&self, (x, y): (f32, f32)) -> bool {
        self.last
            .iter()
            .filter(|n| n.behaviour == Behaviour::Block && n.rect.contains(x, y))
            .any(|over| !self.nodes.iter().any(|n| n.behaviour == Behaviour::Block && n.id == over.id))
    }

    // ---- acting -----------------------------------------------------------

    /// What a click, Enter, Space or assistive technology does.
    pub fn activate(&mut self, id: Id) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        if node.disabled {
            return false;
        }
        let (behaviour, closes) = (node.behaviour, node.closes);
        if let Some(into) = node.records {
            let name = node.name.clone();
            self.set_text(into, &name);
        }
        let Some(node) = self.node(id) else {
            return false;
        };
        if let Some(target) = node.forward {
            self.focus.click(Some(target));
            return self.activate(target) || self.node(target).is_some();
        }
        match behaviour {
            Behaviour::Still | Behaviour::Block | Behaviour::Selectable => return false,
            Behaviour::Press => {}
            Behaviour::Toggle => {
                let on = self.flag(id);
                self.set_flag(id, !on);
            }
            Behaviour::Pick(group, index) => self.set_number(group, index as f32),
            Behaviour::Multi(group, index) => {
                let mask = self.number(group) as u32 ^ (1 << index);
                self.set_number(group, mask as f32);
            }
            Behaviour::Slide { .. } | Behaviour::Field { .. } => {}
            Behaviour::Open(popup) => {
                if self.is_open(popup) {
                    self.close(popup);
                } else {
                    self.open(popup);
                }
            }
            Behaviour::Close(popup) => self.close(popup),
        }
        self.fired.push(id);
        if let Some(popup) = closes {
            self.close(popup);
        }
        true
    }

    fn slide_to(&mut self, id: Id, (x, y): (f32, f32)) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        let Behaviour::Slide { min, max, step, vertical } = node.behaviour else {
            return false;
        };
        let r = node.track.unwrap_or(node.rect);
        let at = if vertical {
            1.0 - (y - r.y) / r.h
        } else {
            let t = (x - r.x) / r.w;
            if self.rtl { 1.0 - t } else { t }
        };
        let raw = min + at.clamp(0.0, 1.0) * (max - min);
        let value = (min + ((raw - min) / step).round() * step).clamp(min, max);
        let old = self.number(id);
        self.set_number(id, value);
        old != value
    }

    /// The byte offset in a field nearest to a point.
    fn offset_at(node: &Node, at: (f32, f32)) -> usize {
        nearest_stop(&node.stops, at)
    }

    fn pointer_moved(&mut self, at: (f32, f32)) -> bool {
        self.pointer = at;
        if let Some(drag) = &mut self.drag {
            drag.1 = at;
        }
        let over = self.hit(at).filter(|&id| self.answers(id));
        let changed = over != self.hover.map(|h| h.0);
        if changed {
            self.hover = over.map(|id| (id, self.time));
            self.spent = false;
        }
        let Some(pressed) = self.pressed else {
            return changed;
        };
        if let Some(node) = self.node(pressed) {
            if matches!(node.behaviour, Behaviour::Field { .. } | Behaviour::Selectable) {
                let offset = Self::offset_at(node, at);
                self.edit(pressed).drag(offset);
                return true;
            }
        }
        self.slide_to(pressed, at) || self.drag.is_some()
    }

    fn arrows(&mut self, id: Id, key: Key) -> bool {
        let Some(node) = self.node(id) else {
            return false;
        };
        let (behaviour, role, columns) = (node.behaviour, node.role, node.columns);
        let mirrored = |k| if self.rtl { k == Key::Left } else { k == Key::Right };
        let forward = mirrored(key) || key == Key::Down;
        let back = matches!(key, Key::Left | Key::Right) && !mirrored(key) || key == Key::Up;
        if let Behaviour::Slide { min, max, step, .. } = behaviour {
            let up = mirrored(key) || key == Key::Up;
            let down = matches!(key, Key::Left | Key::Right) && !mirrored(key) || key == Key::Down;
            let now = self.number(id);
            let value = match key {
                Key::Home => min,
                Key::End => max,
                Key::PageUp => now + step * 10.0,
                Key::PageDown => now - step * 10.0,
                _ if up => now + step,
                _ if down => now - step,
                _ => return false,
            };
            self.set_number(id, value.clamp(min, max));
            return true;
        }
        if !(forward || back || matches!(key, Key::Home | Key::End)) {
            return false;
        }
        // The other members of the same list.
        let listed = matches!(role, Role::MenuItem | Role::ListItem);
        let group = |n: &Node| match (n.behaviour, behaviour) {
            (Behaviour::Pick(a, _), Behaviour::Pick(b, _)) if !listed => a == b,
            _ => listed && n.role == role,
        } && n.columns == columns;
        let scope = node.scope;
        let members: Vec<Id> = self
            .nodes
            .iter()
            .filter(|n| n.scope == scope && n.focusable() && group(n))
            .map(|n| n.id)
            .collect();
        let Some(at) = members.iter().position(|&m| m == id) else {
            return false;
        };
        let count = members.len();
        let to = match key {
            Key::Home => 0,
            Key::End => count - 1,
            Key::Down if columns > 1 => (at + columns).min(count - 1),
            Key::Up if columns > 1 => at.saturating_sub(columns),
            _ if forward => (at + 1) % count,
            _ => (at + count - 1) % count,
        };
        self.focus.show(members[to]);
        // Radio buttons and tabs are chosen by moving to them.
        if matches!(role, Role::Radio | Role::Tab) {
            self.activate(members[to]);
        }
        true
    }

    fn key(&mut self, event: Event, key: Key) -> bool {
        if self.focus.event(event) {
            return true;
        }
        if let Event::Key { mods, .. } = event {
            let found = self.shortcuts.iter().find(|s| s.0 == key && s.1 == (mods.ctrl || mods.meta));
            if let Some(&(_, _, target)) = found {
                return self.activate(target);
            }
        }
        // F8 goes to the notifications, which then wait.
        if key == Key::F(8) {
            if let Some(first) = self.toasts.first() {
                self.focus.show(part(first.serial.into(), 1));
                return true;
            }
        }
        let Some(id) = self.focus.current() else {
            return false;
        };
        let Some(node) = self.node(id) else {
            return false;
        };
        let (behaviour, role, node_submits) = (node.behaviour, node.role, node.submits);
        let Event::Key { mods, .. } = event else {
            return false;
        };
        if let (Key::F(10), true, Some(popup)) = (key, mods.shift, node.context) {
            let at = node.rect.center();
            self.open_context(popup, at);
            return true;
        }
        if let (Key::Left, Some(popup)) = (key, node.left_closes) {
            self.close(popup);
            return true;
        }
        if let Some(&(_, other)) = node.keys.iter().find(|k| k.0 == key) {
            return self.activate(other);
        }
        if behaviour == Behaviour::Selectable {
            let select_all = key == Key::Char('A') && mods.command();
            return match key {
                Key::Up | Key::Down => self.line_move(id, key == Key::Down, mods.shift),
                Key::Home | Key::End if !mods.command() => self.line_end(id, key == Key::End, mods.shift),
                Key::Left | Key::Right | Key::Home | Key::End => self.edit(id).key(key, mods),
                _ => select_all && self.edit(id).key(key, mods),
            };
        }
        if let Behaviour::Field { multiline, .. } = behaviour {
            if !node.list.is_empty() {
                let list = node.list.clone();
                let marked = part(id, 1);
                let at = (self.number(marked) as usize).min(list.len() - 1);
                let to = match key {
                    Key::Down => (at + 1) % list.len(),
                    Key::Up => (at + list.len() - 1) % list.len(),
                    Key::Enter => return self.activate(list[at]),
                    _ => return self.edit(id).key(key, mods),
                };
                self.set_number(marked, to as f32);
                return true;
            }
            if multiline {
                match key {
                    Key::Up | Key::Down => return self.line_move(id, key == Key::Down, mods.shift),
                    Key::PageUp | Key::PageDown => {
                        // As many lines as show.
                        let lines = self.node(id).map_or(1, |n| ((n.rect.h - 12.0) / 20.0).max(1.0) as usize);
                        return (0..lines).fold(false, |moved, _| {
                            self.line_move(id, key == Key::PageDown, mods.shift) || moved
                        });
                    }
                    Key::Home | Key::End if !mods.command() => {
                        return self.line_end(id, key == Key::End, mods.shift);
                    }
                    _ => {}
                }
            }
            if key == Key::Enter {
                let sends = node_submits && !mods.shift;
                if multiline && !mods.command() && !sends {
                    self.edit(id).insert("\n");
                } else {
                    self.fired.push(id);
                }
                return true;
            }
            return self.edit(id).key(key, mods);
        }
        if mods.command() {
            return false;
        }
        if self.scroll_keys(id, key) {
            return true;
        }
        match key {
            // A radio button is not switched off by pressing it again.
            Key::Enter | Key::Space => self.activate(id),
            Key::Down if matches!(role, Role::ComboBox) => self.activate(id),
            _ => self.arrows(id, key),
        }
    }

    /// To the start or end of the line the caret shows on.
    fn line_end(&mut self, id: Id, end: bool, extend: bool) -> bool {
        let caret = self.edit(id).caret();
        let Some(node) = self.node(id) else {
            return false;
        };
        let Some(&(_, y, _)) = node.stops.iter().rev().find(|s| s.2 == caret) else {
            return false;
        };
        let mut line = node.stops.iter().filter(|s| (s.1 - y).abs() < 0.5).map(|s| s.2);
        let Some(to) = (if end { line.next_back() } else { line.next() }) else {
            return false;
        };
        self.edit(id).press(to, 1, extend);
        true
    }

    /// Up and down between the lines of a field.
    fn line_move(&mut self, id: Id, down: bool, extend: bool) -> bool {
        let caret = self.edit(id).caret();
        let Some(node) = self.node(id) else {
            return false;
        };
        let Some(&(x, y, _)) = node.stops.iter().rev().find(|s| s.2 == caret) else {
            return false;
        };
        let beyond = node.stops.iter().filter(|s| if down { s.1 > y + 0.5 } else { s.1 < y - 0.5 });
        let line = if down {
            beyond.map(|s| s.1).fold(f32::MAX, f32::min)
        } else {
            beyond.map(|s| s.1).fold(f32::MIN, f32::max)
        };
        let to = node
            .stops
            .iter()
            .filter(|s| s.1 == line)
            .min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()))
            .map(|s| s.2);
        let Some(to) = to else {
            return false;
        };
        self.edit(id).press(to, 1, extend);
        true
    }

    /// Returns `true` if something visible changed.
    pub fn event(&mut self, event: Event) -> bool {
        let through = match event {
            Event::PointerDown { x, y, .. } => self
                .hit((x, y))
                .and_then(|id| self.node(id))
                .is_some_and(|n| n.through),
            _ => false,
        };
        let closed = self.popups.event(event);
        if !closed.is_empty() {
            for scope in closed {
                self.focus.close(scope);
            }
            if !through {
                return true;
            }
        }
        match event {
            Event::PointerMove { x, y } => {
                self.moved = true;
                self.pointer_moved((x, y))
            }
            Event::PointerLeave => {
                self.pointer = (-1.0, -1.0);
                self.hover.take().is_some()
            }
            Event::PointerDown { x, y, button: Button::Primary, mods, clicks } => {
                self.pointer = (x, y);
                self.drag = Some(((x, y), (x, y)));
                self.hold((x, y));
                let hit = self.hit((x, y));
                self.pressed = hit;
                self.focus.click(hit);
                if let Some(node) = hit.and_then(|id| self.node(id)) {
                    let id = node.id;
                    if matches!(node.behaviour, Behaviour::Field { .. } | Behaviour::Selectable) {
                        let offset = Self::offset_at(node, (x, y));
                        self.edit(id).press(offset, clicks, mods.shift);
                    }
                    self.slide_to(id, (x, y));
                }
                true
            }
            Event::PointerDown { x, y, button: Button::Secondary, .. } => {
                self.spent = true;
                let under = self.hit((x, y)).and_then(|id| self.node(id));
                match under.and_then(|n| n.context) {
                    Some(popup) => {
                        self.open_context(popup, (x, y));
                        true
                    }
                    None => false,
                }
            }
            Event::PointerUp { x, y, button: Button::Primary } => {
                self.drag = None;
                let pressed = self.pressed.take();
                self.pointer = (x, y);
                self.let_go();
                if pressed.is_some() && pressed == self.hit((x, y)) {
                    self.activate(pressed.unwrap_or_default());
                }
                true
            }
            Event::Wheel { x, y, delta } => {
                let found = self.regions.iter().rev().find(|r| r.1.contains(x, y)).copied();
                match found {
                    Some((id, area, content)) => self.scroll(id).by(delta * 60.0, content, area.h),
                    None => false,
                }
            }
            Event::Key { key, .. } => self.key(event, key),
            Event::Text(ch) => {
                let Some(node) = self.focus.current().and_then(|id| self.node(id)) else {
                    return false;
                };
                let (id, filter, listed) = (node.id, node.filter, !node.list.is_empty());
                let Behaviour::Field { max, .. } = node.behaviour else {
                    return false;
                };
                if !filter.takes(ch) {
                    return false;
                }
                if listed {
                    self.set_number(part(id, 1), 0.0);
                }
                let edit = self.edit(id);
                if edit.text().chars().count() - edit.selected().chars().count() >= max {
                    return false;
                }
                edit.insert(ch.encode_utf8(&mut [0; 4]));
                true
            }
            Event::Woken | Event::Focused => false,
            Event::Tick => true,
            _ => false,
        }
    }

    fn field(&mut self) -> Option<(Id, usize, bool)> {
        let node = self.focus.current().and_then(|id| self.node(id))?;
        match node.behaviour {
            Behaviour::Field { max, multiline } => Some((node.id, max, multiline)),
            _ => None,
        }
    }

    pub fn set_compose(&mut self, text: &str, caret: usize) -> bool {
        self.compose = (text.to_string(), caret);
        true
    }

    pub fn copy(&mut self, cut: bool) -> Option<String> {
        let node = self.focus.current().and_then(|id| self.node(id))?;
        let (id, writable) = match node.behaviour {
            Behaviour::Field { .. } => (node.id, true),
            Behaviour::Selectable => (node.id, false),
            _ => return None,
        };
        let cut = cut && writable;
        let edit = self.edit(id);
        if edit.selected().is_empty() {
            return None;
        }
        let text = edit.selected().to_string();
        if cut {
            edit.insert("");
        }
        Some(text)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        let Some((id, max, multiline)) = self.field() else {
            return false;
        };
        let filter = self.node(id).map_or(Filter::Any, |n| n.filter);
        let edit = self.edit(id);
        let room = max.saturating_sub(edit.text().chars().count() - edit.selected().chars().count());
        let fitted: String = text
            .chars()
            .filter(|&c| (multiline || c != '\n') && filter.takes(c))
            .take(room)
            .collect();
        edit.insert(&fitted);
        true
    }

    // ---- assistive technology ---------------------------------------------

    pub fn access(&self, out: &mut Vec<AccessNode>) {
        for n in self.nodes.iter().filter(|n| n.behaviour != Behaviour::Block) {
            out.push(AccessNode {
                id: n.id,
                role: n.role,
                name: n.name.clone(),
                value: n.value.clone(),
                checked: n.checked,
                expanded: n.expanded,
                selected: n.selected,
                disabled: n.disabled,
                focused: self.focus.has(n.id),
                rect: n.rect,
                parent: 0,
                range: match n.behaviour {
                    Behaviour::Slide { min, max, .. } => Some((f64::from(min), f64::from(max))),
                    _ => None,
                },
                text: None,
            });
        }
    }

    pub fn act(&mut self, id: Id, action: Action) -> bool {
        match action {
            // A field's selection is the person's to make.
            Action::Select { .. } => false,
            Action::Invoke => self.activate(id),
            Action::Focus => {
                let can = self.node(id).is_some_and(|n| n.focusable());
                if can {
                    self.focus.click(Some(id));
                }
                can
            }
            Action::SetValue(value) => match self.node(id).map(|n| (n.behaviour, n.disabled)) {
                Some((Behaviour::Field { .. }, false)) => {
                    self.set_text(id, &value);
                    true
                }
                Some((Behaviour::Slide { min, max, .. }, false)) => {
                    let Ok(number) = value.parse::<f32>() else {
                        return false;
                    };
                    self.set_number(id, number.clamp(min, max));
                    true
                }
                _ => false,
            },
        }
    }
}
