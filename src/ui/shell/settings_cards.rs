//! The settings shown as cards: the terminals that can be opened, the
//! encodings tried and the rules that give a file its language.

use loog_ui::display::{badge, Badge};
use super::controls::styled_face;
use super::draw::plain_path;
use super::super::icons;
use super::settings_page::{Change, SettingsHit};
use super::super::kit::{text_top, Field};
use super::*;
use crate::features::localization::{tr, tr_with};
use crate::features::settings::registry::{self, List};
use crate::features::terminal::profiles::{format_arguments, parse_arguments, ShellOption, ShellProfile};
use crate::features::terminal::ShellKind;
use crate::infrastructure::terminal::profiles::{options, resolve_program};
use loog_render::Key;
use loog_ui::forms::{icon_button, radio_mark, ButtonStyle, Size, Variant};

const HEAD: f32 = 58.0;
const ENTRY: f32 = 32.0;
const FOOT: f32 = 48.0;
const ERROR: f32 = 20.0;
const FIELD: f32 = 26.0;
const SHELL_ROW: f32 = 48.0;
const SHELL_FOOT: f32 = 20.0;
const FORM_TITLE: f32 = 44.0;
const FORM_FIELD: f32 = 30.0;
const FORM_STRIDE: f32 = 40.0;
const FORM: f32 = FORM_TITLE + FORM_STRIDE * 2.0 + FORM_FIELD + 14.0 + 28.0 + 16.0;

/// The terminal being added or changed.
#[derive(Default)]
pub(crate) struct ShellForm {
    /// `None` while it is new.
    pub(crate) id: Option<u64>,
    /// Name, executable and arguments.
    pub(crate) fields: [Field; 3],
    error: Option<String>,
}

/// What is typed into the cards.
#[derive(Default)]
pub(crate) struct Cards {
    /// The pattern and the language of a file association.
    pub(crate) association: [Field; 2],
    error: Option<String>,
    pub(crate) shell: Option<ShellForm>,
    focused: Typing,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Typing {
    #[default]
    Pattern,
    Language,
    Shell(usize),
}

impl Cards {
    /// The field of a card that has the keys.
    pub(crate) fn field(&mut self) -> Option<&mut Field> {
        match self.focused {
            Typing::Pattern => Some(&mut self.association[0]),
            Typing::Language => Some(&mut self.association[1]),
            Typing::Shell(at) => self.shell.as_mut().map(|form| &mut form.fields[at]),
        }
    }

    /// Typing puts away what was wrong with what was typed before.
    pub(crate) fn typed(&mut self) {
        self.error = None;
        if let Some(form) = &mut self.shell {
            form.error = None;
        }
    }
}

pub(super) fn list_height(list: List, count: usize, error: bool) -> f32 {
    let error = if error && list == List::Associations { ERROR } else { 0.0 };
    HEAD + count.max(1) as f32 * ENTRY + 2.0 + FOOT + error
}

fn quiet_button() -> ButtonStyle {
    ButtonStyle { variant: Variant::Secondary, size: Size::Xs, ..Default::default() }
}

impl Shell {
    pub(super) fn association_error(&self) -> bool {
        self.pages.settings.cards.error.is_some()
    }

    fn card_field(
        &mut self,
        canvas: &mut Canvas<'_>,
        r: Rect,
        which: Typing,
        placeholder: &str,
    ) {
        let focused = self.focus == Focus::Form && self.pages.settings.cards.focused == which;
        let cards = &self.pages.settings.cards;
        let field = match which {
            Typing::Pattern => &cards.association[0],
            Typing::Language => &cards.association[1],
            Typing::Shell(at) => match &cards.shell {
                Some(form) => &form.fields[at],
                None => return,
            },
        };
        field.draw_box(canvas, &mut self.controls.ui, r, placeholder, focused);
    }

