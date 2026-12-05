//! Explorer view composition: projects the Explorer panel out of the root
//! state, supplies per-frame inputs, and runs the view's semantic commands.
//! Cross-feature effects (editor drags, terminals, clipboard, drawer chrome)
//! stay here so the view never sees the root state.
use crate::app::context::AppContext;

use std::path::Path;

use lgui::application::ApplicationContext;
use lgui::core::UiFocusHandle;
use lgui::prelude::{Element, State, UiRect};
use lgui::services::ServicesContextExt;

use crate::app::state::{FileDragSource, FileDragState};
#[cfg(test)]
use crate::app::terminal_binding::TerminalTabs;
use crate::features::explorer::{ExplorerContextTarget, ExplorerCreateKind, ExplorerTargetKind};
use crate::features::git::{GitStoreSnapshot, PathDecoration};
use crate::ui::components::state_access::StateAccess;
use crate::ui::explorer::commands::{
    Command, Commands, Decoration, EditInput, Frame, GitTone, MenuAction,
};
use crate::ui::explorer::state::ExplorerPanelState;

/// Services the command handler needs besides the root state.
#[derive(Clone)]
pub(crate) struct Services {
    pub application: ApplicationContext,
    pub editor_focus: UiFocusHandle,
    pub terminal_tabs: crate::app::terminal_binding::TerminalStore,
    pub hover: crate::ui::explorer::state::RowHover,
    pub tree_focus: UiFocusHandle,
}

fn projection(state: &AppContext) -> StateAccess<ExplorerPanelState> {
    StateAccess::project(state.model(), |app| &app.explorer, |app| &mut app.explorer)
}

fn commands(state: &AppContext, services: &Services) -> Commands {
    let state = state.clone();
    let services = services.clone();
    Commands::new(move |command| run(&state, &services, command))
}

/// Source-control decoration of a tree row, from the current Git snapshot.
fn decoration(git: &GitStoreSnapshot, path: &Path) -> Decoration {
    Decoration {
        tone: match git.decoration_for_absolute_path(path) {
            Some(PathDecoration::Conflict) => Some(GitTone::Conflict),
            Some(PathDecoration::Deleted) => Some(GitTone::Deleted),
            Some(PathDecoration::Modified) => Some(GitTone::Modified),
            Some(PathDecoration::Created) => Some(GitTone::Added),
            Some(PathDecoration::Ignored) => Some(GitTone::Ignored),
            None => None,
        },
        indicator: git
            .repository_for_path(path)
            .and_then(|repository| repository.state_for_absolute_path(path))
            .map(|state| state.display_kind().indicator())
            .unwrap_or_default(),
    }
}

pub(crate) fn render(
    rect: UiRect,
    state: &AppContext,
    git_store: &State<GitStoreSnapshot>,
    services: &Services,
    input: EditInput,
) -> Element {
    let app = state.get();
    let git = git_store.get();
    let decorate = |path: &Path| decoration(&git, path);
    let frame = Frame {
        active_path: app.workspace.active_path(),
        active_resource: app
            .workspace
            .active_document()
            .and_then(|id| app.workspace.documents.get(&id))
            .map(|doc| &doc.meta.resource),
        resizing: app.drawer.resizing,
        resizable: app.layout.application_layout.is_none(),
        decorate: &decorate,
        hover: &services.hover,
    };
    crate::ui::explorer::view::render(
        rect,
        projection(state),
        &frame,
        commands(state, services),
        input,
        services.tree_focus.clone(),
    )
}

pub(crate) fn render_menu(
    viewport: UiRect,
    position: (f32, f32),
    state: &AppContext,
    services: &Services,
) -> Element {
    let app = state.get();
    crate::ui::explorer::context_menu::render(
        viewport,
        position,
        projection(state),
        app.workspace.active_path(),
        commands(state, services),
    )
}

pub(crate) fn render_confirmation(
    viewport: UiRect,
    state: &AppContext,
    services: &Services,
    input: EditInput,
) -> Element {
    crate::ui::explorer::confirm::render(
        viewport,
        projection(state),
        commands(state, services),
        input,
    )
}

