//! The references panel: where a symbol is used, grouped by file. It is the
//! list popup's panel mode with a header like the hover card's (a kind chip, the
//! symbol, the word for what the card lists), a filter row, rows that show the
//! line and its code with the symbol marked, and the bar of keys the completion
//! list has. It closes with Escape or a press in the code, so it has no button.
use super::chrome::{self, FOOTER_H};
use super::popup::{Event, ROW_H, Sender, View, chip_tint};
use super::view::card_origin;
use crate::features::localization::tr;
use crate::ui::palette::mix;
use crate::ui::{tabs, theme};
use lgui::core::{CursorIcon, EventPolicy, UiEventContext, UiId, WheelUnit, clip};
use lgui::prelude::{Color, Element, TextAlign, UiRect, VisualStyle, panel, text};

const HEAD_H: f32 = 34.0;
const FIELD_H: f32 = 34.0;
const PAD: f32 = 4.0;
const MAX_W: f32 = 760.0;
/// Everything in the card that is not a row, for sizing the list.
pub(crate) const CHROME_H: f32 = HEAD_H + FIELD_H + FOOTER_H + 2.0 * PAD;
/// The right edge of the line numbers, and where the code starts, from a row's left.
const LINE_RIGHT: f32 = 46.0;
const CODE_LEFT: f32 = 58.0;
const SUB_SIZE: f32 = 11.0;
const TITLE_SIZE: f32 = 13.0;

/// What the references panel shows besides its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Info {
    /// The count in the key bar.
    pub note: String,
    /// What the panel lists, in capitals, at the right of the header.
    pub heading: &'static str,
    /// Whether typed keys go to the filter; it shows a caret then.
    pub focused: bool,
}

/// Whether `badge` marks a file heading rather than a reference.
fn is_group(badge: &str) -> bool {
    matches!(badge, "▾" | "▸")
}

/// Where `label` ends its folders and starts its file name.
fn split_path(label: &str) -> (&str, &str) {
    match label.rfind('/') {
        Some(at) => (&label[..at], &label[at + 1..]),
        None => ("", label),
    }
}

/// The characters of `label` that belong to `symbol`, one flag per character.
fn symbol_flags(label: &str, symbol: &str) -> Vec<bool> {
    let mut flags = vec![false; label.chars().count()];
    if symbol.is_empty() {
        return flags;
    }
    for (start, found) in label.match_indices(symbol) {
        let first = label[..start].chars().count();
        for flag in flags.iter_mut().skip(first).take(found.chars().count()) {
            *flag = true;
        }
    }
    flags
}

/// Pieces of `label` that share how they are drawn: part of the symbol, and part
/// of what the filter matched.
fn runs(label: &str, symbol: &str, matches: &[usize]) -> Vec<(String, bool, bool)> {
    let in_symbol = symbol_flags(label, symbol);
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    for (at, ch) in label.chars().enumerate() {
        let key = (in_symbol[at], matches.contains(&at));
        match out.last_mut() {
            Some((piece, s, m)) if (*s, *m) == key => piece.push(ch),
            _ => out.push((ch.to_string(), key.0, key.1)),
        }
    }
    out
}

fn rule(card: UiRect, y: f32) -> Element {
    crate::ui::components::divider::top(UiRect::new(
        card.left + 1.0,
        y,
        card.right - 1.0,
        y + 1.0,
    ))
}

