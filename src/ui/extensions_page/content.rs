//! The scrolling body of the detail pane: the readme, what the extension adds,
//! its changelog and runtime messages.
use lgui::core::TextStyle;
use lgui::prelude::{Element, UiRect, VisualStyle, panel};

use super::widgets::{Ids, line, paragraph};
use crate::features::localization::{tr, tr_with};
use crate::ui::extensions_binding::{
    Binding, Block, Contribution, DetailTab, Entry, Table,
};
use crate::ui::tabs::{ellipsize, icon, measure_sans};
use crate::ui::theme;

const PAD_X: f32 = 32.0;
const PAD_TOP: f32 = 24.0;
/// The widest line of a readme.
const MAIN_MAX_W: f32 = 880.0;
const TEXT_H: f32 = 19.0;
const CODE_H: f32 = 17.0;
const ROW_H: f32 = 28.0;
/// Column starts and widths of a contribution table, as fractions of its width.
const COLUMNS: [f32; 3] = [0.34, 0.40, 0.26];

pub(super) struct Body<'a> {
    pub entry: &'a Entry,
    pub tab: DetailTab,
    pub state: &'a Binding,
}

/// Content placed down a column, from the region's top-left corner.
struct Flow {
    x: f32,
    width: f32,
    start: f32,
    y: f32,
    items: Vec<Element>,
}

impl Flow {
    fn new(x: f32, y: f32, width: f32) -> Self {
        Self {
            x,
            width,
            start: y,
            y,
            items: Vec::new(),
        }
    }

    fn push(&mut self, element: Element) {
        self.items.push(element);
    }

    fn take_block(&mut self, top: f32) -> (f32, UiRect, Vec<Element>) {
        (
            (self.y - top).max(1.0),
            UiRect::new(self.x, top, self.x + self.width, self.y.max(top + 1.0)),
            std::mem::take(&mut self.items),
        )
    }

    fn rect(&self, left: f32, height: f32) -> UiRect {
        UiRect::new(left, self.y, self.x + self.width, self.y + height)
    }

    fn heading(&mut self, value: &str) {
        if self.y > self.start {
            self.y += 16.0;
        }
        let rect = self.rect(self.x, 24.0);
        self.push(line(
            rect,
            value.to_owned(),
            theme::sans_semibold(theme::c().text_bright, 15.0),
        ));
        self.y += 30.0;
    }

    fn paragraph(&mut self, value: &str, style: TextStyle) {
        let (elements, height) = paragraph(self.x, self.y, self.width, value, style, TEXT_H);
        self.items.extend(elements);
        self.y += height + 8.0;
    }

    fn bullets(&mut self, values: &[String]) {
        let style = theme::sans(theme::c().text_muted, theme::UI_SIZE);
        for value in values {
            let dot = self.rect(self.x + 4.0, TEXT_H);
            self.push(line(dot, "•", style));
            let (elements, height) = paragraph(
                self.x + 18.0,
                self.y,
                self.width - 18.0,
                value,
                style,
                TEXT_H,
            );
            self.items.extend(elements);
            self.y += height + 4.0;
        }
        self.y += 6.0;
    }

    fn code(&mut self, lines: &[String]) {
        let c = theme::c();
        let height = lines.len() as f32 * CODE_H + 22.0;
        let rect = UiRect::new(self.x, self.y, self.x + self.width, self.y + height);
        self.push(theme::bordered(rect, c.sidebar, c.border, 6.0, 1.0));
        let style = theme::mono(c.text, theme::SMALL + 1.0);
        for (index, text) in lines.iter().enumerate() {
            let top = self.y + 11.0 + index as f32 * CODE_H;
            self.push(line(
                UiRect::new(self.x + 14.0, top, self.x + self.width - 14.0, top + CODE_H),
                ellipsize(text, self.width - 28.0, theme::SMALL + 1.0, 400),
                style,
            ));
        }
        self.y += height + 12.0;
    }

    fn caption(&mut self, ids: &mut Ids, icon_key: &'static str, title: &str, total: usize) {
        let c = theme::c();
        self.y += if self.y > self.start { 14.0 } else { 0.0 };
        self.push(icon(
            ids.next(),
            icon_key,
            UiRect::new(self.x, self.y + 4.0, self.x + 16.0, self.y + 20.0),
            c.accent,
        ));
        let title_w = measure_sans(title, 13.0, 600) + 6.0;
        self.push(line(
            UiRect::new(
                self.x + 24.0,
                self.y,
                self.x + 24.0 + title_w,
                self.y + 24.0,
            ),
            title.to_owned(),
            theme::sans_semibold(c.text_bright, 13.0),
        ));
        self.push(line(
            UiRect::new(
                self.x + 24.0 + title_w + 6.0,
                self.y,
                self.x + self.width,
                self.y + 24.0,
            ),
            total.to_string(),
            theme::mono(c.text_dim, theme::SMALL),
        ));
        self.y += 30.0;
    }