fn run(state: &AppContext, services: &Services, command: Command) {
    use super::explorer;
    match command {
        Command::ResourceRecovery { resource, forget } => {
            resource_recovery(state, resource, forget)
        }
        Command::ResourceMenu { point, target } => state.update(|app| {
            app.editor.tabs.tab_context_menu = None;
            app.explorer.ui.dismiss_menu();
            app.explorer.ui.menu = Some(point);
            app.explorer.ui.resource_menu = Some(target);
        }),
        Command::ResourceAction { action, target } => {
            resource_action(state, services, action, target)
        }
        Command::ResourceDirectory { scope, path, more } => {
            super::resources::directory(state, scope, path, more)
        }
        Command::ResourceFile { scope, file } => {
            super::resources::open(state, scope, file);
            services.editor_focus.focus();
        }
        Command::PressResourceFile { scope, file, point } => {
            press_resource_file(state, scope, file, point)
        }
        Command::ReleaseResourceFile { scope, file, point } => {
            release_resource_file(state, services, scope, file, point)
        }
        Command::SelectDirectory(path) => state.update(move |app| {
            app.explorer.ui.selection.clear();
            app.explorer.ui.selection_anchor = None;
            let editor_path = app
                .workspace
                .active_path()
                .map(std::path::Path::to_path_buf);
            app.explorer.ui.selected_directory =
                Some(crate::ui::explorer::state::SelectedDirectory { path, editor_path });
        }),
        Command::ToggleDirectory(key) => {
            state.update(move |app| explorer::toggle_directory(app, &key));
        }
        Command::OpenMenu { point, target } => open_menu(state, point, target),
        Command::PressFile { path, point } => press_file(state, path, point),
        Command::OpenPinned(path) => {
            let loader = state.services().and_then(|r| r.file_loader());
            state.update(move |app| match app.workspace.file_id_for_path(&path) {
                Some(id) => {
                    app.workspace.activate_document(id);
                    app.workspace.promote_active_preview();
                }
                None => {
                    explorer::open_tree_file(app, path, 2, loader.as_ref());
                }
            });
            services.editor_focus.focus();
        }
        Command::ChooseFolder => {
            explorer::choose_folder(state);
        }
        Command::CloneRepository => state.update(|app| {
            app.git.ui.clone_visible = true;
            app.git.ui.clone_error = None;
        }),
        Command::SubmitEdit => {
            if state.get().explorer.resources.edit.is_some() {
                super::resource_edit::submit(state);
            } else if state.get().explorer.model.create_request().is_some() {
                explorer::finish_create(state);
            } else {
                explorer::finish_rename(state);
            }
        }
        Command::CancelEdit => {
            state.update(|app| app.explorer.resources.edit = None);
            explorer::cancel_edit(state);
        }
        Command::ResizeStart => state.update(|app| app.drawer.resizing = true),
        Command::Resize(width) => state.update(move |app| {
            if app.drawer.resizing {
                app.drawer.width = width;
            }
        }),
        Command::ResizeEnd => state.update(|app| app.drawer.resizing = false),
        Command::Menu { action, target } => run_menu(state, services, action, target),
    }
}

/// Forgets a resource root, or restores its bookmark.
fn resource_recovery(state: &AppContext, resource: loog_workspace_api::ResourceRef, forget: bool) {
    let Some(host) = state.services().and_then(|r| r.extensions()) else {
        return;
    };
    if forget {
        host.forget_resource(&resource);
    } else {
        let bookmark = state
            .get()
            .explorer
            .resources
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.resource == resource)
            .cloned();
        if let Some(bookmark) = bookmark {
            host.restore_resource(bookmark);
        }
    }
}

/// Runs a context-menu action on a provided resource.
fn resource_action(
    state: &AppContext,
    services: &Services,
    action: MenuAction,
    target: crate::features::resource_tree::Target,
) {
    if action == MenuAction::OpenTerminal {
        let root = state
            .get()
            .explorer
            .resources
            .root(target.scope)
            .map(|root| root.descriptor.clone());
        if let Some(root) = root {
            super::terminal::new_provided(
                state,
                &services.terminal_tabs,
                crate::features::terminal::model::ProvidedTerminal {
                    root: root.resource,
                    cwd: if target.kind == loog_workspace_api::FileKind::Directory {
                        target.path
                    } else if let Some(parent) = target.parent {
                        parent
                    } else {
                        return;
                    },
                    name: root.name,
                },
                None,
            );
        }
        return;
    }
    super::resource_edit::action(
        state,
        action,
        target,
        services.application.clipboard().as_ref(),
    );
}

