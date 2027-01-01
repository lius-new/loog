//! Keys, and what each thing asked for does.

use crate::domain::notification_center::Severity;
use crate::features::localization::{tr, tr_with};
use super::super::keys;
use super::super::palette::{Choice, Item, Palette};
use crate::features::palette as catalog;
use super::*;
use crate::app::multicursor;
use crate::domain::pane_layout::Direction;
use crate::features::keys::actions::Action as A;
use crate::features::keys::active;
use crate::features::keys::focus_path::{focus_path, ContextFacts};
use crate::features::keys::rules::{Env, Switches};
use crate::features::keys::session::PENDING_TIMEOUT;
use crate::features::keys::chord::Keystroke;
use loog_extension_host::PaletteTrigger;
use loog_editor_core::commands::{self as core, Command as Editing};
use loog_editor_core::normal::{LineOperation, Movement};
use loog_render::{Key, Modifiers};

/// A save waiting for the extensions.
pub(super) struct Saving {
    overwrite: bool,
    close: Option<(PaneId, ViewId)>,
    quit: bool,
}

impl Shell {
    /// Where the keys are going, for the rules of key files.
    fn facts(&self) -> ContextFacts {
        let dialog = self.dialog.is_some();
        ContextFacts {
            surface: "editor",
            extension: self
                .workspace
                .active_path()
                .and_then(|p| p.extension())
                .map(|e| e.to_string_lossy().into_owned()),
            trust: false,
            highlight_menu: false,
            language_services_menu: self.language_panel,
            close: dialog,
            overwrite: false,
            clone: false,
            stash: false,
            confirm: false,
            branch: false,
            palette: self.palette.is_some(),
            commit: self.focus == Focus::Commit,
            search: matches!(
                self.focus,
                Focus::Query | Focus::SearchReplace | Focus::SearchInclude | Focus::SearchExclude | Focus::Results
            ),
            search_results: self.focus == Focus::Results,
            other_input: false,
            terminal: matches!(self.focus, Focus::Terminal | Focus::TerminalFind),
            output_selection: false,
            // The find bar belongs to the editor: its shortcuts work there too.
            editor: matches!(self.focus, Focus::Text | Focus::Find | Focus::Replace)
                && self.workspace.active_editor().is_some(),
            menu: self.popup.is_some(),
            popup: false,
            snippet: self.filling_snippet().0,
            snippet_choice: self.filling_snippet().1,
            signature: self.signature_shown(),
            language_peek: self.peek_shown(),
            input_mode: self.input_mode.clone(),
            navigate: self.navigating(),
        }
    }

    /// Feeds one keystroke to the key files; whether anything was bound to it.
    pub(super) fn stroke(&mut self, stroke: Keystroke) -> bool {
        let facts = self.facts();
        let (path, on) = (focus_path(&facts), Switches::new());
        let env = Env { path: &path, switches: &on };
        let keymap = active::current();
        // An extension hook is handed the pending keys and this one.
        self.typed_keys = self
            .session
            .pending()
            .iter()
            .chain([&stroke])
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        let step = self.session.feed(&keymap, &env, stroke);
        let claimed = !step.is_unclaimed() || !step.replays.is_empty();
        for replay in &step.replays {
            if let Some(candidate) = replay.candidates.first() {
                self.run(Command::Do(candidate.action));
            }
        }
        self.pending_keys = (!step.pending.is_empty())
            .then(|| (Instant::now() + PENDING_TIMEOUT, self.session.generation()));
        if step.pending.is_empty() {
            if let Some(candidate) = step.candidates.first() {
                self.run(Command::Do(candidate.action));
            }
        }
        claimed
    }

    /// Whether the key rules give this stroke, typed over the text, to an
    /// extension. Such a rule comes before what the window makes of the key.
    pub(super) fn extension_claims(&self, key: Key, mods: Modifiers) -> bool {
        if self.covered() || self.focus != Focus::Text || self.component_focused() {
            return false;
        }
        let Some(stroke) = keys::pressed(key, mods) else { return false };
        let facts = self.facts();
        let (path, on) = (focus_path(&facts), Switches::new());
        let env = Env { path: &path, switches: &on };
        let found = active::current().resolve(&[stroke], &env);
        matches!(found.candidates.first(), Some(first) if matches!(first.action, Action::ExtensionKey(_)))
    }

    pub(super) fn expire_keys(&mut self) -> bool {
        let Some((at, generation)) = self.pending_keys else { return false };
        if Instant::now() < at {
            return false;
        }
        self.pending_keys = None;
        let keymap = active::current();
        let replays = self.session.flush(&keymap, &Switches::new(), Some(generation));
        for replay in &replays {
            if let Some(candidate) = replay.candidates.first() {
                self.run(Command::Do(candidate.action));
            }
        }
        !replays.is_empty()
    }

    pub(super) fn open_page(&mut self, page: crate::app::workspace::AppPage) {
        self.workspace.core.open_page(page);
        self.focus = Focus::Text;
    }

