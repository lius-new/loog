//! Small status menu. Events contain choices only; document ownership stays in app.
use crate::ui::theme;
use lgui::{
    core::{EventPolicy, LogicalKey, NamedKey, SemanticRole, Semantics, UiElement, UiId},
    prelude::{Element, UiRect, VisualStyle, panel, text},
};
use std::sync::Arc;
pub const FOCUS_ID: &str = "editing.status-menu";
#[derive(Clone, Copy)]
pub enum Event {
    Close,
    Select(usize),
    /// The pointer moved over a row: it becomes the row Enter accepts.
    Hover(usize),
    Move(bool),
    Accept,
}
/// How strongly the text color veils the hovered or selected row, as in the other menus.
const VEIL: f32 = 0.09;
pub fn render(
    viewport: UiRect,
    anchor: UiRect,
    anchor_id: &'static str,
    labels: Vec<String>,
    checked: Vec<bool>,
    selected: usize,
    send: Arc<dyn Fn(Event) + Send + Sync>,
) -> Element {
    let width = 240.0f32.min(viewport.width());
    let height = (labels.len() as f32 * 26.0 + 8.0).min(viewport.height());
    let x =
        (anchor.right - width).clamp(viewport.left, (viewport.right - width).max(viewport.left));
    let y = (anchor.top - height - 4.0).max(viewport.top);
    let card = UiRect::new(x, y, x + width, y + height);
    let close = send.clone();
    let outside = send.clone();
    let key = send.clone();
    let overlay = Element::new(move |cx| {
        UiElement::panel(UiId::new(FOCUS_ID), viewport, VisualStyle::default())
            .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .focus_scope()
    .on_close_requested(move |_| close(Event::Close))
    // The overlay covers the window: nothing under it is moved over or scrolled.
    .on_pointer_move(|_, _| {})
    .on_wheel(|cx, _| cx.stop_propagation())
    .on_key_down(move |cx, event| {
        if let LogicalKey::Named(k) = event.key {
            match k {
                NamedKey::ArrowUp => key(Event::Move(false)),
                NamedKey::ArrowDown => key(Event::Move(true)),
                NamedKey::Enter => key(Event::Accept),
                _ => {}
            }
        }
        cx.prevent_default();
        cx.stop_propagation();
    });
    let mut menu = theme::bordered(card, theme::c().surface, theme::c().border, 5.0, 1.0)
        .position(lgui::core::Position::Anchor {
            target: anchor_id.into(),
            side: lgui::core::AnchorSide::Top,
            gap: lgui::core::Dimension::Points(4.0),
            offset: lgui::core::Point::new(anchor.width() - width, 0.0),
            flip: true,
        })
        .on_outside_pointer(move |_, _, _| outside(Event::Close))
        .event_policy(EventPolicy {
            focus: false,
            ..EventPolicy::INTERACTIVE
        });
    for (i, label) in labels.into_iter().enumerate() {
        let r = UiRect::new(
            x + 4.0,
            y + 4.0 + i as f32 * 26.0,
            x + width - 4.0,
            y + 4.0 + (i + 1) as f32 * 26.0,
        );
        let click = send.clone();
        let hover = send.clone();
        let lifted = i == selected;
        let mut row = panel(
            r,
            if lifted {
                VisualStyle {
                    fill: Some(theme::c().text_bright),
                    fill_alpha: (VEIL * 255.0_f32).round() as u8,
                    ..VisualStyle::default()
                }
                .radius(4.0)
            } else {
                VisualStyle::default()
            },
        )
        .event_policy(EventPolicy {
            focus: false,
            ..EventPolicy::INTERACTIVE
        })
        .cursor(lgui::core::CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name(label.clone()))
        .on_pointer_move(move |_, _| hover(Event::Hover(i)))
        .on_click(move || click(Event::Select(i)));
        let color = if lifted {
            theme::c().text_bright
        } else {
            theme::c().text_soft
        };
        if checked.get(i).copied().unwrap_or(false) {
            row = row.child(crate::ui::tabs::icon(
                UiId::owned(format!("{anchor_id}.check.{i}")),
                "check",
                UiRect::new(r.left + 6.0, r.top + 7.0, r.left + 18.0, r.top + 19.0),
                color,
            ));
        }
        menu = menu.child(row.child(text(
            r.translate(24.0, 0.0),
            label,
            theme::mono(color, theme::SMALL),
        )));
    }
    overlay.child(menu)
}
