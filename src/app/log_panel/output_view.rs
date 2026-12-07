//! The Output view: toolbar, body, scrollbar and the find box.

use super::*;

/// A flat button holding a label and an optional trailing glyph.
pub(super) fn chip(
    key: String,
    rect: UiRect,
    label: String,
    chevron: bool,
    active: bool,
    color: Color,
    click: impl Fn() + Send + Sync + 'static,
) -> Element {
    let node_id = UiId::owned(key.clone());
    let mut button = Element::new(move |cx| {
        let flags = cx.context.interaction_flags(&node_id);
        let style = if active || flags.hovered || flags.pressed {
            VisualStyle::filled(theme::c().surface).radius(3.0)
        } else if chevron {
            // A dropdown shows that it is one even at rest.
            VisualStyle::filled(theme::c().active_line).radius(3.0)
        } else {
            VisualStyle::default()
        };
        UiElement::panel(node_id.clone(), rect, style).children(cx.children)
    })
    .key(key.clone())
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .semantics(Semantics::new(SemanticRole::Button).name(label.clone()))
    .on_click(click);
    let label_right = if chevron {
        rect.right - 18.0
    } else {
        rect.right - 6.0
    };
    button = button.child(text(
        UiRect::new(
            rect.left + 8.0,
            rect.top,
            label_right.max(rect.left + 8.0),
            rect.bottom,
        ),
        label,
        theme::sans(color, theme::UI_SIZE),
    ));
    if chevron {
        button = button.child(view::icon(
            "log-chip-chevron",
            "chevron-down",
            theme::icon_rect(UiRect::new(
                rect.right - 20.0,
                rect.top,
                rect.right - 4.0,
                rect.bottom,
            )),
            theme::c().text_muted,
        ));
    }
    button
}

/// A toolbar spans the whole header to place its tools, but must not catch
/// the pointer: the dock switcher underneath it keeps its own hit area and cursor.
pub(super) fn toolbar_root(bar: UiRect, key: &'static str) -> Element {
    Element::new(move |cx| {
        UiElement::group(cx.id, bar)
            .hit_rect(UiRect::new(bar.left, bar.top, bar.left, bar.top))
            .children(cx.children)
    })
    .key(key)
}

pub(super) fn set(state: &AppContext, change: impl FnOnce(&mut LogPanel) + Send + 'static) {
    state.update(move |app| {
        let menu = app.log_panel.menu;
        change(&mut app.log_panel);
        // A menu that opens or closes starts with nothing highlighted.
        if app.log_panel.menu != menu {
            app.log_panel.row_hover = None;
        }
    });
}

/// Writes the hovered row only when it changes, so moving within a row costs nothing.
pub(super) fn set_row_hover(state: &AppContext, next: Option<String>) {
    state.try_update(move |app| {
        if app.log_panel.row_hover == next {
            return false;
        }
        app.log_panel.row_hover = next;
        true
    });
}

/// Highlights `key` while the pointer is over `row`. The move stops here, so the
/// surrounding pane clears the highlight only for moves over no row.
pub(super) fn track_row(row: Element, state: &AppContext, key: String) -> Element {
    let state = state.clone();
    row.on_event(UiEventKind::PointerMove, move |cx, _| {
        set_row_hover(&state, Some(key.clone()));
        cx.stop_propagation();
    })
}

/// Drops the highlight when the pointer moves over the pane but not over a row.
pub(super) fn clear_row_hover_on_move(pane: Element, state: &AppContext) -> Element {
    let state = state.clone();
    pane.on_event(UiEventKind::PointerMove, move |_, _| {
        set_row_hover(&state, None)
    })
}

// ---- Output ------------------------------------------------------------------

