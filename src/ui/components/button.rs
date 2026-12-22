//! How a Loog button looks. Behaviour (clicks, disabled state, semantics, hover) is
//! `lgui::widgets::Button`; this module only chooses colours, type and shape, so
//! every surface that asks for a kind of button gets the same one.
//!
//! Four shapes: [`text`] is a labelled button, [`icon`] is a square icon button,
//! [`face`] is a button whose content the caller draws and [`fading`] is one whose
//! whole surface the caller draws from the progress of its hover and press fades.

use std::borrow::Cow;

use lgui::core::{
    AnimProperty, AnimationBinding, Color, CursorIcon, EventPolicy, IconStyle, SemanticRole,
    Semantics, UiElement, UiEventContext, UiId, UiScale,
};
use lgui::prelude::{Element, TextAlign, TextStyle, UiRect, VisualStyle};
use lgui::widgets::{Button, ButtonStyle};

use crate::ui::theme;

const RADIUS: f32 = 4.0;
const ICON_RADIUS: f32 = 3.0;
/// The opacity of a filled action that cannot be used now.
const DISABLED_ALPHA: u8 = 0x55;
const GLYPH: f32 = 14.0;
/// The width an icon and the space after it take before a label.
const GLYPH_SPACE: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The action the surface exists for.
    Primary,
    /// A primary action that destroys something.
    Destructive,
    /// Outlined: cancel and the other ways out.
    Secondary,
    /// Outlined in the error colour: destroys something, but is not the default.
    SecondaryDestructive,
    /// Small and filled: an action on a section header or a row.
    Compact,
    /// Unfilled until hovered or active: a toolbar's text switches.
    Quiet,
}

fn pointer(element: Element, enabled: bool) -> Element {
    element
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(if enabled {
            CursorIcon::Pointer
        } else {
            CursorIcon::NotAllowed
        })
}

/// A labelled button.
pub(crate) struct TextButton {
    rect: UiRect,
    label: Cow<'static, str>,
    name: Option<String>,
    description: Option<String>,
    kind: Kind,
    key: Option<String>,
    size: f32,
    icon: Option<(&'static str, Option<Color>)>,
    square: bool,
    active: bool,
    mono: bool,
    enabled: bool,
    focused: bool,
}

pub(crate) fn text(rect: UiRect, label: impl Into<Cow<'static, str>>, kind: Kind) -> TextButton {
    TextButton {
        rect,
        label: label.into(),
        name: None,
        description: None,
        kind,
        key: None,
        size: if matches!(kind, Kind::Compact | Kind::Quiet) {
            theme::SMALL
        } else {
            theme::UI_SIZE
        },
        icon: None,
        square: false,
        active: false,
        mono: false,
        enabled: true,
        focused: false,
    }
}

impl TextButton {
    /// Stable identity, for a button that can move or repeat.
    pub(crate) fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// What a screen reader says, when the label alone is not enough.
    pub(crate) fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Why the button is as it is, for example why it cannot be used.
    pub(crate) fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub(crate) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub(crate) fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// An icon before the label, in the label's colour unless `color` is given.
    pub(crate) fn icon(mut self, icon: &'static str, color: Option<Color>) -> Self {
        self.icon = Some((icon, color));
        self
    }

    /// A switch that is on.
    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Set the label in the interface's monospaced face.
    pub(crate) fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// No rounded corners, for a button joined to its neighbour.
    pub(crate) fn square(mut self) -> Self {
        self.square = true;
        self
    }

