//! The lists over the code, on the library's pick list: completion here, and
//! the places, symbols and actions a server offers.

use loog_ui::cards::{self, Item, List, Part};

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;

use loog_render::{Font, Key, Modifiers};

use super::controls::inks;
use super::draw::chevron;
use super::*;
use crate::features::language_service::completion::{Entry, Shown};
use crate::features::language_service::fuzzy::fuzzy;
use crate::features::language_service::reply::Span;
use crate::features::localization::tr_with;
use crate::ui::kit::Field;
use crate::ui::palette::Choice;

/// Rows the completion list shows at most.
pub(super) const ROWS: usize = 10;
const MIN_W: f32 = 220.0;
/// The least width of the lists that are not completion: their words are long.
const LIST_W: f32 = 340.0;
const MAX_W: f32 = 640.0;
const GAP: f32 = 4.0;

/// Where a `width` × `height` card for `anchor` opens: below it, or above when
/// there is too little room; starting at its left edge, or ending at its right
/// edge when the room to the right is too narrow. It stays inside `area`.
pub(super) fn card_origin(anchor: Rect, area: Rect, width: f32, height: f32) -> (f32, f32) {
    let (bottom, right) = (area.y + area.h, area.x + area.w);
    let below = anchor.y + anchor.h + GAP;
    let above = anchor.y - GAP - height;
    let top = if below + height <= bottom || above < area.y { below } else { above };
    let left = if anchor.x + width <= right - GAP { anchor.x } else { anchor.x + anchor.w - width };
    (left.min(right - width - GAP).max(area.x + GAP), top.min(bottom - height).max(area.y))
}

/// What a kind of completion is called.
pub(super) fn kind_name(kind: Option<u32>) -> &'static str {
    match kind {
        Some(1) => "text",
        Some(2) => "method",
        Some(3) => "function",
        Some(4) => "constructor",
        Some(5) => "field",
        Some(6) => "variable",
        Some(7) => "class",
        Some(8) => "interface",
        Some(9) => "module",
        Some(10) => "property",
        Some(11) => "unit",
        Some(12) => "value",
        Some(13) => "enum",
        Some(14) | Some(21) => "keyword",
        Some(15) => "snippet",
        Some(17) => "file",
        Some(19) => "folder",
        Some(20) => "member",
        Some(22) => "struct",
        Some(23) => "event",
        Some(24) => "operator",
        Some(25) => "type parameter",
        _ => "",
    }
}

/// One or two characters for the chip of a kind.
pub(super) fn kind_badge(kind: Option<u32>) -> &'static str {
    match kind {
        Some(1) => "t",
        Some(2) => "m",
        Some(3) => "fn",
        Some(4) => "c",
        Some(5) => "f",
        Some(6) => "v",
        Some(7) => "C",
        Some(8) => "I",
        Some(9) => "{}",
        Some(10) => "p",
        Some(11) => "u",
        Some(12) => "V",
        Some(13) => "E",
        Some(14) | Some(21) => "k",
        Some(15) => "sn",
        Some(17) => "F",
        Some(19) => "D",
        Some(20) => "e",
        Some(22) => "S",
        Some(23) => "ev",
        Some(24) => "op",
        Some(25) => "T",
        _ => "",
    }
}

/// The hue of a chip: callables blue, types amber, values purple, keywords
/// pink, snippets green.
pub(super) fn chip_tint(badge: &str) -> Color {
    match badge {
        "fn" | "m" | "op" => Color::rgb(0x60a5fa),
        "C" | "I" | "S" | "E" | "T" | "{}" | "ev" => c().warning,
        "v" | "f" | "V" | "p" | "c" | "e" => Color::rgb(0xa78bfa),
        "k" => Color::rgb(0xf472b6),
        "sn" => Color::rgb(0x4ade80),
        _ => c().accent,
    }
}

/// The text at the right edge of an entry: its signature or source, else its
/// kind, so that the edge of every row reads the same.
fn detail_of(entry: &Entry) -> String {
    let item = &entry.item;
    let said = item.label_detail.as_ref().or(item.detail.as_ref());
    let first = said.and_then(|text| text.lines().next()).unwrap_or_default().trim();
    if first.is_empty() { kind_name(item.kind).to_owned() } else { first.to_owned() }
}