    fn table(&mut self, ids: &mut Ids, table: &Table) {
        let c = theme::c();
        self.caption(ids, table.icon, table.title, table.total);
        let cell = || UiRect::new(0.0, 0.0, 0.0, ROW_H);
        let heading = theme::mono(c.text_dim, theme::SMALL).tracking(0.8);
        let mut cells = Vec::new();
        for (column, title) in table.head.iter().enumerate() {
            cells.push(
                line(cell(), title.to_uppercase(), heading)
                    .grid_cell(lgui::core::GridCell::at(column, 0))
                    .overflow(lgui::core::Overflow::Ellipsis),
            );
        }
        let rule_at = |top: f32| {
            crate::ui::components::divider::bottom(UiRect::new(
                self.x,
                top - 1.0,
                self.x + self.width,
                top,
            ))
        };
        self.items.push(rule_at(self.y + ROW_H));
        let mut top = self.y + ROW_H;
        for (row_index, row) in table.rows.iter().enumerate() {
            for (column, value) in row.iter().enumerate() {
                let rect = cell();
                let first = column == 0;
                let size = if table.mono[column] {
                    theme::SMALL + 1.0
                } else {
                    theme::UI_SIZE
                };
                let ink = if first { c.text } else { c.text_muted };
                let style = if table.mono[column] {
                    theme::mono(ink, size)
                } else {
                    theme::sans(ink, size)
                };
                cells.push(
                    line(rect, value.clone(), style)
                        .grid_cell(lgui::core::GridCell::at(column, row_index + 1))
                        .overflow(lgui::core::Overflow::Ellipsis),
                );
            }
            self.items.push(rule_at(top + ROW_H));
            top += ROW_H;
        }
        let mut grid =
            lgui::core::GridLayout::new(COLUMNS.map(lgui::core::GridTrack::Fraction).to_vec())
                .rows(vec![
                    lgui::core::GridTrack::Points(ROW_H);
                    table.rows.len() + 1
                ]);
        grid.gap = lgui::core::Size::new(10.0, 0.0);
        self.items.push(
            lgui::core::group(UiRect::new(self.x, self.y, self.x + self.width, top))
                .layout(lgui::core::LayoutSpec::Grid(grid))
                .children(cells),
        );
        self.y = top;
        if table.more > 0 {
            let rect = self.rect(self.x, 24.0);
            self.push(line(
                rect,
                tr_with("and {count} more", &[("count", &table.more.to_string())]),
                theme::sans(c.text_dim, theme::UI_SIZE),
            ));
            self.y += 24.0;
        }
        self.y += 6.0;
    }

    fn release(&mut self, version: &str, date: &str, notes: &str) {
        let c = theme::c();
        let x = self.x + 16.0;
        let (body, body_h) = paragraph(
            x,
            self.y + 24.0,
            self.width - 16.0,
            notes,
            theme::sans(c.text_muted, theme::UI_SIZE),
            TEXT_H,
        );
        let height = 24.0 + body_h + 2.0;
        // A 2px accent bar beside the note, not a hairline: it keeps its logical width.
        self.push(panel(
            UiRect::new(self.x, self.y + 2.0, self.x + 2.0, self.y + height),
            VisualStyle::filled(theme::c().border),
        ));
        let version_w = measure_sans(version, theme::UI_SIZE + 1.0, 600) + 8.0;
        self.push(line(
            UiRect::new(x, self.y, x + version_w, self.y + 22.0),
            version.to_owned(),
            theme::sans_semibold(c.text_bright, theme::UI_SIZE + 1.0),
        ));
        self.push(line(
            UiRect::new(
                x + version_w + 6.0,
                self.y,
                self.x + self.width,
                self.y + 22.0,
            ),
            date.to_owned(),
            theme::mono(c.text_dim, theme::SMALL),
        ));
        self.items.extend(body);
        self.y += height + 16.0;
    }
}

/// The body of the detail pane, scrolling inside `region`.
pub(super) fn render(region: UiRect, ids: &mut Ids, body: Body<'_>) -> Element {
    let c = theme::c();
    let inner = (region.width() - PAD_X * 2.0).max(120.0);
    // The readme is prose and keeps a readable line; what an extension adds and
    // its changelog use the whole width.
    let main_w = if body.tab == DetailTab::Details {
        inner.min(MAIN_MAX_W)
    } else {
        inner
    };
    let left = region.left + PAD_X;
    let mut main = Flow::new(left, region.top + PAD_TOP, main_w);

    if let Some(root) = documentation_page(region, &body, &mut main, main_w) {
        return root;
    }
    let mut blocks = vec![main.take_block(region.top)];
    let muted = theme::sans(c.text_muted, theme::UI_SIZE);
    tab_blocks(&mut main, ids, &body, muted, &mut blocks);

    if !main.items.is_empty() {
        let top = blocks
            .last()
            .map_or(region.top, |(_, source, _)| source.bottom);
        blocks.push(main.take_block(top));
    }
    let content = block_list(&body, region, blocks, left);
    lgui::core::group(region).child(content)
}

