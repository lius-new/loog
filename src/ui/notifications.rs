//! The attention line and the bell popover; see docs/architecture/notifications.md.
//!
//! Views of plain projections. They hold no state and call back through `Send`, so
//! the application decides what each press does.

use std::sync::Arc;

use lgui::core::{
    CursorIcon, EventPolicy, SemanticAction, SemanticRole, Semantics, UiEventContext,
};
use lgui::prelude::{Color, Element, UiRect, VisualStyle, panel, text};

use super::tabs::{ellipsize_sans, measure_sans};
use crate::domain::notification_center::Severity;
use crate::features::localization::{tr, tr_with};
use crate::ui::popover::{Placement, Popover};
use crate::ui::theme;

/// Height of the attention line.
pub const LINE_H: f32 = 28.0;
/// Room the bell takes at the right end of the status bar.
pub const BELL_W: f32 = 28.0;
const POPOVER_W: f32 = 380.0;
const HEADER_H: f32 = 32.0;
const ROW_H: f32 = 32.0;
const PAD: f32 = 12.0;
const GAP: f32 = 10.0;

const BELL_ICON: &str = "svg-path:24x24:M16,17H7V10.5C7,8 9,6 11.5,6C14,6 16,8 16,10.5M18,16V10.5C18,7.43 15.86,4.86 13,4.18V3.5A1.5,1.5 0 0,0 11.5,2A1.5,1.5 0 0,0 10,3.5V4.18C7.14,4.86 5,7.43 5,10.5V16L3,18V19H20V18M11.5,22A2,2 0 0,0 13.5,20H9.5A2,2 0 0,0 11.5,22Z";

/// What a press on a notification surface asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Dismiss(u64),
    Step(bool),
    Details(u64),
    CloseDetails,
    Run(u64, usize),
    ToggleBell,
    /// A press outside the popover.
    CloseBell,
    Expand(u64),
    Scroll(isize),
    Copy(u64),
}

pub type Send = Arc<dyn Fn(Command) + std::marker::Send + Sync>;

#[derive(Clone, Debug)]
pub struct ActionView {
    pub label: String,
    /// Why it cannot run, when it cannot.
    pub unavailable: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: u64,
    pub severity: Severity,
    pub title: String,
    pub count: u32,
    pub summary: String,
    pub details: String,
    pub source: String,
    pub age: String,
    pub unread: bool,
    pub actions: Vec<ActionView>,
    pub progress: Option<Option<u8>>,
}

#[derive(Clone, Debug)]
pub struct LineFrame {
    pub item: Item,
    /// 1-based place among those needing an answer, and how many there are.
    pub place: (usize, usize),
    pub details_open: bool,
}

#[derive(Clone, Debug)]
pub struct PopoverFrame {
    pub items: Vec<Item>,
    pub expanded: Option<u64>,
    /// Index of the first row shown.
    pub scroll: usize,
}

#[derive(Clone, Debug, Default)]
pub struct BellFrame {
    pub unread: usize,
    pub unread_error: bool,
    pub open: bool,
}

fn glyph(severity: Severity) -> (&'static str, Color) {
    let c = theme::c();
    match severity {
        Severity::Info => ("✦", c.accent),
        Severity::Success => ("✓", c.git.added),
        Severity::Warning => ("▲", c.warning),
        Severity::Error => ("⚠", c.error),
    }
}

fn title_with_count(item: &Item) -> String {
    match item.count {
        0 | 1 => item.title.clone(),
        n if n > 99 => format!("{} ×99+", item.title),
        n => format!("{} ×{n}", item.title),
    }
}

/// A text link: pressing it sends `command`.
fn pressable(
    rect: UiRect,
    send: &Send,
    command: Command,
    name: &str,
    child: lgui::prelude::Text,
) -> Element {
    let send = send.clone();
    panel(rect, VisualStyle::default())
        .semantics(
            Semantics::new(SemanticRole::Button)
                .name(name.to_owned())
                .action(SemanticAction::Click),
        )
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move |_: &mut UiEventContext| send(command.clone()))
        .child(child)
}

/// A text link: pressing it sends `command`.
fn link(rect: UiRect, label: &str, color: Color, send: &Send, command: Command) -> Element {
    pressable(
        rect,
        send,
        command,
        label,
        text(rect, label.to_owned(), theme::sans(color, theme::UI_SIZE)),
    )
}

fn sans_weight(color: Color, size: f32, weight: i32) -> lgui::prelude::TextStyle {
    lgui::prelude::TextStyle::new(color, size, weight)
        .font_families(crate::ui::fonts::SANS_FAMILIES)
}

