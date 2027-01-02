//! The user's settings and key file, read at the start and again after they
//! are saved here.

use crate::domain::notification_center::Severity;
use crate::features::localization::tr_with;
use super::*;
use crate::features::keys::active;
use crate::features::settings::editing::{EditorOverrides, EditorSettings, Ending};
use crate::features::settings::font::parse_stack;
use loog_editor_core::text::LineEnding;
use crate::infrastructure::keymap_filesystem::{self, UserKeymap};
use crate::infrastructure::project_settings::{self, ProjectSettings};
use crate::infrastructure::settings_filesystem;
use crate::ui::code::DEFAULT_FAMILIES;

/// The families of the interface's words and of the code among them. An
/// interface that names none follows the editor, and both end in the editor's
/// built-in stack.
pub(super) fn families(editor: &str, interface: &str) -> (Vec<String>, Vec<String>) {
    let (editor, interface) = (parse_stack(editor), parse_stack(interface));
    let built_in = |own: &[String]| {
        own.iter().cloned().chain(DEFAULT_FAMILIES.map(str::to_owned)).collect::<Vec<_>>()
    };
    (built_in(if interface.is_empty() { &editor } else { &interface }), built_in(&editor))
}

impl Shell {
    /// Takes over the settings that have something to act on.
    pub(crate) fn apply_settings(&mut self, settings: &settings_filesystem::Settings) {
        match Code::new(&settings.editor_font) {
            Ok(code) => self.code = code,
            Err(error) => self.tell(Severity::Error, error),
        }
        match Code::new(&settings.terminal_font.inheriting(&settings.editor_font)) {
            Ok(code) => self.terminal_code = code,
            Err(error) => self.tell(Severity::Error, error),
        }
        self.families = families(&settings.editor_font.family, &settings.ui_font_family);
        theme::set(settings.theme);
        self.code.whitespace = settings.editor.show_whitespace;
        self.code.brackets = settings.editor.match_brackets;
        // A choice made in the panels holds until its setting is changed.
        if settings.git_split_diff != self.settings.git_split_diff {
            self.set_diff_layout(settings.git_split_diff);
        }
        if settings.git_tree_view != self.settings.git_tree_view {
            self.git.tree = settings.git_tree_view;
        }
        if settings.git_diff_change_highlight != self.settings.git_diff_change_highlight {
            self.git.link = settings.git_diff_change_highlight;
        }
        self.settings = settings.clone();
        self.language.apply(&settings.language_features);
        if let Some(services) = &mut self.language.services {
            services.apply_settings(settings);
            services.settings_changed();
        }
        crate::features::localization::select(settings.ui_language.as_deref());
        // Language associations and the projects' say over documents go on top.
        self.read_projects();
        self.terminals.shell = settings.default_shell;
        self.terminals.set_profiles(settings.terminal_profiles.clone());
    }

    /// Remembers how Source Control was last looked at, in the settings.
    pub(super) fn keep_git_choices(&mut self) {
        self.settings.git_split_diff = self.git.split;
        self.settings.git_tree_view = self.git.tree;
        self.settings.git_diff_change_highlight = self.git.link;
        if let Some(path) = &self.settings_file {
            if let Err(error) = settings_filesystem::save_at(path, &self.settings) {
                self.tell(Severity::Error, tr_with("The setting was not saved: {error}", &[("error", &error.to_string())]));
            }
        }
    }

    pub(super) fn reload_keymap(&mut self) {
        let loaded = self.keymap_file.as_deref().map(keymap_filesystem::load_at);
        match loaded.unwrap_or(UserKeymap::Missing) {
            UserKeymap::Missing => active::install(Vec::new()),
            UserKeymap::Loaded(loaded) => {
                if let Some(problem) = loaded.problems.first() {
                    self.tell(Severity::Warning, format!("keymap.json: {problem}"));
                }
                active::install(vec![loaded.layer]);
            }
            // The last file that could be read stays in use.
            UserKeymap::Invalid(error) => {
                self.tell(Severity::Error, tr_with("keymap.json was not applied: {error}", &[("error", &error.to_string())]));
            }
        }
        // A sequence typed under the old keymap means nothing under the new one.
        self.session = Session::default();
        self.pending_keys = None;
    }

    /// Sets up the editing of documents that were opened since the last call:
    /// the settings, then what the language, the file itself and its
    /// EditorConfig say, the later winning.
    pub(super) fn configure_documents(&mut self) {
        let new: Vec<FileId> = self
            .workspace
            .core
            .documents
            .keys()
            .filter(|id| !self.configured.contains_key(id))
            .copied()
            .collect();
        for id in new {
            let Some(document) = self.workspace.core.documents.get_mut(&id) else { continue };
            let project = document.meta.local_path().and_then(|path| super::projects::project_of(&self.projects, path));
            let mut settings = effective(&self.settings, project, document);
            if let Some(chosen) = self.indentation.get(&id) {
                chosen.apply(&mut settings);
            }
            let mut options = settings.core();
            options.language = document.meta.lang.shared_name();
            document.buffer.configure(options);
            if document.buffer.needs_default_line_ending() {
                document.buffer.initialize_line_ending(settings.new_file_line_ending.core());
            }
            self.configured.insert(id, settings);
        }
    }

