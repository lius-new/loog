//! Loog's clickable things drawn by the component library, and the clicks on
//! them brought back to the same places the rest of the window reports to.

use super::super::theme::{c, UI_SIZE};
use super::*;
use loog_ui::core::{part, id, Behaviour, Look, Node, Ui};
use loog_ui::display::{scroll_bar, split_grip};
use loog_ui::forms::{checkbox_face, face, toggle_face, ButtonStyle, Size, Tick, ToggleStyle, Variant};
use loog_render::Role;
use loog_ui::kit::{hot, row_fill, place_id, Mark};
use loog_ui::surfaces::Inks;
use loog_ui::theme::Theme;

/// The components' colours and measures, taken from the theme in use.
pub(crate) fn theme() -> Theme {
    let p = c();
    Theme {
        background: p.bg,
        foreground: p.text,
        card: p.surface,
        muted: p.active_tab,
        muted_foreground: p.text_muted,
        primary: p.accent,
        primary_foreground: p.on_accent,
        destructive: p.error,
        destructive_foreground: p.on_accent,
        border: p.border,
        ring: p.accent,
        radius: 4.0,
        text: UI_SIZE,
        hover: p.active_line,
        side: p.sidebar,
        thumb: p.thumb(),
        selected: p.selection,
    }
}

/// The components on screen and what each stands for.
pub(crate) struct Controls {
    pub(super) ui: Ui,
    shown: Vec<(u64, Hit)>,
    /// How many components lie under an overlay, and so take no presses.
    pub(super) floor: usize,
    /// The scrollbar under the pointer, and whether that has just changed.
    bar: Option<u64>,
    pub(super) stirred: bool,
    /// A press on a component that only lends its look is down.
    felt: bool,
    /// The lists of the selects drawn so far. Menus and dialogs are not among
    /// them: the window drives those.
    lists: std::collections::HashSet<u64>,
}

impl Default for Controls {
    fn default() -> Self {
        let mut ui = Ui::new(theme());
        ui.bars_on_hover = true;
        ui.plain_splits = true;
        Controls { ui, shown: Vec::new(), floor: 0, bar: None, stirred: false, felt: false, lists: Default::default() }
    }
}

impl Controls {
    pub(super) fn begin(&mut self, info: &FrameInfo<'_>) {
        self.ui.begin(info);
        self.ui.theme = theme();
        self.shown.clear();
    }

    /// Settles the frame, asking for more of them while anything moves.
    pub(super) fn end(&mut self, canvas: &mut Canvas<'_>) {
        self.ui.end(canvas);
    }

    /// The name a component for `hit` goes by, remembered for this frame.
    pub(super) fn name(&mut self, hit: Hit) -> u64 {
        let name = id(&format!("{hit:?}"));
        self.shown.push((name, hit));
        name
    }

    /// Tells what a component drawn elsewhere under this name stands for.
    pub(super) fn named(&mut self, name: u64, hit: Hit) {
        self.shown.push((name, hit));
    }

    /// The scrollbar at a point, unless something lies over it.
    fn bar_at(&self, x: f32, y: f32) -> Option<u64> {
        let under = self.ui.under(x, y)?;
        let at = self.ui.nodes().iter().position(|node| node.id == under)?;
        (at >= self.floor && self.ui.nodes()[at].role == Role::Slider).then_some(under)
    }

    /// The library's scrollbar on `view`, for a list that keeps its own offset.
    /// Returns where the offset is now.
    pub(super) fn bar(&mut self, canvas: &mut Canvas<'_>, key: &str, view: Rect, length: f32, offset: f32) -> f32 {
        scroll_bar(canvas, &mut self.ui, id(key), view, length, offset, false)
    }

    /// The same for a list scrolled by whole rows: `top` of at most `most`.
    pub(super) fn row_bar(&mut self, canvas: &mut Canvas<'_>, key: &str, view: Rect, top: usize, most: usize) -> usize {
        const STEP: f32 = 24.0;
        if most == 0 {
            return top;
        }
        let offset = top.min(most) as f32 * STEP;
        let next = self.bar(canvas, key, view, view.h + most as f32 * STEP, offset);
        if next == offset {
            top
        } else {
            (next / STEP).round() as usize
        }
    }