fn width(label: &str, weight: i32) -> f32 {
    measure_sans(label, theme::UI_SIZE, weight) + 2.0
}

/// The line above the status bar, `bottom` being the status bar's top edge.
pub fn line(window: UiRect, bottom: f32, frame: LineFrame, send: Send) -> Element {
    let c = theme::c();
    let rect = UiRect::new(window.left, bottom - LINE_H, window.right, bottom);
    let item = &frame.item;
    let mut root = panel(rect, VisualStyle::filled(c.surface))
        .semantics(
            Semantics::new(SemanticRole::Alert)
                .name(title_with_count(item))
                .value(item.summary.clone()),
        )
        .key("notification-line")
        .public_id("notification-line")
        .event_policy(EventPolicy::INTERACTIVE)
        .child(crate::ui::components::divider::top(rect));

    // From the right: close, the counter and its arrows, Details, then the actions.
    let mut right = rect.right - PAD;
    let close = UiRect::new(right - 16.0, rect.top, right, rect.bottom);
    root = root.child(pressable(
        close,
        &send,
        Command::Dismiss(item.id),
        tr("Dismiss notification"),
        text(
            close,
            "✕",
            theme::sans(c.text_muted, theme::SMALL).centered(),
        ),
    ));
    right = close.left - GAP;

    let (at, total) = frame.place;
    if total > 1 {
        let label = format!("{at}/{total}");
        let next = UiRect::new(right - 12.0, rect.top, right, rect.bottom);
        let counter_w = width(&label, 400);
        let counter = UiRect::new(
            next.left - 4.0 - counter_w,
            rect.top,
            next.left - 4.0,
            rect.bottom,
        );
        let prev = UiRect::new(
            counter.left - 4.0 - 12.0,
            rect.top,
            counter.left - 4.0,
            rect.bottom,
        );
        let arrow = |r: UiRect, glyph: &'static str, forward: bool| {
            pressable(
                r,
                &send,
                Command::Step(forward),
                if forward {
                    tr("Next notification")
                } else {
                    tr("Previous notification")
                },
                text(
                    r,
                    glyph,
                    theme::sans(c.text_muted, theme::UI_SIZE).centered(),
                ),
            )
        };
        root = root
            .child(arrow(prev, "‹", false))
            .child(text(
                counter,
                label,
                theme::sans(c.text_muted, theme::UI_SIZE),
            ))
            .child(arrow(next, "›", true));
        right = prev.left - GAP;
    }

    let has_details = !item.details.is_empty();
    if has_details {
        let (label, command) = if frame.details_open {
            (tr("Hide"), Command::CloseDetails)
        } else {
            (tr("Details"), Command::Details(item.id))
        };
        let w = width(label, 400);
        let r = UiRect::new(right - w, rect.top, right, rect.bottom);
        root = root.child(link(r, label, c.text_soft, &send, command));
        right = r.left - GAP;
    }
    for (index, action) in item.actions.iter().enumerate().rev() {
        let w = width(&action.label, 400);
        let r = UiRect::new(right - w, rect.top, right, rect.bottom);
        let enabled = action.unavailable.is_none();
        let color = match (enabled, index) {
            (false, _) => c.text_ghost,
            (true, 0) => c.accent,
            _ => c.text_soft,
        };
        root = if enabled {
            root.child(link(
                r,
                &action.label,
                color,
                &send,
                Command::Run(item.id, index),
            ))
        } else {
            root.child(text(
                r,
                action.label.clone(),
                theme::sans(color, theme::UI_SIZE),
            ))
        };
        right = r.left - GAP;
    }

    // Glyph, title, summary take what is left.
    let (mark, mark_color) = glyph(item.severity);
    let glyph_rect = UiRect::new(
        rect.left + PAD,
        rect.top,
        rect.left + PAD + 16.0,
        rect.bottom,
    );
    root = root.child(text(
        glyph_rect,
        mark,
        theme::sans_semibold(mark_color, theme::UI_SIZE).centered(),
    ));
    let left = glyph_rect.right + 6.0;
    let room = (right - left).max(0.0);
    let title = ellipsize_sans(&title_with_count(item), room, theme::UI_SIZE, 600);
    let title_w = measure_sans(&title, theme::UI_SIZE, 600) + 2.0;
    root = root.child(text(
        UiRect::new(left, rect.top, left + title_w, rect.bottom),
        title,
        theme::sans_semibold(c.text_bright, theme::UI_SIZE),
    ));
    let summary_left = left + title_w + GAP;
    if !item.summary.is_empty() && summary_left < right - 24.0 {
        let one_line = item.summary.lines().next().unwrap_or_default();
        let summary = ellipsize_sans(one_line, right - summary_left, theme::UI_SIZE, 400);
        root = root.child(text(
            UiRect::new(summary_left, rect.top, right, rect.bottom),
            summary,
            theme::sans(c.text_muted, theme::UI_SIZE),
        ));
    }
    root
}