    /// Indents the active document as `chosen` says, until it is closed.
    pub(super) fn indent_with(&mut self, chosen: EditorOverrides) {
        let Some(id) = self.workspace.active_document() else { return };
        let held = self.indentation.entry(id).or_default();
        held.use_tabs = chosen.use_tabs.or(held.use_tabs);
        held.indent_size = chosen.indent_size.or(held.indent_size);
        held.tab_width = chosen.tab_width.or(held.tab_width);
        self.configured.remove(&id);
        self.configure_documents();
    }

    /// Reads the active document's bytes in another encoding.
    pub(super) fn read_as(&mut self, format: crate::domain::encoding::TextFormat) {
        let Some(id) = self.workspace.active_document() else { return };
        match self.workspace.set_encoding(id, format) {
            Ok(true) => {
                self.workspace.promote_active_preview();
            }
            Ok(false) => {}
            Err(error) => self.tell(Severity::Error, error),
        }
    }

    /// What `pane`'s document is set up with.
    pub(super) fn editor_settings(&self, pane: PaneId) -> EditorSettings {
        self.workspace
            .pane_document(pane)
            .and_then(|id| self.configured.get(&id))
            .copied()
            .unwrap_or(self.settings.editor)
    }

    fn tell_saved(&self, id: FileId, path: &Path) {
        let (Some(services), Some(document)) =
            (&self.language.services, self.workspace.core.documents.get(&id))
        else {
            return;
        };
        services.saved(crate::domain::document::SaveSnapshot {
            stamp: document.stamp(id),
            path: path.to_path_buf(),
            text: document.buffer.text_snapshot(),
            disk_observation: document.disk_observation,
            format: document.format(),
        });
    }

    /// Call after a file was written: a configuration file takes effect at once.
    pub(super) fn saved_file(&mut self, id: FileId) {
        let Some(path) = self
            .workspace
            .core
            .documents
            .get(&id)
            .and_then(|d| d.meta.local_path().map(Path::to_path_buf))
        else {
            return;
        };
        self.tell_saved(id, &path);
        if project_settings::is_settings_file(&path) {
            self.read_projects();
        }
        if self.keymap_file.as_ref() == Some(&path) {
            self.reload_keymap();
        } else if self.settings_file.as_ref() == Some(&path) {
            let settings = settings_filesystem::load();
            self.apply_settings(&settings);
        }
    }
}

fn effective(
    all: &settings_filesystem::Settings,
    project: Option<&ProjectSettings>,
    document: &crate::domain::workspace::OpenDocument,
) -> EditorSettings {
    let mut settings = all.editor;
    EditorOverrides {
        // Prose is wrapped unless its description says otherwise: whichever
        // extension describes Markdown, it reads the same.
        soft_wrap: document.meta.lang.definition().editor.soft_wrap.or_else(|| (document.meta.lang.name() == "markdown").then_some(true)),
        ..Default::default()
    }
    .apply(&mut settings);
    if let Some(overrides) = all.editor_languages.get(document.meta.lang.name()) {
        overrides.apply(&mut settings);
    }
    if let Some(found) = document.buffer.detected_indent() {
        EditorOverrides {
            use_tabs: Some(found.use_tabs),
            indent_size: found.indent_size,
            ..Default::default()
        }
        .apply(&mut settings);
    }
    let file = document.buffer.file_options();
    EditorOverrides {
        indent_size: file.indent_size,
        tab_width: file.tab_width,
        use_tabs: file.use_tabs,
        new_file_line_ending: file.line_ending.map(|ending| match ending {
            LineEnding::Lf => Ending::Lf,
            LineEnding::Crlf => Ending::Crlf,
        }),
        ..Default::default()
    }
    .apply(&mut settings);
    if file.indent_size_from_tab {
        settings.indent_size = settings.tab_width;
    }
    // What the folder's project settings say beats all of that.
    if let Some(project) = project {
        let language = document.meta.lang.name();
        let named = project.overrides.get("editor_languages").and_then(|all| all.get(language));
        for value in [project.overrides.get("editor"), named].into_iter().flatten() {
            if let Ok(overrides) = serde_json::from_value::<EditorOverrides>(value.clone()) {
                overrides.apply(&mut settings);
            }
        }
    }
    settings
}
