//! The Keymap page: every action and its keys in one table, a search that
//! takes words or keystrokes, and changes written straight to `keymap.json`.

use crate::domain::notification_center::Severity;
use super::super::icons;
use loog_ui::forms::mark_button;
use crate::features::localization::{tr, tr_dynamic, tr_with};
use super::super::keys;
use super::super::kit::{text_top, Field};
use super::*;
use loog_render::Font;
use crate::features::keys::actions::{Action, ACTIONS};
use crate::features::keys::chord::Keystroke;
use crate::features::keys::edit::{self, Row};
use crate::features::keys::record::Recorder;
use crate::features::keys::rules::Keymap;
use crate::infrastructure::keymap_filesystem;
use loog_render::{Key, Modifiers};
use std::sync::Arc;

const PAGE_WIDTH: f32 = 880.0;
const PAGE_PAD: f32 = 32.0;
const TOP: f32 = 36.0;
const HEADER: f32 = 42.0;
const TOOLBAR: f32 = 30.0;
const TOOLBAR_GAP: f32 = 16.0;
const ROW: f32 = 28.0;
/// The line under the row being edited, which says what its keystroke collides with.
const NOTE: f32 = 24.0;
const TOOL: f32 = 22.0;
const INSET: f32 = 8.0;
/// Column starts and widths as fractions of the table width.
const COLUMNS: [(f32, f32); 4] = [(0.0, 0.40), (0.40, 0.22), (0.62, 0.28), (0.90, 0.10)];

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
    /// The binding is the user's own.
    user: bool,
    /// Another action has the same keys in the same context.
    conflict: bool,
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
                user: row.is_user(),
                conflict: false,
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
                user: false,
                conflict: false,
                words: String::new(),
            });
        }
    }
    // A line collides when another action has the same keys in the same place.
    let mut owners: std::collections::HashMap<(Vec<Keystroke>, String), (String, bool)> = Default::default();
    for line in lines.iter().filter(|line| !line.keys.is_empty()) {
        let slot = owners
            .entry((line.keys.clone(), line.context.clone()))
            .or_insert_with(|| (line.action.clone(), false));
        slot.1 |= slot.0 != line.action;
    }
    for line in &mut lines {
        line.conflict = !line.keys.is_empty() && owners[&(line.keys.clone(), line.context.clone())].1;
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

/// The line under a row being edited: what to do, or what the keys collide with.
fn note(row: &Row, keys: &[Keystroke], lines: &[Shortcut]) -> String {
    if keys.is_empty() {
        return tr("Press the keystroke, then Enter to keep it or Esc to cancel. A second key within a second makes a sequence.").to_owned();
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
            .map(|line| {
                if same {
                    line.description.to_owned()
                } else {
                    format!("{} ({})", line.description, line.context)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let typed = label(keys);
    let (same, elsewhere) = (others(true), others(false));
    if !same.is_empty() {
        tr_with("{keys} already runs {actions} here. Enter keeps both; the one you write wins.", &[("keys", &typed), ("actions", &same)])
    } else if !elsewhere.is_empty() {
        tr_with("{keys} also runs {actions}. The deeper context wins.", &[("keys", &typed), ("actions", &elsewhere)])
    } else {
        tr("Not used anywhere else. Enter to keep it.").to_owned()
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
        let width = PAGE_WIDTH.min(area.w - PAGE_PAD * 2.0).max(320.0);
        let left = area.x + (area.w - width) * 0.5;
        let typing = self.page_typing(pane);
        let (lines, shown) = self.pages.keymap.shown();
        let editing = self.pages.keymap.editing.as_ref().map(|(row, r)| (row.clone(), r.keys().to_vec()));
        let edited = editing
            .as_ref()
            .and_then(|(row, _)| shown.iter().position(|&i| lines[i].edit.as_ref() == Some(row)));
        // The page scrolls as a whole, its header with the table.
        let extra = if edited.is_some() { NOTE } else { 0.0 };
        let total = TOP + HEADER + TOOLBAR + TOOLBAR_GAP + (shown.len() + 2) as f32 * ROW + extra;
        let most = (total - area.h).max(0.0);
        self.pages.keymap.scroll = self.pages.keymap.scroll.clamp(0.0, most);
        let scroll = self.pages.keymap.scroll;

        let mut targets = Vec::new();
        canvas.clip(area, |canvas| {
            let mut top = area.y + TOP - scroll;
            canvas.font(Font::BOLD, |canvas| canvas.text(left, top, 18.0, c().text_bright, tr("Keymap")));
            top += HEADER;
            self.draw_keymap_search(canvas, Rect::new(left, top, width, TOOLBAR), typing, &mut targets);
            top += TOOLBAR + TOOLBAR_GAP;

            let cell = |top: f32, column: usize| {
                let (start, span) = COLUMNS[column];
                // Stood in from the row, so that no text touches the edge of its fill.
                Rect::new(left + INSET + (width - INSET * 2.0) * start, top, (width - INSET * 2.0) * span - 8.0, ROW)
            };
            for (column, title) in [tr("COMMAND"), tr("KEYBINDING"), tr("WHEN"), tr("SOURCE")].into_iter().enumerate() {
                let r = cell(top, column);
                canvas.text(r.x, text_top(r, 11.0), 11.0, c().text_dim, title);
            }
            loog_ui::display::rule(canvas, Rect::new(left, top + ROW - 1.0, width, 1.0), c().border);
            top += ROW;

            if shown.is_empty() {
                let message = if self.pages.keymap.recording {
                    tr("Nothing is bound to these keys.").to_owned()
                } else {
                    tr_with("No actions or bindings match \u{201c}{query}\u{201d}.", &[("query", self.pages.keymap.search.text())])
                };
                canvas.text_fit(left + INSET, top + 6.0, width - INSET * 2.0, UI_SIZE, c().text_dim, &message);
            }
            for (position, &index) in shown.iter().enumerate() {
                let line = &lines[index];
                let editing_this = edited == Some(position);
                let height = if editing_this { ROW + NOTE } else { ROW };
                let row = Rect::new(left, top, width, height);
                top += height;
                if row.y + row.h < area.y || row.y > area.y + area.h {
                    continue;
                }
                let ui = &mut self.controls.ui;
                let look = loog_ui::kit::hot_row(ui, loog_ui::kit::place_id(row, 22), "", row);
                if editing_this {
                    canvas.fill(row, c().surface);
                } else {
                    loog_ui::kit::row_fill(canvas, ui, row, 0.0, look, None);
                }
                targets.push((row, KeymapHit::Row(index)));

                // The tools of a row sit at the right end of its first column.
                let first = cell(row.y, 0);
                let mut tools = Vec::new();
                if (editing_this || look.glow > 0.0) && line.edit.is_some() {
                    let (icon, name) = if line.keys.is_empty() {
                        (icondata::VsAdd, tr("Add"))
                    } else {
                        (icondata::VsEdit, tr("Change"))
                    };
                    tools.push((icon, name, KeymapHit::Edit(index)));
                    if line.resettable {
                        tools.push((icondata::VsDiscard, tr("Reset"), KeymapHit::Reset(index)));
                    }
                    if !line.keys.is_empty() {
                        tools.push((icondata::VsClose, tr("Unbind"), KeymapHit::Unbind(index)));
                    }
                }
                let from = first.x + first.w - tools.len() as f32 * TOOL;
                let room = if tools.is_empty() { first.w } else { (from - 4.0 - first.x).max(0.0) };
                let y = text_top(first, UI_SIZE);
                canvas.text_fit(first.x, y, room, UI_SIZE, c().text, line.description);

                let keys = cell(row.y, 1);
                let small = text_top(keys, 11.0);
                match &editing {
                    Some((edit, pressed)) if editing_this => {
                        let boxed = Rect::new(keys.x, keys.y + 3.0, keys.w, ROW - 6.0);
                        let id = loog_ui::kit::place_id(boxed, 45);
                        loog_ui::forms::field_frame(canvas, &mut self.controls.ui, id, boxed, Default::default(), true);
                        let (typed, color) = if pressed.is_empty() {
                            (tr("Press desired key combination").to_owned(), c().text_faint)
                        } else {
                            (label(pressed), c().accent)
                        };
                        canvas.text_fit(boxed.x + 6.0, small, boxed.w - 10.0, 11.0, color, &typed);
                        let under = Rect::new(left + INSET, row.y + ROW, width - INSET * 2.0, NOTE);
                        let text = note(edit, pressed, &lines);
                        canvas.text_fit(under.x, text_top(under, 12.0), under.w, 12.0, c().text_dim, &text);
                    }
                    _ => {
                        let color = if line.user {
                            c().accent
                        } else {
                            c().text_soft
                        };
                        let typed = label(&line.keys);
                        // Each key on its own cap; a command with none says so in words.
                        let taken = if line.keys.is_empty() {
                            canvas.text(keys.x, small, 11.0, c().text_ghost, &typed);
                            canvas.text_width(11.0, &typed)
                        } else {
                            let ui = &self.controls.ui;
                            let middle = keys.y + keys.h * 0.5;
                            let mut wide = 0.0;
                            canvas.clip(keys, |canvas| wide = loog_ui::display::kbd_caps_from(canvas, ui, keys.x, middle, &typed, color));
                            wide
                        };
                        if line.conflict {
                            let at = keys.x + taken + 10.0;
                            canvas.font(Font::BOLD, |canvas| canvas.text(at, small, 11.0, c().warning, "!"));
                        }
                        if line.edit.is_some() {
                            // Pressing the keystroke starts changing it.
                            targets.push((keys, KeymapHit::Edit(index)));
                        }
                    }
                }

                let when = cell(row.y, 2);
                let shown_in = if line.context.is_empty() {
                    line.action.clone()
                } else {
                    format!("{} \u{b7} {}", line.context, line.action)
                };
                canvas.text_fit(when.x, small, when.w, 11.0, c().text_muted, &shown_in);
                let source = cell(row.y, 3);
                let color = if line.user { c().accent } else { c().text_dim };
                canvas.text_fit(source.x, small, source.w + 8.0, 11.0, color, tr_dynamic(&line.source).as_ref());
                loog_ui::display::rule(canvas, Rect::new(left, row.y + row.h - 1.0, width, 1.0), c().active_line);

                for (slot, (icon, name, hit)) in tools.into_iter().enumerate() {
                    let r = Rect::new(from + slot as f32 * TOOL, row.y + 3.0, TOOL, ROW - 6.0);
                    let id = loog_ui::kit::place_id(r, 61 + slot as u64);
                    mark_button(canvas, &mut self.controls.ui, id, r, name, false, |canvas, x, y, ink| {
                        icons::draw(canvas, icon, x, y, 13.0, ink);
                    });
                    targets.push((r, hit));
                }
            }
        });
        self.pages.keymap.scroll = self.controls.bar(canvas, "bar keymap", area, total, scroll);
        for (rect, hit) in targets {
            let top = rect.y.max(area.y);
            let bottom = (rect.y + rect.h).min(area.y + area.h);
            if bottom > top {
                self.hits.push(Rect::new(rect.x, top, rect.w, bottom - top), page(hit));
            }
        }
    }

    /// The search box across the page, with what makes it record keystrokes
    /// at its right end.
    fn draw_keymap_search(&mut self, canvas: &mut Canvas<'_>, search: Rect, typing: bool, targets: &mut Vec<(Rect, KeymapHit)>) {
        let record = Rect::new(search.x + search.w - 29.0, search.y + 1.0, 28.0, search.h - 2.0);
        let state = &self.pages.keymap;
        if state.recording {
            let id = loog_ui::kit::place_id(search, 46);
            loog_ui::forms::field_frame(canvas, &mut self.controls.ui, id, search, Default::default(), true);
            let (text, color) = if state.recorder.is_empty() {
                (tr("Press desired key combination").to_owned(), c().text_faint)
            } else {
                (state.recorder.label(), c().accent)
            };
            canvas.text(search.x + 10.0, text_top(search, 11.0), 11.0, color, &text);
        } else {
            state.search.draw_box(canvas, &mut self.controls.ui, search, tr("Filter by action, keystroke or context"), typing);
        }
        let on = self.pages.keymap.recording;
        let id = loog_ui::core::id("keymap record keys");
        mark_button(canvas, &mut self.controls.ui, id, record, tr("Record keys"), on, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsRecordKeys, x, y, 14.0, ink);
        });
        targets.push((record, KeymapHit::Record));
        targets.push((Rect::new(search.x, search.y, search.w - 30.0, search.h), KeymapHit::Search));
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
            Err(error) => self.tell(Severity::Error, error),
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
