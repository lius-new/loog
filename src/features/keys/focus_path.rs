//! The application's scopes, and the focus path built from what the
//! application reports.
//!
//! This is the one place that knows what Loog's scopes mean. The engine and
//! the key files only see the names and facts listed in [`VOCABULARY`].

use super::rules::Switches;
use super::scope::{FocusPath, Scope};

/// The scopes a key file may name, with the facts each carries.
pub const SCOPES: &[(&str, &[&str])] = &[
    ("workspace", &[]),
    ("input", &["field"]),
    ("terminal", &[]),
    ("output", &[]),
    ("markdown", &[]),
    ("diff", &[]),
    ("preview", &[]),
    ("editor", &["extension"]),
    ("input_mode", &["owner", "name"]),
    ("snippet", &[]),
    ("snippet_choice", &[]),
    ("signature_help", &[]),
    ("language_peek", &[]),
    ("popup", &[]),
    ("navigate", &["region"]),
    ("menu", &[]),
    ("dialog", &[]),
    ("trust_prompt", &[]),
    ("close_confirmation", &[]),
    ("overwrite_confirmation", &[]),
    ("clone_repository", &[]),
    ("stash_switch", &[]),
    ("git_confirm", &[]),
    ("highlight_menu", &[]),
    ("language_services_menu", &[]),
    ("command_palette", &[]),
    ("branch_picker", &[]),
];

/// Facts that are always available.
pub const GLOBALS: &[&str] = &["os", "surface", "input_owner"];

/// What key files may refer to.
#[derive(Clone, Copy)]
pub struct Vocabulary {
    pub scopes: &'static [(&'static str, &'static [&'static str])],
    pub globals: &'static [&'static str],
}

pub const VOCABULARY: Vocabulary = Vocabulary {
    scopes: SCOPES,
    globals: GLOBALS,
};

impl Vocabulary {
    pub fn knows_scope(&self, name: &str) -> bool {
        self.scopes.iter().any(|(scope, _)| *scope == name)
    }

    /// Whether a name used in a condition exists: a scope, a global fact, or
    /// `scope.fact` for a fact the scope carries.
    pub fn knows_name(&self, name: &str) -> bool {
        match name.split_once('.') {
            Some((scope, fact)) => self
                .scopes
                .iter()
                .any(|(known, facts)| *known == scope && facts.contains(&fact)),
            None => self.knows_scope(name) || self.globals.contains(&name),
        }
    }

    pub fn scope_names(&self) -> Vec<&'static str> {
        self.scopes.iter().map(|(name, _)| *name).collect()
    }
}

/// What the application reports about its state.
#[derive(Clone)]
pub struct ContextFacts {
    pub surface: &'static str,
    pub extension: Option<String>,
    /// The question whether to trust an opened folder is showing.
    pub trust: bool,
    /// The highlight panel is open.
    pub highlight_menu: bool,
    /// The language services panel is open.
    pub language_services_menu: bool,
    pub close: bool,
    /// Saving would overwrite changes made to the file on disk, and asks first.
    pub overwrite: bool,
    pub clone: bool,
    pub stash: bool,
    pub confirm: bool,
    pub branch: bool,
    pub palette: bool,
    pub commit: bool,
    pub search: bool,
    pub search_results: bool,
    pub other_input: bool,
    pub terminal: bool,
    /// Text is selected in the Output list.
    pub output_selection: bool,
    pub editor: bool,
    pub menu: bool,
    /// A list is open over the code (completion, definitions, symbols).
    pub popup: bool,
    /// A snippet is being filled in.
    pub snippet: bool,
    pub snippet_choice: bool,
    pub signature: bool,
    pub language_peek: bool,
    /// An extension owns the input mode: its id and the mode's name. Generic: the engine
    /// reads two strings and knows nothing about who sets them.
    pub input_mode: Option<(String, String)>,
    /// The part of the window that has the keys while they are not in text.
    pub navigate: Option<&'static str>,
}

pub fn os_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

