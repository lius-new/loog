//! Components that show data.

use lgui::core::{ImageFit, SemanticRole, Semantics, UiElement, UiId, UiImageSource, clip};
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, panel, text};

use super::button::{self, Kind};
use super::keys::{self, Axis};
use super::kit::*;
use super::{divider, item};
use crate::ui::theme;

#[derive(Clone, Copy)]
pub(crate) struct Column {
    pub title: &'static str,
    /// Its share of the table's width.
    pub weight: f32,
}

fn column_spans(rect: UiRect, columns: &[Column]) -> Vec<(f32, f32)> {
    let total: f32 = columns.iter().map(|column| column.weight).sum();
    let mut left = rect.left;
    columns
        .iter()
        .map(|column| {
            let width = rect.width() * column.weight / total.max(f32::EPSILON);
            let span = (left, left + width);
            left += width;
            span
        })
        .collect()
}

fn cells(
    row: UiRect,
    spans: &[(f32, f32)],
    values: &[String],
    style: lgui::core::TextStyle,
) -> Element {
    let mut root = lgui::prelude::group(row);
    for (&(left, right), value) in spans.iter().zip(values) {
        root = root.child(
            region(
                UiRect::new(left, row.top, right, row.bottom),
                SemanticRole::Cell,
                value.clone(),
            )
            .child(text(
                UiRect::new(left + 8.0, row.top + 6.0, right - 4.0, row.bottom),
                value.clone(),
                style,
            )),
        );
    }
    root
}

/// Rows under column headings.
pub(crate) fn table(rect: UiRect, name: &str, columns: &[Column], rows: &[Vec<String>]) -> Element {
    let c = theme::c();
    let spans = column_spans(rect, columns);
    let head = UiRect::new(rect.left, rect.top, rect.right, rect.top + ROW);
    let titles: Vec<String> = columns
        .iter()
        .map(|column| column.title.to_owned())
        .collect();
    let mut root = region(rect, SemanticRole::Table, name)
        .child(cells(
            head,
            &spans,
            &titles,
            theme::sans_semibold(c.text_dim, theme::SMALL + 1.0),
        ))
        .child(divider::bottom(head));
    for (index, row) in rows.iter().enumerate() {
        let top = head.bottom + ROW * index as f32;
        let slot = UiRect::new(rect.left, top, rect.right, top + ROW);
        root = root
            .child(region(slot, SemanticRole::Row, row.join(", ")).child(cells(
                slot,
                &spans,
                row,
                theme::mono(c.text_soft, theme::SMALL + 1.0),
            )))
            .child(divider::bottom(slot));
    }
    root
}

/// Which column orders the rows, and whether ascending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sort {
    pub column: usize,
    pub ascending: bool,
}

/// The rows of `page`, in `sort`'s order. Numbers compare as numbers.
pub(crate) fn sorted_page(
    rows: &[Vec<String>],
    sort: Sort,
    page: usize,
    per_page: usize,
) -> Vec<Vec<String>> {
    let mut ordered = rows.to_vec();
    ordered.sort_by(|a, b| {
        let (a, b) = (&a[sort.column], &b[sort.column]);
        let order = match (a.parse::<f64>(), b.parse::<f64>()) {
            (Ok(a), Ok(b)) => a.total_cmp(&b),
            _ => a.cmp(b),
        };
        if sort.ascending {
            order
        } else {
            order.reverse()
        }
    });
    ordered
        .into_iter()
        .skip(page * per_page.max(1))
        .take(per_page.max(1))
        .collect()
}