    pub(super) fn typed(&mut self, c: char) -> bool {
        // Away from text, a character is a key for the rules.
        if self.navigating().is_some()
            && !self.recording_keys()
            && keys::command(c).is_some_and(|stroke| self.stroke(stroke))
        {
            return true;
        }
        // The letters of a rebase list choose what is done to a commit.
        if self.focus == Focus::Todo && self.popup.is_none() && self.palette.is_none() && self.dialog.is_none() && self.todo_letter(c) {
            return true;
        }
        // On a control, what else the keys type goes nowhere.
        if self.reach.at.is_some() && self.popup.is_none() && self.palette.is_none() && self.dialog.is_none() && self.prompt.is_none() {
            return false;
        }
        if self.recording_keys() {
            return self.keymap_typed(c);
        }
        if !self.session.pending().is_empty() {
            return keys::typed(c).is_some_and(|stroke| self.stroke(stroke));
        }
        if self.surface_typed(c) {
            return true;
        }
        if let Some(field) = self.field() {
            field.edit.insert(c.encode_utf8(&mut [0; 4]));
            self.field_changed();
            return true;
        }
        if !self.covered() && self.focus == Focus::Terminal {
            return self.terminal_write(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
        if self.covered() || self.focus != Focus::Text {
            return false;
        }
        if self.captured(c.encode_utf8(&mut [0; 4])) {
            return true;
        }
        self.type_text(c.encode_utf8(&mut [0; 4]));
        true
    }

    pub(super) fn key(&mut self, key: Key, mods: Modifiers) -> bool {
        if self.dialog.is_some() {
            return self.dialog_key(key, mods);
        }
        if self.popup.is_some() {
            return self.menu_key(key);
        }
        // Escape lets go of what is carried, leaving it where it was.
        if key == Key::Escape && self.carry.as_ref().is_some_and(|carry| carry.active) {
            self.drop_carried();
            return true;
        }
        // Escape lets a dragged terminal go back where it was.
        if key == Key::Escape && self.terminal_map.take().is_some() {
            self.drag = None;
            return true;
        }
        if self.card_text_key(key, mods) {
            return true;
        }
        if self.reach_key(key, mods) {
            return true;
        }
        if self.notice_key(key) {
            return true;
        }
        if self.language_panel && key == Key::Escape {
            self.language_panel = false;
            return true;
        }
        if self.highlighting.is_some() {
            if key == Key::Escape {
                self.highlighting = None;
                return true;
            }
            let used = self.highlighting.as_mut().is_some_and(|panel| panel.field.key(key, mods));
            return used;
        }
        if self.prompt.is_some() {
            return self.prompt_key(key, mods);
        }
        if self.hub.is_some() {
            return self.hub_key(key, mods);
        }
        match self.page_focus() {
            Some(crate::app::workspace::AppPage::Keymap) => {
                let stroke = keys::pressed(key, mods);
                if self.keymap_key(stroke, Some(key), mods) {
                    return true;
                }
            }
            Some(crate::app::workspace::AppPage::Settings) if key == Key::Tab && !mods.command() => {
                self.accept_suggestion(0);
                return true;
            }
            Some(crate::app::workspace::AppPage::Extensions) if !mods.command() => match key {
                Key::Up => {
                    self.extensions_step(-1);
                    return true;
                }
                Key::Down => {
                    self.extensions_step(1);
                    return true;
                }
                Key::Escape => {
                    self.pages.extensions.search.set("");
                    return true;
                }
                _ => {}
            },
            _ => {}
        }
        if !self.covered() && self.picker_key(key, mods) {
            return true;
        }
        if !self.covered() && self.completion_key(key) {
            return true;
        }
        if key == Key::Escape && self.language.info.take().is_some() {
            return true;
        }
        if key == Key::Escape && self.dialog.is_none() && self.focus == Focus::Text && self.close_change_peek() {
            return true;
        }
        if self.palette.is_some() && self.palette_key(key, mods) {
            return true;
        }
        if self.surface_key(key, mods) {
            return true;
        }
        if !self.covered() {
            let taken = match self.focus {
                Focus::Tree => self.tree_key(key, mods),
                Focus::Find | Focus::Replace => self.find_key(key, mods),
                Focus::Query
                | Focus::SearchReplace
                | Focus::SearchInclude
                | Focus::SearchExclude
                | Focus::Results => self.search_key(key, mods),
                Focus::Commit => self.commit_key(key, mods),
                Focus::OutputFilter if key == Key::Escape => {
                    self.dock.filter.set("");
                    self.focus = Focus::Output;
                    true
                }
                Focus::Output if key == Key::Escape => {
                    self.focus = Focus::Text;
                    true
                }
                Focus::Todo => self.todo_key(key, mods),
                Focus::LogFilter => {
                    if key == Key::Escape {
                        self.history.filter.set("");
                        self.history.search_content();
                        self.focus = Focus::Text;
                    }
                    if key == Key::Enter {
                        self.history.search_content();
                    }
                    matches!(key, Key::Escape | Key::Enter)
                }
                Focus::Text if self.diff_shown().is_some() => self.diff_key(key, mods),
                Focus::Text if self.reading() || self.page_focus() == Some(crate::app::workspace::AppPage::Extensions) => self.reading_key(key, mods),
                Focus::Widget if key == Key::Escape => {
                    self.focus = Focus::Text;
                    self.focus_widget(None);
                    true
                }
                Focus::Form => self.card_key(key, mods.shift),
                Focus::Output | Focus::OutputFilter => false,
                Focus::TerminalFind => match key {
                    Key::Enter => {
                        self.step_terminal_search(if mods.shift { -1 } else { 1 });
                        true
                    }
                    Key::Escape => {
                        self.close_terminal_find();
                        true
                    }
                    _ => false,
                },
                Focus::TerminalRename => match key {
                    Key::Enter => {
                        self.commit_terminal_rename();
                        self.focus = Focus::Terminal;
                        true
                    }
                    Key::Escape => {
                        self.terminals.rename = None;
                        self.focus = Focus::Terminal;
                        true
                    }
                    _ => false,
                },
                Focus::Text | Focus::Terminal | Focus::Widget | Focus::Nowhere => false,
            };
            if taken {
                return true;
            }
            // What a field understands is not a shortcut.
            if let Some(field) = self.field() {
                let before = field.text().to_owned();
                if field.key(key, mods) {
                    if field.text() != before {
                        self.field_changed();
                    }
                    return true;
                }
            }
        }
        // An extension that captures input takes the editor's own keys before the key
        // rules that edit with them. Shortcuts with Ctrl, Alt or Meta stay with the rules.
        if self.input_capture.is_some()
            && !(mods.ctrl || mods.alt || mods.meta)
            && !matches!(key, Key::F(_))
            && self.session.pending().is_empty()
            && keys::pressed(key, mods).is_some_and(|stroke| self.captured(&stroke.exact_notation()))
        {
            return true;
        }
        if keys::pressed(key, mods).is_some_and(|stroke| self.stroke(stroke)) {
            return true;
        }
        !self.covered() && self.focus == Focus::Terminal && self.terminal_key(key, mods)
    }

    /// Makes the text with the keys larger or smaller: a terminal's or the editor's.
    fn zoom_text(&mut self, steps: f32) {
        if matches!(self.focus, Focus::Terminal | Focus::TerminalFind) {
            self.terminal_code.zoom(steps);
        } else if self.reading() {
            self.zoom_reading(steps as i32);
        } else {
            self.code.zoom(steps);
        }
    }

    fn dialog_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(dialog) = &mut self.dialog else { return false };
        let count = dialog.buttons.len();
        match key {
            Key::Left => dialog.selected = (dialog.selected + count - 1) % count,
            Key::Tab if mods.shift => dialog.selected = (dialog.selected + count - 1) % count,
            Key::Right | Key::Tab => dialog.selected = (dialog.selected + 1) % count,
            Key::Enter => {
                let command = dialog.buttons[dialog.selected].1.clone();
                self.run(command);
            }
            Key::Escape => self.dialog = None,
            _ => return false,
        }
        true
    }


    /// What the other form of the file in front would be opened as.
    fn source_label(&self) -> Option<&'static str> {
        let path = self.workspace.active_path()?;
        let preview = self.workspace.active_document()
            .and_then(|id| self.workspace.core.documents.get(&id))
            .is_some_and(|document| document.preview.is_some());
        let renders = || self.language.services.as_ref().is_some_and(|services| {
            services.preview_renderer(path, None).is_some_and(|found| found.is_ok())
        });
        if preview {
            Some("Open as Text")
        } else {
            renders().then_some("Open as Preview")
        }
    }