    /// The library's divider on an edge the pointer drags: `span` is where it
    /// is taken hold of, `at` the middle of its line, and `vertical` as for
    /// `resizable`, with the two sides one above the other.
    pub(super) fn sash(&mut self, canvas: &mut Canvas<'_>, span: Rect, at: f32, vertical: bool, dragged: bool) {
        let glow = hot(&mut self.ui, place_id(span, 20), "", span).glow;
        split_grip(canvas, &self.ui, span, at, vertical, if dragged { 1.0 } else { glow });
    }

    /// Keeps the pointer off the components drawn so far under `area`, where a
    /// surface of the window's own is put over them.
    pub(super) fn block(&mut self, area: Rect) {
        let mut node = Node::new(place_id(area, 31), Role::Group, "", area, Behaviour::Block);
        node.disabled = true;
        self.ui.add(node);
    }

    /// Whether the pointer is on a scrollbar.
    pub(super) fn on_bar(&self) -> bool {
        self.bar.is_some()
    }

    /// Remembers the list the select named `id` opens.
    pub(super) fn list_of(&mut self, id: u64) {
        self.lists.insert(part(id, 100));
    }

    /// Gives an event to an open list of the library, which has the pointer and
    /// the keys until it closes. False when none is open.
    pub(super) fn listing(&mut self, event: Event) -> bool {
        let open = self.lists.iter().any(|list| self.ui.is_open(*list));
        if open {
            self.ui.event(event);
        }
        open
    }

    /// Takes an event of the pointer. Says what was clicked, if anything, or
    /// nothing at all when the pointer is not the components' to handle.
    pub(super) fn pointer(&mut self, event: Event) -> Option<Option<Hit>> {
        // A look that was pressed comes up again; the click is the window's.
        if self.felt && matches!(event, Event::PointerUp { button: Button::Primary, .. }) {
            self.felt = false;
            self.ui.event(event);
            return None;
        }
        // Held, whoever takes the drag: nothing else lights up on the way.
        match event {
            Event::PointerDown { x, y, button: Button::Primary, .. } => self.ui.hold((x, y)),
            Event::PointerUp { button: Button::Primary, .. } if self.ui.pressed().is_none() => self.ui.let_go(),
            _ => {}
        }
        let taken = match event {
            // Rows that only light up leave their clicks to the window.
            Event::PointerDown { x, y, button: Button::Primary, .. } => {
                self.bar_at(x, y).is_some()
                    || self.ui.under(x, y).is_some_and(|at| self.shown.iter().any(|(name, _)| *name == at))
            }
            Event::PointerUp { button: Button::Primary, .. } => self.ui.pressed().is_some(),
            // Hovering is shown by both.
            Event::PointerMove { .. } | Event::PointerLeave => {
                let from = self.ui.pointer();
                let lit = self.ui.event(event);
                let crossed = self.ui.crossed_view(from, self.ui.pointer());
                let over = match event {
                    Event::PointerMove { x, y, .. } => self.bar_at(x, y),
                    _ => None,
                };
                self.stirred = std::mem::replace(&mut self.bar, over) != over || crossed || lit;
                // A thumb that is held is the components' alone.
                let pressed = self.ui.pressed();
                let held = self.ui.nodes().iter().any(|n| Some(n.id) == pressed && n.role == Role::Slider);
                if held {
                    return Some(None);
                }
                false
            }
            _ => false,
        };
        if !taken {
            // Shown pressed, though the window is the one that clicks.
            if let Event::PointerDown { x, y, button: Button::Primary, .. } = event {
                let button = |at| self.ui.nodes().iter().any(|n| n.id == at && n.role == Role::Button);
                if self.ui.under(x, y).is_some_and(button) {
                    self.felt = true;
                    self.ui.event(event);
                }
            }
            return None;
        }
        // Only what this event activated: more than one may come between frames.
        let before = self.ui.activations().len();
        self.ui.event(event);
        let new = &self.ui.activations()[before..];
        let fired = self.shown.iter().find(|(name, _)| new.contains(name));
        Some(fired.map(|(_, hit)| *hit))
    }
}