pub(super) fn count_of(count: usize, one: &'static str, many: &'static str) -> String {
    let word = if count == 1 { one } else { many };
    tr_with("{count} {word}", &[("count", &count.to_string()), ("word", tr(word))])
}

impl Shell {
    /// The completion list, under the word being typed.
    pub(super) fn draw_completion(&mut self, canvas: &mut Canvas<'_>, shown: &[Shown]) {
        let Some(list) = &self.language.list else { return };
        if shown.is_empty() {
            return;
        }
        let (pane, start) = (list.pane, list.completion.word_start);
        let selected = list.selected.min(shown.len() - 1);
        let first = list.top.min(shown.len().saturating_sub(ROWS));
        let window: Vec<(String, String, Option<u32>, Vec<usize>, bool, bool)> = shown[first..]
            .iter()
            .take(ROWS)
            .map(|one| {
                let entry = &list.completion.entries[one.entry];
                let item = &entry.item;
                (item.label.clone(), detail_of(entry), item.kind, one.positions.clone(), item.deprecated, !item.additional_edits.is_empty())
            })
            .collect();
        let column = shown.iter().any(|one| !kind_badge(list.completion.entries[one.entry].item.kind).is_empty());
        let count = count_of(shown.len(), "item", "items");
        let Some((x, y)) = self.point_of(pane, start) else { return };
        let rows: Vec<Item<'_>> = window
            .iter()
            .enumerate()
            .map(|(index, (label, detail, kind, matched, faint, imports))| {
                let badge = kind_badge(*kind);
                Item {
                    badge,
                    tint: chip_tint(badge),
                    column,
                    title: label,
                    matched,
                    tag: if *imports { "auto-import" } else { "" },
                    detail,
                    dim: *faint,
                    chosen: first + index == selected,
                }
            })
            .collect();
        let widest = rows.iter().map(|row| cards::item_width(canvas, row)).fold(0.0_f32, f32::max);
        let width = (widest + 24.0).clamp(MIN_W, MAX_W).min(self.window.0 - 8.0);
        let parts = [Part::Up, Part::Down, Part::Word(tr("select")), Part::Cap("Tab"), Part::Word(tr("accept"))];
        let o = List { rows: rows.len(), parts: &parts, note: &count, ..List::default() };
        let height = o.height();
        let screen = Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - TITLE_H - STATUS_H).max(0.0));
        let anchor = Rect::new(x, y, 1.0, self.code.line_height);
        let (left, top) = card_origin(anchor, screen, width, height);
        let area = Rect::new(left, top, width, height);
        self.controls.block(area);
        self.hits.push(area, Hit::Panel);
        if let Some(list) = &mut self.language.list {
            list.area = area;
        }
        let p = loog_ui::kit::appearing(&mut self.controls.ui, loog_ui::core::id("completion"));
        let ui = &mut self.controls.ui;
        let mut placed = Default::default();
        loog_ui::kit::settle(canvas, p, 4.0, |canvas| {
            let at: cards::ListPlace = cards::list(canvas, ui, &inks(), area, o);
            for (r, row) in at.rows.iter().zip(&rows) {
                cards::item_row(canvas, ui, &inks(), *r, row);
            }
            placed = at;
        });
        for (index, r) in placed.rows.iter().enumerate() {
            self.hits.push(*r, Hit::PickRow(first + index));
        }
        if let (Some(top), Some(bottom)) = (placed.rows.first(), placed.rows.last()) {
            let view = Rect::new(top.x, top.y, top.w, bottom.y + bottom.h - top.y);
            let next = self.controls.row_bar(canvas, "bar completion", view, first, shown.len().saturating_sub(ROWS));
            if next != first {
                if let Some(list) = &mut self.language.list {
                    list.top = next;
                }
            }
        }
    }

    /// The pointer moved onto a row of a list: that row is the chosen one.
    pub(super) fn hover_pick(&mut self, row: usize) -> bool {
        let selected = if let Some(picker) = &mut self.language.picker {
            &mut picker.selected
        } else if let Some(list) = &mut self.language.list {
            &mut list.selected
        } else {
            return false;
        };
        let changed = *selected != row;
        *selected = row;
        changed
    }
}

// ---- the lists a server's offers are picked from --------------------------------