/// The bell at the right end of the status bar.
pub fn bell(window: UiRect, frame: BellFrame, send: Send) -> Element {
    let c = theme::c();
    let rect = UiRect::new(
        window.right - BELL_W,
        window.bottom - theme::STATUS_H,
        window.right,
        window.bottom,
    );
    let color = if frame.unread_error {
        c.error
    } else if frame.unread > 0 || frame.open {
        c.accent
    } else {
        c.text_muted
    };
    let icon_rect = theme::icon_rect(UiRect::new(
        rect.left,
        rect.top,
        rect.left + (BELL_W - 6.0),
        rect.bottom,
    ));
    let mut root = panel(rect, VisualStyle::filled(c.sidebar))
        .semantics(
            Semantics::new(SemanticRole::Button)
                .name(tr("Notifications"))
                .value(tr_with(
                    "{count} unread",
                    &[("count", &frame.unread.to_string())],
                ))
                .action(SemanticAction::Click),
        )
        .key("notification-bell")
        .public_id("notification-bell")
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move |_: &mut UiEventContext| send(Command::ToggleBell))
        .child(crate::ui::tabs::icon(
            lgui::core::UiId::new("notification-bell-icon"),
            BELL_ICON,
            icon_rect,
            color,
        ));
    if frame.unread > 0 {
        let label = if frame.unread > 9 {
            "9+".to_owned()
        } else {
            frame.unread.to_string()
        };
        root = root.child(text(
            UiRect::new(
                rect.right - 12.0,
                rect.top + 1.0,
                rect.right - 1.0,
                rect.top + 12.0,
            ),
            label,
            theme::sans_semibold(color, 9.0).centered(),
        ));
    }
    root.child(crate::ui::components::divider::top(rect))
}

/// The history above the bell: one row per notification, one expanded in place.
pub fn popover(window: UiRect, frame: PopoverFrame, send: Send) -> Element {
    let c = theme::c();
    let room = (window.height() - theme::TITLEBAR_H - theme::STATUS_H - 16.0).max(HEADER_H);
    let w = POPOVER_W.min(window.width() - 16.0);

    // Rows from the newest; stop where the height runs out.
    let mut y = HEADER_H;
    let mut shown = 0;
    let mut heights = Vec::new();
    let first = frame.scroll.min(frame.items.len().saturating_sub(1));
    for item in &frame.items[first..] {
        let h = row_height(item, frame.expanded == Some(item.id));
        if y + h > room && shown > 0 {
            break;
        }
        heights.push(h);
        y += h;
        shown += 1;
    }
    let hidden = frame.items.len() - first - shown;
    let footer = if hidden > 0 || first > 0 { 24.0 } else { 0.0 };
    let total = (y + footer).min(room);
    // The card's right edge is 8 from the window's, 4 above the status bar. The bell toggles
    // the popover itself, so a press on it is not a press outside.
    let bar_top = window.bottom - theme::STATUS_H;
    let anchor = UiRect::new(window.right - 8.0 - BELL_W, bar_top, window.right - 8.0, bar_top);
    let bell = UiRect::new(window.right - BELL_W, bar_top, window.right, window.bottom);
    let close = {
        let send = send.clone();
        Arc::new(move || send(Command::CloseBell))
    };
    let wheel = send.clone();
    Popover::new(window, anchor, Placement::ABOVE_END, (w, total), close)
        .padding(0.0)
        // The history sits beside the work: the window under it carries on.
        .modal(false)
        .trigger(bell)
        .render_styled(
            "notification-popover",
            move |rect| popover_rows(rect, &c, &frame, &send, (first, &heights, hidden, footer)),
            move |card| {
                card.shadow(
                    lgui::prelude::ShadowStyle::new(Color::BLACK)
                        .alpha(c.shadow_alpha)
                        .offset(0.0, 4.0)
                        .blur(12.0),
                )
                .semantics(Semantics::new(SemanticRole::Group).name(tr("Notifications")))
                .public_id("notification-popover")
                .z_index(90)
                .on_wheel(move |cx, delta| {
                    let rows = match delta.unit {
                        lgui::core::WheelUnit::Lines => delta.y.round() as isize,
                        lgui::core::WheelUnit::Pixels => (delta.y / ROW_H).round() as isize,
                    };
                    if rows != 0 {
                        wheel(Command::Scroll(-rows));
                    }
                    cx.stop_propagation();
                })
            },
        )
}