    /// The keys of the open list. Those the keymap binds come first, so that
    /// the rest edit the field.
    fn palette_key(&mut self, key: Key, mods: Modifiers) -> bool {
        if keys::pressed(key, mods).is_some_and(|stroke| self.stroke(stroke)) {
            return true;
        }
        let Some(palette) = &mut self.palette else { return false };
        let before = palette.field.text().to_owned();
        if !palette.field.key(key, mods) {
            return false;
        }
        if palette.field.text() != before {
            palette.filter();
        }
        true
    }

    /// Enter on the open list.
    pub(super) fn palette_confirm(&mut self) {
        let Some(palette) = &self.palette else { return };
        if let Some(session) = &palette.session {
            // With no row chosen the field alone is the answer.
            let row = (!session.inactive).then_some(palette.selected);
            self.answer_session(row, PaletteTrigger::Enter);
        } else {
            self.choose_row(palette.selected);
        }
    }

    pub(super) fn palette_complete(&mut self) {
        if self.palette.as_ref().is_some_and(|palette| palette.session.is_some()) {
            self.complete_session();
        } else if let Some(palette) = &mut self.palette {
            palette.complete();
        }
    }

    pub(super) fn choose_row(&mut self, row: usize) {
        let Some(palette) = &self.palette else { return };
        palette.remember(row, &mut self.palette_recent);
        let choice = palette.choice(row);
        self.choose(choice);
    }

    pub(super) fn choose(&mut self, choice: Option<Choice>) {
        let Some(choice) = choice else { return };
        self.palette = None;
        match choice {
            Choice::Run(action) => self.run(Command::Do(action)),
            Choice::Recent(id) => self.run(Command::OpenRecent(id)),
            Choice::Open(path) => self.open_path(path, OpenMode::Permanent),
            Choice::Offset(offset) => {
                self.leave_mark();
                let pane = self.workspace.active_pane();
                if let Some(mut editor) = self.workspace.editor_mut(pane) {
                    let offset = offset.min(editor.buffer().text().len());
                    editor.set_selection(loog_editor_core::text::Selection::caret(offset));
                    self.focus = Focus::Text;
                    self.follow = true;
                }
            }
            Choice::Tab(pane, view) => {
                self.workspace.core.activate(pane, view);
                (self.focus, self.reach.at, self.follow) = (Focus::Text, None, true);
            }
            Choice::Repository(root) => self.choose_repository(&root),
            Choice::Location(path, span) => self.jump(path, move |text| span.bytes(text)),
            Choice::Path(path, range) => {
                self.jump(path, move |text| range.start.min(text.len())..range.end.min(text.len()))
            }
            Choice::Action(index) => self.choose_action(index),
            Choice::Theme(id) => self.choose_theme(id),
            Choice::Language(tag) => self.choose_language(tag),
            Choice::Row(does) => {
                if let Some(services) = &self.language.services {
                    services.choose_row(does);
                }
                self.serve();
            }
            // Only a session offers these, and it answers for itself.
            Choice::Picked(_) => {}
            Choice::Extension(command) => {
                if let Some(services) = &self.language.services {
                    services.run_command(&command);
                }
                self.serve();
            }
        }
    }

    fn tree_key(&mut self, key: Key, mods: Modifiers) -> bool {
        if mods.command() {
            return false;
        }
        let rows = &self.explorer.rows;
        if rows.is_empty() {
            return false;
        }
        let at = self
            .explorer
            .selected
            .as_ref()
            .and_then(|path| rows.iter().position(|row| row.path == *path));
        let move_to = match key {
            Key::Down => Some(at.map_or(0, |at| (at + 1).min(rows.len() - 1))),
            Key::Up => Some(at.map_or(0, |at| at.saturating_sub(1))),
            Key::Home => Some(0),
            Key::End => Some(rows.len() - 1),
            _ => None,
        };
        if let Some(to) = move_to {
            self.explorer.selected = Some(rows[to].path.clone());
            let height = self.window.1 - TITLE_H - STATUS_H - ROW_H;
            self.explorer.show_row(to, ROW_H, height);
            return true;
        }
        let Some(row) = at.map(|at| &rows[at]) else { return false };
        let (path, is_dir, expanded) = (row.path.clone(), row.is_dir, row.expanded);
        match key {
            Key::F(2) => self.prompt_name(files::Naming::Rename(path)),
            Key::Delete => self.ask_delete(path),
            Key::Enter if is_dir => self.explorer.toggle(&path),
            Key::Right if is_dir && !expanded => self.explorer.toggle(&path),
            Key::Left if is_dir && expanded => self.explorer.toggle(&path),
            Key::Enter => self.open_path(path, OpenMode::Permanent),
            Key::Escape => self.focus = Focus::Text,
            _ => return false,
        }
        true
    }