const BELOW_TOP: f32 = 24.0;
const FIELD_W: f32 = 440.0;

/// What the open list is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Offer {
    Actions,
    Symbols,
    WorkspaceSymbols,
    Lenses,
    Rename,
    /// Where a symbol is used or declared, grouped by file.
    Places,
    /// The calls or types around one.
    Related,
    Problems,
}

impl Offer {
    /// Whether it is one of the wide lists with a filter.
    fn is_panel(self) -> bool {
        matches!(self, Self::Places | Self::Related | Self::Problems)
    }
}

/// What heads a wide list, and what its rows are called.
#[derive(Clone, Default)]
pub(super) struct Head {
    pub(super) chip: &'static str,
    pub(super) title: String,
    pub(super) aside: &'static str,
    pub(super) noun: (&'static str, &'static str),
}

/// Lines of files that are not open, by file and line number.
type Previews = HashMap<(PathBuf, u32), String>;

fn read_previews(wanted: HashMap<PathBuf, Vec<u32>>) -> mpsc::Receiver<Previews> {
    const MOST: u64 = 4 * 1024 * 1024;
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut found = Previews::new();
        for (path, lines) in wanted {
            if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MOST) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let all: Vec<&str> = text.lines().collect();
            for line in lines {
                if let Some(said) = all.get(line as usize) {
                    found.insert((path.clone(), line), said.chars().take(300).collect());
                }
            }
        }
        let _ = send.send(found);
    });
    receive
}

#[derive(Default)]
pub(crate) struct PickItem {
    pub(super) label: String,
    pub(super) detail: String,
    pub(super) badge: &'static str,
    pub(super) faint: bool,
    /// The heading it is folded under.
    pub(super) under: Option<String>,
    /// Nothing for a heading, which folds and unfolds instead.
    pub(super) choice: Option<Choice>,
}

/// A list over the code that takes the keys while it is open.
pub(crate) struct Picker {
    offer: Offer,
    pane: PaneId,
    file: Option<FileId>,
    version: u64,
    /// Where the caret was: what was asked about.
    caret: usize,
    /// The place in the text it opens beside; the top centre without one.
    anchor: Option<usize>,
    pub(super) field: Option<Field>,
    entries: Vec<PickItem>,
    /// The rows that pass what is typed, and the characters it spelled.
    shown: Vec<(usize, Vec<usize>)>,
    selected: usize,
    top: usize,
    /// Rows in view.
    visible: usize,
    unfolded: HashSet<String>,
    head: Head,
    previews: Option<mpsc::Receiver<Previews>>,
}

impl Picker {
    /// Whether lines of its rows are still being read.
    pub(super) fn reading(&self) -> bool {
        self.previews.is_some()
    }

    fn typed(&self) -> &str {
        self.field.as_ref().map_or("", Field::text)
    }

    /// Lists again what matches the field, from the top.
    fn refilter(&mut self) {
        // A server that searches itself has already matched, and ranked.
        let panel = self.offer.is_panel();
        let typed = match self.offer {
            Offer::Symbols => self.typed().to_owned(),
            _ if panel => self.typed().to_owned(),
            _ => String::new(),
        };
        let mut shown: Vec<(usize, i32, Vec<usize>)> = self
            .entries
            .iter()
            .enumerate()
            // What a filter finds is shown whether or not its group is folded.
            .filter(|(_, entry)| (panel && !typed.is_empty()) || entry.under.as_ref().is_none_or(|name| self.unfolded.contains(name)))
            .filter(|(_, entry)| !(panel && !typed.is_empty() && entry.choice.is_none()))
            .filter_map(|(at, entry)| {
                if typed.is_empty() {
                    return Some((at, 0, Vec::new()));
                }
                let found = fuzzy(&typed, &entry.label)?;
                Some((at, found.score, found.positions))
            })
            .collect();
        if panel && !typed.is_empty() {
            // A group is named over what it still holds.
            let mut grouped = Vec::new();
            let mut last: Option<&str> = None;
            for row in shown {
                let under = self.entries[row.0].under.as_deref();
                if let Some(name) = under.filter(|name| last != Some(name)) {
                    let heading = self.entries.iter().position(|e| e.choice.is_none() && e.label == name);
                    grouped.extend(heading.map(|at| (at, 0, Vec::new())));
                    last = Some(name);
                }
                grouped.push(row);
            }
            shown = grouped;
        } else if !typed.is_empty() {
            shown.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        }
        self.shown = shown.into_iter().map(|(at, _, matched)| (at, matched)).collect();
        // The first place, not the name of its file.
        let first = self.shown.iter().position(|(at, _)| self.entries[*at].choice.is_some());
        (self.selected, self.top) = (0, 0);
        self.select(first.unwrap_or(0));
    }

