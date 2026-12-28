//! The Keymap page: every action and its keys in one table, a search that
//! takes words or keystrokes, and changes written straight to `keymap.json`.

use crate::features::localization::{tr, tr_with};
use super::super::keys;
use super::super::kit::{text_top, Field};
use super::*;
use crate::features::keys::actions::{Action, ACTIONS};
use crate::features::keys::chord::Keystroke;
use crate::features::keys::edit::{self, Row};
use crate::features::keys::record::Recorder;
use crate::features::keys::rules::Keymap;
use crate::infrastructure::keymap_filesystem;
use loog_render::{Key, Modifiers};
use std::sync::Arc;

const PAGE_WIDTH: f32 = 960.0;
const SEARCH_H: f32 = 30.0;
const ROW: f32 = 28.0;
/// Column starts as fractions of the table width.
const COLUMNS: [f32; 4] = [0.0, 0.42, 0.63, 0.80];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum KeymapHit {
    Blank,
    Search,
    Record,
    Row(usize),
    Edit(usize),
    Reset(usize),
    Unbind(usize),
}

/// One line of the table.
pub(crate) struct Shortcut {
    pub(crate) action: String,
    pub(crate) description: &'static str,
    pub(crate) context: String,
    source: String,
    pub(crate) keys: Vec<Keystroke>,
    /// What changing the line edits; `None` for an action that needs an argument.
    pub(crate) edit: Option<Row>,
    /// The user changed something about this action that can be undone.
    pub(crate) resettable: bool,
    words: String,
}

#[derive(Default)]
pub(crate) struct KeymapPage {
    pub(crate) search: Field,
    /// The search box records keystrokes instead of taking text.
    pub(crate) recording: bool,
    pub(crate) recorder: Recorder,
    /// The line being given a new keystroke, and what was pressed so far.
    pub(crate) editing: Option<(Row, Recorder)>,
    pub(crate) scroll: f32,
    table: Option<(Arc<Keymap>, Arc<Vec<Shortcut>>)>,
}

impl KeymapPage {
    /// Every line, rebuilt only when the keymap itself is replaced.
    fn table(&mut self) -> Arc<Vec<Shortcut>> {
        let keymap = crate::features::keys::active::current();
        if let Some((owner, lines)) = &self.table {
            if Arc::ptr_eq(owner, &keymap) {
                return lines.clone();
            }
        }
        let lines = Arc::new(shortcuts(&keymap));
        self.table = Some((keymap, lines.clone()));
        lines
    }

    /// The places of the lines the search keeps.
    pub(crate) fn shown(&mut self) -> (Arc<Vec<Shortcut>>, Vec<usize>) {
        let lines = self.table();
        let terms: Vec<String> =
            self.search.text().to_lowercase().split_whitespace().map(str::to_owned).collect();
        let pressed = self.recording.then(|| self.recorder.keys());
        let shown = (0..lines.len())
            .filter(|&i| {
                let line = &lines[i];
                match pressed {
                    Some(keys) if !keys.is_empty() => line.keys.starts_with(keys),
                    Some(_) => true,
                    None => terms.iter().all(|term| line.words.contains(term)),
                }
            })
            .collect();
        (lines, shown)
    }
}

