//! Connects the keymap to the application: resolves key events into actions,
//! performs them, and keeps the user keymap loaded.
//!
//! All bound keys are resolved in one capture-phase listener at the root, so
//! a binding wins before the focused element sees the key. Keys no binding
//! claims continue to the focused element (editor text input, terminal bytes,
//! text fields) unchanged.
use crate::app::context::AppContext;

use std::sync::Mutex;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;

use lgui::ApplicationHandle;
use lgui::application::ApplicationContext;
use lgui::core::{KeyboardEvent, UiEventKind, UiEventPayload, UiFocusHandle};
use lgui::prelude::{Element, State, UiRect};
use lgui::services::ServicesContextExt;

use crate::app::close_dialog as close_confirmation;
use crate::app::editor_vim as vim_input;
use crate::app::keymap_context::{self, Focus};
use crate::app::state::AppState;
use crate::app::terminal::{self, ClipboardShortcut};
use crate::app::workspace_commands as workspace_actions;
use crate::features::git::GitStoreSnapshot;
use crate::features::keys::actions::Action;
use crate::features::keys::active;
use crate::features::keys::chord::Keystroke;
use crate::features::keys::resolve::Candidate;
use crate::features::keys::rules::Layer;
use crate::features::keys::session::{PENDING_TIMEOUT, Replay};
use crate::infrastructure::config_watcher::{self as config_watcher, ConfigWatcher};
use crate::infrastructure::keymap_filesystem::{self as keymap_file, UserKeymap};
use crate::infrastructure::settings_filesystem::{self as settings_persistence, UserSettings};
use crate::infrastructure::terminal::runtime::TerminalHandle;
use crate::ui::editor::view as editor_view;

/// Everything actions need to act on, captured once per frame.
#[derive(Clone)]
pub struct KeyEnv {
    pub state: AppContext,
    pub git_store: State<GitStoreSnapshot>,
    pub application: ApplicationContext,
    pub editor_focus: UiFocusHandle,
    /// Bounds of the main editor surface, for scrolling and page sizes.
    pub editor_rect: UiRect,
    pub terminal: Option<TerminalEnv>,
}

#[derive(Clone)]
pub struct TerminalEnv {
    pub tabs: crate::app::terminal_binding::TerminalStore,
    pub focus: UiFocusHandle,
    pub controller: Option<TerminalHandle>,
}

/// Install the keymap dispatcher on `root`.
pub fn attach(root: Element, env: KeyEnv) -> Element {
    root.on_event_capture(UiEventKind::KeyDown, move |ctx, payload| {
        if let UiEventPayload::Keyboard { event } = payload
            && handle_key_down(&env, event)
        {
            ctx.prevent_default();
            ctx.stop_propagation();
        }
    })
}

