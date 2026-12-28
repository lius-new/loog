//! The pop-up menus: what each one offers, and drawing them.

use super::*;
use super::super::icons;
use super::controls::theme;
use super::files::Naming;
use loog_render::Key;
use crate::domain::encoding::TextFormat;
use crate::domain::recent::RecentId;
use crate::features::settings::editing::EditorOverrides;
use loog_editor_core::text::LineEnding;
use loog_ui::surfaces::{menu_entry, menu_rule, MenuEntry, ENTRY_HEIGHT, RULE_HEIGHT};

const WIDTH: f32 = 288.0;
const PADDING: f32 = 4.0;

/// The measures of a menu; each kind keeps the ones it has always had.
#[derive(Clone, Copy, Default)]
enum Look {
    /// The lists of the title bar and the status bar.
    #[default]
    List,
    /// The menu of a tab or of the file tree: compact rows.
    Context,
    /// The menu of the text.
    Editor,
}

struct Measures {
    width: f32,
    row: f32,
    rule: f32,
    /// What a row is in from the sides of the menu.
    side: f32,
    /// What a rule is in from them.
    rule_side: f32,
    radius: f32,
}

impl Look {
    fn measures(self) -> Measures {
        let (width, row, rule, side, rule_side, radius) = match self {
            Look::List => (WIDTH, ENTRY_HEIGHT, RULE_HEIGHT, PADDING, PADDING, 8.0),
            Look::Context => (232.0, 22.0, 5.0, PADDING, 10.0, 8.0),
            Look::Editor => (230.0, 28.0, 0.0, PADDING, PADDING, 8.0),
        };
        Measures { width, row, rule, side, rule_side, radius }
    }
}
/// The room of the button that takes a row off its list.
const REMOVE: f32 = 22.0;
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
    remove: Option<RecentId>,
}

impl MenuItem {
    pub(crate) fn new(label: impl Into<String>, command: Command) -> MenuItem {
        MenuItem { label: label.into(), command: Some(command), ..Default::default() }
    }

    fn icon(mut self, icon: icondata::Icon) -> Self {
        self.glyph = Glyph::Icon(icon);
        self
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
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

    fn takes_press(&self) -> bool {
        !self.disabled && (self.command.is_some() || self.folder.is_some())
    }
}

pub(crate) struct Popup {
    look: Look,
    pub(crate) x: f32,
    pub(crate) y: f32,
    /// The lower edge the menu stands on, for one that opens upwards.
    pub(crate) above: Option<f32>,
    pub(crate) rows: Vec<MenuItem>,
    pub(crate) selected: Option<usize>,
    /// The first row shown, of a list longer than the window.
    scroll: usize,
    /// The row whose folder is listed beside this menu, and that list.
    pub(crate) child: Option<(usize, Box<Popup>)>,
}

impl Popup {
    pub(crate) fn new(x: f32, y: f32, rows: Vec<MenuItem>) -> Popup {
        Popup { look: Look::List, x, y, above: None, rows, selected: None, scroll: 0, child: None }
    }

    /// A menu at the pointer, of compact rows.
    pub(super) fn context(x: f32, y: f32, rows: Vec<MenuItem>) -> Popup {
        Popup::new(x, y, rows).looking(Look::Context)
    }

    fn looking(mut self, look: Look) -> Popup {
        self.look = look;
        self
    }

    /// The rows that fit in a window this high.
    fn fitting(&self, window: f32) -> std::ops::Range<usize> {
        let room = window - TITLE_H - STATUS_H - PADDING * 2.0;
        let measures = self.look.measures();
        let mut used = 0.0;
        let first = self.scroll.min(self.rows.len().saturating_sub(1));
        let mut end = first;
        for row in &self.rows[first..] {
            used += measures.row + if row.rule { measures.rule } else { 0.0 };
            if used > room {
                break;
            }
            end += 1;
        }
        first..end.max(first + 1).min(self.rows.len())
    }

    fn height_of(look: Look, rows: &[MenuItem]) -> f32 {
        let measures = look.measures();
        rows.iter().map(|row| measures.row + if row.rule { measures.rule } else { 0.0 }).sum::<f32>()
            + PADDING * 2.0
    }