    /// Ring the button that Enter would choose.
    pub(crate) fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// The element. It takes pointer events at once; a surface with its own policy
    /// overrides it.
    pub(crate) fn on_click(
        self,
        on_click: impl Fn(&mut UiEventContext) + Send + Sync + 'static,
    ) -> Element {
        let c = theme::c();
        let (kind, enabled) = (self.kind, self.enabled);
        let filled = matches!(kind, Kind::Primary | Kind::Destructive);
        let (fill, hover, ink, ring) = match kind {
            Kind::Primary => (Some(c.accent), Some(c.accent_hover), c.on_accent, None),
            Kind::Destructive => (Some(c.error), None, c.on_accent, None),
            Kind::Secondary => (
                Some(c.sidebar),
                Some(c.active_line),
                c.text_soft,
                Some(c.border),
            ),
            Kind::SecondaryDestructive => (
                Some(c.sidebar),
                Some(c.active_line),
                c.error_text,
                Some(c.error),
            ),
            Kind::Compact => (Some(c.active_line), Some(c.surface), c.text_soft, None),
            Kind::Quiet if self.active => (Some(c.active_line), None, c.text, None),
            Kind::Quiet => (None, Some(c.active_line), c.text_dim, None),
        };
        let alpha = if filled && !enabled {
            DISABLED_ALPHA
        } else {
            255
        };
        let ink = match (enabled, filled) {
            (true, _) => ink,
            (false, true) => c.text_soft,
            (false, false) => c.text_ghost,
        };
        let ring = if self.focused {
            Some(if filled { c.text_bright } else { c.accent })
        } else {
            ring
        };
        let mut style: TextStyle = if self.mono {
            theme::mono(ink, self.size)
        } else if filled {
            theme::sans_semibold(ink, self.size)
        } else {
            theme::sans(ink, self.size)
        };
        style.align = TextAlign::Center;
        let width = 1.0;
        let corner = match kind {
            _ if self.square => 0.0,
            Kind::Compact | Kind::Quiet => ICON_RADIUS,
            _ => RADIUS,
        };
        let inner = if ring.is_some() {
            (corner - width).max(0.0)
        } else {
            corner
        };
        let panel = |color: Option<Color>| match color {
            Some(color) => VisualStyle::filled(color).alpha(alpha).radius(inner),
            None => VisualStyle::default().radius(inner),
        };
        let mut button: Button = lgui::widgets::button(
            self.rect,
            // With an icon the label is drawn beside it, below.
            if self.icon.is_some() {
                Cow::Borrowed("")
            } else {
                self.label.clone()
            },
            ButtonStyle {
                panel: panel(fill),
                text: style,
                hover_outset: (0.0, 0.0),
            },
        )
        .enabled(enabled)
        .on_click(on_click);
        if let Some(hover) = hover {
            button = button.hover_panel(panel(Some(hover)));
        }
        if let Some(ring) = ring {
            button = button.border(VisualStyle::filled(ring).radius(corner), width);
        }
        let needs_name = self.icon.is_some();
        if let Some((glyph, color)) = self.icon {
            let rect = self.rect;
            let label_width = crate::ui::tabs::measure_sans(&self.label, self.size, 500);
            let start = rect.left + (rect.width() - label_width - GLYPH_SPACE) / 2.0;
            let top = (rect.top + rect.bottom - GLYPH) / 2.0;
            let glyph_rect = UiRect::new(start, top, start + GLYPH, top + GLYPH);
            let label_rect = UiRect::new(start + GLYPH_SPACE, rect.top, rect.right, rect.bottom);
            let mut left = style;
            left.align = TextAlign::Left;
            button = button
                .child(Element::new(move |cx| {
                    UiElement::icon(cx.id, theme::icon_rect(glyph_rect), glyph)
                        .icon_style(IconStyle::new(color.unwrap_or(ink)))
                }))
                .child(lgui::prelude::text(label_rect, self.label.clone(), left));
        }
        let mut element = Element::from(button);
        if let Some(key) = self.key {
            element = element.key(key);
        }
        if needs_name || self.active || self.name.is_some() || self.description.is_some() {
            let mut semantics = Semantics::new(SemanticRole::Button)
                .name(self.name.unwrap_or_else(|| self.label.into_owned()));
            if let Some(description) = self.description {
                semantics = semantics.description(description);
            }
            semantics.state.disabled = !enabled;
            semantics.state.selected = self.active;
            element = element.semantics(semantics);
        }
        pointer(element, enabled)
    }
}

/// A square button that shows an icon. Transparent until hovered or pressed,
/// filled while active.
pub(crate) struct IconButton {
    id: String,
    rect: UiRect,
    slot: UiRect,
    icon: &'static str,
    name: String,
    color: Color,
    hover_color: Option<Color>,
    fill: (Color, u8),
    active: bool,
    enabled: bool,
    flat: bool,
    hovered: Option<bool>,
}

/// `id` is the node's identity: unique among the buttons on screen.
pub(crate) fn icon(
    id: impl Into<String>,
    rect: UiRect,
    icon: &'static str,
    name: impl Into<String>,
) -> IconButton {
    let c = theme::c();
    IconButton {
        id: id.into(),
        rect,
        slot: rect,
        icon,
        name: name.into(),
        color: c.text_muted,
        hover_color: None,
        fill: (c.surface, 255),
        active: false,
        enabled: true,
        flat: false,
        hovered: None,
    }
}

impl IconButton {
    /// Centre the icon in `slot` instead of in the button's own box.
    pub(crate) fn slot(mut self, slot: UiRect) -> Self {
        self.slot = slot;
        self
    }

    pub(crate) fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Brighten the icon instead of filling the box while hovered.
    pub(crate) fn brighten(mut self, color: Color) -> Self {
        self.hover_color = Some(color);
        self
    }

    /// The fill while hovered or active, for a button on a tinted row.
    pub(crate) fn fill(mut self, color: Color, alpha: u8) -> Self {
        self.fill = (color, alpha);
        self
    }

    /// A toggle that is on: filled, with the icon in the accent colour.
    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub(crate) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Paint nothing on hover: only the active state fills the box.
    pub(crate) fn flat(mut self) -> Self {
        self.flat = true;
        self
    }

