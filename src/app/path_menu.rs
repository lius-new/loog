//! The lists that clicking a part of the title bar's path opens: a folder lists what is in
//! it, the file lists what is in its folder, and a symbol lists the symbols of the file. A
//! row that is a folder or has symbols inside opens another list beside this one, and only a
//! file or a symbol does anything when chosen. The view draws the lists; this module says
//! what the rows are and runs the choice.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use lgui::prelude::UiRect;

use crate::app::context::AppContext;
use crate::app::language_ui::navigate::{self, Place};
use crate::app::state::AppState;
use crate::app::ui_timer::{self, Timer};
use crate::features::outline::Outline;
use crate::ui::action_menu::{CascadeEvent, Item, Level, scrolled_to, visible_rows};
use crate::ui::chrome::PathTarget;
use crate::ui::file_icons;
use crate::ui::theme;

/// How long the pointer rests on a row before the list inside it opens, so that sweeping across
/// a list does not read a folder for every row it passes.
const REST: Duration = Duration::from_millis(140);

/// What choosing a row does.
#[derive(Clone, Debug, PartialEq)]
enum Choice {
    /// Opens the list of what is in the folder.
    Folder(PathBuf),
    /// Opens the file.
    File(PathBuf),
    /// Goes to a symbol of the outline the menu was opened with; opens the list of the symbols
    /// inside it when it has some.
    Symbol(usize),
}

/// The rows of one list, shared so that drawing and caching do not copy them.
#[derive(Clone, Debug, Default)]
struct Rows {
    items: Arc<Vec<Item>>,
    /// What choosing each row does; none for a row that only says something.
    choices: Arc<Vec<Option<Choice>>>,
}

impl Rows {
    fn new(rows: Vec<(Item, Option<Choice>)>) -> Self {
        let rows = if rows.is_empty() {
            let mut item = Item::new("Empty");
            item.enabled = false;
            vec![(item, None)]
        } else {
            rows
        };
        let (items, choices): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        Self {
            items: Arc::new(items),
            choices: Arc::new(choices),
        }
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn choice(&self, index: usize) -> Option<&Choice> {
        self.choices.get(index).and_then(Option::as_ref)
    }
}

#[derive(Clone, Debug)]
struct Pane {
    rows: Rows,
    /// The row the arrow keys are on.
    selected: Option<usize>,
    /// The row whose list is open beside this one.
    open: Option<usize>,
    scroll: usize,
    /// A row to bring into sight once the window is known.
    reveal: Option<usize>,
}

impl Pane {
    fn new(rows: Rows) -> Self {
        Self {
            rows,
            selected: None,
            open: None,
            scroll: 0,
            reveal: None,
        }
    }

    /// The first row drawn in a window `viewport` large.
    fn shown_scroll(&self, viewport: UiRect) -> usize {
        let rows = visible_rows(viewport, self.rows.len());
        match self.reveal {
            Some(row) => scrolled_to(self.scroll, row, rows, self.rows.len()),
            None => self.scroll.min(self.rows.len().saturating_sub(rows)),
        }
    }
}

/// The open menu: its lists from the first, which is under the part of the path that opened
/// it, to the innermost.
#[derive(Clone)]
pub struct PathMenu {
    /// The part of the path that opened the menu, where the first list hangs from.
    pub anchor: UiRect,
    /// Whether the terminal had focus when the menu opened.
    pub restore_terminal: bool,
    panes: Vec<Pane>,
    /// The symbols of the active file as the menu was opened.
    outline: Arc<Outline>,
    /// The file those symbols are of.
    source: Option<PathBuf>,
    /// The file that is open, to mark it in a list.
    current: Option<PathBuf>,
    /// Folders already read for this menu, so that going back over one does not read it again.
    folders: HashMap<PathBuf, Rows>,
    /// The row (list, row) the pointer rests on, whose list opens when `timer` runs out.
    pending: Option<(usize, usize)>,
    timer: Option<Arc<Timer>>,
}

impl PathMenu {
    /// The lists to draw, for a window `viewport` large.
    pub fn levels(&self, viewport: UiRect) -> Vec<Level> {
        self.panes
            .iter()
            .map(|pane| Level {
                items: pane.rows.items.clone(),
                selected: pane.selected,
                open: pane.open,
                scroll: pane.shown_scroll(viewport),
            })
            .collect()
    }