    /// An ordered list: a card with one line for each entry, and under it
    /// what adds one.
    pub(super) fn draw_list_card(
        &mut self,
        canvas: &mut Canvas<'_>,
        index: usize,
        list: List,
        note: &str,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        let def = &registry::defs()[index];
        canvas.text(row.x, row.y + 8.0, UI_SIZE, c().text, tr(def.label));
        let after = row.x + canvas.text_width(UI_SIZE, tr(def.label)) + 8.0;
        canvas.text_fit(after, row.y + 9.0, (row.x + row.w - 70.0 - after).max(0.0), 11.0, c().text_faint, note);
        canvas.text_fit(row.x, row.y + 29.0, row.w - 70.0, 12.0, c().text_dim, tr(def.desc));
        if def.is_changed(&self.settings) {
            let reset = Rect::new(row.x + row.w - 46.0, row.y + 8.0, 46.0, 24.0);
            styled_face(canvas, &mut self.controls.ui, reset, tr("Reset"), super::controls::link());
            targets.push((reset, SettingsHit::Reset(index)));
        }

        let entries = list.entries(&self.settings);
        let count = entries.len();
        let card = Rect::new(row.x, row.y + HEAD, row.w, count.max(1) as f32 * ENTRY + 2.0);
        loog_ui::kit::framed(canvas, &super::controls::theme(), card, 4.0, c().surface);
        if entries.is_empty() {
            let line = Rect::new(card.x + 12.0, card.y, card.w, ENTRY);
            canvas.text(line.x, text_top(line, UI_SIZE), UI_SIZE, c().text_dim, tr("Nothing listed."));
        }
        for (at, entry) in entries.into_iter().enumerate() {
            let line = Rect::new(card.x + 1.0, card.y + 1.0 + at as f32 * ENTRY, card.w - 2.0, ENTRY);
            let room = (line.w - 98.0).max(0.0);
            let main = if entry.detail.is_empty() { room } else { room * 0.55 };
            canvas.text_fit(line.x + 12.0, text_top(line, UI_SIZE), main, UI_SIZE, c().text, &entry.main);
            if !entry.detail.is_empty() {
                let detail = format!("\u{2192} {}", entry.detail);
                let x = line.x + 20.0 + main;
                canvas.text_fit(x, text_top(line, UI_SIZE), room - main - 8.0, UI_SIZE, c().text_dim, &detail);
            }
            let buttons = [
                (icondata::VsArrowUp, tr("Move Up"), at > 0, SettingsHit::ListShift(index, at, true)),
                (icondata::VsArrowDown, tr("Move Down"), at + 1 < count, SettingsHit::ListShift(index, at, false)),
                (icondata::VsClose, tr("Remove"), true, SettingsHit::ListRemove(index, at)),
            ];
            for (slot, (icon, name, enabled, hit)) in buttons.into_iter().enumerate() {
                let r = Rect::new(line.x + line.w - 82.0 + slot as f32 * 26.0, line.y + 5.0, 22.0, 22.0);
                if enabled {
                    let id = loog_ui::kit::place_id(r, 51);
                    icon_button(canvas, &mut self.controls.ui, id, r, name, false, |canvas, x, y, ink| {
                        icons::draw(canvas, icon, x, y, 13.0, ink.fade(0.75));
                    });
                    targets.push((r, hit));
                } else {
                    icons::draw(canvas, icon, r.x + 11.0, r.y + 11.0, 13.0, c().text_ghost);
                }
            }
            if at + 1 < count {
                loog_ui::display::rule(canvas, Rect::new(line.x, line.y + line.h - 1.0, line.w, 1.0), c().active_line);
            }
        }

        let top = card.y + card.h + (FOOT - FIELD) * 0.5;
        match list {
            List::Encodings => {
                let label = tr("Add encoding");
                let style = ButtonStyle {
                    variant: Variant::Outline,
                    size: Size::Xs,
                    ink: Some(c().accent),
                    ..Default::default()
                };
                let button = Rect::new(row.x, top, canvas.text_width(12.0, label) + 44.0, FIELD);
                styled_face(canvas, &mut self.controls.ui, button, "", style);
                canvas.text(button.x + 10.0, text_top(button, 12.0), 12.0, c().accent, label);
                icons::draw(canvas, icondata::VsChevronDown, button.x + button.w - 14.0, button.y + 13.0, 12.0, c().text_dim);
                targets.push((button, SettingsHit::ListAdd(index)));
            }
            List::Associations => {
                let add = Rect::new(row.x + row.w - 56.0, top, 56.0, FIELD);
                let fields = (add.x - 8.0 - row.x - 8.0).max(0.0);
                let pattern = Rect::new(row.x, top, fields * 0.55, FIELD);
                let language = Rect::new(pattern.x + pattern.w + 8.0, top, add.x - 16.0 - pattern.x - pattern.w, FIELD);
                self.card_field(canvas, pattern, Typing::Pattern, tr("Pattern, such as *.conf or docs/**/*.txt"));
                self.card_field(canvas, language, Typing::Language, tr("Language id"));
                styled_face(canvas, &mut self.controls.ui, add, tr("Add"), quiet_button());
                targets.push((pattern, SettingsHit::AssocField(0)));
                targets.push((language, SettingsHit::AssocField(1)));
                targets.push((add, SettingsHit::AssocAdd));
                if let Some(error) = &self.pages.settings.cards.error {
                    canvas.text_fit(row.x, card.y + card.h + FOOT - 4.0, row.w, 12.0, c().error_text, error);
                }
            }
        }
        loog_ui::display::rule(canvas, Rect::new(row.x, row.y + row.h - 1.0, row.w, 1.0), c().active_line);
    }

