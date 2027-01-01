//! The pop-up menus: what each one offers, and drawing them.

use super::*;
use crate::features::outline::{Kind, Outline};
use super::super::icons;
use super::files::Naming;
use loog_render::Key;
use crate::domain::encoding::TextFormat;
use crate::domain::recent::RecentId;
use crate::features::git::HeadState;
use crate::features::localization::tr_with;
use crate::features::settings::editing::EditorOverrides;
use loog_editor_core::text::LineEnding;
use loog_ui::menu::{Measures, MenuItem as Row, MenuKey, MenuPart, PopupMenu};
use loog_ui::surfaces::MenuEntry;

const WIDTH: f32 = 288.0;

/// The measures of a menu; each kind keeps the ones it has always had.
#[derive(Clone, Copy)]
enum Look {
    /// The menu of a tab or of the file tree: compact rows.
    Context,
    /// The menu of the text.
    Editor,
}

impl Look {
    fn measures(self) -> Measures {
        let base = Measures { reserved: TITLE_H + STATUS_H, ..Default::default() };
        match self {
            Look::Context => Measures { width: 232.0, row: 22.0, rule: 5.0, rule_side: 10.0, inset: 0.0, flips: true, ..base },
            Look::Editor => Measures { width: 230.0, row: 28.0, rule: 0.0, inset: 0.0, ..base },
        }
    }
}
const RECENT_ROWS: usize = 8;

/// What is drawn before a row's label.
#[derive(Clone, Default)]
pub(crate) enum Glyph {
    #[default]
    None,
    Icon(icondata::Icon),
    /// The icon of a file of this name.
    File(String),
    /// A project's initial on a square.
    Tile(String, bool),
}

#[derive(Clone, Default)]
pub(crate) struct MenuItem {
    pub(crate) label: String,
    pub(crate) command: Option<Command>,
    glyph: Glyph,
    hint: String,
    checked: Option<bool>,
    /// A rule is drawn above this row.
    rule: bool,
    disabled: bool,
    /// Choosing or resting on the row lists this folder beside the menu.
    folder: Option<PathBuf>,
    /// Resting on the row lists what this symbol holds beside the menu.
    symbol: Option<usize>,
    kind: Option<Kind>,
    remove: Option<RecentId>,
    /// The compact look of a menu at the pointer.
    tight: bool,
}

impl MenuItem {
    pub(crate) fn new(label: impl Into<String>, command: Command) -> MenuItem {
        MenuItem { label: label.into(), command: Some(command), ..Default::default() }
    }

    fn icon(mut self, icon: icondata::Icon) -> Self {
        self.glyph = Glyph::Icon(icon);
        self
    }

    pub(super) fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    pub(super) fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub(super) fn ruled(mut self) -> Self {
        self.rule = true;
        self
    }

    pub(super) fn enabled(mut self, enabled: bool) -> Self {
        self.disabled = !enabled;
        self
    }

}

impl Row for MenuItem {
    fn entry(&self) -> MenuEntry<'_> {
        MenuEntry {
            label: &self.label,
            hint: &self.hint,
            checked: self.checked,
            disabled: self.disabled,
            submenu: self.folder.is_some() || self.symbol.is_some(),
            tight: self.tight,
        }
    }

    fn ruled(&self) -> bool {
        self.rule
    }

    fn takes_press(&self) -> bool {
        !self.disabled && (self.command.is_some() || self.folder.is_some() || self.symbol.is_some())
    }

    fn removable(&self) -> bool {
        self.remove.is_some()
    }

    fn has_lead(&self) -> bool {
        !matches!(self.glyph, Glyph::None) || self.kind.is_some()
    }

    fn lead(&self, canvas: &mut Canvas<'_>, at: Rect, ink: Color) {
        let (x, y) = (at.x + at.w * 0.5, at.y + at.h * 0.5);
        if let Some(kind) = self.kind {
            return super::outline::kind_badge(canvas, kind, x, y);
        }
        match &self.glyph {
            Glyph::None => {}
            Glyph::Icon(icon) => icons::draw(canvas, *icon, x, y, 14.0, ink.fade(0.75)),
            Glyph::File(name) => icons::file(canvas, name, x, y, 14.0, c().text_muted),
            Glyph::Tile(name, current) => {
                let tile = Rect::new(x - 9.0, y - 9.0, 18.0, 18.0);
                let color = if *current { c().accent } else { tile_color(name) };
                loog_ui::display::tile(canvas, tile, 4.0, name, 11.0, color, c().sidebar);
            }
        }
    }
}