/// What the card holds: the header with its close mark, the rows from `first` and the note
/// about those out of sight. `shown` is the first row, the height of each row drawn, how many
/// rows are out of sight and the height of the note.
fn popover_rows(
    rect: UiRect,
    c: &theme::Palette,
    frame: &PopoverFrame,
    send: &Send,
    shown: (usize, &[f32], usize, f32),
) -> Vec<Element> {
    let (first, heights, hidden, footer) = shown;
    let mut root: Vec<Element> = Vec::new();
    let header = UiRect::new(
        rect.left + PAD,
        rect.top,
        rect.right - PAD,
        rect.top + HEADER_H,
    );
    root.push(
        text(
            header,
            tr("Notifications"),
            theme::sans_semibold(c.text_bright, theme::UI_SIZE),
        )
        .into(),
    );
    let close = UiRect::new(
        rect.right - PAD - 16.0,
        rect.top,
        rect.right - PAD,
        rect.top + HEADER_H,
    );
    root.push(pressable(
        close,
        send,
        Command::ToggleBell,
        tr("Close notifications"),
        text(
            close,
            "✕",
            theme::sans(c.text_muted, theme::SMALL).centered(),
        ),
    ));

    let mut top = rect.top + HEADER_H;
    for (item, h) in frame.items[first..].iter().zip(heights) {
        let row = UiRect::new(rect.left, top, rect.right, top + h);
        root.push(row_view(row, item, frame.expanded == Some(item.id), send));
        top += h;
    }
    if hidden > 0 || first > 0 {
        let note = match (first, hidden) {
            (0, h) => format!("{h} older below"),
            (f, 0) => format!("{f} newer above"),
            (f, h) => format!("{f} newer above · {h} older below"),
        };
        root.push(
            text(
                UiRect::new(rect.left + PAD, top, rect.right - PAD, top + footer),
                note,
                theme::sans(c.text_dim, theme::SMALL),
            )
            .into(),
        );
    }
    root
}

const DETAIL_LINES: usize = 6;
const LINE_STEP: f32 = 16.0;

fn detail_lines(item: &Item) -> Vec<&str> {
    item.details.lines().take(DETAIL_LINES).collect()
}

fn row_height(item: &Item, expanded: bool) -> f32 {
    if !expanded {
        return ROW_H;
    }
    let mut h = ROW_H;
    if !item.summary.is_empty() {
        h += LINE_STEP + 2.0;
    }
    if item.progress.is_some() {
        h += 10.0;
    }
    let lines = detail_lines(item).len();
    if lines > 0 {
        h += lines as f32 * LINE_STEP + 10.0;
    }
    h + 30.0
}

