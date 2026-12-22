//! The small things that show something and take no input: tooltips, chips, key
//! caps, avatars and the line that says a list is empty.

use lgui::core::{SemanticRole, Semantics, TextStyle};
use lgui::prelude::{Color, Element, TextAlign, UiRect, VisualStyle, panel, text};

use crate::ui::theme;

const RADIUS: f32 = 4.0;

fn centered(mut style: TextStyle) -> TextStyle {
    style.align = TextAlign::Center;
    style
}

/// The card under a hint that follows the pointer.
pub(crate) fn tooltip(rect: UiRect) -> Element {
    theme::bordered(rect, theme::c().surface, theme::c().border, RADIUS, 1.0)
}

/// A short label on a filled tag.
pub(crate) fn chip(rect: UiRect, label: impl Into<String>, ink: Color, fill: Color) -> Element {
    let label = label.into();
    panel(rect, VisualStyle::filled(fill).radius(3.0))
        .semantics(Semantics::new(SemanticRole::Text).name(label.clone()))
        .child(text(rect, label, centered(theme::mono(ink, theme::SMALL))))
}

/// One key of a shortcut.
pub(crate) fn key_cap(rect: UiRect, label: impl Into<String>) -> Element {
    theme::bordered(rect, theme::c().surface, theme::c().border, RADIUS, 1.0).child(text(
        rect,
        label.into(),
        centered(theme::sans(theme::c().text_muted, theme::SMALL)),
    ))
}

/// The square with an initial that stands for a project or a kind of thing.
pub(crate) fn avatar(rect: UiRect, initial: impl Into<String>, ink: Color, fill: Color) -> Element {
    let mut style = theme::mono_bold(ink, theme::SMALL);
    style.align = TextAlign::Center;
    panel(rect, VisualStyle::filled(fill).radius(RADIUS)).child(text(rect, initial.into(), style))
}

/// The line that stands where a list would be when it has nothing to show.
pub(crate) fn empty(rect: UiRect, message: impl Into<String>) -> Element {
    text(
        rect,
        message.into(),
        theme::mono(theme::c().text_dim, theme::SMALL + 1.0),
    )
    .into()
}

/// A bar showing how much is done, from 0 to 1.
pub(crate) fn progress(rect: UiRect, done: f32, name: impl Into<String>) -> Element {
    let done = done.clamp(0.0, 1.0);
    let radius = rect.height() / 2.0;
    let mut semantics = Semantics::new(SemanticRole::ProgressIndicator).name(name.into());
    semantics.numeric_value = Some(f64::from(done));
    semantics.numeric_min = Some(0.0);
    semantics.numeric_max = Some(1.0);
    let filled = UiRect::new(
        rect.left,
        rect.top,
        rect.left + rect.width() * done,
        rect.bottom,
    );
    panel(
        rect,
        VisualStyle::filled(theme::c().active_line).radius(radius),
    )
    .semantics(semantics)
    .child(panel(
        filled,
        VisualStyle::filled(theme::c().accent).radius(radius),
    ))
}