pub(super) fn output_toolbar(
    free: UiRect,
    bar: UiRect,
    state: &AppContext,
    panel_state: &LogPanel,
    channels: &[ChannelInfo],
    shown: Option<ChannelId>,
) -> Element {
    let compact = bar.width() < FULL_TOOLS_W;
    let c = theme::c();
    let tone = c.text_soft;
    // More, follow, find, then (roomy only) level and clear: right to left.
    let wanted = if compact { 3 } else { 5 };
    let tools = header::dock_tools(bar, wanted);
    let slots = tools.slots.clone();
    let tools_left = tools.left - 8.0;
    // The header's own space, so the tools sit at its right end like the terminal's.
    let mut root = toolbar_root(bar, "log-toolbar").child(header::rule(bar, tools.rule));

    // The channel picker takes the room the tools leave.
    let title = shown
        .as_ref()
        .and_then(|id| channels.iter().find(|c| &c.id == id))
        .map_or_else(|| "No output".to_owned(), |c| c.title.clone());
    let picker_w = (tools_left - free.left).clamp(0.0, 240.0);
    if picker_w > 40.0 {
        root = root.child(channel_picker(free, picker_w, state, panel_state, title));
    }

    let more = slots[0];
    let more_state = state.clone();
    root = root.child(header::button(
        "log-more",
        more,
        "terminal-more",
        "More actions",
        matches!(panel_state.menu, Some(Menu::More(_))),
        tone,
        move || {
            let anchor = (more.right, more.bottom + 2.0);
            set(&more_state, move |p| {
                p.menu = match p.menu {
                    Some(Menu::More(_)) => None,
                    _ => Some(Menu::More(anchor)),
                }
            });
        },
    ));
    let follow_state = state.clone();
    root = root.child(header::button(
        "log-follow",
        slots[1],
        "arrow-down",
        "Scroll to the newest line and follow",
        panel_state.follow,
        tone,
        move || {
            set(&follow_state, |p| {
                p.follow = !p.follow;
            });
        },
    ));
    let find_state = state.clone();
    root = root.child(header::button(
        "log-find",
        slots[2],
        header::SEARCH_ICON,
        "Filter lines",
        panel_state.find_open,
        tone,
        move || {
            set(&find_state, |p| {
                p.find_open = !p.find_open;
                p.menu = None;
            });
        },
    ));
    if !compact {
        root = root
            .child(level_button(slots[3], state, panel_state, tone))
            .child(clear_button(slots[4], state, shown, tone));
    }
    root
}

pub(super) fn channel_picker(
    free: UiRect,
    width: f32,
    state: &AppContext,
    panel_state: &LogPanel,
    title: String,
) -> Element {
    let top = free.top + (free.height() - 22.0) / 2.0;
    let rect = UiRect::new(free.left, top, free.left + width, top + 22.0);
    let click = state.clone();
    chip(
        "log-channel-picker".into(),
        rect,
        title,
        true,
        matches!(panel_state.menu, Some(Menu::Channels(_))),
        theme::c().text,
        move || {
            let anchor = (rect.left, rect.bottom + 2.0);
            set(&click, move |p| {
                p.menu = match p.menu {
                    Some(Menu::Channels(_)) => None,
                    _ => Some(Menu::Channels(anchor)),
                }
            });
        },
    )
}

pub(super) fn level_button(
    level: UiRect,
    state: &AppContext,
    panel_state: &LogPanel,
    tone: Color,
) -> Element {
    let level_state = state.clone();
    header::button(
        "log-level",
        level,
        "filter",
        "Lowest level shown",
        panel_state.min_level.is_some(),
        tone,
        move || {
            let anchor = (level.right, level.bottom + 2.0);
            set(&level_state, move |p| {
                p.menu = match p.menu {
                    Some(Menu::Level(_)) => None,
                    _ => Some(Menu::Level(anchor)),
                }
            });
        },
    )
}

pub(super) fn clear_button(
    slot: UiRect,
    state: &AppContext,
    target: Option<ChannelId>,
    tone: Color,
) -> Element {
    let clear_state = state.clone();
    header::button(
        "log-clear",
        slot,
        "trash",
        "Clear this channel",
        false,
        tone,
        move || {
            if let Some(id) = &target {
                output::hub().clear(id);
            }
            set(&clear_state, |p| p.scroll = 0.0);
        },
    )
}

pub(super) fn empty_note(body: UiRect, message: &'static str) -> Element {
    text(
        UiRect::new(
            body.left + 12.0,
            body.top + 8.0,
            body.right - 12.0,
            body.top + 28.0,
        ),
        message,
        theme::sans(theme::c().text_faint, theme::UI_SIZE),
    )
    .into()
}

