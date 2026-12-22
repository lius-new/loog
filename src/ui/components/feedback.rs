//! Components that tell the person how things stand.

use lgui::core::{
    CompositingLayerAnimation, CompositingLayerSpec, SemanticRole, Semantics,
    animated_compositing_layer,
};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};

use super::kit::*;
use crate::ui::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Info,
    Warning,
    Error,
}

/// A notice that stays in the page: an icon, what happened and what it means.
pub(crate) fn alert(rect: UiRect, tone: Tone, title: &str, message: &str) -> Element {
    let c = theme::c();
    let (key, color) = match tone {
        Tone::Info => ("info", c.accent),
        Tone::Warning => ("warning", c.warning),
        Tone::Error => ("error", c.error),
    };
    let key = if key == "error" { "problem-error" } else { key };
    theme::bordered(rect, c.surface, c.border, 6.0, 1.0)
        .semantics(Semantics::new(SemanticRole::Alert).name(format!("{title}. {message}")))
        .child(icon(
            UiRect::new(
                rect.left + 10.0,
                rect.top + 10.0,
                rect.left + 26.0,
                rect.top + 26.0,
            ),
            key,
            color,
        ))
        .child(text(
            UiRect::new(
                rect.left + 34.0,
                rect.top + 10.0,
                rect.right - 10.0,
                rect.top + 28.0,
            ),
            title.to_owned(),
            theme::sans_semibold(c.text, theme::UI_SIZE),
        ))
        .child(muted_text(
            UiRect::new(
                rect.left + 34.0,
                rect.top + 30.0,
                rect.right - 10.0,
                rect.bottom,
            ),
            message,
        ))
}

/// The shape of content still on its way, breathing slowly.
pub(crate) fn skeleton(rect: UiRect, key: impl Into<String>) -> Element {
    let block = panel(
        rect,
        VisualStyle::filled(theme::c().active_line).radius(RADIUS),
    );
    animated_compositing_layer(rect, |_: &mut Breath| {})
        .key(key.into())
        .child(block)
}

#[derive(Clone, Default)]
struct Breath {
    elapsed_ms: f32,
}

impl CompositingLayerAnimation for Breath {
    fn compositing_layer_spec(&self) -> CompositingLayerSpec {
        let turn = self.elapsed_ms / 1600.0 * std::f32::consts::TAU;
        CompositingLayerSpec::new().opacity(0.75 + 0.25 * turn.cos())
    }
    fn wants_frame(&self) -> bool {
        true
    }
    fn frame_interval_ms(&self) -> u64 {
        50
    }
    fn advance(&mut self, elapsed_ms: f32) -> bool {
        self.elapsed_ms = (self.elapsed_ms + elapsed_ms) % 1600.0;
        true
    }
}