    pub(super) fn shell_card_height(&self) -> f32 {
        let rows = self.shells().len().max(1) as f32 * SHELL_ROW;
        let form = match &self.pages.settings.cards.shell {
            Some(form) if form.id.is_none() => FORM,
            // A row being changed gives its place to the form.
            Some(_) => FORM - SHELL_ROW,
            None => 0.0,
        };
        HEAD + rows + form + 2.0 + SHELL_FOOT
    }

    fn shells(&self) -> Vec<ShellOption> {
        options(&self.settings.terminal_profiles)
    }

    /// The terminals that can be opened, the default one marked, and the
    /// user's own with what changes them.
    pub(super) fn draw_shell_card(
        &mut self,
        canvas: &mut Canvas<'_>,
        note: &str,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        let label = tr("Add terminal");
        let wide = canvas.text_width(12.0, label) + 24.0;
        let add = Rect::new(row.x + row.w - wide, row.y + 14.0, wide, 28.0);
        canvas.text(row.x, row.y + 8.0, UI_SIZE, c().text, tr("Default shell"));
        let after = row.x + canvas.text_width(UI_SIZE, tr("Default shell")) + 8.0;
        canvas.text_fit(after, row.y + 9.0, (add.x - 24.0 - after).max(0.0), 11.0, c().text_faint, note);
        let desc = tr("Used when a new terminal opens without picking a shell.");
        canvas.text_fit(row.x, row.y + 29.0, (add.x - 24.0 - row.x).max(0.0), 12.0, c().text_dim, desc);
        styled_face(canvas, &mut self.controls.ui, add, label, quiet_button());
        targets.push((add, SettingsHit::ShellEdit(None)));

        let shells = self.shells();
        let chosen = self.settings.default_shell;
        let effective = crate::features::terminal::profiles::effective_default(chosen, &shells);
        let editing = self.pages.settings.cards.shell.as_ref().map(|form| form.id);
        let card = Rect::new(row.x, row.y + HEAD, row.w, (row.h - HEAD - SHELL_FOOT).max(0.0));
        loog_ui::kit::framed(canvas, &super::controls::theme(), card, 6.0, c().surface);
        let (x, width) = (card.x + 1.0, card.w - 2.0);
        let mut top = card.y + 1.0;
        let rule = |canvas: &mut Canvas<'_>, top: f32, card: Rect| {
            if top > card.y + 1.0 {
                loog_ui::display::rule(canvas, Rect::new(card.x + 1.0, top, card.w - 2.0, 1.0), c().border);
            }
        };
        if shells.is_empty() {
            let line = Rect::new(x + 16.0, top, width, SHELL_ROW);
            let text = tr("No shell was found. Add a terminal to get started.");
            canvas.text(line.x, text_top(line, UI_SIZE), UI_SIZE, c().text_dim, text);
            top += SHELL_ROW;
        }
        for option in &shells {
            let custom = match option.kind {
                ShellKind::Custom(id) => Some(id),
                _ => None,
            };
            if custom.is_some() && editing == Some(custom) {
                rule(canvas, top, card);
                self.draw_shell_form(canvas, Rect::new(x, top, width, FORM), targets);
                top += FORM;
                continue;
            }
            let line = Rect::new(x, top, width, SHELL_ROW);
            top += SHELL_ROW;
            let active = option.kind == chosen;
            let available = option.available();
            if active {
                canvas.fill(line, c().active_line);
            }
            let look = loog_ui::kit::hot_row(&mut self.controls.ui, loog_ui::kit::place_id(line, 52), "", line);
            if available {
                loog_ui::kit::row_fill(canvas, &self.controls.ui, line, 0.0, look, None);
            }
            rule(canvas, line.y, card);
            let mark = Rect::new(line.x + 16.0, line.y + 16.0, 16.0, 16.0);
            canvas.opacity(if available { 1.0 } else { 0.4 }, |canvas| {
                radio_mark(canvas, &mut self.controls.ui, loog_ui::kit::place_id(mark, 53), mark, active, look);
            });
            let actions = if custom.is_some() { 132.0 } else { 0.0 };
            let left = line.x + 44.0;
            let right = (line.x + line.w - actions - 16.0).max(left);
            let color = if available { c().text_bright } else { c().text_muted };
            canvas.text_fit(left, line.y + 7.0, right - left, UI_SIZE, color, &option.name);
            // A tag beside the name, only when it says something.
            let tag = match (available, active) {
                (false, true) if effective != Some(option.kind) => effective.map(|kind| {
                    let name = shells.iter().find(|o| o.kind == kind).map_or("", |o| o.name.as_str());
                    (tr_with("Unavailable · using {shell}", &[("shell", name)]), c().warning)
                }),
                (false, _) => Some((tr("Unavailable").to_owned(), c().warning)),
                (true, true) => Some((tr("Default").to_owned(), c().accent)),
                _ => None,
            };
            if let Some((tag, ink)) = tag {
                let at = left + canvas.text_width(UI_SIZE, &option.name) + 8.0;
                let style = Badge { small: true, tint: Some(ink), most: Some((right - at).max(0.0)), ..Default::default() };
                badge(canvas, &mut self.controls.ui, loog_ui::kit::place_id(line, 53), at, line.y + 6.0, &tag, style);
            }
            let mut detail = option.program.as_ref().map_or_else(
                || tr("Edit the executable path to use this terminal.").to_owned(),
                |program| program.display().to_string(),
            );
            if !option.args.is_empty() {
                detail = format!("{detail}  {}", format_arguments(&option.args));
            }
            canvas.text_fit(left, line.y + 26.0, right - left, 11.0, c().text_dim, &detail);
            // The buttons lie over the row and take their own presses.
            if available {
                targets.push((line, SettingsHit::ShellSelect(option.kind)));
            }
            if let Some(id) = custom {
                for (from, wide, text, hit) in [
                    (136.0, 56.0, tr("Edit"), SettingsHit::ShellEdit(Some(id))),
                    (74.0, 62.0, tr("Remove"), SettingsHit::ShellRemove(id)),
                ] {
                    let r = Rect::new(line.x + line.w - from, line.y + 10.0, wide, 28.0);
                    // Bordered, so that it stands out on the lit row.
                    let style = ButtonStyle { variant: Variant::Outline, ..quiet_button() };
                    styled_face(canvas, &mut self.controls.ui, r, text, style);
                    targets.push((r, hit));
                }
            }
        }
        if editing == Some(None) {
            rule(canvas, top, card);
            self.draw_shell_form(canvas, Rect::new(x, top, width, FORM), targets);
        }
    }