/// Remembers a press on a provided file so its release can open it.
fn press_resource_file(
    state: &AppContext,
    scope: loog_workspace_api::ScopeId,
    file: loog_workspace_api::FileInfo,
    point: (f32, f32),
) {
    state.update(move |app| {
        let Some(environment) = app
            .explorer
            .resources
            .root(scope)
            .and_then(|root| root.descriptor.resource.environment())
            .cloned()
        else {
            return;
        };
        let resource = loog_workspace_api::ResourceRef::Provided {
            environment,
            path: file.path.clone(),
        };
        let clicks = app.editor.tree_click_count(resource, point.0, point.1);
        app.explorer.ui.pressed_resource = Some(crate::ui::explorer::state::ResourcePress {
            scope,
            path: file.path,
            point,
            clicks,
            dragged: false,
        });
    });
}

/// Opens a provided file when its press ends as a click.
fn release_resource_file(
    state: &AppContext,
    services: &Services,
    scope: loog_workspace_api::ScopeId,
    file: loog_workspace_api::FileInfo,
    point: (f32, f32),
) {
    let mut clicks = None;
    state.update(|app| {
        clicks = app
            .explorer
            .ui
            .pressed_resource
            .take()
            .filter(|press| {
                press.scope == scope
                    && press.path == file.path
                    && !press.dragged
                    && (press.point.0 - point.0).hypot(press.point.1 - point.1)
                        < crate::ui::tabs::DRAG_THRESHOLD
            })
            .map(|press| press.clicks);
    });
    if let Some(clicks) = clicks {
        super::resources::open_in_mode(state, scope, file, super::explorer::open_mode(clicks));
        services.editor_focus.focus();
    }
}

/// Opens the tree context menu, resetting the selection when needed.
fn open_menu(state: &AppContext, point: (f32, f32), target: Option<ExplorerContextTarget>) {
    // What the menu's "Open as" item says depends on the extensions, which only the
    // application can ask.
    let source = target
        .as_ref()
        .filter(|target| target.kind == ExplorerTargetKind::File)
        .and_then(|target| super::file_preview::tree_choice(state, &target.path))
        .map(|(_, title)| title);
    state.update(move |app| {
        app.explorer.ui.resource_menu = None;
        app.editor.tabs.tab_context_menu = None;
        // Right-clicking outside the selection starts over; inside it the
        // menu applies to the whole selection.
        let keeps = target.as_ref().is_some_and(|target| {
            target.kind == ExplorerTargetKind::File
                && app.explorer.ui.selection.contains(&target.path)
        });
        if !keeps {
            app.explorer.ui.selection.clear();
            app.explorer.ui.selection_anchor = None;
        }
        app.explorer.ui.menu = Some(point);
        app.explorer.ui.menu_target = target;
        app.explorer.ui.menu_source = source;
        app.explorer.ui.menu_hover = None;
    })
}

/// Selects or starts dragging a file row, per the held modifiers.
fn press_file(state: &AppContext, path: std::path::PathBuf, point: (f32, f32)) {
    state.update(move |app| {
        app.explorer.ui.selected_directory = None;
        let ctrl = app.editor.modifiers.ctrl() || app.editor.modifiers.meta();
        let shift = app.editor.modifiers.shift();
        if ctrl || shift {
            // Multi-select only changes the selection; it never opens
            // the file or starts a drag.
            let ui = &mut app.explorer.ui;
            if shift {
                let files = app.explorer.model.visible_files();
                let from = ui
                    .selection_anchor
                    .as_ref()
                    .and_then(|anchor| files.iter().position(|p| p == anchor));
                let to = files.iter().position(|p| *p == path);
                if let (Some(from), Some(to)) = (from, to) {
                    let (lo, hi) = (from.min(to), from.max(to));
                    if !ctrl {
                        ui.selection.clear();
                    }
                    ui.selection.extend(files[lo..=hi].iter().cloned());
                } else {
                    ui.selection.insert(path.clone());
                    ui.selection_anchor = Some(path);
                }
            } else {
                if !ui.selection.remove(&path) {
                    ui.selection.insert(path.clone());
                }
                ui.selection_anchor = Some(path);
            }
            return;
        }
        app.explorer.ui.selection.clear();
        app.explorer.ui.selection_anchor = Some(path.clone());
        let clicks = app.editor.tree_click_count(&path, point.0, point.1);
        app.editor.tabs.file_drag = Some(FileDragState {
            path,
            source: FileDragSource::Explorer { clicks },
            origin: point,
            point,
            active: false,
            drop: None,
        });
    });
}