    /// The keys bound to `action` here, as they are written; empty when none are.
    pub(super) fn shortcut_of(&self, action: Action) -> String {
        let facts = self.facts();
        let (path, on) = (focus_path(&facts), Switches::new());
        let env = Env { path: &path, switches: &on };
        active::current().shortcut_for(action, &env).map(Keystroke::sequence_label).unwrap_or_default()
    }

    fn open_commands(&mut self) {
        let facts = self.facts();
        let (path, on) = (focus_path(&facts), Switches::new());
        let env = Env { path: &path, switches: &on };
        let keymap = active::current();
        let extensions = self.language.services.as_ref().map(|services| services.commands()).unwrap_or_default();
        let mut items: Vec<Item> = catalog::catalog(&extensions)
            .into_iter()
            .filter_map(|entry| {
                let (choice, shortcut) = match entry.target {
                    catalog::Target::Action(action) => {
                        let keys = keymap.shortcut_for(action, &env).or_else(|| keymap.any_shortcut(action));
                        let shortcut = keys.map(Keystroke::sequence_label);
                        (Choice::Run(action), shortcut.unwrap_or_default())
                    }
                    catalog::Target::Extension(command) => (Choice::Extension(command), String::new()),
                    _ => return None,
                };
                Some(Item { title: entry.title, category: entry.category, detail: entry.description, shortcut, choice })
            })
            .collect();
        if let Some(services) = &self.language.services {
            let language = self
                .workspace
                .active_document()
                .and_then(|file| self.workspace.documents.get(&file))
                .map(|document| document.meta.lang.definition().name.to_string());
            items.extend(services.extension_rows(language.as_deref()).into_iter().map(|row| Item {
                title: row.title,
                category: row.category,
                detail: row.detail,
                shortcut: String::new(),
                choice: Choice::Row(row.does),
            }));
        }
        // The other form of the file in front is offered only where it has one,
        // and named after it.
        let source = self.source_label();
        let toggle = Action::ToggleSource;
        items.retain_mut(|item| match (&item.choice, source) {
            (Choice::Run(action), Some(label)) if *action == toggle => {
                item.title = tr(label).to_owned();
                true
            }
            (Choice::Run(action), None) => *action != toggle,
            _ => true,
        });
        // Nothing opened before it stays over the list.
        self.popup = None;
        self.prompt = None;
        self.highlighting = None;
        self.language_panel = false;
        self.language.info = None;
        self.palette = Some(Palette::commands(items, tr("Search commands"), &self.palette_recent));
    }


    fn movement(&mut self, movement: Movement, extend: bool) {
        if self.move_over_rows(movement, extend) {
            return;
        }
        self.edit(|editor| core::apply(editor, Editing::Move(movement, extend)));
    }

    fn editing(&mut self, command: Editing) {
        self.edit(|editor| core::apply(editor, command));
    }

    fn page(&self) -> usize {
        self.pane_area_of(self.workspace.active_pane())
            .map_or(10, |area| self.code.page(area))
    }

    /// Saves `id` as the Save action does, for callers outside this file.
    pub(super) fn save_document(&mut self, id: FileId) {
        self.save(id, false);
    }

    /// Returns whether the file is written now. It is not while extensions that
    /// change files before saving are still at work on it.
    fn save(&mut self, id: FileId, overwrite: bool) -> bool {
        if self.saving.contains_key(&id) {
            return false;
        }
        if !self.workspace.is_untitled(id) {
            if self.start_save_steps(id) {
                self.saving.insert(id, Saving { overwrite, close: None, quit: false });
                return false;
            }
            // The participants read the documents the services hold.
            self.serve();
            if self.language.services.as_ref().is_some_and(|s| s.prepare_save(id)) {
                self.saving.insert(id, Saving { overwrite, close: None, quit: false });
                self.serve();
                return false;
            }
        }
        self.write_file(id, overwrite)
    }

    /// The servers are done with `id`, which the extensions get next.
    pub(super) fn save_prepared(&mut self, id: FileId) {
        self.serve();
        if self.language.services.as_ref().is_some_and(|s| s.prepare_save(id)) {
            self.serve();
        } else {
            self.finish_save(id, true);
        }
    }

    /// The extensions are done with `id`.
    pub(super) fn finish_save(&mut self, id: FileId, ok: bool) {
        let Some(saving) = self.saving.remove(&id) else { return };
        if !ok || !self.write_file(id, saving.overwrite) {
            return;
        }
        if let Some((pane, view)) = saving.close {
            self.close_item(pane, view);
        }
        let dirty = self.workspace.core.documents.values().any(|d| d.is_dirty());
        if saving.quit && self.saving.is_empty() && !dirty {
            self.quit();
        }
    }

    fn write_file(&mut self, id: FileId, overwrite: bool) -> bool {
        match documents::save(&mut self.workspace, id, overwrite) {
            documents::Saved::Written => {
                self.saved_file(id);
                self.explorer.refresh();
                return true;
            }
            documents::Saved::ChangedOnDisk => {
                self.dialog = Some(Dialog {
                    title: tr("The file changed elsewhere").into(),
                    message: tr("Overwriting it discards those changes.").into(),
                    parts: Vec::new(),
                    link: None,
                    buttons: vec![(tr("Cancel"), Command::Dismiss), (tr("Overwrite"), Command::Overwrite(id))],
                    selected: 0,
                });
            }
            documents::Saved::Unnamed => self.ask_name(id, None),
            documents::Saved::Failed(reason) => self.tell(Severity::Error, reason),
        }
        false
    }

