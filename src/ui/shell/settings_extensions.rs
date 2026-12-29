//! The settings extensions declare, on the Settings page: an index entry for each
//! package and a row for each of its settings. What a package declares is all the
//! page knows of it.

use super::super::kit::text_top;
use super::controls::{link, plate, styled_face};
use super::settings_page::{SettingsHit, CELL, CELL_GAP, INDEX_TOP};
use super::*;
use crate::domain::notification_center::Severity;
use crate::features::extensions::manifest::SettingKind;
use crate::features::extensions::settings::{Section, Shown};
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::settings_filesystem;
use loog_ui::forms::{ButtonStyle, Size, Variant};
use serde_json::Value;

/// What a setting is called: what it declares, else its key.
fn title_of(shown: &Shown) -> &str {
    shown.decl.title.as_deref().unwrap_or(&shown.decl.key)
}

/// The settings a search finds, as (section, setting). Words match the title, the
/// description, the key or the package's name; `@changed` lists what was set.
pub(super) fn found(sections: &[Section], query: &str) -> Vec<(usize, usize)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let changed_only = words.iter().any(|word| word == "@changed");
    // Other filters are about the application's own settings.
    if words.is_empty() || words.iter().any(|word| word.starts_with(['#', '@']) && word != "@changed") {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (at, section) in sections.iter().enumerate() {
        for (index, shown) in section.settings.iter().enumerate() {
            let described = shown.decl.description.as_deref().unwrap_or_default();
            let all = format!("{} {} {described} {}", section.name, title_of(shown), shown.decl.key).to_lowercase();
            if (!changed_only || shown.changed)
                && words.iter().filter(|word| *word != "@changed").all(|word| all.contains(word.as_str()))
            {
                found.push((at, index));
            }
        }
    }
    found
}

impl Shell {
    fn extension_setting(&self, section: usize, index: usize) -> Option<&Shown> {
        self.pages.settings.extensions.get(section)?.settings.get(index)
    }

    /// The packages that have settings, as a grid like that of the areas.
    pub(super) fn draw_extension_index(
        &mut self,
        canvas: &mut Canvas<'_>,
        sections: &[usize],
        columns: usize,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        let wide = (row.w - CELL_GAP * (columns as f32 - 1.0)) / columns as f32;
        for (n, &at) in sections.iter().enumerate() {
            let Some(section) = self.pages.settings.extensions.get(at) else { continue };
            let x = row.x + (n % columns) as f32 * (wide + CELL_GAP);
            let cell = Rect::new(x, row.y + INDEX_TOP + (n / columns) as f32 * (CELL + CELL_GAP), wide, CELL);
            plate(canvas, &mut self.controls.ui, Rect::new(cell.x - 8.0, cell.y, cell.w + 8.0, cell.h));
            canvas.text(cell.x, cell.y + 10.0, UI_SIZE + 1.0, c().accent, &section.name);
            let names: Vec<&str> = section.settings.iter().map(title_of).collect();
            canvas.text_fit(cell.x, cell.y + 32.0, cell.w - 8.0, 12.0, c().text_dim, &names.join(", "));
            targets.push((cell, SettingsHit::Extension(at)));
        }
    }