/// The selected files, in tree order, when `target` is one of several.
fn batch_paths(
    state: &AppContext,
    target: &ExplorerContextTarget,
) -> Option<Vec<std::path::PathBuf>> {
    use std::path::PathBuf;
    let app = state.get();
    let selection = &app.explorer.ui.selection;
    if target.kind != ExplorerTargetKind::File
        || selection.len() < 2
        || !selection.contains(&target.path)
    {
        return None;
    }
    let ordered: Vec<PathBuf> = app
        .explorer
        .model
        .visible_files()
        .into_iter()
        .filter(|path| selection.contains(path))
        .collect();
    // Files hidden by a collapsed folder stay selected: append them last.
    let mut rest: Vec<PathBuf> = selection
        .iter()
        .filter(|path| !ordered.contains(path))
        .cloned()
        .collect();
    rest.sort();
    Some(ordered.into_iter().chain(rest).collect())
}

/// A new terminal tab in `cwd`, shown.
pub(crate) fn open_terminal_at(state: &AppContext, services: &Services, cwd: std::path::PathBuf) {
    let shell = state.get().effective_shell_at(Some(&cwd));
    services.terminal_tabs.update(move |tabs| {
        tabs.add_at(shell, Some(cwd));
    });
    state.update(|app| {
        app.terminal_chrome.show_terminal = true;
        app.terminal.ui.terminal_shell_menu = false;
    });
}

fn run_menu(
    state: &AppContext,
    services: &Services,
    action: MenuAction,
    target: Option<ExplorerContextTarget>,
) {
    use super::explorer;
    if action == MenuAction::AddFolder {
        explorer::choose_folder_to_add(state);
        return;
    }
    let Some(target) = target else {
        return;
    };
    // Acting on a member of a multi-selection applies to every selected file.
    let batch = batch_paths(state, &target);
    if let Some(paths) = batch {
        match action {
            MenuAction::Cut | MenuAction::Copy => {
                explorer::copy_items(state, &paths, action == MenuAction::Cut);
                return;
            }
            MenuAction::Delete => {
                state.update(|app| {
                    app.explorer.ui.selection.clear();
                    app.explorer.ui.selection_anchor = None;
                });
                explorer::delete_items(state, paths);
                return;
            }
            MenuAction::CopyPath | MenuAction::CopyRelativePath => {
                explorer::copy_paths(
                    state,
                    services.application.clipboard().as_ref(),
                    &paths,
                    action == MenuAction::CopyRelativePath,
                );
                return;
            }
            _ => {}
        }
    }
    match action {
        MenuAction::NewFile => explorer::begin_create(state, target.path, ExplorerCreateKind::File),
        MenuAction::NewFolder => {
            explorer::begin_create(state, target.path, ExplorerCreateKind::Folder)
        }
        MenuAction::RefreshExplorer => state.update(|app| {
            explorer::refresh(app);
            app.workspace.reconcile_disk();
        }),
        MenuAction::OpenTerminal => {
            let cwd = match target.kind {
                ExplorerTargetKind::File => target.path.parent().map(Path::to_path_buf),
                ExplorerTargetKind::Directory => Some(target.path),
            };
            if let Some(cwd) = cwd {
                open_terminal_at(state, services, cwd);
            }
        }
        MenuAction::Cut | MenuAction::Copy => {
            explorer::copy_item(state, &target.path, action == MenuAction::Cut)
        }
        MenuAction::Rename => explorer::begin_rename(state, target.path, target.kind),
        MenuAction::Delete => explorer::delete_item(state, target.path),
        MenuAction::RemoveFolder => explorer::remove_root(state, target.path),
        MenuAction::RevealInFileExplorer => explorer::reveal_item(state, &target),
        MenuAction::CopyPath | MenuAction::CopyRelativePath => explorer::copy_path(
            state,
            services.application.clipboard().as_ref(),
            &target.path,
            action == MenuAction::CopyRelativePath,
        ),
        MenuAction::CopyLoogLink => {
            let link = super::deeplink::path_link(&state.get(), &target.path);
            super::deeplink::copy_link(state, &link);
        }
        MenuAction::PreviewMarkdown => {
            let pane = state.get().workspace.active_pane();
            super::markdown_view::open_local(state, pane, target.path, None);
        }
        MenuAction::ToggleSvg => {
            if target.kind == ExplorerTargetKind::File
                && super::image_preview::toggle_path(state, target.path)
            {
                services.editor_focus.focus();
            }
        }
        MenuAction::ToggleSource => {
            if target.kind == ExplorerTargetKind::File {
                super::file_preview::open_other_form(state, target.path);
                services.editor_focus.focus();
            }
        }
        MenuAction::AddFolder => unreachable!("handled before the target check"),
    }
}

#[cfg(test)]
mod tests;
