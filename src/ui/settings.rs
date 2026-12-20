//! Settings page shown in its own editor tab.
//!
//! A search box sits on top. Below it is either the front page (recent changes and an index of
//! areas), one area, or the results of what was typed. Controls dispatch semantic commands;
//! app-level effects persist the values, so there is no separate apply/save step.

use lgui::core::{
    CursorIcon, EventPolicy, LogicalKey, NamedKey, UiElement, UiEventContext, UiId, WheelUnit, clip,
};
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, component, group, panel, text};

use crate::features::localization::tr;
use crate::features::settings::registry::{self, Area, Custom, Def, Kind, List, Value};
use crate::features::settings::search::{self, Hint, Query, Searchable, Suggestion};
use crate::features::update::About;
use crate::ui::components::input::{
    self, AccessInputOptions, InputBinding, InputState, InputStyle,
};
use crate::ui::components::{divider, scrollbar};
use crate::ui::fonts::FontSettings;
use crate::ui::popover;
use crate::ui::settings_binding::{Binding, Command, Frame, SettingsUiState};
use crate::ui::tabs::{TEXT_MARGIN, ellipsize, icon, measure};
use crate::ui::theme;

const MAX_PAGE_W: f32 = 720.0;
const PAGE_PAD_X: f32 = 32.0;
const TOP_PAD: f32 = 20.0;
const SEARCH_H: f32 = 28.0;
const HINT_H: f32 = 22.0;
const TOP_H: f32 = TOP_PAD + SEARCH_H + HINT_H + 10.0;
const BOTTOM_PAD: f32 = 48.0;
const HEADING_H: f32 = 46.0;
const GROUP_H: f32 = 34.0;
const BACK_H: f32 = 34.0;
const AREA_HEAD_H: f32 = 40.0;
const MESSAGE_H: f32 = 40.0;
const SUGGEST_H: f32 = 32.0;
const SUGGEST_FILTER_W: f32 = 150.0;
const MORE_H: f32 = 44.0;
const ROW_H: f32 = 58.0;
const CELL_H: f32 = 58.0;
const CELL_GAP: f32 = 12.0;
const CONTROL_GAP: f32 = 24.0;
pub(super) const RESET_W: f32 = 46.0;
const RECENT_SHOWN: usize = 5;
const RESULTS_SHOWN: usize = 20;
pub(super) const SWITCH_W: f32 = 30.0;
pub(super) const SWITCH_H: f32 = 16.0;
const KNOB: f32 = 12.0;
const SCROLL_STEP: f32 = 24.0;
const STEP_BUTTON_W: f32 = 26.0;
const STEP_VALUE_W: f32 = 64.0;
const STEPPER_W: f32 = STEP_BUTTON_W * 2.0 + STEP_VALUE_W;
const STEPPER_H: f32 = 26.0;
const SELECT_W: f32 = 150.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FontTarget {
    Editor,
    Terminal,
}

impl FontTarget {
    pub(super) fn get_frame(self, frame: &Frame) -> &FontSettings {
        match self {
            Self::Editor => &frame.prefs.editor_font,
            Self::Terminal => &frame.prefs.terminal_font,
        }
    }
}

/// A line-height percentage as a multiplier, e.g. 160 → "1.6", 155 → "1.55".
fn line_height_label(percent: i64) -> String {
    let (whole, hundredths) = (percent / 100, percent % 100);
    if hundredths % 10 == 0 {
        format!("{whole}.{}", hundredths / 10)
    } else {
        format!("{whole}.{hundredths:02}")
    }
}