/// Draws the panel where the hover card it came from was, at `anchor`; without
/// an anchor (the word is off screen) it sits at the bottom of `area`.
pub(crate) fn render(
    view: &View,
    anchor: Option<UiRect>,
    area: UiRect,
    send: Sender,
) -> (UiRect, Element) {
    let c = theme::c();
    let width = (area.width() - 8.0).clamp(0.0, MAX_W);
    let shown = view.rows.len().min(view.visible).max(1);
    let height = (CHROME_H + shown as f32 * ROW_H).min(
        (area.height() * 0.45)
            .max(90.0)
            .min((area.height() - 8.0).max(0.0)),
    );
    let (left, top) = match anchor {
        Some(anchor) => card_origin(anchor, area, width, height),
        None => (
            area.left + ((area.width() - width) / 2.0).max(4.0),
            area.bottom - height - 4.0,
        ),
    };
    let card = UiRect::new(left, top, left + width, top + height);
    let policy = EventPolicy {
        focus: false,
        ..EventPolicy::INTERACTIVE
    };
    let mut body = references_surface(card, &send, policy);

    // The header: the same parts as the hover card's.
    body = references_header(body, view, card);
    let symbol = view.title.clone().unwrap_or_default();

    // The filter row.
    let field_top = top + HEAD_H;
    body = references_filter(body, view, card, &send, policy);

    // The rows.
    let list = UiRect::new(
        left + PAD,
        field_top + FIELD_H + PAD,
        left + width - PAD,
        card.bottom - FOOTER_H - PAD,
    );
    if view.rows.is_empty() {
        body = body.child(text(
            UiRect::new(list.left + 8.0, list.top, list.right, list.top + ROW_H),
            view.empty.clone(),
            theme::sans(c.text_muted, theme::UI_SIZE),
        ));
    }
    let mut rows = clip(list, 0.0, 0.0);
    rows = reference_rows(rows, view, list, &symbol, &send, policy);
    body = body.child(rows);

    body = references_footer(body, card, view);
    (card, body)
}

/// The card; the wheel scrolls and a press gives the keys back to the filter.
fn references_surface(card: UiRect, send: &Sender, policy: EventPolicy) -> Element {
    let wheel = send.clone();

    chrome::surface(card)
        .key("language-popup")
        .event_policy(policy)
        .on_wheel(move |cx, delta| {
            let rows = match delta.unit {
                WheelUnit::Lines => delta.y.round() as isize,
                WheelUnit::Pixels => (delta.y / ROW_H).round() as isize,
            };
            if rows != 0 {
                wheel(Event::Scroll(-rows));
            }
            cx.stop_propagation();
        })
        .on_pointer_down_with_button({
            // A press anywhere on the card gives the keys back to the filter.
            let focus = send.clone();
            move |cx, _, _| {
                cx.stop_propagation();
                focus(Event::Focus);
            }
        })
}

/// The header: the same parts as the hover card's.
fn references_header(mut body: Element, view: &View, card: UiRect) -> Element {
    let c = theme::c();
    let (left, top) = (card.left, card.top);
    let tint = chip_tint("");
    let chip = UiRect::new(left + 12.0, top + 7.0, left + 40.0, top + 27.0);
    let mut chip_style = theme::mono(tint, theme::SMALL);
    chip_style.align = TextAlign::Center;
    body = body.child(
        theme::bordered(
            chip,
            mix(c.surface, tint, 0.16),
            mix(c.surface, tint, 0.5),
            5.0,
            1.0,
        )
        .child(text(chip, "ref", chip_style)),
    );
    let symbol = view.title.clone().unwrap_or_default();
    body = body.child(text(
        UiRect::new(
            chip.right + 10.0,
            top + 1.0,
            card.right - 120.0,
            top + HEAD_H,
        ),
        if symbol.is_empty() {
            tr("References").to_owned()
        } else {
            symbol.clone()
        },
        theme::sans_semibold(c.text_bright, TITLE_SIZE),
    ));
    let mut kind = theme::sans(c.text_faint, theme::SMALL);
    kind.align = TextAlign::Right;
    body = body.child(text(
        UiRect::new(
            card.right - 112.0,
            top + 1.0,
            card.right - 12.0,
            top + HEAD_H,
        ),
        view.references.as_ref().map_or("", |info| info.heading),
        kind,
    ));
    body = body.child(rule(card, top + HEAD_H - 1.0));
    body
}

/// The filter row.
fn references_filter(
    mut body: Element,
    view: &View,
    card: UiRect,
    send: &Sender,
    policy: EventPolicy,
) -> Element {
    let c = theme::c();
    let left = card.left;
    let field_top = card.top + HEAD_H;
    let field = UiRect::new(
        card.left + 1.0,
        field_top,
        card.right - 1.0,
        field_top + FIELD_H,
    );
    let search = UiRect::new(
        left + 12.0,
        field_top + (FIELD_H - 14.0) / 2.0,
        left + 26.0,
        field_top + (FIELD_H + 14.0) / 2.0,
    );
    let query = view.query.clone().unwrap_or_default();
    let focused = view.references.as_ref().is_some_and(|info| info.focused);
    body = body.child(
        panel(field, VisualStyle::default())
            .event_policy(policy)
            .on_pointer_down({
                let focus = send.clone();
                move |cx, _| {
                    cx.stop_propagation();
                    focus(Event::Focus);
                }
            })
            .child(tabs::icon(
                UiId::new("references.search"),
                "search",
                search,
                c.text_dim,
            ))
            .child(super::field::render(
                UiRect::new(
                    left + 34.0,
                    field_top,
                    card.right - 12.0,
                    field_top + FIELD_H - 1.0,
                ),
                &query,
                tr("Filter references"),
                &view.field,
                focused,
            )),
    );
    body = body.child(rule(card, field_top + FIELD_H - 1.0));
    body
}