    fn draw_shell_form(&mut self, canvas: &mut Canvas<'_>, r: Rect, targets: &mut Vec<(Rect, SettingsHit)>) {
        let Some(form) = &self.pages.settings.cards.shell else { return };
        let title = if form.id.is_some() { tr("Edit terminal") } else { tr("New terminal") };
        let error = form.error.clone();
        canvas.fill(r, c().bg);
        canvas.text(r.x + 16.0, r.y + 12.0, UI_SIZE, c().text_bright, title);
        let from = r.x + 16.0 + (r.w * 0.25).clamp(0.0, 96.0);
        let fields = [
            (tr("Name"), tr("My shell")),
            (tr("Executable"), tr("Path or command name, e.g. nu")),
            (tr("Arguments"), tr("Optional, e.g. --login \"-c some command\"")),
        ];
        for (at, (label, placeholder)) in fields.into_iter().enumerate() {
            let top = r.y + FORM_TITLE + at as f32 * FORM_STRIDE;
            let line = Rect::new(r.x + 16.0, top, 80.0, FORM_FIELD);
            canvas.text(line.x, text_top(line, UI_SIZE), UI_SIZE, c().text_muted, label);
            let field = Rect::new(from, top, (r.x + r.w - 16.0 - from).max(0.0), FORM_FIELD);
            self.card_field(canvas, field, Typing::Shell(at), placeholder);
            targets.push((field, SettingsHit::ShellField(at)));
        }
        let foot = r.y + r.h - 16.0 - 28.0;
        let save = Rect::new(r.x + r.w - 88.0, foot, 72.0, 28.0);
        let cancel = Rect::new(save.x - 80.0, foot, 72.0, 28.0);
        if let Some(error) = error {
            let line = Rect::new(from, foot, (cancel.x - 12.0 - from).max(0.0), 28.0);
            canvas.text_fit(line.x, text_top(line, 12.0), line.w, 12.0, c().error_text, &error);
        }
        let primary = ButtonStyle { variant: Variant::Default, size: Size::Xs, ..Default::default() };
        styled_face(canvas, &mut self.controls.ui, cancel, tr("Cancel"), quiet_button());
        styled_face(canvas, &mut self.controls.ui, save, tr("Save"), primary);
        targets.push((cancel, SettingsHit::ShellCancel));
        targets.push((save, SettingsHit::ShellSave));
    }