/// One thing the page lists, top to bottom.
enum Item {
    Heading(&'static str),
    Back,
    AreaHead(Area),
    Group(&'static str),
    Row(&'static Def, Option<String>),
    Message(&'static str),
    Suggestion(Suggestion),
    More(Area, bool),
    Index(Vec<Area>),
    Version,
}

fn names_of(area: Area) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Vec::new();
    for def in registry::defs().iter().filter(|def| def.area == area) {
        let label = tr(def.label);
        if !names.contains(&label) {
            names.push(label);
        }
    }
    names
}

fn searchable(def: &'static Def) -> Searchable {
    Searchable {
        label: tr(def.label).to_owned(),
        desc: tr(def.desc).to_owned(),
        group: tr(def.group).to_owned(),
        area: tr(def.area.name()).to_owned(),
    }
}

fn crumb(def: &Def) -> String {
    if def.group.is_empty() {
        tr(def.area.name()).to_owned()
    } else {
        format!("{} \u{b7} {}", tr(def.area.name()), tr(def.group))
    }
}

fn items(app: &Frame) -> Vec<Item> {
    let query = Query::parse(&app.query);
    // Filters the word being typed could become sit above whatever it finds.
    let mut list = Vec::new();
    let suggestions = search::suggestions(&app.query);
    if !suggestions.is_empty() {
        list.push(Item::Heading("Filters"));
        list.extend(suggestions.into_iter().map(Item::Suggestion));
    }
    if !query.is_empty() {
        let recent: Vec<&str> = app.recent.to_vec();
        let found = search::find(&query, &app.prefs, &recent, searchable);
        if found.is_empty() {
            list.push(Item::Message("No settings match."));
        } else {
            list.extend(
                found
                    .into_iter()
                    .take(RESULTS_SHOWN)
                    .map(|def| Item::Row(def, Some(crumb(def)))),
            );
        }
        return list;
    }
    if !list.is_empty() {
        return list;
    }
    let Some(area) = app.area else {
        let mut list = vec![Item::Heading("Recent")];
        let recent: Vec<_> = app
            .recent
            .iter()
            .filter_map(|key| registry::find(key))
            .filter(|def| def.is_changed(&app.prefs))
            .take(RECENT_SHOWN)
            .collect();
        if recent.is_empty() {
            list.push(Item::Message("Settings you change show up here."));
        }
        list.extend(recent.into_iter().map(|def| Item::Row(def, None)));
        list.push(Item::Heading("All settings"));
        list.push(Item::Index(Area::ALL.to_vec()));
        return list;
    };
    let mut list = vec![Item::Back, Item::AreaHead(area)];
    let defs: Vec<_> = registry::defs()
        .iter()
        .filter(|def| def.area == area)
        .collect();
    let expanded = app.more.contains(&area);
    let push_rows = |list: &mut Vec<Item>, advanced: bool| {
        let mut last = None;
        for def in defs.iter().filter(|def| def.advanced == advanced) {
            if last != Some(def.group) && !def.group.is_empty() {
                list.push(Item::Group(def.group));
            }
            last = Some(def.group);
            list.push(Item::Row(def, None));
        }
    };
    push_rows(&mut list, false);
    if defs.iter().any(|def| def.advanced) {
        list.push(Item::More(area, expanded));
        if expanded {
            push_rows(&mut list, true);
        }
    }
    if area == Area::Updates {
        list.push(Item::Version);
    }
    list.push(Item::Heading("Other settings"));
    list.push(Item::Index(
        Area::ALL
            .into_iter()
            .filter(|other| *other != area)
            .collect(),
    ));
    list
}

fn columns(page_w: f32) -> usize {
    if page_w >= 480.0 { 2 } else { 1 }
}

fn item_height(item: &Item, app: &Frame, page_w: f32) -> f32 {
    match item {
        Item::Heading(_) => HEADING_H,
        Item::Back => BACK_H,
        Item::AreaHead(_) => AREA_HEAD_H,
        Item::Group(_) => GROUP_H,
        Item::Message(_) => MESSAGE_H,
        Item::Suggestion(_) => SUGGEST_H,
        Item::More(..) => MORE_H,
        Item::Version => ROW_H,
        Item::Index(areas) => {
            let rows = areas.len().div_ceil(columns(page_w));
            rows as f32 * (CELL_H + CELL_GAP)
        }
        Item::Row(def, _) => match def.kind {
            Kind::Custom(Custom::EditorFontFamily) => {
                super::settings_font::height(FontTarget::Editor, app)
            }
            Kind::Custom(Custom::TerminalFontFamily) => {
                super::settings_font::height(FontTarget::Terminal, app)
            }
            Kind::Custom(Custom::DefaultShell) => {
                crate::ui::terminal::settings::height(&app.profile, &app.terminal_ui)
            }
            Kind::List(list) => super::settings_list::height(list, app),
            _ => ROW_H,
        },
    }
}

fn content_height(app: &Frame, page_w: f32) -> f32 {
    items(app)
        .iter()
        .map(|item| item_height(item, app, page_w))
        .sum::<f32>()
        + BOTTOM_PAD
}

/// `id` is the surface id of the pane: the focused pane's carries the keyboard, so a page
/// opened where an editor had it keeps it instead of leaving the keys with nothing.
pub fn render(rect: UiRect, state: Binding, id: UiId) -> Element {
    let app = state.frame();
    let page_w = (rect.width() - PAGE_PAD_X * 2.0).clamp(0.0, MAX_PAGE_W);
    let page_left = rect.left + (rect.width() - page_w) / 2.0;
    let page_right = page_left + page_w;
    let view = UiRect::new(rect.left, rect.top + TOP_H, rect.right, rect.bottom);
    let content_h = content_height(&app, page_w);
    let max_scroll = (content_h - view.height()).max(0.0);
    let scroll_y = app.scroll.1.clamp(0.0, max_scroll);

    let wheel_state = state.clone();
    let mut page = Element::new(move |cx| {
        UiElement::panel(id.clone(), rect, VisualStyle::filled(theme::c().bg)).children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .on_wheel(move |cx, delta| {
        let step = match delta.unit {
            WheelUnit::Lines => delta.y * SCROLL_STEP * 3.0,
            WheelUnit::Pixels => delta.y,
        };
        wheel_state.run(Command::Scroll {
            delta: step,
            max: max_scroll,
        });
        cx.stop_propagation();
    });

    let mut body = group(view);
    let mut top = view.top - scroll_y;
    let mut font_rows = Vec::new();
    let mut open_select = None;
    let mut open_encodings = None;
    for item in items(&app) {
        let height = item_height(&item, &app, page_w);
        let row = UiRect::new(page_left, top, page_right, top + height);
        let is_font = matches!(
            &item,
            Item::Row(def, _) if matches!(
                def.kind,
                Kind::Custom(Custom::EditorFontFamily | Custom::TerminalFontFamily)
            )
        );
        if let Item::Row(def, _) = &item {
            if matches!(def.kind, Kind::Choice(_)) && app.select == Some(def.key) {
                open_select = Some((*def, row));
            }
            if matches!(def.kind, Kind::List(List::Encodings)) && app.select == Some(def.key) {
                open_encodings = Some(super::settings_list::add_encoding_rect(row, &app));
            }
            match def.kind {
                Kind::Custom(Custom::EditorFontFamily) => font_rows.push((FontTarget::Editor, row)),
                Kind::Custom(Custom::TerminalFontFamily) => {
                    font_rows.push((FontTarget::Terminal, row));
                }
                _ => {}
            }
        }
        top += height;
        // Rows far outside the view are not built, except font rows whose list floats over
        // their neighbours.
        if !is_font && (row.bottom < view.top - 8.0 || row.top > view.bottom + 8.0) {
            continue;
        }
        body = body.child(draw_item(item, row, &app, &state));
    }
    // The open "Add font" list floats over the rows, so it is added last.
    for (target, row) in font_rows {
        if let Some(list) = super::settings_font::popover(view, row, target, &app, state.clone()) {
            body = body.child(list);
        }
    }

    page = page.child(clip(view, 0.0, 0.0).child(body));
    page = page.child(search_box(
        UiRect::new(
            page_left,
            rect.top + TOP_PAD,
            page_right,
            rect.top + TOP_PAD + SEARCH_H,
        ),
        &app.query,
        state.clone(),
    ));
    page = page.child(filter_hints(
        UiRect::new(
            page_left,
            rect.top + TOP_PAD + SEARCH_H + 4.0,
            page_right,
            rect.top + TOP_PAD + SEARCH_H + 4.0 + HINT_H,
        ),
        &state,
    ));
    if let Some(thumb) = scrollbar::PageThumb::new(view, content_h, scroll_y) {
        page = page.child(scrollbar_thumb(thumb, &state));
    }
    if let Some((def, row)) = open_select {
        page = page.child(select_list(
            rect,
            def,
            control_rect(row, SELECT_W),
            &app,
            &state,
        ));
    }
    if let Some(anchor) = open_encodings {
        page = page.child(encoding_list(rect, anchor, &app, &state));
    }
    clip(rect, 0.0, 0.0).child(page)
}

/// The draggable thumb over the page's right edge; the track stays invisible.
fn scrollbar_thumb(thumb: scrollbar::PageThumb, state: &Binding) -> Element {
    let (down, drag, up) = (state.clone(), state.clone(), state.clone());
    thumb.element(
        "settings-scrollbar-thumb",
        move |grab| down.ui.update(|ui| ui.scrollbar_grab = Some(grab)),
        move |y| {
            if let Some(grab) = drag.ui.get().scrollbar_grab {
                drag.run(Command::ScrollTo {
                    offset: thumb.scroll_at(y, grab),
                });
            }
        },
        move || up.ui.update(|ui| ui.scrollbar_grab = None),
    )
}

/// The box that searches every setting; Escape clears it.
fn search_box(rect: UiRect, query: &str, state: Binding) -> Element {
    type Read = fn(&SettingsUiState) -> &InputState;
    type Write = fn(&mut SettingsUiState) -> &mut InputState;
    let (read, write): (Read, Write) = (|ui| &ui.query, |ui| &mut ui.query);
    // Tab types in the first suggestion; the input leaves Tab alone, so it reaches this box.
    let first = search::suggestions(query)
        .first()
        .map(|suggestion| search::accept(query, &suggestion.filter));
    let accept = state.clone();
    theme::bordered(rect, theme::c().surface, theme::c().border, 4.0, 1.0)
        .on_key_down(move |cx, event| {
            let plain = !(event.modifiers.ctrl()
                || event.modifiers.alt()
                || event.modifiers.meta()
                || event.modifiers.shift());
            if let (true, Some(typed), LogicalKey::Named(NamedKey::Tab)) =
                (plain, &first, &event.key)
            {
                accept.run(Command::SetQuery(typed.clone()));
                cx.prevent_default();
                cx.stop_propagation();
            }
        })
        .child(
            component(
                UiRect::new(
                    rect.left + 8.0,
                    rect.top + 1.0,
                    (rect.right - 8.0).max(rect.left + 8.0),
                    rect.bottom - 1.0,
                ),
                move |cx, &inner| {
                    let id = cx.use_stable_id();
                    let focus = cx.focus_handle(id.clone());
                    let cancel = state.clone();
                    let focused = state.clone();
                    input::render_access(
                        inner,
                        id,
                        focus,
                        InputBinding::new_access(state.ui.clone(), read, write),
                        AccessInputOptions {
                            label: tr("Search settings"),
                            placeholder: tr("Search settings"),
                            style: InputStyle {
                                text: theme::mono(theme::c().text, theme::UI_SIZE),
                                placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                                caret: theme::c().text,
                                selection: theme::c().selection,
                            },
                            on_submit: None,
                            on_cancel: Some(std::sync::Arc::new(move || {
                                cancel.run(Command::ClearQuery);
                            })),
                            on_blur: None,
                        },
                    )
                    .on_focus(move |_| focused.run(Command::FontFocus))
                },
            )
            .key("settings-search"),
        )
}

/// "Filters @changed #editor …": what the box understands, each one a click away.
fn filter_hints(row: UiRect, state: &Binding) -> Element {
    let c = theme::c();
    let mut left = row.left;
    let label = tr("Filters");
    let mut element = group(row).child(text(
        UiRect::new(
            left,
            row.top,
            left + measure(label, theme::SMALL + 1.0, 400) + TEXT_MARGIN,
            row.bottom,
        ),
        label,
        theme::sans(c.text_faint, theme::SMALL + 1.0),
    ));
    left += measure(label, theme::SMALL + 1.0, 400) + 12.0;
    // Whole filters go in as they are; "#" only starts one, so the areas are suggested.
    let hints = [
        ("@changed", tr("what you changed"), "@changed "),
        ("@recent", tr("latest first"), "@recent "),
        ("@on", tr("switches that are on"), "@on "),
        ("#", tr("pick an area"), "#"),
    ];
    for (n, (filter, meaning, typed)) in hints.into_iter().enumerate() {
        let width = measure(filter, theme::SMALL + 1.0, 400) + TEXT_MARGIN;
        let meaning_w = measure(meaning, theme::SMALL + 1.0, 400) + TEXT_MARGIN;
        let cell = UiRect::new(left, row.top, left + width + 6.0 + meaning_w, row.bottom);
        if cell.right > row.right {
            break;
        }
        let click = state.clone();
        let query = typed.to_owned();
        element = element.child(
            panel(cell, VisualStyle::default())
                .key(format!("settings-filter-{n}"))
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move || click.run(Command::SetQuery(query.clone())))
                .child(text(
                    UiRect::new(cell.left, cell.top, cell.left + width, cell.bottom),
                    filter,
                    theme::mono(c.text_dim, theme::SMALL + 1.0),
                ))
                .child(text(
                    UiRect::new(cell.left + width + 6.0, cell.top, cell.right, cell.bottom),
                    meaning,
                    theme::sans(c.text_faint, theme::SMALL + 1.0),
                )),
        );
        left = cell.right + 14.0;
    }
    element
}

/// A filter the word being typed could become; a click, or Tab for the first, types it in.
fn suggestion_row(row: UiRect, suggestion: Suggestion, app: &Frame, state: &Binding) -> Element {
    let c = theme::c();
    let first = search::suggestions(&app.query).first() == Some(&suggestion);
    let meaning = match suggestion.hint {
        Hint::State(meaning) => tr(meaning).to_owned(),
        Hint::Area(area) => {
            let count = registry::defs()
                .iter()
                .filter(|def| def.area == area)
                .count();
            format!("{} \u{b7} {count}", tr(area.name()))
        }
    };
    let typed = search::accept(&app.query, &suggestion.filter);
    let click = state.clone();
    let mut element = panel(row, VisualStyle::default())
        .key(format!("settings-suggestion-{}", suggestion.filter))
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || click.run(Command::SetQuery(typed.clone())))
        .child(text(
            UiRect::new(row.left, row.top, row.left + SUGGEST_FILTER_W, row.bottom),
            suggestion.filter,
            theme::mono(c.text, theme::UI_SIZE),
        ))
        .child(text(
            UiRect::new(
                row.left + SUGGEST_FILTER_W,
                row.top,
                (row.right - 48.0).max(row.left + SUGGEST_FILTER_W),
                row.bottom,
            ),
            meaning,
            theme::sans(c.text_dim, theme::UI_SIZE),
        ));
    if first {
        let mut style = theme::mono(c.text_faint, theme::SMALL);
        style.align = TextAlign::Right;
        element = element.child(text(
            UiRect::new(row.right - 48.0, row.top, row.right, row.bottom),
            tr("Tab"),
            style,
        ));
    }
    element
}

fn draw_item(item: Item, row: UiRect, app: &Frame, state: &Binding) -> Element {
    let c = theme::c();
    match item {
        Item::Heading(title) => {
            let title = tr(title).to_uppercase();
            let line = UiRect::new(row.left, row.bottom - 22.0, row.right, row.bottom);
            group(row)
                .child(text(
                    UiRect::new(row.left, row.bottom - 22.0, row.right, row.bottom - 4.0),
                    title,
                    theme::mono(c.text_dim, theme::SMALL).tracking(0.8),
                ))
                .child(divider::bottom_pixel(line, c.border))
        }
        Item::Message(message) => group(row).child(text(
            UiRect::new(row.left, row.top + 10.0, row.right, row.bottom),
            tr(message),
            theme::sans(c.text_dim, theme::UI_SIZE),
        )),
        Item::Suggestion(suggestion) => suggestion_row(row, suggestion, app, state),
        Item::Back => back_button(row, state.clone()),
        Item::AreaHead(area) => group(row).child(text(
            UiRect::new(row.left, row.top + 4.0, row.right, row.bottom),
            tr(area.name()),
            theme::mono_bold(c.text_bright, 18.0),
        )),
        Item::Group(name) => group(row).child(text(
            UiRect::new(row.left, row.top + 14.0, row.right, row.bottom),
            tr(name).to_uppercase(),
            theme::mono(c.text_dim, theme::SMALL).tracking(0.8),
        )),
        Item::More(area, expanded) => more_button(row, area, expanded, state.clone()),
        Item::Index(areas) => index(row, &areas, state),
        Item::Version => version_row(row, app.about.clone(), state.clone()),
        Item::Row(def, crumb) => setting_row(row, def, crumb, app, state.clone()),
    }
}

fn back_button(row: UiRect, state: Binding) -> Element {
    let label = tr("Settings");
    let width = 22.0 + measure(label, theme::UI_SIZE, 400) + TEXT_MARGIN;
    let button = UiRect::new(
        row.left - 4.0,
        row.top + 4.0,
        row.left - 4.0 + width + 8.0,
        row.bottom - 4.0,
    );
    let color = theme::c().accent;
    panel(button, VisualStyle::default())
        .key("settings-back")
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || state.run(Command::OpenArea(None)))
        .child(icon(
            UiId::owned("settings-back-icon"),
            "arrow-left",
            theme::icon_rect(UiRect::new(
                button.left + 4.0,
                button.top,
                button.left + 22.0,
                button.bottom,
            )),
            color,
        ))
        .child(text(
            UiRect::new(button.left + 24.0, button.top, button.right, button.bottom),
            label,
            theme::sans(color, theme::UI_SIZE),
        ))
}

fn more_button(row: UiRect, area: Area, expanded: bool, state: Binding) -> Element {
    let label = if expanded {
        tr("Show fewer settings")
    } else {
        tr("Show more settings")
    };
    let width = 22.0 + measure(label, theme::UI_SIZE, 400) + TEXT_MARGIN;
    let button = UiRect::new(row.left, row.top + 10.0, row.left + width, row.bottom - 8.0);
    let color = theme::c().accent;
    panel(button, VisualStyle::default())
        .key("settings-more")
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || state.run(Command::ToggleMore(area)))
        .child(icon(
            UiId::owned("settings-more-icon"),
            if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            },
            theme::icon_rect(UiRect::new(
                button.left,
                button.top,
                button.left + 18.0,
                button.bottom,
            )),
            color,
        ))
        .child(text(
            UiRect::new(button.left + 20.0, button.top, button.right, button.bottom),
            label,
            theme::sans(color, theme::UI_SIZE),
        ))
}