pub(super) fn output_body(
    body: UiRect,
    state: &AppContext,
    panel_state: &LogPanel,
    shown: Option<ChannelId>,
    editor_focus: &UiFocusHandle,
) -> Element {
    let c = theme::c();
    let backdrop = panel(body, VisualStyle::filled(c.bg)).key("log-output-body");
    let Some(id) = shown else {
        return backdrop.child(empty_note(body, "No output yet"));
    };
    output::hub().mark_seen(&id);
    let visible = (body.height() / ROW_H).ceil() as usize + 2;
    let level = panel_state.level(&output::hub().channels(), Some(&id));
    let (total, _) = output::hub().window(&id, level, panel_state.needle(), 0, 0);
    let (scroll, max_scroll) =
        scroll_extent(total, body.height(), panel_state.scroll, panel_state.follow);
    let first = ((scroll - PAD_Y) / ROW_H).floor().max(0.0) as usize;
    let (_, lines) = output::hub().window(&id, level, panel_state.needle(), first, visible);

    let time_w = if panel_state.show_time { 74.0 } else { 0.0 };
    let level_w = 44.0;
    let message_x = body.left
        + 12.0
        + if panel_state.show_time {
            time_w + 6.0
        } else {
            0.0
        }
        + level_w
        + 6.0;
    let char_w = (theme::UI_SIZE - 1.0) * 0.6;
    let range = panel_state
        .selection
        .as_ref()
        .filter(|s| !s.is_empty() && s.is_for(&id, level, panel_state.needle()))
        .map(|s| s.ordered());
    let mut content = clip(body, 0.0, -scroll);
    for (offset, line) in lines.iter().enumerate() {
        let top = body.top + PAD_Y + (first + offset) as f32 * ROW_H;
        if let Some((from, to)) = range
            && (from.0..=to.0).contains(&(first + offset))
        {
            let row = first + offset;
            let length = line.text.chars().count();
            let start = if row == from.0 { from.1.min(length) } else { 0 };
            let end = if row == to.0 {
                to.1.min(length)
            } else {
                length
            };
            let left = message_x + selection::cells_before(&line.text, start) as f32 * char_w;
            let mut right = message_x + selection::cells_before(&line.text, end) as f32 * char_w;
            if row != to.0 {
                // The selected line break shows as a little extra width.
                right += 4.0;
            }
            if right > left {
                content = content.child(panel(
                    UiRect::new(left, top, right.min(body.right), top + ROW_H),
                    VisualStyle::filled(c.selection),
                ));
            }
        }
        let mut x = body.left + 12.0;
        if panel_state.show_time {
            content = content.child(text(
                UiRect::new(x, top, x + time_w, top + ROW_H),
                output::format_at(line.at),
                theme::mono(c.text_faint, theme::SMALL),
            ));
            x += time_w + 6.0;
        }
        content = content.child(text(
            UiRect::new(x, top, x + level_w, top + ROW_H),
            line.level.label(),
            theme::mono(level_color(line.level), theme::SMALL),
        ));
        x += level_w + 6.0;
        let message = if line.level <= Level::Debug {
            c.text_muted
        } else {
            c.text
        };
        content = content.child(text(
            // The scrollbar draws over the text's right edge and takes no room.
            UiRect::new(x, top, body.right - 6.0, top + ROW_H),
            line.text.to_string(),
            theme::mono(message, theme::UI_SIZE - 1.0),
        ));
    }
    // The position under a window point, or none when the list is empty.
    let position_at = {
        let id = id.clone();
        let needle = panel_state.needle().to_owned();
        move |point: lgui::core::Point| -> Option<selection::Position> {
            if total == 0 {
                return None;
            }
            let row = ((point.y - body.top - PAD_Y + scroll) / ROW_H)
                .floor()
                .clamp(0.0, (total - 1) as f32) as usize;
            let (_, rows) = output::hub().window(&id, level, &needle, row, 1);
            let text = rows.first().map(|l| l.text.to_string()).unwrap_or_default();
            Some((
                row,
                selection::index_at_cell(&text, (point.x - message_x) / char_w),
            ))
        }
    };
    let find_open = panel_state.find_open;
    let press_state = state.clone();
    let press_position = position_at.clone();
    let press_id = id.clone();
    let press_needle = panel_state.needle().to_owned();
    let drag_state = state.clone();
    let up_state = state.clone();
    let wheel_state = state.clone();
    let mut viewport = backdrop
        .child(content)
        .event_policy(BAR_POLICY)
        .on_pointer_down_with_button(move |cx, pointer, button| {
            let point = cx.window_point(pointer.point);
            let find_card = find_open.then(|| find_rects(body).0);
            if button != PointerButton::Left || find_card.is_some_and(|card| card.contains(point)) {
                return;
            }
            let Some(at) = press_position(point) else {
                return;
            };
            let (id, needle) = (press_id.clone(), press_needle.clone());
            press_state.update(move |app| {
                app.log_panel.selection = Some(Selection {
                    channel: id,
                    level,
                    needle,
                    anchor: at,
                    head: at,
                });
            });
        })
        .on_pointer_drag(move |cx, pointer| {
            let point = cx.window_point(pointer.point);
            if drag_state.get().log_panel.selection.is_none() {
                return;
            }
            let Some(head) = position_at(point) else {
                return;
            };
            // Past an edge the list keeps moving, so a selection can grow beyond the screen.
            let step = if point.y < body.top {
                -ROW_H / 2.0
            } else if point.y > body.bottom {
                ROW_H / 2.0
            } else {
                0.0
            };
            drag_state.update(move |app| {
                if let Some(s) = app.log_panel.selection.as_mut() {
                    s.head = head;
                }
                if step != 0.0 {
                    let next = (scroll + step).clamp(0.0, max_scroll);
                    app.log_panel.scroll = next;
                    app.log_panel.follow = next >= max_scroll - 1.0;
                }
            });
            cx.stop_propagation();
        })
        .on_pointer_up(move |_, _| {
            // A press without a drag selects nothing.
            up_state.try_update(|app| {
                let empty = app
                    .log_panel
                    .selection
                    .as_ref()
                    .is_some_and(|s| s.is_empty());
                if empty {
                    app.log_panel.selection = None;
                }
                empty
            });
        })
        .on_event(UiEventKind::Wheel, move |cx, payload| {
            if let UiEventPayload::Wheel { delta } = payload {
                let step = match delta.unit {
                    WheelUnit::Lines => delta.y * ROW_H * 3.0,
                    WheelUnit::Pixels => delta.y,
                };
                set(&wheel_state, move |p| {
                    let next = (scroll - step).clamp(0.0, max_scroll);
                    p.scroll = next;
                    p.follow = next >= max_scroll - 1.0;
                });
                cx.stop_propagation();
            }
        });
    if total == 0 {
        viewport = viewport.child(empty_note(
            body,
            if panel_state.needle().is_empty() {
                "No lines at this level"
            } else {
                "No lines match"
            },
        ));
    }
    viewport = viewport.child(scrollbar(
        body,
        state,
        Pane::Output,
        scroll,
        max_scroll,
        panel_state,
    ));
    if panel_state.find_open {
        viewport = viewport.child(find_box(body, state, total, editor_focus.clone()));
    }
    viewport
}