    pub(super) fn card_click(&mut self, hit: SettingsHit) {
        match hit {
            SettingsHit::AssocField(at) => {
                self.focus = Focus::Form;
                self.pages.settings.cards.focused = if at == 0 { Typing::Pattern } else { Typing::Language };
            }
            SettingsHit::AssocAdd => self.add_association(),
            SettingsHit::ShellSelect(kind) => {
                self.change_setting("default_shell", Change::Shell(kind));
            }
            SettingsHit::ShellEdit(id) => self.edit_shell(id),
            SettingsHit::ShellField(at) => {
                self.focus = Focus::Form;
                self.pages.settings.cards.focused = Typing::Shell(at);
            }
            SettingsHit::ShellSave => self.save_shell(),
            SettingsHit::ShellCancel => self.pages.settings.cards.shell = None,
            SettingsHit::ShellRemove(id) => self.remove_shell(id),
            _ => {}
        }
    }

    /// Enter keeps what is typed, Escape gives it up and Tab goes on to the
    /// next field. Returns whether the key was one of these.
    pub(super) fn card_key(&mut self, key: Key, back: bool) -> bool {
        let cards = &mut self.pages.settings.cards;
        match key {
            Key::Enter if matches!(cards.focused, Typing::Shell(_)) => self.save_shell(),
            Key::Enter => self.add_association(),
            Key::Escape => {
                if matches!(cards.focused, Typing::Shell(_)) {
                    cards.shell = None;
                }
                self.focus = Focus::Text;
            }
            Key::Tab => {
                cards.focused = match cards.focused {
                    Typing::Pattern => Typing::Language,
                    Typing::Language => Typing::Pattern,
                    Typing::Shell(at) => Typing::Shell((at + if back { 2 } else { 1 }) % 3),
                };
            }
            _ => return false,
        }
        true
    }