/// Areas as a grid: the name, and below it what the area holds, so the whole inventory can be
/// read without opening anything.
fn index(row: UiRect, areas: &[Area], state: &Binding) -> Element {
    let c = theme::c();
    let cols = columns(row.width());
    let cell_w = (row.width() - CELL_GAP * (cols as f32 - 1.0)) / cols as f32;
    let mut element = group(row);
    for (n, area) in areas.iter().copied().enumerate() {
        let (r, col) = (n / cols, n % cols);
        let left = row.left + col as f32 * (cell_w + CELL_GAP);
        let cell = UiRect::new(
            left,
            row.top + r as f32 * (CELL_H + CELL_GAP),
            left + cell_w,
            row.top + r as f32 * (CELL_H + CELL_GAP) + CELL_H,
        );
        let mut names = names_of(area);
        let more = names.len() > 6;
        names.truncate(6);
        let mut list = names.join(", ");
        if more {
            list.push_str(", \u{2026}");
        }
        let list = ellipsize(&list, cell_w - 8.0, theme::SMALL + 1.0, 400);
        let click = state.clone();
        element = element.child(
            panel(cell, VisualStyle::default())
                .key(format!("settings-area-{}", area.id()))
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move || click.run(Command::OpenArea(Some(area))))
                .child(text(
                    UiRect::new(cell.left, cell.top + 8.0, cell.right, cell.top + 28.0),
                    tr(area.name()),
                    theme::sans(c.accent, theme::UI_SIZE + 1.0),
                ))
                .child(text(
                    UiRect::new(cell.left, cell.top + 30.0, cell.right, cell.top + 50.0),
                    list,
                    theme::sans(c.text_dim, theme::SMALL + 1.0),
                )),
        );
    }
    element
}

