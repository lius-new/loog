//! Every keyboard-reachable command, named the way key files refer to it.
//!
//! An id is `namespace.verb_object`, lowercase with underscores. Ids are public:
//! key files and, later, extensions use them, so an id never changes meaning and
//! renaming one is a breaking change. The set is closed, a Rust enum, so the
//! compiler checks that the application handles every action.

use serde_json::{Value, json};

use loog_editor_core::commands::Command;
use loog_editor_core::normal::Movement;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionMeta {
    pub name: &'static str,
    pub description: &'static str,
    /// Whether the action is written `{ "do": id, "with": argument }`.
    pub takes_argument: bool,
}

macro_rules! actions {
    ($($variant:ident => $name:literal, $description:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Action {
            $($variant,)*
            /// `{ "do": "pane.activate", "with": 0 }`: select a tab by position.
            ActivateItem(usize),
            /// `{ "do": "vim.keys", "with": "<Esc>" }`: send keys to Vim, unmapped.
            VimKeys(VimKeys),
            /// `{ "do": "extension.key", "with": "vendor.name.hook" }`: send the typed keys to an extension.
            ExtensionKey(ExtensionCommand),
            /// `{ "do": "extension.run", "with": "vendor.name.command" }`.
            RunExtension(ExtensionCommand),
        }

        /// Actions that key files may name, in display order.
        pub const ACTIONS: &[ActionMeta] = &[
            $(ActionMeta { name: $name, description: $description, takes_argument: false },)*
            ActionMeta {
                name: "pane.activate",
                description: "Activate the tab at a zero-based position",
                takes_argument: true,
            },
            ActionMeta {
                name: "extension.key",
                description: "Send the typed keys to a hook of an extension",
                takes_argument: true,
            },
            ActionMeta {
                name: "extension.run",
                description: "Run a command contributed by an extension",
                takes_argument: true,
            },
            ActionMeta {
                name: "vim.keys",
                description: "Send keys in Vim notation to Vim (a key mapping)",
                takes_argument: true,
            },
        ];

        fn unit_action(name: &str) -> Option<Action> {
            match name {
                $($name => Some(Action::$variant),)*
                _ => None,
            }
        }

        impl Action {
            /// The id key files use.
            pub fn name(self) -> &'static str {
                match self {
                    $(Action::$variant => $name,)*
                    Action::ActivateItem(_) => "pane.activate",
                    Action::VimKeys(_) => "vim.keys",
                    Action::RunExtension(_) => "extension.run",
                    Action::ExtensionKey(_) => "extension.key",
                }
            }
        }
    };
}

