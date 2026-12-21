//! Projects application facts into the focus path the key engine reads.
use crate::app::state::{AppState, MainSurface};
use crate::features::keys::focus_path::{
    ContextFacts, editor_path, focus_path, switches, workspace_path,
};
use crate::features::keys::rules::{Env, Switches};
use crate::features::keys::scope::FocusPath;

/// Where the keyboard is, and which switches are on: what one key press is
/// resolved against.
#[derive(Clone, Debug)]
pub struct Focus {
    pub path: FocusPath,
    pub switches: Switches,
}

impl Focus {
    pub fn env(&self) -> Env<'_> {
        Env {
            path: &self.path,
            switches: &self.switches,
        }
    }

    /// The scope the keyboard is in, the innermost one on the path.
    pub fn innermost(&self) -> Option<&str> {
        self.path.scopes().last().map(|scope| scope.name.as_str())
    }

    /// Whether the focus is inside `scope`.
    pub fn has(&self, scope: &str) -> bool {
        self.path.depth_of(scope).is_some()
    }
}

fn surface_name(surface: MainSurface) -> &'static str {
    match surface {
        MainSurface::Editor => "editor",
        MainSurface::Markdown => "markdown",
        MainSurface::Image => "image",
        MainSurface::FilePreview => "preview",
        MainSurface::Diff => "diff",
        MainSurface::Settings => "settings",
        MainSurface::Keymap => "keymap",
        MainSurface::Extensions => "extensions",
        MainSurface::WorkspaceHome => "home",
        MainSurface::Welcome => "welcome",
        MainSurface::Empty => "empty",
    }
}

pub fn facts(app: &AppState) -> ContextFacts {
    ContextFacts {
        surface: surface_name(app.main_surface()),
        extension: app
            .workspace
            .active_path()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(str::to_owned),
        vim_mode: app.editor.vim.mode().context_name(),
        trust: super::trust_prompt::question(app).is_some(),
        highlight_menu: app.highlight_menu.visible,
        language_services_menu: app.language_services_menu.visible,
        close: app.editor.close_request.is_some(),
        overwrite: super::overwrite_prompt::question(app).is_some(),
        clone: app.git.ui.clone_visible,
        stash: app.git.ui.stash_switch.is_some(),
        confirm: app.git.ui.confirm.is_some(),
        branch: app.git.ui.branch_picker.is_some(),
        palette: app.palette.visible,
        commit: app.git.ui.commit_input.focused,
        search: app.drawer.visible
            && app.drawer.search_open
            && (app.search.ui.query.focused
                || app.search.ui.include.focused
                || app.search.ui.exclude.focused
                || app.search.ui.replace.focused
                || app.search.ui.results_focused),
        search_results: app.search.ui.results_focused,
        // The find boxes over the editor and a terminal take Escape themselves, so the
        // workspace's Escape binding must not see it first.
        other_input: app.explorer.ui.create_input.focused
            || (app.editor.find.open
                && (app.editor.find.query.focused || app.editor.find.replace.focused))
            || app
                .terminal
                .ui
                .terminal_search
                .as_ref()
                .is_some_and(|bar| bar.input.focused)
            || (app.keymap_ui.search.focused && app.main_surface() == MainSurface::Keymap)
            || (app.extensions_ui.search.focused && app.main_surface() == MainSurface::Extensions),
        terminal: app.terminal.ui.terminal_focused,
        output_selection: crate::app::log_panel::has_selection(app),
        editor: app.editor.focused
            && matches!(
                app.main_surface(),
                MainSurface::Editor | MainSurface::Markdown | MainSurface::Diff
            ),
        vim_active: crate::app::editor_vim::is_active(app),
        popup: app
            .editor
            .language
            .popup
            .as_ref()
            .is_some_and(|p| p.panel_focused)
            || crate::app::language_ui::completion_visible(app)
            || crate::app::language_ui::snippet_session::choice_visible(app),
        snippet: app.editor.language.snippet.is_some(),
        snippet_choice: crate::app::language_ui::snippet_session::has_choices(app),
        signature: crate::app::language_ui::signature::can_step(app),
        language_peek: app.editor.language.peek.is_some(),
        input_mode: app.extension_input.mode.clone(),
        menu: app.editor.menu.is_some()
            || app.explorer.ui.menu.is_some()
            || app.editor.tabs.tab_context_menu.is_some()
            || app.terminal.ui.terminal_tab_context_menu.is_some()
            || app.git.ui.menu.is_some(),
    }
}

