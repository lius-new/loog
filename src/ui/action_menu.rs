//! A list menu opened from a title bar or status bar control: a project tile or a label per
//! row, an optional hint on the right, and a rule before a row that starts a new group.
//! Events carry choices only; the app decides what each row does.
use std::sync::Arc;

use lgui::core::{
    AnimProperty, AnimationBinding, CursorIcon, EventPolicy, IconStyle, LogicalKey, NamedKey,
    SemanticRole, Semantics, UiElement, UiId, WheelUnit,
};
use lgui::prelude::{Color, Element, ShadowStyle, UiRect, VisualStyle, panel};

use crate::ui::theme;

pub const FOCUS_ID: &str = "chrome.action-menu";

const WIDTH: f32 = 252.0;
const ROW_H: f32 = 26.0;
const RULE_H: f32 = 9.0;
const PAD: f32 = 5.0;
/// The menu card and its rows are rounded; a row sits inside the card's padding.
const CARD_RADIUS: f32 = 8.0;
const ROW_RADIUS: f32 = 5.0;
/// How strongly the text color veils a hovered or selected row.
const VEIL: f32 = 0.09;
const TEXT_X: f32 = 10.0;
const TILE: f32 = 18.0;
/// The room a submenu chevron takes at a row's right edge.
const CHEVRON: f32 = 20.0;

/// Where the menu opens relative to the control that opened it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Below,
    Above,
    /// Above the control with the card's right edge on the control's: for a control at the
    /// right end of the status bar.
    AboveEnd,
}

/// The square with a project's initial.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub initial: char,
    pub color: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    /// An icon key, drawn where a project's tile would be.
    pub icon: Option<&'static str>,
    /// What the icon is tinted with, in place of the row's own muted color.
    pub icon_color: Option<Color>,
    pub tile: Option<Tile>,
    /// Quiet text at the right: a shortcut, or "current".
    pub hint: Option<String>,
    /// The hint asks for attention.
    pub warn: bool,
    pub enabled: bool,
    /// Draw a rule above this row.
    pub rule_before: bool,
    /// A chevron at the right: choosing the row opens another list beside this one.
    pub submenu: bool,
    /// A small button at the right removes the row's entry from the list it comes from.
    pub removable: bool,
    /// A row of a group of choices: `Some(true)` draws a check at the row's start, `Some(false)`
    /// keeps the room for it so that the labels line up.
    pub checked: Option<bool>,
}