actions! {
    ToggleDrawer => "workspace.toggle_drawer", "Show or hide the Explorer drawer";
    OpenExplorer => "workspace.open_explorer", "Show the Explorer drawer";
    OpenSearch => "workspace.open_search", "Search across workspace files";
    OpenOutline => "workspace.open_outline", "Show the structure of the current file";
    SearchNext => "search.select_next_match", "Preview the next search match";
    SearchPrevious => "search.select_previous_match", "Preview the previous search match";
    SearchOpen => "search.open_match", "Open the selected search match";
    SearchCancel => "search.cancel", "Cancel workspace search";
    SearchRefresh => "search.refresh", "Search the workspace again";
    SearchToggleCase => "search.toggle_case", "Toggle case sensitive search";
    SearchToggleWord => "search.toggle_whole_word", "Toggle whole word search";
    SearchToggleRegex => "search.toggle_regex", "Toggle regular expression search";
    SearchToggleFilters => "search.toggle_filters", "Show or hide search filters";
    OpenSourceControl => "workspace.open_source_control", "Show the Source Control panel";
    ToggleSourceControl => "workspace.toggle_source_control", "Show or hide the Source Control panel";
    ToggleGitPanel => "workspace.toggle_git_panel", "Show or hide commit history in the bottom panel";
    ToggleOutput => "workspace.toggle_output", "Show or hide the Output panel";
    ToggleNotifications => "workspace.toggle_notifications", "Show or hide the notification history";
    NextNotification => "workspace.next_notification", "Show the next notification that needs an answer";
    PreviousNotification => "workspace.previous_notification", "Show the previous notification that needs an answer";
    DismissNotification => "workspace.dismiss_notification", "Dismiss the notification on the attention line";
    RunNotification => "workspace.run_notification_action", "Run the default action of the notification on the attention line";
    ToggleProblemsPanel => "workspace.toggle_problems_panel", "Show or hide the Problems panel";
    ToggleTerminal => "workspace.toggle_terminal", "Show or hide the terminal panel";
    OpenSettings => "workspace.open_settings", "Open the Settings page";
    OpenCommandPalette => "workspace.open_command_palette", "Search and run any command";
    SelectTheme => "workspace.select_theme", "Choose a color theme from a list";
    SelectDisplayLanguage => "workspace.select_display_language", "Choose the display language from a list";
    OpenKeymap => "workspace.open_keymap", "Open the Keymap page";
    OpenKeymapFile => "workspace.open_keymap_file", "Open the user keymap.json";
    OpenVimConfigFile => "workspace.open_vim_config_file", "Open the user vimrc (Vim options and key mappings)";
    OpenExtensions => "workspace.open_extensions", "Open the Extensions page";
    ShowExtensions => "workspace.show_extensions", "Show the state of the installed extensions";
    ReloadExtensions => "workspace.reload_extensions", "Reload the installed extensions from disk";
    ImportExtension => "workspace.import_extension", "Install an extension from a .loogext package";
    ShowHighlighting => "workspace.show_highlighting", "Show which languages are highlighted and which highlighting can be installed";
    ShowLanguageServices => "workspace.show_language_services", "Show the installed language services, restart or stop them, and find ones to install";
    FindExtensionForFile => "workspace.find_extension_for_file", "Find an extension that adds the language of the current file";
    InspectHighlight => "editor.inspect_highlight", "Show how the code at the cursor is coloured and which query rule decides it";
    ShowQueryProblems => "workspace.show_query_problems", "Show custom highlight queries that were left out, and why";
    RetryExtensions => "workspace.retry_extensions", "Start the extensions that failed again";
    StopExtensions => "workspace.stop_extensions", "Stop every running extension and its language servers until they are reloaded";
    TrustWorkspace => "workspace.trust_workspace", "Trust the current folder so language servers and tools may run";
    RevokeWorkspaceTrust => "workspace.revoke_workspace_trust", "Stop trusting the current folder and stop its servers";
    OpenSettingsFile => "workspace.open_settings_file", "Open the user settings.json";
    OpenProjectSettingsFile => "workspace.open_project_settings_file", "Open the project .loog/settings.json";
    IncreaseFontSize => "workspace.increase_font_size", "Increase the focused editor or terminal font size";
    DecreaseFontSize => "workspace.decrease_font_size", "Decrease the focused editor or terminal font size";
    ResetFontSize => "workspace.reset_font_size", "Reset the focused editor or terminal font size";
    CloneRepository => "workspace.clone_repository", "Clone a Git repository";
    CloseOverlay => "workspace.close_overlay", "Close menus and transient overlays";
    ActivatePaneLeft => "workspace.activate_pane_left", "Focus the pane to the left";
    ActivatePaneRight => "workspace.activate_pane_right", "Focus the pane to the right";
    ActivatePaneUp => "workspace.activate_pane_up", "Focus the pane above";
    ActivatePaneDown => "workspace.activate_pane_down", "Focus the pane below";
    ActivateNextPane => "workspace.activate_next_pane", "Focus the next pane";
    ActivatePrevPane => "workspace.activate_prev_pane", "Focus the previous pane";

    ActivateNextItem => "pane.activate_next_item", "Activate the next tab";
    ActivatePrevItem => "pane.activate_prev_item", "Activate the previous tab";
    ActivateLastItem => "pane.activate_last_item", "Activate the last tab";
    CloseActiveItem => "pane.close_active_item", "Close the active tab";
    SplitRight => "pane.split_right", "Split the pane, copying the active tab to the right";
    SplitLeft => "pane.split_left", "Split the pane, copying the active tab to the left";
    SplitUp => "pane.split_up", "Split the pane, copying the active tab above";
    SplitDown => "pane.split_down", "Split the pane, copying the active tab below";
    MoveItemToPaneLeft => "pane.move_item_to_pane_left", "Move the active tab to the pane on the left";
    MoveItemToPaneRight => "pane.move_item_to_pane_right", "Move the active tab to the pane on the right";
    MoveItemToPaneUp => "pane.move_item_to_pane_up", "Move the active tab to the pane above";
    MoveItemToPaneDown => "pane.move_item_to_pane_down", "Move the active tab to the pane below";
    ClosePane => "pane.close_pane", "Close the focused pane and its tabs";

    ToggleSource => "preview.toggle_source", "Open the current file as its text, or as the preview an extension gives it";
    ToggleMarkdown => "markdown.toggle_preview", "Switch the current Markdown view between source and reading";
    MarkdownPreviewToSide => "markdown.open_preview_to_side", "Open or focus the associated Markdown reading view";
    MarkdownOpenSource => "markdown.open_source", "Focus the corresponding source view";
    Save => "editor.save", "Save the active file";
    SaveWithoutExtensions => "editor.save_without_extensions", "Save the active file without the extensions that change files on save";
    Undo => "editor.undo", "Undo";
    Redo => "editor.redo", "Redo";
    SelectAll => "editor.select_all", "Select all text";
    Copy => "editor.copy", "Copy the selection";
    Cut => "editor.cut", "Cut the selection";
    Paste => "editor.paste", "Paste from the clipboard";
    Cancel => "editor.cancel", "Clear the selection or close the editor menu";
    MoveLeft => "editor.move_left", "Move the cursor left";
    MoveRight => "editor.move_right", "Move the cursor right";
    MoveUp => "editor.move_up", "Move the cursor up";
    MoveDown => "editor.move_down", "Move the cursor down";
    SelectLeft => "editor.select_left", "Extend the selection left";
    SelectRight => "editor.select_right", "Extend the selection right";
    SelectUp => "editor.select_up", "Extend the selection up";
    SelectDown => "editor.select_down", "Extend the selection down";
    MoveToPreviousWordStart => "editor.move_to_previous_word_start", "Move to the previous word start";
    MoveToNextWordEnd => "editor.move_to_next_word_end", "Move to the next word end";
    SelectToPreviousWordStart => "editor.select_to_previous_word_start", "Select to the previous word start";
    SelectToNextWordEnd => "editor.select_to_next_word_end", "Select to the next word end";
    MoveToBeginningOfLine => "editor.move_to_beginning_of_line", "Move to the start of the line";
    MoveToEndOfLine => "editor.move_to_end_of_line", "Move to the end of the line";
    SelectToBeginningOfLine => "editor.select_to_beginning_of_line", "Select to the start of the line";
    SelectToEndOfLine => "editor.select_to_end_of_line", "Select to the end of the line";
    MoveToBeginning => "editor.move_to_beginning", "Move to the start of the file";
    MoveToEnd => "editor.move_to_end", "Move to the end of the file";
    SelectToBeginning => "editor.select_to_beginning", "Select to the start of the file";
    SelectToEnd => "editor.select_to_end", "Select to the end of the file";
    MovePageUp => "editor.move_page_up", "Move up one page";
    MovePageDown => "editor.move_page_down", "Move down one page";
    SelectPageUp => "editor.select_page_up", "Select up one page";
    SelectPageDown => "editor.select_page_down", "Select down one page";
    Backspace => "editor.backspace", "Delete the previous character";
    Delete => "editor.delete", "Delete the next character";
    DeleteToPreviousWordStart => "editor.delete_to_previous_word_start", "Delete to the previous word start";
    DeleteToNextWordEnd => "editor.delete_to_next_word_end", "Delete to the next word end";
    Newline => "editor.newline", "Insert a line break";
    Tab => "editor.tab", "Indent";
    Fold => "editor.fold", "Fold code at the caret";
    Unfold => "editor.unfold", "Unfold code at the caret";
    FoldAll => "editor.fold_all", "Fold all code regions";
    UnfoldAll => "editor.unfold_all", "Unfold all code regions";
    FoldSelection => "editor.fold_selection", "Fold the selected lines";
    SelectNextOccurrence => "editor.select_next_occurrence", "Select the next occurrence";
    AddCursorAbove => "editor.add_cursor_above", "Add a cursor on the row above";
    AddCursorBelow => "editor.add_cursor_below", "Add a cursor on the row below";
    ToggleSoftWrap => "editor.toggle_soft_wrap", "Toggle soft wrapping in the current document";
    MoveLineUp => "editor.move_line_up", "Move selected lines up";
    MoveLineDown => "editor.move_line_down", "Move selected lines down";
    DuplicateLineUp => "editor.duplicate_line_up", "Duplicate selected lines above";
    DuplicateLineDown => "editor.duplicate_line_down", "Duplicate selected lines below";
    DeleteLine => "editor.delete_line", "Delete selected lines";
    ToggleComment => "editor.toggle_comment", "Toggle line comments for the current language";
    Backtab => "editor.backtab", "Outdent";
    ShowCompletions => "editor.show_completions", "Show the completion list";
    NextSnippetTabstop => "editor.next_snippet_tabstop", "Move to the next place to fill in a snippet";
    PreviousSnippetTabstop => "editor.previous_snippet_tabstop", "Move to the previous place to fill in a snippet";
    ShowSnippetChoices => "editor.show_snippet_choices", "Choose a value for the current snippet placeholder";
    ShowSignatureHelp => "editor.show_signature_help", "Show the parameters of the call being typed";
    NextSignature => "editor.next_signature", "Show the next signature of the call";
    PreviousSignature => "editor.previous_signature", "Show the previous signature of the call";
    SelectLargerSyntaxNode => "editor.select_larger_syntax_node", "Grow the selection to the enclosing syntax";
    SelectSmallerSyntaxNode => "editor.select_smaller_syntax_node", "Shrink the selection back";
    Rename => "editor.rename", "Rename the symbol at the cursor";
    ToggleCodeActions => "editor.toggle_code_actions", "Show the fixes and refactorings offered here";
    Format => "editor.format", "Format the file";
    FormatSelections => "editor.format_selections", "Format the selection";
    ShowCallHierarchy => "editor.show_call_hierarchy", "List the callers of the function at the cursor";
    ShowOutgoingCalls => "editor.show_outgoing_calls", "List what the function at the cursor calls";
    ShowSupertypes => "editor.show_supertypes", "List the supertypes of the type at the cursor";
    ShowSubtypes => "editor.show_subtypes", "List the subtypes of the type at the cursor";
    ShowCodeLenses => "editor.show_code_lenses", "List the code lenses of the file";
    ToggleProblems => "workspace.toggle_problems", "List the problems of the open files";
    GoToDefinition => "editor.go_to_definition", "Go to the definition of the symbol at the cursor";
    PeekDefinition => "editor.peek_definition", "Preview the definition without leaving this file";
    OpenPeekTarget => "editor.open_peek_target", "Open the previewed definition";
    ClosePeek => "editor.close_peek", "Close the definition preview";
    GoToDeclaration => "editor.go_to_declaration", "Go to the declaration of the symbol at the cursor";
    GoToTypeDefinition => "editor.go_to_type_definition", "Go to the type of the symbol at the cursor";
    GoToImplementation => "editor.go_to_implementation", "Go to the implementations of the symbol at the cursor";
    FindAllReferences => "editor.find_all_references", "List the references to the symbol at the cursor";
    Find => "editor.find", "Find in the current file";
    FindReplace => "editor.replace", "Find and replace in the current file";
    FindNext => "editor.find_next", "Select the next match of the find box";
    FindPrevious => "editor.find_previous", "Select the previous match of the find box";
    ShowHover => "editor.hover", "Show what the language servers say about the symbol at the cursor";
    GoToDiagnostic => "editor.go_to_diagnostic", "Go to the next problem in the file";
    GoToPreviousDiagnostic => "editor.go_to_previous_diagnostic", "Go to the previous problem in the file";
    GoToConflict => "editor.go_to_conflict", "Go to the next merge conflict in the file";
    GoToPreviousConflict => "editor.go_to_previous_conflict", "Go to the previous merge conflict in the file";
    GoBack => "pane.go_back", "Go back to the previous place";
    GoForward => "pane.go_forward", "Go forward to the next place";
    ToggleOutline => "outline.toggle", "Go to a symbol in this file";
    ToggleProjectSymbols => "symbols.toggle", "Go to a symbol in the workspace";

    TerminalCopy => "terminal.copy", "Copy the terminal selection";
    TerminalCopyOrInterrupt => "terminal.copy_or_interrupt", "Copy the selection, or send Ctrl+C without one";
    TerminalPaste => "terminal.paste", "Paste into the terminal";
    TerminalFind => "terminal.find", "Find in the terminal output";

    MenuCancel => "menu.cancel", "Close the open menu";
    MenuSelectNext => "menu.select_next", "Select the next menu item";
    MenuSelectPrevious => "menu.select_previous", "Select the previous menu item";
    MenuConfirm => "menu.confirm", "Choose the selected menu item";
    MenuConfirmTab => "menu.confirm_with_tab", "Choose the selected menu item with the Tab key";
    MenuPageUp => "menu.page_up", "Move the selection up one page";
    MenuPageDown => "menu.page_down", "Move the selection down one page";

    GitCommit => "git.commit", "Commit the staged changes";

    DialogConfirm => "dialog.confirm", "Confirm the open dialog";
    DialogCancel => "dialog.cancel", "Dismiss the open dialog";
    DialogSecondary => "dialog.secondary", "Choose the dialog's secondary option";
}