/// The visible rows: file headings and the references under them.
fn reference_rows(
    mut rows: Element,
    view: &View,
    list: UiRect,
    symbol: &str,
    send: &Sender,
    policy: EventPolicy,
) -> Element {
    let c = theme::c();
    for (n, row) in view
        .rows
        .iter()
        .enumerate()
        .skip(view.scroll)
        .take(view.visible)
    {
        let r = UiRect::new(
            list.left,
            list.top + (n - view.scroll) as f32 * ROW_H,
            list.right,
            list.top + (n - view.scroll + 1) as f32 * ROW_H,
        );
        let hover = send.clone();
        let pick = send.clone();
        let selected = n == view.selected;
        let style = if selected {
            VisualStyle::filled(c.selection).radius(5.0)
        } else {
            VisualStyle::default()
        };
        let mut item = panel(r, style)
            .event_policy(policy)
            .cursor(CursorIcon::Pointer)
            .on_pointer_move(move |_, _| hover(Event::Hover(n)))
            .on_click(move |cx: &mut UiEventContext| {
                pick(Event::Pick(n));
                cx.stop_propagation();
            });
        if selected {
            item = item.child(panel(
                UiRect::new(r.left + 1.0, r.top + 6.0, r.left + 3.0, r.bottom - 6.0),
                VisualStyle::filled(c.accent).radius(1.0),
            ));
        }
        item = if is_group(row.badge) {
            group_row(item, r, n, row, selected)
        } else {
            reference_row(
                item,
                r,
                row,
                symbol,
                selected,
                mix(c.surface, c.accent, 0.2),
            )
        };
        rows = rows.child(item);
    }
    rows
}

/// The footer's keys and the panel's note.
fn references_footer(mut body: Element, card: UiRect, view: &View) -> Element {
    body = chrome::Footer::new(card)
        .icon_cap("arrow-up")
        .icon_cap("arrow-down")
        .word(tr("select"))
        .cap("Enter")
        .word(tr("open"))
        .cap("Esc")
        .word(tr("close"))
        .note(
            view.references
                .as_ref()
                .map_or("", |info| info.note.as_str()),
        )
        .attach(body);
    body
}

/// A file heading: a chevron, the file name, the folders after it, the count.
fn group_row(
    mut item: lgui::prelude::Element,
    r: UiRect,
    n: usize,
    row: &super::popup::Row,
    selected: bool,
) -> Element {
    let c = theme::c();
    let chevron = UiRect::new(
        r.left + 10.0,
        r.top + (ROW_H - 14.0) / 2.0,
        r.left + 24.0,
        r.top + (ROW_H + 14.0) / 2.0,
    );
    item = item.child(tabs::icon(
        UiId::owned(format!("references.chevron.{n}")),
        if row.badge == "▸" {
            "chevron-right"
        } else {
            "chevron-down"
        },
        chevron,
        c.text_dim,
    ));
    let (dir, name) = split_path(&row.label);
    let name_w = tabs::measure_sans(name, theme::UI_SIZE, 600);
    let name_left = r.left + 30.0;
    item = item.child(text(
        UiRect::new(name_left, r.top, name_left + name_w + 2.0, r.bottom),
        name.to_owned(),
        theme::sans_semibold(
            if selected { c.text_bright } else { c.text_soft },
            theme::UI_SIZE,
        ),
    ));
    let mut x = name_left + name_w + 8.0;
    if !dir.is_empty() {
        let dir_w = tabs::measure_sans(dir, SUB_SIZE, 400).min((r.right - x - 60.0).max(0.0));
        let shown = tabs::ellipsize_sans(dir, dir_w, SUB_SIZE, 400);
        item = item.child(text(
            UiRect::new(x, r.top, x + dir_w + 2.0, r.bottom),
            shown,
            theme::sans(c.text_dim, SUB_SIZE),
        ));
        x += dir_w + 8.0;
    }
    if !row.detail.is_empty() {
        let w = tabs::measure_sans(&row.detail, theme::SMALL, 400) + 14.0;
        let pill = UiRect::new(
            x,
            r.top + (ROW_H - 16.0) / 2.0,
            x + w,
            r.top + (ROW_H + 16.0) / 2.0,
        );
        let mut style = theme::sans(c.text_dim, theme::SMALL);
        style.align = TextAlign::Center;
        item = item.child(
            panel(
                pill,
                VisualStyle::filled(mix(c.surface, c.text_dim, 0.2)).radius(8.0),
            )
            .child(text(pill, row.detail.clone(), style)),
        );
    }
    item
}

