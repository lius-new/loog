//! The Settings page: a search box, what was changed lately and an index of the
//! areas; each area lists its settings directly.

use super::font_stack::{FontAct, FontTarget, Fonts};
use super::controls::{theme, button_face, mark_row};
use loog_ui::forms::Variant;
use super::super::kit::{text_top, Field};
use super::super::palette::{Choice, Item as PaletteItem, Palette};
use super::*;
use crate::features::settings::font::join_stack;
use crate::features::settings::registry::{self, Area, Custom, Def, Kind, List, Value};
use crate::features::settings::search::{self, Query, Searchable, Suggestion};
use crate::features::settings::theme_id::ThemeId;
use crate::features::terminal::ShellKind;
use crate::infrastructure::settings_filesystem;
use crate::features::localization::{tr, tr_with};

const PAGE_WIDTH: f32 = 880.0;
const SEARCH_H: f32 = 30.0;
const ROW: f32 = 52.0;
const RECENT_SHOWN: usize = 5;
const RECENT_KEPT: usize = 20;
const RECENT_FILE: &str = "recent_settings.json";
const SCALES: [u16; 8] = [80, 90, 100, 110, 125, 150, 175, 200];

/// The settings something in the window acts on. The page says so of the rest
/// rather than offering a control that seems to work.
const EFFECTIVE: [&str; 25] = [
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
    Area(Area),
    Suggestion(usize),
    Toggle(usize),
    Step(usize, bool),
    Choose(usize),
    Reset(usize),
    ListAdd(usize),
    ListRemove(usize, usize),
    ListShift(usize, usize, bool),
    Font(FontTarget, FontAct),
}

#[derive(Default)]
pub(crate) struct SettingsPage {
    pub(crate) search: Field,
    pub(crate) area: Option<Area>,
    pub(crate) scroll: f32,
    /// Keys of the settings changed here, the latest first.
    recent: Vec<String>,
    pub(super) fonts: Fonts,
}