/// Every action in catalog order with each of its bindings; one without a
/// binding gets a line of its own so that it can still be found.
fn shortcuts(keymap: &Keymap) -> Vec<Shortcut> {
    let lower = edit::lower(keymap);
    let built_in: std::collections::HashSet<Action> =
        lower.listed().into_iter().filter_map(|at| lower.entry(at).action).collect();
    let mut by_action: std::collections::HashMap<&str, Vec<_>> = Default::default();
    for at in keymap.listed() {
        if let Some(action) = keymap.entry(at).action {
            by_action.entry(action.name()).or_default().push(at);
        }
    }
    let mut lines = Vec::new();
    for meta in ACTIONS {
        let start = lines.len();
        for &at in by_action.get(meta.name).map(Vec::as_slice).unwrap_or_default() {
            let (Some(bound), Some(row)) = (keymap.entry(at).action, Row::of(keymap, at)) else {
                continue;
            };
            let action = match bound {
                Action::ActivateItem(index) => format!("{} {index}", meta.name),
                Action::VimKeys(keys) => format!("{} {}", meta.name, keys.keys()),
                Action::RunExtension(command) | Action::ExtensionKey(command) => {
                    format!("{} {}", meta.name, command.id())
                }
                _ => meta.name.to_owned(),
            };
            lines.push(Shortcut {
                action,
                description: tr(meta.description),
                context: row.place.to_string(),
                source: keymap.layer_info(at).title.clone(),
                keys: row.keys.clone(),
                resettable: row.is_user(),
                edit: Some(row),
                words: String::new(),
            });
        }
        if lines.len() == start {
            let action = Action::from_name(meta.name).ok();
            lines.push(Shortcut {
                action: meta.name.to_owned(),
                description: tr(meta.description),
                context: String::new(),
                source: String::new(),
                keys: Vec::new(),
                edit: action.map(|action| Row {
                    action,
                    place: edit::default_place(action, &lower),
                    keys: Vec::new(),
                    layer: lower.layers().first().map(|l| l.info.id.clone()).unwrap_or_default(),
                }),
                // Built-in keys the user switched off come back.
                resettable: action.is_some_and(|action| built_in.contains(&action)),
                words: String::new(),
            });
        }
    }
    for line in &mut lines {
        line.words = format!(
            "{} {} {} {} {}",
            line.description,
            line.action,
            label(&line.keys),
            line.context,
            line.source
        )
        .to_lowercase();
    }
    lines
}

fn label(keys: &[Keystroke]) -> String {
    if keys.is_empty() {
        "—".to_owned()
    } else {
        Keystroke::sequence_label(keys)
    }
}