pub(crate) type Popup = PopupMenu<MenuItem>;

fn looking(x: f32, y: f32, mut rows: Vec<MenuItem>, look: Look) -> Popup {
    rows.iter_mut().for_each(|row| row.tight = true);
    Popup::new(x, y, rows).measured(look.measures())
}

/// A menu at the pointer, of compact rows.
pub(super) fn context_menu(x: f32, y: f32, rows: Vec<MenuItem>) -> Popup {
    looking(x, y, rows, Look::Context)
}

/// A list under or over a control of the window.
pub(super) fn list_menu(x: f32, y: f32, rows: Vec<MenuItem>) -> Popup {
    Popup::new(x, y, rows).measured(Measures { reserved: TITLE_H + STATUS_H, ..Default::default() })
}

fn tile_color(name: &str) -> Color {
    let theme = c();
    let colors = [theme.accent, theme.warning, theme.error, Color::rgb(theme.ansi[2])];
    colors[name.bytes().map(usize::from).sum::<usize>() % colors.len()]
}

fn symbol_rows(tree: &Outline, nodes: &[usize]) -> Vec<MenuItem> {
    nodes
        .iter()
        .filter_map(|&index| Some((index, tree.node(index)?)))
        .map(|(index, node)| {
            let name = super::outline::symbol_name(&node.name);
            let name = if name.is_empty() { "…" } else { name };
            let mut row = MenuItem::new(name, Command::GoToOffset(node.select.start));
            row.kind = Some(node.kind);
            row.symbol = (!node.children.is_empty()).then_some(index);
            row
        })
        .collect()
}

fn folder_rows(folder: &Path, current: Option<&Path>) -> Vec<MenuItem> {
    let mut entries: Vec<(bool, String, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            let path = entry.path();
            (path.is_dir(), entry.file_name().to_string_lossy().into_owned(), path)
        })
        .filter(|(_, name, _)| name != ".git")
        .collect();
    entries.sort_by_cached_key(|(dir, name, _)| (!dir, name.to_lowercase()));
    let mut rows: Vec<MenuItem> = entries
        .into_iter()
        .map(|(dir, name, path)| {
            let here = current.is_some_and(|current| current.starts_with(&path));
            let mut row = MenuItem { label: name.clone(), ..Default::default() };
            if dir {
                row.glyph = Glyph::Icon(icondata::VsFolder);
                row.folder = Some(path);
            } else {
                row.glyph = Glyph::File(name);
                row.command = Some(Command::Open(path));
            }
            if here {
                row.hint = tr("current").into();
            }
            row
        })
        .collect();
    if rows.is_empty() {
        rows.push(MenuItem { label: tr("Empty").into(), disabled: true, ..Default::default() });
    }
    rows
}

impl Shell {
    fn entry(&self, label: &'static str, action: Action) -> MenuItem {
        MenuItem::new(tr(label), Command::Do(action)).hint(self.shortcut_of(action))
    }

