//! The menu the right button opens on a part of the title bar's path. A folder or the file can
//! be shown in the file tree or the system's file manager, have its path copied, or have a
//! terminal opened at it; a symbol can have its name copied, be selected whole, or be shown in
//! the Outline. Nothing here changes or removes a file. The view draws rows; this module says
//! what the rows are and runs the choice.
use std::ops::Range;
use std::path::{Path, PathBuf};

use lgui::prelude::UiRect;
use lgui::services::ServicesContextExt;

use crate::app::context::AppContext;
use crate::app::explorer_view::Services;
use crate::app::language_ui::outline;
use crate::app::state::AppState;
use crate::features::explorer::{ExplorerContextTarget, ExplorerTargetKind};
use crate::ui::action_menu::{Event, Item};
use crate::ui::chrome::PathTarget;

/// What choosing a row does.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// Shows a folder, or a file, in the file tree.
    RevealInTree {
        path: PathBuf,
        directory: bool,
    },
    CopyPath(PathBuf),
    CopyRelativePath(PathBuf),
    CopyLoogLink(PathBuf),
    /// Shows it in the system's file manager.
    RevealInSystem(ExplorerContextTarget),
    /// A terminal whose working folder is this one.
    OpenTerminal(PathBuf),
    PreviewMarkdown(PathBuf),
    CopyName(String),
    SelectSymbol(Range<usize>),
    /// Shows the symbol with this key in the Outline.
    RevealInOutline(String),
}

/// The open menu.
#[derive(Clone)]
pub struct PathContext {
    /// The part of the path the menu hangs from.
    pub anchor: UiRect,
    /// Whether the terminal had focus when the menu opened.
    pub restore_terminal: bool,
    /// The row chosen with the arrow keys; none until one is pressed.
    pub selected: Option<usize>,
    rows: Vec<(Item, Act)>,
}

impl PathContext {
    pub fn items(&self) -> Vec<Item> {
        self.rows.iter().map(|(item, _)| item.clone()).collect()
    }
}

fn row(label: &str, act: Act, rule_before: bool) -> (Item, Act) {
    let mut item = Item::new(label);
    item.rule_before = rule_before;
    (item, act)
}

fn reveal_in_tree(path: &Path, directory: bool) -> (Item, Act) {
    row(
        "Reveal in File Tree",
        Act::RevealInTree {
            path: path.to_path_buf(),
            directory,
        },
        false,
    )
}

fn reveal_in_system(path: &Path, kind: ExplorerTargetKind) -> (Item, Act) {
    row(
        "Reveal in File Explorer",
        Act::RevealInSystem(ExplorerContextTarget {
            path: path.to_path_buf(),
            kind,
        }),
        true,
    )
}

/// The rows for a part of the path.
fn rows(app: &AppState, target: &PathTarget) -> Vec<(Item, Act)> {
    match target {
        PathTarget::Folder(folder) => vec![
            reveal_in_tree(folder, true),
            row("Copy Path", Act::CopyPath(folder.clone()), false),
            row(
                "Copy Relative Path",
                Act::CopyRelativePath(folder.clone()),
                false,
            ),
            reveal_in_system(folder, ExplorerTargetKind::Directory),
            row("Open in Terminal", Act::OpenTerminal(folder.clone()), false),
        ],
        PathTarget::File(file) => {
            let mut rows = vec![
                reveal_in_tree(file, false),
                row("Copy Path", Act::CopyPath(file.clone()), false),
                row(
                    "Copy Relative Path",
                    Act::CopyRelativePath(file.clone()),
                    false,
                ),
                row("Copy Loog Link", Act::CopyLoogLink(file.clone()), false),
                reveal_in_system(file, ExplorerTargetKind::File),
            ];
            if let Some(folder) = file.parent() {
                rows.push(row(
                    "Open in Terminal",
                    Act::OpenTerminal(folder.to_path_buf()),
                    false,
                ));
            }
            if crate::features::markdown::is_markdown_path(file) {
                rows.push(row(
                    "Preview Markdown",
                    Act::PreviewMarkdown(file.clone()),
                    true,
                ));
            }
            rows
        }
        PathTarget::Symbol(depth) => outline::trail_symbol(app, *depth)
            .map(|symbol| {
                vec![
                    row("Copy Symbol Name", Act::CopyName(symbol.name), false),
                    row("Select Symbol", Act::SelectSymbol(symbol.full), false),
                    row("Reveal in Outline", Act::RevealInOutline(symbol.key), false),
                ]
            })
            .unwrap_or_default(),
    }
}

/// Opens the menu for a part of the path, hanging from `anchor`. A part with nothing to offer
/// opens nothing.
pub fn open(state: &AppContext, target: PathTarget, anchor: UiRect) {
    state.update(move |app| {
        let rows = rows(app, &target);
        if rows.is_empty() {
            return;
        }
        let restore_terminal = app.terminal.ui.terminal_focused;
        app.close_overlays_for_palette();
        app.chrome.path_context = Some(PathContext {
            anchor,
            restore_terminal,
            selected: None,
            rows,
        });
    });
}

/// Runs what the menu reported. `code_rect` is the editor, in which a selected symbol is
/// brought into sight.
pub fn run(state: &AppContext, services: &Services, event: Event, code_rect: UiRect) {
    match event {
        Event::Close => state.update(|app| app.chrome.path_context = None),
        // None of this menu's rows can be removed.
        Event::Remove(_) => {}
        Event::Select(index) => choose(state, services, index, code_rect),
        Event::Accept => {
            let selected = state
                .get()
                .chrome
                .path_context
                .as_ref()
                .and_then(|menu| menu.selected);
            if let Some(index) = selected {
                choose(state, services, index, code_rect);
            }
        }
        Event::Move(down) => {
            state.update(|app| {
                if let Some(menu) = app.chrome.path_context.as_mut() {
                    menu.selected =
                        crate::app::action_menu::step(menu.selected, menu.rows.len(), down);
                }
            });
        }
    }
}