/// Where the keyboard is now.
pub fn focus(app: &AppState) -> Focus {
    let facts = facts(app);
    Focus {
        path: focus_path(&facts),
        switches: switches(&facts),
    }
}

/// The workspace alone, for the shortcut shown beside a command that works anywhere.
pub fn workspace_focus(app: &AppState) -> Focus {
    let facts = facts(app);
    Focus {
        path: workspace_path(&facts),
        switches: switches(&facts),
    }
}

/// The workspace and the editor in it, for the shortcut shown beside an editing command.
pub fn editor_focus(app: &AppState) -> Focus {
    let facts = facts(app);
    Focus {
        path: editor_path(&facts),
        switches: switches(&facts),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use lgui::core::{KeyModifiers, KeyState, KeyboardEvent, LogicalKey, NamedKey};

    use super::*;
    use crate::app::state::{CloseContinuation, CloseRequest};
    use crate::features::keys::actions::Action;
    use crate::features::keys::active::builtin;
    use crate::features::keys::rules::Keymap;
    use crate::features::keys::session::dispatch;

    fn keymap() -> &'static Keymap {
        static KEYMAP: OnceLock<Keymap> = OnceLock::new();
        KEYMAP.get_or_init(builtin)
    }

    fn secondary() -> KeyModifiers {
        if cfg!(target_os = "macos") {
            KeyModifiers::META
        } else {
            KeyModifiers::CONTROL
        }
    }

    fn event(key: LogicalKey, modifiers: KeyModifiers) -> KeyboardEvent {
        KeyboardEvent {
            state: KeyState::Down,
            key,
            modifiers,
            ..Default::default()
        }
    }

    fn character(value: &str, modifiers: KeyModifiers) -> KeyboardEvent {
        event(LogicalKey::Character(value.into()), modifiers)
    }

    fn named(key: NamedKey, modifiers: KeyModifiers) -> KeyboardEvent {
        event(LogicalKey::Named(key), modifiers)
    }

    /// The first action the built-in keymap runs for `event` in `app`.
    fn action(app: &AppState, event: KeyboardEvent) -> Option<Action> {
        let keystroke = crate::ui::keymap_events::from_event(&event).unwrap();
        let focus = focus(app);
        dispatch(keymap(), &focus.env(), Vec::new(), keystroke)
            .candidates
            .first()
            .map(|candidate| candidate.action)
    }

    fn scopes(app: &AppState) -> Vec<String> {
        focus(app)
            .path
            .scopes()
            .iter()
            .map(|scope| scope.name.clone())
            .collect()
    }

    fn editor_app() -> AppState {
        let mut app = AppState::new();
        app.workspace
            .open_path("main.rs".into(), "fn main() {}".into());
        app.editor.focused = true;
        app
    }

    #[test]
    fn paths_follow_focus_and_modals() {
        let app = editor_app();
        assert_eq!(scopes(&app), ["workspace", "editor"]);
        let focus = focus(&app);
        assert_eq!(focus.path.lookup("editor.extension"), Some("rs"));
        assert_eq!(focus.path.lookup("surface"), Some("editor"));

        let mut terminal = editor_app();
        terminal.editor.focused = false;
        terminal.terminal.ui.terminal_focused = true;
        terminal.editor.menu = Some((0.0, 0.0));
        assert_eq!(scopes(&terminal), ["workspace", "terminal", "menu"]);

        let mut dialog = editor_app();
        dialog.git.ui.clone_visible = true;
        assert_eq!(scopes(&dialog), ["dialog", "clone_repository"]);
    }

    #[test]
    fn branch_picker_owns_navigation_and_leaves_typing_to_its_filter() {
        let mut app = editor_app();
        app.git.ui.branch_picker = Some(crate::ui::git::branch_picker::BranchPicker {
            repository: "repo".into(),
            repository_name: "repo".into(),
            anchor_x: 0.0,
            listing: crate::features::git::actions::BranchListing::Loading,
            collapsed_worktrees: Default::default(),
            selected: 0,
            scroll: 0.0,
            query: String::new(),
            sequence: 1,
            restore_terminal: false,
            non_primary_press: false,
        });
        assert_eq!(scopes(&app), ["dialog", "branch_picker"]);
        let none = KeyModifiers::empty();
        for (key, expected) in [
            (NamedKey::ArrowUp, Action::MenuSelectPrevious),
            (NamedKey::ArrowDown, Action::MenuSelectNext),
            (NamedKey::Enter, Action::MenuConfirm),
            (NamedKey::Escape, Action::MenuCancel),
        ] {
            assert_eq!(action(&app, named(key, none)), Some(expected), "{key:?}");
        }
        assert_eq!(action(&app, character("a", none)), None);
        assert_eq!(action(&app, character("w", secondary())), None);
    }

    #[test]
    fn command_palette_opens_from_the_workspace_and_owns_navigation() {
        let mut app = editor_app();
        let none = KeyModifiers::empty();
        assert_eq!(
            action(&app, character("P", secondary() | KeyModifiers::SHIFT)),
            Some(Action::OpenCommandPalette)
        );
        app.palette.visible = true;
        assert_eq!(scopes(&app), ["dialog", "command_palette"]);
        for (key, expected) in [
            (NamedKey::ArrowUp, Action::MenuSelectPrevious),
            (NamedKey::ArrowDown, Action::MenuSelectNext),
            (NamedKey::Enter, Action::MenuConfirm),
            (NamedKey::Tab, Action::MenuConfirmTab),
            (NamedKey::Escape, Action::MenuCancel),
        ] {
            assert_eq!(action(&app, named(key, none)), Some(expected), "{key:?}");
        }
        assert_eq!(action(&app, character("a", none)), None);
    }

    #[test]
    fn workspace_shortcuts_match_the_previous_hardcoded_keymap() {
        let app = AppState::new();
        let s = secondary();
        let cases = [
            (character("b", s), Action::ToggleDrawer),
            (
                character("G", s | KeyModifiers::SHIFT),
                Action::ToggleSourceControl,
            ),
            (character("`", s), Action::ToggleTerminal),
            (character("w", s), Action::CloseActiveItem),
            (character(",", s), Action::OpenSettings),
            (character("1", s), Action::ActivateItem(0)),
            (character("8", s), Action::ActivateItem(7)),
            (character("9", s), Action::ActivateLastItem),
            (
                named(NamedKey::Tab, KeyModifiers::CONTROL),
                Action::ActivateNextItem,
            ),
            (
                named(NamedKey::Tab, KeyModifiers::CONTROL | KeyModifiers::SHIFT),
                Action::ActivatePrevItem,
            ),
            (
                named(NamedKey::Escape, KeyModifiers::empty()),
                Action::CloseOverlay,
            ),
        ];
        for (event, expected) in cases {
            assert_eq!(
                action(&app, event.clone()),
                Some(expected),
                "{:?}",
                event.key
            );
        }
        // Ctrl+P stays unbound.
        assert_eq!(action(&app, character("p", s)), None);
    }

    #[test]
    fn workspace_search_keys_use_input_scope_and_do_not_reach_editor() {
        let mut app = editor_app();
        assert_eq!(
            action(&app, character("F", secondary() | KeyModifiers::SHIFT)),
            Some(Action::OpenSearch)
        );
        app.apply(Action::OpenSearch);
        app.search.ui.query.focused = true;
        assert_eq!(
            action(&app, named(NamedKey::ArrowDown, KeyModifiers::empty())),
            Some(Action::SearchNext)
        );
        assert_eq!(
            action(&app, named(NamedKey::Escape, KeyModifiers::empty())),
            Some(Action::SearchCancel)
        );
        assert_eq!(action(&app, character("a", secondary())), None);
        app.search.ui.query.focused = false;
        app.search.ui.results_focused = true;
        assert_eq!(
            action(&app, named(NamedKey::ArrowUp, KeyModifiers::empty())),
            Some(Action::SearchPrevious)
        );
        assert_eq!(
            action(&app, named(NamedKey::Enter, KeyModifiers::empty())),
            Some(Action::SearchOpen)
        );
    }

    #[test]
    fn a_focused_changes_view_binds_copy_select_all_and_clear() {
        let mut app = AppState::new();
        app.workspace
            .open_diff(crate::features::git::diff_selection_tests::overview());
        assert_eq!(app.main_surface(), MainSurface::Diff);
        // Without focus the shortcuts belong to whatever has it.
        assert_eq!(action(&app, character("c", secondary())), None);
        app.editor.focused = true;
        assert_eq!(
            action(&app, character("c", secondary())),
            Some(Action::Copy)
        );
        assert_eq!(
            action(&app, character("a", secondary())),
            Some(Action::SelectAll)
        );
        assert_eq!(
            action(&app, named(NamedKey::Escape, KeyModifiers::empty())),
            Some(Action::Cancel)
        );
        // Editing commands stay out of a read-only diff.
        assert_eq!(action(&app, character("x", secondary())), None);
    }

    #[test]
    fn editor_shortcuts_match_the_previous_command_table() {
        let app = editor_app();
        let s = secondary();
        let none = KeyModifiers::empty();
        let shift = KeyModifiers::SHIFT;
        let cases = [
            (character("s", s), Action::Save),
            (character("z", s), Action::Undo),
            (character("Z", s | shift), Action::Redo),
            (character("y", s), Action::Redo),
            (character("a", s), Action::SelectAll),
            (character("c", s), Action::Copy),
            (character("x", s), Action::Cut),
            (character("v", s), Action::Paste),
            (named(NamedKey::ArrowLeft, none), Action::MoveLeft),
            (
                named(NamedKey::ArrowLeft, s),
                Action::MoveToPreviousWordStart,
            ),
            (
                named(NamedKey::ArrowRight, s | shift),
                Action::SelectToNextWordEnd,
            ),
            (named(NamedKey::Home, s | shift), Action::SelectToBeginning),
            (named(NamedKey::PageDown, shift), Action::SelectPageDown),
            (
                named(NamedKey::Backspace, s),
                Action::DeleteToPreviousWordStart,
            ),
            (named(NamedKey::Delete, none), Action::Delete),
            (named(NamedKey::Enter, none), Action::Newline),
            (named(NamedKey::Tab, none), Action::Tab),
            (named(NamedKey::Tab, shift), Action::Backtab),
            (named(NamedKey::Escape, none), Action::Cancel),
        ];
        for (event, expected) in cases {
            assert_eq!(
                action(&app, event.clone()),
                Some(expected),
                "{:?}",
                event.key
            );
        }
        // Workspace bindings still apply from inside the editor.
        assert_eq!(action(&app, character("b", s)), Some(Action::ToggleDrawer));
        // Ctrl+Up has no binding and reaches the editor as an unbound key.
        assert_eq!(action(&app, named(NamedKey::ArrowUp, s)), None);
    }

    #[test]
    fn font_size_shortcuts_target_the_focused_editor_or_terminal() {
        for terminal in [false, true] {
            let mut app = editor_app();
            app.terminal.ui.terminal_focused = terminal;
            app.editor.focused = !terminal;
            let s = secondary();
            for (event, expected, size) in [
                (character("=", s), Action::IncreaseFontSize, 13),
                (
                    character("+", s | KeyModifiers::SHIFT),
                    Action::IncreaseFontSize,
                    14,
                ),
                (character("-", s), Action::DecreaseFontSize, 13),
                (character("0", s), Action::ResetFontSize, 12),
            ] {
                let resolved = action(&app, event);
                assert_eq!(resolved, Some(expected));
                app.apply(resolved.unwrap());
                let prefs = app.preferences.values();
                assert_eq!(prefs.editor_font.size, if terminal { 12 } else { size });
                assert_eq!(prefs.terminal_font.size, if terminal { size } else { 12 });
                assert_eq!(prefs.ui_scale, None);
            }
        }
    }

    #[test]
    fn a_file_preview_is_not_an_editor_so_the_editors_shortcuts_do_not_reach_for_it() {
        use crate::app::workspace::{OpenMode, PreparedTextFile};
        use crate::domain::document::DiskState;
        use crate::domain::preview::Owner;
        let path = std::path::PathBuf::from("table.csv");
        let mut app = AppState::new();
        app.workspace.open_prepared_text(
            PreparedTextFile::with_disk_state(path, String::new(), DiskState::from_contents(""))
                .with_preview(
                    None,
                    Owner {
                        id: "example.table".into(),
                        digest: "digest".into(),
                    },
                ),
            OpenMode::Permanent,
        );
        app.editor.focused = true;
        assert_eq!(
            app.main_surface(),
            crate::app::state::MainSurface::FilePreview
        );
        let s = secondary();
        // Copy, select all, cut and paste are the preview's own to handle.
        for key in ["c", "a", "x", "v", "z"] {
            assert_eq!(action(&app, character(key, s)), None, "{key}");
        }
        // The application's own shortcuts still work.
        assert_eq!(action(&app, character("b", s)), Some(Action::ToggleDrawer));
    }

    #[test]
    fn font_size_shortcuts_reach_the_markdown_preview() {
        let mut app = AppState::new();
        app.workspace.open_path("a.md".into(), "# Title\n".into());
        let view = app.workspace.active().unwrap();
        app.workspace
            .set_presentation(view, crate::domain::view::Presentation::Markdown);
        app.editor.focused = true;
        let s = secondary();
        assert_eq!(
            action(&app, character("=", s)),
            Some(Action::IncreaseFontSize)
        );
        assert_eq!(
            action(&app, character("-", s)),
            Some(Action::DecreaseFontSize)
        );
        assert_eq!(action(&app, character("0", s)), Some(Action::ResetFontSize));
    }

    #[test]
    fn terminal_keeps_shell_keys_and_clipboard_conventions() {
        let mut app = AppState::new();
        app.terminal.ui.terminal_focused = true;
        let ctrl = KeyModifiers::CONTROL;
        assert_eq!(
            action(&app, character("c", ctrl)),
            Some(Action::TerminalCopyOrInterrupt)
        );
        assert_eq!(
            action(&app, character("C", ctrl | KeyModifiers::SHIFT)),
            Some(Action::TerminalCopy)
        );
        assert_eq!(
            action(&app, character("v", ctrl)),
            Some(Action::TerminalPaste)
        );
        assert_eq!(
            action(&app, named(NamedKey::Insert, KeyModifiers::SHIFT)),
            Some(Action::TerminalPaste)
        );
        assert_eq!(action(&app, character("d", ctrl)), None);
        if !cfg!(target_os = "macos") {
            assert_eq!(
                action(&app, character("f", ctrl)),
                Some(Action::TerminalFind)
            );
        }
        assert_eq!(
            action(&app, named(NamedKey::Escape, KeyModifiers::empty())),
            None
        );
        assert_eq!(action(&app, named(NamedKey::Tab, ctrl)), None);
        if !cfg!(target_os = "macos") {
            assert_eq!(action(&app, character("w", ctrl)), None);
            assert_eq!(
                action(&app, character("b", ctrl)),
                Some(Action::ToggleDrawer)
            );
            // Ctrl+K is the shell's kill-line, not the start of a sequence.
            let keystroke = crate::features::keys::chord::Keystroke::parse("ctrl+k").unwrap();
            let focus = focus(&app);
            assert!(dispatch(keymap(), &focus.env(), Vec::new(), keystroke).is_unclaimed());
        }
    }

    #[test]
    fn inputs_and_dialogs_own_their_keys() {
        let mut input = AppState::new();
        input.git.ui.commit_input.focused = true;
        assert_eq!(
            action(&input, named(NamedKey::Enter, KeyModifiers::empty())),
            None
        );
        assert_eq!(
            action(&input, named(NamedKey::Enter, secondary())),
            Some(Action::GitCommit)
        );
        assert_eq!(
            action(&input, named(NamedKey::Escape, KeyModifiers::empty())),
            None
        );

        let mut closing = editor_app();
        closing.editor.close_request = Some(CloseRequest {
            targets: Vec::new(),
            continuation: CloseContinuation::CloseTabs,
        });
        assert_eq!(
            action(&closing, named(NamedKey::Enter, KeyModifiers::empty())),
            Some(Action::DialogConfirm)
        );
        assert_eq!(
            action(&closing, character("d", secondary())),
            Some(Action::DialogSecondary)
        );
        // Modal: workspace shortcuts do not reach through the dialog.
        assert_eq!(action(&closing, character("b", secondary())), None);
    }

    #[test]
    fn sequences_open_the_keymap_page() {
        use crate::features::keys::chord::Keystroke;
        let app = AppState::new();
        let focus = focus(&app);
        let first = dispatch(
            keymap(),
            &focus.env(),
            Vec::new(),
            Keystroke::parse("mod+k").unwrap(),
        );
        assert!(!first.pending.is_empty());
        let second = dispatch(
            keymap(),
            &focus.env(),
            first.pending,
            Keystroke::parse("mod+s").unwrap(),
        );
        assert_eq!(
            second
                .candidates
                .iter()
                .map(|candidate| candidate.action)
                .collect::<Vec<_>>(),
            [Action::OpenKeymap]
        );
    }
}