impl Shell {
    /// A button that does what clicking `hit` does.
    pub(super) fn control(
        &mut self,
        canvas: &mut Canvas<'_>,
        r: Rect,
        label: &str,
        variant: Variant,
        hit: Hit,
    ) {
        let name = self.controls.name(hit);
        let node = Node::new(name, Role::Button, label, r, Behaviour::Press);
        let look = self.controls.ui.add(node);
        let style = ButtonStyle { variant, ..Default::default() };
        face(canvas, &mut self.controls.ui, r, label, style, look);
        self.hits.push(r, hit);
    }

    /// [`Self::control`] in a style of the caller's.
    pub(super) fn styled_control(
        &mut self,
        canvas: &mut Canvas<'_>,
        r: Rect,
        label: &str,
        style: ButtonStyle,
        hit: Hit,
    ) {
        let name = self.controls.name(hit);
        let node = Node::new(name, Role::Button, label, r, Behaviour::Press);
        let look = self.controls.ui.add(node);
        face(canvas, &mut self.controls.ui, r, label, style, look);
        self.hits.push(r, hit);
    }
}

// The components' looks, for places that take their own clicks: lists that
// scroll and are cut off, and switches whose value is the application's.

pub(super) fn button_face(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    r: Rect,
    label: &str,
    variant: Variant,
) {
    let look = hot(ui, place_id(r, 9), label, r);
    face(canvas, ui, r, label, ButtonStyle { variant, ..Default::default() }, look);
}

/// The library's button in a style of the caller's, for one that takes its own
/// clicks. Returns how it stands, for what is drawn on it.
pub(super) fn styled_face(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    r: Rect,
    label: &str,
    style: ButtonStyle,
) -> Look {
    let look = hot(ui, place_id(r, 9), label, r);
    face(canvas, ui, r, label, style, look);
    look
}

/// [`styled_face`] with a mark of the caller's own beside the words.
pub(super) fn marked_face(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    r: Rect,
    label: &str,
    style: ButtonStyle,
    mark: loog_ui::forms::Drawn<'_>,
) {
    let look = hot(ui, place_id(r, 9), label, r);
    loog_ui::forms::face_with(canvas, ui, r, label, style, look, Some(mark));
}

/// A quiet button without words, for content of the caller's own.
pub(super) fn plate(canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect) -> Look {
    styled_face(canvas, ui, r, "", quiet())
}

pub(super) fn quiet() -> ButtonStyle {
    ButtonStyle { variant: Variant::Ghost, ..Default::default() }
}

/// Words alone that act as a button, in the colour that says so.
pub(super) fn link() -> ButtonStyle {
    ButtonStyle { size: Size::Xs, ink: Some(c().accent), ..quiet() }
}

pub(super) fn tick_face(canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect, label: &str, on: bool) {
    checkbox_face(canvas, ui, place_id(r, 11), r, label, on, Tick::default(), Look::default());
}

pub(super) fn pressed_face(
    canvas: &mut Canvas<'_>,
    ui: &mut Ui,
    r: Rect,
    label: &str,
    on: bool,
) {
    let look = hot(ui, place_id(r, 12), label, r);
    toggle_face(canvas, ui, place_id(r, 13), r, label, on, ToggleStyle::default(), look);
}

pub(super) fn mark_row(canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect, mark: Option<Mark>) {
    let look = hot(ui, place_id(r, 14), "", r);
    row_fill(canvas, ui, r, ui.theme.radius, look, mark);
}

/// The hover of a bar that runs from edge to edge, so with square corners.
pub(super) fn mark_band(canvas: &mut Canvas<'_>, ui: &mut Ui, r: Rect) {
    let look = hot(ui, place_id(r, 14), "", r);
    row_fill(canvas, ui, r, 0.0, look, None);
}

/// The colours of words that stand out more or less than the rest.
pub(super) fn inks() -> Inks {
    let p = c();
    Inks { strong: p.text_bright, soft: p.text_soft, dim: p.text_dim, faint: p.text_faint }
}