/// What the keystroke being recorded for `row` collides with.
fn note(row: &Row, keys: &[Keystroke], lines: &[Shortcut]) -> String {
    if keys.is_empty() {
        return tr("Press a shortcut, Enter keeps it, Esc cancels; press again within a second for a sequence").to_owned();
    }
    let place = row.place.to_string();
    let others = |same: bool| {
        lines
            .iter()
            .filter(|line| {
                line.keys == keys
                    && line.edit.as_ref().is_none_or(|e| e.action != row.action)
                    && (line.context == place) == same
            })
            .map(|line| line.description)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let typed = label(keys);
    let (same, elsewhere) = (others(true), others(false));
    if !same.is_empty() {
        tr_with("{keys} is already used here by {actions}. Enter keeps both, and yours wins", &[("keys", &typed), ("actions", &same)])
    } else if !elsewhere.is_empty() {
        tr_with("{keys} is also used elsewhere by {actions}. The more specific context wins", &[("keys", &typed), ("actions", &elsewhere)])
    } else {
        tr("Not used elsewhere, Enter keeps it").to_owned()
    }
}

/// The keystroke of a character that arrives as text.
fn typed_stroke(c: char) -> Option<Keystroke> {
    keys::typed(c.to_ascii_lowercase())
}

impl Shell {
    pub(super) fn draw_keymap(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        let page = move |hit| Hit::Keymap(pane, hit);
        self.hits.push(area, page(KeymapHit::Blank));
        let width = PAGE_WIDTH.min(area.w - 48.0).max(320.0);
        let left = area.x + (area.w - width) * 0.5;
        let search = Rect::new(left, area.y + 16.0, width - 96.0, SEARCH_H);
        let state = &mut self.pages.keymap;
        if state.recording {
            canvas.outline(search, 4.0, 1.0, c().bg, c().accent);
            let (text, color) = if state.recorder.is_empty() {
                (tr("Press a shortcut to find it, Esc leaves").to_owned(), c().text_faint)
            } else {
                (state.recorder.label(), c().text_bright)
            };
            canvas.text(search.x + 8.0, text_top(search, UI_SIZE), UI_SIZE, color, &text);
        } else {
            state.search.draw(canvas, search, tr("Filter by name, shortcut or context"));
        }
        let record = Rect::new(search.x + search.w + 8.0, search.y, 88.0, SEARCH_H);
        let on = self.pages.keymap.recording;
        let hovered = self.hover == Some(page(KeymapHit::Record));
        canvas.outline(record, 4.0, 1.0, if hovered { c().active_tab } else { c().bg }, c().border);
        let color = if on { c().accent } else { c().text_muted };
        canvas.text(record.x + 8.0, text_top(record, 12.0), 12.0, color, tr("Find by Key"));
        self.hits.push(search, page(KeymapHit::Search));
        self.hits.push(record, page(KeymapHit::Record));

        let head = Rect::new(left, search.y + SEARCH_H + 12.0, width, 24.0);
        for (title, at) in [tr("Action"), tr("Keyboard Shortcuts"), tr("Context"), tr("Source")].into_iter().zip(COLUMNS) {
            canvas.text(head.x + at * width, text_top(head, 11.0), 11.0, c().text_dim, title);
        }
        canvas.fill(Rect::new(left, head.y + head.h - 1.0, width, 1.0), c().border);

        let list = Rect::new(area.x, head.y + head.h, area.w, (area.y + area.h - head.y - head.h).max(0.0));
        let (lines, shown) = self.pages.keymap.shown();
        let editing = self.pages.keymap.editing.as_ref().map(|(row, r)| (row.clone(), r.keys().to_vec()));
        let edited = editing
            .as_ref()
            .and_then(|(row, _)| shown.iter().position(|&i| lines[i].edit.as_ref() == Some(row)));
        let extra = if edited.is_some() { ROW } else { 0.0 };
        let most = (shown.len() as f32 * ROW + extra - list.h).max(0.0);
        self.pages.keymap.scroll = self.pages.keymap.scroll.clamp(0.0, most);
        let scroll = self.pages.keymap.scroll;
        if shown.is_empty() {
            canvas.text(left, list.y + 8.0, 12.0, c().text_dim, tr("No matching action or shortcut"));
        }
        let hover = self.hover;
        let first = ((scroll - extra).max(0.0) / ROW) as usize;
        let mut targets = Vec::new();
        canvas.clip(list, |canvas| {
            for position in first..shown.len() {
                let index = shown[position];
                let line = &lines[index];
                let below = if edited.is_some_and(|e| position > e) { ROW } else { 0.0 };
                let row = Rect::new(left, list.y + position as f32 * ROW + below - scroll, width, ROW);
                if row.y > list.y + list.h {
                    break;
                }
                let editing_this = edited == Some(position);
                let hovered = matches!(hover, Some(Hit::Keymap(_,
                    KeymapHit::Row(i) | KeymapHit::Edit(i) | KeymapHit::Reset(i) | KeymapHit::Unbind(i)))
                    if i == index);
                if editing_this {
                    canvas.fill(row, c().selection);
                } else if hovered {
                    canvas.fill(row, c().active_line);
                }
                let y = text_top(row, 12.0);
                let cell = |n: usize| {
                    let end = COLUMNS.get(n + 1).copied().unwrap_or(1.0);
                    (left + COLUMNS[n] * width, (end - COLUMNS[n]) * width - 8.0)
                };
                let (x, w) = cell(0);
                canvas.text_fit(x + 4.0, y, w - 4.0, 12.0, c().text, line.description);
                let (x, w) = cell(1);
                match &editing {
                    Some((_, pressed)) if editing_this => {
                        let typed = if pressed.is_empty() { "…".into() } else { label(pressed) };
                        canvas.text_fit(x, y, w, 12.0, c().accent, &typed);
                    }
                    _ => canvas.text_fit(x, y, w, 12.0, c().text_soft, &label(&line.keys)),
                }
                let (x, w) = cell(2);
                canvas.text_fit(x, y, w, 12.0, c().text_dim, &line.context);
                targets.push((row, KeymapHit::Row(index)));
                let (x, w) = cell(3);
                if hovered && !editing_this && line.edit.is_some() {
                    let mut buttons = vec![(tr("Change"), KeymapHit::Edit(index))];
                    if line.resettable {
                        buttons.push((tr("Reset"), KeymapHit::Reset(index)));
                    }
                    if !line.keys.is_empty() {
                        buttons.push((tr("Unbind"), KeymapHit::Unbind(index)));
                    }
                    for (n, (text, hit)) in buttons.into_iter().enumerate() {
                        let button = Rect::new(x + n as f32 * 40.0, row.y + 2.0, 38.0, ROW - 4.0);
                        if hover == Some(page(hit)) {
                            canvas.round(button, 4.0, c().active_tab);
                        }
                        canvas.text(button.x + 7.0, y, 12.0, c().text_muted, text);
                        targets.push((button, hit));
                    }
                } else {
                    canvas.text_fit(x, y, w, 12.0, c().text_dim, &line.source);
                }
                if let (true, Some((edit, pressed))) = (editing_this, &editing) {
                    let under = Rect::new(left, row.y + ROW, width, ROW);
                    let text = note(edit, pressed, &lines);
                    canvas.text_fit(left + 4.0, text_top(under, 11.0), width - 8.0, 11.0, c().warning, &text);
                }
            }
        });
        for (rect, hit) in targets {
            let top = rect.y.max(list.y);
            let bottom = (rect.y + rect.h).min(list.y + list.h);
            if bottom > top {
                self.hits.push(Rect::new(rect.x, top, rect.w, bottom - top), page(hit));
            }
        }
    }

    pub(super) fn keymap_click(&mut self, hit: KeymapHit, clicks: u8) {
        let lines = self.pages.keymap.table();
        match hit {
            KeymapHit::Blank => {}
            KeymapHit::Search => {}
            KeymapHit::Record => self.toggle_recording(),
            KeymapHit::Row(index) if clicks >= 2 => self.edit_shortcut(index),
            KeymapHit::Row(_) => {}
            KeymapHit::Edit(index) => self.edit_shortcut(index),
            KeymapHit::Reset(index) => {
                if let Some(row) = lines.get(index).and_then(|l| l.edit.clone()) {
                    let keymap = crate::features::keys::active::current();
                    let lower = edit::lower(&keymap);
                    self.write_keymap(|text| edit::reset(text, row.action, &lower));
                }
            }
            KeymapHit::Unbind(index) => {
                if let Some(row) = lines.get(index).and_then(|l| l.edit.clone()) {
                    self.write_keymap(|text| edit::unbind(text, &row));
                }
            }
        }
    }

    fn edit_shortcut(&mut self, index: usize) {
        let row = self.pages.keymap.table().get(index).and_then(|l| l.edit.clone());
        self.pages.keymap.editing = row.map(|row| (row, Recorder::default()));
    }

    fn toggle_recording(&mut self) {
        let state = &mut self.pages.keymap;
        state.recording = !state.recording;
        state.recorder.clear();
        state.scroll = 0.0;
    }

    /// Changes `keymap.json` and takes it over.
    fn write_keymap(&mut self, change: impl FnOnce(&str) -> Result<String, String>) {
        let Some(path) = &self.keymap_file else { return };
        match keymap_filesystem::edit_at(path, change) {
            Ok(()) => self.reload_keymap(),
            Err(error) => self.message = Some(error),
        }
    }

    /// While a keystroke is being recorded every key belongs to the page.
    /// Returns whether it took this one.
    pub(super) fn keymap_key(&mut self, stroke: Option<Keystroke>, key: Option<Key>, mods: Modifiers) -> bool {
        if key == Some(Key::Char('k')) && mods.alt && !mods.ctrl {
            self.toggle_recording();
            return true;
        }
        let state = &mut self.pages.keymap;
        if let Some((row, recorder)) = &mut state.editing {
            match key {
                Some(Key::Escape) => state.editing = None,
                Some(Key::Enter) if !recorder.is_empty() => {
                    let (row, keys) = (row.clone(), recorder.keys().to_vec());
                    state.editing = None;
                    self.write_keymap(|text| edit::rebind(text, &row, &keys));
                }
                _ => {
                    if let Some(stroke) = stroke {
                        recorder.push(stroke, Instant::now());
                    }
                }
            }
            return true;
        }
        if state.recording {
            if key == Some(Key::Escape) {
                self.toggle_recording();
            } else if let Some(stroke) = stroke {
                state.recorder.push(stroke, Instant::now());
                state.scroll = 0.0;
            }
            return true;
        }
        false
    }

    /// Whether what is typed now is recorded rather than written somewhere.
    pub(super) fn recording_keys(&self) -> bool {
        self.page_focus() == Some(crate::app::workspace::AppPage::Keymap)
            && (self.pages.keymap.recording || self.pages.keymap.editing.is_some())
    }

    pub(super) fn keymap_typed(&mut self, c: char) -> bool {
        self.keymap_key(typed_stroke(c), None, Modifiers::default())
    }
}