/// A table that sorts by the heading clicked and shows a page at a time.
#[allow(clippy::too_many_arguments)]
pub(crate) fn data_table(
    rect: UiRect,
    name: &str,
    columns: &[Column],
    rows: &[Vec<String>],
    sort: Sort,
    page: usize,
    per_page: usize,
    resort: On<Sort>,
    turn: On<usize>,
) -> Element {
    let spans = column_spans(rect, columns);
    let shown = sorted_page(rows, sort, page, per_page);
    let body = UiRect::new(rect.left, rect.top, rect.right, rect.bottom - 30.0);
    let mut root = lgui::prelude::group(rect).child(table(body, name, columns, &shown));
    for (index, &(left, right)) in spans.iter().enumerate() {
        let resort = resort.clone();
        let on = sort.column == index;
        let mut head = panel(
            UiRect::new(left, rect.top, right, rect.top + ROW),
            VisualStyle::default(),
        )
        .semantics(
            Semantics::new(SemanticRole::Button).name(format!("Sort by {}", columns[index].title)),
        );
        if on {
            let key = if sort.ascending {
                "arrow-up"
            } else {
                "arrow-down"
            };
            head = head.child(icon(
                UiRect::new(right - 18.0, rect.top + 7.0, right - 6.0, rect.top + 19.0),
                key,
                theme::c().text_dim,
            ));
        }
        root = root.child(hit(head, move |_| {
            resort(Sort {
                column: index,
                ascending: !(on && sort.ascending),
            })
        }));
    }
    root.child(super::navigation::pagination(
        UiRect::new(rect.left, rect.bottom - 24.0, rect.right, rect.bottom),
        page,
        rows.len().div_ceil(per_page.max(1)),
        turn,
    ))
}

/// A heading that opens and closes what is under it.
pub(crate) fn collapsible(
    rect: UiRect,
    title: &str,
    open: bool,
    toggle: On<bool>,
    body: impl FnOnce(UiRect) -> Element,
) -> Element {
    let c = theme::c();
    let head = UiRect::new(rect.left, rect.top, rect.right, rect.top + ROW);
    let mut semantics = Semantics::new(SemanticRole::Button).name(title.to_owned());
    semantics.state.expanded = Some(open);
    let chevron = if open {
        "chevron-down"
    } else {
        "chevron-right"
    };
    let heading = panel(head, VisualStyle::default())
        .semantics(semantics)
        .child(icon(
            UiRect::new(head.left, head.top + 6.0, head.left + 14.0, head.top + 20.0),
            chevron,
            c.text_dim,
        ))
        .child(label_text(
            UiRect::new(head.left + 20.0, head.top + 5.0, head.right, head.bottom),
            title,
        ));
    let mut root = lgui::prelude::group(rect).child(hit(heading, move |_| toggle(!open)));
    if open {
        root = root.child(body(UiRect::new(
            rect.left + 20.0,
            head.bottom,
            rect.right,
            rect.bottom,
        )));
    }
    root
}

/// Sections of which one is open at a time.
pub(crate) fn accordion(
    rect: UiRect,
    sections: &[(&'static str, &'static str)],
    open: Option<usize>,
    choose: On<Option<usize>>,
) -> Element {
    let mut root = lgui::prelude::group(rect);
    let mut top = rect.top;
    for (index, &(title, body)) in sections.iter().enumerate() {
        let on = open == Some(index);
        let height = if on { ROW + 40.0 } else { ROW };
        let slot = UiRect::new(rect.left, top, rect.right, top + height);
        let choose = choose.clone();
        root = root
            .child(collapsible(
                slot,
                title,
                on,
                std::sync::Arc::new(move |next: bool| choose(next.then_some(index))),
                |area| muted_text(area, body),
            ))
            .child(divider::bottom(slot));
        top += height;
    }
    root
}