    /// Where the menu is drawn in a window of this size.
    pub(crate) fn area(&self, window: (f32, f32)) -> Rect {
        let height = Self::height_of(self.look, &self.rows[self.fitting(window.1)]);
        let width = self.look.measures().width;
        // A menu at the pointer turns to its other side where it would not fit.
        let flips = matches!(self.look, Look::Context);
        let x = if flips && self.x + width > window.0 { self.x - width } else { self.x };
        let y = if flips && self.y + height > window.1 { self.y - height } else { self.y };
        let inset = if matches!(self.look, Look::List) { 4.0 } else { 0.0 };
        let x = x.min(window.0 - width - inset).max(inset);
        let y = match self.above {
            Some(edge) => (edge - height).max(inset),
            None => y.min(window.1 - height - inset).max(inset),
        };
        Rect::new(x, y, width, height)
    }

    /// Scrolls so that `row` is in sight.
    fn reveal(&mut self, row: usize, window: f32) {
        self.scroll = self.scroll.min(row);
        while !self.fitting(window).contains(&row) && self.scroll < row {
            self.scroll += 1;
        }
    }

    pub(crate) fn level(&self, depth: usize) -> Option<&Popup> {
        match depth {
            0 => Some(self),
            _ => self.child.as_ref()?.1.level(depth - 1),
        }
    }

    pub(crate) fn level_mut(&mut self, depth: usize) -> Option<&mut Popup> {
        match depth {
            0 => Some(self),
            _ => self.child.as_mut()?.1.level_mut(depth - 1),
        }
    }

    /// The innermost list, which the keys move in.
    pub(crate) fn depth(&self) -> usize {
        self.child.as_ref().map_or(0, |(_, child)| 1 + child.depth())
    }
}

fn tile_color(name: &str) -> Color {
    let theme = c();
    let colors = [theme.accent, theme.warning, theme.error, Color::rgb(theme.ansi[2])];
    colors[name.bytes().map(usize::from).sum::<usize>() % colors.len()]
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
        self.popup = Some(Popup::new(6.0, TITLE_H + 2.0, rows));
    }