/// Command id of an `extension.run` binding, interned so `Action` stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionCommand(usize);

fn interned_commands() -> &'static std::sync::Mutex<Vec<String>> {
    static COMMANDS: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> =
        std::sync::OnceLock::new();
    COMMANDS.get_or_init(Default::default)
}

fn intern(table: &std::sync::Mutex<Vec<String>>, text: &str) -> usize {
    let mut table = table.lock().expect("intern table lock");
    if let Some(index) = table.iter().position(|known| known == text) {
        return index;
    }
    table.push(text.to_owned());
    table.len() - 1
}

impl ExtensionCommand {
    pub fn intern(id: &str) -> Self {
        Self(intern(interned_commands(), id))
    }

    pub fn id(self) -> String {
        interned_commands().lock().expect("intern table lock")[self.0].clone()
    }
}

/// Keys of a `vim.keys` binding, interned so `Action` stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VimKeys(usize);

fn interned_keys() -> &'static std::sync::Mutex<Vec<String>> {
    static KEYS: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();
    KEYS.get_or_init(Default::default)
}

impl VimKeys {
    pub fn intern(keys: &str) -> Self {
        Self(intern(interned_keys(), keys))
    }

    pub fn keys(self) -> String {
        interned_keys().lock().expect("intern table lock")[self.0].clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionError(pub String);

impl Action {
    /// An action without an argument, by id.
    pub fn from_name(name: &str) -> Result<Self, ActionError> {
        Self::from_value(&Value::String(name.to_owned()))
    }

    /// Read what a key file gives for an action: `"id"`, or
    /// `{ "do": "id", "with": argument }` for the actions that take one.
    pub fn from_value(value: &Value) -> Result<Self, ActionError> {
        match value {
            Value::String(name) => {
                if ACTIONS
                    .iter()
                    .any(|meta| meta.name == name && meta.takes_argument)
                {
                    return Err(ActionError(format!(
                        "`{name}` needs an argument: {{ \"do\": \"{name}\", \"with\": … }}"
                    )));
                }
                unit_action(name).ok_or_else(|| ActionError(format!("unknown action `{name}`")))
            }
            Value::Object(fields) => {
                if let Some(extra) = fields.keys().find(|key| *key != "do" && *key != "with") {
                    return Err(ActionError(format!(
                        "unknown field `{extra}`; an action has `do` and `with`"
                    )));
                }
                let Some(Value::String(name)) = fields.get("do") else {
                    return Err(ActionError("the action needs a `do` id".to_owned()));
                };
                let argument = fields.get("with");
                match (name.as_str(), argument) {
                    ("pane.activate", Some(argument)) => argument
                        .as_u64()
                        .map(|index| Action::ActivateItem(index as usize))
                        .ok_or_else(|| {
                            ActionError("`pane.activate` needs a non-negative index".to_owned())
                        }),
                    ("extension.key", Some(argument)) => argument
                        .as_str()
                        .filter(|id| {
                            id.split('.').count() >= 3 && !id.contains(char::is_whitespace)
                        })
                        .map(|id| Action::ExtensionKey(ExtensionCommand::intern(id)))
                        .ok_or_else(|| {
                            ActionError(
                                "`extension.key` needs a hook id like \"vendor.name.hook\""
                                    .to_owned(),
                            )
                        }),
                    ("extension.run", Some(argument)) => argument
                        .as_str()
                        .filter(|id| {
                            id.split('.').count() >= 3 && !id.contains(char::is_whitespace)
                        })
                        .map(|id| Action::RunExtension(ExtensionCommand::intern(id)))
                        .ok_or_else(|| {
                            ActionError(
                                "`extension.run` needs a command id like \"vendor.name.command\""
                                    .to_owned(),
                            )
                        }),
                    ("vim.keys", Some(argument)) => argument
                        .as_str()
                        .filter(|keys| !keys.is_empty())
                        .map(|keys| Action::VimKeys(VimKeys::intern(keys)))
                        .ok_or_else(|| {
                            ActionError(
                                "`vim.keys` needs keys in Vim notation, e.g. \"<Esc>\"".to_owned(),
                            )
                        }),
                    ("pane.activate" | "extension.run" | "vim.keys", None) => {
                        Err(ActionError(format!("`{name}` needs a `with` argument")))
                    }
                    (_, Some(_)) if unit_action(name).is_some() => {
                        Err(ActionError(format!("`{name}` does not take an argument")))
                    }
                    (_, None) if unit_action(name).is_some() => Err(ActionError(format!(
                        "write `{name}` as a plain string; only actions with an argument use `do`"
                    ))),
                    _ => Err(ActionError(format!("unknown action `{name}`"))),
                }
            }
            _ => Err(ActionError(
                "expected an action id, or { \"do\": id, \"with\": argument }".to_owned(),
            )),
        }
    }

    /// The key file value that `from_value` reads back as this action.
    pub fn to_value(self) -> Value {
        match self {
            Action::ActivateItem(index) => json!({ "do": self.name(), "with": index }),
            Action::VimKeys(keys) => json!({ "do": self.name(), "with": keys.keys() }),
            Action::RunExtension(command) | Action::ExtensionKey(command) => {
                json!({ "do": self.name(), "with": command.id() })
            }
            _ => Value::String(self.name().to_owned()),
        }
    }

    pub fn namespace(self) -> &'static str {
        self.name().split('.').next().unwrap_or_default()
    }

    /// The editor primitive an `editor.` action performs. `page` is the
    /// number of visible lines, used by page movements.
    pub fn editor_command(self, page: usize) -> Option<Command> {
        use Movement::*;
        Some(match self {
            Action::Undo => Command::Undo,
            Action::Redo => Command::Redo,
            Action::SelectAll => Command::SelectAll,
            Action::Copy => Command::Copy,
            Action::Cut => Command::Cut,
            Action::Paste => Command::Paste,
            Action::Cancel => Command::Escape,
            Action::MoveLeft => Command::Move(Left, false),
            Action::MoveRight => Command::Move(Right, false),
            Action::MoveUp => Command::Move(Up, false),
            Action::MoveDown => Command::Move(Down, false),
            Action::SelectLeft => Command::Move(Left, true),
            Action::SelectRight => Command::Move(Right, true),
            Action::SelectUp => Command::Move(Up, true),
            Action::SelectDown => Command::Move(Down, true),
            Action::MoveToPreviousWordStart => Command::Move(WordLeft, false),
            Action::MoveToNextWordEnd => Command::Move(WordRight, false),
            Action::SelectToPreviousWordStart => Command::Move(WordLeft, true),
            Action::SelectToNextWordEnd => Command::Move(WordRight, true),
            Action::MoveToBeginningOfLine => Command::Move(Home, false),
            Action::MoveToEndOfLine => Command::Move(End, false),
            Action::SelectToBeginningOfLine => Command::Move(Home, true),
            Action::SelectToEndOfLine => Command::Move(End, true),
            Action::MoveToBeginning => Command::Move(Start, false),
            Action::MoveToEnd => Command::Move(Finish, false),
            Action::SelectToBeginning => Command::Move(Start, true),
            Action::SelectToEnd => Command::Move(Finish, true),
            Action::MovePageUp => Command::Move(PageUp(page), false),
            Action::MovePageDown => Command::Move(PageDown(page), false),
            Action::SelectPageUp => Command::Move(PageUp(page), true),
            Action::SelectPageDown => Command::Move(PageDown(page), true),
            Action::Backspace => Command::Delete(false, false),
            Action::Delete => Command::Delete(true, false),
            Action::DeleteToPreviousWordStart => Command::Delete(false, true),
            Action::DeleteToNextWordEnd => Command::Delete(true, true),
            Action::Newline => Command::Enter,
            Action::Tab => Command::Indent(false),
            Action::MoveLineUp => Command::Line(loog_editor_core::normal::LineOperation::MoveUp),
            Action::MoveLineDown => {
                Command::Line(loog_editor_core::normal::LineOperation::MoveDown)
            }
            Action::DuplicateLineUp => {
                Command::Line(loog_editor_core::normal::LineOperation::CopyUp)
            }
            Action::DuplicateLineDown => {
                Command::Line(loog_editor_core::normal::LineOperation::CopyDown)
            }
            Action::DeleteLine => Command::Line(loog_editor_core::normal::LineOperation::Delete),
            Action::ToggleComment => Command::ToggleComment,
            Action::Backtab => Command::Indent(true),
            _ => return None,
        })
    }

    /// The `editor.` action that performs a context-menu command, so menu
    /// labels can show its binding.
    pub fn for_editor_command(command: Command) -> Option<Self> {
        Some(match command {
            Command::Undo => Action::Undo,
            Command::Redo => Action::Redo,
            Command::SelectAll => Action::SelectAll,
            Command::Copy => Action::Copy,
            Command::Cut => Action::Cut,
            Command::Paste => Action::Paste,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn ids_are_well_formed_and_unique() {
        let mut seen = HashSet::new();
        for meta in ACTIONS {
            let (namespace, name) = meta.name.split_once('.').expect("namespace.name");
            for part in [namespace, name] {
                assert!(
                    !part.is_empty()
                        && part
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                        && !part.starts_with('_')
                        && !part.ends_with('_'),
                    "{}",
                    meta.name
                );
            }
            assert!(!meta.description.is_empty(), "{}", meta.name);
            assert!(seen.insert(meta.name), "duplicate id {}", meta.name);
        }
        assert!(ACTIONS.len() > 150);
    }

    #[test]
    fn ids_round_trip_for_every_listed_action() {
        for meta in ACTIONS {
            let value = match meta.name {
                "vim.keys" => json!({ "do": meta.name, "with": "<Esc>" }),
                "extension.run" => json!({ "do": meta.name, "with": "example.tools.uppercase" }),
                "extension.key" => json!({ "do": meta.name, "with": "example.tools.mode" }),
                _ if meta.takes_argument => json!({ "do": meta.name, "with": 0 }),
                _ => json!(meta.name),
            };
            let action = Action::from_value(&value).unwrap();
            assert_eq!(action.name(), meta.name);
            assert_eq!(Action::from_value(&action.to_value()), Ok(action));
        }
    }

    #[test]
    fn arguments_and_mistakes() {
        assert_eq!(
            Action::from_value(&json!({ "do": "pane.activate", "with": 3 })),
            Ok(Action::ActivateItem(3))
        );
        for bad in [
            json!("pane.activate"),
            json!({ "do": "pane.activate" }),
            json!({ "do": "pane.activate", "with": -1 }),
            json!({ "do": "editor.undo", "with": 1 }),
            json!({ "do": "editor.undo" }),
            json!({ "do": "pane.activate", "with": 1, "extra": true }),
            json!("editor.nope"),
            json!("editor::Undo"),
            json!(null),
            json!(42),
            json!(["pane.activate", 1]),
        ] {
            assert!(Action::from_value(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn extension_commands_are_a_typed_reference() {
        let action = Action::from_value(
            &json!({ "do": "extension.run", "with": "example.tools.uppercase" }),
        )
        .unwrap();
        let Action::RunExtension(command) = action else {
            panic!("{action:?}")
        };
        assert_eq!(command.id(), "example.tools.uppercase");
        assert!(
            Action::from_value(&json!({ "do": "extension.run", "with": "uppercase" })).is_err()
        );
        assert!(Action::from_value(&json!({ "do": "extension.run", "with": 3 })).is_err());
    }

    #[test]
    fn an_extension_key_action_names_a_hook() {
        let action =
            Action::from_value(&json!({ "do": "extension.key", "with": "example.tools.mode" }))
                .unwrap();
        let Action::ExtensionKey(hook) = action else {
            panic!("{action:?}")
        };
        assert_eq!(hook.id(), "example.tools.mode");
        assert_eq!(action.name(), "extension.key");
        assert!(Action::from_value(&json!({ "do": "extension.key", "with": "mode" })).is_err());
    }

    #[test]
    fn editor_actions_map_to_commands() {
        assert_eq!(
            Action::SelectPageDown.editor_command(20),
            Some(Command::Move(Movement::PageDown(20), true))
        );
        assert_eq!(
            Action::Backtab.editor_command(1),
            Some(Command::Indent(true))
        );
        assert_eq!(Action::Save.editor_command(1), None);
        assert_eq!(Action::Save.namespace(), "editor");
    }
}
