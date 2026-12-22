//! The surface a menu is drawn on and the rows in it.
//!
//! A row says what it shows; the menu decides which one is highlighted and what
//! a click or a pointer move does, by adding its handlers to the element.
//! Rules between groups are [`crate::ui::components::divider`].

use lgui::core::{CursorIcon, EventPolicy, IconStyle, SemanticRole, Semantics, UiElement, UiId};
use lgui::prelude::{Element, UiRect, VisualStyle, text};

use crate::ui::theme;

/// The space between a row's highlight and the card's edge on each side.
const INSET: f32 = 4.0;
const RADIUS: f32 = 4.0;
/// Where a label starts, from the row's left edge.
pub(crate) const LABEL_X: f32 = 10.0;
/// Where it starts in a menu that keeps room for checks.
pub(crate) const CHECKED_LABEL_X: f32 = 28.0;

/// The card under a menu's rows.
pub(crate) fn surface(rect: UiRect) -> Element {
    theme::bordered(
        rect,
        theme::c().surface,
        theme::c().border,
        theme::MENU_RADIUS,
        1.0,
    )
    .shadow(theme::compact_menu_shadow())
    .semantics(Semantics::new(SemanticRole::Menu))
}

/// One row. `rect` spans the card; the highlight stops short of its sides while
/// the whole row takes the pointer.
pub(crate) struct Row {
    rect: UiRect,
    label: String,
    key: Option<String>,
    hint: Option<String>,
    enabled: bool,
    highlighted: bool,
    current: bool,
    checked: Option<bool>,
}

pub(crate) fn row(rect: UiRect, label: impl Into<String>) -> Row {
    Row {
        rect,
        label: label.into(),
        key: None,
        hint: None,
        enabled: true,
        highlighted: false,
        current: false,
        checked: None,
    }
}

impl Row {
    /// Names the row's node, so that it keeps its identity between frames.
    pub(crate) fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Quiet text at the right: a shortcut.
    pub(crate) fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub(crate) fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Under the pointer or the arrow keys. A disabled row never shows it.
    pub(crate) fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }

    /// The choice in force, filled quietly while it is not highlighted.
    pub(crate) fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    /// A row of a group of choices: a check when chosen, and the room for one
    /// otherwise.
    pub(crate) fn checked(mut self, checked: Option<bool>) -> Self {
        self.checked = checked;
        self
    }

    pub(crate) fn build(self) -> Element {
        let Self {
            rect,
            label,
            key,
            hint,
            enabled,
            highlighted,
            current,
            checked,
        } = self;
        let highlighted = highlighted && enabled;
        let fill = if highlighted {
            VisualStyle::filled(theme::c().selection).radius(RADIUS)
        } else if current {
            VisualStyle::filled(theme::c().active_line).radius(RADIUS)
        } else {
            VisualStyle::default()
        };
        let color = if !enabled {
            theme::c().text_dim
        } else if highlighted {
            theme::c().text_bright
        } else {
            theme::c().text_soft
        };
        let highlight = UiRect::new(rect.left + INSET, rect.top, rect.right - INSET, rect.bottom);
        let id = key.clone().map(UiId::owned);
        let element = Element::new(move |cx| {
            UiElement::panel(id.clone().unwrap_or(cx.id), highlight, fill)
                .hit_rect(rect)
                .children(cx.children)
        });
        let mut element = match key {
            Some(key) => element.key(key),
            None => element,
        }
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(if enabled {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        })
        .semantics(Semantics::new(SemanticRole::MenuItem).name(label.clone()));

        if checked == Some(true) {
            let middle = (rect.top + rect.bottom) / 2.0;
            let slot = UiRect::new(
                rect.left + LABEL_X,
                middle - 7.0,
                rect.left + LABEL_X + 14.0,
                middle + 7.0,
            );
            element = element.child(Element::new(move |cx| {
                UiElement::icon(cx.id, slot, "check").icon_style(IconStyle::new(color))
            }));
        }
        let left = rect.left
            + if checked.is_some() {
                CHECKED_LABEL_X
            } else {
                LABEL_X
            };
        let hint_width = hint.as_ref().map_or(0.0, |hint| {
            crate::ui::tabs::measure(hint, theme::SMALL, 400) + 8.0
        });
        let right = rect.right - LABEL_X;
        element = element.child(text(
            UiRect::new(left, rect.top, right - hint_width, rect.bottom),
            label,
            theme::mono(color, theme::UI_SIZE),
        ));
        if let Some(hint) = hint {
            let quiet = if enabled {
                theme::c().text_faint
            } else {
                theme::c().text_ghost
            };
            element = element.child(text(
                UiRect::new(right - hint_width, rect.top, right, rect.bottom),
                hint,
                theme::mono_right(quiet, theme::SMALL),
            ));
        }
        element
    }
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;