/// The modal dialog or panel that owns the keys, if one is open. The first
/// that applies wins: the trust question can appear while a file is open, and
/// nothing may be typed into the folder before it is answered.
fn dialog_kind(facts: &ContextFacts) -> Option<&'static str> {
    [
        (facts.trust, "trust_prompt"),
        (facts.close, "close_confirmation"),
        (facts.overwrite, "overwrite_confirmation"),
        (facts.clone, "clone_repository"),
        (facts.stash, "stash_switch"),
        (facts.confirm, "git_confirm"),
        (facts.highlight_menu, "highlight_menu"),
        (facts.language_services_menu, "language_services_menu"),
        (facts.palette, "command_palette"),
        (facts.branch, "branch_picker"),
    ]
    .into_iter()
    .find_map(|(open, kind)| open.then_some(kind))
}

/// The focus path, from the outermost scope to the focused element.
pub fn focus_path(facts: &ContextFacts) -> FocusPath {
    let mut path = FocusPath::new()
        .global("os", os_name())
        .global("surface", facts.surface);
    if let Some((owner, _)) = &facts.input_mode {
        path = path.global("input_owner", owner);
    }
    let navigate = |path: &mut FocusPath| {
        if let Some(region) = facts.navigate {
            path.push(Scope::new("navigate").with("region", region));
        }
    };
    if let Some(kind) = dialog_kind(facts) {
        // A dialog is a root of its own: workspace rules never reach through it.
        path.push(Scope::new("dialog"));
        path.push(Scope::new(kind));
        navigate(&mut path);
        return path;
    }
    path.push(Scope::new("workspace"));
    if facts.commit {
        path.push(Scope::new("input").with("field", "commit_message"));
    } else if facts.search {
        let field = if facts.search_results {
            "search_results"
        } else {
            "search_query"
        };
        path.push(Scope::new("input").with("field", field));
    } else if facts.other_input {
        path.push(Scope::new("input").with("field", "text"));
    } else if facts.terminal {
        path.push(Scope::new("terminal"));
    } else if facts.output_selection {
        path.push(Scope::new("output"));
    } else if facts.surface == "markdown" && facts.editor {
        path.push(Scope::new("markdown"));
    } else if facts.surface == "diff" && facts.editor {
        path.push(Scope::new("diff"));
    } else if facts.surface == "preview" && facts.editor {
        // An extension's preview is not an editor, so the editor's shortcuts do
        // not apply: the preview gets those keys itself.
        path.push(Scope::new("preview"));
    } else if facts.editor {
        let mut editor = Scope::new("editor");
        if let Some(extension) = facts.extension.as_deref() {
            editor = editor.with("extension", &extension.to_ascii_lowercase());
        }
        path.push(editor);
        if let Some((owner, name)) = &facts.input_mode {
            path.push(
                Scope::new("input_mode")
                    .with("owner", owner)
                    .with("name", name),
            );
        }
        for (open, name) in [
            (facts.snippet, "snippet"),
            (facts.snippet_choice, "snippet_choice"),
            (facts.signature, "signature_help"),
            (facts.language_peek, "language_peek"),
            (facts.popup, "popup"),
        ] {
            if open {
                path.push(Scope::new(name));
            }
        }
    }
    navigate(&mut path);
    if facts.menu {
        path.push(Scope::new("menu"));
    }
    path
}

/// The path of the workspace alone, for the shortcut shown beside a command
/// that works anywhere (a menu, a button).
pub fn workspace_path(facts: &ContextFacts) -> FocusPath {
    let mut path = FocusPath::new()
        .global("os", os_name())
        .global("surface", facts.surface);
    path.push(Scope::new("workspace"));
    path
}