    /// For a surface that tracks hover itself.
    pub(crate) fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = Some(hovered);
        self
    }

    pub(crate) fn on_click(
        self,
        on_click: impl Fn(&mut UiEventContext) + Send + Sync + 'static,
    ) -> Element {
        let c = theme::c();
        let node = UiId::owned(self.id.clone());
        let filled = VisualStyle::filled(self.fill.0)
            .alpha(self.fill.1)
            .radius(ICON_RADIUS);
        let fills = !self.flat && self.hover_color.is_none();
        let resting = if self.active || (fills && self.enabled && self.hovered == Some(true)) {
            filled
        } else {
            VisualStyle::default().radius(ICON_RADIUS)
        };
        let color = match (self.enabled, self.active) {
            (false, _) => c.text_ghost,
            (true, true) => c.accent,
            (true, false) => self.color,
        };
        let (glyph, watched) = (self.icon, node.clone());
        let slot = theme::icon_rect(self.slot);
        let hover_color = self.hover_color.filter(|_| self.enabled && !self.active);
        let icon_id = UiId::owned(format!("{}.icon", self.id));
        let mut button = lgui::widgets::button(
            self.rect,
            "",
            ButtonStyle {
                panel: resting,
                text: theme::sans(color, theme::SMALL),
                hover_outset: (0.0, 0.0),
            },
        )
        .id(node)
        .enabled(self.enabled)
        .child(Element::new(move |cx| {
            let color = match hover_color {
                Some(hover) if cx.context.interaction_flags(&watched).hovered => hover,
                _ => color,
            };
            UiElement::icon(icon_id.clone(), slot, glyph).icon_style(IconStyle::new(color))
        }))
        .on_click(on_click);
        if fills && self.hovered.is_none() {
            button = button.hover_panel(filled);
        }
        let mut semantics = Semantics::new(SemanticRole::Button).name(self.name);
        semantics.state.selected = self.active;
        semantics.state.disabled = !self.enabled;
        pointer(
            Element::from(button).key(self.id).semantics(semantics),
            self.enabled,
        )
    }
}

/// A button the caller draws: `resting` and `hovered` are its whole surface, and
/// the content goes in as children. Give it a `key` if it can move or repeat.
#[track_caller]
pub(crate) fn face(
    rect: UiRect,
    name: impl Into<String>,
    resting: VisualStyle,
    hovered: VisualStyle,
    content: impl IntoIterator<Item = Element>,
    on_click: impl Fn(&mut UiEventContext) + Send + Sync + 'static,
) -> Element {
    let mut button = lgui::widgets::button(
        rect,
        "",
        ButtonStyle {
            panel: resting,
            text: theme::sans(theme::c().text, theme::UI_SIZE),
            hover_outset: (0.0, 0.0),
        },
    )
    .hover_panel(hovered)
    .on_click(on_click);
    for child in content {
        button = button.child(child);
    }
    let semantics = Semantics::new(SemanticRole::Button).name(name.into());
    pointer(Element::from(button).semantics(semantics), true)
}

/// What one frame of a [`fading`] button is drawn from.
#[derive(Clone, Copy)]
pub(crate) struct Motion {
    /// How far the hover fade has run, from 0 to 1.
    pub(crate) hover: f32,
    /// How far the press fade has run, from 0 to 1.
    pub(crate) pressed: f32,
    /// For art that has to land on whole pixels.
    pub(crate) scale: UiScale,
}

/// A button that fades between its states. `draw` returns its whole surface,
/// with the node id it is given, for the `Motion` of each frame; a disabled one
/// stays at rest. The caller says what a press or click does.
pub(crate) fn fading(
    key: impl Into<String>,
    name: impl Into<String>,
    enabled: bool,
    draw: impl Fn(UiId, Motion) -> UiElement + Send + Sync + 'static,
) -> Element {
    let mut semantics = Semantics::new(SemanticRole::Button).name(name.into());
    semantics.state.disabled = !enabled;
    let element = Element::new(move |cx| {
        let progress = |property| {
            if enabled {
                cx.animation_value(property).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let motion = Motion {
            hover: progress(AnimProperty::Hover),
            pressed: progress(AnimProperty::Pressed),
            scale: cx.context.scale(),
        };
        draw(cx.id.clone(), motion)
    })
    .key(key.into())
    .animation(AnimationBinding::new(AnimProperty::Hover, 0.0, 1.0))
    .animation(AnimationBinding::new(AnimProperty::Pressed, 0.0, 1.0))
    .semantics(semantics);
    let element = pointer(element, enabled);
    if enabled {
        element
    } else {
        element.event_policy(EventPolicy::NONE)
    }
}

#[cfg(test)]
#[path = "button_tests.rs"]
mod tests;