    pub(super) fn draw_extension_setting(
        &mut self,
        canvas: &mut Canvas<'_>,
        (section, index): (usize, usize),
        crumb: bool,
        row: Rect,
        targets: &mut Vec<(Rect, SettingsHit)>,
    ) {
        let Some(shown) = self.extension_setting(section, index).cloned() else { return };
        let name = self.pages.settings.extensions[section].name.clone();
        let title = title_of(&shown).to_owned();
        // What the folder sets is not changed from here: the user's value would
        // be written and have no effect.
        let fixed = shown.from_project;
        let control_width = match shown.decl.kind {
            SettingKind::Boolean => 36.0,
            SettingKind::Number => 116.0,
            SettingKind::String => 150.0,
        };
        let control = Rect::new(row.x + row.w - control_width, row.y + 16.0, control_width, 26.0);
        let reset = Rect::new(control.x - 54.0, control.y, 46.0, control.h);
        let text_width = (reset.x - 24.0 - row.x).max(40.0);
        canvas.text(row.x, row.y + 11.0, UI_SIZE, c().text, &title);
        let after = row.x + canvas.text_width(UI_SIZE, &title) + 8.0;
        let mut note = if crumb { name } else { String::new() };
        if fixed {
            let gap = if note.is_empty() { "" } else { " \u{b7} " };
            note = format!("{note}{gap}{}", tr("Set by this folder"));
        }
        canvas.text_fit(after, row.y + 12.0, (row.x + text_width - after).max(0.0), 11.0, c().text_faint, &note);
        let described = shown.decl.description.as_deref().unwrap_or(&shown.decl.key);
        canvas.text_fit(row.x, row.y + 32.0, text_width, 12.0, c().text_dim, described);
        loog_ui::display::rule(canvas, Rect::new(row.x, row.y + row.h - 1.0, row.w, 1.0), c().active_line);

        let switch = matches!(shown.decl.kind, SettingKind::Boolean) && !fixed;
        // Under Reset, so that a press on the row is felt by the switch.
        let felt = switch.then(|| loog_ui::kit::hot(&mut self.controls.ui, loog_ui::kit::place_id(row, 30), "", row));
        if shown.changed {
            styled_face(canvas, &mut self.controls.ui, reset, tr("Reset"), link());
        }
        let text = match &shown.value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        match shown.decl.kind {
            _ if fixed => {
                let text = match &shown.value {
                    Value::Bool(true) => tr("On").to_owned(),
                    Value::Bool(false) => tr("Off").to_owned(),
                    _ => shown.decl.options.iter().find(|option| option.value == text).map_or(text, |option| option.title.clone()),
                };
                let wide = canvas.text_width(12.0, &text).min(control.w);
                canvas.text_fit(control.x + control.w - wide, text_top(control, 12.0), wide, 12.0, c().text_dim, &text);
            }
            SettingKind::Boolean => {
                let on = shown.value.as_bool() == Some(true);
                loog_ui::forms::switch_mark(canvas, &mut self.controls.ui, loog_ui::kit::place_id(control, 10), control, on, felt.unwrap_or_default());
                targets.push((row, SettingsHit::ExtensionToggle(section, index)));
            }
            SettingKind::Number => {
                let steps = [false, true].map(|up| (up, true, SettingsHit::ExtensionStep(section, index, up)));
                self.draw_stepper(canvas, control, &text, steps, targets);
            }
            SettingKind::String if !shown.decl.options.is_empty() => {
                let hit = SettingsHit::ExtensionChoose(section, index);
                let id = loog_ui::core::id(&format!("extension setting {}", shown.decl.key));
                let items: Vec<_> = shown.decl.options.iter().map(|option| loog_ui::forms::Item::Option(&option.title)).collect();
                let chosen = shown.decl.options.iter().position(|option| option.value == text);
                self.controls.list_of(id);
                self.controls.named(id, Hit::Settings(self.workspace.active_pane(), hit));
                let entry = loog_ui::forms::Entry::default();
                let picked = loog_ui::forms::select_held(canvas, &mut self.controls.ui, id, control, &title, &items, chosen, entry);
                if let Some(option) = picked.and_then(|at| shown.decl.options.get(at)) {
                    self.change_extension_setting(&shown, Some(Value::String(option.value.clone())));
                    canvas.animate();
                }
                targets.push((control, hit));
            }
            SettingKind::String => {
                let label = if text.is_empty() { tr("Not set") } else { &text };
                let style = ButtonStyle { variant: Variant::Outline, size: Size::Xs, ..Default::default() };
                styled_face(canvas, &mut self.controls.ui, control, label, style);
                targets.push((control, SettingsHit::ExtensionEdit(section, index)));
            }
        }
        // Reset lies over the row and takes its own press.
        if shown.changed {
            targets.push((reset, SettingsHit::ExtensionReset(section, index)));
        }
    }

    pub(super) fn extension_settings_click(&mut self, hit: SettingsHit) {
        match hit {
            SettingsHit::Extension(at) => {
                let id = self.pages.settings.extensions.get(at).map(|section| section.id.clone());
                (self.pages.settings.extension, self.pages.settings.area, self.pages.settings.scroll) = (id, None, 0.0);
            }
            SettingsHit::ExtensionToggle(section, index) => {
                let Some(shown) = self.extension_setting(section, index).cloned() else { return };
                let on = shown.value.as_bool() == Some(true);
                self.change_extension_setting(&shown, Some(Value::Bool(!on)));
            }
            SettingsHit::ExtensionStep(section, index, up) => {
                let Some(shown) = self.extension_setting(section, index).cloned() else { return };
                let by = if up { 1 } else { -1 };
                // A whole number stays one in the file.
                let next = match shown.value.as_i64() {
                    Some(value) => Value::from(value.saturating_add(by)),
                    None => Value::from(shown.value.as_f64().unwrap_or_default() + by as f64),
                };
                self.change_extension_setting(&shown, Some(next));
            }
            SettingsHit::ExtensionEdit(section, index) => {
                let Some(shown) = self.extension_setting(section, index).cloned() else { return };
                self.prompt_name(files::Naming::Setting(Box::new(shown)));
            }
            SettingsHit::ExtensionReset(section, index) => {
                let Some(shown) = self.extension_setting(section, index).cloned() else { return };
                self.change_extension_setting(&shown, None);
            }
            _ => {}
        }
    }

    /// Writes one extension setting to `settings.json` and tells the extensions.
    /// The default is not written: the file holds what differs.
    pub(super) fn change_extension_setting(&mut self, shown: &Shown, value: Option<Value>) {
        let Some(path) = self.settings_file.clone() else { return };
        let value = value.filter(|value| *value != shown.decl.default);
        if let Err(error) = settings_filesystem::save_member_at(&path, &shown.decl.key, value.as_ref()) {
            self.tell(Severity::Error, tr_with("The setting was not saved: {error}", &[("error", &error.to_string())]));
            return;
        }
        if let Some(services) = &self.language.services {
            services.settings_changed();
        }
    }
}