    fn ask_name(&mut self, id: FileId, then_close: Option<(PaneId, ViewId)>) {
        self.naming = Some((id, then_close));
        self.requests.push(Request::PickSave {
            tag: SAVE_AS,
            suggested: "untitled.txt".into(),
            filters: Vec::new(),
        });
    }

    pub(super) fn name_chosen(&mut self, path: Option<PathBuf>) {
        let (Some((id, then_close)), Some(path)) = (self.naming.take(), path) else { return };
        if self.workspace.is_untitled(id) {
            if !self.workspace.core.name_untitled(id, path) {
                self.tell(Severity::Info, tr("This file is already open"));
                return;
            }
        } else {
            // Another name for a file that has one: write it, then show it.
            let Some(document) = self.workspace.core.documents.get(&id) else { return };
            let written = crate::infrastructure::document_filesystem::write_encoded(
                &path,
                document.buffer.text(),
                document.format(),
            );
            match written {
                Ok(()) => self.open_path(path, OpenMode::Permanent),
                Err(error) => self.tell(Severity::Error, tr_with("Could not save: {error}", &[("error", &error.to_string())])),
            }
            self.explorer.refresh();
            return;
        }
        if self.save(id, true) {
            if let Some((pane, view)) = then_close {
                self.close_item(pane, view);
            }
        }
    }

    /// Closes a tab, asking first when that would lose changes.
    fn close_tab(&mut self, pane: PaneId, view: ViewId) {
        let lost = self
            .workspace
            .released_by(&[(pane, view)])
            .into_iter()
            .any(|id| self.workspace.core.documents.get(&id).is_some_and(|d| d.is_dirty()));
        if !lost {
            self.close_item(pane, view);
            self.follow = true;
            return;
        }
        let name = self.workspace.tab_labels(pane).remove(&view).unwrap_or_default();
        self.dialog = Some(Dialog {
            title: tr_with("Save the changes to {name}?", &[("name", &name)]),
            message: tr("The changes are lost if you do not save.").into(),
            parts: Vec::new(),
            link: None,
            buttons: vec![
                (tr("Save"), Command::SaveAndClose(pane, view)),
                (tr("Don't Save"), Command::Discard(pane, view)),
                (tr("Cancel"), Command::Dismiss),
            ],
            selected: 0,
        });
    }

    fn save_all(&mut self) -> bool {
        let dirty: Vec<FileId> = self
            .workspace
            .core
            .documents
            .iter()
            .filter(|(_, d)| d.is_dirty())
            .map(|(id, _)| *id)
            .collect();
        // Every file is tried, so that one still saving does not hold back the rest.
        dirty.into_iter().fold(true, |all, id| self.save(id, false) && all)
    }

    fn quit(&mut self) {
        self.quitting = true;
        self.requests.push(Request::Close);
    }

    pub(super) fn open_config(&mut self, path: Option<PathBuf>) {
        let Some(path) = path else {
            self.tell(Severity::Error, tr("The user settings folder was not found"));
            return;
        };
        if let Some(folder) = path.parent() {
            if let Err(error) = std::fs::create_dir_all(folder) {
                self.tell(Severity::Error, tr_with("Could not open the settings folder: {error}", &[("error", &error.to_string())]));
                return;
            }
        }
        self.open_path(path, OpenMode::Permanent);
    }

