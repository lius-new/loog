//! Moving around, and the frame content sits in.

use lgui::core::{CursorIcon, KeyState, LogicalKey, NamedKey, SemanticRole, Semantics, WheelUnit};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};

use super::button::{self, Kind};
use super::keys::{self, Axis};
use super::kit::*;
use super::{divider, item, menu, resize_handle};
use crate::ui::theme;

/// Content taller than its area, scrolled. `offset` is the caller's; the wheel
/// reports the next one.
pub(crate) fn scroll_area(
    rect: UiRect,
    content_height: f32,
    offset: f32,
    scroll: On<f32>,
    content: impl FnOnce(UiRect) -> Element,
) -> Element {
    let limit = (content_height - rect.height()).max(0.0);
    let offset = offset.clamp(0.0, limit);
    let inner = UiRect::new(
        rect.left,
        rect.top,
        rect.right - 8.0,
        rect.top + content_height,
    );
    let mut root = region(rect, SemanticRole::ScrollView, "Scroll area")
        .event_policy(lgui::core::EventPolicy::INTERACTIVE)
        .on_wheel(move |cx, wheel| {
            let step = match wheel.unit {
                WheelUnit::Lines => wheel.y * 48.0,
                WheelUnit::Pixels => wheel.y,
            };
            scroll((offset - step).clamp(0.0, limit));
            cx.stop_propagation();
        })
        .child(lgui::core::clip(rect, 0.0, -offset).child(content(inner)));
    if limit > 0.0 {
        let length = (rect.height() * rect.height() / content_height).max(20.0);
        let top = rect.top + (rect.height() - length) * offset / limit;
        root = root.child(panel(
            UiRect::new(rect.right - 5.0, top, rect.right - 1.0, top + length),
            VisualStyle::filled(theme::c().scrollbar).radius(2.0),
        ));
    }
    root
}

/// Two panes and the edge between them, which drags. `share` is the first
/// pane's part of the width.
pub(crate) fn resizable(
    rect: UiRect,
    share: f32,
    resize: On<f32>,
    first: impl FnOnce(UiRect) -> Element,
    second: impl FnOnce(UiRect) -> Element,
) -> Element {
    let split = rect.left + rect.width() * share.clamp(0.1, 0.9);
    let line = UiRect::new(split, rect.top, split + 1.0, rect.bottom);
    let hit_area = UiRect::new(split - 3.0, rect.top, split + 4.0, rect.bottom);
    let width = rect.width().max(1.0);
    let handle = resize_handle::render(
        format!("resizable-{:.0}-{:.0}", rect.left, rect.top),
        hit_area,
        line,
        CursorIcon::ResizeColumn,
        false,
    )
    .on_pointer_drag({
        let resize = resize.clone();
        move |_, pointer| {
            resize(((pointer.point.x - rect.left) / width).clamp(0.1, 0.9));
        }
    });
    lgui::prelude::group(rect)
        .child(first(UiRect::new(rect.left, rect.top, split, rect.bottom)))
        .child(second(UiRect::new(
            split + 1.0,
            rect.top,
            rect.right,
            rect.bottom,
        )))
        .child(handle)
}