/// The running version and update status, with "Check now" or the same
/// update action as the title bar button on the right.
fn version_row(row: UiRect, about: About, state: Binding) -> Element {
    let action = about.action;
    let action_w = action.as_ref().map_or(0.0, |action| {
        measure(&action.label, theme::UI_SIZE, 400) + TEXT_MARGIN
    });
    let text_right = (row.right - action_w - CONTROL_GAP).max(row.left);
    let mut element = panel(row, VisualStyle::default())
        .child(text(
            UiRect::new(row.left, row.top + 11.0, text_right, row.top + 29.0),
            tr("Version"),
            theme::sans(theme::c().text, theme::UI_SIZE),
        ))
        .child(text(
            UiRect::new(row.left, row.top + 30.0, text_right, row.top + 48.0),
            about.detail,
            theme::sans(theme::c().text_dim, theme::SMALL + 1.0),
        ))
        .child(divider::bottom_pixel(row, theme::c().active_line));
    if let Some(action) = action {
        let link = UiRect::new(
            row.right - action_w,
            row.top + 11.0,
            row.right,
            row.top + 29.0,
        );
        let color = if action.actionable {
            theme::c().accent
        } else {
            theme::c().text_dim
        };
        let mut style = theme::sans(color, theme::UI_SIZE);
        style.align = TextAlign::Right;
        let mut button = panel(link, VisualStyle::default()).key("settings-update-action");
        if action.actionable {
            button = button
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move |cx: &mut UiEventContext| {
                    if state.activate_update() {
                        let _ = cx.window().request_close();
                    }
                });
        }
        element = element.child(button.child(text(link, action.label, style)));
    }
    element
}