#[cfg(test)]
mod vim_tests {
    use super::*;
    use crate::features::keys::actions::Action;
    use crate::features::keys::chord::Keystroke;
    use crate::features::keys::focus_path::VOCABULARY;
    use crate::features::keys::load::{Origin, base_layer, load, vim_layer};
    use crate::features::keys::rules::Keymap;
    use crate::features::keys::session::dispatch;

    fn vim_app() -> AppState {
        let mut app = AppState::new();
        app.workspace
            .open_path("main.rs".into(), "fn main() {}".into());
        app.editor.focused = true;
        app.editor.vim.options.enabled = true;
        crate::app::editor_vim::sync_view(&mut app);
        app
    }

    fn ks(source: &str) -> Keystroke {
        Keystroke::parse(source).unwrap()
    }

    #[test]
    fn vim_takes_conflicting_keys_and_leaves_application_shortcuts() {
        let app = vim_app();
        let focus = focus(&app);
        let names: Vec<&str> = focus
            .path
            .scopes()
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(names, ["workspace", "editor", "vim"]);
        assert_eq!(focus.path.lookup("vim.mode"), Some("normal"));
        let keymap = Keymap::new(vec![base_layer(), vim_layer()]);
        for key in ["escape", "ctrl+v", "ctrl+r", "ctrl+d", "left", "enter", "j"] {
            let result = dispatch(&keymap, &focus.env(), Vec::new(), ks(key));
            assert!(result.is_unclaimed(), "{key} goes to Vim");
        }
        let save = dispatch(&keymap, &focus.env(), Vec::new(), ks("mod+s"));
        assert_eq!(
            save.candidates.first().map(|c| c.action),
            Some(Action::Save)
        );
    }

