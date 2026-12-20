//! The list on the left of the extensions page.
//!
//! What is installed is a short list that is shown in full, one line per
//! extension: a name and, only when something needs doing, a mark. The registry
//! is never listed. A search reaches into it and only the best few matches are
//! drawn, so the cost of the list does not depend on how much the registry offers.
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, panel};
use std::sync::Arc;

use super::widgets::{self, Hover, Ids, Kind, Look, line};
use crate::features::localization::{tr, tr_with};
use crate::ui::components::input::InputBinding;
use crate::ui::components::search_field;
use crate::ui::extensions_binding::{Binding, Command, Entry, Frame, RegistryStatus};
use crate::ui::tabs::{ellipsize_sans, icon};
use crate::ui::theme;
use lgui::core::{UiFocusHandle, UiId};

const SEARCH_TOP: f32 = 12.0;
const SEARCH_H: f32 = search_field::HEIGHT;
const MARGIN: f32 = 12.0;
const ROW_H: f32 = 28.0;
const CATALOG_ROW_H: f32 = 46.0;
const HEADING_H: f32 = 32.0;
const HINT_H: f32 = 48.0;
const TILE: f32 = 18.0;
const CATALOG_TILE: f32 = 28.0;
/// The most registry matches a search draws.
pub(super) const CATALOG_LIMIT: usize = 8;

/// One line of the list.
pub(super) enum Item<'a> {
    Heading(&'static str),
    Row { entry: &'a Entry, catalog: bool },
    Hint(&'static str),
}

impl Item<'_> {
    fn height(&self) -> f32 {
        match self {
            Item::Heading(_) => HEADING_H,
            Item::Row { catalog: false, .. } => ROW_H,
            Item::Row { catalog: true, .. } => CATALOG_ROW_H,
            Item::Hint(_) => HINT_H,
        }
    }
}

/// Whether the extension has something the person should look at.
fn needs_attention(entry: &Entry) -> bool {
    entry.failed()
        || entry
            .installed
            .as_ref()
            .is_some_and(|installed| installed.update.is_some())
}

/// How well `query` fits the name: a prefix first, then a word, then anywhere.
fn score(entry: &Entry, query: &str) -> u8 {
    let name = entry.name.to_lowercase();
    let query = query.to_lowercase();
    if name.starts_with(&query) {
        4
    } else if name.split_whitespace().any(|word| word.starts_with(&query)) {
        3
    } else if name.contains(&query) {
        2
    } else {
        1
    }
}

fn by_name<'a>(entries: impl Iterator<Item = &'a Entry>) -> Vec<&'a Entry> {
    let mut entries: Vec<&Entry> = entries.collect();
    entries.sort_by_cached_key(|entry| entry.name.to_lowercase());
    entries
}

fn ranked<'a>(entries: impl Iterator<Item = &'a Entry>, query: &str) -> Vec<&'a Entry> {
    let mut found: Vec<&Entry> = entries.filter(|entry| entry.matches(query)).collect();
    found.sort_by_cached_key(|entry| {
        (
            std::cmp::Reverse(score(entry, query)),
            entry.name.to_lowercase(),
        )
    });
    found
}

/// What the list shows for `query`, in order.
///
/// Without a search: what is installed, with what needs attention first when
/// there is any. With one: the installed matches, then the best few of the
/// registry.
pub(super) fn listing<'a>(frame: &'a Frame, query: &str) -> Vec<Item<'a>> {
    let row = |entry| Item::Row {
        entry,
        catalog: false,
    };
    let mut items = Vec::new();
    if query.is_empty() {
        let (attention, rest): (Vec<_>, Vec<_>) = by_name(frame.installed.iter())
            .into_iter()
            .partition(|entry| needs_attention(entry));
        if !attention.is_empty() {
            items.push(Item::Heading(tr("Needs attention")));
            items.extend(attention.into_iter().map(row));
            if !rest.is_empty() {
                items.push(Item::Heading(tr("Extensions")));
            }
        }
        items.extend(rest.into_iter().map(row));
        if !items.is_empty() {
            items.push(Item::Hint(tr("Type to search the extensions Loog offers.")));
        }
        return items;
    }
    let installed = ranked(frame.installed.iter(), query);
    let available = ranked(frame.available.iter(), query);
    if !installed.is_empty() {
        items.push(Item::Heading(tr("Installed")));
        items.extend(installed.into_iter().map(row));
    }
    if !available.is_empty() {
        items.push(Item::Heading(tr("Available")));
        let more = available.len() > CATALOG_LIMIT;
        items.extend(
            available
                .into_iter()
                .take(CATALOG_LIMIT)
                .map(|entry| Item::Row {
                    entry,
                    catalog: true,
                }),
        );
        if more {
            items.push(Item::Hint(tr(
                "Showing the best matches. Keep typing to narrow the search.",
            )));
        }
    }
    items
}