/// Width the control of `def` occupies at the right of its row.
fn control_width(def: &Def) -> f32 {
    match def.kind {
        Kind::Switch => SWITCH_W,
        Kind::Number { .. } => STEPPER_W,
        Kind::Choice(_) => SELECT_W,
        Kind::Custom(_) => STEPPER_W + 62.0,
        Kind::List(_) => 0.0,
    }
}

fn setting_row(
    row: UiRect,
    def: &'static Def,
    crumb: Option<String>,
    app: &Frame,
    state: Binding,
) -> Element {
    if let Kind::List(list) = def.kind {
        return super::settings_list::render(row, def, list, app, state);
    }
    match def.kind {
        Kind::Custom(Custom::DefaultShell) => {
            return crate::ui::terminal::settings::render(row, state.profile.clone());
        }
        Kind::Custom(Custom::EditorFontFamily) => {
            return super::settings_font::render(row, FontTarget::Editor, app, state);
        }
        Kind::Custom(Custom::TerminalFontFamily) => {
            return super::settings_font::render(row, FontTarget::Terminal, app, state);
        }
        _ => {}
    }
    let c = theme::c();
    let control_w = control_width(def);
    let control_left = row.right - control_w;
    let has_reset = !matches!(def.kind, Kind::Custom(_));
    let reset_left = control_left - 8.0 - RESET_W;
    let text_right =
        (if has_reset { reset_left } else { control_left } - CONTROL_GAP).max(row.left);

    let label = tr(def.label);
    let mut element = panel(row, VisualStyle::default());
    element = element.child(text(
        UiRect::new(row.left, row.top + 11.0, text_right, row.top + 29.0),
        label,
        theme::sans(c.text, theme::UI_SIZE),
    ));
    if let Some(crumb) = crumb {
        let left = row.left + measure(label, theme::UI_SIZE, 400) + 8.0;
        element = element.child(text(
            UiRect::new(left, row.top + 12.0, text_right.max(left), row.top + 29.0),
            ellipsize(
                &crumb,
                (text_right - left).max(0.0),
                theme::SMALL + 1.0,
                400,
            ),
            theme::sans(c.text_faint, theme::SMALL + 1.0),
        ));
    }
    element = element.child(text(
        UiRect::new(row.left, row.top + 30.0, text_right, row.top + 48.0),
        ellipsize(
            tr(def.desc),
            (text_right - row.left).max(0.0),
            theme::SMALL + 1.0,
            400,
        ),
        theme::sans(c.text_dim, theme::SMALL + 1.0),
    ));
    element = element.child(divider::bottom_pixel(row, c.active_line));

    if has_reset && def.is_changed(&app.prefs) {
        let slot = UiRect::new(reset_left, row.top, reset_left + RESET_W, row.bottom);
        let click = state.clone();
        let key = def.key;
        let mut style = theme::sans(c.accent, theme::UI_SIZE);
        style.align = TextAlign::Center;
        element = element.child(
            panel(slot, VisualStyle::default())
                .key(format!("settings-reset-{key}"))
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move |cx: &mut UiEventContext| {
                    click.run(Command::Reset(key));
                    cx.stop_propagation();
                })
                .child(text(slot, tr("Reset"), style)),
        );
    }

    let value = def.get(&app.prefs);
    let center = |height: f32| row.top + (row.height() - height) / 2.0;
    match (def.kind, value) {
        (Kind::Switch, Value::Bool(on)) => {
            let key = def.key;
            // The whole row is the hit target, like a native settings list.
            element = element
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move || state.run(Command::Set(key, Value::Bool(!on))))
                .child(switch(
                    UiRect::new(
                        control_left,
                        center(SWITCH_H),
                        row.right,
                        center(SWITCH_H) + SWITCH_H,
                    ),
                    on,
                ));
        }
        (
            Kind::Number {
                min,
                max,
                step,
                unit,
                ratio,
                ..
            },
            Value::Int(n),
        ) => {
            let shown = if ratio {
                line_height_label(n)
            } else if unit.is_empty() {
                n.to_string()
            } else {
                format!("{n} {unit}")
            };
            element = element.child(stepper(
                UiRect::new(
                    control_left,
                    center(STEPPER_H),
                    row.right,
                    center(STEPPER_H) + STEPPER_H,
                ),
                def.key,
                shown,
                (n > min, n < max),
                (
                    registry::stepped(n, min, step, false),
                    registry::stepped(n, min, step, true),
                ),
                state,
            ));
        }
        (Kind::Choice(options), Value::Text(current)) => {
            element = element.child(select(
                UiRect::new(
                    control_left,
                    center(STEPPER_H),
                    row.right,
                    center(STEPPER_H) + STEPPER_H,
                ),
                def.key,
                options,
                &current,
                state,
            ));
        }
        (Kind::Custom(Custom::UiScale), _) => {
            element = element.child(scale_picker(
                UiRect::new(
                    control_left,
                    center(STEPPER_H),
                    row.right,
                    center(STEPPER_H) + STEPPER_H,
                ),
                app.prefs.ui_scale,
                state,
            ));
        }
        _ => {}
    }
    element
}