    fn add_association(&mut self) {
        let [pattern, language] = &self.pages.settings.cards.association;
        let (pattern, language) = (pattern.text().to_owned(), language.text().to_owned());
        let mut next = self.settings.clone();
        match List::add_association(&mut next, &pattern, &language) {
            Ok(()) => {
                self.pages.settings.cards.association = Default::default();
                self.pages.settings.cards.error = None;
                self.save_settings("file_associations", next);
            }
            Err(error) => self.pages.settings.cards.error = Some(error),
        }
    }

    fn edit_shell(&mut self, id: Option<u64>) {
        let profile = id.and_then(|id| self.settings.terminal_profiles.iter().find(|p| p.id == id));
        let mut form = ShellForm { id, ..Default::default() };
        if let Some(profile) = profile {
            form.fields[0].set(&profile.name);
            form.fields[1].set(&profile.program.display().to_string());
            form.fields[2].set(&format_arguments(&profile.args));
        }
        self.pages.settings.cards.shell = Some(form);
        self.pages.settings.cards.focused = Typing::Shell(0);
        self.focus = Focus::Form;
    }

    fn read_shell(&self, form: &ShellForm) -> Result<ShellProfile, String> {
        let name = form.fields[0].text().trim();
        if name.is_empty() {
            return Err(tr("Enter a name for this terminal.").to_owned());
        }
        let raw = form.fields[1].text().trim();
        let raw = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(raw);
        let program = resolve_program(Path::new(raw))
            .ok_or_else(|| tr("Choose an available executable or enter its command name.").to_owned())?;
        let program = program.canonicalize().map(|p| plain_path(&p)).unwrap_or(program);
        let args = parse_arguments(form.fields[2].text())?;
        let id = form.id.unwrap_or_else(|| {
            let clock = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            let taken = self.settings.terminal_profiles.iter().map(|p| p.id).max().unwrap_or(0);
            clock.max(taken.saturating_add(1))
        });
        Ok(ShellProfile { id, name: name.into(), program, args })
    }

    fn save_shell(&mut self) {
        let Some(form) = &self.pages.settings.cards.shell else { return };
        match self.read_shell(form) {
            Ok(profile) => {
                let mut next = self.settings.clone();
                match next.terminal_profiles.iter_mut().find(|p| p.id == profile.id) {
                    Some(old) => *old = profile,
                    None => next.terminal_profiles.push(profile),
                }
                self.pages.settings.cards.shell = None;
                self.focus = Focus::Text;
                self.save_settings("default_shell", next);
            }
            Err(error) => {
                if let Some(form) = &mut self.pages.settings.cards.shell {
                    form.error = Some(error);
                }
            }
        }
    }

    fn remove_shell(&mut self, id: u64) {
        let mut next = self.settings.clone();
        next.terminal_profiles.retain(|p| p.id != id);
        // A deleted terminal cannot be repaired, unlike an unavailable one.
        if next.default_shell == ShellKind::Custom(id) {
            next.default_shell = ShellKind::default();
        }
        if self.pages.settings.cards.shell.as_ref().is_some_and(|form| form.id == Some(id)) {
            self.pages.settings.cards.shell = None;
        }
        self.save_settings("default_shell", next);
    }
}