    fn select(&mut self, row: usize) {
        self.selected = row.min(self.shown.len().saturating_sub(1));
        self.top = self.top.clamp((self.selected + 1).saturating_sub(self.visible), self.selected);
    }
}

impl Shell {
    pub(super) fn picker_open(&self) -> bool {
        self.language.picker.is_some()
    }

    fn pick(&mut self, offer: Offer, anchor: bool, field: Option<Field>, head: Head, entries: Vec<PickItem>) {
        let pane = self.workspace.active_pane();
        let Some(editor) = self.workspace.editor(pane) else { return };
        let (caret, version) = (editor.cursor(), editor.buffer().version());
        let anchor = anchor.then(|| match offer {
            Offer::Places => symbol_at(editor.buffer().text(), caret).0,
            Offer::Rename => editor.word_range(caret).start,
            _ => caret,
        });
        self.language.list = None;
        self.language.info = None;
        // Groups of places start open; groups of actions start folded.
        let entries_headings = match offer.is_panel() {
            true => entries.iter().filter_map(|entry| entry.under.clone()).collect(),
            false => HashSet::new(),
        };
        let mut picker = Picker {
            offer,
            pane,
            file: self.workspace.pane_document(pane),
            version,
            caret,
            anchor,
            field,
            entries,
            shown: Vec::new(),
            selected: 0,
            top: 0,
            visible: ROWS,
            unfolded: entries_headings,
            head,
            previews: None,
        };
        picker.refilter();
        self.language.picker = Some(picker);
        self.follow = true;
    }

    pub(super) fn pick_actions(&mut self, entries: Vec<PickItem>) {
        self.pick(Offer::Actions, true, None, Head::default(), entries);
    }

    pub(super) fn pick_lenses(&mut self, entries: Vec<PickItem>) {
        self.pick(Offer::Lenses, false, None, Head::default(), entries);
    }

    pub(super) fn pick_symbols(&mut self, entries: Vec<PickItem>) {
        self.pick(Offer::Symbols, false, Some(Field::default()), Head::default(), entries);
    }

    /// The field is up at once; rows come as the server answers what is typed.
    pub(super) fn pick_workspace_symbols(&mut self) {
        self.pick(Offer::WorkspaceSymbols, false, Some(Field::default()), Head::default(), Vec::new());
    }

    pub(super) fn found_workspace_symbols(&mut self, entries: Vec<PickItem>) {
        if let Some(picker) = self.language.picker.as_mut().filter(|p| p.offer == Offer::WorkspaceSymbols) {
            picker.entries = entries;
            picker.refilter();
        }
    }

    pub(super) fn pick_new_name(&mut self, name: String) {
        let mut field = Field::default();
        field.set(&name);
        self.pick(Offer::Rename, true, Some(field), Head::default(), Vec::new());
    }

    /// Places a server found, under the names of their files.
    pub(super) fn pick_places(&mut self, mut head: Head, places: Vec<(PathBuf, Span)>) {
        let pane = self.workspace.active_pane();
        if let Some(editor) = self.workspace.editor(pane) {
            head.title = symbol_at(editor.buffer().text(), editor.cursor()).1.to_owned();
        }
        let root = self.explorer.root().map(Path::to_path_buf);
        let mut places = places;
        places.sort_by(|a, b| (&a.0, a.1.start.line).cmp(&(&b.0, b.1.start.line)));
        let mut entries = Vec::new();
        let mut wanted: HashMap<PathBuf, Vec<u32>> = HashMap::new();
        for (path, span) in places {
            let name = root.as_deref().and_then(|root| path.strip_prefix(root).ok()).unwrap_or(&path).display().to_string();
            let line = span.start.line;
            let open = self.workspace.file_id_for_path(&path).and_then(|file| self.workspace.core.documents.get(&file));
            let label = match open {
                Some(document) => document.buffer.text().lines().nth(line as usize).unwrap_or_default().chars().take(300).collect(),
                None => {
                    wanted.entry(path.clone()).or_default().push(line);
                    String::new()
                }
            };
            entries.push((name, PickItem { label, detail: (line + 1).to_string(), choice: Some(Choice::Location(path, span)), ..PickItem::default() }));
        }
        let entries = grouped(entries);
        self.pick(Offer::Places, true, Some(Field::default()), head, entries);
        if let Some(picker) = self.language.picker.as_mut().filter(|_| !wanted.is_empty()) {
            picker.previews = Some(read_previews(wanted));
        }
    }

