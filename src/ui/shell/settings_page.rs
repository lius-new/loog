//! The Settings page: a search box, what was changed lately and an index of the
//! areas; each area lists its settings directly.

use crate::domain::notification_center::Severity;
use super::font_stack::{FontAct, FontTarget, Fonts};
use super::controls::{link, plate, styled_face, theme};
use super::settings_cards::{list_height, Cards};
use super::super::kit::{text_top, Field};
use super::super::palette::{Choice, Item as PaletteItem, Palette};
use super::*;
use loog_render::Font;
use crate::features::settings::font::join_stack;
use crate::features::settings::registry::{self, Area, Custom, Def, Kind, List, Value};
use crate::features::settings::scale;
use crate::features::settings::search::{self, Hint, Query, Searchable, Suggestion};
use crate::features::settings::theme_id::ThemeId;
use crate::features::terminal::ShellKind;
use crate::infrastructure::settings_filesystem;
use crate::features::localization::{tr, tr_with};
use crate::features::extensions::settings::Section;
use super::settings_extensions;
use loog_ui::forms::{ButtonStyle, Size, Variant};

const PAGE_WIDTH: f32 = 720.0;
const PAGE_PAD: f32 = 32.0;
const SEARCH_H: f32 = 28.0;
const HINT_H: f32 = 22.0;
const BOTTOM: f32 = 48.0;
const ROW: f32 = 58.0;
pub(super) const CELL: f32 = 58.0;
pub(super) const CELL_GAP: f32 = 12.0;
/// Between the rule of a heading and the fill of the first area under it.
pub(super) const INDEX_TOP: f32 = 8.0;
const RECENT_SHOWN: usize = 5;
const RESULTS_SHOWN: usize = 20;
const RECENT_KEPT: usize = 20;
const RECENT_FILE: &str = "recent_settings.json";

/// The settings something in the window acts on. The page says so of the rest
/// rather than offering a control that seems to work.
const EFFECTIVE: [&str; 32] = [
    "ui_scale",
    "ui_font_family",
    "smooth_caret",
    "caret_motion",
    "caret_blink",
    "caret_squash",
    "caret_landing",
    "default_shell",
    "editor.fold_by_indent",
    "editor.soft_wrap",
    "editor.sticky_scroll",
    "editor.sticky_scroll_max_lines",
    "editor.auto_pairs",
    "editor.indent_guides",
    "editor.indent_size",
    "editor.match_brackets",
    "editor.new_file_line_ending",
    "editor.show_whitespace",
    "editor.tab_width",
    "editor.use_tabs",
    "editor_font.family",
    "editor_font.line_height",
    "editor_font.size",
    "terminal_font.family",
    "terminal_font.line_height",
    "terminal_font.size",
    "markdown.font_size",
    "markdown.line_height",
    "markdown.max_width",
    "language_features.completion.auto",
    "language_features.hover_delay_ms",
    "language_features.max_document_bytes",
];

/// What a control of the page asks for.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Change {
    Set(Value),
    Reset,
    Scale(Option<u16>),
    Shell(ShellKind),
    /// The names of a font stack, the first drawn with first.
    Stack(Vec<String>),
    AddEncoding(String),
    Remove(usize),
    Shift(usize, bool),
}

/// A place of the page that can be clicked. Settings are named by their place
/// in the registry.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum SettingsHit {
    Blank,
    Search,
    Back,
    Update,
    Area(Area),
    Suggestion(usize),
    Toggle(usize),
    Step(usize, bool),
    Choose(usize),
    Reset(usize),
    ListAdd(usize),
    ListRemove(usize, usize),
    ListShift(usize, usize, bool),
    /// One of the filters shown under the search box.
    Filter(usize),
    ScaleStep(bool),
    ScaleReset,
    AssocField(usize),
    AssocAdd,
    ShellSelect(ShellKind),
    ShellEdit(Option<u64>),
    ShellField(usize),
    ShellSave,
    ShellCancel,
    ShellRemove(u64),
    Font(FontTarget, FontAct),
    /// The settings of an extension, by its place in the list the page holds.
    Extension(usize),
    ExtensionToggle(usize, usize),
    ExtensionStep(usize, usize, bool),
    ExtensionChoose(usize, usize),
    ExtensionEdit(usize, usize),
    ExtensionReset(usize, usize),
}

#[derive(Default)]
pub(crate) struct SettingsPage {
    pub(crate) search: Field,
    pub(crate) area: Option<Area>,
    pub(crate) scroll: f32,
    /// Keys of the settings changed here, the latest first.
    recent: Vec<String>,
    pub(super) fonts: Fonts,
    pub(crate) cards: Cards,
    /// What extensions declare, as of the last drawing.
    pub(super) extensions: Vec<Section>,
    /// The package whose settings are shown, in place of an area's.
    pub(super) extension: Option<String>,
}