/// The entries of `items`, in the order they are drawn.
pub(super) fn entries<'a>(items: &[Item<'a>]) -> Vec<&'a Entry> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Row { entry, .. } => Some(*entry),
            _ => None,
        })
        .collect()
}

/// The search field above the list: its id and focus handle.
pub(super) struct SearchBox {
    pub id: UiId,
    pub focus: UiFocusHandle,
}

pub(super) fn column(
    area: UiRect,
    query: &str,
    items: &[Item<'_>],
    selected: Option<&str>,
    registry: &RegistryStatus,
    state: &Binding,
    search: SearchBox,
) -> Element {
    let SearchBox {
        id: search_id,
        focus: search_focus,
    } = search;
    let c = theme::c();
    let mut ids = Ids::new("ext.list", state);
    let mut column = panel(area, VisualStyle::filled(c.sidebar));

    // Search.
    let search = UiRect::new(
        area.left + MARGIN,
        area.top + SEARCH_TOP,
        area.right - MARGIN,
        area.top + SEARCH_TOP + SEARCH_H,
    );
    let cancel = state.clone();
    let mut options = search_field::Options::new(tr("Search extensions"));
    options.trailing_width = if registry.refreshing { 28.0 } else { 4.0 };
    options.on_cancel = Some(Arc::new(move || cancel.run(Command::ClearSearch)));
    column = column.child(search_field::render(
        search,
        search_id,
        search_focus,
        InputBinding::new_access(state.ui.clone(), |ui| &ui.search, |ui| &mut ui.search),
        options,
    ));
    let y = search.bottom + 8.0;
    let ring = UiRect::new(
        search.right - 22.0,
        search.top + 4.0,
        search.right - 6.0,
        search.bottom - 4.0,
    );
    column = column.child(
        lgui::presence(
            ring,
            registry.refreshing,
            lgui::VisibilityTransition::from_theme(theme::widget_theme().tokens()),
            lgui::progress_ring(
                ring,
                if registry.refreshing { None } else { Some(0.0) },
                c.accent,
            ),
        )
        .z_index(1),
    );

    let viewport = UiRect::new(area.left, y, area.right, area.bottom);
    column = column.child(rows(
        &mut ids, viewport, query, items, selected, registry, state,
    ));
    column.child(crate::ui::components::divider::right(UiRect::new(
        area.right - 1.0,
        area.top,
        area.right,
        area.bottom,
    )))
}

/// The scrolling rows of the list, or the message that stands in for them.
fn rows(
    ids: &mut Ids,
    viewport: UiRect,
    query: &str,
    items: &[Item<'_>],
    selected: Option<&str>,
    registry: &RegistryStatus,
    state: &Binding,
) -> Element {
    if items.is_empty() {
        return message(ids, viewport, query, registry, state);
    }
    let hover = Hover::read(state);
    let owner = query.to_owned();
    let reader = state.ui.clone();
    let writer = state.ui.clone();
    let write_owner = owner.clone();
    let offset = lgui::WidgetValue::new(
        move || reader.get().list.at(&owner),
        move |offset| {
            writer.update(|ui| {
                ui.list.owner = write_owner.clone();
                ui.list.offset = offset;
            })
        },
    );
    lgui::virtual_list(
        viewport,
        Arc::new(lgui::RowHeights::variable(
            items.iter().map(Item::height).collect::<Vec<_>>(),
        )),
        offset,
        |index, rect| match &items[index] {
            Item::Heading(label) => heading(rect, label).key(format!("ext.heading.{index}")),
            Item::Hint(text) => hint(rect, text).key(format!("ext.hint.{index}")),
            Item::Row { entry, catalog } => {
                let mut ids = Ids::shared(format!("ext.row.{}", entry.id), hover.clone());
                row(
                    &mut ids,
                    UiRect::new(
                        rect.left + 6.0,
                        rect.top,
                        rect.right - 6.0,
                        rect.bottom - 1.0,
                    ),
                    entry,
                    *catalog,
                    selected == Some(entry.id.as_str()),
                    state,
                )
                .key(&entry.id)
            }
        },
    )
    .key("ext.rows")
}

/// The small capital label that starts a group of rows.
fn heading(rect: UiRect, label: &str) -> Element {
    let c = theme::c();
    line(
        UiRect::new(
            rect.left + 14.0,
            rect.bottom - 20.0,
            rect.right - 12.0,
            rect.bottom - 4.0,
        ),
        label.to_uppercase(),
        theme::mono(c.text_dim, theme::SMALL).tracking(0.8),
    )
}

/// A quiet line under the rows.
fn hint(rect: UiRect, text: &str) -> Element {
    let c = theme::c();
    let (lines, _) = widgets::paragraph(
        rect.left + 14.0,
        rect.top + 10.0,
        rect.width() - 28.0,
        text,
        theme::sans(c.text_dim, theme::SMALL + 1.0),
        16.0,
    );
    panel(rect, VisualStyle::default()).children(lines)
}

/// What stands in for an empty list.
fn message(
    ids: &mut Ids,
    viewport: UiRect,
    query: &str,
    registry: &RegistryStatus,
    state: &Binding,
) -> Element {
    let c = theme::c();
    let (title, body, action): (String, String, Option<(String, Command)>) = if query.is_empty() {
        (
            tr("Nothing installed").to_owned(),
            tr("Type above to search the extensions Loog offers.").to_owned(),
            None,
        )
    } else {
        // The registry is searched too; say when it could not be.
        let none_installed = || {
            tr_with(
                "No installed extension matches “{query}”",
                &[("query", query)],
            )
        };
        match (&registry.problem, registry.loaded, registry.refreshing) {
            (_, false, true) => (
                none_installed(),
                tr("Still looking in the extension registry…").to_owned(),
                None,
            ),
            (Some(problem), false, _) => (
                none_installed(),
                tr_with(
                    "Could not reach the extension registry: {problem}",
                    &[("problem", problem)],
                ),
                Some((tr("Try again").to_owned(), Command::Refresh)),
            ),
            (_, false, false) => (
                none_installed(),
                tr("The extension registry has not been read.").to_owned(),
                Some((tr("Look for extensions").to_owned(), Command::Refresh)),
            ),
            _ => (
                tr_with("No extension matches “{query}”", &[("query", query)]),
                tr("Try another word.").to_owned(),
                Some((tr("Clear search").to_owned(), Command::ClearSearch)),
            ),
        }
    };
    let width = viewport.width() - 44.0;
    let center = widgets::aligned(
        theme::sans_semibold(c.text_bright, theme::UI_SIZE + 1.0),
        TextAlign::Center,
    );
    let mut items: Vec<Element> = Vec::new();
    let mut y = viewport.top + 26.0;
    let (lines, height) = widgets::paragraph(viewport.left + 22.0, y, width, &title, center, 19.0);
    items.extend(lines);
    y += height + 4.0;
    let (lines, height) = widgets::paragraph(
        viewport.left + 22.0,
        y,
        width,
        &body,
        widgets::aligned(theme::sans(c.text_muted, theme::UI_SIZE), TextAlign::Center),
        19.0,
    );
    items.extend(lines);
    y += height + 12.0;
    if let Some((label, command)) = action {
        let button_w = widgets::button_width(&label, false, theme::UI_SIZE).min(width);
        let middle = (viewport.left + viewport.right) / 2.0;
        let run = state.clone();
        items.push(widgets::button(
            ids,
            "ext.list.message".to_owned(),
            UiRect::new(
                middle - button_w / 2.0,
                y,
                middle + button_w / 2.0,
                y + 28.0,
            ),
            &ellipsize_sans(&label, button_w - 24.0, theme::UI_SIZE, 500),
            None,
            Kind::Plain,
            move || run.run(command.clone()),
        ));
    }
    panel(viewport, VisualStyle::default()).children(items)
}

/// One entry of the list. An installed one is a single line, the name with a mark
/// when something needs doing. One among the registry's matches has a second line,
/// what it is, because its name may be all that is known of it.
fn row(
    ids: &mut Ids,
    rect: UiRect,
    entry: &Entry,
    catalog: bool,
    selected: bool,
    state: &Binding,
) -> Element {
    let c = theme::c();
    let enabled = entry
        .installed
        .as_ref()
        .is_none_or(|installed| installed.enabled);
    let quiet = !enabled;
    let select = {
        let run = state.clone();
        let id = entry.id.clone();
        move || run.run(Command::Select(id.clone()))
    };
    let mut row = widgets::pad(
        format!("ext.row.{}", entry.id),
        rect,
        row_look(selected),
        &ids.hover,
    )
    .semantics(
        lgui::core::Semantics::new(lgui::core::SemanticRole::Button).name(entry.name.clone()),
    )
    .on_click(select);

    let size = if catalog { CATALOG_TILE } else { TILE };
    let tile = UiRect::new(
        rect.left + 8.0,
        rect.top + (rect.height() - size) / 2.0,
        rect.left + 8.0 + size,
        rect.top + (rect.height() + size) / 2.0,
    );
    row = row.child(widgets::extension_tile(ids, tile, entry, quiet, state));

    // The right edge, from the outside in: the marks of what needs doing.
    let mut edge = rect.right - 10.0;
    let middle = rect.top + 14.0;
    if let Some(installed) = &entry.installed {
        if installed.enabled && installed.error.is_some() {
            row = row.child(icon(
                ids.next(),
                "warning",
                UiRect::new(edge - 14.0, middle - 7.0, edge, middle + 7.0),
                c.error,
            ));
            edge -= 20.0;
        }
        if installed.update.is_some() {
            row = row.child(icon(
                ids.next(),
                "update-available",
                UiRect::new(edge - 14.0, middle - 7.0, edge, middle + 7.0),
                c.accent,
            ));
            edge -= 20.0;
        }
    }

    let left = tile.right + 9.0;
    let width = (edge - left).max(40.0);
    let name_style = if quiet {
        theme::sans(c.text_dim, theme::UI_SIZE)
    } else {
        theme::sans(c.text_bright, theme::UI_SIZE)
    };
    let name = ellipsize_sans(&entry.name, width, theme::UI_SIZE, 400);
    if catalog {
        row.child(line(
            UiRect::new(left, rect.top + 7.0, left + width + 6.0, rect.top + 23.0),
            name,
            name_style,
        ))
        .child(line(
            UiRect::new(left, rect.top + 24.0, rect.right - 10.0, rect.top + 40.0),
            ellipsize_sans(
                &entry.tagline,
                rect.right - 10.0 - left,
                theme::SMALL + 1.0,
                400,
            ),
            theme::sans(c.text_muted, theme::SMALL + 1.0),
        ))
    } else {
        row.child(line(
            UiRect::new(left, rect.top + 6.0, left + width + 6.0, rect.top + 22.0),
            name,
            name_style,
        ))
    }
}

/// How a row looks: a fill when selected, a lighter one under the pointer.
fn row_look(selected: bool) -> Look {
    let c = theme::c();
    Look {
        fill: selected.then(|| widgets::blend(c.sidebar, c.accent, 0.12)),
        hover: if selected {
            widgets::blend(c.sidebar, c.accent, 0.16)
        } else {
            c.active_line
        },
        border: None,
        radius: 4.0,
    }
}