/// The control of a row, vertically centred at its right end.
fn control_rect(row: UiRect, width: f32) -> UiRect {
    let top = row.top + (row.height() - STEPPER_H) / 2.0;
    UiRect::new(row.right - width, top, row.right, top + STEPPER_H)
}

/// A closed choice list showing the current option; pressing it opens [`select_list`].
fn select(
    rect: UiRect,
    key: &'static str,
    options: &'static [(&'static str, &'static str)],
    current: &str,
    state: Binding,
) -> Element {
    let c = theme::c();
    let label = options
        .iter()
        .find(|(id, _)| *id == current)
        .map_or("", |(_, label)| tr(label));
    let label = ellipsize(label, rect.width() - 30.0, theme::UI_SIZE, 400);
    theme::bordered(rect, c.surface, c.border, 4.0, 1.0)
        .key(format!("settings-select-{key}"))
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move |cx: &mut UiEventContext| {
            state.run(Command::ToggleSelect(key));
            cx.stop_propagation();
        })
        .child(text(
            UiRect::new(rect.left + 8.0, rect.top, rect.right - 22.0, rect.bottom),
            label,
            theme::sans(c.text, theme::UI_SIZE),
        ))
        .child(icon(
            UiId::owned(format!("settings-select-{key}-chevron")),
            "chevron-down",
            theme::icon_rect(UiRect::new(
                rect.right - 22.0,
                rect.top,
                rect.right - 4.0,
                rect.bottom,
            )),
            c.text_dim,
        ))
}