/// The application's sections down a side; it narrows to icons when closed.
pub(crate) fn sidebar(
    rect: UiRect,
    items: &[(&'static str, &'static str)],
    chosen: usize,
    open: bool,
    choose: On<usize>,
    toggle: On<bool>,
) -> Element {
    let c = theme::c();
    let width = if open { rect.width() } else { 36.0 };
    let bar = UiRect::new(rect.left, rect.top, rect.left + width, rect.bottom);
    let len = items.len();
    let keyed = choose.clone();
    let mut root = region(bar, SemanticRole::Navigation, "Sidebar")
        .on_key_down(move |cx, event| {
            if let Some(next) = keys::step(&event, Axis::Vertical, chosen, len) {
                keyed(next);
                cx.stop_propagation();
            }
        })
        .child(panel(bar, VisualStyle::filled(c.sidebar)))
        .child(divider::right(bar))
        .child(
            button::icon(
                format!("sidebar-toggle-{:.0}-{:.0}", rect.left, rect.top),
                UiRect::new(
                    bar.left + 6.0,
                    bar.top + 6.0,
                    bar.left + 30.0,
                    bar.top + 30.0,
                ),
                if open {
                    "chevron-left"
                } else {
                    "chevron-right"
                },
                "Toggle sidebar",
            )
            .on_click(move |_| toggle(!open)),
        );
    for (index, &(key, label)) in items.iter().enumerate() {
        let top = bar.top + 36.0 + ROW * index as f32;
        let row = UiRect::new(bar.left + 4.0, top, bar.right - 4.0, top + ROW);
        let on = index == chosen;
        let mut entry = panel(row, item::fill(on, false).radius(RADIUS))
            .semantics(item::semantics(item::Kind::List, label, on))
            .child(icon(
                UiRect::new(
                    row.left + 6.0,
                    row.top + 5.0,
                    row.left + 22.0,
                    row.bottom - 5.0,
                ),
                key,
                if on { c.text_bright } else { c.text_muted },
            ));
        if open {
            entry = entry.child(label_text(
                UiRect::new(row.left + 30.0, row.top + 5.0, row.right, row.bottom),
                label,
            ));
        }
        let choose = choose.clone();
        root = root.child(hit(entry, move |_| choose(index)));
    }
    root
}

/// A top-level entry and what it offers.
pub(crate) struct Menu {
    pub title: &'static str,
    pub items: &'static [&'static str],
}

fn entry_bar(
    rect: UiRect,
    name: &str,
    menus: &[Menu],
    open: Option<usize>,
    chevrons: bool,
    set_open: On<Option<usize>>,
    run: On<(usize, usize)>,
) -> Element {
    let c = theme::c();
    let len = menus.len();
    let keyed = set_open.clone();
    let mut root = region(rect, SemanticRole::Menu, name).on_key_down(move |cx, event| {
        let Some(at) = open else {
            return;
        };
        if let Some(next) = keys::step(&event, Axis::Horizontal, at, len) {
            keyed(Some(next));
            cx.stop_propagation();
        } else if event.state == KeyState::Down && event.key == LogicalKey::Named(NamedKey::Escape)
        {
            keyed(None);
            cx.stop_propagation();
        }
    });
    let mut left = rect.left;
    for (index, entry) in menus.iter().enumerate() {
        let extra = if chevrons { 28.0 } else { 18.0 };
        let width = crate::ui::tabs::measure(entry.title, theme::UI_SIZE, 400) + extra;
        let slot = UiRect::new(left, rect.top, left + width, rect.top + 26.0);
        left += width;
        let on = open == Some(index);
        let toggle = set_open.clone();
        let mut semantics = Semantics::new(SemanticRole::MenuItem).name(entry.title);
        semantics.state.expanded = Some(on);
        let mut face = panel(slot, item::fill(on, false).radius(RADIUS))
            .semantics(semantics)
            .child(text(
                UiRect::new(slot.left + 8.0, slot.top + 5.0, slot.right, slot.bottom),
                entry.title,
                theme::sans(if on { c.text_bright } else { c.text_soft }, theme::UI_SIZE),
            ));
        if chevrons {
            face = face.child(icon(
                UiRect::new(
                    slot.right - 16.0,
                    slot.top + 8.0,
                    slot.right - 6.0,
                    slot.top + 18.0,
                ),
                "chevron-down",
                c.text_dim,
            ));
        }
        root = root.child(hit(face, move |_| toggle((!on).then_some(index))));
        if on {
            let card = UiRect::new(
                slot.left,
                slot.bottom + 4.0,
                slot.left + 180.0,
                slot.bottom + 12.0 + ROW * entry.items.len() as f32,
            );
            let mut list = menu::surface(card);
            for (row, label) in entry.items.iter().enumerate() {
                let top = card.top + 4.0 + ROW * row as f32;
                let (run, close) = (run.clone(), set_open.clone());
                list = list.child(
                    menu::row(UiRect::new(card.left, top, card.right, top + ROW), *label)
                        .build()
                        .on_click(move || {
                            run((index, row));
                            close(None);
                        }),
                );
            }
            root = root.child(list);
        }
    }
    root
}