pub(super) const BAR_POLICY: EventPolicy = EventPolicy {
    hover: true,
    press: true,
    focus: false,
};

/// Which of the two lists a scrollbar belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pane {
    Output,
    Problems,
}

/// Scrolls `pane` to `value` pixels. Output follows its newest line again once
/// it reaches the bottom, and stops following when it leaves it.
pub(super) fn scroll_to(state: &AppContext, pane: Pane, value: f32, max_scroll: f32) {
    set(state, move |p| match pane {
        Pane::Output => {
            p.scroll = value;
            p.follow = value >= max_scroll - 1.0;
        }
        Pane::Problems => p.problems_scroll = value,
    });
}

/// The overlay scrollbar of a list, as the terminal's: a transparent track along
/// the right edge that takes no room from the text, and a thumb that is faint at
/// rest and stronger while the pointer is over the list or the thumb is dragged.
/// Pressing the track jumps there with the thumb under the pointer, and a drag
/// keeps going wherever the pointer leaves to.
pub(super) fn scrollbar(
    body: UiRect,
    state: &AppContext,
    pane: Pane,
    scroll: f32,
    max_scroll: f32,
    panel_state: &LogPanel,
) -> Element {
    use crate::ui::components::scrollbar as bar;
    use crate::ui::editor::view::{scroll_from_thumb, thumb_geometry};
    let track = UiRect::new(body.right - bar::SIZE, body.top, body.right, body.bottom);
    let dragging = panel_state.scrollbar_drag.is_some();
    if track.height() < 1.0 || (max_scroll <= 0.0 && !dragging) {
        return group(track);
    }
    let geometry = thumb_geometry(
        track.top,
        track.height(),
        body.height(),
        max_scroll + body.height(),
        scroll,
    );
    let travel = track.height() - geometry.length;
    // The thumb stays in the tree while it is dragged, even if the list shrinks
    // under it; an empty rectangle paints nothing.
    let thumb_rect = if max_scroll <= 0.0 {
        UiRect::new(track.right, track.top, track.right, track.top)
    } else {
        let (start, end) = (geometry.start, geometry.start + geometry.length);
        UiRect::new(
            track.left + bar::INSET,
            start,
            track.right - bar::INSET,
            end,
        )
    };
    let move_to = {
        let state = state.clone();
        move |pointer_y: f32, offset: f32| {
            let value = scroll_from_thumb(pointer_y - track.top - offset, travel, max_scroll);
            scroll_to(&state, pane, value, max_scroll);
        }
    };
    let press = {
        let state = state.clone();
        let move_to = move_to.clone();
        move |cx: &mut lgui::core::UiEventContext, pointer_y: f32, offset: f32, jump: bool| {
            set(&state, move |p| p.scrollbar_drag = Some(offset));
            if jump {
                move_to(pointer_y, offset);
            }
            cx.stop_propagation();
        }
    };
    let drag = {
        let state = state.clone();
        move |cx: &mut lgui::core::UiEventContext, pointer_y: f32| {
            if let Some(offset) = state.get().log_panel.scrollbar_drag
                && travel > 0.0
            {
                move_to(pointer_y, offset);
                cx.stop_propagation();
            }
        }
    };
    let release = {
        let state = state.clone();
        move |cx: &mut lgui::core::UiEventContext| {
            set(&state, |p| p.scrollbar_drag = None);
            cx.stop_propagation();
        }
    };
    // As in the Git lists the thumb stays mounted and only fades, so leaving the list repaints it
    // in one step. It shows while the pointer is over the list or a drag holds it.
    let shown = panel_state.hovered || dragging;
    let policy = BAR_POLICY;
    let (track_press, track_drag, track_release) = (press.clone(), drag.clone(), release.clone());
    let track_hit = bar::track(track)
        .key("log-scrollbar-track")
        .event_policy(policy)
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Left {
                track_press(cx, pointer.point.y, geometry.length / 2.0, true);
            }
        })
        .on_pointer_drag(move |cx, pointer| track_drag(cx, pointer.point.y))
        .on_pointer_up(move |cx, _| track_release(cx));
    let thumb = bar::thumb_shown(thumb_rect, shown)
        .key("log-scrollbar-thumb")
        .event_policy(if shown {
            policy
        } else {
            // Still under the pointer, so that reaching the lane brings the thumb back.
            EventPolicy {
                press: false,
                ..policy
            }
        })
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Left {
                press(cx, pointer.point.y, pointer.point.y - geometry.start, false);
            }
        })
        .on_pointer_drag(move |cx, pointer| drag(cx, pointer.point.y))
        .on_pointer_up(move |cx, _| release(cx));
    group(track)
        .key("log-scrollbar")
        .child(track_hit)
        .child(thumb)
}