    pub(crate) fn run(&mut self, command: Command) {
        if matches!(command, Command::AllowLink(..)) && self.link_guarded() {
            return;
        }
        // Moving about a question is not answering it.
        let moves = matches!(
            command,
            Command::Do(
                A::NavigateUp
                    | A::NavigateDown
                    | A::NavigateLeft
                    | A::NavigateRight
                    | A::NavigateFirst
                    | A::NavigateLast
                    | A::NavigatePageUp
                    | A::NavigatePageDown
                    | A::NavigateActivate
                    | A::NavigateOpenMenu
                    | A::NavigateBack
                    | A::FocusLeft
                    | A::FocusRight
                    | A::FocusUp
                    | A::FocusDown
            )
        );
        if !moves && !matches!(command, Command::Dismiss) {
            self.dialog = None;
        }
        match command {
            Command::ExtensionMenu(origin, text) => self.chose(origin, &text),
            Command::Setting(key, change) => {
                self.popup = None;
                self.change_setting(key, change);
            }
            Command::Do(action) => self.action(action),
            Command::Trust(root, trusted) => self.trust(root, trusted),
            Command::ReplaceEverywhere => self.replace_everywhere(),
            Command::Clip(path, cut) => self.clipped = Some((path, cut)),
            Command::PasteInto(folder) => self.paste_into(folder),
            Command::RefreshTree => self.explorer.refresh(),
            Command::AddFolder => self.requests.push(Request::PickPaths {
                tag: ADD_FOLDER,
                folder: true,
                multiple: false,
                filters: Vec::new(),
            }),
            Command::RemoveFolder(path) => self.remove_folder(&path),
            Command::Open(path) => self.open_path(path, OpenMode::Permanent),
            Command::Copy(cut) => self.copied = loog_render::App::copy(self, cut),
            Command::Paste => self.requests.push(Request::Paste),
            Command::SnippetChoice(value) => self.choose_snippet_value(&value),
            Command::CopyText(text) => self.copied = Some(text),
            Command::SelectCard => self.select_card(),
            Command::GoToOffset(at) => {
                self.select_range(at..at);
                self.focus = Focus::Text;
            }
            Command::SelectSpan(from, to) => {
                self.select_range(from..to);
                self.focus = Focus::Text;
            }
            Command::RevealSymbol(key) => self.reveal_symbol(key),
            Command::TerminalAt(folder) => self.new_terminal_in(Some(folder)),
            Command::Terminal(act) => self.run_terminal(act),
            Command::Preview(path) => {
                let markdown = crate::features::markdown::is_markdown_path(&path);
                let toggle: super::loading::After = Box::new(move |shell: &mut Self| {
                    shell.run(Command::Do(if markdown { Action::ToggleMarkdown } else { Action::ToggleSource }));
                });
                self.open_file(path, OpenMode::Permanent, Some(toggle));
            }
            Command::Indentation(chosen) => self.indent_with(chosen),
            Command::LineEnding(ending) => {
                self.edit(|editor| drop(editor.set_line_ending(ending)));
            }
            Command::Encoding(format) => self.read_as(format),
            Command::NewFile => {
                self.workspace.core.open_untitled();
                self.focus = Focus::Text;
            }
            Command::OpenFiles => self.requests.push(Request::PickPaths {
                tag: OPEN_FILES,
                folder: false,
                multiple: true,
                filters: Vec::new(),
            }),
            Command::OpenFolder => self.requests.push(Request::PickPaths {
                tag: OPEN_FOLDER,
                folder: true,
                multiple: false,
                filters: Vec::new(),
            }),
            Command::SaveAs => {
                if let Some(id) = self.workspace.active_document() {
                    self.ask_name(id, None);
                }
            }
            Command::Quit => self.requests.push(Request::Close),
            Command::CloseTab(pane, view) => self.close_tab(pane, view),
            Command::CloseTabs(pane, views) => {
                let mut unsaved = None;
                for view in views {
                    if self.workspace.is_view_dirty(view) {
                        unsaved.get_or_insert(view);
                    } else {
                        self.close_item(pane, view);
                    }
                }
                self.follow = true;
                if let Some(view) = unsaved {
                    self.close_tab(pane, view);
                }
            }
            Command::TabDo(pane, view, action) => {
                self.workspace.core.activate(pane, view);
                self.run(Command::Do(action));
            }
            Command::KeepOpen(pane, view) => {
                self.workspace.core.promote_preview(pane, view);
            }
            Command::ReloadDisk(id) => {
                if let Err(error) = self.workspace.accept_disk_version(id) {
                    self.tell(Severity::Error, error);
                }
            }
            Command::KeepVersion(id) => {
                self.workspace.keep_editor_version(id);
            }
            Command::RevealInTree(path) => {
                // An open file is shown too, so that its row is the lit one.
                if let Some(file) = self.workspace.file_id_for_path(&path) {
                    self.workspace.activate_document(file);
                }
                self.explorer.reveal(&path);
                (self.sidebar, self.side) = (true, Side::Files);
                if let Some(row) = self.explorer.rows.iter().position(|row| row.path == path) {
                    let room = self.window.1 - TITLE_H - STATUS_H - ROW_H * 3.0;
                    self.explorer.scroll = (row as f32 * ROW_H - room * 0.5).max(0.0);
                }
            }
            Command::Zoom(file, scale) => self.zoom_picture(file, scale),
            Command::Backdrop(file, backdrop) => self.picture_backdrop(file, backdrop),
            Command::Discard(pane, view) => self.close_item(pane, view),
            Command::SaveAndClose(pane, view) => {
                if let Some(id) = self.workspace.view_document(view) {
                    if self.workspace.is_untitled(id) {
                        self.ask_name(id, Some((pane, view)));
                    } else if self.save(id, false) {
                        self.close_item(pane, view);
                    } else if let Some(saving) = self.saving.get_mut(&id) {
                        saving.close = Some((pane, view));
                    }
                }
            }
            Command::Overwrite(id) => {
                self.save(id, true);
            }
            Command::QuitUnsaved => self.quit(),
            Command::SaveAllAndQuit => {
                if self.save_all() {
                    self.quit();
                } else {
                    for saving in self.saving.values_mut() {
                        saving.quit = true;
                    }
                }
            }
            Command::Git(act) => self.git_act(act),
            Command::Name(naming) => self.prompt_name(naming),
            Command::OpenRecent(id) => self.open_recent(&id),
            Command::Clone(url, target, name) => {
                self.dialog = None;
                if let Err(message) = self.start_clone(url, target, name) {
                    self.tell(Severity::Error, message);
                }
            }
            Command::Delete(path) => self.ask_delete(path),
            Command::ConfirmDelete(path) => {
                self.dialog = None;
                self.delete(&path);
            }
            Command::Reveal(path) => {
                self.popup = None;
                self.reveal(&path);
            }
            Command::Dismiss => self.dialog = None,
            Command::DiscardHunk => self.discard_hunk(),
            Command::AllowLink(id, route, params) => self.allow_link(&id, &route, params),
        }
    }