/// Actions that change the font of the focused editor or terminal. A file preview is neither,
/// and draws its own content, so there they are not performed: the key is left to the
/// preview, which receives it as an ordinary key event and may use it for its own zoom.
fn acts_on_editor_font(action: Action) -> bool {
    matches!(
        action,
        Action::IncreaseFontSize | Action::DecreaseFontSize | Action::ResetFontSize
    )
}
/// Resolve one key-down event. Returns whether the keymap consumed it.
pub fn handle_key_down(env: &KeyEnv, event: &KeyboardEvent) -> bool {
    if crate::ui::explorer::confirm::visible(&env.state.get().explorer) {
        // The operation's confirmation field owns Enter/Escape and editing keys.
        return false;
    }
    if env
        .state
        .get()
        .editor
        .editing
        .menu
        .is_some_and(|(view, _)| env.state.get().workspace.active() == Some(view))
    {
        return crate::app::editing::key(&env.state, event);
    }
    if env.state.get().chrome.encoding.is_some() {
        return crate::app::encoding::key(&env.state, event);
    }
    if crate::app::image_preview::key(&env.state, event) {
        return true;
    }
    if event.is_composing {
        return false;
    }
    let Some(keystroke) = crate::ui::keymap_events::from_event(event) else {
        return false;
    };
    // The Keymap page records keystrokes to name a binding; none of them may run.
    if crate::app::keymap_view::record_key(&env.state, &keystroke) {
        return true;
    }
    if filter_key(env, &keystroke) {
        return true;
    }
    let mut composing = false;
    let mut workspace_picker = false;
    let mut focus = None;
    env.state.try_update(|app| {
        workspace_picker = app.terminal.ui.terminal_workspace_picker.is_some();
        composing = app.editor.is_composing()
            || !app.explorer.ui.create_input.preedit.is_empty()
            || !app.git.ui.commit_input.preedit.is_empty()
            || !app.git.ui.branch_picker_input.preedit.is_empty()
            || !app.palette.input.preedit.is_empty()
            || !app.git.ui.tag_input.preedit.is_empty()
            || !app.keymap_ui.search.preedit.is_empty()
            || !app.extensions_ui.search.preedit.is_empty()
            || app.search.composing();
        focus = Some(keymap_context::focus(app));
        false
    });
    // Composition and the workspace picker handle their own input before
    // editor/terminal bindings can consume navigation or confirmation keys.
    if composing || workspace_picker {
        return false;
    }
    let Some(focus) = focus else {
        return false;
    };
    // The keys a rule matches are the pending ones and this one; an extension hook gets them.
    {
        let typed_text = {
            let app = env.state.get();
            let mut parts: Vec<String> = app
                .keymap
                .pending()
                .iter()
                .map(ToString::to_string)
                .collect();
            parts.push(keystroke.to_string());
            parts.join(" ")
        };
        env.state.try_update(|app| {
            app.extension_input.typed = typed_text;
            false
        });
    }
    let keymap = active::current();
    let typed = keystroke.clone();
    let mut step = None;
    env.state.try_update(|app| {
        let before = app.keymap.generation();
        step = Some(app.keymap.feed(&keymap, &focus.env(), keystroke));
        app.keymap.generation() != before
    });
    let Some(step) = step else {
        return false;
    };
    // `LOOG_LOG_KEYS=1 cargo run` traces how each keystroke resolved.
    #[cfg(debug_assertions)]
    if std::env::var_os("LOOG_LOG_KEYS").is_some() {
        eprintln!(
            "[keys] {typed} in {} -> {:?}, pending {:?}, replay {}",
            focus.path,
            step.candidates
                .iter()
                .map(|candidate| keymap.describe(candidate))
                .collect::<Vec<_>>(),
            step.pending
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            step.replays.len(),
        );
    }
    for replay in step.replays {
        run_replay(env, &focus, replay);
    }
    !step.pending.is_empty()
        || run_candidates(env, &step.candidates)
        || vim_key(env, &focus, &typed)
}

/// A list with a filter of its own (references, symbols) takes the typed
/// characters and Backspace before any binding. This does not depend on the
/// editor holding the keyboard focus or on Vim's mode: Vim's Normal mode would
/// run the characters as commands, and turns text input off, so they would never
/// arrive as text either.
fn filter_key(env: &KeyEnv, keystroke: &Keystroke) -> bool {
    if !crate::app::language_ui::keys::takes_text(&env.state.get()) {
        return false;
    }
    use crate::app::language_ui::field::{Edit, Motion};
    use crate::app::language_ui::keys::{FieldKey, field_key};
    let m = keystroke.modifiers;
    let mac = cfg!(target_os = "macos");
    // The modifier of copy and paste, and the one that moves or deletes by word.
    let command = if mac {
        m.meta && !m.ctrl
    } else {
        m.ctrl && !m.meta
    };
    let by_word = if mac { m.alt } else { m.ctrl };
    let clipboard = env.application.clipboard();
    let send = |key| field_key(&env.state, env.editor_rect, key, clipboard.as_ref());
    let key = keystroke.key.as_str();
    if command && !m.alt && !m.shift {
        match key {
            "a" => return send(FieldKey::Edit(Edit::SelectAll)),
            "c" => return send(FieldKey::Copy),
            "x" => return send(FieldKey::Cut),
            "v" => return send(FieldKey::Paste),
            // The filter has no history; the document's must not be undone from here.
            "z" | "y" => return true,
            _ => {}
        }
    }
    let other = if mac {
        m.ctrl || m.meta
    } else {
        m.alt || m.meta
    };
    let named = matches!(
        key,
        "backspace" | "delete" | "left" | "right" | "home" | "end"
    );
    if named && !other && (by_word || !(m.ctrl || m.alt)) {
        let motion = |plain, word| Edit::Move {
            motion: if by_word { word } else { plain },
            extend: m.shift,
        };
        let edit = match key {
            "backspace" => Edit::Backspace { word: by_word },
            "delete" => Edit::Delete { word: by_word },
            "left" => motion(Motion::Left, Motion::WordLeft),
            "right" => motion(Motion::Right, Motion::WordRight),
            "home" => Edit::Move {
                motion: Motion::Home,
                extend: m.shift,
            },
            _ => Edit::Move {
                motion: Motion::End,
                extend: m.shift,
            },
        };
        return send(FieldKey::Edit(edit));
    }
    if m.ctrl || m.alt || m.meta {
        return false;
    }
    keystroke.text().is_some_and(|text| {
        crate::app::language_ui::keys::type_text(&env.state, &text, env.editor_rect)
    })
}

