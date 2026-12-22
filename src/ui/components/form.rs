//! Form controls. Each is drawn from the value its caller holds and reports
//! what the person chose.

use lgui::core::{KeyState, LogicalKey, NamedKey, SemanticRole, Semantics, UiElement};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};
use lgui::widgets::{SelectStyle, SliderStyle};

use super::button::{self, Kind};
use super::keys::{self, Axis};
use super::kit::*;
use super::toggle;
use crate::ui::theme;

/// A button that stays pressed.
pub(crate) fn toggle_button(
    rect: UiRect,
    label: &'static str,
    pressed: bool,
    change: On<bool>,
) -> Element {
    button::text(rect, label, Kind::Quiet)
        .active(pressed)
        .on_click(move |_| change(!pressed))
}

/// Buttons of which one is on; arrows move the choice.
pub(crate) fn toggle_group(
    rect: UiRect,
    name: &str,
    labels: &[&'static str],
    chosen: usize,
    choose: On<usize>,
) -> Element {
    let len = labels.len();
    let width = rect.width() / len.max(1) as f32;
    let keyed = choose.clone();
    let mut group = region(rect, SemanticRole::Group, name).on_key_down(move |cx, event| {
        if let Some(next) = keys::step(&event, Axis::Horizontal, chosen, len) {
            keyed(next);
            cx.stop_propagation();
        }
    });
    for (index, label) in labels.iter().enumerate() {
        let left = rect.left + width * index as f32;
        let choose = choose.clone();
        group = group.child(
            button::text(
                UiRect::new(left, rect.top, left + width, rect.bottom),
                *label,
                Kind::Quiet,
            )
            .active(index == chosen)
            .on_click(move |_| choose(index)),
        );
    }
    group
}

/// Actions joined into one outlined strip.
pub(crate) fn button_group(
    rect: UiRect,
    name: &str,
    labels: &[&'static str],
    run: On<usize>,
) -> Element {
    let width = rect.width() / labels.len().max(1) as f32;
    let mut group = region(rect, SemanticRole::Group, name);
    for (index, label) in labels.iter().enumerate() {
        let left = rect.left + width * index as f32;
        let run = run.clone();
        // Neighbours overlap by their border, so the line between them is one wide.
        let slot = UiRect::new(
            left,
            rect.top,
            (left + width + 1.0).min(rect.right),
            rect.bottom,
        );
        group = group.child(
            button::text(slot, *label, Kind::Secondary)
                .square()
                .on_click(move |_| run(index)),
        );
    }
    group
}

/// One choice of several, listed; arrows move it.
pub(crate) fn radio_group(
    rect: UiRect,
    name: &str,
    labels: &[&'static str],
    chosen: usize,
    choose: On<usize>,
) -> Element {
    let len = labels.len();
    let keyed = choose.clone();
    let mut group = region(rect, SemanticRole::Group, name).on_key_down(move |cx, event| {
        if let Some(next) = keys::step(&event, Axis::Vertical, chosen, len) {
            keyed(next);
            cx.stop_propagation();
        }
    });
    for (index, label) in labels.iter().enumerate() {
        let top = rect.top + ROW * index as f32;
        let row = UiRect::new(rect.left, top, rect.right, top + ROW);
        let mark = UiRect::new(row.left, row.top + 2.0, row.left + 22.0, row.bottom - 2.0);
        let choose = choose.clone();
        group = group.child(hit(
            panel(row, VisualStyle::default())
                .child(toggle::radio(mark, index == chosen, *label))
                .child(label_text(
                    UiRect::new(row.left + 26.0, row.top + 4.0, row.right, row.bottom),
                    *label,
                )),
            move |_| choose(index),
        ));
    }
    group
}

/// The frame of a field with something before or after the text. The caller
/// puts its input into the returned rect.
pub(crate) fn input_group(
    rect: UiRect,
    prefix: Option<&str>,
    suffix: Option<&str>,
    field: impl FnOnce(UiRect) -> Element,
) -> Element {
    let c = theme::c();
    let width = |text: &str| crate::ui::tabs::measure(text, theme::SMALL + 1.0, 400) + 12.0;
    let left = rect.left + prefix.map_or(0.0, width);
    let right = rect.right - suffix.map_or(0.0, width);
    let mut group = theme::bordered(rect, c.bg, c.border, RADIUS, 1.0);
    if let Some(prefix) = prefix {
        group = group.child(muted_text(
            UiRect::new(rect.left + 8.0, rect.top + 5.0, left, rect.bottom),
            prefix,
        ));
    }
    if let Some(suffix) = suffix {
        group = group.child(muted_text(
            UiRect::new(right + 4.0, rect.top + 5.0, rect.right, rect.bottom),
            suffix,
        ));
    }
    group.child(field(UiRect::new(
        left,
        rect.top + 1.0,
        right,
        rect.bottom - 1.0,
    )))
}

/// The name of a control.
pub(crate) fn label(rect: UiRect, value: &str, required: bool) -> Element {
    let shown = if required {
        format!("{value} *")
    } else {
        value.to_owned()
    };
    text(
        rect,
        shown,
        theme::sans_semibold(theme::c().text_soft, theme::UI_SIZE),
    )
    .into()
}

/// A label, a control and what is wrong with it or what it is for. The control
/// is placed in the returned rect.
pub(crate) fn field(
    rect: UiRect,
    name: &str,
    help: &str,
    error: Option<&str>,
    control: impl FnOnce(UiRect) -> Element,
) -> Element {
    let slot = UiRect::new(rect.left, rect.top + 20.0, rect.right, rect.top + 48.0);
    let below = UiRect::new(rect.left, slot.bottom + 4.0, rect.right, slot.bottom + 20.0);
    let note: Element = match error {
        Some(error) => text(
            below,
            error.to_owned(),
            theme::sans(theme::c().error_text, theme::SMALL + 1.0),
        )
        .into(),
        None => muted_text(below, help),
    };
    region(rect, SemanticRole::Group, name)
        .child(label(
            UiRect::new(rect.left, rect.top, rect.right, rect.top + 16.0),
            name,
            false,
        ))
        .child(control(slot))
        .child(note)
}

/// A choice without a list of its own: a click or the arrows step through the
/// options. For a few short ones where a popup would be in the way.
pub(crate) fn native_select(
    rect: UiRect,
    name: &str,
    options: &[&'static str],
    chosen: usize,
    choose: On<usize>,
) -> Element {
    let c = theme::c();
    let len = options.len();
    let shown = options.get(chosen).copied().unwrap_or_default();
    let mut semantics = Semantics::new(SemanticRole::ComboBox).name(name.to_owned());
    semantics.value = Some(shown.to_owned());
    let keyed = choose.clone();
    let face = theme::bordered(rect, c.surface, c.border, RADIUS, 1.0)
        .semantics(semantics)
        .child(label_text(
            UiRect::new(
                rect.left + 8.0,
                rect.top + 6.0,
                rect.right - 22.0,
                rect.bottom,
            ),
            shown,
        ))
        .child(icon(
            UiRect::new(
                rect.right - 20.0,
                rect.top + 6.0,
                rect.right - 6.0,
                rect.bottom - 6.0,
            ),
            "chevron-down",
            c.text_dim,
        ))
        .on_key_down(move |cx, event| {
            if let Some(next) = keys::step(&event, Axis::Vertical, chosen, len) {
                keyed(next);
                cx.prevent_default();
            }
        });
    hit(face, move |_| {
        if len > 0 {
            choose((chosen + 1) % len);
        }
    })
}

/// A closed list of options that opens over the window.
pub(crate) fn select(
    rect: UiRect,
    options: &[&'static str],
    chosen: usize,
    choose: On<usize>,
) -> Element {
    let c = theme::c();
    let style = SelectStyle {
        control_fill: c.surface,
        control_hover_fill: c.active_line,
        menu_fill: c.surface,
        option_hover_fill: c.active_line,
        selected_fill: c.selection,
        border: c.border,
        open_border: c.accent,
        text: c.text_soft,
        selected_text: c.text_bright,
        icon: c.text_dim,
        active_icon: c.accent,
        swatch_border: c.border,
        radius: RADIUS,
    };
    lgui::widgets::select(rect, chosen, options.iter().copied(), move |index| {
        choose(index)
    })
    .style(style)
    .into()
}

/// A field that narrows a list while the person types. `field` is the caller's
/// input; `matches` is what its text leaves.
pub(crate) fn combobox(
    rect: UiRect,
    name: &str,
    field: impl FnOnce(UiRect) -> Element,
    matches: &[&str],
    highlighted: usize,
    open: bool,
    highlight: On<usize>,
    choose: On<usize>,
) -> Element {
    let len = matches.len();
    let mut semantics = Semantics::new(SemanticRole::ComboBox).name(name.to_owned());
    semantics.state.expanded = Some(open);
    let (move_to, accept) = (highlight.clone(), choose.clone());
    let slot = UiRect::new(rect.left, rect.top, rect.right, rect.top + 28.0);
    let mut root = panel(rect, VisualStyle::default())
        .semantics(semantics)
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
        .child(input_group(slot, None, None, field));
    if !open {
        return root;
    }
    let card = UiRect::new(
        rect.left,
        slot.bottom + 4.0,
        rect.right,
        slot.bottom + 12.0 + ROW * len.max(1) as f32,
    );
    let mut list = super::menu::surface(card);
    if matches.is_empty() {
        list = list.child(super::display::empty(
            UiRect::new(card.left + 10.0, card.top + 8.0, card.right, card.bottom),
            "No matches",
        ));
    }
    for (index, option) in matches.iter().enumerate() {
        let top = card.top + 4.0 + ROW * index as f32;
        let (over, choose) = (highlight.clone(), choose.clone());
        list = list.child(
            super::menu::row(UiRect::new(card.left, top, card.right, top + ROW), *option)
                .highlighted(index == highlighted)
                .build()
                .on_pointer_move(move |_, _| over(index))
                .on_click(move || choose(index)),
        );
    }
    root = root.child(list);
    root
}

/// A value on a line, dragged or stepped with the arrows.
pub(crate) fn slider(
    rect: UiRect,
    name: &str,
    value: f64,
    range: (f64, f64),
    change: On<f64>,
) -> Element {
    let c = theme::c();
    let style = SliderStyle {
        track: c.border,
        active_track: c.accent,
        thumb: c.accent,
        thumb_border: c.surface,
        value_text: c.text_dim,
        track_height: 4.0,
        thumb_size: 12.0,
        disabled_alpha: 0x60,
    };
    let control: Element =
        lgui::widgets::slider(rect, value, range.0..=range.1, move |value| change(value))
            .style(style)
            .into();
    region(rect, SemanticRole::Group, name).child(control)
}

/// The boxes of a one-time code. Digits fill it and Backspace empties it.
pub(crate) fn input_otp(
    rect: UiRect,
    name: &str,
    value: &str,
    length: usize,
    change: On<String>,
) -> Element {
    let c = theme::c();
    let typed = value.to_owned();
    let side = rect.height();
    let mut semantics = Semantics::new(SemanticRole::TextInput).name(name.to_owned());
    semantics.value = Some(typed.clone());
    let current = typed.clone();
    let mut root = panel(rect, VisualStyle::default())
        .semantics(semantics)
        .event_policy(lgui::core::EventPolicy::INTERACTIVE)
        .on_key_down(move |cx, event| {
            if event.state != KeyState::Down {
                return;
            }
            let mut next = current.clone();
            match &event.key {
                LogicalKey::Character(key)
                    if key.chars().all(|c| c.is_ascii_digit()) && next.len() < length =>
                {
                    next.push_str(key);
                }
                LogicalKey::Named(NamedKey::Backspace) => {
                    next.pop();
                }
                _ => return,
            }
            change(next);
            cx.prevent_default();
            cx.stop_propagation();
        });
    for index in 0..length {
        let left = rect.left + (side + 6.0) * index as f32;
        let slot = UiRect::new(left, rect.top, left + side, rect.bottom);
        let ring = if index == typed.chars().count() {
            c.accent
        } else {
            c.border
        };
        let digit = typed
            .chars()
            .nth(index)
            .map(String::from)
            .unwrap_or_default();
        root = root.child(theme::bordered(slot, c.bg, ring, RADIUS, 1.0).child(text(
            UiRect::new(slot.left, slot.top + 6.0, slot.right, slot.bottom),
            digit,
            centered(theme::mono(c.text, 14.0)),
        )));
    }
    root
}

/// A day of the Gregorian calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl std::fmt::Display for Date {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

pub(crate) fn days_in(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The day of the week, Monday being 0 (Sakamoto's method).
pub(crate) fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const SHIFT: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let year = if month < 3 { year - 1 } else { year };
    let sunday_first = (year + year / 4 - year / 100
        + year / 400
        + SHIFT[(month.clamp(1, 12) - 1) as usize]
        + day as i32)
        .rem_euclid(7);
    ((sunday_first + 6) % 7) as u32
}

fn shifted(year: i32, month: u32, by: i32) -> (i32, u32) {
    let months = year * 12 + month as i32 - 1 + by;
    (months.div_euclid(12), months.rem_euclid(12) as u32 + 1)
}

/// One month of days. `view` is the month shown; `show` moves it.
pub(crate) fn calendar(
    rect: UiRect,
    view: (i32, u32),
    chosen: Option<Date>,
    show: On<(i32, u32)>,
    choose: On<Date>,
) -> Element {
    let c = theme::c();
    let (year, month) = view;
    let cell = rect.width() / 7.0;
    let mut root = region(rect, SemanticRole::Table, format!("{year:04}-{month:02}"));
    for (step, key, name, left) in [
        (-1, "chevron-left", "Previous month", rect.left),
        (1, "chevron-right", "Next month", rect.right - 22.0),
    ] {
        let show = show.clone();
        root = root.child(
            button::icon(
                format!("calendar-{name}-{:.0}-{:.0}", rect.left, rect.top),
                UiRect::new(left, rect.top, left + 22.0, rect.top + 22.0),
                key,
                name,
            )
            .on_click(move |_| show(shifted(year, month, step))),
        );
    }
    root = root.child(text(
        UiRect::new(rect.left, rect.top + 4.0, rect.right, rect.top + 22.0),
        format!("{year:04}-{month:02}"),
        centered(theme::sans_semibold(c.text, theme::UI_SIZE)),
    ));
    let head = rect.top + 28.0;
    for (index, day) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
        .iter()
        .enumerate()
    {
        let left = rect.left + cell * index as f32;
        root = root.child(text(
            UiRect::new(left, head, left + cell, head + 16.0),
            *day,
            centered(theme::mono(c.text_dim, theme::SMALL)),
        ));
    }
    let first = weekday(year, month, 1);
    for day in 1..=days_in(year, month) {
        let at = first + day - 1;
        let left = rect.left + cell * (at % 7) as f32;
        let top = head + 18.0 + 20.0 * (at / 7) as f32;
        let slot = UiRect::new(left + 1.0, top, left + cell - 1.0, top + 19.0);
        let date = Date { year, month, day };
        let on = chosen == Some(date);
        let fill = if on {
            VisualStyle::filled(c.accent).radius(RADIUS)
        } else {
            VisualStyle::default()
        };
        let ink = if on { c.on_accent } else { c.text_soft };
        let choose = choose.clone();
        let mut semantics = Semantics::new(SemanticRole::Cell).name(date.to_string());
        semantics.state.selected = on;
        root = root.child(hit(
            Element::new(move |cx| UiElement::panel(cx.id, slot, fill).children(cx.children))
                .semantics(semantics)
                .child(text(
                    UiRect::new(slot.left, slot.top + 3.0, slot.right, slot.bottom),
                    day.to_string(),
                    centered(theme::mono(ink, theme::SMALL + 1.0)),
                )),
            move |_| choose(date),
        ));
    }
    root
}

/// A button showing the date, with a calendar under it while open.
#[allow(clippy::too_many_arguments)]
pub(crate) fn date_picker(
    rect: UiRect,
    view: (i32, u32),
    chosen: Option<Date>,
    open: bool,
    toggle_open: On<bool>,
    show: On<(i32, u32)>,
    choose: On<Date>,
) -> Element {
    let c = theme::c();
    let shown = chosen.map_or_else(|| "Pick a date".to_owned(), |date| date.to_string());
    let trigger = UiRect::new(rect.left, rect.top, rect.right, rect.top + 28.0);
    let mut semantics = Semantics::new(SemanticRole::Button).name(shown.clone());
    semantics.state.expanded = Some(open);
    let mut root = panel(rect, VisualStyle::default()).child(hit(
        theme::bordered(trigger, c.surface, c.border, RADIUS, 1.0)
            .semantics(semantics)
            .child(label_text(
                UiRect::new(
                    trigger.left + 8.0,
                    trigger.top + 6.0,
                    trigger.right,
                    trigger.bottom,
                ),
                shown,
            )),
        move |_| toggle_open(!open),
    ));
    if open {
        let card = UiRect::new(
            rect.left,
            trigger.bottom + 4.0,
            rect.right,
            trigger.bottom + 178.0,
        );
        root = root.child(super::menu::surface(card).child(calendar(
            card.inflate(-8.0, -8.0),
            view,
            chosen,
            show,
            choose,
        )));
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_have_their_days_and_start_on_the_right_weekday() {
        assert_eq!(
            (days_in(2024, 2), days_in(1900, 2), days_in(2000, 2)),
            (29, 28, 29)
        );
        // 2026-12-01 is a Tuesday, 2000-01-01 a Saturday.
        assert_eq!(weekday(2026, 12, 1), 1);
        assert_eq!(weekday(2000, 1, 1), 5);
        assert_eq!(shifted(2026, 12, 1), (2027, 1));
        assert_eq!(shifted(2026, 1, -1), (2025, 12));
    }
}