    /// The menu of the project button: what was opened before, and opening more.
    pub(super) fn project_menu(&mut self) {
        let entries: Vec<_> = self.recents.list.entries().iter().take(RECENT_ROWS).cloned().collect();
        let mut rows: Vec<MenuItem> = entries
            .into_iter()
            .map(|entry| {
                let id = entry.id();
                let open = self.is_open(&id);
                let unavailable = self.unavailable(&id);
                let mut row = MenuItem::new(entry.label.clone(), Command::OpenRecent(id.clone()))
                    .enabled(unavailable.is_none());
                row.glyph = Glyph::Tile(entry.label.clone(), open);
                row.hint = if open { tr("current").into() } else { unavailable.unwrap_or_default() };
                row.remove = (!open).then_some(id);
                row
            })
            .collect();
        let mut open = MenuItem::new(tr("Open Folder…"), Command::OpenFolder).icon(icondata::VsFolderOpened);
        open.rule = !rows.is_empty();
        rows.push(open);
        let add = MenuItem::new(tr("Add Folder to Workspace…"), Command::AddFolder);
        rows.push(add.icon(icondata::VsNewFolder));
        let clone = MenuItem::new(tr("Clone Repository…"), Command::Do(Action::CloneRepository));
        rows.push(clone.icon(icondata::VsCloudDownload));
        rows.extend(self.repository_rows());
        self.popup = Some(list_menu(6.0, TITLE_H + 2.0, rows));
    }

    /// The menu of the repository shown in Source Control: the others, and
    /// one more from elsewhere.
    pub(super) fn target_menu(&mut self, x: f32, y: f32) {
        let mut rows = self.repository_rows();
        if let Some(first) = rows.first_mut() {
            first.rule = false;
        }
        rows.push(MenuItem::new(tr("Clone Repository…"), Command::Do(Action::CloneRepository)).ruled());
        self.popup = Some(context_menu(x, y, rows));
    }

    /// With several repositories in the workspace, each with how it stands,
    /// to choose the one Git is shown for.
    fn repository_rows(&self) -> Vec<MenuItem> {
        let repositories = self.git.repositories();
        if repositories.len() < 2 {
            return Vec::new();
        }
        let shown = self.git.repository().map(|r| r.worktree_root.clone());
        repositories
            .into_iter()
            .enumerate()
            .map(|(at, repository)| {
                let root = repository.worktree_root.clone();
                let branch = match &repository.head {
                    HeadState::Branch(name) | HeadState::Detached(name) | HeadState::Unborn(name) => name,
                };
                let name = format!("{}: {branch}", file_name(&root));
                let here = shown.as_ref() == Some(&root);
                let command = Command::Git(self.in_shown(git_panel::GitAct::ShowRepository(root)));
                let mut row = MenuItem::new(name, command).checked(here);
                if !repository.files.is_empty() {
                    let count = repository.files.len().to_string();
                    row = row.hint(tr_with("{count} changed", &[("count", &count)]));
                }
                if at == 0 {
                    row.rule = true;
                }
                row
            })
            .collect()
    }

    /// The menu of the gear.
    pub(super) fn manage_menu(&mut self) {
        let rows = vec![
            self.entry("Settings", Action::OpenSettings).icon(icondata::VsSettingsGear),
            self.entry("Extensions", Action::OpenExtensions).icon(icondata::VsExtensions),
            self.entry("Keyboard Shortcuts", Action::OpenKeymap).icon(icondata::BsKeyboard),
            self.entry("Command Palette", Action::OpenCommandPalette).icon(icondata::VsTerminalCmd).ruled(),
        ];
        let mut popup = list_menu(4.0, 0.0, rows);
        popup.above = Some(self.window.1 - STATUS_H - 2.0);
        self.popup = Some(popup);
    }

    pub(super) fn editor_menu(&mut self, x: f32, y: f32) {
        let Some(editor) = self.workspace.active_editor() else { return };
        let selections = editor.selections();
        let selected = selections.iter().any(|s| s.range().is_some());
        let buffer = editor.buffer();
        let lines = selections.iter().filter_map(|s| s.range()).any(|range| {
            range.end <= buffer.len() && buffer.line_of(range.start) < buffer.line_of(range.end - 1)
        });
        let (undo, redo) = (buffer.can_undo(), buffer.can_redo());
        let rows = vec![
            self.entry("Undo", Action::Undo).enabled(undo),
            self.entry("Redo", Action::Redo).enabled(redo),
            MenuItem::new(tr("Cut"), Command::Copy(true)).hint(self.shortcut_of(Action::Cut)).enabled(selected),
            MenuItem::new(tr("Copy"), Command::Copy(false)).hint(self.shortcut_of(Action::Copy)).enabled(selected),
            MenuItem::new(tr("Paste"), Command::Paste).hint(self.shortcut_of(Action::Paste)),
            self.entry("Select All", Action::SelectAll),
            self.entry("Fold Selection", Action::FoldSelection).enabled(lines),
            self.entry("Format Document", Action::Format),
            self.entry("Format Selection", Action::FormatSelections).enabled(selected),
            MenuItem::new(tr("Blame"), Command::Do(Action::GitToggleBlame)).checked(self.blame_column).ruled(),
        ];
        self.popup = Some(looking(x, y, rows, Look::Editor));
    }