/// Offer a keystroke no binding claimed to Vim, when it drives the editor.
fn vim_key(env: &KeyEnv, focus: &Focus, keystroke: &Keystroke) -> bool {
    if !focus.has("vim") {
        return false;
    }
    let Some(key) = crate::app::editor_keys::vim_key(keystroke) else {
        return false;
    };
    let clipboard = env.application.clipboard();
    vim_input::handle_key(&env.state, key, env.editor_rect, clipboard.as_ref())
}

/// Resolve a sequence that timed out, if `generation` still identifies it.
pub fn flush_pending(env: &KeyEnv, generation: u64) {
    let keymap = active::current();
    let mut replays = Vec::new();
    let mut focus = None;
    env.state.try_update(|app| {
        let now = keymap_context::focus(app);
        replays = app.keymap.flush(&keymap, &now.switches, Some(generation));
        focus = Some(now);
        !replays.is_empty()
    });
    let Some(focus) = focus else {
        return;
    };
    for replay in replays {
        run_replay(env, &focus, replay);
    }
}

/// Wait out the pending-sequence timeout on a worker thread and flush on the
/// UI thread. Dropping the returned guard (a newer keystroke) cancels it.
pub fn start_pending_timer(env: KeyEnv, generation: u64) -> impl FnOnce() {
    let (stop_sender, stop_receiver) = mpsc::channel::<()>();
    let handle = env.application.try_resource::<ApplicationHandle>();
    let worker = thread::Builder::new()
        .name("loog-key-sequence-timeout".to_owned())
        .spawn(move || {
            if let Err(RecvTimeoutError::Timeout) = stop_receiver.recv_timeout(PENDING_TIMEOUT) {
                match handle {
                    Some(handle) => handle.post(move || flush_pending(&env, generation)),
                    None => flush_pending(&env, generation),
                }
            }
        })
        .ok();
    move || {
        let _ = stop_sender.send(());
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

/// Run bindings in precedence order until one applies: an action that does
/// not apply right now lets the next one try.
fn run_candidates(env: &KeyEnv, candidates: &[Candidate]) -> bool {
    candidates
        .iter()
        .any(|candidate| perform(env, candidate.action))
}

fn run_replay(env: &KeyEnv, focus: &Focus, replay: Replay) {
    if run_candidates(env, &replay.candidates) || vim_key(env, focus, &replay.keystroke) {
        return;
    }
    let Some(text) = replay.keystroke.text() else {
        return;
    };
    match focus.innermost() {
        Some("editor" | "vim") => {
            let rect = env.editor_rect;
            env.state
                .update(move |app| crate::app::editor::insert_text(app, &text, rect));
        }
        Some("terminal") => {
            if let Some(controller) = env
                .terminal
                .as_ref()
                .and_then(|terminal| terminal.controller.as_ref())
                && let Some(terminal) = &env.terminal
            {
                terminal::write(&terminal.tabs, controller.id(), text.as_bytes());
            }
        }
        _ => {}
    }
}

/// Perform one action. Returns `false` when it does not apply right now, so
/// the next binding for the keystroke gets a chance.
pub fn perform(env: &KeyEnv, action: Action) -> bool {
    let done = perform_action(env, action);
    // Closing the palette with a key ends an extension's session; tell it.
    crate::app::palette::flush_ended(&env.state);
    done
}

fn perform_action(env: &KeyEnv, action: Action) -> bool {
    if acts_on_editor_font(action)
        && env.state.get().main_surface() == crate::app::state::MainSurface::FilePreview
    {
        return false;
    }
    if let Some(done) = crate::app::language_ui::keys::perform(env, action) {
        return done;
    }
    if let Some(service) = env.state.services().and_then(|runtime| runtime.markdown()) {
        match service.card_key_action(action, env.application.clipboard().as_ref()) {
            Ok(true) => return true,
            Err(error) => {
                env.state
                    .update(|app| app.show_error(format!("Clipboard: {error}")));
                return true;
            }
            _ => {}
        }
    }
    if crate::app::markdown_view::key_action(&env.state, action, env.application.clipboard()) {
        return true;
    }
    if crate::app::log_panel::key_action(&env.state, action, env.application.clipboard()) {
        return true;
    }
    if crate::app::diff_view::key_action(&env.state, action, env.application.clipboard()) {
        return true;
    }
    match action {
        Action::DismissNotification => crate::app::notifications::dismiss_current(&env.state),
        Action::RunNotification => crate::app::notifications::run_default(&env.state),
        Action::Fold => {
            super::folding::command(
                &env.state,
                super::folding::FoldAction::Fold,
                env.editor_rect,
            );
            true
        }
        Action::Unfold => {
            super::folding::command(
                &env.state,
                super::folding::FoldAction::Unfold,
                env.editor_rect,
            );
            true
        }
        Action::FoldAll => {
            super::folding::command(
                &env.state,
                super::folding::FoldAction::FoldAll,
                env.editor_rect,
            );
            true
        }
        Action::UnfoldAll => {
            super::folding::command(
                &env.state,
                super::folding::FoldAction::UnfoldAll,
                env.editor_rect,
            );
            true
        }
        Action::FoldSelection => {
            super::folding::command(
                &env.state,
                super::folding::FoldAction::FoldSelection,
                env.editor_rect,
            );
            true
        }
        Action::SelectNextOccurrence | Action::AddCursorAbove | Action::AddCursorBelow => {
            env.state.update(|app| {
                super::multicursor::command(
                    app,
                    action == Action::SelectNextOccurrence,
                    action == Action::AddCursorBelow,
                    env.editor_rect,
                )
            });
            true
        }
        Action::ToggleSoftWrap => {
            env.state.update(|app| {
                app.editor.language.rect = Some(env.editor_rect);
                super::editing::toggle_wrap(app);
                super::editor::reveal_cursor(app, env.editor_rect);
            });
            true
        }
        Action::ToggleSource => {
            let Some(view) = env.state.get().workspace.active() else {
                return false;
            };
            // It only applies to a file that has another form to open in.
            if crate::app::file_preview::choice(&env.state, view).is_none() {
                return false;
            }
            crate::app::file_preview::toggle_source(&env.state, view);
            true
        }
        Action::Find | Action::FindReplace | Action::FindNext | Action::FindPrevious => {
            env.state.update(|app| match action {
                Action::FindNext | Action::FindPrevious if app.editor.find.open => {
                    let direction = if action == Action::FindNext { 1 } else { -1 };
                    super::editor_find::step(app, direction, env.editor_rect);
                }
                _ => super::editor_find::open(app, action == Action::FindReplace),
            });
            true
        }
        _ => perform_search(env, action),
    }
}

/// Search, terminal, extension commands and Vim keys.
fn perform_search(env: &KeyEnv, action: Action) -> bool {
    match action {
        Action::SearchToggleCase
        | Action::SearchToggleWord
        | Action::SearchToggleRegex
        | Action::SearchToggleFilters => {
            env.state.update(|app| match action {
                Action::SearchToggleCase => {
                    app.search.ui.case_sensitive = !app.search.ui.case_sensitive
                }
                Action::SearchToggleWord => app.search.ui.whole_word = !app.search.ui.whole_word,
                Action::SearchToggleRegex => app.search.ui.regex = !app.search.ui.regex,
                _ => crate::app::search::toggle_filters(&mut app.search),
            });
            true
        }
        Action::SearchRefresh | Action::SearchCancel => {
            if action == Action::SearchRefresh {
                crate::app::search::refresh(&env.state);
            } else {
                crate::app::search::cancel(&env.state);
            }
            true
        }
        Action::SearchNext | Action::SearchPrevious | Action::SearchOpen => {
            if action != Action::SearchOpen {
                env.state.update(|app| {
                    crate::app::search::move_selection(
                        app,
                        if action == Action::SearchNext { 1 } else { -1 },
                    )
                });
            }
            if let Some(application) = env.application.try_resource::<ApplicationHandle>() {
                crate::app::search::navigate_selected(
                    &env.state,
                    application.as_ref().clone(),
                    env.editor_rect,
                    env.editor_focus.clone(),
                    action == Action::SearchOpen,
                    action == Action::SearchOpen,
                );
            }
            true
        }
        Action::ToggleTerminal => {
            match &env.terminal {
                Some(terminal) => crate::app::terminal::toggle_panel(
                    &env.state,
                    &terminal.tabs,
                    &env.editor_focus,
                    &terminal.focus,
                ),
                None => env.state.update(|app| app.apply(action)),
            }
            true
        }
        Action::ExtensionKey(hook) => {
            let keys = env.state.get().extension_input.typed.clone();
            match env
                .state
                .services()
                .and_then(|runtime| runtime.extensions())
            {
                Some(host) => host.run_hook(&env.state, &hook.id(), &keys),
                None => env
                    .state
                    .update(|app| app.show_error("Extensions are not available")),
            }
            true
        }
        Action::RunExtension(command) => {
            match env
                .state
                .services()
                .and_then(|runtime| runtime.extensions())
            {
                Some(host) => host.run_command(&env.state, &command.id()),
                None => env
                    .state
                    .update(|app| app.show_error("Extensions are not available")),
            }
            true
        }
        Action::VimKeys(keys) => {
            let clipboard = env.application.clipboard();
            vim_input::feed_keys(
                &env.state,
                &keys.keys(),
                env.editor_rect,
                clipboard.as_ref(),
            )
        }
        Action::OpenKeymapFile => {
            open_keymap_file(env);
            true
        }
        Action::OpenVimConfigFile => {
            if crate::app::vimrc::open(&env.state) {
                env.editor_focus.focus();
            }
            true
        }
        _ => perform_extensions(env, action),
    }
}

/// Workspace trust and extension management.
fn perform_extensions(env: &KeyEnv, action: Action) -> bool {
    match action {
        Action::TrustWorkspace => {
            change_trust(env, true);
            true
        }
        Action::RevokeWorkspaceTrust => {
            change_trust(env, false);
            true
        }
        Action::ReloadExtensions => {
            match env
                .state
                .services()
                .and_then(|runtime| runtime.extensions())
            {
                Some(host) => host.reload_all(&env.state),
                None => env
                    .state
                    .update(|app| app.show_error("Extensions are not available")),
            }
            true
        }
        Action::ImportExtension => {
            super::extensions_view::import_package(&env.state);
            true
        }
        Action::FindExtensionForFile => {
            super::extensions_view::find_for_active_file(&env.state);
            true
        }
        Action::InspectHighlight => {
            super::highlight_inspect::inspect_cursor(&env.state);
            true
        }
        Action::ShowQueryProblems => {
            super::highlight_inspect::show_problems(&env.state);
            true
        }
        Action::RetryExtensions | Action::StopExtensions => {
            match env
                .state
                .services()
                .and_then(|runtime| runtime.extensions())
            {
                Some(host) if matches!(action, Action::RetryExtensions) => {
                    host.retry_failed(&env.state)
                }
                Some(host) => host.stop_all(&env.state),
                None => env
                    .state
                    .update(|app| app.show_error("Extensions are not available")),
            }
            true
        }
        Action::ShowExtensions => {
            let report = env
                .state
                .services()
                .and_then(|runtime| runtime.extensions())
                .map(|host| host.report())
                .unwrap_or_else(|| "Extensions are not available".to_owned());
            env.state.update(|app| app.show_toast(report));
            true
        }
        Action::OpenProjectSettingsFile => {
            if open_project_settings(&env.state) {
                env.editor_focus.focus();
            }
            true
        }
        Action::OpenSettingsFile => {
            open_settings_file(env);
            true
        }
        _ => perform_ui(env, action),
    }
}

/// Answers whichever dialog is open; false when none is.
fn perform_dialog(env: &KeyEnv, action: Action) -> bool {
    let (trust_prompt, close_request, overwrite, clone_dialog, stash_switch, git_confirm) =
        read(&env.state, |app| {
            (
                super::trust_prompt::question(app).is_some(),
                app.editor.close_request.is_some(),
                super::overwrite_prompt::question(app).is_some(),
                app.git.ui.clone_visible,
                app.git.ui.stash_switch.is_some(),
                app.git.ui.confirm.is_some(),
            )
        });
    if trust_prompt {
        crate::app::trust_prompt::perform(&env.state, &env.editor_focus, action)
    } else if overwrite {
        crate::app::overwrite_prompt::perform(&env.state, &env.editor_focus, action)
    } else if close_request {
        close_confirmation::perform(
            &env.state,
            &env.editor_focus,
            &env.application.windows(),
            action,
        )
    } else if clone_dialog {
        crate::app::git_view::perform_clone(&env.state, action)
    } else if stash_switch {
        crate::app::git_view::perform_stash_switch(&env.state, &env.git_store, action)
    } else if git_confirm {
        crate::app::git_view::perform_confirm(&env.state, &env.git_store, action)
    } else {
        false
    }
}

/// Saving, the terminal clipboard, dialogs, menus and Git.
fn perform_ui(env: &KeyEnv, action: Action) -> bool {
    match action {
        Action::SaveWithoutExtensions => {
            crate::app::workspace_commands::save_active_document_without_participants(&env.state);
            true
        }
        Action::Save => {
            workspace_actions::save_active_document(&env.state);
            true
        }
        Action::TerminalCopy | Action::TerminalCopyOrInterrupt | Action::TerminalPaste => {
            let Some(controller) = env
                .terminal
                .as_ref()
                .and_then(|terminal| terminal.controller.as_ref())
            else {
                return false;
            };
            let shortcut = match action {
                Action::TerminalCopy => ClipboardShortcut::Copy,
                Action::TerminalCopyOrInterrupt => ClipboardShortcut::CopyOrInterrupt,
                _ => ClipboardShortcut::Paste,
            };
            let clipboard = env.application.clipboard();
            let result = terminal::clipboard(
                &env.terminal.as_ref().unwrap().tabs,
                controller.id(),
                shortcut,
                clipboard.as_ref(),
            );
            terminal::report_clipboard_error(&env.state, result);
            if let Some(handle) = env.application.try_resource::<ApplicationHandle>() {
                handle.request_frame();
            }
            true
        }
        Action::TerminalFind => {
            let Some(controller) = env
                .terminal
                .as_ref()
                .and_then(|terminal| terminal.controller.as_ref())
            else {
                return false;
            };
            let applied = terminal::toggle_search(
                &env.state,
                &env.terminal.as_ref().unwrap().tabs,
                controller.id(),
            );
            if let Some(handle) = env.application.try_resource::<ApplicationHandle>() {
                handle.request_frame();
            }
            applied
        }
        Action::DialogConfirm | Action::DialogCancel | Action::DialogSecondary => {
            perform_dialog(env, action)
        }
        Action::OpenCommandPalette => {
            crate::app::palette::open(&env.state);
            true
        }
        Action::ShowHighlighting => {
            crate::app::highlight_menu::open(&env.state);
            true
        }
        Action::ShowLanguageServices => {
            crate::app::language_services_menu::open(&env.state);
            true
        }
        Action::SelectTheme => {
            crate::app::palette::open_themes(&env.state);
            true
        }
        Action::SelectDisplayLanguage => {
            crate::app::palette::open_languages(&env.state);
            true
        }
        Action::MenuConfirm if crate::app::palette::is_open(env) => {
            crate::app::palette::confirm(env)
        }
        Action::MenuConfirmTab if crate::app::palette::is_open(env) => {
            crate::app::palette::complete(&env.state)
        }
        Action::MenuConfirm => crate::app::git_view::confirm_branch(&env.state, &env.git_store),
        Action::GoToConflict | Action::GoToPreviousConflict => crate::app::git_conflict::go_to(
            &env.state,
            &env.git_store,
            action == Action::GoToConflict,
            env.editor_rect,
        ),
        Action::GitCommit => {
            crate::app::git::commit(&env.state, &env.git_store);
            true
        }
        _ => {
            if let Some(command) = action.editor_command(editor_view::page_lines(env.editor_rect)) {
                crate::app::editor::execute_command(
                    &env.state,
                    command,
                    env.editor_rect,
                    env.application.clipboard(),
                );
            } else {
                // A page that opens takes the keyboard, wherever it was.
                let page = matches!(
                    action,
                    Action::OpenSettings | Action::OpenKeymap | Action::OpenExtensions
                );
                env.state.update(move |app| app.apply(action));
                if page {
                    env.editor_focus.focus();
                }
            }
            true
        }
    }
}

/// Read from the state without cloning all of it.
fn read<R: Default>(state: &AppContext, f: impl FnOnce(&AppState) -> R) -> R {
    let mut out = R::default();
    state.try_update(|app| {
        out = f(app);
        false
    });
    out
}

fn open_keymap_file(env: &KeyEnv) {
    if open_user_keymap(&env.state) {
        env.editor_focus.focus();
    }
}

/// Open `keymap.json` in a tab, creating it from the template first.
pub fn open_user_keymap(state: &AppContext) -> bool {
    match keymap_file::ensure_user_file() {
        Ok(path) => {
            let loader = state.services().and_then(|r| r.file_loader());
            state.update(move |app| {
                crate::app::explorer::open_launch_paths(app, vec![path], loader.as_ref())
            });
            true
        }
        Err(error) => {
            state.update(move |app| app.show_error(format!("Could not open keymap.json: {error}")));
            false
        }
    }
}

// ---- User keymap -------------------------------------------------------------

/// The user's layer from the last file that could be read, kept when a later
/// edit leaves the file unusable.
static USER_LAYER: Mutex<Option<Layer>> = Mutex::new(None);

/// Load `keymap.json` over the built-in layers and install the result. Problems
/// are reported in a toast; a file that cannot be read as a whole keeps the
/// layer of the last good one.
pub fn reload_user_keymap(state: &AppContext) {
    let mut user = USER_LAYER.lock().expect("user keymap lock");
    match keymap_file::load_user() {
        UserKeymap::Missing => *user = None,
        UserKeymap::Loaded(loaded) => {
            if let Some(first) = loaded.problems.first() {
                let message = match loaded.problems.len() {
                    1 => format!("keymap.json: {first}"),
                    count => format!("keymap.json: {first} (and {} more)", count - 1),
                };
                state.update(move |app| app.show_error(message));
            }
            *user = Some(loaded.layer);
        }
        UserKeymap::Invalid(error) => {
            state
                .update(move |app| app.show_error(format!("keymap.json was not applied: {error}")));
        }
    }
    // The vimrc's mappings are above Vim's own bindings, and `keymap.json` above them.
    let mut above = Vec::new();
    above.extend(crate::app::vimrc::layer());
    above.extend(user.clone());
    active::install(above);
    drop(user);
    // A sequence typed under the old keymap means nothing under the new one.
    state.update(|app| app.keymap.clear());
}

/// Reloads the user keymap whenever `keymap.json` changes on disk.
pub fn watch_user_keymap(state: AppContext) -> Option<ConfigWatcher> {
    config_watcher::watch(keymap_file::FILE_NAME, move || reload_user_keymap(&state))
}

// ---- User settings -----------------------------------------------------------

fn open_settings_file(env: &KeyEnv) {
    if open_user_settings(&env.state) {
        env.editor_focus.focus();
    }
}

/// Open `settings.json` in a tab, creating it from the template first.
pub fn open_user_settings(state: &AppContext) -> bool {
    match settings_persistence::ensure_user_file() {
        Ok(path) => {
            let loader = state.services().and_then(|r| r.file_loader());
            state.update(move |app| {
                crate::app::explorer::open_launch_paths(app, vec![path], loader.as_ref())
            });
            true
        }
        Err(error) => {
            state.update(move |app| {
                app.show_error(format!("Could not open settings.json: {error}"))
            });
            false
        }
    }
}

/// The current project's workspace folder: the one
/// holding the active file, otherwise the first.
pub fn project_settings_root(app: &AppState) -> Option<std::path::PathBuf> {
    app.workspace
        .active_path()
        .and_then(|path| app.workspace_folder_of(path))
        .or_else(|| {
            app.explorer
                .model
                .roots()
                .first()
                .map(std::path::PathBuf::as_path)
        })
        .map(std::path::Path::to_path_buf)
}

/// Open the current project's `.loog/settings.json`, creating it first.
pub fn open_project_settings(state: &AppContext) -> bool {
    let app = state.get();
    let active = app
        .workspace
        .active_document()
        .and_then(|id| app.workspace.documents.get(&id));
    let root = active
        .and_then(|document| document.meta.provider_root.clone())
        .or_else(|| {
            (app.explorer.model.roots().is_empty() && app.workspace.active_path().is_none())
                .then(|| {
                    app.explorer
                        .resources
                        .roots
                        .first()
                        .map(|root| root.descriptor.resource.clone())
                })
                .flatten()
        });
    let provided = active.is_some_and(|document| document.meta.resource.environment().is_some());
    drop(app);
    if let Some(root) = root {
        super::resource_project_command::open(state, root);
        return true;
    }
    if provided {
        state.update(|app| {
            app.show_error(
                "Connect this document's resource workspace before opening project settings",
            )
        });
        return false;
    }
    let Some(root) = project_settings_root(&state.get()) else {
        state.update(|app| app.show_error("Open a folder to add project settings."));
        return false;
    };
    match crate::infrastructure::project_settings::ensure(&root) {
        Ok(path) => {
            let loader = state.services().and_then(|r| r.file_loader());
            state.update(move |app| {
                crate::app::explorer::open_launch_paths(app, vec![path], loader.as_ref())
            });
            true
        }
        Err(error) => {
            state.update(move |app| {
                app.show_error(format!("Could not open project settings: {error}"))
            });
            false
        }
    }
}

/// Apply `settings.json` to the running app. Ignored values are reported in
/// a toast; a file that does not parse keeps the current settings.
pub fn reload_user_settings(state: &AppContext) {
    let outcome = match settings_persistence::read() {
        UserSettings::Missing => settings_persistence::LoadOutcome::default(),
        UserSettings::Loaded(outcome) => outcome,
        UserSettings::Invalid(error) => {
            state.update(move |app| {
                app.show_error(format!("settings.json was not applied: {error}"))
            });
            return;
        }
    };
    if let Some(first) = outcome.errors.first() {
        let message = match outcome.errors.len() {
            1 => format!("settings.json: {first}"),
            count => format!("settings.json: {first} (and {} more)", count - 1),
        };
        state.update(move |app| app.show_error(message));
    }
    let settings = outcome.settings;
    state.try_update(move |app| app.apply_settings(settings));
}

/// Reloads settings whenever `settings.json` changes, except for the app's
/// own writes from the Settings page.
pub fn watch_user_settings(state: AppContext) -> Option<ConfigWatcher> {
    config_watcher::watch(settings_persistence::FILE_NAME, move || {
        let own_write = settings_persistence::current_file_is_own_write();
        if !own_write {
            reload_user_settings(&state);
        }
    })
}

// ---- Labels ------------------------------------------------------------------

/// The label of the keys that run `action` from `focus`, if any.
pub fn shortcut_label(action: Action, focus: &Focus) -> Option<String> {
    active::current()
        .shortcut_for(action, &focus.env())
        .map(Keystroke::sequence_label)
}

/// Shortcut label for an editor action, as seen from the focused editor.
pub fn editor_shortcut_label(app: &AppState, action: Action) -> Option<String> {
    shortcut_label(action, &keymap_context::editor_focus(app))
}

/// Trust or stop trusting the folder of the active file (the innermost
/// workspace folder that contains it, else its own directory). Servers that
/// were refused are started again, and declining stops the running ones. A "no"
/// is remembered, like the answer to the trust prompt.
fn change_trust(env: &KeyEnv, trust: bool) {
    let app = env.state.get();
    let Some(path) = app.workspace.active_path().map(|p| p.to_path_buf()) else {
        env.state
            .update(|app| app.show_error("Open a file in the folder first"));
        return;
    };
    let root = app
        .workspace_folder_of(&path)
        .map(|folder| folder.to_path_buf())
        .or_else(|| path.parent().map(|parent| parent.to_path_buf()));
    let Some(root) = root else {
        return;
    };
    crate::app::trust_prompt::decide(&env.state, &root, trust);
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn only_the_font_size_of_the_editor_or_terminal_is_left_to_a_preview() {
        for action in [
            Action::IncreaseFontSize,
            Action::DecreaseFontSize,
            Action::ResetFontSize,
        ] {
            assert!(acts_on_editor_font(action));
        }
        // Everything else keeps working over a preview: the drawer, the palette, the tabs.
        for action in [
            Action::ToggleDrawer,
            Action::OpenCommandPalette,
            Action::CloseActiveItem,
        ] {
            assert!(!acts_on_editor_font(action));
        }
    }
}