const OPTION_H: f32 = 26.0;

/// The options of an open choice list, under its control, the current one in the accent colour.
fn select_list(
    viewport: UiRect,
    def: &'static Def,
    anchor: UiRect,
    app: &Frame,
    state: &Binding,
) -> Element {
    let Kind::Choice(options) = def.kind else {
        return group(viewport);
    };
    let current = match def.get(&app.prefs) {
        Value::Text(id) => id,
        _ => String::new(),
    };
    let key = def.key;
    option_list(
        viewport,
        anchor,
        options.to_vec(),
        &current,
        key,
        std::sync::Arc::new(move |id| Command::Set(key, Value::Text(id.to_owned()))),
        state,
    )
}

/// The encodings that can still be added, under the button that opened the list.
fn encoding_list(viewport: UiRect, anchor: UiRect, app: &Frame, state: &Binding) -> Element {
    option_list(
        viewport,
        anchor,
        List::available_encodings(&app.prefs),
        "",
        "encoding.candidates",
        std::sync::Arc::new(|id| Command::AddEncoding(id.to_owned())),
        state,
    )
}

/// A card of options under `anchor`; `pick` turns the chosen id into the command to run.
fn option_list(
    viewport: UiRect,
    anchor: UiRect,
    options: Vec<(&'static str, &'static str)>,
    current: &str,
    key: &'static str,
    pick: std::sync::Arc<dyn Fn(&'static str) -> Command + Send + Sync>,
    state: &Binding,
) -> Element {
    let widest = options
        .iter()
        .map(|(_, label)| measure(tr(label), theme::UI_SIZE, 400))
        .fold(0.0, f32::max);
    let width = (widest + 2.0 * 10.0 + TEXT_MARGIN).max(anchor.width());
    let height = options.len().max(1) as f32 * OPTION_H + 2.0 * popover::PAD;
    let close = state.clone();
    popover::Popover::new(
        viewport,
        anchor,
        popover::Placement {
            side: popover::Side::Below,
            align: if anchor.width() < 100.0 {
                popover::Align::Start
            } else {
                popover::Align::End
            },
        },
        (width, height),
        std::sync::Arc::new(move || close.run(Command::CloseSelect)),
    )
    .trigger(anchor)
    .render("settings-select-list", |inner| {
        if options.is_empty() {
            return vec![Element::from(text(
                UiRect::new(
                    inner.left + 10.0,
                    inner.top,
                    inner.right,
                    inner.top + OPTION_H,
                ),
                tr("Nothing left to add."),
                theme::sans(theme::c().text_dim, theme::UI_SIZE),
            ))];
        }
        options
            .iter()
            .enumerate()
            .map(|(n, (id, label))| {
                let option = UiRect::new(
                    inner.left,
                    inner.top + n as f32 * OPTION_H,
                    inner.right,
                    inner.top + (n + 1) as f32 * OPTION_H,
                );
                let chosen = *id == current;
                let (click, pick, id) = (state.clone(), pick.clone(), *id);
                panel(option, VisualStyle::default())
                    .key(format!("settings-option-{key}-{id}"))
                    .event_policy(EventPolicy::INTERACTIVE)
                    .cursor(CursorIcon::Pointer)
                    .on_click(move || click.run(pick(id)))
                    .child(text(
                        UiRect::new(option.left + 10.0, option.top, option.right, option.bottom),
                        tr(label),
                        theme::sans(
                            if chosen {
                                theme::c().accent
                            } else {
                                theme::c().text
                            },
                            theme::UI_SIZE,
                        ),
                    ))
            })
            .collect()
    })
}

fn scale_picker(rect: UiRect, percent: Option<u16>, state: Binding) -> Element {
    use crate::features::settings::scale;
    let percent = scale::clamped(percent);
    let value = percent.map_or_else(|| tr("Auto").to_owned(), |value| format!("{value}%"));
    let stepper = UiRect::new(rect.left, rect.top, rect.left + STEPPER_W, rect.bottom);
    let mut value_style = theme::mono(theme::c().text, theme::UI_SIZE);
    value_style.align = TextAlign::Center;
    let mut element = theme::bordered(stepper, theme::c().surface, theme::c().border, 4.0, 1.0)
        .child(text(
            UiRect::new(
                stepper.left + STEP_BUTTON_W,
                rect.top,
                stepper.right - STEP_BUTTON_W,
                rect.bottom,
            ),
            value,
            value_style,
        ));
    for up in [false, true] {
        let enabled = percent.is_none_or(|value| {
            if up {
                value < scale::MAX
            } else {
                value > scale::MIN
            }
        });
        let left = if up {
            stepper.right - STEP_BUTTON_W
        } else {
            stepper.left
        };
        let button = UiRect::new(left, rect.top, left + STEP_BUTTON_W, rect.bottom);
        let mut style = theme::mono(
            if enabled {
                theme::c().text
            } else {
                theme::c().text_ghost
            },
            theme::UI_SIZE + 2.0,
        );
        style.align = TextAlign::Center;
        let mut control = panel(button, VisualStyle::default())
            .key(if up {
                "settings-ui-scale-up"
            } else {
                "settings-ui-scale-down"
            })
            .child(text(button, if up { "+" } else { "\u{2212}" }, style));
        if enabled {
            let state = state.clone();
            control = control
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move || state.run(Command::UiScaleStep(up)));
        }
        element = element.child(control);
    }
    let reset = UiRect::new(stepper.right + 8.0, rect.top, rect.right, rect.bottom);
    let mut style = theme::sans(
        if percent.is_some() {
            theme::c().accent
        } else {
            theme::c().text_ghost
        },
        theme::UI_SIZE,
    );
    style.align = TextAlign::Center;
    let mut reset = panel(reset, VisualStyle::default())
        .key("settings-ui-scale-reset")
        .child(text(reset, tr("Reset"), style));
    if percent.is_some() {
        reset = reset
            .event_policy(EventPolicy::INTERACTIVE)
            .cursor(CursorIcon::Pointer)
            .on_click(move || state.run(Command::UiScaleReset));
    }
    element.child(reset)
}