    #[test]
    fn user_mappings_are_key_sequences_in_vim_scopes() {
        let mut app = vim_app();
        let user = load(
            r#"{ "rules": [{ "scope": "vim", "when": "vim.mode == insert",
                "bind": { "j k": { "do": "vim.keys", "with": "<Esc>" } } }] }"#,
            Origin::User,
            &VOCABULARY,
        )
        .unwrap();
        assert!(user.problems.is_empty(), "{:?}", user.problems);
        let keymap = Keymap::new(vec![base_layer(), vim_layer(), user.layer]);
        let normal = focus(&app);
        assert!(dispatch(&keymap, &normal.env(), Vec::new(), ks("j")).is_unclaimed());

        let mut editor = app.workspace.active_editor_mut().unwrap();
        let mut host = NoHost;
        app.editor.vim.handle_key(
            &mut editor,
            loog_editor_core::vim::Key::Char('i'),
            &mut host,
        );
        drop(editor);
        let insert = focus(&app);
        let first = dispatch(&keymap, &insert.env(), Vec::new(), ks("j"));
        assert_eq!(first.pending, [ks("j")]);
        let second = dispatch(&keymap, &insert.env(), first.pending, ks("k"));
        let Some(Action::VimKeys(keys)) = second.candidates.first().map(|c| c.action) else {
            panic!("jk maps to vim.keys");
        };
        assert_eq!(keys.keys(), "<Esc>");
        // Another key after `j` types the `j` and then itself.
        let first = dispatch(&keymap, &insert.env(), Vec::new(), ks("j"));
        let other = dispatch(&keymap, &insert.env(), first.pending, ks("x"));
        assert_eq!(other.replays.len(), 1);
        assert!(other.replays[0].candidates.is_empty() && other.is_unclaimed());
    }

    struct NoHost;

    impl loog_editor_core::vim::Clipboard for NoHost {
        fn read(&mut self) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn write(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
    }

    impl loog_editor_core::vim::Host for NoHost {
        fn page_lines(&self) -> usize {
            10
        }
        fn visible_lines(&self) -> std::ops::Range<usize> {
            0..10
        }
        fn request(&mut self, _: loog_editor_core::vim::Request) {}
    }
}