    pub(super) fn pick_related(&mut self, head: Head, entries: Vec<PickItem>) {
        self.pick(Offer::Related, false, Some(Field::default()), head, entries);
    }

    /// `entries` are each a file's name and a problem in it.
    pub(super) fn pick_problems(&mut self, entries: Vec<(String, PickItem)>) {
        let head = Head { chip: "diag", title: count_of(entries.len(), "problem", "problems"), aside: "", noun: ("problem", "problems") };
        self.pick(Offer::Problems, false, Some(Field::default()), head, grouped(entries));
    }

    /// Gives the places of files that were not open their lines.
    pub(super) fn poll_previews(&mut self) -> bool {
        let Some(picker) = &mut self.language.picker else { return false };
        let found = match picker.previews.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(found)) => found,
            Some(Err(mpsc::TryRecvError::Disconnected)) => Previews::new(),
            _ => return false,
        };
        picker.previews = None;
        for entry in &mut picker.entries {
            if let Some(Choice::Location(path, span)) = &entry.choice {
                if let Some(line) = found.get(&(path.clone(), span.start.line)) {
                    entry.label.clone_from(line);
                }
            }
        }
        let (selected, top) = (picker.selected, picker.top);
        picker.refilter();
        (picker.selected, picker.top) = (selected, top);
        true
    }

    /// What is typed into the field changed.
    pub(super) fn picker_typed(&mut self) {
        let Some(picker) = &mut self.language.picker else { return };
        match picker.offer {
            Offer::WorkspaceSymbols => {
                let query = picker.typed().to_owned();
                if query.is_empty() {
                    picker.entries.clear();
                    picker.refilter();
                } else {
                    self.find_workspace_symbols(&query);
                }
            }
            Offer::Symbols | Offer::Places | Offer::Related | Offer::Problems => picker.refilter(),
            _ => {}
        }
    }

    pub(super) fn picker_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(picker) = &mut self.language.picker else { return false };
        let count = picker.shown.len();
        match key {
            Key::Escape => self.language.picker = None,
            Key::Down if count > 0 => picker.select((picker.selected + 1) % count),
            Key::Up if count > 0 => picker.select((picker.selected + count - 1) % count),
            Key::PageDown => picker.select(picker.selected + picker.visible),
            Key::PageUp => picker.select(picker.selected.saturating_sub(picker.visible)),
            Key::Enter => {
                let row = picker.selected;
                self.take_pick(row);
            }
            _ => {
                let Some(field) = &mut picker.field else {
                    // Anything else leaves a list without a field behind.
                    self.language.picker = None;
                    return false;
                };
                let before = field.text().to_owned();
                if !field.key(key, mods) {
                    return false;
                }
                if field.text() != before {
                    self.picker_typed();
                }
            }
        }
        true
    }

    /// Does what the row stands for.
    pub(super) fn take_pick(&mut self, row: usize) {
        let Some(picker) = &mut self.language.picker else { return };
        if picker.offer == Offer::Rename {
            let name = picker.typed().trim().to_owned();
            let caret = picker.caret;
            let same = self.workspace.editor(picker.pane).is_some_and(|editor| {
                editor.buffer().text().get(editor.word_range(caret)) == Some(name.as_str())
            });
            self.language.picker = None;
            if !name.is_empty() && !same {
                self.rename_symbol(name);
            }
            return;
        }
        let Some(&(at, _)) = picker.shown.get(row) else { return };
        let Some(entry) = picker.entries.get(at) else { return };
        match entry.choice.clone() {
            None => {
                let name = entry.label.clone();
                if !picker.unfolded.remove(&name) {
                    picker.unfolded.insert(name);
                }
                picker.refilter();
                let heading = picker.shown.iter().position(|(i, _)| *i == at).unwrap_or(0);
                picker.select(heading);
            }
            Some(_) if entry.faint && picker.offer == Offer::Actions => {}
            Some(choice) => {
                self.language.picker = None;
                self.choose(Some(choice));
            }
        }
    }

    pub(super) fn scroll_picker(&mut self, delta: f32) {
        if let Some(picker) = &mut self.language.picker {
            let most = picker.shown.len().saturating_sub(picker.visible);
            picker.top = (picker.top as f32 - delta.signum() * 3.0).clamp(0.0, most as f32) as usize;
        }
    }

    pub(super) fn draw_picker(&mut self, canvas: &mut Canvas<'_>) {
        let Some(picker) = &self.language.picker else { return };
        let (pane, offer, anchor) = (picker.pane, picker.offer, picker.anchor);
        // What was asked about has gone: so does the list.
        let stale = offer != Offer::Problems && (self.workspace.pane_document(pane) != picker.file
            || self.workspace.editor(pane).is_none_or(|editor| {
                editor.buffer().version() != picker.version
                    || (matches!(offer, Offer::Actions | Offer::Rename) && editor.cursor() != picker.caret)
            }));
        if stale {
            self.language.picker = None;
            return;
        }
        let point = anchor.and_then(|offset| self.point_of(pane, offset));
        if offer.is_panel() {
            return self.draw_panel(canvas, point);
        }
        let Some(picker) = &self.language.picker else { return };
        let first = picker.top.min(picker.shown.len().saturating_sub(ROWS));
        let title = match offer {
            Offer::Symbols => tr("Go to symbol in file"),
            Offer::WorkspaceSymbols => tr("Go to symbol in workspace"),
            Offer::Rename => tr("Rename"),
            Offer::Lenses => tr("Code lenses"),
            _ => "",
        };
        let empty = match offer {
            Offer::Rename => tr("Type the new name, then press Enter"),
            Offer::WorkspaceSymbols if picker.typed().is_empty() => tr("Type to search the workspace"),
            _ => tr("No results"),
        };
        let rows: Vec<Item<'_>> = picker
            .shown
            .iter()
            .enumerate()
            .skip(first)
            .take(ROWS)
            .map(|(row, (at, matched))| {
                let entry = &picker.entries[*at];
                Item {
                    badge: entry.badge,
                    tint: chip_tint(entry.badge),
                    column: true,
                    title: &entry.label,
                    matched,
                    tag: "",
                    detail: &entry.detail,
                    dim: entry.faint,
                    chosen: row == picker.selected,
                }
            })
            .collect();
        // The sections of a grouped list have an arrow in place of a chip.
        let folds: Vec<Option<(String, bool)>> = picker
            .shown
            .iter()
            .skip(first)
            .take(ROWS)
            .map(|(at, _)| {
                let entry = &picker.entries[*at];
                entry.choice.is_none().then(|| (entry.label.clone(), picker.unfolded.contains(&entry.label)))
            })
            .collect();
        let count = if offer == Offer::Actions {
            count_of(picker.entries.iter().filter(|entry| entry.choice.is_some()).count(), "action", "actions")
        } else {
            String::new()
        };
        let keys = [Part::Up, Part::Down, Part::Word(tr("select")), Part::Cap("Enter"), Part::Word(tr("apply"))];
        let parts: &[Part<'_>] = if offer == Offer::Actions { &keys } else { &[] };
        let screen = Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - TITLE_H - STATUS_H).max(0.0));
        let widest = rows.iter().map(|row| cards::item_width(canvas, row)).fold(0.0_f32, f32::max);
        let width = (widest + 24.0).clamp(LIST_W, MAX_W).min(self.window.0 - 8.0);
        let o = List { title, field: picker.field.is_some(), rows: rows.len(), empty, parts, note: &count, ..List::default() };
        let height = o.height();
        let (left, top) = match point {
            Some((x, y)) => card_origin(Rect::new(x, y, 1.0, self.code.line_height), screen, width, height),
            None => (((self.window.0 - width) * 0.5).max(4.0), screen.y + BELOW_TOP),
        };
        let area = Rect::new(left, top, width, height);
        self.controls.block(area);
        self.hits.push(area, Hit::Panel);
        let p = loog_ui::kit::appearing(&mut self.controls.ui, loog_ui::core::id("picker"));
        let ui = &mut self.controls.ui;
        let mut placed = cards::ListPlace::default();
        loog_ui::kit::settle(canvas, p, 4.0, |canvas| {
            placed = cards::list(canvas, ui, &inks(), area, o);
            for (r, row) in placed.rows.iter().zip(&rows) {
                cards::item_row(canvas, ui, &inks(), *r, row);
            }
        });
        for (index, r) in placed.rows.iter().enumerate() {
            self.hits.push(*r, Hit::PickRow(first + index));
            if let Some(Some((label, open))) = folds.get(index) {
                let name = format!("pick-arrow {label}");
                chevron(canvas, &mut self.controls.ui, &name, r.x + 16.0, r.y + r.h * 0.5, *open);
            }
        }
        if let (Some(r), Some(field)) = (placed.field, &picker.field) {
            let ui = &mut self.controls.ui;
            canvas.font(Font::SANS, |canvas| field.draw_bare(canvas, ui, r, "", true));
        }
        let most = picker.shown.len().saturating_sub(ROWS);
        if let (Some(top), Some(bottom)) = (placed.rows.first(), placed.rows.last()) {
            let view = Rect::new(top.x, top.y, top.w, bottom.y + bottom.h - top.y);
            let next = self.controls.row_bar(canvas, "bar picker", view, first, most);
            if next != first {
                if let Some(picker) = &mut self.language.picker {
                    picker.top = next;
                }
            }
        }
    }
}