impl Item {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            icon_color: None,
            tile: None,
            hint: None,
            warn: false,
            enabled: true,
            rule_before: false,
            submenu: false,
            removable: false,
            checked: None,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Event {
    Close,
    Select(usize),
    /// The pointer moved over a row. The fill follows the pointer by itself; this is for a menu
    /// whose Enter key should accept the row under it.
    Hover(usize),
    Move(bool),
    Accept,
    /// The button of a removable row was pressed.
    Remove(usize),
}

/// The square button that removes a row's entry, at the row's right edge.
const REMOVE: f32 = 18.0;

fn remove_button(
    row: UiRect,
    index: usize,
    label: &str,
    send: Arc<dyn Fn(Event) + Send + Sync>,
) -> Element {
    let middle = (row.top + row.bottom) / 2.0;
    let rect = UiRect::new(
        row.right - REMOVE - 4.0,
        middle - REMOVE / 2.0,
        row.right - 4.0,
        middle + REMOVE / 2.0,
    );
    let key = format!("chrome.action-menu.remove.{index}");
    panel(rect, VisualStyle::default().radius(4.0))
        .key(key.clone())
        .event_policy(EventPolicy {
            focus: false,
            ..EventPolicy::INTERACTIVE
        })
        .cursor(CursorIcon::Pointer)
        .semantics(
            Semantics::new(SemanticRole::Button)
                .name(format!("Remove {label} from the recent list")),
        )
        .on_click(move || send(Event::Remove(index)))
        .child(crate::ui::tabs::icon(
            UiId::owned(format!("{key}.icon")),
            "close",
            theme::icon_rect(rect),
            theme::c().text_muted,
        ))
}

fn height(items: &[Item]) -> f32 {
    PAD * 2.0
        + items.len() as f32 * ROW_H
        + items.iter().filter(|item| item.rule_before).count() as f32 * RULE_H
}

/// The card's rect for a control at `anchor`.
pub fn card_rect(viewport: UiRect, anchor: UiRect, placement: Placement, items: &[Item]) -> UiRect {
    let width = WIDTH.min(viewport.width() - 8.0).max(0.0);
    let height = height(items).min(viewport.height());
    let left = match placement {
        Placement::AboveEnd => anchor.right - width,
        Placement::Below | Placement::Above => anchor.left,
    };
    let x = left.clamp(
        viewport.left + 4.0,
        (viewport.right - 4.0 - width).max(viewport.left + 4.0),
    );
    let y = match placement {
        Placement::Below => anchor.bottom + 4.0,
        Placement::Above | Placement::AboveEnd => (anchor.top - height - 4.0).max(viewport.top),
    };
    UiRect::new(x, y, x + width, y + height)
}

pub fn render(
    viewport: UiRect,
    anchor: UiRect,
    placement: Placement,
    items: Vec<Item>,
    selected: Option<usize>,
    send: Arc<dyn Fn(Event) + Send + Sync>,
) -> Element {
    let card = card_rect(viewport, anchor, placement, &items);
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
        if let LogicalKey::Named(named) = event.key {
            match named {
                NamedKey::ArrowUp => key(Event::Move(false)),
                NamedKey::ArrowDown => key(Event::Move(true)),
                NamedKey::Enter => key(Event::Accept),
                _ => {}
            }
        }
        cx.prevent_default();
        cx.stop_propagation();
    });
    let palette = theme::c();
    let mut menu = theme::bordered(card, palette.surface, palette.border, CARD_RADIUS, 1.0)
        .shadow(
            ShadowStyle::new(Color::BLACK)
                .alpha(palette.shadow_alpha)
                .offset(0.0, 6.0)
                .blur(14.0),
        )
        .on_outside_pointer(move |_, _, _| outside(Event::Close))
        .event_policy(EventPolicy {
            focus: false,
            ..EventPolicy::INTERACTIVE
        });
    let mut y = card.top + PAD;
    for (index, item) in items.into_iter().enumerate() {
        if item.rule_before {
            menu = menu.child(panel(
                UiRect::new(
                    card.left + PAD + 2.0,
                    y + RULE_H / 2.0,
                    card.right - PAD - 2.0,
                    y + RULE_H / 2.0 + 1.0,
                ),
                VisualStyle::filled(palette.border),
            ));
            y += RULE_H;
        }
        let row = UiRect::new(card.left + PAD, y, card.right - PAD, y + ROW_H);
        y += ROW_H;
        let (choose, over) = (send.clone(), send.clone());
        let remove = item.removable.then(|| (item.label.clone(), send.clone()));
        menu = menu.child(row_element(
            row,
            index.to_string(),
            item,
            selected == Some(index),
            Arc::new(move || choose(Event::Select(index))),
            Some(Arc::new(move || over(Event::Hover(index)))),
        ));
        // Drawn after the row, so it takes the presses over its own part of the row.
        if let Some((label, send)) = remove {
            menu = menu.child(remove_button(row, index, &label, send));
        }
    }
    overlay.child(menu)
}

