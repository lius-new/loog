//! What opens over the window: dialogs, sheets and cards. The caller holds
//! whether each is open and hears `close`.

use lgui::core::{EventPolicy, KeyState, LogicalKey, NamedKey, SemanticRole, Semantics, UiId};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};

use super::button::{self, Kind};
use super::keys::{self, Axis};
use super::kit::*;
use super::{dialog, display, menu};
use crate::ui::theme;

/// A question that must be answered: Escape cancels, nothing else does.
pub(crate) fn alert_dialog(
    viewport: UiRect,
    id: UiId,
    title: &str,
    message: &str,
    action: &'static str,
    destructive: bool,
    answer: On<bool>,
) -> Element {
    let card = dialog::card_rect(viewport, 360.0, 130.0);
    let escape = answer.clone();
    let cancel = answer.clone();
    let bottom = card.bottom - 16.0;
    let kind = if destructive {
        Kind::Destructive
    } else {
        Kind::Primary
    };
    dialog::frame_handling(viewport, id, title, card, move |_, event| {
        if event.state == KeyState::Down && event.key == LogicalKey::Named(NamedKey::Escape) {
            escape(false);
        }
    })
    .child(dialog::title(card, title))
    .child(muted_text(dialog::line(card, 52.0, 72.0), message))
    .child(
        button::text(
            UiRect::new(
                card.right - 196.0,
                bottom - 28.0,
                card.right - 116.0,
                bottom,
            ),
            "Cancel",
            Kind::Secondary,
        )
        .on_click(move |_| cancel(false)),
    )
    .child(
        button::text(
            UiRect::new(card.right - 108.0, bottom - 28.0, card.right - 22.0, bottom),
            action,
            kind,
        )
        .on_click(move |_| answer(true)),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Left,
    Right,
    Bottom,
}

/// Where a panel of `size` on `edge` of `viewport` lies.
pub(crate) fn edge_rect(viewport: UiRect, edge: Edge, size: f32) -> UiRect {
    let UiRect {
        left,
        top,
        right,
        bottom,
    } = viewport;
    let across = size.min(viewport.width());
    match edge {
        Edge::Left => UiRect::new(left, top, left + across, bottom),
        Edge::Right => UiRect::new(right - across, top, right, bottom),
        Edge::Bottom => UiRect::new(left, bottom - size.min(viewport.height()), right, bottom),
    }
}

fn edge_panel(
    viewport: UiRect,
    edge: Edge,
    size: f32,
    name: &str,
    close: On<()>,
    content: impl FnOnce(UiRect) -> Element,
) -> Element {
    let c = theme::c();
    let card = edge_rect(viewport, edge, size);
    let (escape, outside) = (close.clone(), close);
    panel(viewport, VisualStyle::filled(c.bg).alpha(180))
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics(Semantics::new(SemanticRole::Dialog).name(name.to_owned()))
        .focus_scope()
        .on_pointer_down(move |cx, pointer| {
            if !card.contains(pointer.point) {
                outside(());
            }
            cx.stop_propagation();
        })
        .on_key_down(move |cx, event| {
            if event.key == LogicalKey::Named(NamedKey::Escape) {
                escape(());
            }
            cx.stop_propagation();
        })
        .child(theme::bordered(card, c.sidebar, c.border, 0.0, 1.0))
        .child(dialog::title(card, name))
        .child(content(UiRect::new(
            card.left + dialog::INSET,
            card.top + 50.0,
            card.right - dialog::INSET,
            card.bottom - 12.0,
        )))
}

/// A panel that comes in from a side of the window.
pub(crate) fn sheet(
    viewport: UiRect,
    edge: Edge,
    width: f32,
    name: &str,
    close: On<()>,
    content: impl FnOnce(UiRect) -> Element,
) -> Element {
    edge_panel(viewport, edge, width, name, close, content)
}

/// A panel that comes up from the bottom, with a grip.
pub(crate) fn drawer(
    viewport: UiRect,
    height: f32,
    name: &str,
    close: On<()>,
    content: impl FnOnce(UiRect) -> Element,
) -> Element {
    let card = edge_rect(viewport, Edge::Bottom, height);
    let middle = (card.left + card.right) / 2.0;
    edge_panel(viewport, Edge::Bottom, height, name, close, content).child(panel(
        UiRect::new(
            middle - 20.0,
            card.top + 6.0,
            middle + 20.0,
            card.top + 10.0,
        ),
        VisualStyle::filled(theme::c().text_ghost).radius(2.0),
    ))
}

pub(crate) struct Command {
    pub group: &'static str,
    pub label: &'static str,
    pub shortcut: &'static str,
}

/// A filtered list of actions under a field, in named groups. `field` is the
/// caller's input and `commands` what its text leaves.
pub(crate) fn command(
    rect: UiRect,
    field: impl FnOnce(UiRect) -> Element,
    commands: &[Command],
    highlighted: usize,
    highlight: On<usize>,
    run: On<usize>,
) -> Element {
    let len = commands.len();
    let (move_to, accept) = (highlight.clone(), run.clone());
    let slot = UiRect::new(
        rect.left + 1.0,
        rect.top + 1.0,
        rect.right - 1.0,
        rect.top + 32.0,
    );
    let mut root = menu::surface(rect)
        .on_key_down(move |cx, event| {
            if let Some(next) = keys::step(&event, Axis::Vertical, highlighted, len) {
                move_to(next);
                cx.prevent_default();
            } else if event.state == KeyState::Down
                && event.key == LogicalKey::Named(NamedKey::Enter)
                && highlighted < len
            {
                accept(highlighted);
                cx.prevent_default();
            }
        })
        .child(field(slot))
        .child(super::divider::bottom(slot));
    let mut top = slot.bottom + 4.0;
    let mut group = "";
    if commands.is_empty() {
        root = root.child(display::empty(
            UiRect::new(rect.left + 10.0, top + 4.0, rect.right, top + 24.0),
            "No commands",
        ));
    }
    for (index, item) in commands.iter().enumerate() {
        if item.group != group {
            group = item.group;
            root = root.child(muted_text(
                UiRect::new(rect.left + 10.0, top + 4.0, rect.right, top + 20.0),
                group,
            ));
            top += 20.0;
        }
        let (over, run) = (highlight.clone(), run.clone());
        root = root.child(
            menu::row(
                UiRect::new(rect.left, top, rect.right, top + ROW),
                item.label,
            )
            .hint(item.shortcut)
            .highlighted(index == highlighted)
            .build()
            .on_pointer_move(move |_, _| over(index))
            .on_click(move || run(index)),
        );
        top += ROW;
    }
    root
}

/// What a hover shows about something: a small card with a title and lines.
pub(crate) fn hover_card(rect: UiRect, title: &str, lines: &[&str]) -> Element {
    let mut card = menu::surface(rect)
        .semantics(Semantics::new(SemanticRole::Group).name(title.to_owned()))
        .child(text(
            UiRect::new(
                rect.left + 12.0,
                rect.top + 10.0,
                rect.right - 12.0,
                rect.top + 28.0,
            ),
            title.to_owned(),
            theme::sans_semibold(theme::c().text_bright, theme::UI_SIZE),
        ));
    for (index, line) in lines.iter().enumerate() {
        let top = rect.top + 32.0 + 18.0 * index as f32;
        card = card.child(muted_text(
            UiRect::new(rect.left + 12.0, top, rect.right - 12.0, top + 18.0),
            *line,
        ));
    }
    card
}