/// The views a strip switches between; arrows move along it.
pub(crate) fn tabs(
    rect: UiRect,
    labels: &[&'static str],
    chosen: usize,
    choose: On<usize>,
) -> Element {
    let c = theme::c();
    let len = labels.len();
    let keyed = choose.clone();
    let mut root = region(rect, SemanticRole::TabList, "Tabs")
        .on_key_down(move |cx, event| {
            if let Some(next) = keys::step(&event, Axis::Horizontal, chosen, len) {
                keyed(next);
                cx.stop_propagation();
            }
        })
        .child(divider::bottom(rect));
    let mut left = rect.left;
    for (index, label) in labels.iter().enumerate() {
        let width = crate::ui::tabs::measure(label, theme::UI_SIZE, 600) + 24.0;
        let slot = UiRect::new(left, rect.top, left + width, rect.bottom);
        left += width;
        let on = index == chosen;
        let style = if on {
            theme::sans_semibold(c.text_bright, theme::UI_SIZE)
        } else {
            theme::sans(c.text_dim, theme::UI_SIZE)
        };
        let choose = choose.clone();
        let mut tab = panel(slot, VisualStyle::default())
            .semantics(item::semantics(item::Kind::Tab, *label, on))
            .child(text(
                UiRect::new(slot.left, slot.top + 7.0, slot.right, slot.bottom),
                *label,
                centered(style),
            ));
        if on {
            tab = tab.child(panel(
                UiRect::new(
                    slot.left + 6.0,
                    slot.bottom - 2.0,
                    slot.right - 6.0,
                    slot.bottom,
                ),
                VisualStyle::filled(c.accent),
            ));
        }
        root = root.child(hit(tab, move |_| choose(index)));
    }
    root
}

/// The way down to where the person is; each step but the last goes back.
pub(crate) fn breadcrumb(rect: UiRect, steps: &[&'static str], go: On<usize>) -> Element {
    let c = theme::c();
    let mut root = region(rect, SemanticRole::Navigation, "Breadcrumb");
    let mut left = rect.left;
    for (index, step) in steps.iter().enumerate() {
        let width = crate::ui::tabs::measure(step, theme::UI_SIZE, 400) + 8.0;
        let slot = UiRect::new(left, rect.top, left + width, rect.bottom);
        left = slot.right;
        if index + 1 == steps.len() {
            root = root.child(text(
                UiRect::new(slot.left + 4.0, slot.top + 5.0, slot.right, slot.bottom),
                *step,
                theme::sans(c.text, theme::UI_SIZE),
            ));
            break;
        }
        let go = go.clone();
        root = root.child(
            button::text(slot, *step, Kind::Quiet)
                .size(theme::UI_SIZE)
                .on_click(move |_| go(index)),
        );
        root = root.child(icon(
            UiRect::new(left, rect.top + 6.0, left + 12.0, rect.bottom - 6.0),
            "chevron-right",
            c.text_ghost,
        ));
        left += 14.0;
    }
    root
}

/// A bordered block with a heading.
pub(crate) fn card(
    rect: UiRect,
    title: &str,
    description: &str,
    body: impl FnOnce(UiRect) -> Element,
) -> Element {
    let c = theme::c();
    theme::bordered(rect, c.surface, c.border, 8.0, 1.0)
        .semantics(Semantics::new(SemanticRole::Group).name(title.to_owned()))
        .child(text(
            UiRect::new(
                rect.left + 14.0,
                rect.top + 12.0,
                rect.right - 14.0,
                rect.top + 30.0,
            ),
            title.to_owned(),
            theme::sans_semibold(c.text_bright, theme::UI_SIZE),
        ))
        .child(muted_text(
            UiRect::new(
                rect.left + 14.0,
                rect.top + 32.0,
                rect.right - 14.0,
                rect.top + 50.0,
            ),
            description,
        ))
        .child(body(UiRect::new(
            rect.left + 14.0,
            rect.top + 58.0,
            rect.right - 14.0,
            rect.bottom - 12.0,
        )))
}

/// Numbered monospaced lines with a copy button.
pub(crate) fn code_block(rect: UiRect, language: &str, code: &str, copy: On<()>) -> Element {
    let c = theme::c();
    let mut root = theme::bordered(rect, c.bg, c.border, 6.0, 1.0)
        .semantics(Semantics::new(SemanticRole::Group).name(format!("{language} code")))
        .child(muted_text(
            UiRect::new(
                rect.left + 10.0,
                rect.top + 6.0,
                rect.right,
                rect.top + 22.0,
            ),
            language,
        ))
        .child(
            button::text(
                UiRect::new(
                    rect.right - 52.0,
                    rect.top + 4.0,
                    rect.right - 6.0,
                    rect.top + 24.0,
                ),
                "Copy",
                Kind::Quiet,
            )
            .on_click(move |_| copy(())),
        );
    let lines = lgui::prelude::group(rect);
    let mut lines = lines;
    for (index, line) in code.lines().enumerate() {
        let top = rect.top + 30.0 + 16.0 * index as f32;
        if top + 16.0 > rect.bottom {
            break;
        }
        lines = lines
            .child(text(
                UiRect::new(rect.left + 8.0, top, rect.left + 28.0, top + 16.0),
                (index + 1).to_string(),
                theme::mono_right(c.text_ghost, theme::SMALL + 1.0),
            ))
            .child(text(
                UiRect::new(rect.left + 38.0, top, rect.left + 1200.0, top + 16.0),
                line.to_owned(),
                theme::mono(c.text_soft, theme::SMALL + 1.0),
            ));
    }
    root = root.child(clip(rect, 0.0, 0.0).child(lines));
    root
}

/// Where each value's bar lies, the tallest filling the height.
pub(crate) fn bars(rect: UiRect, values: &[f32]) -> Vec<UiRect> {
    let max = values.iter().copied().fold(0.0_f32, f32::max);
    let slot = rect.width() / values.len().max(1) as f32;
    values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let height = if max > 0.0 {
                rect.height() * (value.max(0.0) / max)
            } else {
                0.0
            };
            let left = rect.left + slot * index as f32;
            UiRect::new(
                left + slot * 0.15,
                rect.bottom - height,
                left + slot * 0.85,
                rect.bottom,
            )
        })
        .collect()
}

