//! How a Loog checkbox and switch look. The checkbox's behaviour (click,
//! disabled state, semantics) is `lgui::widgets::Checkbox`; this module draws it.
//!
//! The switch is only drawn: the settings row that holds it is what gets clicked.

use std::sync::Arc;

use lgui::core::{
    CursorIcon, EventPolicy, IconStyle, PointerButton, SemanticRole, Semantics, UiElement,
    UiEventContext,
};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};
use lgui::widgets::CheckboxChangeHandler;

use crate::ui::theme;

const BOX: f32 = 12.0;
const LABEL_GAP: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Check {
    Off,
    On,
    /// Only part of what the box stands for is chosen.
    Partial,
}

impl From<bool> for Check {
    fn from(checked: bool) -> Self {
        if checked { Self::On } else { Self::Off }
    }
}

pub(crate) struct CheckBox {
    key: String,
    rect: UiRect,
    name: String,
    state: Check,
    size: f32,
    enabled: bool,
    framed: bool,
    label: Option<(&'static str, f32)>,
}

/// A checkbox that takes pointer events anywhere in `rect`, with its box in
/// the middle. `key` is its identity among the checkboxes on screen.
pub(crate) fn checkbox(
    key: impl Into<String>,
    rect: UiRect,
    name: impl Into<String>,
    state: impl Into<Check>,
) -> CheckBox {
    CheckBox {
        key: key.into(),
        rect,
        name: name.into(),
        state: state.into(),
        size: BOX,
        enabled: true,
        framed: false,
        label: None,
    }
}

impl CheckBox {
    /// The side of the box, for a row of controls of one size.
    pub(crate) fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub(crate) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The box is all of `rect`, ringed like the buttons beside it.
    pub(crate) fn framed(mut self) -> Self {
        self.framed = true;
        self
    }

    /// A label beside the box, which moves to the left edge; clicking the
    /// label toggles too.
    pub(crate) fn label(mut self, label: &'static str, size: f32) -> Self {
        self.label = Some((label, size));
        self
    }

    pub(crate) fn on_toggle(
        self,
        toggle: impl Fn(&mut UiEventContext) + Send + Sync + 'static,
    ) -> Element {
        let c = theme::c();
        let rect = self.rect;
        let square = if self.framed {
            rect
        } else {
            let size = self
                .size
                .min(rect.height().max(0.0))
                .min(rect.width().max(0.0));
            let left = if self.label.is_some() {
                rect.left
            } else {
                rect.left + (rect.width() - size) / 2.0
            };
            let top = rect.top + (rect.height() - size) / 2.0;
            UiRect::new(left, top, left + size, top + size)
        };
        let marked = self.state != Check::Off;
        let face = if marked { c.accent } else { c.bg };
        let (ring, radius) = if self.framed {
            (c.border, 3.0)
        } else if marked {
            (c.accent, 2.0)
        } else {
            (c.text_ghost, 2.0)
        };
        let handler: CheckboxChangeHandler = Arc::new(move |cx: &mut UiEventContext, _| {
            toggle(cx);
            cx.stop_propagation();
        });
        let mut control = lgui::widgets::checkbox(rect, self.state == Check::On, handler)
            .enabled(self.enabled)
            .child(theme::bordered(square, face, ring, radius, 1.0));
        if marked {
            let glyph = match self.state {
                Check::Partial => "minus",
                _ => "check",
            };
            let inset = if self.framed { 3.0 } else { 0.0 };
            let slot = UiRect::new(
                square.left + inset,
                square.top + inset,
                square.right - inset,
                square.bottom - inset,
            );
            let ink = c.on_accent;
            control = control.child(Element::new(move |cx| {
                UiElement::icon(cx.id, slot, glyph).icon_style(IconStyle::new(ink))
            }));
        }
        if let Some((label, size)) = self.label {
            control = control.child(text(
                UiRect::new(square.right + LABEL_GAP, rect.top, rect.right, rect.bottom),
                label,
                theme::sans(c.text_soft, size),
            ));
        }
        let mut semantics = Semantics::new(SemanticRole::CheckBox).name(self.name);
        semantics.state.checked = Some(self.state == Check::On);
        semantics.state.disabled = !self.enabled;
        let element = Element::from(control)
            .key(self.key)
            .semantics(semantics)
            .event_policy(EventPolicy::INTERACTIVE)
            .cursor(if self.enabled {
                CursorIcon::Pointer
            } else {
                CursorIcon::NotAllowed
            })
            // The press must not reach the row the box sits in.
            .on_pointer_down_with_button(|cx, _, button| {
                if button == PointerButton::Left {
                    cx.stop_propagation();
                }
            });
        if self.enabled {
            element
        } else {
            // Nor must a click on a box that cannot be used.
            element.on_click(|cx: &mut UiEventContext| cx.stop_propagation())
        }
    }
}

/// An on/off track with its knob, filling `rect`.
pub(crate) fn switch(rect: UiRect, on: bool, name: impl Into<String>) -> Element {
    let c = theme::c();
    let (track, knob) = if on {
        (c.accent, c.on_accent)
    } else {
        (c.text_ghost, c.text_muted)
    };
    let inset = 2.0;
    let side = rect.height() - inset * 2.0;
    let left = if on {
        rect.right - inset - side
    } else {
        rect.left + inset
    };
    let mut semantics = Semantics::new(SemanticRole::Switch).name(name.into());
    semantics.state.checked = Some(on);
    panel(rect, VisualStyle::filled(track).radius(rect.height() / 2.0))
        .semantics(semantics)
        .child(panel(
            UiRect::new(left, rect.top + inset, left + side, rect.top + inset + side),
            VisualStyle::filled(knob).radius(side / 2.0),
        ))
}

/// One choice of a set, filling `rect`: a ring with a dot when chosen. The
/// caller adds the click.
pub(crate) fn radio(rect: UiRect, on: bool, name: impl Into<String>) -> Element {
    let c = theme::c();
    let side = BOX.min(rect.width()).min(rect.height());
    let left = rect.left + (rect.width() - side) / 2.0;
    let top = rect.top + (rect.height() - side) / 2.0;
    let ring = UiRect::new(left, top, left + side, top + side);
    let edge = if on { c.accent } else { c.text_ghost };
    let mut semantics = Semantics::new(SemanticRole::RadioButton).name(name.into());
    semantics.state.checked = Some(on);
    let mut element = panel(rect, VisualStyle::default())
        .semantics(semantics)
        .child(theme::bordered(ring, c.bg, edge, side / 2.0, 1.0));
    if on {
        let dot = UiRect::new(left + 3.0, top + 3.0, left + side - 3.0, top + side - 3.0);
        element = element.child(panel(
            dot,
            VisualStyle::filled(c.accent).radius(dot.width() / 2.0),
        ));
    }
    element
}

#[cfg(test)]
#[path = "toggle_tests.rs"]
mod tests;