enum Item {
    Heading(&'static str),
    Back,
    Group(&'static str),
    Row(usize, bool),
    /// A font stack, as tall as it is.
    Font(usize, bool, f32),
    Entry(usize, usize, registry::Entry),
    Add(usize),
    Message(&'static str),
    Suggestion(usize, Suggestion),
    Areas(Area),
}

impl Item {
    fn height(&self) -> f32 {
        match self {
            Item::Row(..) => ROW,
            Item::Font(_, _, tall) => *tall,
            Item::Areas(_) => 36.0,
            Item::Heading(_) => 40.0,
            _ => 28.0,
        }
    }
}

impl SettingsPage {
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

    fn items(&self, settings: &settings_filesystem::Settings) -> Vec<Item> {
        let text = self.search.text();
        let query = Query::parse(text);
        let mut items: Vec<Item> = search::suggestions(text)
            .into_iter()
            .enumerate()
            .map(|(index, s)| Item::Suggestion(index, s))
            .collect();
        let defs = registry::defs();
        if !query.is_empty() {
            let recent: Vec<&str> = self.recent.iter().map(String::as_str).collect();
            let found = search::find(&query, settings, &recent, searchable);
            if found.is_empty() {
                items.push(Item::Message(tr("No matching settings")));
            }
            for def in found {
                if let Some(index) = defs.iter().position(|d| d.key == def.key) {
                    push_row(&mut items, settings, self.fonts.custom, index, true);
                }
            }
            return items;
        }
        if !items.is_empty() {
            return items;
        }
        let Some(area) = self.area else {
            items.push(Item::Heading(tr("Recently Changed")));
            let recent: Vec<usize> = self
                .recent
                .iter()
                .filter_map(|key| defs.iter().position(|d| d.key == key))
                .filter(|&i| defs[i].is_changed(settings))
                .take(RECENT_SHOWN)
                .collect();
            if recent.is_empty() {
                items.push(Item::Message(tr("Settings you change appear here")));
            }
            for index in recent {
                push_row(&mut items, settings, self.fonts.custom, index, true);
            }
            items.push(Item::Heading(tr("All Settings")));
            items.extend(Area::ALL.into_iter().map(Item::Areas));
            return items;
        };
        items.push(Item::Back);
        items.push(Item::Heading(area.name()));
        let mut last = "";
        for (index, def) in defs.iter().enumerate().filter(|(_, d)| d.area == area) {
            if def.group != last && !def.group.is_empty() {
                items.push(Item::Group(def.group));
            }
            last = def.group;
            push_row(&mut items, settings, self.fonts.custom, index, false);
        }
        items
    }
}

/// A setting and, for a list, its entries under it.
fn push_row(items: &mut Vec<Item>, settings: &settings_filesystem::Settings, custom: bool, index: usize, crumb: bool) {
    if let Some(target) = FontTarget::of(registry::defs()[index].kind) {
        let tall = super::font_stack::height(settings, custom, target);
        items.push(Item::Font(index, crumb, tall));
        return;
    }
    items.push(Item::Row(index, crumb));
    if let Kind::List(list) = registry::defs()[index].kind {
        for (at, entry) in list.entries(settings).into_iter().enumerate() {
            items.push(Item::Entry(index, at, entry));
        }
        items.push(Item::Add(index));
    }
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
    /// The text of the control that opens a list of options.
    fn chosen_label(&self, def: &Def) -> String {
        match def.kind {
            Kind::Choice(options) => match def.get(&self.settings) {
                Value::Text(id) => options
                    .iter()
                    .find(|(option, _)| *option == id)
                    .map_or(id, |(_, label)| tr(label).to_owned()),
                _ => String::new(),
            },
            Kind::Custom(Custom::UiScale) => {
                self.settings.ui_scale.map_or_else(|| tr("Auto").to_owned(), |v| format!("{v}%"))
            }
            Kind::Custom(Custom::DefaultShell) => self
                .shell_options()
                .into_iter()
                .find(|(kind, _)| *kind == self.settings.default_shell)
                .map_or_else(String::new, |(_, label)| label),
            _ => String::new(),
        }
    }

    fn shell_options(&self) -> Vec<(ShellKind, String)> {
        crate::infrastructure::terminal::profiles::options(&self.settings.terminal_profiles)
            .into_iter()
            .map(|option| (option.kind, option.name.to_string()))
            .collect()
    }

    pub(super) fn draw_settings(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        let page = move |hit| Hit::Settings(pane, hit);
        self.hits.push(area, page(SettingsHit::Blank));
        let width = PAGE_WIDTH.min(area.w - 48.0).max(200.0);
        let left = area.x + (area.w - width) * 0.5;
        let search = Rect::new(left, area.y + 16.0, width, SEARCH_H);
        let typing = self.page_typing(pane);
        self.pages.settings.search.draw_box(canvas, &mut self.controls.ui, search, tr("Search settings (@changed, @recent, #area)"), typing);
        self.hits.push(search, page(SettingsHit::Search));

        let list = Rect::new(area.x, search.y + SEARCH_H + 8.0, area.w, (area.h - SEARCH_H - 24.0).max(0.0));
        let items = self.pages.settings.items(&self.settings);
        let most = (items.iter().map(Item::height).sum::<f32>() + 24.0 - list.h).max(0.0);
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

    fn draw_setting_item(
        &mut self,
        canvas: &mut Canvas<'_>,
        item: &Item,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        match item {
            Item::Heading(title) => {
                canvas.text(row.x, row.y + 16.0, UI_SIZE, c().text_bright, tr(title));
                canvas.fill(Rect::new(row.x, row.y + row.h - 1.0, row.w, 1.0), c().border);
            }
            Item::Group(title) => {
                canvas.text(row.x, row.y + 10.0, 12.0, c().text_dim, tr(title));
            }
            Item::Message(text) => {
                canvas.text(row.x, row.y + 6.0, 12.0, c().text_dim, text);
            }
            Item::Back => {
                let hit = SettingsHit::Back;
                let style = loog_ui::forms::ButtonStyle {
                    variant: loog_ui::forms::Variant::Outline,
                    size: loog_ui::forms::Size::Xs,
                    icon: Some(loog_ui::icons::Icon::ChevronLeft),
                    ..Default::default()
                };
                let wide = canvas.text_width(12.0, tr("Settings")) + 36.0;
                let back = Rect::new(row.x, row.y + 2.0, wide, row.h - 4.0);
                super::controls::styled_face(canvas, &mut self.controls.ui, back, tr("Settings"), style);
                targets.push((back, hit));
            }
            Item::Suggestion(index, suggestion) => {
                let hit = SettingsHit::Suggestion(*index);
                mark_row(canvas, &mut self.controls.ui, row, None);
                canvas.text(row.x + 8.0, text_top(row, UI_SIZE), UI_SIZE, c().text, &suggestion.filter);
                if *index == 0 {
                    canvas.text(row.x + row.w - 32.0, text_top(row, 11.0), 11.0, c().text_faint, "Tab");
                }
                targets.push((row, hit));
            }
            Item::Areas(area) => {
                let hit = SettingsHit::Area(*area);
                mark_row(canvas, &mut self.controls.ui, row, None);
                canvas.text(row.x + 8.0, text_top(row, UI_SIZE), UI_SIZE, c().text, tr(area.name()));
                let mut names: Vec<&str> = Vec::new();
                for def in registry::defs().iter().filter(|d| d.area == *area) {
                    if !names.contains(&tr(def.label)) {
                        names.push(tr(def.label));
                    }
                }
                let x = row.x + 200.0;
                let names = names.join(", ");
                canvas.text_fit(x, text_top(row, 12.0), row.x + row.w - x - 8.0, 12.0, c().text_faint, &names);
                targets.push((row, hit));
            }
            Item::Row(index, crumb) => self.draw_setting(canvas, *index, *crumb, row, targets),
            Item::Font(index, crumb, _) => {
                let def = &registry::defs()[*index];
                if let Some(target) = FontTarget::of(def.kind) {
                    let note = if *crumb { tr(def.area.name()) } else { "" };
                    self.draw_font_stack(canvas, *index, target, note, row, targets);
                }
            }
            Item::Entry(index, at, entry) => {
                canvas.text_fit(row.x + 16.0, text_top(row, UI_SIZE), row.w * 0.5, UI_SIZE, c().text_soft, &entry.main);
                canvas.text(row.x + 16.0 + row.w * 0.5, text_top(row, 12.0), 12.0, c().text_dim, &entry.detail);
                let buttons = [
                    (tr("Move Up"), SettingsHit::ListShift(*index, *at, true)),
                    (tr("Move Down"), SettingsHit::ListShift(*index, *at, false)),
                    (tr("Remove"), SettingsHit::ListRemove(*index, *at)),
                ];
                for (n, (label, hit)) in buttons.into_iter().enumerate() {
                    let button = Rect::new(row.x + row.w - 132.0 + n as f32 * 44.0, row.y + 2.0, 42.0, 24.0);
                    button_face(canvas, &mut self.controls.ui, button, label, Variant::Ghost);
                    targets.push((button, hit));
                }
            }
            Item::Add(index) => {
                let hit = SettingsHit::ListAdd(*index);
                let button = Rect::new(row.x + 8.0, row.y + 2.0, 64.0, 24.0);
                button_face(canvas, &mut self.controls.ui, button, tr("Add…"), Variant::Ghost);
                targets.push((button, hit));
            }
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
            Kind::Number { .. } => 132.0,
            Kind::List(_) => 0.0,
            _ => 220.0_f32.min(row.w * 0.4),
        };
        let control = Rect::new(row.x + row.w - control_width, row.y + 12.0, control_width, 28.0);
        let text_width = (control.x - row.x - 72.0).max(40.0);
        canvas.text(row.x, row.y + 8.0, UI_SIZE, c().text, tr(def.label));
        let after = row.x + canvas.text_width(UI_SIZE, tr(def.label)) + 8.0;
        let mut note = String::new();
        if crumb {
            note = tr(def.area.name()).to_owned();
        }
        if !EFFECTIVE.contains(&def.key) {
            let gap = if note.is_empty() { "" } else { " · " };
            note = format!("{note}{gap}{}", tr("Not in effect yet"));
        }
        let room = (row.x + text_width - after).max(0.0);
        canvas.text_fit(after, row.y + 9.0, room, 11.0, c().text_faint, &note);
        canvas.text_fit(row.x, row.y + 29.0, text_width, 12.0, c().text_dim, tr(def.desc));
        let under = Rect::new(row.x, row.y + row.h - 1.0, row.w, 1.0);
        canvas.round(under, 0.0, c().active_line);

        // Under Reset, so that a press on the row is felt by the switch.
        let felt = matches!(def.kind, Kind::Switch).then(|| loog_ui::kit::hot(&mut self.controls.ui, loog_ui::kit::place_id(row, 30), "", row));

        if def.is_changed(&self.settings) {
            let hit = SettingsHit::Reset(index);
            let reset = Rect::new(control.x - 60.0, control.y, 48.0, control.h);
            button_face(canvas, &mut self.controls.ui, reset, tr("Reset"), Variant::Ghost);
            targets.push((reset, hit));
        }

        match (def.kind, def.get(&self.settings)) {
            (Kind::Switch, Value::Bool(on)) => {
                loog_ui::forms::switch_mark(canvas, &mut self.controls.ui, loog_ui::kit::place_id(control, 10), control, on, felt.unwrap_or_default());
                targets.push((row, SettingsHit::Toggle(index)));
                // Reset lies over the row and stays clickable.
                if def.is_changed(&self.settings) {
                    let reset = Rect::new(control.x - 60.0, control.y, 48.0, control.h);
                    targets.push((reset, SettingsHit::Reset(index)));
                }
            }
            (Kind::Number { unit, ratio, .. }, Value::Int(value)) => {
                loog_ui::forms::input_box(canvas, &theme(), control);
                for (up, x, sign) in [(false, control.x, "−"), (true, control.x + control.w - 28.0, "+")] {
                    let hit = SettingsHit::Step(index, up);
                    let button = Rect::new(x, control.y, 28.0, control.h);
                    button_face(canvas, &mut self.controls.ui, button, sign, Variant::Ghost);
                    targets.push((button, hit));
                }
                let shown = shown_number(value, unit, ratio);
                let wide = canvas.text_width(12.0, &shown);
                canvas.text(control.x + (control.w - wide) * 0.5, text_top(control, 12.0), 12.0, c().text, &shown);
            }
            (Kind::List(_), _) => {}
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
    }

    pub(super) fn settings_click(&mut self, hit: SettingsHit) {
        let defs = registry::defs();
        match hit {
            SettingsHit::Blank | SettingsHit::Search => {}
            SettingsHit::Back => {
                self.pages.settings.area = None;
                self.pages.settings.scroll = 0.0;
            }
            SettingsHit::Area(area) => {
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
                Kind::List(List::Associations) => self.prompt_name(files::Naming::Association),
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
        let now = def.get(&self.settings);
        Some(match def.kind {
            Kind::Choice(options) => {
                let chosen = options.iter().position(|(id, _)| matches!(&now, Value::Text(set) if set == id));
                let labels = options.iter().map(|(_, label)| tr(label).to_owned()).collect();
                let changes = options.iter().map(|(id, _)| Change::Set(Value::Text((*id).to_owned()))).collect();
                (labels, changes, chosen)
            }
            Kind::Custom(Custom::UiScale) => {
                let set = self.settings.ui_scale;
                let chosen = match set {
                    None => Some(0),
                    Some(set) => SCALES.iter().position(|v| *v == set).map(|at| at + 1),
                };
                let labels = std::iter::once(tr("Auto").to_owned()).chain(SCALES.map(|v| format!("{v}%"))).collect();
                let changes = std::iter::once(Change::Scale(None)).chain(SCALES.map(|v| Change::Scale(Some(v)))).collect();
                (labels, changes, chosen)
            }
            Kind::Custom(Custom::DefaultShell) => {
                let options = self.shell_options();
                let chosen = options.iter().position(|(kind, _)| *kind == self.settings.default_shell);
                let (changes, labels) = options.into_iter().map(|(kind, label)| (Change::Shell(kind), label)).unzip();
                (labels, changes, chosen)
            }
            _ => return None,
        })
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
                let font = if custom == Custom::TerminalFontFamily {
                    &mut next.terminal_font
                } else {
                    &mut next.editor_font
                };
                font.family = join_stack(&names);
            }
            (Change::AddEncoding(id), _) => List::add_encoding(&mut next, &id),
            (Change::Remove(at), Kind::List(list)) => list.remove(&mut next, at),
            (Change::Shift(at, up), Kind::List(list)) => list.shift(&mut next, at, up),
            _ => return,
        }
        self.save_settings(def.key, next);
    }

    /// "pattern language", as typed for a new file association.
    pub(super) fn add_association(&mut self, typed: &str) -> bool {
        let Some((pattern, language)) = typed.rsplit_once(char::is_whitespace) else {
            self.message = Some(tr("Write a pattern and a language, such as *.conf ini").into());
            return false;
        };
        let mut next = self.settings.clone();
        match List::add_association(&mut next, pattern, language) {
            Ok(()) => {
                self.save_settings("file_associations", next);
                true
            }
            Err(error) => {
                self.message = Some(error);
                false
            }
        }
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

    fn save_settings(&mut self, key: &str, next: settings_filesystem::Settings) {
        if next == self.settings {
            return;
        }
        if let Some(path) = &self.settings_file {
            // The file in force stays as it is when it cannot be written.
            if let Err(error) = settings_filesystem::save_at(path, &next) {
                self.message = Some(tr_with("The setting was not saved: {error}", &[("error", &error.to_string())]));
                return;
            }
        }
        self.pages.settings.remember(key, self.settings_file.as_deref());
        self.apply_settings(&next);
    }
}