enum Item {
    Heading(&'static str),
    Back,
    AreaHead(Area),
    Group(&'static str),
    Row(usize, bool),
    /// A font stack, a list or the terminals: each as tall as it is.
    Font(usize, bool, f32),
    List(usize, bool, f32),
    Shell(bool, f32),
    Message(&'static str),
    /// The running version and what there is to update to.
    Version,
    Suggestion(usize, Suggestion),
    /// The areas, so many side by side.
    Index(Vec<Area>, usize),
    ExtensionIndex(Vec<usize>, usize),
    ExtensionHead(String),
    /// A setting of an extension, and whether to say which.
    ExtensionRow(usize, usize, bool),
}

impl Item {
    fn height(&self) -> f32 {
        match self {
            Item::Row(..) => ROW,
            Item::Font(_, _, tall) | Item::List(_, _, tall) | Item::Shell(_, tall) => *tall,
            Item::Heading(_) => 46.0,
            Item::Version => ROW,
            Item::Back | Item::Group(_) => 34.0,
            Item::AreaHead(_) | Item::Message(_) => 40.0,
            Item::Suggestion(..) => 32.0,
            Item::Index(areas, columns) => INDEX_TOP + areas.len().div_ceil(*columns) as f32 * (CELL + CELL_GAP),
            Item::ExtensionIndex(sections, columns) => INDEX_TOP + sections.len().div_ceil(*columns) as f32 * (CELL + CELL_GAP),
            Item::ExtensionHead(_) => 40.0,
            Item::ExtensionRow(..) => ROW,
        }
    }
}

/// How tall the cards are now.
struct Tall {
    custom_fonts: [bool; 3],
    shells: f32,
    error: bool,
    columns: usize,
}

impl SettingsPage {
    pub(super) fn extension_value(&self, section: usize, index: usize) -> Option<&serde_json::Value> {
        Some(&self.extensions.get(section)?.settings.get(index)?.value)
    }

    pub(crate) fn load_recent(&mut self, settings_file: &Path) {
        let text = std::fs::read_to_string(settings_file.with_file_name(RECENT_FILE));
        self.recent = text.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    }

    fn remember(&mut self, key: &str, settings_file: Option<&Path>) {
        self.recent.retain(|k| k != key);
        self.recent.insert(0, key.to_owned());
        self.recent.truncate(RECENT_KEPT);
        if let (Some(path), Ok(text)) = (settings_file, serde_json::to_string(&self.recent)) {
            // Losing this list loses nothing the user wrote.
            let _ = std::fs::write(path.with_file_name(RECENT_FILE), text);
        }
    }

    fn items(&self, settings: &settings_filesystem::Settings, tall: &Tall) -> Vec<Item> {
        let text = self.search.text();
        let query = Query::parse(text);
        // Filters the word being typed could become sit above what it finds.
        let mut items = Vec::new();
        let suggestions = search::suggestions(text);
        if !suggestions.is_empty() {
            items.push(Item::Heading("Filters"));
            items.extend(suggestions.into_iter().enumerate().map(|(index, s)| Item::Suggestion(index, s)));
        }
        let defs = registry::defs();
        if !query.is_empty() {
            let recent: Vec<&str> = self.recent.iter().map(String::as_str).collect();
            let found = search::find(&query, settings, &recent, searchable);
            let extensions = settings_extensions::found(&self.extensions, text);
            if found.is_empty() && extensions.is_empty() {
                items.push(Item::Message("No settings match."));
            }
            for def in found.into_iter().take(RESULTS_SHOWN) {
                if let Some(index) = defs.iter().position(|d| d.key == def.key) {
                    push_row(&mut items, settings, tall, index, true);
                }
            }
            items.extend(extensions.into_iter().take(RESULTS_SHOWN).map(|(at, index)| Item::ExtensionRow(at, index, true)));
            return items;
        }
        if !items.is_empty() {
            return items;
        }
        let chosen = self.extension.as_ref().and_then(|id| self.extensions.iter().position(|section| &section.id == id));
        if let Some(at) = chosen {
            let section = &self.extensions[at];
            items.push(Item::Back);
            items.push(Item::ExtensionHead(section.name.clone()));
            items.extend((0..section.settings.len()).map(|index| Item::ExtensionRow(at, index, false)));
            return items;
        }
        let Some(area) = self.area else {
            items.push(Item::Heading("Recent"));
            let recent: Vec<usize> = self
                .recent
                .iter()
                .filter_map(|key| defs.iter().position(|d| d.key == key))
                .filter(|&i| defs[i].is_changed(settings))
                .take(RECENT_SHOWN)
                .collect();
            if recent.is_empty() {
                items.push(Item::Message("Settings you change show up here."));
            }
            for index in recent {
                push_row(&mut items, settings, tall, index, false);
            }
            items.push(Item::Heading("All settings"));
            items.push(Item::Index(Area::ALL.to_vec(), tall.columns));
            if !self.extensions.is_empty() {
                items.push(Item::Heading("Extension settings"));
                items.push(Item::ExtensionIndex((0..self.extensions.len()).collect(), tall.columns));
            }
            return items;
        };
        items.push(Item::Back);
        items.push(Item::AreaHead(area));
        let mut last = "";
        for (index, def) in defs.iter().enumerate().filter(|(_, d)| d.area == area) {
            if def.group != last && !def.group.is_empty() {
                items.push(Item::Group(def.group));
            }
            last = def.group;
            push_row(&mut items, settings, tall, index, false);
        }
        if area == Area::Updates {
            items.push(Item::Version);
        }
        items.push(Item::Heading("Other settings"));
        let others = Area::ALL.into_iter().filter(|other| *other != area).collect();
        items.push(Item::Index(others, tall.columns));
        items
    }
}

/// A setting as the row or the card it is shown as.
fn push_row(items: &mut Vec<Item>, settings: &settings_filesystem::Settings, tall: &Tall, index: usize, crumb: bool) {
    let def = &registry::defs()[index];
    if let Some(target) = FontTarget::of(def.kind) {
        let height = super::font_stack::height(settings, tall.custom_fonts[target as usize], target);
        items.push(Item::Font(index, crumb, height));
    } else if let Kind::List(list) = def.kind {
        items.push(Item::List(index, crumb, list_height(list, list.entries(settings).len(), tall.error)));
    } else if matches!(def.kind, Kind::Custom(Custom::DefaultShell)) {
        items.push(Item::Shell(crumb, tall.shells));
    } else {
        items.push(Item::Row(index, crumb));
    }
}

/// Where a setting belongs, shown beside it among others.
fn crumb_of(def: &Def) -> String {
    if def.group.is_empty() {
        tr(def.area.name()).to_owned()
    } else {
        format!("{} \u{b7} {}", tr(def.area.name()), tr(def.group))
    }
}

/// The filters the box understands, what each means and what it types.
fn filters() -> [(&'static str, &'static str, &'static str); 4] {
    [
        ("@changed", tr("what you changed"), "@changed "),
        ("@recent", tr("latest first"), "@recent "),
        ("@on", tr("switches that are on"), "@on "),
        ("#", tr("pick an area"), "#"),
    ]
}

fn searchable(def: &'static Def) -> Searchable {
    Searchable {
        label: tr(def.label).to_owned(),
        desc: tr(def.desc).to_owned(),
        group: tr(def.group).to_owned(),
        area: tr(def.area.name()).to_owned(),
    }
}

fn shown_number(value: i64, unit: &str, ratio: bool) -> String {
    if ratio {
        format!("{:.2}", value as f64 / 100.0).trim_end_matches('0').trim_end_matches('.').to_owned()
    } else if unit.is_empty() {
        value.to_string()
    } else {
        format!("{value} {unit}")
    }
}

/// The name the list of a setting goes by.
fn select_id(index: usize) -> loog_ui::core::Id {
    loog_ui::core::id(&format!("setting choice {index}"))
}

impl Shell {
    pub(super) fn draw_settings(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        let page = move |hit| Hit::Settings(pane, hit);
        self.hits.push(area, page(SettingsHit::Blank));
        let width = PAGE_WIDTH.min(area.w - PAGE_PAD * 2.0).max(200.0);
        let left = area.x + (area.w - width) * 0.5;
        let search = Rect::new(left, area.y + 20.0, width, SEARCH_H);
        let typing = self.page_typing(pane);
        self.pages.settings.search.draw_box(canvas, &mut self.controls.ui, search, tr("Search settings"), typing);
        self.hits.push(search, page(SettingsHit::Search));
        self.draw_filters(canvas, pane, Rect::new(left, search.y + SEARCH_H + 4.0, width, HINT_H));

        let top_h = 20.0 + SEARCH_H + HINT_H + 10.0;
        let list = Rect::new(area.x, area.y + top_h, area.w, (area.h - top_h).max(0.0));
        let tall = Tall {
            custom_fonts: self.pages.settings.fonts.custom,
            shells: self.shell_card_height(),
            error: self.association_error(),
            columns: if width >= 480.0 { 2 } else { 1 },
        };
        self.pages.settings.extensions = self.language.services.as_ref().map(|services| services.extension_settings()).unwrap_or_default();
        let items = self.pages.settings.items(&self.settings, &tall);
        let most = (items.iter().map(Item::height).sum::<f32>() + BOTTOM - list.h).max(0.0);
        self.pages.settings.scroll = self.pages.settings.scroll.clamp(0.0, most);
        let mut targets = Vec::new();
        let mut top = list.y - self.pages.settings.scroll;
        canvas.clip(list, |canvas| {
            for item in &items {
                let row = Rect::new(left, top, width, item.height());
                top += row.h;
                if row.y + row.h >= list.y && row.y <= list.y + list.h {
                    self.draw_setting_item(canvas, item, row, &mut targets);
                }
            }
        });
        let length = most + list.h;
        self.pages.settings.scroll = self.controls.bar(canvas, "bar settings", list, length, self.pages.settings.scroll);
        for (rect, hit) in targets {
            let top = rect.y.max(list.y);
            let bottom = (rect.y + rect.h).min(list.y + list.h);
            if bottom > top {
                self.hits.push(Rect::new(rect.x, top, rect.w, bottom - top), page(hit));
            }
        }
    }

    /// "Filters @changed ...": what the box understands, each a press away.
    fn draw_filters(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, row: Rect) {
        let y = text_top(row, 12.0);
        canvas.text(row.x, y, 12.0, c().text_faint, tr("Filters"));
        let mut left = row.x + canvas.text_width(12.0, tr("Filters")) + 12.0;
        for (index, (filter, meaning, _)) in filters().into_iter().enumerate() {
            let named = canvas.text_width(12.0, filter);
            let wide = named + 6.0 + canvas.text_width(12.0, meaning);
            if left + wide > row.x + row.w {
                break;
            }
            let cell = Rect::new(left - 4.0, row.y + 1.0, wide + 8.0, row.h - 2.0);
            plate(canvas, &mut self.controls.ui, cell);
            canvas.text(left, y, 12.0, c().text_dim, filter);
            canvas.text(left + named + 6.0, y, 12.0, c().text_faint, meaning);
            self.hits.push(cell, Hit::Settings(pane, SettingsHit::Filter(index)));
            left += wide + 14.0;
        }
    }

    fn draw_setting_item(
        &mut self,
        canvas: &mut Canvas<'_>,
        item: &Item,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        match item {
            Item::Heading(title) => {
                canvas.text(row.x, row.y + row.h - 20.0, 11.0, c().text_dim, &tr(title).to_uppercase());
                loog_ui::display::rule(canvas, Rect::new(row.x, row.y + row.h - 1.0, row.w, 1.0), c().border);
            }
            Item::Group(title) => {
                canvas.text(row.x, row.y + 16.0, 11.0, c().text_dim, &tr(title).to_uppercase());
            }
            Item::AreaHead(area) => {
                canvas.font(Font::BOLD, |canvas| {
                    canvas.text(row.x, row.y + 8.0, 18.0, c().text_bright, tr(area.name()));
                });
            }
            Item::Version => {
                let about = self.updates.model.about(&crate::features::update::Version::current());
                canvas.text(row.x, row.y + 11.0, UI_SIZE, c().text, tr("Version"));
                canvas.text_fit(row.x, row.y + 32.0, (row.w - 190.0).max(0.0), 12.0, c().text_dim, &about.detail);
                loog_ui::display::rule(canvas, Rect::new(row.x, row.y + row.h - 1.0, row.w, 1.0), c().border);
                if let Some(action) = about.action {
                    let style = ButtonStyle { variant: Variant::Outline, size: Size::Xs, ..Default::default() };
                    let wide = canvas.text_width(12.0, &action.label) + 24.0;
                    let button = Rect::new(row.x + row.w - wide, row.y + 12.0, wide, 26.0);
                    styled_face(canvas, &mut self.controls.ui, button, &action.label, style);
                    if action.actionable {
                        targets.push((button, SettingsHit::Update));
                    }
                }
            }
            Item::Message(text) => {
                canvas.text(row.x, row.y + 14.0, UI_SIZE, c().text_dim, tr(text));
            }
            Item::Back => {
                let style = ButtonStyle {
                    variant: Variant::Outline,
                    size: Size::Xs,
                    icon: Some(loog_ui::icons::Icon::ChevronLeft),
                    ..Default::default()
                };
                let wide = canvas.text_width(12.0, tr("Settings")) + 36.0;
                let back = Rect::new(row.x, row.y + 4.0, wide, 26.0);
                styled_face(canvas, &mut self.controls.ui, back, tr("Settings"), style);
                targets.push((back, SettingsHit::Back));
            }
            Item::Suggestion(index, suggestion) => {
                plate(canvas, &mut self.controls.ui, row);
                let y = text_top(row, UI_SIZE);
                canvas.text(row.x + 8.0, y, UI_SIZE, c().text, &suggestion.filter);
                let meaning = match suggestion.hint {
                    Hint::Status(meaning) => tr(meaning).to_owned(),
                    Hint::Area(area) => {
                        let count = registry::defs().iter().filter(|d| d.area == area).count();
                        format!("{} \u{b7} {count}", tr(area.name()))
                    }
                };
                canvas.text(row.x + 158.0, y, UI_SIZE, c().text_dim, &meaning);
                if *index == 0 {
                    canvas.text(row.x + row.w - 32.0, text_top(row, 11.0), 11.0, c().text_faint, tr("Tab"));
                }
                targets.push((row, SettingsHit::Suggestion(*index)));
            }
            Item::Index(areas, columns) => self.draw_index(canvas, areas, *columns, row, targets),
            Item::ExtensionIndex(sections, columns) => self.draw_extension_index(canvas, sections, *columns, row, targets),
            Item::ExtensionHead(name) => {
                canvas.font(Font::BOLD, |canvas| {
                    canvas.text(row.x, row.y + 8.0, 18.0, c().text_bright, name);
                });
            }
            Item::ExtensionRow(at, index, crumb) => self.draw_extension_setting(canvas, (*at, *index), *crumb, row, targets),
            Item::Row(index, crumb) => self.draw_setting(canvas, *index, *crumb, row, targets),
            Item::Font(index, crumb, _) => {
                let def = &registry::defs()[*index];
                if let Some(target) = FontTarget::of(def.kind) {
                    let note = if *crumb { crumb_of(def) } else { String::new() };
                    self.draw_font_stack(canvas, *index, target, &note, row, targets);
                }
            }
            Item::List(index, crumb, _) => {
                let def = &registry::defs()[*index];
                if let Kind::List(list) = def.kind {
                    let note = if *crumb { crumb_of(def) } else { String::new() };
                    self.draw_list_card(canvas, *index, list, &note, row, targets);
                }
            }
            Item::Shell(crumb, _) => {
                let note = if *crumb { tr(Area::Terminal.name()) } else { "" };
                self.draw_shell_card(canvas, note, row, targets);
            }
        }
    }

    /// The areas as a grid: the name, and under it what the area holds.
    fn draw_index(
        &mut self,
        canvas: &mut Canvas<'_>,
        areas: &[Area],
        columns: usize,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        let wide = (row.w - CELL_GAP * (columns as f32 - 1.0)) / columns as f32;
        for (n, area) in areas.iter().copied().enumerate() {
            let x = row.x + (n % columns) as f32 * (wide + CELL_GAP);
            let cell = Rect::new(x, row.y + INDEX_TOP + (n / columns) as f32 * (CELL + CELL_GAP), wide, CELL);
            plate(canvas, &mut self.controls.ui, Rect::new(cell.x - 8.0, cell.y, cell.w + 8.0, cell.h));
            canvas.text(cell.x, cell.y + 10.0, UI_SIZE + 1.0, c().accent, tr(area.name()));
            let mut names: Vec<&str> = Vec::new();
            for def in registry::defs().iter().filter(|d| d.area == area) {
                if !names.contains(&tr(def.label)) {
                    names.push(tr(def.label));
                }
            }
            let more = names.len() > 6;
            names.truncate(6);
            let mut list = names.join(", ");
            if more {
                list.push_str(", \u{2026}");
            }
            canvas.text_fit(cell.x, cell.y + 32.0, cell.w - 8.0, 12.0, c().text_dim, &list);
            targets.push((cell, SettingsHit::Area(area)));
        }
    }

    fn draw_setting(
        &mut self,
        canvas: &mut Canvas<'_>,
        index: usize,
        crumb: bool,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        let def = &registry::defs()[index];
        let control_width = match def.kind {
            Kind::Switch => 36.0,
            Kind::Number { .. } => 116.0,
            Kind::Custom(Custom::UiScale) => 178.0,
            _ => 150.0,
        };
        let control = Rect::new(row.x + row.w - control_width, row.y + 16.0, control_width, 26.0);
        let has_reset = !matches!(def.kind, Kind::Custom(_));
        let reset = Rect::new(control.x - 54.0, control.y, 46.0, control.h);
        let text_width = ((if has_reset { reset.x } else { control.x }) - 24.0 - row.x).max(40.0);
        canvas.text(row.x, row.y + 11.0, UI_SIZE, c().text, tr(def.label));
        let after = row.x + canvas.text_width(UI_SIZE, tr(def.label)) + 8.0;
        let mut note = String::new();
        if crumb {
            note = crumb_of(def);
        }
        if !EFFECTIVE.contains(&def.key) {
            let gap = if note.is_empty() { "" } else { " \u{b7} " };
            note = format!("{note}{gap}{}", tr("Not in effect yet"));
        }
        let room = (row.x + text_width - after).max(0.0);
        canvas.text_fit(after, row.y + 12.0, room, 11.0, c().text_faint, &note);
        canvas.text_fit(row.x, row.y + 32.0, text_width, 12.0, c().text_dim, tr(def.desc));
        loog_ui::display::rule(canvas, Rect::new(row.x, row.y + row.h - 1.0, row.w, 1.0), c().active_line);

        // Under Reset, so that a press on the row is felt by the switch.
        let felt = matches!(def.kind, Kind::Switch).then(|| loog_ui::kit::hot(&mut self.controls.ui, loog_ui::kit::place_id(row, 30), "", row));
        let changed = has_reset && def.is_changed(&self.settings);
        if changed {
            styled_face(canvas, &mut self.controls.ui, reset, tr("Reset"), link());
        }

        match (def.kind, def.get(&self.settings)) {
            (Kind::Switch, Value::Bool(on)) => {
                loog_ui::forms::switch_mark(canvas, &mut self.controls.ui, loog_ui::kit::place_id(control, 10), control, on, felt.unwrap_or_default());
                // The whole row is what is pressed, as in a list of settings.
                targets.push((row, SettingsHit::Toggle(index)));
            }
            (Kind::Number { min, max, unit, ratio, .. }, Value::Int(value)) => {
                let shown = shown_number(value, unit, ratio);
                let steps = [false, true].map(|up| {
                    let can = if up { value < max } else { value > min };
                    (up, can, SettingsHit::Step(index, up))
                });
                self.draw_stepper(canvas, control, &shown, steps, targets);
            }
            (Kind::Custom(Custom::UiScale), _) => {
                let percent = scale::clamped(self.settings.ui_scale);
                let shown = percent.map_or_else(|| tr("Auto").to_owned(), |v| format!("{v}%"));
                let stepper = Rect::new(control.x, control.y, 116.0, control.h);
                let steps = [false, true].map(|up| {
                    let can = percent.is_none_or(|v| if up { v < scale::MAX } else { v > scale::MIN });
                    (up, can, SettingsHit::ScaleStep(up))
                });
                self.draw_stepper(canvas, stepper, &shown, steps, targets);
                let auto = Rect::new(stepper.x + stepper.w + 8.0, control.y, 54.0, control.h);
                if percent.is_some() {
                    styled_face(canvas, &mut self.controls.ui, auto, tr("Reset"), link());
                    targets.push((auto, SettingsHit::ScaleReset));
                } else {
                    let x = auto.x + (auto.w - canvas.text_width(12.0, tr("Reset"))) * 0.5;
                    canvas.text(x, text_top(auto, 12.0), 12.0, c().text_ghost, tr("Reset"));
                }
            }
            _ => {
                let hit = SettingsHit::Choose(index);
                let entry = loog_ui::forms::Entry::default();
                if let Some((labels, changes, chosen)) = self.choices(def) {
                    let id = select_id(index);
                    let items: Vec<_> = labels.iter().map(|label| loog_ui::forms::Item::Option(label)).collect();
                    // The library opens the list, so the press on the box is its own.
                    self.controls.list_of(id);
                    self.controls.named(id, Hit::Settings(self.workspace.active_pane(), hit));
                    let picked = loog_ui::forms::select_held(canvas, &mut self.controls.ui, id, control, tr(def.label), &items, chosen, entry);
                    if let Some(change) = picked.and_then(|at| changes.into_iter().nth(at)) {
                        self.change_setting(def.key, change);
                        canvas.animate();
                    }
                }
                targets.push((control, hit));
            }
        }
        // Reset lies over the row and takes its own press.
        if changed {
            targets.push((reset, SettingsHit::Reset(index)));
        }
    }

    /// A number between the buttons that step it.
    pub(super) fn draw_stepper(
        &mut self,
        canvas: &mut Canvas<'_>,
        r: Rect,
        shown: &str,
        steps: [(bool, bool, SettingsHit); 2],
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        loog_ui::forms::input_box(canvas, &theme(), r);
        for (up, can, hit) in steps {
            let x = if up { r.x + r.w - 26.0 } else { r.x };
            let button = Rect::new(x, r.y, 26.0, r.h);
            let sign = if up { "+" } else { "\u{2212}" };
            if can {
                styled_face(canvas, &mut self.controls.ui, button, sign, super::controls::quiet());
                targets.push((button, hit));
            } else {
                let left = button.x + (button.w - canvas.text_width(UI_SIZE, sign)) * 0.5;
                canvas.text(left, text_top(button, UI_SIZE), UI_SIZE, c().text_ghost, sign);
            }
        }
        let wide = canvas.text_width(12.0, shown);
        canvas.text(r.x + (r.w - wide) * 0.5, text_top(r, 12.0), 12.0, c().text, shown);
    }

    pub(super) fn settings_click(&mut self, hit: SettingsHit) {
        let defs = registry::defs();
        match hit {
            SettingsHit::Blank | SettingsHit::Search => {}
            SettingsHit::Update => self.activate_update(),
            SettingsHit::Back => {
                self.pages.settings.extension = None;
                self.pages.settings.area = None;
                self.pages.settings.scroll = 0.0;
            }
            SettingsHit::Extension(_)
            | SettingsHit::ExtensionToggle(..)
            | SettingsHit::ExtensionStep(..)
            | SettingsHit::ExtensionEdit(..)
            | SettingsHit::ExtensionReset(..) => self.extension_settings_click(hit),
            // The list opens itself.
            SettingsHit::ExtensionChoose(..) => {}
            SettingsHit::Area(area) => {
                self.pages.settings.extension = None;
                self.pages.settings.area = Some(area);
                self.pages.settings.scroll = 0.0;
            }
            SettingsHit::Suggestion(index) => self.accept_suggestion(index),
            SettingsHit::Toggle(index) => {
                if let Value::Bool(on) = defs[index].get(&self.settings) {
                    self.change_setting(defs[index].key, Change::Set(Value::Bool(!on)));
                }
            }
            SettingsHit::Step(index, up) => {
                let def = &defs[index];
                if let (Kind::Number { min, step, .. }, Value::Int(value)) =
                    (def.kind, def.get(&self.settings))
                {
                    let next = registry::stepped(value, min, step, up);
                    self.change_setting(def.key, Change::Set(Value::Int(next)));
                }
            }
            SettingsHit::Reset(index) => self.change_setting(defs[index].key, Change::Reset),
            SettingsHit::Filter(index) => {
                if let Some((_, _, typed)) = filters().into_iter().nth(index) {
                    self.pages.settings.search.set(typed);
                    self.pages.settings.scroll = 0.0;
                }
            }
            SettingsHit::ScaleStep(up) => {
                let next = scale::step(self.settings.ui_scale, up);
                self.change_setting("ui_scale", Change::Scale(next));
            }
            SettingsHit::ScaleReset => self.change_setting("ui_scale", Change::Scale(None)),
            SettingsHit::AssocField(_)
            | SettingsHit::AssocAdd
            | SettingsHit::ShellSelect(_)
            | SettingsHit::ShellEdit(_)
            | SettingsHit::ShellField(_)
            | SettingsHit::ShellSave
            | SettingsHit::ShellCancel
            | SettingsHit::ShellRemove(_) => self.card_click(hit),
            // The library has opened the list.
            SettingsHit::Choose(_) => {}
            SettingsHit::Font(target, act) => self.font_act(target, act),
            SettingsHit::ListAdd(index) => match defs[index].kind {
                Kind::List(List::Encodings) => {
                    let rows = List::available_encodings(&self.settings)
                        .into_iter()
                        .map(|(id, label)| {
                            let change = Change::AddEncoding(id.to_owned());
                            (label.to_owned(), Command::Setting(defs[index].key, change))
                        })
                        .collect();
                    self.open_options(Hit::Settings(self.workspace.active_pane(), hit), rows);
                }
                _ => {}
            },
            SettingsHit::ListRemove(index, at) => {
                self.change_setting(defs[index].key, Change::Remove(at));
            }
            SettingsHit::ListShift(index, at, up) => {
                self.change_setting(defs[index].key, Change::Shift(at, up));
            }
        }
    }

    fn open_options(&mut self, under: Hit, rows: Vec<(String, Command)>) {
        let Some(rect) = self.hits.rect_of(&under) else { return };
        let rows = rows.into_iter().map(|(label, command)| MenuItem::new(label, command)).collect();
        self.popup = Some(super::menus::list_menu(rect.x, rect.y + rect.h + 2.0, rows));
    }

    /// What a setting chosen from a short list offers: the labels, what each
    /// sets, and which is set now.
    fn choices(&self, def: &Def) -> Option<(Vec<String>, Vec<Change>, Option<usize>)> {
        let Kind::Choice(options) = def.kind else { return None };
        let now = def.get(&self.settings);
        let chosen = options.iter().position(|(id, _)| matches!(&now, Value::Text(set) if set == id));
        let labels = options.iter().map(|(_, label)| tr(label).to_owned()).collect();
        let changes = options.iter().map(|(id, _)| Change::Set(Value::Text((*id).to_owned()))).collect();
        Some((labels, changes, chosen))
    }

    pub(super) fn accept_suggestion(&mut self, index: usize) {
        let text = self.pages.settings.search.text().to_owned();
        let Some(suggestion) = search::suggestions(&text).into_iter().nth(index) else { return };
        self.pages.settings.search.set(&search::accept(&text, &suggestion.filter));
        self.pages.settings.scroll = 0.0;
    }

    /// Writes one change to `settings.json` and takes it over.
    pub(crate) fn change_setting(&mut self, key: &str, change: Change) {
        let Some(def) = registry::find(key) else { return };
        let mut next = self.settings.clone();
        match (change, def.kind) {
            (Change::Set(value), _) => def.set(&mut next, value),
            (Change::Reset, _) => def.reset(&mut next),
            (Change::Scale(scale), _) => next.ui_scale = scale,
            (Change::Shell(kind), _) => next.default_shell = kind,
            (Change::Stack(names), Kind::Custom(custom)) => {
                let family = match custom {
                    Custom::UiFontFamily => &mut next.ui_font_family,
                    Custom::TerminalFontFamily => &mut next.terminal_font.family,
                    _ => &mut next.editor_font.family,
                };
                *family = join_stack(&names);
            }
            (Change::AddEncoding(id), _) => List::add_encoding(&mut next, &id),
            (Change::Remove(at), Kind::List(list)) => list.remove(&mut next, at),
            (Change::Shift(at, up), Kind::List(list)) => list.shift(&mut next, at, up),
            _ => return,
        }
        self.save_settings(def.key, next);
    }

    /// The themes that can be chosen now, the one in use selected. The one
    /// under the selection is shown while the list is open.
    pub(super) fn open_themes(&mut self) {
        let current = self.settings.theme;
        let items = ThemeId::all()
            .map(|id| {
                let theme = id.theme();
                PaletteItem {
                    category: String::new(),
                    title: theme.name.to_owned(),
                    detail: if id == current { tr("Current theme").into() } else { theme.id.to_owned() },
                    shortcut: String::new(),
                    choice: Choice::Theme(id),
                }
            })
            .collect();
        let mut list = Palette::new(items, tr("Select Theme"));
        let at = ThemeId::all().position(|id| id == current).unwrap_or(0);
        list.step(at as isize);
        self.palette = Some(list);
    }

    pub(super) fn choose_theme(&mut self, id: ThemeId) {
        let mut next = self.settings.clone();
        next.theme = id;
        self.save_settings("theme", next);
    }

    /// English, which the application is written in, then the languages the
    /// installed packages offer.
    pub(super) fn open_languages(&mut self) {
        let current = self.settings.ui_language.clone();
        let chosen = |tag: &Option<String>| match (tag, &current) {
            (Some(tag), Some(current)) => tag.eq_ignore_ascii_case(current),
            (tag, current) => tag.is_none() && current.is_none(),
        };
        let offered = crate::features::localization::available().into_iter().map(|(tag, label)| (Some(tag), label));
        let mut at = 0;
        let items = std::iter::once((None, "English".to_owned()))
            .chain(offered)
            .enumerate()
            .map(|(index, (tag, label))| {
                let detail = if chosen(&tag) {
                    at = index;
                    tr("Current language").into()
                } else {
                    tag.clone().unwrap_or_default()
                };
                PaletteItem {
                    category: String::new(),
                    title: label,
                    detail,
                    shortcut: String::new(),
                    choice: Choice::Language(tag),
                }
            })
            .collect();
        let mut list = Palette::new(items, tr("Display language"));
        list.step(at as isize);
        self.palette = Some(list);
    }

    pub(super) fn choose_language(&mut self, tag: Option<String>) {
        let mut next = self.settings.clone();
        next.ui_language = tag;
        self.save_settings("ui_language", next);
    }

    /// The theme to draw with: the one being looked at in the list, or the
    /// chosen one.
    pub(super) fn shown_theme(&self) -> ThemeId {
        let previewed = self.palette.as_ref().and_then(|list| match list.choice(list.selected) {
            Some(Choice::Theme(id)) => Some(id),
            _ => None,
        });
        previewed.unwrap_or(self.settings.theme)
    }

    pub(super) fn save_settings(&mut self, key: &str, next: settings_filesystem::Settings) {
        if next == self.settings {
            return;
        }
        if let Some(path) = &self.settings_file {
            // The file in force stays as it is when it cannot be written.
            if let Err(error) = settings_filesystem::save_at(path, &next) {
                self.tell(Severity::Error, tr_with("The setting was not saved: {error}", &[("error", &error.to_string())]));
                return;
            }
        }
        self.pages.settings.remember(key, self.settings_file.as_deref());
        self.apply_settings(&next);
    }
}