fn choose(state: &AppContext, services: &Services, index: usize, code_rect: UiRect) {
    let Some(act) = state
        .get()
        .chrome
        .path_context
        .as_ref()
        .and_then(|menu| menu.rows.get(index))
        .map(|(_, act)| act.clone())
    else {
        return;
    };
    state.update(|app| app.chrome.path_context = None);
    match act {
        Act::RevealInTree { path, directory } => {
            if directory {
                crate::app::explorer::reveal_folder(state, &path);
            } else if let Some(id) = state.get().workspace.file_id_for_path(&path) {
                crate::app::explorer::reveal_file(state, id);
            }
        }
        Act::CopyPath(path) => copy(state, services, &path, false),
        Act::CopyRelativePath(path) => copy(state, services, &path, true),
        Act::CopyLoogLink(path) => {
            let link = crate::app::deeplink::path_link(&state.get(), &path);
            crate::app::deeplink::copy_link(state, &link);
        }
        Act::RevealInSystem(target) => crate::app::explorer::reveal_item(state, &target),
        Act::OpenTerminal(folder) => {
            crate::app::explorer_view::open_terminal_at(state, services, folder)
        }
        Act::PreviewMarkdown(path) => {
            let pane = state.get().workspace.active_pane();
            crate::app::markdown_view::open_local(state, pane, path, None);
        }
        Act::CopyName(name) => {
            if let Err(error) = services.application.clipboard().write_text(&name) {
                state.update(|app| app.show_error(format!("Clipboard: {error}")));
            }
        }
        Act::SelectSymbol(range) => state.update(|app| {
            if let Some(mut editor) = app.workspace.active_editor_mut() {
                if range.is_empty() {
                    editor.set_cursor(range.start);
                } else {
                    editor.select_range(range);
                }
            }
            crate::app::editor::reveal_cursor(app, code_rect);
        }),
        Act::RevealInOutline(key) => state.update(|app| outline::reveal(app, &key)),
    }
}

fn copy(state: &AppContext, services: &Services, path: &Path, relative: bool) {
    crate::app::explorer::copy_path(
        state,
        services.application.clipboard().as_ref(),
        path,
        relative,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(rows: &[(Item, Act)]) -> Vec<&str> {
        rows.iter().map(|(item, _)| item.label.as_str()).collect()
    }

    #[test]
    fn a_folder_offers_only_ways_to_find_copy_or_work_in_it() {
        let app = AppState::new();
        let rows = rows(&app, &PathTarget::Folder("w/src".into()));
        assert_eq!(
            labels(&rows),
            [
                "Reveal in File Tree",
                "Copy Path",
                "Copy Relative Path",
                "Reveal in File Explorer",
                "Open in Terminal"
            ]
        );
        assert!(
            rows[3].0.rule_before,
            "the system's file manager starts a group"
        );
        assert_eq!(rows[4].1, Act::OpenTerminal("w/src".into()));
    }

    #[test]
    fn a_file_opens_its_terminal_in_its_folder_and_only_markdown_gets_a_preview() {
        let app = AppState::new();
        let rows = rows(&app, &PathTarget::File("w/src/main.rs".into()));
        assert_eq!(rows.last().unwrap().1, Act::OpenTerminal("w/src".into()));
        assert!(!labels(&rows).contains(&"Preview Markdown"));
        let rows = rows_of_markdown(&app);
        assert_eq!(labels(&rows).last(), Some(&"Preview Markdown"));
    }

    fn rows_of_markdown(app: &AppState) -> Vec<(Item, Act)> {
        rows(app, &PathTarget::File("w/README.md".into()))
    }

    #[test]
    fn nothing_here_changes_or_removes_a_file() {
        let app = AppState::new();
        for target in [
            PathTarget::Folder("w".into()),
            PathTarget::File("w/a.md".into()),
        ] {
            for (item, _) in rows(&app, &target) {
                let label = item.label.to_lowercase();
                for word in ["delete", "rename", "cut", "new "] {
                    assert!(!label.contains(word), "{label}");
                }
            }
        }
    }

    #[test]
    fn a_symbol_with_no_outline_offers_nothing_and_opens_nothing() {
        let app = AppState::new();
        assert!(rows(&app, &PathTarget::Symbol(0)).is_empty());
    }

    #[test]
    fn the_arrow_keys_wrap_through_the_rows() {
        let app = AppState::new();
        let rows = rows(&app, &PathTarget::Folder("w".into()));
        let mut menu = PathContext {
            anchor: UiRect::new(0.0, 0.0, 1.0, 1.0),
            restore_terminal: false,
            selected: None,
            rows,
        };
        menu.selected = crate::app::action_menu::step(menu.selected, menu.rows.len(), false);
        assert_eq!(menu.selected, Some(menu.rows.len() - 1));
        menu.selected = crate::app::action_menu::step(menu.selected, menu.rows.len(), true);
        assert_eq!(menu.selected, Some(0));
    }
}

#[cfg(test)]
mod menu_over_code_tests {
    use super::*;

    #[test]
    fn opening_a_menu_dismisses_a_hover_card_the_code_had_open() {
        let mut app = AppState::new();
        app.chrome.path_context = Some(PathContext {
            anchor: UiRect::new(0.0, 0.0, 1.0, 1.0),
            restore_terminal: false,
            selected: None,
            rows: Vec::new(),
        });
        app.editor.language.hover.pressing = true;
        app.close_overlays_for_palette();
        assert!(!app.editor.language.hover.pressing);
        assert!(app.chrome.path_context.is_none());
    }
}