    /// Whether choosing `choice` opens a list beside this one.
    fn opens(&self, choice: &Choice) -> bool {
        match choice {
            Choice::Folder(_) => true,
            Choice::Symbol(index) => self
                .outline
                .node(*index)
                .is_some_and(|node| !node.children.is_empty()),
            Choice::File(_) => false,
        }
    }

    /// The rows of the list a choice opens, if it opens one.
    fn children(&mut self, choice: &Choice) -> Option<Rows> {
        match choice {
            Choice::Folder(path) => {
                if let Some(rows) = self.folders.get(path) {
                    return Some(rows.clone());
                }
                let rows = folder_rows(path, self.current.as_deref());
                self.folders.insert(path.clone(), rows.clone());
                Some(rows)
            }
            Choice::Symbol(index) => {
                let node = self.outline.node(*index)?;
                (!node.children.is_empty()).then(|| symbol_rows(&self.outline, &node.children))
            }
            Choice::File(_) => None,
        }
    }
}

/// What is in `directory`, folders first. `current` is marked.
fn folder_rows(directory: &Path, current: Option<&Path>) -> Rows {
    let listing = crate::infrastructure::explorer_filesystem::read_directory(directory);
    Rows::new(
        listing
            .iter()
            // The repository's own storage is never what anyone is looking for here.
            .filter(|entry| !(entry.is_dir && entry.name == ".git"))
            .map(|entry| {
                let path = entry.path();
                let mut item = Item::new(entry.name);
                if entry.is_dir {
                    item.icon = Some(file_icons::FOLDER_ICON);
                    item.submenu = true;
                } else {
                    item.icon = Some(file_icons::icon_for_file(entry.name));
                    item.hint = (current == Some(path.as_path())).then(|| "current".to_owned());
                }
                let choice = if entry.is_dir {
                    Choice::Folder(path)
                } else {
                    Choice::File(path)
                };
                (item, Some(choice))
            })
            .collect(),
    )
}

/// The symbols `nodes` of `outline`, in the order given.
fn symbol_rows(outline: &Outline, nodes: &[usize]) -> Rows {
    Rows::new(
        nodes
            .iter()
            .filter_map(|&index| outline.node(index).map(|node| (index, node)))
            .map(|(index, node)| {
                let name = node.name.lines().next().unwrap_or_default().trim();
                let mut item = Item::new(if name.is_empty() { "…" } else { name });
                let (icon, class) = crate::ui::outline::view::kind_style(node.kind);
                item.icon = Some(icon);
                item.icon_color = Some(theme::syntax_color(class));
                item.submenu = !node.children.is_empty();
                (item, Some(Choice::Symbol(index)))
            })
            .collect(),
    )
}

/// Opens the list for a part of the path, hanging from `anchor`.
pub fn open(state: &AppContext, target: PathTarget, anchor: UiRect) {
    state.update(move |app| {
        let restore_terminal = app.terminal.ui.terminal_focused;
        let current = app.workspace.active_path().map(Path::to_path_buf);
        let tree = &app.editor.language.outline;
        let outline = tree.outline.clone();
        let source = tree
            .resource
            .as_ref()
            .and_then(|resource| resource.local_path())
            .map(Path::to_path_buf);
        app.close_overlays_for_palette();
        let (rows, reveal) = match &target {
            PathTarget::Folder(folder) => (folder_rows(folder, current.as_deref()), None),
            PathTarget::File(file) => {
                let rows = folder_rows(file.parent().unwrap_or(file), Some(file));
                let reveal = rows
                    .choices
                    .iter()
                    .position(|choice| choice.as_ref() == Some(&Choice::File(file.clone())));
                (rows, reveal)
            }
            PathTarget::Symbol(_) => (symbol_rows(&outline, outline.roots()), None),
        };
        let mut pane = Pane::new(rows);
        pane.reveal = reveal;
        app.chrome.path_menu = Some(PathMenu {
            anchor,
            restore_terminal,
            panes: vec![pane],
            outline,
            source,
            current,
            folders: HashMap::new(),
            pending: None,
            timer: None,
        });
    });
}

/// Runs what a list reported. `viewport` is the window and `code_rect` the editor, in which a
/// chosen symbol is brought into sight.
pub fn run(state: &AppContext, event: CascadeEvent, viewport: UiRect, code_rect: UiRect) {
    match event {
        CascadeEvent::Close => state.update(|app| app.chrome.path_menu = None),
        CascadeEvent::Hover { level, index } => rest_on(state, level, index),
        CascadeEvent::Select { level, index } => choose(state, level, index, code_rect),
        CascadeEvent::Scroll { level, rows } => {
            state.try_update(|app| scroll(app, level, rows, viewport));
        }
        CascadeEvent::Up => {
            state.try_update(|app| step(app, false, viewport));
        }
        CascadeEvent::Down => {
            state.try_update(|app| step(app, true, viewport));
        }
        CascadeEvent::Right => {
            state.try_update(enter);
        }
        CascadeEvent::Left => {
            state.try_update(leave);
        }
        CascadeEvent::Accept => {
            let at = state.get().chrome.path_menu.as_ref().and_then(|menu| {
                let level = menu.panes.len().checked_sub(1)?;
                Some((level, menu.panes[level].selected?))
            });
            if let Some((level, index)) = at {
                choose(state, level, index, code_rect);
            }
        }
    }
}

/// The pointer moved over row `index` of list `level`. A row that opens a list waits for the
/// pointer to rest on it; any other row closes the lists inside this one at once.
fn rest_on(state: &AppContext, level: usize, index: usize) {
    let app = state.get();
    let Some(menu) = app.chrome.path_menu.as_ref() else {
        return;
    };
    let Some(pane) = menu.panes.get(level) else {
        return;
    };
    let showing = pane.open == Some(index) && menu.panes.len() == level + 2;
    let opens = pane
        .rows
        .choice(index)
        .is_some_and(|choice| menu.opens(choice));
    if showing || !opens {
        // Nothing to wait for; leaving a row that was about to open drops the wait.
        if showing && menu.pending.is_none() {
            return;
        }
        state.try_update(|app| hover(app, level, index));
        return;
    }
    if menu.pending == Some((level, index)) {
        return;
    }
    let Some(application) = state.services().and_then(|runtime| runtime.application()) else {
        state.try_update(|app| hover(app, level, index));
        return;
    };
    let timed = state.clone();
    state.try_update(move |app| {
        let Some(menu) = app.chrome.path_menu.as_mut() else {
            return false;
        };
        menu.pending = Some((level, index));
        menu.timer = Some(Arc::new(ui_timer::after(application, REST, move || {
            timed.try_update(|app| {
                let waited = app
                    .chrome
                    .path_menu
                    .as_ref()
                    .is_some_and(|menu| menu.pending == Some((level, index)));
                waited && hover(app, level, index)
            });
        })));
        // Only a note of what to open: nothing on the screen changes yet.
        false
    });
}

/// Opens, now, the list of row `index` of list `level`, and closes the lists inside this one
/// that belong to other rows. A row that opens nothing only closes them.
fn hover(app: &mut AppState, level: usize, index: usize) -> bool {
    let Some(menu) = app.chrome.path_menu.as_mut() else {
        return false;
    };
    let Some(pane) = menu.panes.get(level) else {
        return false;
    };
    let waiting = menu.pending.take().is_some();
    menu.timer = None;
    if pane.open == Some(index) && menu.panes.len() == level + 2 {
        return waiting;
    }
    let choice = pane.rows.choice(index).cloned();
    let children = choice.and_then(|choice| menu.children(&choice));
    menu.panes.truncate(level + 1);
    let pane = &mut menu.panes[level];
    // The pointer takes over from the arrow keys in this list.
    let was_selected = pane.selected.take().is_some();
    match children {
        Some(rows) => {
            pane.open = Some(index);
            menu.panes.push(Pane::new(rows));
            true
        }
        None => {
            let was_open = pane.open.take().is_some();
            was_open || was_selected
        }
    }
}

fn scroll(app: &mut AppState, level: usize, rows: isize, viewport: UiRect) -> bool {
    let Some(pane) = app
        .chrome
        .path_menu
        .as_mut()
        .and_then(|menu| menu.panes.get_mut(level))
    else {
        return false;
    };
    let shown = visible_rows(viewport, pane.rows.len());
    let last = pane.rows.len().saturating_sub(shown);
    let from = pane.shown_scroll(viewport);
    let to = (from as isize + rows).clamp(0, last as isize) as usize;
    let changed = to != pane.scroll || pane.reveal.is_some();
    pane.scroll = to;
    pane.reveal = None;
    changed
}

/// The arrow keys move through the innermost list.
fn step(app: &mut AppState, down: bool, viewport: UiRect) -> bool {
    let Some(pane) = app
        .chrome
        .path_menu
        .as_mut()
        .and_then(|menu| menu.panes.last_mut())
    else {
        return false;
    };
    let count = pane.rows.len();
    let Some(selected) = crate::app::action_menu::step(pane.selected, count, down) else {
        return false;
    };
    let shown = visible_rows(viewport, count);
    pane.scroll = scrolled_to(pane.shown_scroll(viewport), selected, shown, count);
    pane.reveal = None;
    pane.selected = Some(selected);
    true
}

/// Right arrow: into the list of the row the keys are on.
fn enter(app: &mut AppState) -> bool {
    let at = app.chrome.path_menu.as_ref().and_then(|menu| {
        let level = menu.panes.len().checked_sub(1)?;
        Some((level, menu.panes[level].selected?))
    });
    let Some((level, index)) = at else {
        return false;
    };
    let opens = app
        .chrome
        .path_menu
        .as_ref()
        .and_then(|menu| {
            menu.panes[level]
                .rows
                .choice(index)
                .map(|choice| menu.opens(choice))
        })
        .unwrap_or(false);
    if !opens || !hover(app, level, index) {
        return false;
    }
    if let Some(pane) = app
        .chrome
        .path_menu
        .as_mut()
        .and_then(|menu| menu.panes.get_mut(level + 1))
    {
        pane.selected = Some(0);
    }
    true
}

/// Left arrow: out of the innermost list, or away from the menu when it is the first.
fn leave(app: &mut AppState) -> bool {
    let Some(menu) = app.chrome.path_menu.as_mut() else {
        return false;
    };
    menu.pending = None;
    menu.timer = None;
    if menu.panes.len() > 1 {
        menu.panes.pop();
        if let Some(pane) = menu.panes.last_mut() {
            pane.open = None;
        }
    } else {
        app.chrome.path_menu = None;
    }
    true
}

fn choose(state: &AppContext, level: usize, index: usize, code_rect: UiRect) {
    let app = state.get();
    let Some(menu) = app.chrome.path_menu.as_ref() else {
        return;
    };
    let Some(choice) = menu
        .panes
        .get(level)
        .and_then(|pane| pane.rows.choice(index))
        .cloned()
    else {
        return;
    };
    match choice {
        // Only a file does anything; a folder opens its list, as the pointer resting on it does.
        Choice::Folder(_) => {
            state.try_update(|app| hover(app, level, index));
        }
        Choice::File(path) => {
            let loader = state.services().and_then(|runtime| runtime.file_loader());
            state.update(move |app| {
                app.chrome.path_menu = None;
                // The tab shows the file in place of what it showed.
                crate::app::explorer::open_in_place(app, path, loader.as_ref());
            });
        }
        Choice::Symbol(node) => {
            let at = menu
                .outline
                .node(node)
                .map(|node| node.select.start)
                .zip(menu.source.clone());
            state.update(|app| app.chrome.path_menu = None);
            if let Some((at, path)) = at {
                navigate::go(state, Place::bytes(path, at..at), code_rect, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::outline::{Item as Symbol, Kind};

    fn symbol(name: &str, full: std::ops::Range<usize>, children: Vec<Symbol>) -> Symbol {
        Symbol {
            name: name.to_owned(),
            detail: None,
            kind: Kind::Function,
            deprecated: false,
            select: full.start..full.start,
            full,
            children,
        }
    }

    fn outline() -> Arc<Outline> {
        Arc::new(Outline::new(vec![
            symbol("Menu", 0..50, vec![symbol("render", 5..30, vec![])]),
            symbol("helper", 51..60, vec![]),
        ]))
    }

    /// A temporary folder with `domain/` (holding two files), two files and a `.git`.
    fn tree(test: &str) -> (std::path::PathBuf, PathBuf) {
        // One folder per test: they run side by side.
        let root =
            std::env::temp_dir().join(format!("loog-path-menu-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("domain")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        for file in ["main.rs", "search.rs", "domain/view.rs", "domain/mod.rs"] {
            std::fs::write(root.join(file), "").unwrap();
        }
        let main = root.join("main.rs");
        (root, main)
    }

    fn menu_for(rows: Rows, outline: Arc<Outline>) -> PathMenu {
        PathMenu {
            anchor: UiRect::new(0.0, 0.0, 10.0, 10.0),
            restore_terminal: false,
            panes: vec![Pane::new(rows)],
            outline,
            source: Some(PathBuf::from("a.rs")),
            current: None,
            folders: HashMap::new(),
            pending: None,
            timer: None,
        }
    }

    fn app_with(menu: PathMenu) -> AppState {
        let mut app = AppState::new();
        app.chrome.path_menu = Some(menu);
        app
    }

    fn labels(rows: &Rows) -> Vec<&str> {
        rows.items.iter().map(|item| item.label.as_str()).collect()
    }

    #[test]
    fn a_folder_lists_folders_first_and_leaves_out_the_repository_store() {
        let (root, main) = tree("list");
        let rows = folder_rows(&root, Some(&main));
        assert_eq!(labels(&rows), ["domain", "main.rs", "search.rs"]);
        assert!(rows.items[0].submenu, "a folder opens another list");
        assert!(!rows.items[1].submenu);
        assert_eq!(rows.items[1].hint.as_deref(), Some("current"));
        assert_eq!(rows.items[2].hint, None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_empty_or_missing_folder_says_so_and_cannot_be_chosen() {
        let rows = folder_rows(Path::new("Z:/does/not/exist"), None);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.items[0].label, "Empty");
        assert!(!rows.items[0].enabled && rows.choice(0).is_none());
    }

    #[test]
    fn symbols_with_symbols_inside_open_a_list_and_others_do_not() {
        let outline = outline();
        let rows = symbol_rows(&outline, outline.roots());
        assert_eq!(rows.len(), 2);
        assert!(rows.items[0].submenu && !rows.items[1].submenu);
        let mut menu = menu_for(rows.clone(), outline);
        let inside = menu.children(rows.choice(0).unwrap()).unwrap();
        assert_eq!(inside.items[0].label, "render");
        assert!(menu.children(rows.choice(1).unwrap()).is_none());
    }

    #[test]
    fn resting_on_a_folder_opens_its_list_and_moving_to_a_file_closes_it() {
        let (root, _) = tree("hover");
        let mut app = app_with(menu_for(folder_rows(&root, None), outline()));
        assert!(hover(&mut app, 0, 0), "domain opens");
        let menu = app.chrome.path_menu.as_ref().unwrap();
        assert_eq!(menu.panes.len(), 2);
        assert_eq!(menu.panes[0].open, Some(0));
        assert_eq!(labels(&menu.panes[1].rows), ["mod.rs", "view.rs"]);
        assert!(!hover(&mut app, 0, 0), "resting again changes nothing");
        assert!(hover(&mut app, 0, 1), "a file closes it");
        let menu = app.chrome.path_menu.as_ref().unwrap();
        assert_eq!(menu.panes.len(), 1);
        assert_eq!(menu.panes[0].open, None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_that_was_read_is_not_read_again_in_the_same_menu() {
        let (root, _) = tree("cache");
        let mut app = app_with(menu_for(folder_rows(&root, None), outline()));
        assert!(hover(&mut app, 0, 0));
        // What the folder gets now is not in the list: it is the one read before.
        std::fs::write(root.join("domain").join("late.rs"), "").unwrap();
        assert!(hover(&mut app, 0, 1));
        assert!(hover(&mut app, 0, 0));
        let menu = app.chrome.path_menu.as_ref().unwrap();
        assert_eq!(labels(&menu.panes[1].rows), ["mod.rs", "view.rs"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_keys_go_in_with_right_and_out_with_left_and_close_at_the_first_list() {
        let (root, _) = tree("keys");
        let viewport = UiRect::new(0.0, 0.0, 800.0, 600.0);
        let mut app = app_with(menu_for(folder_rows(&root, None), outline()));
        assert!(step(&mut app, true, viewport));
        assert_eq!(
            app.chrome.path_menu.as_ref().unwrap().panes[0].selected,
            Some(0)
        );
        assert!(enter(&mut app));
        let menu = app.chrome.path_menu.as_ref().unwrap();
        assert_eq!(menu.panes.len(), 2);
        assert_eq!(
            menu.panes[1].selected,
            Some(0),
            "the new list starts on its first row"
        );
        assert!(step(&mut app, true, viewport));
        assert_eq!(
            app.chrome.path_menu.as_ref().unwrap().panes[1].selected,
            Some(1)
        );
        assert!(leave(&mut app));
        let menu = app.chrome.path_menu.as_ref().unwrap();
        assert_eq!(menu.panes.len(), 1);
        assert_eq!(menu.panes[0].open, None);
        assert!(leave(&mut app));
        assert!(app.chrome.path_menu.is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_right_arrow_on_a_file_goes_nowhere() {
        let (root, _) = tree("right");
        let viewport = UiRect::new(0.0, 0.0, 800.0, 600.0);
        let mut app = app_with(menu_for(folder_rows(&root, None), outline()));
        step(&mut app, true, viewport);
        step(&mut app, true, viewport);
        assert!(!enter(&mut app), "main.rs opens nothing");
        assert_eq!(app.chrome.path_menu.as_ref().unwrap().panes.len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_wheel_scrolls_a_long_list_and_stops_at_its_ends() {
        let viewport = UiRect::new(0.0, 0.0, 800.0, 300.0);
        let rows = Rows::new(
            (0..100)
                .map(|n| {
                    (
                        Item::new(format!("f{n}.rs")),
                        Some(Choice::File(PathBuf::from(format!("f{n}.rs")))),
                    )
                })
                .collect(),
        );
        let shown = visible_rows(viewport, 100);
        let mut app = app_with(menu_for(rows, outline()));
        assert!(!scroll(&mut app, 0, -3, viewport), "already at the top");
        assert!(scroll(&mut app, 0, 5, viewport));
        assert_eq!(app.chrome.path_menu.as_ref().unwrap().panes[0].scroll, 5);
        assert!(scroll(&mut app, 0, 1000, viewport));
        assert_eq!(
            app.chrome.path_menu.as_ref().unwrap().panes[0].scroll,
            100 - shown
        );
    }
}