/// The path of the workspace and the editor in it, for the shortcut shown
/// beside an editing command.
pub fn editor_path(facts: &ContextFacts) -> FocusPath {
    let mut path = workspace_path(facts);
    let mut editor = Scope::new("editor");
    if let Some(extension) = facts.extension.as_deref() {
        editor = editor.with("extension", &extension.to_ascii_lowercase());
    }
    path.push(editor);
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn blank() -> ContextFacts {
        ContextFacts {
            surface: "editor",
            extension: None,
            trust: false,
            highlight_menu: false,
            language_services_menu: false,
            close: false,
            overwrite: false,
            clone: false,
            stash: false,
            confirm: false,
            branch: false,
            palette: false,
            commit: false,
            search: false,
            search_results: false,
            other_input: false,
            terminal: false,
            output_selection: false,
            editor: false,
            menu: false,
            popup: false,
            snippet: false,
            snippet_choice: false,
            signature: false,
            language_peek: false,
            input_mode: None,
            navigate: None,
        }
    }

    fn describe(edit: impl FnOnce(&mut ContextFacts)) -> String {
        let mut facts = blank();
        edit(&mut facts);
        focus_path(&facts).to_string().replace(os_name(), "OS")
    }

    #[test]
    fn the_path_follows_the_focus() {
        assert_eq!(describe(|_| {}), "workspace(os=OS, surface=editor)");
        assert_eq!(
            describe(|f| {
                f.editor = true;
                f.extension = Some("RS".into());
                f.popup = true;
                f.snippet = true;
                f.menu = true;
            }),
            "workspace(os=OS, surface=editor) > editor(extension=rs) > snippet > popup > menu"
        );
        assert_eq!(
            describe(|f| {
                f.search = true;
                f.search_results = true;
            }),
            "workspace(os=OS, surface=editor) > input(field=search_results)"
        );
        assert_eq!(
            describe(|f| {
                f.surface = "markdown";
                f.editor = true;
            }),
            "workspace(os=OS, surface=markdown) > markdown"
        );
    }

    #[test]
    fn a_dialog_is_a_root_of_its_own() {
        assert_eq!(
            describe(|f| {
                f.trust = true;
                f.close = true;
                f.editor = true;
                f.menu = true;
            }),
            "dialog(os=OS, surface=editor) > trust_prompt"
        );
        assert_eq!(
            describe(|f| f.branch = true),
            "dialog(os=OS, surface=editor) > branch_picker"
        );
    }

    #[test]
    fn every_scope_the_path_can_hold_is_in_the_vocabulary() {
        let mut facts = blank();
        facts.editor = true;
        facts.snippet = true;
        facts.snippet_choice = true;
        facts.signature = true;
        facts.language_peek = true;
        facts.popup = true;
        facts.menu = true;
        for scope in focus_path(&facts).scopes() {
            assert!(VOCABULARY.knows_scope(&scope.name), "{}", scope.name);
        }
        for scope in ["input", "terminal", "output", "markdown", "diff", "preview"] {
            assert!(VOCABULARY.knows_scope(scope));
        }
        assert!(VOCABULARY.knows_name("input.field"));
        assert!(VOCABULARY.knows_name("os"));
        assert!(!VOCABULARY.knows_name("input.nope"));
        assert!(!VOCABULARY.knows_name("nope"));
    }

    #[test]
    fn a_rule_in_the_input_mode_scope_applies_only_while_an_extension_announces_that_mode() {
        use crate::features::keys::load::{base_layer, load_contributed};
        use crate::features::keys::rules::{Env, Keymap};
        let source = r#"{ "rules": [ { "scope": "input_mode",
            "when": "input_mode.name == 'normal'",
            "bind": { "h": { "do": "extension.key", "with": "example.tools.mode" } } } ] }"#;
        let loaded = load_contributed(source, "example.tools.keys", "Keys", &VOCABULARY).unwrap();
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let keymap = Keymap::new(vec![base_layer(), loaded.layer]);
        let key = crate::features::keys::chord::Keystroke::parse_sequence("h").unwrap();
        let switches = Switches::new();
        let resolve = |mode: Option<(&str, &str)>| {
            let mut facts = blank();
            facts.editor = true;
            facts.input_mode = mode.map(|(a, b)| (a.to_owned(), b.to_owned()));
            let path = focus_path(&facts);
            keymap
                .resolve(
                    &key,
                    &Env {
                        path: &path,
                        switches: &switches,
                    },
                )
                .candidates
                .len()
        };
        assert_eq!(resolve(None), 0);
        assert_eq!(resolve(Some(("example.tools", "insert"))), 0);
        assert_eq!(resolve(Some(("example.tools", "normal"))), 1);
    }
}