/// The name the caret is on or just after, and where it starts.
pub(super) fn symbol_at(text: &str, caret: usize) -> (usize, &str) {
    let named = |c: char| c.is_alphanumeric() || c == '_';
    let caret = caret.min(text.len());
    let start = text[..caret].rfind(|c| !named(c)).map_or(0, |at| at + text[at..].chars().next().map_or(1, char::len_utf8));
    let end = text[caret..].find(|c| !named(c)).map_or(text.len(), |at| caret + at);
    (start, &text[start..end])
}

/// Puts each file's rows under its name and their number.
fn grouped(entries: Vec<(String, PickItem)>) -> Vec<PickItem> {
    let mut counts: Vec<(String, Vec<PickItem>)> = Vec::new();
    for (name, mut entry) in entries {
        entry.under = Some(name.clone());
        match counts.iter_mut().find(|(known, _)| *known == name) {
            Some((_, rows)) => rows.push(entry),
            None => counts.push((name, vec![entry])),
        }
    }
    let mut all = Vec::new();
    for (name, rows) in counts {
        all.push(PickItem { label: name, detail: rows.len().to_string(), ..PickItem::default() });
        all.extend(rows);
    }
    all
}

/// The widest the list of places gets; the others take the whole width.
const PLACES_W: f32 = 760.0;
/// How much of the height a wide list may take.
const PANEL_SHARE: f32 = 0.45;