/// One row. `scope` tells it apart from the rows of other lists; `hover` is told when the
/// pointer moves over it.
fn row_element(
    row: UiRect,
    scope: String,
    item: Item,
    selected: bool,
    click: Arc<dyn Fn() + Send + Sync>,
    hover: Option<Arc<dyn Fn() + Send + Sync>>,
) -> Element {
    let name = item.label.clone();
    let enabled = item.enabled;
    let scope_id = scope.clone();
    let element = Element::new(move |cx| {
        let palette = theme::c();
        // The hover fades in with the element's own animation, as the title bar buttons do;
        // a keyboard selection holds the fill.
        let hover = if enabled {
            cx.animation_value(AnimProperty::Hover).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let strength = if selected && enabled { 1.0 } else { hover };
        // A veil of the text color, not a fixed fill: it stands out from the menu's surface in
        // every theme, light or dark. The row's text and icon lift with it.
        let lifted = strength > 0.5;
        let fill = VisualStyle {
            fill: Some(palette.text_bright),
            fill_alpha: (strength * VEIL * 255.0_f32).round() as u8,
            ..VisualStyle::default()
        }
        .radius(ROW_RADIUS);
        let id = |part: &str| UiId::owned(format!("chrome.action-menu.{scope_id}.{part}"));
        let middle = (row.top + row.bottom) / 2.0;
        let mut node = UiElement::panel(cx.id, row, fill);
        let (next, text_left) = row_lead(node, row, middle, &item, lifted, &id);
        node = next;
        let label_color = match (enabled, lifted) {
            (false, _) => palette.text_ghost,
            (true, true) => palette.text_bright,
            (true, false) => palette.text_soft,
        };
        node = row_trail(
            node,
            RowLook {
                row,
                middle,
                text_left,
                label_color,
                lifted,
            },
            &item,
            &id,
        );
        node
    })
    .key(format!("chrome.action-menu.row.{scope}"))
    .animation(AnimationBinding::new(AnimProperty::Hover, 0.0, 1.0))
    .semantics(Semantics::new(SemanticRole::Button).name(name));
    if !enabled {
        return element;
    }
    let element = element
        .event_policy(EventPolicy {
            focus: false,
            ..EventPolicy::INTERACTIVE
        })
        .cursor(CursorIcon::Pointer)
        .on_click(move || click());
    match hover {
        Some(hover) => element.on_pointer_move(move |_, _| hover()),
        None => element,
    }
}

/// The tile or the icon at the row's start; the label begins after it.
fn row_lead(
    mut node: UiElement,
    row: UiRect,
    middle: f32,
    item: &Item,
    lifted: bool,
    id: &dyn Fn(&str) -> UiId,
) -> (UiElement, f32) {
    let palette = theme::c();
    let enabled = item.enabled;
    let mut text_left = row.left + TEXT_X;
    if let Some(tile) = item.tile {
        let rect = UiRect::new(
            row.left + 6.0,
            middle - TILE / 2.0,
            row.left + 6.0 + TILE,
            middle + TILE / 2.0,
        );
        node = node.child(
            UiElement::panel(
                id("tile"),
                rect,
                VisualStyle::filled(tile.color).radius(4.0),
            )
            .child(UiElement::text(
                id("initial"),
                rect,
                tile.initial.to_string(),
                crate::ui::highlight_menu::centered(palette.sidebar, 10.0, 700),
            )),
        );
        text_left = rect.right + 8.0;
    } else if let Some(checked) = item.checked {
        let slot = UiRect::new(
            row.left + 6.0,
            middle - TILE / 2.0,
            row.left + 6.0 + TILE,
            middle + TILE / 2.0,
        );
        if checked {
            let color = if lifted {
                palette.text_bright
            } else {
                palette.text_soft
            };
            node = node.child(
                UiElement::icon(id("check"), theme::icon_rect(slot), "check")
                    .icon_style(IconStyle::new(color)),
            );
        }
        text_left = slot.right + 8.0;
    } else if let Some(key) = item.icon {
        // The same slot as a tile, so labels line up in a menu with both.
        let slot = UiRect::new(
            row.left + 6.0,
            middle - TILE / 2.0,
            row.left + 6.0 + TILE,
            middle + TILE / 2.0,
        );
        let color = match (enabled, lifted) {
            (false, _) => palette.text_ghost,
            _ if item.icon_color.is_some() => item.icon_color.unwrap_or(palette.text_muted),
            (true, true) => palette.text_soft,
            (true, false) => palette.text_muted,
        };
        node = node.child(
            UiElement::icon(id("icon"), theme::icon_rect(slot), key)
                .icon_style(IconStyle::new(color)),
        );
        text_left = slot.right + 8.0;
    }
    (node, text_left)
}

/// The label, the hint left of the chevron and the chevron of a submenu.
/// Where and how a row's trailing content is drawn.
struct RowLook {
    row: UiRect,
    middle: f32,
    text_left: f32,
    label_color: lgui::prelude::Color,
    lifted: bool,
}

fn row_trail(
    mut node: UiElement,
    look: RowLook,
    item: &Item,
    id: &dyn Fn(&str) -> UiId,
) -> UiElement {
    let RowLook {
        row,
        middle,
        text_left,
        label_color,
        lifted,
    } = look;
    let palette = theme::c();
    let hint_width = item.hint.as_ref().map_or(0.0, |hint| {
        crate::ui::tabs::measure(hint, theme::SMALL, 400) + 8.0
    });
    // The chevron takes the right edge; a hint sits left of it.
    // The remove button of a removable row takes the same edge.
    let chevron_w = if item.submenu {
        CHEVRON
    } else if item.removable {
        REMOVE + 4.0
    } else {
        0.0
    };
    node = node.child(UiElement::text(
        id("label"),
        UiRect::new(
            text_left,
            row.top,
            row.right - chevron_w - hint_width - 8.0,
            row.bottom,
        ),
        item.label.clone(),
        theme::mono(label_color, theme::SMALL + 1.0),
    ));
    if let Some(hint) = &item.hint {
        let color = if item.warn {
            palette.warning
        } else if lifted {
            palette.text_dim
        } else {
            palette.text_faint
        };
        node = node.child(UiElement::text(
            id("hint"),
            UiRect::new(
                row.right - chevron_w - hint_width - 8.0,
                row.top,
                row.right - chevron_w - 8.0,
                row.bottom,
            ),
            hint.clone(),
            theme::mono_right(color, theme::SMALL),
        ));
    }
    if item.submenu {
        let slot = UiRect::new(
            row.right - CHEVRON,
            middle - 6.0,
            row.right - 4.0,
            middle + 6.0,
        );
        node = node.child(
            UiElement::icon(
                id("chevron"),
                slot,
                crate::ui::file_icons::CHEVRON_RIGHT_ICON,
            )
            .icon_style(IconStyle::new(if lifted {
                palette.text_dim
            } else {
                palette.text_faint
            })),
        );
    }
    node
}

/// One list of a cascading menu: the first opens under its control, each next one beside the
/// row of the list before it that opened it.
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    /// Shared, so that drawing every frame does not copy a long list.
    pub items: Arc<Vec<Item>>,
    /// The row the arrow keys are on.
    pub selected: Option<usize>,
    /// The row whose list is open beside this one.
    pub open: Option<usize>,
    /// The first row shown, when the list is longer than the window has room for.
    pub scroll: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CascadeEvent {
    Close,
    /// The pointer moved over a row.
    Hover {
        level: usize,
        index: usize,
    },
    Select {
        level: usize,
        index: usize,
    },
    /// The wheel moved a list by this many rows (negative is up).
    Scroll {
        level: usize,
        rows: isize,
    },
    Up,
    Down,
    /// Into the list of the row the keys are on.
    Right,
    /// Back out of the innermost list.
    Left,
    Accept,
}

/// How far a list keeps from the window's edge.
const MARGIN: f32 = 8.0;
/// How far a list opens over the edge of the one that opened it.
const OVERLAP: f32 = 4.0;

/// How many rows of `count` fit in the window.
pub fn visible_rows(viewport: UiRect, count: usize) -> usize {
    let room = ((viewport.height() - 2.0 * MARGIN - 2.0 * PAD) / ROW_H).floor();
    count.min(room.max(1.0) as usize)
}

/// The first row to show so that `row` is shown, starting from `scroll`.
pub fn scrolled_to(scroll: usize, row: usize, rows: usize, count: usize) -> usize {
    let scroll = if row < scroll {
        row
    } else if row >= scroll + rows {
        row + 1 - rows
    } else {
        scroll
    };
    scroll.min(count.saturating_sub(rows))
}

/// The rect of every list. The first is under `anchor` (above it when there is no room below);
/// each next one opens beside the row that opened it, on the other side when the window ends.
pub fn cascade_rects(viewport: UiRect, anchor: UiRect, levels: &[Level]) -> Vec<UiRect> {
    let width = WIDTH.min(viewport.width() - 8.0).max(0.0);
    let mut rects: Vec<UiRect> = Vec::with_capacity(levels.len());
    for (depth, level) in levels.iter().enumerate() {
        let rows = visible_rows(viewport, level.items.len());
        let height = PAD * 2.0 + rows as f32 * ROW_H;
        let bottom_limit = viewport.bottom - MARGIN;
        let (x, y) = if depth == 0 {
            let x = anchor.left.clamp(
                viewport.left + 4.0,
                (viewport.right - 4.0 - width).max(viewport.left + 4.0),
            );
            let below = anchor.bottom + 4.0;
            let y = if below + height <= bottom_limit {
                below
            } else if anchor.top - 4.0 - height >= viewport.top + MARGIN {
                anchor.top - 4.0 - height
            } else {
                below
            };
            (x, y)
        } else {
            let before = rects[depth - 1];
            let open = levels[depth - 1].open.unwrap_or(0);
            let shown = open.saturating_sub(levels[depth - 1].scroll);
            let row_top = before.top + PAD + shown as f32 * ROW_H;
            let right = before.right - OVERLAP;
            let x = if right + width <= viewport.right - 4.0 {
                right
            } else {
                (before.left + OVERLAP - width).max(viewport.left + 4.0)
            };
            (x, row_top - PAD)
        };
        let y = y
            .min(bottom_limit - height)
            .max(viewport.top + MARGIN.min(4.0));
        rects.push(UiRect::new(x, y, x + width, y + height));
    }
    rects
}

/// The cascading menu: every list of `levels`, each with its own scroll.
pub fn render_cascade(
    viewport: UiRect,
    anchor: UiRect,
    levels: Vec<Level>,
    send: Arc<dyn Fn(CascadeEvent) + Send + Sync>,
) -> Element {
    let rects = cascade_rects(viewport, anchor, &levels);
    let close = send.clone();
    let outside = send.clone();
    let key = send.clone();
    let overlay = Element::new(move |cx| {
        UiElement::panel(UiId::new(FOCUS_ID), viewport, VisualStyle::default())
            .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .focus_scope()
    .on_close_requested(move |_| close(CascadeEvent::Close))
    // The overlay covers the window: nothing under it is moved over or scrolled.
    .on_pointer_move(|_, _| {})
    .on_wheel(|cx, _| cx.stop_propagation())
    .on_pointer_down_with_button(move |cx, _, _| {
        outside(CascadeEvent::Close);
        cx.stop_propagation();
    })
    .on_key_down(move |cx, event| {
        if let LogicalKey::Named(named) = event.key {
            match named {
                NamedKey::ArrowUp => key(CascadeEvent::Up),
                NamedKey::ArrowDown => key(CascadeEvent::Down),
                NamedKey::ArrowRight => key(CascadeEvent::Right),
                NamedKey::ArrowLeft => key(CascadeEvent::Left),
                NamedKey::Enter => key(CascadeEvent::Accept),
                _ => {}
            }
        }
        cx.prevent_default();
        cx.stop_propagation();
    });
    let palette = theme::c();
    let mut root = overlay;
    for (depth, (level, card)) in levels.into_iter().zip(rects).enumerate() {
        let wheel = send.clone();
        let mut menu = theme::bordered(card, palette.surface, palette.border, CARD_RADIUS, 1.0)
            .key(format!("chrome.action-menu.card.{depth}"))
            .shadow(theme::compact_menu_shadow())
            .event_policy(EventPolicy {
                focus: false,
                ..EventPolicy::INTERACTIVE
            })
            // A press inside a list is not a press outside every list.
            .on_pointer_down_with_button(|cx, _, _| cx.stop_propagation())
            .on_wheel(move |cx, delta| {
                let rows = match delta.unit {
                    WheelUnit::Lines => delta.y.round() as isize,
                    WheelUnit::Pixels => (delta.y / ROW_H).round() as isize,
                };
                if rows != 0 {
                    wheel(CascadeEvent::Scroll {
                        level: depth,
                        rows: -rows,
                    });
                }
                cx.stop_propagation();
            });
        let rows = visible_rows(viewport, level.items.len());
        let mut y = card.top + PAD;
        for (index, item) in level.items.iter().enumerate().skip(level.scroll).take(rows) {
            let row = UiRect::new(card.left + PAD, y, card.right - PAD, y + ROW_H);
            y += ROW_H;
            let (choose, over) = (send.clone(), send.clone());
            menu = menu.child(row_element(
                row,
                format!("{depth}.{index}"),
                item.clone(),
                level.selected == Some(index) || level.open == Some(index),
                Arc::new(move || {
                    choose(CascadeEvent::Select {
                        level: depth,
                        index,
                    })
                }),
                Some(Arc::new(move || {
                    over(CascadeEvent::Hover {
                        level: depth,
                        index,
                    })
                })),
            ));
        }
        root = root.child(menu);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(count: usize, open: Option<usize>, scroll: usize) -> Level {
        Level {
            items: Arc::new((0..count).map(|n| Item::new(format!("row {n}"))).collect()),
            selected: None,
            open,
            scroll,
        }
    }

    #[test]
    fn the_next_list_opens_beside_the_row_that_opened_it() {
        let viewport = UiRect::new(0.0, 0.0, 1000.0, 700.0);
        let anchor = UiRect::new(100.0, 0.0, 180.0, 30.0);
        let levels = [level(10, Some(3), 0), level(5, None, 0)];
        let rects = cascade_rects(viewport, anchor, &levels);
        assert_eq!(rects.len(), 2);
        assert!(rects[0].top > anchor.bottom, "under the control");
        assert!(rects[1].left < rects[0].right && rects[1].left > rects[0].left + 100.0);
        // Its first row is level with the row that opened it.
        assert_eq!(rects[1].top, rects[0].top + 3.0 * ROW_H);
    }

    #[test]
    fn the_next_list_goes_to_the_left_where_the_window_ends() {
        let viewport = UiRect::new(0.0, 0.0, 600.0, 700.0);
        let anchor = UiRect::new(400.0, 0.0, 480.0, 30.0);
        let rects = cascade_rects(viewport, anchor, &[level(4, Some(0), 0), level(4, None, 0)]);
        assert!(rects[1].right <= rects[0].left + OVERLAP + 0.5);
        assert!(rects[1].left >= viewport.left);
    }

    #[test]
    fn a_long_list_is_cut_to_the_window_and_keeps_inside_it() {
        let viewport = UiRect::new(0.0, 0.0, 800.0, 300.0);
        let anchor = UiRect::new(10.0, 0.0, 60.0, 30.0);
        let rects = cascade_rects(viewport, anchor, &[level(200, None, 0)]);
        assert!(rects[0].bottom <= viewport.bottom - MARGIN + 0.5);
        assert!(rects[0].height() < 200.0 * ROW_H);
        assert_eq!(visible_rows(viewport, 3), 3);
        assert!(visible_rows(viewport, 200) < 200);
    }

    #[test]
    fn a_scrolled_list_opens_the_next_beside_the_row_as_drawn() {
        let viewport = UiRect::new(0.0, 0.0, 1000.0, 300.0);
        let anchor = UiRect::new(10.0, 0.0, 60.0, 30.0);
        let first = level(100, Some(12), 10);
        let rects = cascade_rects(viewport, anchor, &[first, level(2, None, 0)]);
        // Row 12 is the third row shown; the next list is cut off from the bottom edge only.
        let wanted = rects[0].top + 2.0 * ROW_H;
        assert!(rects[1].top <= wanted + 0.5 || rects[1].bottom >= viewport.bottom - MARGIN - 0.5);
    }

    #[test]
    fn every_list_is_drawn_with_only_the_rows_in_its_window() {
        let viewport = UiRect::new(0.0, 0.0, 1000.0, 300.0);
        let anchor = UiRect::new(10.0, 0.0, 60.0, 30.0);
        let mut first = level(100, Some(2), 40);
        Arc::make_mut(&mut first.items)[2].submenu = true;
        let levels = vec![first, level(3, None, 0)];
        let shown = visible_rows(viewport, 100);
        let ui: lgui::application::AppView =
            Arc::new(move |_| render_cascade(viewport, anchor, levels.clone(), Arc::new(|_| {})));
        let mut session = lgui::session::UiSession::new();
        session.render_view(&ui, viewport, lgui::core::UiScale::ONE);
        let labels: Vec<String> = session
            .tree()
            .nodes()
            .iter()
            .filter_map(|node| node.text.as_deref().map(str::to_owned))
            .collect();
        // The first list shows rows 40.. and the second all three of its rows.
        assert!(labels.contains(&"row 40".to_owned()), "{labels:?}");
        assert!(!labels.contains(&"row 39".to_owned()));
        assert!(labels.contains(&format!("row {}", 40 + shown - 1)));
        assert!(!labels.contains(&format!("row {}", 40 + shown)));
        assert_eq!(
            labels
                .iter()
                .filter(|label| label.as_str() == "row 0")
                .count(),
            1
        );
    }

    #[test]
    fn scrolling_to_a_row_shows_it_and_never_runs_past_the_end() {
        assert_eq!(scrolled_to(0, 2, 5, 20), 0);
        assert_eq!(scrolled_to(0, 7, 5, 20), 3);
        assert_eq!(scrolled_to(6, 2, 5, 20), 2);
        assert_eq!(scrolled_to(18, 19, 5, 20), 15);
    }

    #[test]
    fn the_card_grows_with_rows_and_rules() {
        let mut items = vec![Item::new("One"), Item::new("Two")];
        let plain = height(&items);
        items[1].rule_before = true;
        assert_eq!(height(&items), plain + RULE_H);
    }

    #[test]
    fn a_menu_above_its_control_ends_above_it_and_stays_in_the_window() {
        let viewport = UiRect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = UiRect::new(12.0, 576.0, 36.0, 600.0);
        let items = vec![Item::new("One"), Item::new("Two")];
        let card = card_rect(viewport, anchor, Placement::Above, &items);
        assert!(card.bottom < anchor.top);
        assert!(card.left >= viewport.left && card.right <= viewport.right);
        let below = card_rect(
            viewport,
            UiRect::new(6.0, 0.0, 90.0, 32.0),
            Placement::Below,
            &items,
        );
        assert!(below.top > 32.0);
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::*;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{
        InputEvent, Point, PointerData, UiEventKind, UiEventPayload, UiScale, WheelDelta,
    };
    use lgui::session::UiSession;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Menu = Box<dyn Fn(UiRect, UiRect) -> Element + Send + Sync>;

    /// How many pointer moves and how many wheel turns over a menu reach the layer under it.
    fn reached_below(menu: Menu) -> (usize, usize) {
        let moves = Arc::new(AtomicUsize::new(0));
        let turns = Arc::new(AtomicUsize::new(0));
        let (counted_moves, counted_turns) = (moves.clone(), turns.clone());
        let viewport = UiRect::new(0.0, 0.0, 600.0, 400.0);
        let anchor = UiRect::new(10.0, 0.0, 60.0, 30.0);
        let view: AppView = Arc::new(move |_| {
            let (counted_moves, counted_turns) = (counted_moves.clone(), counted_turns.clone());
            let below = panel(viewport, VisualStyle::default())
                .event_policy(EventPolicy::INTERACTIVE)
                .on_event_capture(UiEventKind::PointerMove, move |_cx, payload| {
                    if matches!(payload, UiEventPayload::PointerMove { .. }) {
                        counted_moves.fetch_add(1, Ordering::SeqCst);
                    }
                })
                .on_wheel(move |_cx, _delta| {
                    counted_turns.fetch_add(1, Ordering::SeqCst);
                });
            panel(viewport, VisualStyle::default())
                .child(below)
                .child(menu(viewport, anchor))
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let context = ApplicationContext::empty(Default::default());
        let mut send = |input: InputEvent| {
            session.dispatch_input(
                input,
                &context,
                &lgui::window::WindowId::new("overlay-test"),
            );
        };
        // Outside the menu's card, over what the overlay covers.
        let point = Point::new(400.0, 300.0);
        send(InputEvent::PointerMove(PointerData::mouse(point)));
        send(InputEvent::Wheel {
            point,
            delta: WheelDelta::lines(0.0, 1.0),
        });
        (moves.load(Ordering::SeqCst), turns.load(Ordering::SeqCst))
    }

    #[test]
    fn the_button_of_a_removable_row_removes_it_without_choosing_the_row() {
        use lgui::core::PointerButton;
        use std::sync::Mutex;

        let heard = Arc::new(Mutex::new(Vec::<String>::new()));
        let log = heard.clone();
        let viewport = UiRect::new(0.0, 0.0, 600.0, 400.0);
        let anchor = UiRect::new(10.0, 0.0, 60.0, 30.0);
        let view: AppView = Arc::new(move |_| {
            let log = log.clone();
            let mut removable = Item::new("a");
            removable.removable = true;
            render(
                viewport,
                anchor,
                Placement::Below,
                vec![removable, Item::new("b")],
                None,
                Arc::new(move |event| {
                    log.lock().unwrap().push(match event {
                        Event::Select(index) => format!("select {index}"),
                        Event::Remove(index) => format!("remove {index}"),
                        _ => "other".to_owned(),
                    });
                }),
            )
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let names: Vec<String> = session
            .tree()
            .nodes()
            .iter()
            .filter_map(|node| node.semantics.as_ref().and_then(|s| s.name.clone()))
            .collect();
        assert!(
            names.iter().any(|name| name.starts_with("Remove a")),
            "{names:?}"
        );
        assert!(!names.iter().any(|name| name.starts_with("Remove b")));
        let button = session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.semantics
                    .as_ref()
                    .and_then(|s| s.name.as_deref())
                    .is_some_and(|name| name.starts_with("Remove a"))
            })
            .unwrap()
            .layout_rect;
        let point = Point::new(
            (button.left + button.right) / 2.0,
            (button.top + button.bottom) / 2.0,
        );
        let context = ApplicationContext::empty(Default::default());
        for input in [
            InputEvent::PointerDown {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
        ] {
            session.dispatch_input(
                input,
                &context,
                &lgui::window::WindowId::new("action-menu-remove"),
            );
        }
        assert_eq!(*heard.lock().unwrap(), vec!["remove 0".to_owned()]);
    }

    #[test]
    fn a_menu_stops_the_pointer_and_the_wheel_from_reaching_what_is_under_it() {
        let rows = || vec![Item::new("a"), Item::new("b")];
        assert_eq!(
            reached_below(Box::new(move |viewport, anchor| render(
                viewport,
                anchor,
                Placement::Below,
                rows(),
                None,
                Arc::new(|_| {}),
            ))),
            (0, 0),
            "the single list"
        );
        assert_eq!(
            reached_below(Box::new(move |viewport, anchor| render_cascade(
                viewport,
                anchor,
                vec![Level {
                    items: Arc::new(rows()),
                    selected: None,
                    open: None,
                    scroll: 0,
                }],
                Arc::new(|_| {}),
            ))),
            (0, 0),
            "the lists side by side"
        );
    }
}