/// One use of the symbol: its line number, then the line with the symbol marked.
fn reference_row(
    mut item: lgui::prelude::Element,
    r: UiRect,
    row: &super::popup::Row,
    symbol: &str,
    selected: bool,
    mark: Color,
) -> Element {
    let c = theme::c();
    item = item.child(text(
        UiRect::new(r.left, r.top, r.left + LINE_RIGHT, r.bottom),
        row.detail.clone(),
        theme::mono_right(c.text_dim, theme::UI_SIZE),
    ));
    let base = if row.faint {
        c.text_faint
    } else if selected {
        c.text_bright
    } else {
        c.text_soft
    };
    let limit = r.right - 12.0;
    let mut x = r.left + CODE_LEFT;
    for (piece, in_symbol, matched) in runs(&row.label, symbol, &row.matches) {
        if x >= limit {
            break;
        }
        let inset = if in_symbol { 3.0 } else { 0.0 };
        let measure = |text: &str| {
            tabs::with_trailing_spaces(text, |s| tabs::measure(s, theme::UI_SIZE, 400))
        };
        let wanted = measure(&piece);
        let room = limit - x - 2.0 * inset;
        let (piece, w) = if wanted > room {
            let cut = tabs::ellipsize(&piece, room.max(0.0), theme::UI_SIZE, 400);
            let w = measure(&cut);
            (cut, w)
        } else {
            (piece, wanted)
        };
        let colour = if in_symbol || matched { c.accent } else { base };
        if in_symbol {
            item = item.child(panel(
                UiRect::new(x, r.top + 4.0, x + w + 2.0 * inset, r.bottom - 4.0),
                VisualStyle::filled(mark).radius(3.0),
            ));
        }
        item = item.child(text(
            UiRect::new(x + inset, r.top, x + inset + w + 2.0, r.bottom),
            piece,
            theme::mono(colour, theme::UI_SIZE),
        ));
        x += w + 2.0 * inset;
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_at_the_end_of_a_piece_keep_their_width() {
        // A text system that leaves trailing spaces out, as ours does.
        let seven_per_character = |s: &str| {
            if s.trim().is_empty() {
                7.0 * s.len() as f32
            } else {
                7.0 * s.trim_end().len() as f32
            }
        };
        let width = |s| tabs::with_trailing_spaces(s, seven_per_character);
        assert_eq!(width("function"), 56.0);
        assert_eq!(width("function "), 63.0);
        assert_eq!(width("a  "), 21.0);
        assert_eq!(width(""), 0.0);
    }

    #[test]
    fn a_path_splits_into_folders_and_file() {
        assert_eq!(
            split_path("scripts/commit/a.mjs"),
            ("scripts/commit", "a.mjs")
        );
        assert_eq!(split_path("a.mjs"), ("", "a.mjs"));
    }

    #[test]
    fn every_use_of_the_symbol_in_a_line_is_marked() {
        let found = runs("const cwd = repository(t);", "repository", &[]);
        let marked: Vec<_> = found.iter().filter(|(_, s, _)| *s).collect();
        assert_eq!(marked.len(), 1);
        assert_eq!(marked[0].0, "repository");
        assert_eq!(
            found.iter().map(|(p, _, _)| p.as_str()).collect::<String>(),
            "const cwd = repository(t);"
        );
        assert!(runs("plain", "", &[]).iter().all(|(_, s, _)| !*s));
    }

    #[test]
    fn the_marking_counts_characters_not_bytes() {
        let found = runs("变量 x = x;", "x", &[]);
        assert_eq!(found.iter().filter(|(_, s, _)| *s).count(), 2);
    }
}