    /// The menu of the gear.
    pub(super) fn manage_menu(&mut self) {
        let rows = vec![
            self.entry("Settings", Action::OpenSettings).icon(icondata::VsSettingsGear),
            self.entry("Extensions", Action::OpenExtensions).icon(icondata::VsExtensions),
            self.entry("Keyboard Shortcuts", Action::OpenKeymap).icon(icondata::BsKeyboard),
            self.entry("Command Palette", Action::OpenCommandPalette).icon(icondata::VsTerminalCmd).ruled(),
        ];
        let mut popup = Popup::new(4.0, 0.0, rows);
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
        ];
        self.popup = Some(Popup::new(x, y, rows).looking(Look::Editor));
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
        rows.push(row("Rename", Command::Name(Naming::Rename(target.clone()))).enabled(item).ruled());
        rows.push(row("Delete", Command::Delete(target.clone())).enabled(item));
        let name = target.to_string_lossy().to_lowercase();
        if !is_dir && crate::features::markdown::is_markdown_path(&target) {
            rows.push(row("Preview Markdown", Command::Preview(target)).ruled());
        } else if !is_dir && name.ends_with(".svg") {
            rows.push(row("Toggle SVG Preview", Command::Preview(target)).ruled());
        }
        self.popup = Some(Popup::new(x, y, rows).looking(Look::Context));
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
        self.popup = Some(Popup::new(x, y, rows).looking(Look::Context));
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
        self.popup = Some(Popup::new(anchor.x, TITLE_H + 2.0, rows));
    }

    /// Opens the folder of a row beside its menu, and closes what was opened
    /// from deeper ones.
    pub(super) fn list_beside(&mut self, depth: usize, index: usize) {
        let window = self.window;
        let current = self.path_in_front();
        let Some(level) = self.popup.as_mut().and_then(|popup| popup.level_mut(depth)) else { return };
        let Some(folder) = level.rows.get(index).and_then(|row| row.folder.clone()) else {
            level.child = None;
            return;
        };
        if level.child.as_ref().is_some_and(|(open, _)| *open == index) {
            return;
        }
        let area = level.area(window);
        let before: f32 = Popup::height_of(level.look, &level.rows[level.fitting(window.1).start..index]) - PADDING * 2.0;
        let right = area.x + area.w - 2.0;
        let x = if right + WIDTH + 4.0 <= window.0 { right } else { area.x - WIDTH + 2.0 };
        let rows = folder_rows(&folder, current.as_deref());
        level.child = Some((index, Box::new(Popup::new(x, area.y + before, rows))));
    }

    pub(super) fn press_menu_row(&mut self, depth: usize, index: usize) {
        let row = self.popup.as_ref().and_then(|p| p.level(depth)).and_then(|p| p.rows.get(index));
        let Some(row) = row.filter(|row| row.takes_press()) else { return };
        if row.folder.is_some() {
            return self.list_beside(depth, index);
        }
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
        let depth = popup.depth();
        // A list opened by the pointer takes the keys once one of its rows is chosen.
        let depth = if depth > 0 && popup.level(depth).is_some_and(|p| p.selected.is_none()) && key != Key::Right {
            depth - 1
        } else {
            depth
        };
        let Some(level) = popup.level_mut(depth) else { return false };
        let count = level.rows.len();
        match key {
            Key::Down | Key::Up => {
                let down = key == Key::Down;
                let mut at = level.selected.unwrap_or(if down { count - 1 } else { 0 });
                for _ in 0..count {
                    at = if down { (at + 1) % count } else { (at + count - 1) % count };
                    if level.rows[at].takes_press() {
                        level.selected = Some(at);
                        level.reveal(at, window);
                        break;
                    }
                }
            }
            Key::Right => {
                if let Some(index) = level.selected {
                    self.list_beside(depth, index);
                    let inner = self.popup.as_mut().and_then(|p| p.level_mut(depth + 1));
                    if let Some(inner) = inner {
                        inner.selected = Some(0);
                    }
                }
            }
            Key::Left => {
                if let Some(outer) = depth.checked_sub(1).and_then(|d| popup.level_mut(d)) {
                    outer.child = None;
                }
            }
            Key::Enter => {
                if let Some(index) = level.selected {
                    self.press_menu_row(depth, index);
                }
            }
            Key::Escape => self.popup = None,
            _ => return false,
        }
        true
    }

    pub(super) fn scroll_menu(&mut self, x: f32, y: f32, rows: isize) -> bool {
        let window = self.window;
        let Some(popup) = &mut self.popup else { return false };
        for depth in (0..=popup.depth()).rev() {
            let Some(level) = popup.level_mut(depth) else { continue };
            if !level.area(window).contains(x, y) {
                continue;
            }
            let shown = level.fitting(window.1).len();
            let most = level.rows.len().saturating_sub(shown) as isize;
            level.scroll = (level.scroll as isize + rows).clamp(0, most) as usize;
            level.child = None;
            break;
        }
        true
    }

    pub(super) fn draw_popup(&mut self, canvas: &mut Canvas<'_>) {
        if self.popup.is_none() {
            return;
        }
        self.hits.push(Rect::new(0.0, 0.0, self.window.0, self.window.1), Hit::Backdrop);
        loog_ui::surfaces::block(&mut self.controls.ui, loog_ui::core::id("popup"));
        let window = self.window;
        let mut depth = 0;
        while let Some(level) = self.popup.as_ref().and_then(|popup| popup.level(depth)) {
            let area = level.area(window);
            let shown = level.fitting(window.1);
            let marked = [level.selected, level.child.as_ref().map(|(index, _)| *index)];
            let rows: Vec<(usize, MenuItem)> = shown.map(|at| (at, level.rows[at].clone())).collect();
            let look = level.look;
            let measures = look.measures();
            loog_ui::kit::framed(canvas, &theme(), area, measures.radius, c().surface);
            self.hits.push(area, Hit::Panel);
            let mut y = area.y + PADDING;
            for (index, row) in rows {
                if row.rule && measures.rule > 0.0 {
                    let line = Rect::new(area.x + measures.rule_side, y, area.w - measures.rule_side * 2.0, measures.rule);
                    menu_rule(canvas, &self.controls.ui, line);
                    y += measures.rule;
                }
                let r = Rect::new(area.x + measures.side, y, area.w - measures.side * 2.0, measures.row);
                y += measures.row;
                let tight = !matches!(look, Look::List);
                self.draw_menu_row(canvas, depth, index, r, &row, marked.contains(&Some(index)), tight);
            }
            if let Some(level) = self.popup.as_mut().and_then(|popup| popup.level_mut(depth)) {
                let most = level.rows.len().saturating_sub(level.fitting(window.1).len());
                let top = self.controls.row_bar(canvas, &format!("bar menu {depth}"), area, level.scroll, most);
                if top != level.scroll {
                    level.scroll = top;
                    level.child = None;
                }
            }
            depth += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_menu_row(&mut self, canvas: &mut Canvas<'_>, depth: usize, index: usize, r: Rect, row: &MenuItem, marked: bool, tight: bool) {
        let hit = if depth == 0 { Hit::MenuRow(index) } else { Hit::SubRow(depth, index) };
        let name = self.controls.name(hit);
        let room = if row.remove.is_some() { REMOVE } else { 0.0 };
        let entry = MenuEntry {
            label: &row.label,
            hint: &row.hint,
            checked: row.checked,
            disabled: row.disabled,
            submenu: row.folder.is_some(),
            tight,
        };
        let glyph = row.glyph.clone();
        let mut lead = |canvas: &mut Canvas<'_>, at: Rect, ink: Color| {
            let (x, y) = (at.x + at.w * 0.5, at.y + at.h * 0.5);
            match &glyph {
                Glyph::None => {}
                Glyph::Icon(icon) => icons::draw(canvas, *icon, x, y, 14.0, ink.fade(0.75)),
                Glyph::File(name) => icons::file(canvas, name, x, y, 14.0, c().text_muted),
                Glyph::Tile(name, current) => {
                    let tile = Rect::new(x - 9.0, y - 9.0, 18.0, 18.0);
                    let color = if *current { c().accent } else { tile_color(name) };
                    canvas.round(tile, 4.0, color);
                    let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
                    let wide = canvas.text_width(11.0, &initial);
                    canvas.text(tile.x + (18.0 - wide) * 0.5, super::super::kit::text_top(tile, 11.0), 11.0, c().sidebar, &initial);
                }
            }
        };
        let lead: Option<loog_ui::surfaces::Lead<'_>> =
            if matches!(row.glyph, Glyph::None) { None } else { Some(&mut lead) };
        // The row keeps its whole width for the pointer; its words stop short of the button.
        let words = Rect::new(r.x, r.y, r.w - room, r.h);
        menu_entry(canvas, &mut self.controls.ui, name, words, entry, marked, lead);
        if row.takes_press() {
            self.hits.push(words, hit);
        }
        if row.remove.is_some() {
            let cross = Rect::new(r.x + r.w - REMOVE, r.y + 2.0, REMOVE, r.h - 4.0);
            let look = loog_ui::kit::hot(&mut self.controls.ui, loog_ui::kit::place_id(cross, 21), "", cross);
            loog_ui::kit::row_fill(canvas, &self.controls.ui, cross, 4.0, look, None);
            icons::draw(canvas, icondata::VsClose, cross.x + cross.w * 0.5, cross.y + cross.h * 0.5, 12.0, c().text_muted);
            self.hits.push(cross, Hit::MenuForget(index));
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

    /// Opens the menu of a part of the status bar, above it.
    pub(super) fn status_menu(&mut self, part: StatusPart) {
        let rows = match part {
            StatusPart::Indent => self.indent_rows(),
            StatusPart::Encoding => self.encoding_rows(),
            StatusPart::LineEnding => self.ending_rows(),
            StatusPart::Language => return self.open_highlighting(),
        };
        let Some(anchor) = self.hits.rect_of(&Hit::Status(part)) else { return };
        if rows.is_empty() {
            return;
        }
        let mut popup = Popup::new(anchor.x + anchor.w - WIDTH, 0.0, rows);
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