/// The page of a tab that shows a document instead of the detail blocks.
/// `None` when the tab has no document.
fn documentation_page(
    region: UiRect,
    body: &Body<'_>,
    main: &mut Flow,
    main_w: f32,
) -> Option<Element> {
    let entry = body.entry;
    let left = region.left + PAD_X;
    let document = body.state.documentation(entry, body.tab)?;
    let top = main.y.min(region.bottom - 1.0);
    let height = (region.bottom - top - 16.0).max(1.0);
    let layout = crate::ui::markdown::card::Layout {
        width: main_w,
        height,
        measured: true,
        document,
    };
    Some(
        panel(region, VisualStyle::default())
            .children(std::mem::take(&mut main.items))
            // The scrollbar sits at the pane's right edge, where the other tabs put it.
            .child(crate::ui::markdown::card::render_with_gutter(
                &layout,
                (left, top, height),
                (region.right - (left + main_w)).max(0.0),
                None,
            )),
    )
}

/// The main column: the blocks as a virtual list scrolled by the shared offset.
fn block_list(
    body: &Body<'_>,
    region: UiRect,
    blocks: Vec<(f32, UiRect, Vec<Element>)>,
    left: f32,
) -> Element {
    let entry = body.entry;
    let owner = format!("{}.{:?}", entry.id, body.tab);
    let reader = body.state.ui.clone();
    let writer = body.state.ui.clone();
    let write_owner = owner.clone();
    let scroll_owner = owner.clone();
    let offset = lgui::WidgetValue::new(
        move || reader.get().detail.at(&owner),
        move |offset| {
            writer.update(|ui| {
                ui.detail.owner = write_owner.clone();
                ui.detail.offset = offset;
            })
        },
    );
    let heights = std::sync::Arc::new(lgui::RowHeights::variable(
        blocks.iter().map(|(height, _, _)| *height),
    ));
    let total = heights.total();
    let scroll = body.state.ui.get().detail.at(&scroll_owner);
    let blocks = std::cell::RefCell::new(
        blocks
            .into_iter()
            .map(|(_, rect, items)| Some((rect, items)))
            .collect::<Vec<_>>(),
    );
    // The list draws its own scrollbar in the last 8px of its rect. It is pushed
    // out of the clip so the page's own thumb, the one the other scrolling areas
    // use, is shown instead, at the pane's edge and clear of the text.
    let viewport = UiRect::new(left, region.top, region.right, region.bottom);
    let list_rect = UiRect::new(left, region.top, region.right + 8.0, region.bottom);

    let list = lgui::virtual_list(list_rect, heights, offset, |index, row| {
        let (source, items) = blocks.borrow_mut()[index]
            .take()
            .expect("visible block constructed once");
        lgui::core::group(source)
            .children(items)
            .position(lgui::core::Position::Absolute(lgui::core::Point::new(
                row.left - viewport.left,
                row.top - viewport.top,
            )))
    });
    let mut area = lgui::core::clip(viewport, 0.0, 0.0).child(list);
    let content_bottom = region.top + total;
    if content_bottom > region.bottom {
        area = area.child(super::scroll::thumb(
            region,
            content_bottom,
            scroll.clamp(0.0, content_bottom - region.bottom),
            scroll_owner,
            &body.state.ui,
            |ui| &mut ui.detail,
        ));
    }
    area
}

/// Lays out the body of the current tab as blocks of rows, one per readme
/// section, contribution table or release.
fn tab_blocks(
    main: &mut Flow,
    ids: &mut Ids,
    body: &Body<'_>,
    muted: TextStyle,
    blocks: &mut Vec<(f32, UiRect, Vec<Element>)>,
) {
    let entry = body.entry;
    match body.tab {
        DetailTab::Details => {
            for block in &entry.readme {
                let top = main.y;
                match block {
                    Block::Heading(value) => main.heading(value),
                    Block::Paragraph(value) => main.paragraph(value, muted),
                    Block::Bullets(values) => main.bullets(values),
                    Block::Code(lines) => main.code(lines),
                }
                blocks.push(main.take_block(top));
            }
        }
        DetailTab::Contributions => {
            if entry.contributions.is_empty() {
                main.paragraph(tr("This extension adds nothing yet."), muted);
            }
            for contribution in &entry.contributions {
                let top = main.y;
                match contribution {
                    Contribution::Table(table) => main.table(ids, table),
                }
                blocks.push(main.take_block(top));
            }
        }
        DetailTab::Changelog => {
            for release in &entry.changelog {
                let top = main.y;
                main.release(&release.version, &release.date, &release.notes);
                blocks.push(main.take_block(top));
            }
        }
    }
}

/// How far one wheel notch of lines scrolls the detail, per line.
const ROW_LINE: f32 = 20.0;