impl Shell {
    /// A wide list with a filter: beside the symbol it is about, or along the bottom.
    fn draw_panel(&mut self, canvas: &mut Canvas<'_>, point: Option<(f32, f32)>) {
        let screen = Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - TITLE_H - STATUS_H).max(0.0));
        let line_height = self.code.line_height;
        let Some(picker) = &mut self.language.picker else { return };
        let total = picker.entries.iter().filter(|entry| entry.choice.is_some()).count();
        let found = picker.shown.iter().filter(|(at, _)| picker.entries[*at].choice.is_some()).count();
        let noun = tr(if total == 1 { picker.head.noun.0 } else { picker.head.noun.1 });
        let note = if picker.typed().is_empty() {
            format!("{total} {noun}")
        } else {
            tr_with("{shown} of {total} {word}", &[("shown", &found.to_string()), ("total", &total.to_string()), ("word", noun)])
        };
        let head = picker.head.clone();
        let places = picker.offer == Offer::Places;
        let keys = [
            Part::Up,
            Part::Down,
            Part::Word(tr("select")),
            Part::Cap("Enter"),
            Part::Word(tr("open")),
            Part::Cap("Esc"),
            Part::Word(tr("close")),
        ];
        let mut o = if places {
            List { title: &head.title, chip: head.chip, heading: head.aside, field: true, empty: tr("No results"), parts: &keys, note: &note, ..List::default() }
        } else {
            List { title: &head.title, field: true, closable: true, empty: tr("No results"), ..List::default() }
        };
        let most = (screen.h * PANEL_SHARE).max(90.0).min((screen.h - 8.0).max(0.0));
        picker.visible = o.room(most);
        picker.top = picker.top.min(picker.shown.len().saturating_sub(picker.visible));
        let first = picker.top;
        o.rows = picker.shown.len().saturating_sub(first).min(picker.visible);
        let height = o.height();
        let width = if places { (screen.w - 8.0).clamp(0.0, PLACES_W) } else { (screen.w - 8.0).max(0.0) };
        let (left, top) = match point.filter(|_| places) {
            Some((x, y)) => card_origin(Rect::new(x, y, 1.0, line_height), screen, width, height),
            None => (screen.x + ((screen.w - width) * 0.5).max(4.0), screen.y + screen.h - height - 4.0),
        };
        let area = Rect::new(left, top, width, height);
        self.controls.block(area);
        self.hits.push(area, Hit::Panel);
        let p = loog_ui::kit::appearing(&mut self.controls.ui, loog_ui::core::id("picker"));
        let ui = &mut self.controls.ui;
        let mut placed = cards::ListPlace::default();
        loog_ui::kit::settle(canvas, p, 4.0, |canvas| placed = cards::list(canvas, ui, &inks(), area, o));
        if let Some(at) = placed.close {
            self.hits.push(at, Hit::PickClose);
        }
        let Some(picker) = &self.language.picker else { return };
        if let (Some(r), Some(field)) = (placed.field, &picker.field) {
            let ui = &mut self.controls.ui;
            let hint = if places { tr("Filter references") } else { "" };
            canvas.font(Font::SANS, |canvas| field.draw_bare(canvas, ui, r, hint, true));
        }
        let ui = &mut self.controls.ui;
        for (slot, r) in placed.rows.iter().enumerate() {
            let row = first + slot;
            let Some((at, matched)) = picker.shown.get(row) else { break };
            let entry = &picker.entries[*at];
            let selected = row == picker.selected;
            let open = picker.unfolded.contains(&entry.label);
            if entry.choice.is_none() && places {
                let (folders, name) = match entry.label.rfind(['/', '\\']) {
                    Some(at) => (&entry.label[..at], &entry.label[at + 1..]),
                    None => ("", entry.label.as_str()),
                };
                let (x, y) = cards::group_row(canvas, ui, &inks(), *r, name, folders, &entry.detail, selected);
                chevron(canvas, ui, &format!("pick-group {}", entry.label), x, y, open);
            } else if places {
                cards::code_row(canvas, ui, &inks(), *r, &entry.detail, &entry.label, &head.title, selected, entry.faint);
            } else {
                let heading = entry.choice.is_none();
                let detail = match entry.detail.parse::<usize>() {
                    Ok(count) if heading && picker.offer == Offer::Problems => count_of(count, "problem", "problems"),
                    _ => entry.detail.clone(),
                };
                let one = Item {
                    badge: entry.badge,
                    tint: chip_tint(entry.badge),
                    column: true,
                    title: &entry.label,
                    matched,
                    tag: "",
                    detail: &detail,
                    dim: entry.faint,
                    chosen: selected,
                };
                cards::item_row(canvas, ui, &inks(), *r, &one);
                if heading {
                    chevron(canvas, ui, &format!("pick-group {}", entry.label), r.x + 16.0, r.y + r.h * 0.5, open);
                }
            }
            self.hits.push(*r, Hit::PickRow(row));
        }
        let hidden = picker.shown.len().saturating_sub(picker.visible);
        if let (Some(top), Some(bottom)) = (placed.rows.first(), placed.rows.last()) {
            let view = Rect::new(top.x, top.y, top.w, bottom.y + bottom.h - top.y);
            let next = self.controls.row_bar(canvas, "bar picker", view, first, hidden);
            if next != first {
                if let Some(picker) = &mut self.language.picker {
                    picker.top = next;
                }
            }
        }
    }
}