/// Follows the pointer over the whole window, so leaving the list also fades
/// the scrollbar. `body` is where the list is drawn, if one is on screen.
pub(crate) fn track_hover(root: Element, state: &AppContext, body: Option<UiRect>) -> Element {
    let Some(body) = body else {
        return root;
    };
    let state = state.clone();
    root.on_event_capture(UiEventKind::PointerMove, move |ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            // The window point: over a list in a local space the tree reports its own coordinates.
            let hovered = body.contains(ctx.window_point(pointer.point));
            state.try_update(|app| {
                let changed = app.log_panel.hovered != hovered;
                app.log_panel.hovered = hovered;
                changed
            });
        }
    })
}

/// The filter card, its close button, its line count and its input field.
pub(super) fn find_rects(body: UiRect) -> (UiRect, UiRect, UiRect, UiRect) {
    let width = 300.0_f32.min((body.width() - 28.0).max(0.0));
    let card = UiRect::new(
        body.right - 14.0 - width,
        body.top + 8.0,
        body.right - 14.0,
        body.top + 38.0,
    );
    let close = UiRect::new(
        card.right - 26.0,
        card.top + 4.0,
        card.right - 4.0,
        card.bottom - 4.0,
    );
    let count = UiRect::new(close.left - 72.0, card.top, close.left - 2.0, card.bottom);
    let field = UiRect::new(
        card.left + 8.0,
        card.top + 3.0,
        count.left - 4.0,
        card.bottom - 3.0,
    );
    (card, close, count, field)
}