    fn action(&mut self, action: Action) {
        let pane = self.workspace.active_pane();
        match action {
            A::ToggleDrawer => self.sidebar = !self.sidebar,
            A::GoToDefinition => self.go_to_definition(),
            A::ToggleMarkdown => self.toggle_reading(),
            A::TrustWorkspace => self.trust_current(true),
            A::OpenOutline => self.open_outline(),
            A::ToggleOutline => self.find_symbols(),
            A::Format => self.format_document(),
            A::Rename => self.ask_new_name(),
            A::ToggleCodeActions => self.ask_code_actions(),
            A::FindAllReferences => self.find_references(),
            A::ToggleProblems => self.list_problems(),
            A::ToggleProblemsPanel => self.toggle_dock(dock::Dock::Problems),
            A::ToggleGitPanel => self.toggle_dock(dock::Dock::Commits),
            A::ToggleOutput => self.toggle_dock(dock::Dock::Output),
            A::RevokeWorkspaceTrust => self.trust_current(false),
            A::ShowHover => self.show_hover(),
            A::ShowCompletions => self.complete(),
            A::OpenExplorer => {
                self.sidebar = true;
                self.side = Side::Files;
                self.focus = Focus::Tree;
            }
            A::ToggleTerminal => self.toggle_terminal(),
            // Claimed only when the terminal has the keys.
            A::TerminalCopyOrInterrupt => match self.take_terminal_selection() {
                Some(text) => self.copied = Some(text),
                None => {
                    self.terminal_write(&[3]);
                }
            },
            A::ToggleSourceControl if self.git_open => {
                self.git_open = false;
                self.focus = Focus::Text;
            }
            A::ToggleSourceControl => self.open_source_control(),
            A::Find => self.open_find(false),
            A::FindReplace => self.open_find(true),
            A::FindNext => self.find_step(true),
            A::FindPrevious => self.find_step(false),
            A::OpenSearch => self.open_search(),
            A::SearchNext => self.search_step(1),
            A::SearchPrevious => self.search_step(-1),
            A::SearchOpen => self.open_selected(),
            A::SearchCancel => {
                if !self.search.halt() {
                    self.focus = Focus::Text;
                }
            }
            A::SearchRefresh => self.search_again(),
            A::SearchToggleFilters => self.toggle_search_filters(),
            A::SearchToggleCase => self.toggle_search_option(0),
            A::SearchToggleWord => self.toggle_search_option(1),
            A::SearchToggleRegex => self.toggle_search_option(2),
            A::OpenCommandPalette => self.open_commands(),
            A::ToggleProjectSymbols => self.pick_workspace_symbols(),
            A::CloseOverlay => {
                self.palette = None;
                self.popup = None;
            }
            A::MenuSelectNext | A::MenuSelectPrevious | A::MenuPageDown | A::MenuPageUp => {
                let by = match action {
                    A::MenuSelectNext => 1,
                    A::MenuSelectPrevious => -1,
                    A::MenuPageDown => super::super::palette::LINES as isize,
                    _ => -(super::super::palette::LINES as isize),
                };
                if let Some(palette) = &mut self.palette {
                    palette.step(by);
                }
            }
            A::MenuConfirm => self.palette_confirm(),
            A::MenuConfirmTab => self.palette_complete(),
            A::MenuCancel => {
                self.palette = None;
                self.popup = None;
            }
            A::IncreaseFontSize => self.zoom_text(1.0),
            A::DecreaseFontSize => self.zoom_text(-1.0),
            A::ResetFontSize => self.zoom_text(0.0),
            A::TerminalCopy => {
                if let Some(text) = self.take_terminal_selection() {
                    self.copied = Some(text);
                }
            }
            A::TerminalPaste => self.requests.push(Request::Paste),
            A::TerminalFind => self.toggle_terminal_find(),
            A::OpenSettings => self.open_page(crate::app::workspace::AppPage::Settings),
            A::OpenKeymap => self.open_page(crate::app::workspace::AppPage::Keymap),
            A::OpenExtensions => self.open_extensions(),
            A::ShowHighlighting => self.open_highlighting(),
            A::ShowLanguageServices => self.open_language_panel(),
            A::OpenSettingsFile => {
                self.open_config(crate::infrastructure::settings_filesystem::ensure_user_file().ok());
            }
            A::OpenProjectSettingsFile => self.open_project_settings(),
            A::OpenKeymapFile => {
                self.open_config(crate::infrastructure::keymap_filesystem::ensure_user_file().ok());
            }
            A::ActivatePaneLeft => {
                self.workspace.core.activate_neighbor(Direction::Left);
            }
            A::ActivatePaneRight => {
                self.workspace.core.activate_neighbor(Direction::Right);
            }
            A::ActivatePaneUp => {
                self.workspace.core.activate_neighbor(Direction::Up);
            }
            A::ActivatePaneDown => {
                self.workspace.core.activate_neighbor(Direction::Down);
            }
            A::ActivateNextPane => {
                self.workspace.core.activate_next_pane(true);
            }
            A::ActivatePrevPane => {
                self.workspace.core.activate_next_pane(false);
            }
            A::NavigateUp => self.navigate(Key::Up, false),
            A::NavigateDown => self.navigate(Key::Down, false),
            A::NavigateLeft => self.navigate(Key::Left, false),
            A::NavigateRight => self.navigate(Key::Right, false),
            A::NavigateFirst => self.navigate(Key::Home, false),
            A::NavigateLast => self.navigate(Key::End, false),
            A::NavigatePageUp => self.navigate(Key::PageUp, false),
            A::NavigatePageDown => self.navigate(Key::PageDown, false),
            A::NavigateActivate => self.navigate(Key::Enter, false),
            A::NavigateOpenMenu => self.navigate(Key::F(10), true),
            A::NavigateBack => self.navigate(Key::Escape, false),
            A::FocusLeft => self.focus_toward(Direction::Left),
            A::FocusRight => self.focus_toward(Direction::Right),
            A::FocusUp => self.focus_toward(Direction::Up),
            A::FocusDown => self.focus_toward(Direction::Down),
            A::ShowOpenTabs => self.show_open_tabs(),
            A::ActivateNextItem => self.workspace.core.next(),
            A::ActivatePrevItem => self.workspace.core.prev(),
            A::ActivateLastItem => {
                self.workspace.core.activate_last();
            }
            A::ActivateItem(index) => {
                self.workspace.core.activate_at(index);
            }
            A::CloseActiveItem => {
                if let Some(view) = self.workspace.active() {
                    self.close_tab(pane, view);
                } else {
                    self.workspace.close_pane(pane);
                }
            }
            A::SplitRight => {
                self.workspace.split(pane, Direction::Right);
            }
            A::SplitLeft => {
                self.workspace.split(pane, Direction::Left);
            }
            A::SplitUp => {
                self.workspace.split(pane, Direction::Up);
            }
            A::SplitDown => {
                self.workspace.split(pane, Direction::Down);
            }
            A::MoveItemToPaneLeft => {
                self.workspace.move_active_item(Direction::Left);
            }
            A::MoveItemToPaneRight => {
                self.workspace.move_active_item(Direction::Right);
            }
            A::MoveItemToPaneUp => {
                self.workspace.move_active_item(Direction::Up);
            }
            A::MoveItemToPaneDown => {
                self.workspace.move_active_item(Direction::Down);
            }
            A::ClosePane => self.workspace.close_pane(pane),
            A::Save => {
                if let Some(id) = self.workspace.active_document() {
                    self.save(id, false);
                }
            }
            A::SaveWithoutExtensions => match self.workspace.active_document() {
                Some(id) if self.workspace.is_untitled(id) => self.ask_name(id, None),
                Some(id) => {
                    self.write_file(id, false);
                }
                None => {}
            },
            A::ToggleSource => self.toggle_source(),
            A::RunExtension(command) => {
                if let Some(services) = &self.language.services {
                    services.run_command(&command.id());
                }
                self.serve();
            }
            A::ExtensionKey(hook) => {
                if let Some(services) = &self.language.services {
                    services.run_hook(&hook.id(), &self.typed_keys);
                }
                self.serve();
            }
            A::RetryExtensions | A::StopExtensions => {
                if let Some(services) = &self.language.services {
                    if action == A::RetryExtensions {
                        services.retry_extensions();
                    } else {
                        services.stop_extensions();
                    }
                }
                self.serve();
            }
            A::CloneRepository => self.prompt_name(files::Naming::Clone),
            A::ImportExtension => self.requests.push(Request::PickPaths {
                tag: IMPORT_EXTENSION,
                folder: false,
                multiple: false,
                filters: Vec::new(),
            }),
            A::FindExtensionForFile => {
                let name = self
                    .workspace
                    .active_path()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned());
                let Some(name) = name else {
                    self.tell(Severity::Info, tr("Open a file first"));
                    return;
                };
                self.open_extensions();
                if let Some(services) = &self.language.services {
                    services.find_extension(&name);
                }
                self.serve();
                self.refresh_extensions();
            }
            A::Undo => self.editing(Editing::Undo),
            A::Redo => self.editing(Editing::Redo),
            A::SelectAll if self.focus == Focus::Output => self.select_output(),
            A::SelectAll if self.reading() => self.select_reading(),
            A::SelectAll => self.editing(Editing::SelectAll),
            A::Cancel if self.find.is_some() => self.close_find(),
            A::Cancel => self.editing(Editing::Escape),
            A::MoveLeft => self.movement(Movement::Left, false),
            A::MoveRight => self.movement(Movement::Right, false),
            A::MoveUp => self.movement(Movement::Up, false),
            A::MoveDown => self.movement(Movement::Down, false),
            A::SelectLeft => self.movement(Movement::Left, true),
            A::SelectRight => self.movement(Movement::Right, true),
            A::SelectUp => self.movement(Movement::Up, true),
            A::SelectDown => self.movement(Movement::Down, true),
            A::MoveToPreviousWordStart => self.movement(Movement::WordLeft, false),
            A::MoveToNextWordEnd => self.movement(Movement::WordRight, false),
            A::SelectToPreviousWordStart => self.movement(Movement::WordLeft, true),
            A::SelectToNextWordEnd => self.movement(Movement::WordRight, true),
            A::MoveToBeginningOfLine => self.movement(Movement::Home, false),
            A::MoveToEndOfLine => self.movement(Movement::End, false),
            A::SelectToBeginningOfLine => self.movement(Movement::Home, true),
            A::SelectToEndOfLine => self.movement(Movement::End, true),
            A::MoveToBeginning => self.movement(Movement::Start, false),
            A::MoveToEnd => self.movement(Movement::Finish, false),
            A::SelectToBeginning => self.movement(Movement::Start, true),
            A::SelectToEnd => self.movement(Movement::Finish, true),
            A::MovePageUp => self.movement(Movement::PageUp(self.page()), false),
            A::MovePageDown => self.movement(Movement::PageDown(self.page()), false),
            A::SelectPageUp => self.movement(Movement::PageUp(self.page()), true),
            A::SelectPageDown => self.movement(Movement::PageDown(self.page()), true),
            A::Backspace => self.editing(Editing::Delete(false, false)),
            A::Delete => self.editing(Editing::Delete(true, false)),
            A::DeleteToPreviousWordStart => self.editing(Editing::Delete(false, true)),
            A::DeleteToNextWordEnd => self.editing(Editing::Delete(true, true)),
            A::Newline => self.editing(Editing::Enter),
            A::Tab => self.editing(Editing::Indent(false)),
            A::Backtab => self.editing(Editing::Indent(true)),
            A::MoveLineUp => self.editing(Editing::Line(LineOperation::MoveUp)),
            A::MoveLineDown => self.editing(Editing::Line(LineOperation::MoveDown)),
            A::DuplicateLineUp => self.editing(Editing::Line(LineOperation::CopyUp)),
            A::DuplicateLineDown => self.editing(Editing::Line(LineOperation::CopyDown)),
            A::DeleteLine => self.editing(Editing::Line(LineOperation::Delete)),
            A::ToggleComment => {
                let prefix = self
                    .workspace
                    .active_meta()
                    .and_then(|meta| meta.lang.definition().comments.line.clone());
                if let Some(prefix) = prefix {
                    self.edit(|editor| normal::comment(editor, &prefix));
                }
            }
            A::SelectNextOccurrence => {
                self.edit(|editor| multicursor::select_next(editor));
            }
            A::AddCursorAbove => {
                self.edit(|editor| multicursor::add_caret(editor, false));
            }
            A::AddCursorBelow => {
                self.edit(|editor| multicursor::add_caret(editor, true));
            }
            A::ToggleSoftWrap => self.toggle_wrap(),
            A::SelectTheme => self.open_themes(),
            A::SelectDisplayLanguage => self.open_languages(),
            fold @ (A::Fold | A::Unfold | A::FoldAll | A::UnfoldAll | A::FoldSelection) => {
                self.fold_command(fold);
            }
            action @ (Action::ToggleNotifications
            | Action::NextNotification
            | Action::PreviousNotification
            | Action::DismissNotification
            | Action::RunNotification) => self.notice_action(action),
            other => {
                if !self.code_command(other) && !self.app_command(other) {
                    self.tell(Severity::Info, tr_with("Not supported yet: {name}", &[("name", &other.name())]));
                }
            }
        }
    }
}