fn row_view(row: UiRect, item: &Item, expanded: bool, send: &Send) -> Element {
    let c = theme::c();
    let head = UiRect::new(row.left, row.top, row.right, row.top + ROW_H);
    let mut view =
        panel(row, VisualStyle::default()).child(crate::ui::components::divider::top(row));
    let (mark, mark_color) = glyph(item.severity);
    let age = format!("{} · {}", item.source, item.age);
    let age_w = width(&age, 400);
    let title_color = if item.unread {
        c.text_bright
    } else {
        c.text_soft
    };
    let weight = if item.unread { 600 } else { 400 };
    let title_room = (head.width() - PAD * 2.0 - 16.0 - 6.0 - age_w - GAP).max(0.0);
    let title = ellipsize_sans(&title_with_count(item), title_room, theme::UI_SIZE, weight);
    view = view
        .child(
            panel(head, VisualStyle::default())
                .semantics(
                    Semantics::new(SemanticRole::Button)
                        .name(item.title.clone())
                        .value(if expanded { "expanded" } else { "collapsed" })
                        .action(SemanticAction::Click),
                )
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click({
                    let (send, id) = (send.clone(), item.id);
                    move |_: &mut UiEventContext| send(Command::Expand(id))
                }),
        )
        .child(text(
            UiRect::new(
                head.left + PAD,
                head.top,
                head.left + PAD + 16.0,
                head.bottom,
            ),
            mark,
            theme::sans_semibold(mark_color, theme::UI_SIZE).centered(),
        ))
        .child(text(
            UiRect::new(
                head.left + PAD + 22.0,
                head.top,
                head.right - PAD - age_w - GAP,
                head.bottom,
            ),
            title,
            sans_weight(title_color, theme::UI_SIZE, weight),
        ))
        .child(text(
            UiRect::new(
                head.right - PAD - age_w,
                head.top,
                head.right - PAD,
                head.bottom,
            ),
            age,
            theme::sans(c.text_dim, theme::SMALL),
        ));
    if !expanded {
        return view;
    }

    let left = row.left + PAD + 22.0;
    let inner_right = row.right - PAD;
    let mut y = head.bottom;
    if !item.summary.is_empty() {
        let summary = ellipsize_sans(
            item.summary.lines().next().unwrap_or_default(),
            inner_right - left,
            theme::UI_SIZE,
            400,
        );
        view = view.child(text(
            UiRect::new(left, y, inner_right, y + LINE_STEP),
            summary,
            theme::sans(c.text_muted, theme::UI_SIZE),
        ));
        y += LINE_STEP + 2.0;
    }
    if let Some(progress) = item.progress {
        let bar = UiRect::new(left, y + 2.0, inner_right, y + 5.0);
        view = view.child(panel(bar, VisualStyle::filled(c.border).radius(1.5)));
        if let Some(percent) = progress {
            let fill = UiRect::new(
                bar.left,
                bar.top,
                bar.left + bar.width() * f32::from(percent.min(100)) / 100.0,
                bar.bottom,
            );
            view = view.child(panel(fill, VisualStyle::filled(c.accent).radius(1.5)));
        }
        y += 10.0;
    }
    let lines = detail_lines(item);
    if !lines.is_empty() {
        let block = UiRect::new(
            left,
            y,
            inner_right,
            y + lines.len() as f32 * LINE_STEP + 6.0,
        );
        view = view.child(panel(block, VisualStyle::filled(c.bg).radius(4.0)));
        for (n, line) in lines.iter().enumerate() {
            let top = block.top + 3.0 + n as f32 * LINE_STEP;
            view = view.child(text(
                UiRect::new(block.left + 6.0, top, block.right - 6.0, top + LINE_STEP),
                crate::ui::tabs::ellipsize(line, block.width() - 12.0, theme::SMALL, 400),
                theme::mono(c.text_soft, theme::SMALL),
            ));
        }
        y = block.bottom + 4.0;
    }

    // Actions, then Dismiss, as text links.
    let mut x = left;
    let bottom = row.bottom;
    let strip = |x0: f32, w: f32| UiRect::new(x0, bottom - 30.0, x0 + w, bottom - 4.0);
    let _ = y;
    for (index, action) in item.actions.iter().enumerate() {
        let w = width(&action.label, 400);
        let r = strip(x, w);
        let enabled = action.unavailable.is_none();
        view = if enabled {
            view.child(link(
                r,
                &action.label,
                if index == 0 { c.accent } else { c.text_soft },
                send,
                Command::Run(item.id, index),
            ))
        } else {
            view.child(text(
                r,
                action.label.clone(),
                theme::sans(c.text_ghost, theme::UI_SIZE),
            ))
        };
        x += w + GAP;
    }
    if !item.details.is_empty() {
        let w = width(tr("Copy"), 400);
        view = view.child(link(
            strip(x, w),
            tr("Copy"),
            c.text_soft,
            send,
            Command::Copy(item.id),
        ));
    }
    let w = width(tr("Dismiss"), 400);
    view.child(link(
        strip(inner_right - w, w),
        tr("Dismiss"),
        c.text_muted,
        send,
        Command::Dismiss(item.id),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(count: u32) -> Item {
        Item {
            id: 1,
            severity: Severity::Error,
            title: "Pull failed".into(),
            count,
            summary: String::new(),
            details: String::new(),
            source: "Git".into(),
            age: "now".into(),
            unread: true,
            actions: Vec::new(),
            progress: None,
        }
    }

    #[test]
    fn the_count_shows_after_the_title_and_caps() {
        assert_eq!(title_with_count(&item(1)), "Pull failed");
        assert_eq!(title_with_count(&item(7)), "Pull failed ×7");
        assert_eq!(title_with_count(&item(250)), "Pull failed ×99+");
    }

    #[test]
    fn a_collapsed_row_is_one_row_high_and_an_expanded_one_holds_its_parts() {
        let mut it = item(1);
        assert_eq!(row_height(&it, false), ROW_H);
        assert_eq!(row_height(&it, true), ROW_H + 30.0);
        it.details = "a\nb".into();
        it.summary = "s".into();
        assert!(row_height(&it, true) > row_height(&item(1), true));
        it.details = "x\n".repeat(50);
        assert_eq!(detail_lines(&it).len(), DETAIL_LINES);
    }
}