/// A bar chart of one series. Each bar is announced with its value.
pub(crate) fn chart(rect: UiRect, name: &str, points: &[(&'static str, f32)]) -> Element {
    let c = theme::c();
    let plot = UiRect::new(rect.left, rect.top + 14.0, rect.right, rect.bottom - 18.0);
    let values: Vec<f32> = points.iter().map(|point| point.1).collect();
    let mut root = region(rect, SemanticRole::Group, name).child(divider::bottom(plot));
    for (bar, &(label, value)) in bars(plot, &values).into_iter().zip(points) {
        let mut semantics = Semantics::new(SemanticRole::Image).name(format!("{label}: {value}"));
        semantics.numeric_value = Some(f64::from(value));
        root = root
            .child(panel(bar, VisualStyle::filled(c.accent).radius(2.0)).semantics(semantics))
            .child(text(
                UiRect::new(bar.left - 8.0, bar.top - 14.0, bar.right + 8.0, bar.top),
                value.to_string(),
                centered(theme::mono(c.text_dim, theme::SMALL)),
            ))
            .child(text(
                UiRect::new(
                    bar.left - 8.0,
                    plot.bottom + 4.0,
                    bar.right + 8.0,
                    rect.bottom,
                ),
                label,
                centered(theme::mono(c.text_dim, theme::SMALL)),
            ));
    }
    root
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Type {
    Heading,
    Subheading,
    Body,
    Muted,
    Code,
}

/// The application's text styles by purpose.
pub(crate) fn typography(rect: UiRect, kind: Type, value: &str) -> Element {
    let c = theme::c();
    let style = match kind {
        Type::Heading => theme::sans_semibold(c.text_bright, 20.0),
        Type::Subheading => theme::sans_semibold(c.text, 14.0),
        Type::Body => theme::sans(c.text_soft, theme::UI_SIZE),
        Type::Muted => theme::sans(c.text_dim, theme::SMALL + 1.0),
        Type::Code => theme::mono(c.text, theme::UI_SIZE),
    };
    text(rect, value.to_owned(), style).into()
}

/// One of several things at a time, with arrows and dots. It wraps around.
pub(crate) fn carousel(
    rect: UiRect,
    name: &str,
    len: usize,
    at: usize,
    show: On<usize>,
    slide: impl FnOnce(UiRect, usize) -> Element,
) -> Element {
    let c = theme::c();
    let at = at.min(len.saturating_sub(1));
    let keyed = show.clone();
    let body = UiRect::new(
        rect.left + 28.0,
        rect.top,
        rect.right - 28.0,
        rect.bottom - 16.0,
    );
    let mut root = region(rect, SemanticRole::Group, name)
        .on_key_down(move |cx, event| {
            if let Some(next) = keys::step(&event, Axis::Horizontal, at, len) {
                keyed(next);
                cx.stop_propagation();
            }
        })
        .child(slide(body, at));
    let middle = (body.top + body.bottom) / 2.0;
    for (key, label, left, to) in [
        (
            "chevron-left",
            "Previous",
            rect.left,
            (at + len.max(1) - 1) % len.max(1),
        ),
        (
            "chevron-right",
            "Next",
            rect.right - 22.0,
            (at + 1) % len.max(1),
        ),
    ] {
        let show = show.clone();
        root = root.child(
            button::icon(
                format!("carousel-{label}-{:.0}-{:.0}", rect.left, rect.top),
                UiRect::new(left, middle - 11.0, left + 22.0, middle + 11.0),
                key,
                label,
            )
            .on_click(move |_| show(to)),
        );
    }
    let start = (rect.left + rect.right) / 2.0 - 5.0 * len as f32;
    for index in 0..len {
        let left = start + 10.0 * index as f32;
        let color = if index == at { c.accent } else { c.text_ghost };
        root = root.child(panel(
            UiRect::new(left + 2.0, rect.bottom - 8.0, left + 8.0, rect.bottom - 2.0),
            VisualStyle::filled(color).radius(3.0),
        ));
    }
    root
}

/// The largest rect of `ratio` (width over height) centred in `rect`.
pub(crate) fn fit(rect: UiRect, ratio: f32) -> UiRect {
    if ratio <= 0.0 || rect.height() <= 0.0 {
        return rect;
    }
    let width = rect.width().min(rect.height() * ratio);
    let height = width / ratio;
    let left = rect.left + (rect.width() - width) / 2.0;
    let top = rect.top + (rect.height() - height) / 2.0;
    UiRect::new(left, top, left + width, top + height)
}

/// Content that keeps its proportions.
pub(crate) fn aspect_ratio(
    rect: UiRect,
    ratio: f32,
    content: impl FnOnce(UiRect) -> Element,
) -> Element {
    lgui::prelude::group(rect).child(content(fit(rect, ratio)))
}

/// A picture filling `rect`, for use inside [`aspect_ratio`] and attachments.
pub(crate) fn picture(rect: UiRect, id: UiId, source: UiImageSource) -> Element {
    Element::new(move |_| {
        UiElement::image(id.clone(), rect, "", ImageFit::Cover)
            .image_source(source.clone(), ImageFit::Cover)
    })
}

/// A file that goes with something: its name, its size and a way to drop it.
pub(crate) fn attachment(rect: UiRect, name: &str, size: u64, remove: On<()>) -> Element {
    let c = theme::c();
    let shown = if size >= 1 << 20 {
        format!("{:.1} MB", size as f64 / f64::from(1 << 20))
    } else {
        format!("{} KB", size.div_ceil(1024))
    };
    let mut note = theme::mono(c.text_dim, theme::SMALL);
    note.align = TextAlign::Left;
    theme::bordered(rect, c.surface, c.border, 6.0, 1.0)
        .semantics(Semantics::new(SemanticRole::Group).name(name.to_owned()))
        .child(icon(
            UiRect::new(
                rect.left + 8.0,
                rect.top + 10.0,
                rect.left + 24.0,
                rect.top + 26.0,
            ),
            "open-file",
            c.text_muted,
        ))
        .child(label_text(
            UiRect::new(
                rect.left + 32.0,
                rect.top + 5.0,
                rect.right - 30.0,
                rect.top + 21.0,
            ),
            name,
        ))
        .child(text(
            UiRect::new(
                rect.left + 32.0,
                rect.top + 21.0,
                rect.right - 30.0,
                rect.bottom,
            ),
            shown,
            note,
        ))
        .child(
            button::icon(
                format!("attachment-{name}"),
                UiRect::new(
                    rect.right - 26.0,
                    rect.top + 7.0,
                    rect.right - 6.0,
                    rect.top + 27.0,
                ),
                "close",
                format!("Remove {name}"),
            )
            .on_click(move |_| remove(())),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_sort_numbers_as_numbers_and_page() {
        let rows: Vec<Vec<String>> = ["10", "9", "100"]
            .iter()
            .map(|n| vec![(*n).to_owned()])
            .collect();
        let sort = Sort {
            column: 0,
            ascending: true,
        };
        let page = |page| sorted_page(&rows, sort, page, 2).concat();
        assert_eq!(page(0), ["9", "10"]);
        assert_eq!(page(1), ["100"]);
    }

    #[test]
    fn bars_and_fitted_rects_stay_inside_their_area() {
        let area = UiRect::new(0.0, 0.0, 100.0, 50.0);
        let drawn = bars(area, &[1.0, 2.0]);
        assert_eq!((drawn[0].height(), drawn[1].height()), (25.0, 50.0));
        assert_eq!(fit(area, 1.0), UiRect::new(25.0, 0.0, 75.0, 50.0));
    }
}