/// The bar of menus along the top of a window.
pub(crate) fn menubar(
    rect: UiRect,
    menus: &[Menu],
    open: Option<usize>,
    set_open: On<Option<usize>>,
    run: On<(usize, usize)>,
) -> Element {
    entry_bar(rect, "Menu bar", menus, open, false, set_open, run).child(divider::bottom(
        UiRect::new(rect.left, rect.top, rect.right, rect.top + 28.0),
    ))
}

/// A row of destinations, each opening the places under it.
pub(crate) fn navigation_menu(
    rect: UiRect,
    menus: &[Menu],
    open: Option<usize>,
    set_open: On<Option<usize>>,
    go: On<(usize, usize)>,
) -> Element {
    entry_bar(rect, "Navigation", menus, open, true, set_open, go)
}

/// The page numbers to offer: the ends, the current one and its neighbours,
/// with `None` where some are left out.
pub(crate) fn page_list(page: usize, pages: usize) -> Vec<Option<usize>> {
    let mut list = Vec::new();
    for index in 0..pages {
        if index == 0 || index + 1 == pages || index.abs_diff(page) <= 1 {
            list.push(Some(index));
        } else if list.last() != Some(&None) {
            list.push(None);
        }
    }
    list
}

/// Previous, the page numbers and next.
pub(crate) fn pagination(rect: UiRect, page: usize, pages: usize, turn: On<usize>) -> Element {
    let c = theme::c();
    let mut root = region(rect, SemanticRole::Navigation, "Pagination");
    let side = rect.height();
    let numbers = page_list(page, pages);
    let width = side * (numbers.len() + 2) as f32;
    let mut left = rect.left + (rect.width() - width).max(0.0) / 2.0;
    let mut slot = || {
        let rect = UiRect::new(left, rect.top, left + side, rect.top + side);
        left += side;
        rect
    };
    let step = |root: Element, rect: UiRect, key: &'static str, name: &str, to: Option<usize>| {
        let turn = turn.clone();
        root.child(
            button::icon(
                format!("page-{name}-{:.0}-{:.0}", rect.left, rect.top),
                rect,
                key,
                name,
            )
            .enabled(to.is_some())
            .on_click(move |_| {
                if let Some(to) = to {
                    turn(to)
                }
            }),
        )
    };
    root = step(
        root,
        slot(),
        "chevron-left",
        "Previous page",
        page.checked_sub(1),
    );
    for number in numbers {
        let rect = slot();
        let Some(index) = number else {
            root = root.child(text(
                UiRect::new(rect.left, rect.top + 5.0, rect.right, rect.bottom),
                "…",
                centered(theme::mono(c.text_dim, theme::SMALL + 1.0)),
            ));
            continue;
        };
        let turn = turn.clone();
        root = root.child(
            button::text(rect, (index + 1).to_string(), Kind::Quiet)
                .active(index == page)
                .on_click(move |_| turn(index)),
        );
    }
    let next = (page + 1 < pages).then_some(page + 1);
    step(root, slot(), "chevron-right", "Next page", next)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Direction {
    #[default]
    LeftToRight,
    RightToLeft,
}

impl Direction {
    /// `rect` as it lies in `container` for this direction: mirrored for text
    /// that runs right to left.
    pub(crate) fn place(self, container: UiRect, rect: UiRect) -> UiRect {
        match self {
            Self::LeftToRight => rect,
            Self::RightToLeft => UiRect::new(
                container.left + container.right - rect.right,
                rect.top,
                container.left + container.right - rect.left,
                rect.bottom,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_page_ranges_are_elided_and_right_to_left_mirrors() {
        assert_eq!(
            page_list(4, 10),
            [Some(0), None, Some(3), Some(4), Some(5), None, Some(9)]
        );
        let area = UiRect::new(0.0, 0.0, 100.0, 10.0);
        let start = UiRect::new(0.0, 0.0, 20.0, 10.0);
        assert_eq!(
            Direction::RightToLeft.place(area, start),
            UiRect::new(80.0, 0.0, 100.0, 10.0)
        );
    }
}