    /// The menu of a file or folder of the tree, or with no row of its root.
    pub(super) fn tree_menu(&mut self, x: f32, y: f32, row: Option<usize>) {
        let Some(root) = self.explorer.root().map(Path::to_path_buf) else { return };
        let row = row.and_then(|row| self.explorer.rows.get(row)).map(|row| (row.path.clone(), row.is_dir));
        let (target, is_dir) = row.clone().unwrap_or((root.clone(), true));
        if row.is_some() {
            self.explorer.selected = Some(target.clone());
        }
        // A folder of the window is taken out of it, not cut, renamed or deleted.
        let is_root = self.explorer.roots().contains(&target);
        let item = row.is_some() && !is_root;
        let root = self.explorer.root_of(&target).map_or(root, Path::to_path_buf);
        let folder = if is_dir { target.clone() } else { target.parent().map_or(root.clone(), Path::to_path_buf) };
        let relative = target.strip_prefix(&root).unwrap_or(&target).display().to_string();
        let row = |label: &'static str, command| MenuItem::new(tr(label), command);
        let reveal = row("Reveal in File Explorer", Command::Reveal(target.clone()));
        let terminal = row("Open in Terminal", Command::TerminalAt(folder.clone()));
        let mut rows = Vec::new();
        if is_dir {
            rows.push(row("New File", Command::Name(Naming::File(folder.clone()))));
            rows.push(row("New Folder", Command::Name(Naming::Folder(folder.clone()))));
            rows.push(row("Refresh Explorer", Command::RefreshTree));
            rows.push(reveal.ruled());
        } else {
            rows.push(reveal);
        }
        rows.push(terminal);
        rows.push(row("Cut", Command::Clip(target.clone(), true)).enabled(item).ruled());
        rows.push(row("Copy", Command::Clip(target.clone(), false)).enabled(item));
        if is_dir {
            rows.push(row("Add Folder From Workspace", Command::AddFolder).ruled());
            rows.push(row("Remove Folder From Workspace", Command::RemoveFolder(target.clone())).enabled(is_root));
        }
        rows.push(row("Copy Path", Command::CopyText(target.display().to_string())).ruled());
        rows.push(row("Copy Relative Path", Command::CopyText(relative)));
        rows.push(row("Copy Loog Link", Command::CopyText(super::links::path_link(&target))));
        rows.push(row("Rename", Command::Name(Naming::Rename(target.clone()))).enabled(item).ruled());
        rows.push(row("Delete", Command::Delete(target.clone())).enabled(item));
        let name = target.to_string_lossy().to_lowercase();
        if !is_dir && crate::features::markdown::is_markdown_path(&target) {
            rows.push(row("Preview Markdown", Command::Preview(target)).ruled());
        } else if !is_dir && name.ends_with(".svg") {
            rows.push(row("Toggle SVG Preview", Command::Preview(target)).ruled());
        }
        self.popup = Some(looking(x, y, rows, Look::Context));
    }