/// `[−] value [+]` for a numeric setting. `(down, up)` are the values the buttons write.
fn stepper(
    rect: UiRect,
    key: &'static str,
    shown: String,
    (can_down, can_up): (bool, bool),
    (down, up): (i64, i64),
    state: Binding,
) -> Element {
    let mut value_style = theme::mono(theme::c().text, theme::UI_SIZE);
    value_style.align = TextAlign::Center;
    let mut element =
        theme::bordered(rect, theme::c().surface, theme::c().border, 4.0, 1.0).child(text(
            UiRect::new(
                rect.left + STEP_BUTTON_W,
                rect.top,
                rect.right - STEP_BUTTON_W,
                rect.bottom,
            ),
            shown,
            value_style,
        ));
    for (is_up, enabled, target) in [(false, can_down, down), (true, can_up, up)] {
        let button = if is_up {
            UiRect::new(
                rect.right - STEP_BUTTON_W,
                rect.top,
                rect.right,
                rect.bottom,
            )
        } else {
            UiRect::new(rect.left, rect.top, rect.left + STEP_BUTTON_W, rect.bottom)
        };
        let mut glyph_style = theme::mono(
            if enabled {
                theme::c().text
            } else {
                theme::c().text_ghost
            },
            theme::UI_SIZE + 2.0,
        );
        glyph_style.align = TextAlign::Center;
        let mut control = panel(button, VisualStyle::default())
            .key(format!(
                "settings-step-{key}-{}",
                if is_up { "up" } else { "down" }
            ))
            .child(text(
                button,
                if is_up { "+" } else { "\u{2212}" },
                glyph_style,
            ));
        if enabled {
            let step_state = state.clone();
            control = control
                .event_policy(EventPolicy::INTERACTIVE)
                .cursor(CursorIcon::Pointer)
                .on_click(move || step_state.run(Command::Set(key, Value::Int(target))));
        }
        element = element.child(control);
    }
    element
}

pub(super) fn switch(rect: UiRect, on: bool) -> Element {
    let track = if on {
        theme::c().accent
    } else {
        theme::c().text_ghost
    };
    let inset = (SWITCH_H - KNOB) / 2.0;
    let knob_left = if on {
        rect.right - inset - KNOB
    } else {
        rect.left + inset
    };
    panel(rect, VisualStyle::filled(track).radius(SWITCH_H / 2.0)).child(panel(
        UiRect::new(
            knob_left,
            rect.top + inset,
            knob_left + KNOB,
            rect.top + inset + KNOB,
        ),
        VisualStyle::filled(if on {
            theme::c().on_accent
        } else {
            theme::c().text_muted
        })
        .radius(KNOB / 2.0),
    ))
}
