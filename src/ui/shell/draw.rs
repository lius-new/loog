//! Describes the whole window, and records where each thing in it is.

use crate::features::localization::{tr, tr_dynamic, tr_with};
use super::super::kit::{self, text_top};
use super::super::code::{Composing, Folds};
use super::widgets;
use super::*;
use crate::domain::geometry;
use super::super::icons;
use loog_render::{Color, Font};
use crate::features::git::ChangeKind;
use crate::ui::palette::Choice;
use loog_extension_host::PaletteIcon;

pub(super) const PALETTE_ROWS: usize = 12;
const WINDOW_BUTTON: f32 = 36.0;
/// The source control drawer at the right.
const GIT_W: f32 = 300.0;
const MENU_WIDTH: f32 = 220.0;
const TAB_PADDING: f32 = 12.0;
const TAB_CLOSE: f32 = 22.0;
/// A tab's file icon and the space after it.
const TAB_ICON: f32 = 20.0;
/// What the empty window offers: an icon, a label and what it does.
pub(super) fn welcome() -> [(icondata::Icon, &'static str, Command); 5] {
    [
        (icondata::VsFolderOpened, tr("Open Folder…"), Command::OpenFolder),
        (icondata::VsFile, tr("Open File…"), Command::OpenFiles),
        (icondata::VsNewFile, tr("New File"), Command::NewFile),
        (icondata::VsTerminalCmd, tr("Open Command Palette"), Command::Do(Action::OpenCommandPalette)),
        (icondata::VsSettingsGear, tr("Open Settings"), Command::Do(Action::OpenSettings)),
    ]
}

impl Shell {
    fn sidebar_shown(&self) -> f32 {
        if self.sidebar {
            self.sidebar_width.min(self.window.0 * 0.6)
        } else {
            0.0
        }
    }

    fn git_shown(&self) -> f32 {
        if self.git_open {
            GIT_W.min(self.window.0 * 0.4)
        } else {
            0.0
        }
    }

    /// The terminal panel leaves room for the panes above it.
    pub(super) fn terminal_height(&self) -> f32 {
        let most = (self.window.1 - TITLE_H - STATUS_H - 120.0).max(80.0);
        self.terminals.height.clamp(80.0, most)
    }

    /// Places the panes, so that input and drawing agree on where things are.
    pub(super) fn layout(&mut self) {
        let left = self.sidebar_shown();
        let mut height = (self.window.1 - TITLE_H - STATUS_H).max(1.0);
        if self.terminals.open {
            height = (height - self.terminal_height()).max(1.0);
        }
        self.pane_area = Rect::new(left, TITLE_H, (self.window.0 - left - self.git_shown()).max(1.0), height);
        let area = self.pane_area;
        let outer = geometry::Rect {
            left: area.x,
            top: area.y,
            right: area.x + area.w,
            bottom: area.y + area.h,
        };
        let layout = self.workspace.layout();
        self.sashes = layout.sashes(outer);
        self.views = layout
            .layout(outer)
            .into_iter()
            .map(|(pane, r)| {
                let height = (r.bottom - r.top - TABS_H).max(1.0);
                (pane, Rect::new(r.left, r.top + TABS_H, r.right - r.left, height))
            })
            .collect();
    }

    pub(super) fn paint(&mut self, canvas: &mut Canvas<'_>, info: &FrameInfo<'_>) {
        self.hits.clear();
        self.begin_widgets();
        if !self.terminals.open {
            crate::features::output::hub().observe(false);
        }
        self.draw_title(canvas, info.maximized);
        if self.sidebar {
            self.draw_sidebar(canvas);
        }
        if self.git_open {
            self.draw_git_drawer(canvas);
        }
        self.refresh_matches();
        for pane in leaves(self.workspace.layout()) {
            self.draw_pane(canvas, pane);
        }
        self.draw_find(canvas);
        self.draw_diff(canvas);
        if self.terminals.open {
            let area = self.pane_area;
            let height = self.terminal_height();
            self.draw_dock(canvas, Rect::new(area.x, area.y + area.h, area.w, height));
        }
        for (index, sash) in self.sashes.clone().into_iter().enumerate() {
            let (from, to) = sash.span;
            let (line, grip) = match sash.axis {
                crate::domain::pane_layout::Axis::Horizontal => (
                    Rect::new(sash.position, from, 1.0, to - from),
                    Rect::new(sash.position - 3.0, from, 7.0, to - from),
                ),
                crate::domain::pane_layout::Axis::Vertical => (
                    Rect::new(from, sash.position, to - from, 1.0),
                    Rect::new(from, sash.position - 3.0, to - from, 7.0),
                ),
            };
            let active = self.hover == Some(Hit::Sash(index)) || self.drag == Some(Drag::Sash(index));
            canvas.fill(line, if active { c().accent } else { c().border });
            self.hits.push(grip, Hit::Sash(index));
        }
        self.draw_language(canvas);
        self.draw_status(canvas);
        self.draw_popup(canvas);
        self.draw_palette(canvas);
        self.draw_prompt(canvas);
        self.draw_dialog(canvas);
        self.set_cursor(canvas);
    }

    fn set_cursor(&self, canvas: &mut Canvas<'_>) {
        use loog_render::Cursor;
        let target = match self.drag {
            Some(Drag::Sash(index)) => Some(Hit::Sash(index)),
            Some(Drag::Sidebar) => Some(Hit::SidebarSash),
            Some(Drag::Text(pane)) => Some(Hit::Code(pane)),
            _ => self.hover,
        };
        match target {
            Some(Hit::Code(_)) => canvas.cursor(Cursor::Text),
            Some(Hit::SidebarSash) => canvas.cursor(Cursor::ResizeHorizontal),
            Some(Hit::Sash(index)) => match self.sashes.get(index).map(|s| s.axis) {
                Some(crate::domain::pane_layout::Axis::Horizontal) => {
                    canvas.cursor(Cursor::ResizeHorizontal)
                }
                Some(_) => canvas.cursor(Cursor::ResizeVertical),
                None => {}
            },
            _ => {}
        }
    }

    fn hovered(&self, target: Hit) -> bool {
        self.hover == Some(target)
    }

    /// The project button, the path of the file being edited, and the window's
    /// own buttons.
    fn draw_title(&mut self, canvas: &mut Canvas<'_>, maximized: bool) {
        let width = self.window.0;
        let bar = Rect::new(0.0, 0.0, width, TITLE_H);
        canvas.fill(bar, c().sidebar);
        canvas.fill(Rect::new(0.0, TITLE_H - 1.0, width, 1.0), c().border);
        let middle = TITLE_H * 0.5;

        // With a folder open the button carries its initial on a tile; without
        // one the application takes the folder's place.
        let folder = self.explorer.root().map(file_name);
        let name = folder.clone().unwrap_or_else(|| "Loog".into());
        let lead = if folder.is_some() { 3.0 + 18.0 } else { 5.0 + 24.0 };
        let wide = canvas.font(Font::BOLD, |canvas| canvas.text_width(UI_SIZE, &name));
        let button = Rect::new(6.0, middle - 12.0, lead + 7.0 + wide + 7.0 + 12.0 + 8.0, 24.0);
        let lit = self.hovered(Hit::Menu);
        if folder.is_some() {
            canvas.round(button, 6.0, c().accent.with_alpha(if lit { 66 } else { 41 }));
            let tile = Rect::new(button.x + 3.0, middle - 9.0, 18.0, 18.0);
            canvas.round(tile, 4.0, c().accent);
            let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
            let taken = canvas.text_width(11.0, &initial);
            canvas.font(Font::BOLD, |canvas| {
                canvas.text(tile.x + (18.0 - taken) * 0.5, text_top(tile, 11.0), 11.0, c().sidebar, &initial);
            });
        } else {
            canvas.round(button, 6.0, c().text_bright.with_alpha(if lit { 23 } else { 13 }));
            icons::mark(canvas, Rect::new(button.x + 5.0, middle - 8.5, 24.0, 17.0));
        }
        let at = button.x + lead + 7.0;
        canvas.font(Font::BOLD, |canvas| canvas.text(at, text_top(bar, UI_SIZE), UI_SIZE, c().text_bright, &name));
        icons::draw(canvas, icondata::VsChevronDown, button.x + button.w - 14.0, middle, 12.0, c().text_muted);
        self.hits.push(button, Hit::Menu);
        self.draw_path(canvas, button.x + button.w + 8.0, width - WINDOW_BUTTON * 4.0 - 8.0);

        let toggle = Rect::new(width - WINDOW_BUTTON * 4.0, 0.0, WINDOW_BUTTON, TITLE_H - 1.0);
        if self.hovered(Hit::ToggleSidebar) {
            canvas.fill(toggle, c().active_tab);
        }
        let tint = if self.sidebar { c().text_soft } else { c().text_dim };
        icons::draw(canvas, icondata::VsLayoutSidebarLeft, toggle.x + 18.0, middle, 15.0, tint);
        self.hits.push(toggle, Hit::ToggleSidebar);

        for (index, target) in [Hit::Minimize, Hit::Maximize, Hit::CloseWindow].into_iter().enumerate() {
            let button = Rect::new(width - WINDOW_BUTTON * (3 - index) as f32, 0.0, WINDOW_BUTTON, TITLE_H - 1.0);
            if self.hovered(target) {
                let fill = if target == Hit::CloseWindow { c().error } else { c().active_tab };
                canvas.fill(button, fill);
            }
            let icon = match target {
                Hit::Minimize => icondata::VsChromeMinimize,
                Hit::Maximize if maximized => icondata::VsChromeRestore,
                Hit::Maximize => icondata::VsChromeMaximize,
                _ => icondata::VsChromeClose,
            };
            icons::draw(canvas, icon, button.x + 18.0, middle, 16.0, c().text_soft);
            self.hits.push(button, target);
        }
    }

    /// Where the file being edited is, folder by folder.
    fn draw_path(&mut self, canvas: &mut Canvas<'_>, mut x: f32, limit: f32) {
        let Some(path) = self.workspace.active_path() else { return };
        let shown = self.explorer.root().and_then(|root| path.strip_prefix(root).ok()).unwrap_or(path);
        // The separator after a drive is not a folder of its own.
        let parts: Vec<String> = shown
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .filter(|part| part != "\\" && part != "/")
            .collect();
        let y = text_top(Rect::new(0.0, 0.0, limit, TITLE_H), UI_SIZE);
        for (index, part) in parts.iter().enumerate() {
            let wide = canvas.text_width(UI_SIZE, part);
            let last = index + 1 == parts.len();
            let icon = if last { 20.0 } else { 0.0 };
            if x + wide + icon > limit {
                break;
            }
            if last {
                icons::file(canvas, part, x + 7.0, TITLE_H * 0.5, 14.0, c().text_muted);
                x += icon;
            }
            let color = if last { c().text_soft } else { c().text_dim };
            canvas.text(x, y, UI_SIZE, color, part);
            x += wide;
            if !last {
                icons::draw(canvas, icondata::VsChevronRight, x + 9.0, TITLE_H * 0.5, 12.0, c().text_faint);
                x += 18.0;
            }
        }
    }

    fn draw_sidebar(&mut self, canvas: &mut Canvas<'_>) {
        let width = self.sidebar_shown();
        let area = Rect::new(0.0, TITLE_H, width, self.window.1 - TITLE_H - STATUS_H);
        canvas.fill(area, c().sidebar);
        // The search section sits under the tree, shut until asked for.
        let searching = self.side == Side::Search;
        let head_h = 24.0;
        let section = if searching { (area.h * 0.65).floor() } else { head_h };
        let head = Rect::new(0.0, area.y + area.h - section, width, head_h);
        canvas.fill(Rect::new(0.0, head.y, width, 1.0), c().border);
        if self.hover == Some(Hit::SideTab(Side::Search)) {
            canvas.fill(head, c().active_line);
        }
        chevron(canvas, 14.0, head.y + head_h * 0.5, searching);
        canvas.text(26.0, text_top(head, UI_SIZE), UI_SIZE, c().text_muted, tr("Search"));
        self.hits.push(head, Hit::SideTab(Side::Search));
        if searching {
            self.draw_search(canvas, Rect::new(0.0, head.y + head_h, width, section - head_h));
        }

        let tree = Rect::new(0.0, area.y, width, area.h - section);
        self.hits.push(tree, Hit::TreeArea);
        let Some(root) = self.explorer.root() else {
            let button = Rect::new(12.0, tree.y + 8.0, width - 24.0, 28.0);
            let fill = if self.hovered(Hit::OpenFolder) { c().active_tab } else { c().surface };
            canvas.round(button, 4.0, fill);
            icons::draw(canvas, icondata::VsFolderOpened, button.x + 16.0, button.y + 14.0, 14.0, c().text_muted);
            canvas.text(button.x + 30.0, text_top(button, UI_SIZE), UI_SIZE, c().text, tr("Open Folder…"));
            self.hits.push(button, Hit::OpenFolder);
            self.draw_sidebar_edge(canvas, area);
            return;
        };
        let title = file_name(root);
        let top = Rect::new(0.0, tree.y + 2.0, width, ROW_H);
        chevron(canvas, 14.0, top.y + ROW_H * 0.5, true);
        canvas.font(Font::BOLD, |canvas| {
            canvas.text_fit(26.0, text_top(top, UI_SIZE), width - 34.0, UI_SIZE, c().text, &title);
        });

        let list = Rect::new(0.0, top.y + ROW_H, width, (tree.h - ROW_H - 2.0).max(0.0));
        let first = (self.explorer.scroll / ROW_H).floor() as usize;
        let last = (((self.explorer.scroll + list.h) / ROW_H).ceil() as usize).min(self.explorer.rows.len());
        let active = self.workspace.active_path().map(Path::to_path_buf);
        let changes = self.git.repository().cloned();
        // The repository's root comes back in Windows' verbatim form, which the
        // tree's paths are not in.
        let top_of_changes = changes.as_ref().map(|repository| {
            let path = repository.worktree_root.to_string_lossy();
            PathBuf::from(path.strip_prefix(r"\\?\").unwrap_or(&path))
        });
        canvas.clip(list, |canvas| {
            for index in first..last {
                let row = &self.explorer.rows[index];
                let r = Rect::new(0.0, list.y + index as f32 * ROW_H - self.explorer.scroll, width, ROW_H);
                if self.explorer.selected.as_ref() == Some(&row.path) && self.focus == Focus::Tree {
                    canvas.fill(r, c().selection);
                } else if active.as_deref() == Some(row.path.as_path()) {
                    canvas.fill(r, c().active_tab);
                } else if self.hover == Some(Hit::Tree(index)) {
                    canvas.fill(r, c().active_line);
                }
                // One guide under each folder the row is inside.
                for depth in 0..=row.depth {
                    canvas.fill(Rect::new(14.0 + depth as f32 * 12.0, r.y, 1.0, r.h), c().border);
                }
                let x = 18.0 + row.depth as f32 * 12.0;
                let middle = r.y + r.h * 0.5;
                let change = changes.as_ref().and_then(|repository| {
                    let path = row.path.strip_prefix(top_of_changes.as_ref()?).ok()?;
                    if row.is_dir {
                        return repository.files.keys().any(|file| file.starts_with(path)).then_some(("", c().warning));
                    }
                    let state = repository.files.get(path)?;
                    let kind = if state.worktree == ChangeKind::Unmodified { state.index } else { state.worktree };
                    Some(match kind {
                        ChangeKind::Unmodified => return None,
                        ChangeKind::Added | ChangeKind::Untracked => ("A", Color::rgb(0x4ade80)),
                        ChangeKind::Deleted => ("D", c().error),
                        ChangeKind::Renamed | ChangeKind::Copied => ("R", c().accent),
                        _ => ("M", c().warning),
                    })
                });
                if row.is_dir {
                    chevron(canvas, x + 8.0, middle, row.expanded);
                } else {
                    icons::file(canvas, &row.name, x + 8.0, middle, 16.0, c().text_muted);
                }
                let mut color = if row.is_dir { c().text_soft } else { c().text_muted };
                if let Some((letter, tint)) = change {
                    color = tint;
                    canvas.text(width - 18.0, text_top(r, 11.0), 11.0, tint, letter);
                }
                canvas.text_fit(x + 20.0, text_top(r, UI_SIZE), width - x - 42.0, UI_SIZE, color, &row.name);
            }
        });
        for index in first..last {
            let y = list.y + index as f32 * ROW_H - self.explorer.scroll;
            let top = y.max(list.y);
            let bottom = (y + ROW_H).min(list.y + list.h);
            if bottom > top {
                self.hits.push(Rect::new(0.0, top, width, bottom - top), Hit::Tree(index));
            }
        }
        self.draw_sidebar_edge(canvas, area);
    }

    fn draw_git_drawer(&mut self, canvas: &mut Canvas<'_>) {
        let width = self.git_shown();
        let area = Rect::new(self.window.0 - width, TITLE_H, width, self.window.1 - TITLE_H - STATUS_H);
        canvas.fill(area, c().sidebar);
        canvas.fill(Rect::new(area.x, area.y, 1.0, area.h), c().border);
        let head = Rect::new(area.x, area.y, width, 28.0);
        canvas.font(Font::BOLD, |canvas| {
            canvas.text(area.x + 12.0, text_top(head, UI_SIZE), UI_SIZE, c().text, tr("Source Control"));
        });
        if self.git.repository().is_some() {
            for (index, (what, icon)) in [
                (Sync::Push, icondata::VsArrowUp),
                (Sync::Pull, icondata::VsArrowDown),
                (Sync::Fetch, icondata::VsSync),
            ]
            .into_iter()
            .enumerate()
            {
                let button = Rect::new(area.x + width - 30.0 - index as f32 * 24.0, area.y + 3.0, 22.0, 22.0);
                if self.hovered(Hit::Sync(what)) {
                    canvas.round(button, 4.0, c().active_tab);
                }
                icons::draw(canvas, icon, button.x + 11.0, button.y + 11.0, 14.0, c().text_muted);
                self.hits.push(button, Hit::Sync(what));
            }
        }
        self.draw_git(canvas, Rect::new(area.x, area.y + 28.0, width, area.h - 28.0));
    }

    fn draw_sidebar_edge(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        canvas.fill(Rect::new(area.w - 1.0, area.y, 1.0, area.h), c().border);
        self.hits.push(Rect::new(area.w - 3.0, area.y, 6.0, area.h), Hit::SidebarSash);
    }

    fn draw_pane(&mut self, canvas: &mut Canvas<'_>, pane: PaneId) {
        let Some(area) = self.pane_area_of(pane) else { return };
        let strip = Rect::new(area.x, area.y - TABS_H, area.w, TABS_H);
        // A pane with nothing open has no tabs, so it has no strip either.
        if self.workspace.pane(pane).is_none_or(|state| state.items().is_empty()) {
            canvas.fill(strip, c().bg);
            self.hits.push(strip, Hit::TabStrip(pane));
        } else {
            self.draw_tabs(canvas, pane, strip);
        }
        canvas.fill(area, c().bg);

        match self.workspace.core.pane_page(pane) {
            Some(crate::app::workspace::AppPage::Settings) => {
                return self.draw_settings(canvas, pane, area);
            }
            Some(crate::app::workspace::AppPage::Keymap) => {
                return self.draw_keymap(canvas, pane, area);
            }
            Some(crate::app::workspace::AppPage::Extensions) => {
                return self.draw_extensions(canvas, pane, area);
            }
            _ => {}
        }
        if self.draw_surface(canvas, pane, area) {
            return;
        }
        if self.draw_preview(canvas, pane, area) {
            return;
        }
        if self.workspace.editor(pane).is_none() {
            self.draw_empty(canvas, pane, area);
            return;
        }
        if let Some(error) = self.workspace.pane_open_error(pane) {
            canvas.paragraph(
                Rect::new(area.x + 24.0, area.y + 24.0, area.w - 48.0, area.h - 48.0),
                UI_SIZE,
                c().text_muted,
                loog_render::Align::Start,
                error,
            );
            return;
        }
        let Some(map) = self.display_map(pane) else { return };
        let pins = self.pinned(pane);
        let headers: Vec<usize> = self.blocks(pane).iter().map(|block| block.0).collect();
        let pointed = self.hover == Some(Hit::Gutter(pane));
        let spans = self.spans(pane, &map, &pins);
        let Some(view) = self.view_of(pane) else { return };
        let focused = self.workspace.active_pane() == pane && self.focus == Focus::Text && !self.covered();
        let marks = match &self.find {
            Some(find) if self.workspace.active_pane() == pane => find.matches.clone(),
            _ => Vec::new(),
        };
        let underlines = self.underlines(pane);
        let composing = Composing { text: &self.composing.0, caret: self.composing.1 };
        let settings = self.editor_settings(pane);
        self.code.indent = settings.indent_guides.then_some(settings.indent_size.max(1));
        self.code.tab = settings.tab_width.max(1);
        let Some(editor) = self.workspace.editor(pane) else { return };
        let code = &mut self.code;
        let folds = Folds { headers: &headers, pointed };
        canvas.clip(area, |canvas| {
            let composing = Some(composing);
            code.draw(canvas, &editor, &map, view, &spans, focused, &marks, &underlines, composing, folds);
            code.draw_pinned(canvas, editor.buffer(), &map, view, &spans, &pins);
        });
        let content = code.content_height(&map, area);
        let thumb = kit::thumb(area, content, view.scroll.1);
        let gutter = code.gutter(editor.buffer());
        let line_height = code.line_height;
        self.hits.push(area, Hit::Code(pane));
        self.hits.push(Rect::new(area.x, area.y, gutter, area.h), Hit::Gutter(pane));
        for pin in pins.iter().rev() {
            let top = (area.y + pin.top).max(area.y);
            let height = area.y + pin.top + line_height - top;
            self.hits.push(Rect::new(area.x, top, area.w, height), Hit::Pinned(pane, pin.line));
        }
        if let Some(thumb) = thumb {
            canvas.round(thumb, 3.0, c().thumb());
            self.hits.push(Rect::new(area.x + area.w - 12.0, area.y, 12.0, area.h), Hit::Scrollbar(pane));
        }
    }

    fn draw_empty(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        if self.workspace.pane_count() > 1 && pane != self.workspace.active_pane() {
            return;
        }
        let rows = welcome();
        // The mark, the name in small wide letters, then what to start with.
        // A short window gets the smaller mark.
        let list = rows.len() as f32 * 30.0;
        let full = area.h >= 104.0 + 80.0 + list + 48.0;
        let (mark_w, mark_h, after) = if full { (148.0, 104.0, 38.0) } else { (104.0, 73.0, 20.0) };
        let tall = mark_h + 26.0 + 16.0 + after + list;
        let mut y = area.y + ((area.h - tall) * 0.5).max(8.0);
        let center = area.x + area.w * 0.5;
        canvas.clip(area, |canvas| {
            icons::mark(canvas, Rect::new(center - mark_w * 0.5, y, mark_w, mark_h));
            y += mark_h + 26.0;
            let spaced = 4.0 * canvas.text_width(13.0, "L") + 3.0 * 5.5;
            for (index, letter) in ["L", "O", "O", "G"].into_iter().enumerate() {
                let x = center - spaced * 0.5 + index as f32 * (canvas.text_width(13.0, "L") + 5.5);
                canvas.text(x, y, 13.0, c().text_muted, letter);
            }
            y += 16.0 + after;
        });
        let wide = 320.0_f32.min(area.w - 24.0);
        for (index, (icon, label, _)) in rows.iter().enumerate() {
            let r = Rect::new(center - wide * 0.5, y + index as f32 * 30.0, wide, 28.0);
            if r.y + r.h > area.y + area.h {
                break;
            }
            if self.hovered(Hit::Welcome(index)) {
                canvas.round(r, 6.0, c().surface);
            }
            icons::draw(canvas, icon, r.x + 16.0, r.y + 14.0, 14.0, c().text_muted);
            canvas.text(r.x + 34.0, text_top(r, UI_SIZE), UI_SIZE, c().text, label);
            self.hits.push(r, Hit::Welcome(index));
        }
    }

    fn draw_tabs(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, strip: Rect) {
        canvas.fill(strip, c().sidebar);
        canvas.fill(Rect::new(strip.x, strip.y + strip.h - 1.0, strip.w, 1.0), c().border);
        self.hits.push(strip, Hit::TabStrip(pane));
        let Some(state) = self.workspace.pane(pane) else { return };
        let (items, shown, preview) = (state.items().to_vec(), state.active(), state.preview());
        let mut labels = self.workspace.tab_labels(pane);
        // Loog's own pages are named in the display language; files keep theirs.
        for (view, label) in &mut labels {
            if self.workspace.core.page(*view).is_some() {
                *label = tr_dynamic(label);
            }
        }
        let widths: Vec<f32> = items
            .iter()
            .map(|view| {
                let label = labels.get(view).map_or("", String::as_str);
                (canvas.text_width(UI_SIZE, label) + TAB_PADDING + TAB_ICON + TAB_CLOSE + 8.0).clamp(80.0, 240.0)
            })
            .collect();
        // Slides the strip so that the active tab is in view.
        let mut end = 0.0;
        for (view, width) in items.iter().zip(&widths) {
            end += width;
            if Some(*view) == shown {
                break;
            }
        }
        let mut x = strip.x - (end - strip.w).max(0.0);
        let focused = self.workspace.active_pane() == pane;
        for (view, width) in items.iter().copied().zip(widths) {
            let r = Rect::new(x, strip.y, width, strip.h - 1.0);
            x += width;
            let left = r.x.max(strip.x);
            let right = (r.x + r.w).min(strip.x + strip.w);
            if right <= left {
                continue;
            }
            let active = Some(view) == shown;
            let hovered = self.hovered(Hit::Tab(pane, view)) || self.hovered(Hit::TabClose(pane, view));
            let label = labels.get(&view).map_or("", String::as_str);
            let dirty = self.workspace.is_view_dirty(view);
            // Loog's own pages have their own icons; files have their type's.
            let page = self.workspace.core.page(view).map(|page| match page {
                crate::app::workspace::AppPage::Settings => icondata::VsSettingsGear,
                crate::app::workspace::AppPage::Keymap => icondata::VsRecordKeys,
                crate::app::workspace::AppPage::Extensions => icondata::VsExtensions,
            });
            canvas.clip(strip, |canvas| {
                if active {
                    canvas.fill(Rect::new(r.x, r.y, r.w, strip.h), c().bg);
                    let mark = if focused { c().accent } else { c().border };
                    canvas.fill(Rect::new(r.x, r.y, r.w, 2.0), mark);
                } else if hovered {
                    canvas.fill(r, c().active_line);
                }
                let color = match (active, focused) {
                    (true, true) => c().text_bright,
                    (true, false) => c().text_soft,
                    _ => c().text_dim,
                };
                canvas.fill(Rect::new(r.x + r.w - 1.0, r.y, 1.0, r.h), c().border);
                let from = r.x + TAB_PADDING + TAB_ICON;
                let max = r.w - TAB_PADDING - TAB_ICON - TAB_CLOSE;
                let (cx, cy) = (r.x + TAB_PADDING + 7.0, r.y + r.h * 0.5);
                match page {
                    Some(icon) => icons::draw(canvas, icon, cx, cy, 14.0, color),
                    None => icons::file(canvas, label, cx, cy, 15.0, c().text_muted),
                }
                canvas.text_fit(from, text_top(r, UI_SIZE), max, UI_SIZE, color, label);
                if preview == Some(view) {
                    // A tab the next preview replaces.
                    let used = canvas.text_width(UI_SIZE, label).min(max);
                    canvas.fill(Rect::new(from, r.y + r.h - 6.0, used, 1.0), c().text_faint);
                }
                let (cx, cy) = (r.x + r.w - TAB_CLOSE * 0.5 - 2.0, r.y + r.h * 0.5);
                if self.hovered(Hit::TabClose(pane, view)) {
                    canvas.round(Rect::new(cx - 8.0, cy - 8.0, 16.0, 16.0), 3.0, c().border);
                }
                if hovered || (active && !dirty) {
                    canvas.line(cx - 3.5, cy - 3.5, cx + 3.5, cy + 3.5, 1.0, c().text_muted);
                    canvas.line(cx - 3.5, cy + 3.5, cx + 3.5, cy - 3.5, 1.0, c().text_muted);
                } else if dirty {
                    canvas.circle(cx, cy, 3.5, c().text_soft);
                }
            });
            self.hits.push(Rect::new(left, r.y, right - left, r.h), Hit::Tab(pane, view));
            let close = Rect::new(r.x + r.w - TAB_CLOSE - 2.0, r.y, TAB_CLOSE, r.h);
            if close.x >= strip.x && close.x + close.w <= strip.x + strip.w {
                self.hits.push(close, Hit::TabClose(pane, view));
            }
        }
    }

    fn draw_status(&mut self, canvas: &mut Canvas<'_>) {
        let r = Rect::new(0.0, self.window.1 - STATUS_H, self.window.0, STATUS_H);
        canvas.fill(r, c().sidebar);
        canvas.fill(Rect::new(0.0, r.y, r.w, 1.0), c().border);
        let size = 12.0;
        let y = text_top(r, size);
        let middle = r.y + r.h * 0.5;
        let gear = Rect::new(4.0, r.y, 26.0, r.h);
        if self.hover == Some(Hit::Manage) {
            canvas.fill(gear, c().active_tab);
        }
        icons::draw(canvas, icondata::VsSettingsGear, gear.x + 13.0, middle, 14.0, c().text_muted);
        self.hits.push(gear, Hit::Manage);
        let mut left = 38.0;
        if let Some(branch) = self.branch() {
            let wide = canvas.text_width(size, &branch);
            let area = Rect::new(left - 4.0, r.y, wide + 24.0, r.h);
            if self.hover == Some(Hit::Branch) {
                canvas.fill(area, c().active_tab);
            }
            icons::draw(canvas, icondata::VsSourceControl, left + 6.0, middle, 13.0, c().text_muted);
            canvas.text(left + 16.0, y, size, c().text_muted, &branch);
            self.hits.push(area, Hit::Branch);
            left += wide + 32.0;
        }
        let (errors, warnings) = self.problem_counts();
        let from = left;
        for (icon, count, color) in [
            (icondata::VsError, errors, c().error),
            (icondata::VsWarning, warnings, c().warning),
        ] {
            let tint = if count > 0 { color } else { c().text_dim };
            icons::draw(canvas, icon, left + 6.0, middle, 13.0, tint);
            let text = count.to_string();
            canvas.text(left + 16.0, y, size, c().text_dim, &text);
            left += canvas.text_width(size, &text) + 28.0;
        }
        self.hits.push(Rect::new(from - 4.0, r.y, left - from, r.h), Hit::Problems);
        left += 4.0;
        if let Some(message) = &self.message {
            canvas.text_fit(left, y, r.w * 0.5, size, c().warning, message);
            left += canvas.text_width(size, message).min(r.w * 0.5) + 16.0;
        }
        if !self.session.pending().is_empty() {
            let keys = crate::features::keys::chord::Keystroke::sequence_label(self.session.pending());
            canvas.text(left, y, size, c().text_muted, &keys);
        }
        let placed = widgets::place(&self.widgets.roots);
        let after = self.draw_status_widgets(canvas, &placed.after_status, r, r.w - 12.0);
        let mut edge = self.draw_surface_status(canvas, r, after);
        if let Some(text) = self.status_text() {
            let taken = canvas.text_width(size, &text);
            canvas.text(edge - taken, y, size, c().text_muted, &text);
            edge -= taken + 16.0;
        }
        edge = self.draw_status_widgets(canvas, &placed.before_status, r, edge);
        self.draw_status_widgets(canvas, &placed.middle, r, edge);
        self.draw_overlays(canvas, &placed.overlays);
    }

    /// Where the caret is and what the file is.
    fn status_text(&self) -> Option<String> {
        let editor = self.workspace.active_editor()?;
        let meta = self.workspace.active_meta()?;
        let (row, column) = editor.line_col();
        let ending = if editor.line_ending() == "\r\n" { "CRLF" } else { "LF" };
        let format = self
            .workspace
            .active_document()
            .and_then(|id| self.workspace.core.documents.get(&id))
            .map(|d| d.format().label())
            .unwrap_or_default();
        let mut right = format!(
            "{}    {format}    {ending}    {}",
            tr_with("Ln {line}, Col {column}", &[("line", &(row + 1).to_string()), ("column", &(column + 1).to_string())]),
            meta.lang.display_name()
        );
        let count = editor.selections().len();
        if count > 1 {
            right = format!("{}    {right}", tr_with("{count} cursors", &[("count", &count.to_string())]));
        }
        if meta.read_only {
            right = format!("{}    {right}", tr("Read-Only"));
        }
        Some(right)
    }

    fn draw_popup(&mut self, canvas: &mut Canvas<'_>) {
        let Some(popup) = &self.popup else { return };
        self.hits.push(Rect::new(0.0, 0.0, self.window.0, self.window.1), Hit::Backdrop);
        let height = popup.rows.len() as f32 * 26.0 + 8.0;
        let x = popup.x.min(self.window.0 - MENU_WIDTH - 4.0).max(0.0);
        let y = popup.y.min(self.window.1 - height - 4.0).max(0.0);
        let area = Rect::new(x, y, MENU_WIDTH, height);
        canvas.outline(area, 6.0, 1.0, c().surface, c().border);
        for (index, (label, _)) in popup.rows.iter().enumerate() {
            let r = Rect::new(x + 4.0, y + 4.0 + index as f32 * 26.0, MENU_WIDTH - 8.0, 26.0);
            if popup.selected == Some(index) || self.hover == Some(Hit::MenuRow(index)) {
                canvas.round(r, 4.0, c().selection);
            }
            canvas.text(r.x + 10.0, text_top(r, UI_SIZE), UI_SIZE, c().text, label);
            self.hits.push(r, Hit::MenuRow(index));
        }
    }

    fn draw_palette(&mut self, canvas: &mut Canvas<'_>) {
        let Some(palette) = &self.palette else { return };
        self.hits.push(Rect::new(0.0, 0.0, self.window.0, self.window.1), Hit::Backdrop);
        let width = 600.0_f32.min(self.window.0 - 32.0);
        let x = (self.window.0 - width) * 0.5;
        let top = TITLE_H + 8.0;
        let count = palette.shown.len().saturating_sub(palette.top).min(PALETTE_ROWS);
        let noted = palette.session.as_ref().is_some_and(|s| s.note.is_some());
        let foot = if noted { 24.0 } else { 0.0 };
        // A strip of keys under the list.
        const HINTS: f32 = 28.0;
        let area = Rect::new(x, top, width, 48.0 + count as f32 * 28.0 + foot + HINTS);
        canvas.outline(area, 8.0, 1.0, c().surface, c().border);
        let hints = Rect::new(x, area.y + area.h - HINTS, width, HINTS);
        canvas.fill(Rect::new(x, hints.y, width, 1.0), c().border);
        let keys = tr("↑ ↓ select    Enter run    Esc close");
        canvas.text(x + 14.0, text_top(hints, 11.0), 11.0, c().text_dim, keys);
        let total = format!("{} / {}", palette.shown.len(), palette.items.len());
        let taken = canvas.text_width(11.0, &total);
        canvas.text(x + width - 14.0 - taken, text_top(hints, 11.0), 11.0, c().text_dim, &total);
        self.hits.push(area, Hit::Palette);
        let session = palette.session.as_ref();
        // The steps taken stand before the field; what the session is doing after it.
        icons::draw(canvas, icondata::VsTerminalCmd, x + 18.0, top + 23.0, 15.0, c().accent);
        let mut left = x + 34.0;
        for tag in session.map(|s| s.tags.as_slice()).unwrap_or_default() {
            let w = canvas.text_width(12.0, tag).min(width / 4.0);
            let r = Rect::new(left, top + 8.0, w + 16.0, 30.0);
            canvas.outline(r, 4.0, 1.0, c().bg, c().border);
            canvas.text_fit(r.x + 8.0, text_top(r, 12.0), w + 1.0, 12.0, c().text_dim, tag);
            left += r.w + 4.0;
        }
        let field = Rect::new(left, top + 8.0, x + width - 8.0 - left, 30.0);
        palette.field.draw(canvas, field, &palette.placeholder);
        if foot > 0.0 {
            let note = session.and_then(|s| s.note.as_deref()).unwrap_or_default();
            let y = hints.y - foot + 4.0;
            canvas.text_fit(x + 18.0, y, width - 36.0, 12.0, c().text_dim, note);
        }
        let inactive = session.is_some_and(|s| s.inactive);
        for index in 0..count {
            let row = palette.top + index;
            let item = &palette.items[palette.shown[row]];
            let r = Rect::new(x + 8.0, top + 44.0 + index as f32 * 28.0, width - 16.0, 28.0);
            if (palette.selected == row && !inactive) || self.hover == Some(Hit::PaletteRow(row)) {
                canvas.round(r, 4.0, c().selection);
            }
            let y = text_top(r, UI_SIZE);
            let choice = session.and_then(|s| s.choices.get(palette.shown[row]));
            let mut left = r.x + 10.0;
            let mut title = item.title.clone();
            let mut color = c().text;
            let mut group = None;
            let mut action = None;
            if let Some(choice) = choice {
                left += f32::from(choice.depth) * 14.0;
                if let Some(expanded) = choice.expanded {
                    canvas.text(left, y, UI_SIZE, c().text_dim, if expanded { "▾" } else { "▸" });
                    left += 16.0;
                }
                if choice.icon == Some(PaletteIcon::Folder) {
                    title.push('/');
                }
                if choice.dim {
                    color = c().text_faint;
                }
                // A group is named once, at the end of its first row.
                let before = index.checked_sub(1).map(|_| palette.shown[row - 1]);
                let previous = before.and_then(|at| session.and_then(|s| s.choices.get(at)));
                if previous.is_none_or(|previous| previous.group != choice.group) {
                    group = choice.group.as_deref();
                }
                let hovered = matches!(self.hover, Some(Hit::PaletteRow(at) | Hit::PaletteAction(at)) if at == row);
                action = choice.action.as_deref().filter(|_| hovered);
            }
            let mut right = r.x + r.w - 10.0;
            let mut mark = None;
            // A command wears the initial of where it comes from.
            if matches!(item.choice, Choice::Run(_) | Choice::Extension(_)) {
                let source = item.detail.split(['.', ':']).next().unwrap_or_default();
                let initial: String = source.chars().take(1).flat_map(char::to_uppercase).collect();
                let chip = Rect::new(left, r.y + 6.0, 16.0, 16.0);
                canvas.round(chip, 4.0, c().accent.with_alpha(36));
                let wide = canvas.text_width(10.0, &initial);
                canvas.text(chip.x + (16.0 - wide) * 0.5, text_top(chip, 10.0), 10.0, c().accent, &initial);
                left += 24.0;
            }
            if let Some(hint) = action {
                let w = canvas.text_width(12.0, hint) + 16.0;
                let at = Rect::new(right - w + 6.0, r.y + 3.0, w, r.h - 6.0);
                canvas.outline(at, 4.0, 1.0, c().surface, c().border);
                canvas.text(at.x + 8.0, y, 12.0, c().text_dim, hint);
                right = at.x - 8.0;
                mark = Some(at);
            }
            // Each key of a shortcut on its own cap.
            if !item.shortcut.is_empty() {
                for key in item.shortcut.rsplit(['+', ' ']).filter(|key| !key.is_empty()) {
                    let wide = canvas.text_width(11.0, key) + 10.0;
                    let cap = Rect::new(right - wide, r.y + 5.0, wide, 18.0);
                    canvas.outline(cap, 4.0, 1.0, c().bg, c().border);
                    canvas.text(cap.x + 5.0, text_top(cap, 11.0), 11.0, c().text_muted, key);
                    right -= wide + 4.0;
                }
                right -= 8.0;
            }
            for end in [group].into_iter().flatten() {
                if !end.is_empty() {
                    let w = canvas.text_width(12.0, end);
                    canvas.text(right - w, y, 12.0, c().text_dim, end);
                    right -= w + 12.0;
                }
            }
            let room = right - left;
            canvas.text_fit(left, y, room, UI_SIZE, color, &title);
            let used = canvas.text_width(UI_SIZE, &title) + 16.0;
            if room - used > 40.0 {
                canvas.text_fit(left + used, y, room - used, 12.0, c().text_faint, &item.detail);
            }
            self.hits.push(r, Hit::PaletteRow(row));
            if let Some(mark) = mark {
                self.hits.push(mark, Hit::PaletteAction(row));
            }
        }
    }

    fn draw_dialog(&mut self, canvas: &mut Canvas<'_>) {
        let Some(dialog) = &self.dialog else { return };
        let whole = Rect::new(0.0, 0.0, self.window.0, self.window.1);
        canvas.fill(whole, c().shade());
        self.hits.push(whole, Hit::Backdrop);
        let width = 420.0_f32.min(self.window.0 - 32.0);
        let area = Rect::new((self.window.0 - width) * 0.5, (self.window.1 - 140.0) * 0.4, width, 140.0);
        canvas.outline(area, 8.0, 1.0, c().surface, c().border);
        self.hits.push(area, Hit::Palette);
        canvas.text_fit(area.x + 20.0, area.y + 18.0, width - 40.0, 15.0, c().text_bright, &dialog.title);
        canvas.text_fit(area.x + 20.0, area.y + 50.0, width - 40.0, UI_SIZE, c().text_muted, &dialog.message);
        let mut right = area.x + width - 16.0;
        for (index, (label, _)) in dialog.buttons.iter().enumerate().rev() {
            let w = canvas.text_width(UI_SIZE, label) + 28.0;
            let r = Rect::new(right - w, area.y + area.h - 44.0, w, 28.0);
            right -= w + 8.0;
            let selected = dialog.selected == index;
            let fill = if selected {
                c().accent
            } else if self.hover == Some(Hit::DialogButton(index)) {
                c().active_tab
            } else {
                c().bg
            };
            canvas.outline(r, 4.0, 1.0, fill, c().border);
            let color = if selected { c().on_accent } else { c().text };
            canvas.text(r.x + 14.0, text_top(r, UI_SIZE), UI_SIZE, color, label);
            self.hits.push(r, Hit::DialogButton(index));
        }
    }
}

/// The arrow of a folder, pointing right or down.
fn chevron(canvas: &mut Canvas<'_>, x: f32, y: f32, open: bool) {
    let icon = if open { icondata::VsChevronDown } else { icondata::VsChevronRight };
    icons::draw(canvas, icon, x, y, 14.0, c().text_dim);
}