    /// The menu of a tab.
    pub(super) fn tab_menu(&mut self, x: f32, y: f32, pane: PaneId, view: ViewId) {
        let Some(held) = self.workspace.pane(pane) else { return };
        let items: Vec<ViewId> = held.items().to_vec();
        let preview = held.is_preview(view);
        let Some(at) = items.iter().position(|item| *item == view) else { return };
        let Some(meta) = self.workspace.view_meta(view) else { return };
        let path = meta.local_path().map(Path::to_path_buf);
        // Built-in pages have no file to show twice, copy or look for.
        let page = self.workspace.page(view).is_some();
        let diff = self.workspace.is_diff(view);
        let split = !page && self.workspace.is_file(view);
        let document = self.workspace.view_document(view);
        let conflict = !page && document.is_some_and(|id| self.workspace.has_disk_conflict(id));
        let missing = document.is_some_and(|id| self.workspace.is_missing_on_disk(id));
        let relative = path.as_deref().and_then(|path| Some((path, self.explorer.root_of(path)?))).and_then(|(path, root)| path.strip_prefix(root).ok());
        let others: Vec<ViewId> = items.iter().copied().filter(|item| *item != view).collect();
        let right = items[at + 1..].to_vec();
        let saved: Vec<ViewId> = items.iter().copied().filter(|item| !self.workspace.is_view_dirty(*item)).collect();
        let row = |label: &'static str, command: Option<Command>| MenuItem {
            label: tr(label).to_owned(),
            disabled: command.is_none(),
            command,
            ..Default::default()
        };
        let on_tab = |action| Command::TabDo(pane, view, action);
        let close = |label, views: Vec<ViewId>| row(label, (!views.is_empty()).then(|| Command::CloseTabs(pane, views)));
        let shown = path.clone().filter(|_| !page);
        let link = shown.as_ref().filter(|_| !diff).map(|path| Command::CopyText(self.view_link(view, path)));
        let mut rows = vec![
            row("Keep Open", preview.then_some(Command::KeepOpen(pane, view))),
            row("Split Right", split.then(|| on_tab(Action::SplitRight))).ruled(),
            row("Split Down", split.then(|| on_tab(Action::SplitDown))),
            row("Reload from Disk", document.filter(|_| conflict && !missing).map(Command::ReloadDisk)).ruled(),
            row("Keep Editor Version", document.filter(|_| conflict).map(Command::KeepVersion)),
            row("Close", Some(Command::CloseTab(pane, view))).ruled(),
            close("Close Others", others),
            close("Close to the Right", right),
            close("Close Saved", saved),
            close("Close All", items.clone()),
            row("Copy Path", shown.as_ref().map(|path| Command::CopyText(path.display().to_string()))).ruled(),
            row("Copy Relative Path", relative.filter(|_| !page).map(|path| Command::CopyText(path.display().to_string()))),
            row("Copy Loog Link", link),
            row("Reveal in File Tree", path.clone().filter(|_| !diff && !page && relative.is_some()).map(Command::RevealInTree)).ruled(),
            row("Reveal in File Explorer", shown.filter(|_| !diff).map(Command::Reveal)),
        ];
        // The other forms the file opens in, only where it has them.
        if let Some(path) = path.filter(|_| !page && !diff) {
            let preview = document.and_then(|id| self.workspace.core.documents.get(&id)).is_some_and(|d| d.preview.is_some());
            let renders = self.language.services.as_ref().is_some_and(|services| {
                services.preview_renderer(&path, None).is_some_and(|found| found.is_ok())
            });
            if preview || renders {
                let label = if preview { "Open as Text" } else { "Open as Preview" };
                rows.push(row(label, Some(on_tab(Action::ToggleSource))).ruled());
            } else if crate::features::markdown::is_markdown_path(&path) {
                rows.push(row("Toggle Markdown Preview", Some(on_tab(Action::ToggleMarkdown))).ruled());
            }
        }
        self.popup = Some(looking(x, y, rows, Look::Context));
    }

    /// The list under a part of the path in the title bar: what is in a
    /// folder, or what is beside the file.
    pub(super) fn path_menu(&mut self, up: usize) {
        let Some(path) = self.path_in_front() else { return };
        let Some(part) = path.ancestors().nth(up) else { return };
        let listed = if up == 0 { part.parent() } else { Some(part) };
        let Some(listed) = listed else { return };
        let Some(anchor) = self.hits.rect_of(&Hit::Path(up)) else { return };
        let rows = folder_rows(listed, Some(&path));
        self.popup = Some(list_menu(anchor.x, TITLE_H + 2.0, rows));
    }

    /// The list of the file's top symbols under the trail; what one holds
    /// opens beside it.
    pub(super) fn trail_menu(&mut self) {
        let Some(anchor) = self.hits.rect_of(&Hit::Trail(0)) else { return };
        let rows = symbol_rows(&self.outline.tree, self.outline.tree.roots());
        self.popup = Some(list_menu(anchor.x, TITLE_H + 2.0, rows));
    }

    /// What can be done with a symbol of the trail.
    pub(super) fn symbol_menu(&mut self, x: f32, y: f32, depth: usize) {
        let Some(node) = self.symbol_trail().get(depth).and_then(|&node| self.outline.tree.node(node)) else { return };
        let name = super::outline::symbol_name(&node.name).to_owned();
        let rows = vec![
            MenuItem::new(tr("Copy Symbol Name"), Command::CopyText(name)),
            MenuItem::new(tr("Select Symbol"), Command::SelectSpan(node.full.start, node.full.end)),
            MenuItem::new(tr("Reveal in Outline"), Command::RevealSymbol(node.key.clone())),
        ];
        self.popup = Some(context_menu(x, y, rows));
    }

    /// Opens the folder of a row beside its menu, and closes what was opened
    /// from deeper ones.
    pub(super) fn list_beside(&mut self, depth: usize, index: usize) {
        let window = self.window;
        let current = self.path_in_front();
        let Some(level) = self.popup.as_mut().and_then(|popup| popup.level_mut(depth)) else { return };
        let Some(row) = level.rows.get(index).filter(|row| row.folder.is_some() || row.symbol.is_some()) else {
            level.child = None;
            return;
        };
        if level.child.as_ref().is_some_and(|(open, _)| *open == index) {
            return;
        }
        let rows = match (&row.folder, row.symbol) {
            (Some(folder), _) => folder_rows(folder, current.as_deref()),
            (None, symbol) => {
                let tree = &self.outline.tree;
                let held = symbol.and_then(|node| tree.node(node)).map_or(&[][..], |node| &node.children);
                symbol_rows(tree, held)
            }
        };
        if let Some(popup) = &mut self.popup {
            popup.open_beside(depth, index, rows, window);
        }
    }

    pub(super) fn press_menu_row(&mut self, depth: usize, index: usize) {
        let row = self.popup.as_ref().and_then(|p| p.level(depth)).and_then(|p| p.rows.get(index));
        let Some(row) = row.filter(|row| row.takes_press()) else { return };
        if row.folder.is_some() {
            return self.list_beside(depth, index);
        }
        // A symbol is gone to, though it holds others.
        let command = row.command.clone();
        self.popup = None;
        if let Some(command) = command {
            self.run(command);
        }
    }

    pub(super) fn forget_menu_row(&mut self, index: usize) {
        let id = self.popup.as_ref().and_then(|p| p.rows.get(index)).and_then(|row| row.remove.clone());
        if let Some(id) = id {
            self.forget_recent(&id);
            self.project_menu();
        }
    }

    pub(super) fn menu_key(&mut self, key: Key) -> bool {
        let window = self.window.1;
        let Some(popup) = &mut self.popup else { return false };
        match popup.key(key, window) {
            MenuKey::Unused => return false,
            MenuKey::Used => {}
            MenuKey::Press(depth, index) => self.press_menu_row(depth, index),
            MenuKey::Expand(depth, index) => {
                self.list_beside(depth, index);
                let inner = self.popup.as_mut().and_then(|p| p.level_mut(depth + 1));
                if let Some(inner) = inner {
                    inner.selected = Some(0);
                }
            }
            MenuKey::Close => self.popup = None,
        }
        true
    }

    pub(super) fn scroll_menu(&mut self, x: f32, y: f32, rows: isize) -> bool {
        let window = self.window;
        let Some(popup) = &mut self.popup else { return false };
        popup.wheel(x, y, rows, window);
        true
    }

    pub(super) fn draw_popup(&mut self, canvas: &mut Canvas<'_>) {
        let (window, id) = (self.window, loog_ui::core::id("popup"));
        let Some(popup) = &mut self.popup else {
            // The menu just closed goes out as it came.
            if self.popup_leaving.as_mut().is_some_and(|menu| menu.leave(&mut self.controls.ui, id, window)) {
                canvas.animate();
            } else {
                self.popup_leaving = None;
            }
            return;
        };
        self.hits.push(Rect::new(0.0, 0.0, window.0, window.1), Hit::Backdrop);
        let places = popup.show(&mut self.controls.ui, id, window);
        self.popup_leaving = Some(popup.clone());
        for place in places {
            let hit = match place.part {
                MenuPart::Panel => Hit::Panel,
                MenuPart::Row(0, index) => Hit::MenuRow(index),
                MenuPart::Row(depth, index) => Hit::SubRow(depth, index),
                MenuPart::Remove(index) => Hit::MenuForget(index),
            };
            if !matches!(place.part, MenuPart::Panel) {
                self.controls.named(place.id, hit);
            }
            self.hits.push(place.area, hit);
        }
    }

    /// Moves a menu that was opened where `control` was pressed, at the press
    /// or the pointer, to under the control, or over it where there is no room
    /// under. One that was placed elsewhere stays.
    pub(super) fn hang_menu(&mut self, control: Rect, press: (f32, f32)) {
        // Anything taller is a place to work in, and a menu goes to the pointer.
        const TALLEST: f32 = 40.0;
        const GAP: f32 = 2.0;
        let (window, pointer) = (self.window, self.pointer);
        let Some(menu) = &mut self.popup else { return };
        let at = (menu.x, menu.y);
        if control.h > TALLEST || menu.above.is_some() || (at != press && at != pointer) {
            return;
        }
        let width = menu.measures.width;
        menu.x = if control.x + width > window.0 { control.x + control.w - width } else { control.x };
        menu.y = control.y + control.h + GAP;
        // Pushed up for want of room, it would cover the control.
        if menu.area(window).y < menu.y {
            menu.above = Some(control.y - GAP);
        }
    }

    /// The menu of the indentation in the status bar.
    fn indent_rows(&self) -> Vec<MenuItem> {
        let pane = self.workspace.active_pane();
        let settings = self.editor_settings(pane);
        let row = |label: &'static str, overrides: EditorOverrides, on| {
            MenuItem::new(tr(label), Command::Indentation(overrides)).checked(on)
        };
        let spaces = |size| EditorOverrides { use_tabs: Some(false), indent_size: Some(size), ..Default::default() };
        let width = |size| EditorOverrides { tab_width: Some(size), ..Default::default() };
        vec![
            row("Indent: 2 spaces", spaces(2), !settings.use_tabs && settings.indent_size == 2),
            row("Indent: 4 spaces", spaces(4), !settings.use_tabs && settings.indent_size == 4),
            row("Indent: Tabs", EditorOverrides { use_tabs: Some(true), ..Default::default() }, settings.use_tabs),
            row("Tab width: 2", width(2), settings.tab_width == 2).ruled(),
            row("Tab width: 4", width(4), settings.tab_width == 4),
            row("Tab width: 8", width(8), settings.tab_width == 8),
        ]
    }

    fn ending_rows(&self) -> Vec<MenuItem> {
        let crlf = self.workspace.active_editor().is_some_and(|editor| editor.line_ending() == "\r\n");
        vec![
            MenuItem::new("LF", Command::LineEnding(LineEnding::Lf)).checked(!crlf),
            MenuItem::new("CRLF", Command::LineEnding(LineEnding::Crlf)).checked(crlf),
        ]
    }

    /// The encodings a document can be read as, the suggested one first.
    fn encoding_rows(&self) -> Vec<MenuItem> {
        let document = self.workspace.active_document().and_then(|id| self.workspace.core.documents.get(&id));
        let Some(document) = document.filter(|d| d.is_text()) else { return Vec::new() };
        let bytes = document
            .encoding_bytes
            .clone()
            .or_else(|| document.disk_bytes.clone())
            .or_else(|| {
                crate::features::encoding::encode(&document.saved_text, document.saved_format).ok().map(std::sync::Arc::new)
            });
        let suggested = bytes.and_then(|bytes| crate::features::encoding::suggest(&bytes, &self.settings.encoding));
        let mut formats = TextFormat::choices();
        let pinned = suggested.and_then(|format| formats.iter().position(|f| *f == format));
        if let Some(index) = pinned {
            let format = formats.remove(index);
            formats.insert(0, format);
        }
        let current = document.format();
        formats
            .into_iter()
            .enumerate()
            .map(|(index, format)| {
                let mut row = MenuItem::new(encoding_label(format), Command::Encoding(format)).checked(format == current);
                if pinned.is_some() && index == 0 {
                    row.hint = tr("Suggested").into();
                }
                row.rule = pinned.is_some() && index == 1;
                row
            })
            .collect()
    }

    /// Opens the rows of an extension's bar dropdown, as the status bar's own menus open.
    pub(super) fn extension_menu(
        &mut self,
        origin: crate::features::extensions::ui::Origin,
        anchor: Rect,
        items: &[loog_extension_host::components::Entry],
    ) {
        use loog_extension_host::components::Entry;
        fn add(rows: &mut Vec<MenuItem>, items: &[Entry], origin: &crate::features::extensions::ui::Origin) {
            let mut rule = false;
            for entry in items {
                let chosen = |text: &str| {
                    MenuItem::new(text, Command::ExtensionMenu(origin.clone(), text.to_owned()))
                };
                let mut row = match entry {
                    Entry::Separator => {
                        rule = true;
                        continue;
                    }
                    Entry::Item { text, keys, checked } => {
                        let row = chosen(text).hint(keys);
                        match checked {
                            Some(on) => row.checked(*on),
                            None => row,
                        }
                    }
                    Entry::Danger { text } => chosen(text),
                    Entry::Disabled { text } | Entry::Label { text } | Entry::Sub { text, .. } => {
                        chosen(text).enabled(false)
                    }
                };
                row.rule = std::mem::take(&mut rule);
                rows.push(row);
                // A bar menu shows what a submenu holds under its name.
                if let Entry::Sub { items, .. } = entry {
                    add(rows, items, origin);
                }
            }
        }
        let mut rows = Vec::new();
        add(&mut rows, items, &origin);
        if rows.is_empty() {
            return;
        }
        // Words line up when any row can be ticked.
        if rows.iter().any(|row| row.checked.is_some()) {
            for row in &mut rows {
                row.checked.get_or_insert(false);
            }
        }
        let mut popup = list_menu(anchor.x, 0.0, rows);
        popup.above = Some(self.window.1 - STATUS_H - 2.0);
        self.popup = Some(popup);
    }

    /// Opens the menu of a part of the status bar, above it.
    pub(super) fn status_menu(&mut self, part: StatusPart) {
        let rows = match part {
            StatusPart::Indent => self.indent_rows(),
            StatusPart::Encoding => self.encoding_rows(),
            StatusPart::LineEnding => self.ending_rows(),
            StatusPart::Language => return self.open_highlighting(),
            StatusPart::Services => return self.open_language_panel(),
            StatusPart::Zoom => self.zoom_rows(),
            StatusPart::Backdrop => self.backdrop_rows(),
        };
        let Some(anchor) = self.hits.rect_of(&Hit::Status(part)) else { return };
        if rows.is_empty() {
            return;
        }
        let mut popup = list_menu(anchor.x + anchor.w - WIDTH, 0.0, rows);
        popup.above = Some(self.window.1 - STATUS_H - 2.0);
        if let Some(current) = popup.rows.iter().position(|row| row.checked == Some(true)) {
            popup.reveal(current, self.window.1);
        }
        self.popup = Some(popup);
    }
}

fn encoding_label(format: TextFormat) -> String {
    use crate::domain::encoding::Charset;
    let name = match format.charset {
        Charset::Utf16Le => "UTF-16 LE",
        Charset::Utf16Be => "UTF-16 BE",
        Charset::Gb18030 => "GB18030",
        Charset::Windows1252 => "Windows-1252",
        _ => format.charset.name(),
    };
    format!("{name}{}", if format.bom { " BOM" } else { "" })
}