pub(super) fn find_box(
    body: UiRect,
    state: &AppContext,
    total: usize,
    editor_focus: UiFocusHandle,
) -> Element {
    let c = theme::c();
    let (card, close_rect, count_rect, field) = find_rects(body);
    let close_state = state.clone();
    let close_focus = editor_focus.clone();
    let mut count_style = theme::sans(c.text_muted, theme::SMALL + 1.0);
    count_style.align = TextAlign::Right;
    let input_state = state.clone();
    let submit_state = state.clone();
    let cancel_state = state.clone();
    let cancel_focus = editor_focus;
    theme::bordered(card, c.surface, c.border, 6.0, 1.0)
        .shadow(
            ShadowStyle::new(Color::BLACK)
                .alpha(c.shadow_alpha)
                .offset(0.0, 2.0)
                .blur(3.0),
        )
        .key("log-find")
        .event_policy(EventPolicy::INTERACTIVE)
        .on_input(|cx, _| cx.stop_propagation())
        .on_key_down(|cx, _| cx.stop_propagation())
        .child(text(count_rect, format!("{total} lines"), count_style))
        .child(header::button(
            "log-find-close",
            close_rect,
            "close",
            "Close filter",
            false,
            c.text_soft,
            move || {
                set(&close_state, |p| {
                    p.find_open = false;
                    p.find.clear();
                });
                close_focus.focus();
            },
        ))
        .child(
            lgui::prelude::component(field, move |cx, &rect| {
                let id = cx.use_stable_id();
                let focus = cx.focus_handle(id.clone());
                let mounted = focus.clone();
                cx.use_effect((), move || mounted.focus());
                let read: fn(&super::super::state::AppState) -> &InputState =
                    |app| &app.log_panel.find;
                let write: fn(&mut super::super::state::AppState) -> &mut InputState =
                    |app| &mut app.log_panel.find;
                let submit = submit_state.clone();
                let cancel = cancel_state.clone();
                let cancel_focus = cancel_focus.clone();
                input::render_access(
                    rect,
                    id,
                    focus,
                    InputBinding::new(input_state.model(), read, write),
                    AccessInputOptions {
                        label: "Filter output lines",
                        placeholder: "Filter",
                        style: InputStyle {
                            text: theme::mono(theme::c().text, theme::UI_SIZE),
                            placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                            caret: theme::c().text,
                            selection: theme::c().selection,
                        },
                        on_submit: Some(Arc::new(move || {
                            set(&submit, |p| p.follow = false);
                        })),
                        on_cancel: Some(Arc::new(move || {
                            set(&cancel, |p| {
                                p.find_open = false;
                                p.find.clear();
                            });
                            cancel_focus.focus();
                        })),
                        on_blur: None,
                    },
                )
            })
            .key("log-find-input")
            .semantics(Semantics::new(SemanticRole::TextInput).name("Filter output lines")),
        )
}

// ---- Problems ----------------------------------------------------------------
