//! Loog's clickable things drawn by the component library, and the clicks on
//! them brought back to the same places the rest of the window reports to.

use super::super::theme::{c, UI_SIZE};
use super::*;
use loog_ui::core::{id, Behaviour, Look, Node, Ui};
use loog_ui::forms::{checkbox_face, face, toggle_face, ButtonStyle, Tick, ToggleStyle, Variant};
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
}

impl Default for Controls {
    fn default() -> Self {
        Controls { ui: Ui::new(theme()), shown: Vec::new() }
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

    /// Takes an event of the pointer. Says what was clicked, if anything, or
    /// nothing at all when the pointer is not the components' to handle.
    pub(super) fn pointer(&mut self, event: Event) -> Option<Option<Hit>> {
        let taken = match event {
            // Rows that only light up leave their clicks to the window.
            Event::PointerDown { x, y, button: Button::Primary, .. } => {
                self.ui.under(x, y).is_some_and(|at| self.shown.iter().any(|(name, _)| *name == at))
            }
            Event::PointerUp { button: Button::Primary, .. } => self.ui.pressed().is_some(),
            // Hovering is shown by both.
            Event::PointerMove { .. } | Event::PointerLeave => {
                self.ui.event(event);
                false
            }
            _ => false,
        };
        if !taken {
            return None;
        }
        self.ui.event(event);
        let fired = self.shown.iter().find(|(name, _)| self.ui.fired(*name));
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
