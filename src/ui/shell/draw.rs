//! Describes the whole window, and records where each thing in it is.

use super::search_panel::SearchTool;
use super::git_gutter::PeekHit;
use loog_extension_host::{PaletteActivity, PaletteChoice, PaletteMode};
use loog_ui::core::Ui;
use loog_ui::kit::disclosure_of;
use super::controls::inks;
use super::history_detail::wrap;
use loog_ui::thread::tree_rows_guided;
use super::sticky::guides_pointed;
use loog_ui::surfaces::{hover_panel, tab_strip_with};
use crate::ui::code::Code;
use loog_ui::display::{folding_within, scroll_bar_over};
use loog_ui::effects::ScrollFade;
use loog_ui::overlay::Side as PanelSide;
use loog_ui::surfaces::{docked, Docked};
use loog_ui::kit::Mark;
use loog_ui::core::id;
use loog_ui::forms::Variant;
use loog_ui::surfaces::{heading, modal};
use crate::features::localization::{tr, tr_dynamic, tr_with};
use super::super::kit::text_top;
use super::super::code::{Composing, Folds};
use super::*;
use crate::domain::geometry;
use super::super::icons;
use loog_render::{Color, Font};
use crate::features::git::ChangeKind;
use crate::ui::palette::Choice;
use loog_extension_host::PaletteIcon;

const WINDOW_BUTTON: f32 = 36.0;
/// A further line of a dialog's verdict.
const VERDICT_LINE: f32 = 18.0;
/// The source control drawer at the right.
const MENU_WIDTH: f32 = 220.0;
const TAB_PADDING: f32 = 12.0;
const TAB_CLOSE: f32 = 22.0;
/// A tab's file icon and the space after it.
const TAB_ICON: f32 = 20.0;

impl Shell {
    /// The sidebar's width while any of it is on screen.
    fn sidebar_shown(&self) -> f32 {
        if self.sidebar || self.panels.sidebar.shown > 0.0 {
            self.sidebar_width.min(self.window.0 * 0.6)
        } else {
            0.0
        }
    }

    fn git_shown(&self) -> f32 {
        if self.git_open || self.panels.git.shown > 0.0 {
            self.git_width.min(self.window.0 * 0.6)
        } else {
            0.0
        }
    }

    /// The terminal panel leaves room for the panes above it.
    pub(super) fn terminal_height(&self) -> f32 {
        let most = (self.window.1 - TITLE_H - STATUS_H - 120.0).max(80.0);
        let resting = self.terminals.height.clamp(80.0, most);
        let full = (self.window.1 - TITLE_H - STATUS_H).max(resting);
        (resting + (full - resting) * self.terminals.covering).round()
    }

    /// Places the panes, so that input and drawing agree on where things are.
    pub(super) fn layout(&mut self) {
        if self.layout_free() {
            return self.layout_panes();
        }
        // The panels are the library's docked ones: they say what room they take.
        let body = Rect::new(0.0, TITLE_H, self.window.0, (self.window.1 - TITLE_H - STATUS_H).max(1.0));
        let width = self.sidebar_width.min(self.window.0 * 0.6);
        let git = self.git_width.min(self.window.0 * 0.6);
        let maximized = self.terminals.maximized;
        let cover = loog_ui::core::id("terminal cover");
        self.terminals.covering = loog_ui::display::opened(&mut self.controls.ui, cover, maximized);
        let dock = self.terminal_height();
        let ui = &mut self.controls.ui;
        self.panels.sidebar = docked(ui, id("panel-sidebar"), body, PanelSide::Left, self.sidebar, width);
        self.panels.git = docked(ui, id("panel-git"), body, PanelSide::Right, self.git_open, git);
        let left = self.panels.sidebar.shown;
        let middle = Rect::new(left, body.y, (body.w - left - self.panels.git.shown).max(1.0), body.h);
        self.panels.dock = docked(ui, id("panel-dock"), middle, PanelSide::Bottom, self.terminals.open, dock);
        let height = (body.h - self.panels.dock.shown).max(1.0);
        self.pane_area = Rect::new(middle.x, TITLE_H, middle.w, height);
        let all = body.h;
        let sidebar = self.sidebar_shown();
        let git = self.git_shown();
        self.free.files = Rect::new(0.0, TITLE_H, sidebar, all);
        self.free.git = Rect::new(self.window.0 - git, TITLE_H, git, all);
        self.layout_panes();
    }

    fn layout_panes(&mut self) {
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
        self.place_merge();
        self.place_editor_heads();
        self.place_blame();
    }

    pub(super) fn paint(&mut self, canvas: &mut Canvas<'_>, info: &FrameInfo<'_>) {
        self.hits.clear();
        self.terminals.grids.clear();
        self.begin_widgets();
        // What is drawn first lies under whatever is open over it.
        let covered = self.covered() || self.notices.open;
        self.controls.ui.cover(covered);
        if !self.terminals.open {
            crate::features::output::hub().observe(false);
        }
        self.draw_title(canvas, info.maximized);
        let panels = self.panels;
        if self.sidebar || panels.sidebar.shown > 0.0 {
            self.in_panel(canvas, panels.sidebar, Self::draw_sidebar);
        }
        if self.git_open || panels.git.shown > 0.0 {
            self.in_panel(canvas, panels.git, Self::draw_git_drawer);
        }
        self.refresh_matches();
        // A maximized panel covers the panes, which are then not drawn.
        let free = self.free.tree.is_some();
        let covered_panes = !free && self.terminals.covering >= 1.0 && self.terminals.open;
        if !covered_panes {
            if self.sync_previews() {
                canvas.animate();
            }
            for pane in leaves(self.workspace.layout()) {
                self.draw_pane(canvas, pane);
            }
            self.draw_find(canvas);
        }
        self.follow_terminal_find();
        if free {
            let area = self.free.dock;
            if area.h > 0.0 {
                canvas.clip(area, |canvas| self.draw_dock(canvas, area));
            }
        } else if self.terminals.open || panels.dock.shown > 0.0 {
            let mut area = self.pane_area;
            let height = self.terminal_height();
            // The panes keep a pixel of their own; a maximized panel takes it too.
            if covered_panes {
                area.h = 0.0;
            }
            // Its top follows the panes down, so it is only cut off, not moved.
            let slid = Docked { shift: (0.0, 0.0), ..panels.dock };
            self.in_panel(canvas, slid, |shell, canvas| {
                canvas.clip(slid.window, |canvas| {
                    shell.draw_dock(canvas, Rect::new(area.x, area.y + area.h, area.w, height));
                });
            });
        }
        if covered_panes {
            self.sashes.clear();
        }
        for (index, sash) in self.sashes.clone().into_iter().enumerate() {
            let (from, to) = sash.span;
            let grip = match sash.axis {
                crate::domain::pane_layout::Axis::Horizontal => Rect::new(sash.position - 3.0, from, 7.0, to - from),
                crate::domain::pane_layout::Axis::Vertical => Rect::new(from, sash.position - 3.0, to - from, 7.0),
            };
            self.hits.push(grip, Hit::Sash(index));
        }
        self.draw_sashes(canvas);
        self.draw_free(canvas);
        self.draw_terminal_map(canvas);
        self.draw_carry(canvas);
        self.draw_change_peek(canvas);
        self.draw_language(canvas);
        self.draw_notice_line(canvas);
        self.draw_status(canvas);
        self.controls.ui.cover(self.covered());
        self.draw_notices(canvas);
        self.controls.ui.cover(false);
        self.controls.floor = if self.covered() { self.controls.ui.nodes().len() } else { 0 };
        // Asked for only while open, so that each opening arrives anew.
        self.draw_hub(canvas);
        self.draw_popup(canvas);
        self.draw_highlighting(canvas);
        self.draw_language_panel(canvas);
        if self.palette.is_some() {
            let p = loog_ui::kit::appearing(&mut self.controls.ui, loog_ui::core::id("palette"));
            loog_ui::kit::settle(canvas, p, 6.0, |canvas| self.draw_palette(canvas));
        }
        self.draw_prompt(canvas);
        self.draw_dialog(canvas);
        self.survey(canvas);
        self.set_cursor(canvas);
    }

    /// The dividers that are dragged, over what lies on both their sides.
    fn draw_sashes(&mut self, canvas: &mut Canvas<'_>) {
        for (index, sash) in self.sashes.clone().into_iter().enumerate() {
            let Some(grip) = self.hits.rect_of(&Hit::Sash(index)) else { continue };
            let stacked = !matches!(sash.axis, crate::domain::pane_layout::Axis::Horizontal);
            let dragged = self.drag == Some(Drag::Sash(index));
            self.controls.sash(canvas, grip, sash.position + 0.5, stacked, dragged);
            self.hits.push(grip, Hit::Sash(index));
        }
        // Each edge with where its line lies in the strip that takes hold of it.
        let edges = [
            (Hit::SidebarSash, Drag::Sidebar, false, 2.5),
            (Hit::GitSash, Drag::GitSash, false, 3.5),
            (Hit::TerminalSash, Drag::TerminalSash, true, 3.5),
            (Hit::SearchTool(SearchTool::Split), Drag::SearchSplit, true, 3.5),
            (Hit::Outline(OutlineHit::Split), Drag::OutlineSplit, true, 3.5),
            (Hit::HistorySash(0), Drag::HistorySash(0), false, 3.5),
            (Hit::HistorySash(1), Drag::HistorySash(1), false, 3.5),
            (Hit::HistorySash(2), Drag::HistorySash(2), true, 3.5),
        ];
        for (hit, drag, stacked, line) in edges {
            let Some(grip) = self.hits.rect_of(&hit) else { continue };
            let mut at = if stacked { grip.y + line } else { grip.x + line };
            // A maximized terminal's edge lies on the title bar's line, not below.
            if hit == Hit::TerminalSash && self.terminals.covering >= 1.0 {
                at -= 1.0;
            }
            let dragged = self.drag == Some(drag);
            self.controls.sash(canvas, grip, at, stacked, dragged);
            // Taken before what lies on either side of it.
            self.hits.push(grip, hit);
        }
    }

    fn set_cursor(&mut self, canvas: &mut Canvas<'_>) {
        use loog_render::Cursor;
        if let Some(map) = &self.terminal_map {
            return canvas.cursor(if map.takes() { Cursor::Move } else { Cursor::NotAllowed });
        }
        if matches!(self.drag, Some(Drag::TerminalTab { to: Some(_), .. })) {
            return canvas.cursor(Cursor::Move);
        }
        let lies = match (self.drag, self.hits.at(self.pointer.0, self.pointer.1)) {
            (Some(Drag::FreeSash(index)), _) => self.free.dividers.get(index).map(|d| d.axis == crate::domain::pane_layout::Axis::Vertical),
            (None, Some(Hit::FreeSash(_, across))) => Some(across),
            _ => None,
        };
        if let Some(across) = lies {
            return canvas.cursor(if across { Cursor::ResizeVertical } else { Cursor::ResizeHorizontal });
        }
        let target = match self.drag {
            Some(Drag::Sash(index)) => Some(Hit::Sash(index)),
            Some(Drag::Sidebar) => Some(Hit::SidebarSash),
            Some(Drag::GitSash) => Some(Hit::GitSash),
            Some(Drag::DiffSash) => Some(Hit::DiffSash),
            Some(Drag::HistorySash(which)) => Some(Hit::HistorySash(which)),
            Some(Drag::SearchSplit) => Some(Hit::SearchTool(SearchTool::Split)),
            Some(Drag::TerminalSash) => Some(Hit::TerminalSash),
            Some(Drag::OutlineSplit) => Some(Hit::Outline(OutlineHit::Split)),
            Some(Drag::TerminalSplit(left, right)) => Some(Hit::TerminalSplitSash(left, right)),
            Some(Drag::Text(pane)) => Some(Hit::Code(pane)),
            Some(Drag::CardText) => Some(Hit::Hover),
            Some(Drag::Reading(place)) => Some(Hit::Reading(place)),
            // What else is dragged keeps the arrow wherever it goes.
            Some(_) => None,
            None => self.hits.at(self.pointer.0, self.pointer.1),
        };
        if self.drag.is_none() && self.controls.on_bar() {
            return canvas.cursor(Cursor::Arrow);
        }
        match target {
            Some(Hit::Code(_)) => canvas.cursor(Cursor::Text),
            // Words to select, and links a click follows; the margins are not words.
            Some(Hit::Reading(place)) => {
                if let Some(shape) = self.preview.readings.get(&place).and_then(|reading| reading.cursor(self.pointer.0, self.pointer.1)) {
                    canvas.cursor(shape);
                }
            }
            Some(Hit::ReadingCopy(..)) => canvas.cursor(Cursor::Pointer),
            Some(Hit::Gutter(pane))
                if self.git_gutter.pointed == Some(pane) || self.on_fold_arrow(pane, self.pointer.0, self.pointer.1) =>
            {
                canvas.cursor(Cursor::Pointer)
            }
            Some(Hit::SidebarSash) => canvas.cursor(Cursor::ResizeHorizontal),
            Some(Hit::SearchTool(SearchTool::Split) | Hit::Outline(OutlineHit::Split) | Hit::TerminalSash | Hit::HistorySash(2)) => canvas.cursor(Cursor::ResizeVertical),
            Some(Hit::HistorySash(_)) => canvas.cursor(Cursor::ResizeHorizontal),
            Some(Hit::GitSash | Hit::DiffSash | Hit::TerminalSplitSash(..)) => canvas.cursor(Cursor::ResizeHorizontal),
            // Words that can be selected.
            Some(Hit::Hover) if self.drag == Some(Drag::CardText) || self.over_card_words() => canvas.cursor(Cursor::Text),
            // What a press does something on, in what is open over the window.
            Some(
                Hit::PickRow(_)
                | Hit::PickClose
                | Hit::HoverAct(_)
                | Hit::QuickFix(_)
                | Hit::Lightbulb
                | Hit::GitPeek(PeekHit::Close | PeekHit::Next | PeekHit::Previous | PeekHit::Discard)
                | Hit::PaletteRow(_)
                | Hit::PaletteAction(_)
                | Hit::MenuRow(_)
                | Hit::SubRow(..)
                | Hit::MenuForget(_)
                | Hit::Highlighting(HighlightHit::ToggleMore | HighlightHit::Install(_) | HighlightHit::Extensions)
                | Hit::Services(_)
                | Hit::DialogButton(_),
            ) => canvas.cursor(Cursor::Pointer),
            Some(Hit::Notice(hit)) if !matches!(hit, notices::NoticeHit::Panel | notices::NoticeHit::Line) => canvas.cursor(Cursor::Pointer),
            // Text to select, or a link a click opens.
            Some(Hit::TerminalGrid(id)) => {
                let linked = self.terminals.handle(id).is_some_and(|terminal| {
                    terminal.snapshot_with_palette(&super::terminal::colors()).link.is_some()
                });
                canvas.cursor(if linked { Cursor::Pointer } else { Cursor::Text });
            }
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

    /// The project button, the path of the file being edited, and the window's
    /// own buttons.
    fn draw_title(&mut self, canvas: &mut Canvas<'_>, maximized: bool) {
        let width = self.window.0;
        let bar = Rect::new(0.0, 0.0, width, TITLE_H);
        canvas.fill(bar, c().sidebar);
        loog_ui::display::rule(canvas, Rect::new(0.0, TITLE_H - 1.0, width, 1.0), c().border);
        let middle = TITLE_H * 0.5;

        // With a folder open the button carries its initial on a tile; without
        // one the application takes the folder's place.
        let folder = self.folder_in_front().as_deref().map(file_name);
        let name = folder.clone().unwrap_or_else(|| "Loog".into());
        let lead = if folder.is_some() { 3.0 + 18.0 } else { 5.0 + 24.0 };
        let wide = canvas.font(Font::BOLD, |canvas| canvas.text_width(UI_SIZE, &name));
        let button = Rect::new(6.0, middle - 12.0, lead + 7.0 + wide + 7.0 + 12.0 + 8.0, 24.0);
        let (rest, lit) = if folder.is_some() {
            (c().accent.with_alpha(41), c().accent.with_alpha(66))
        } else {
            (c().text_bright.with_alpha(13), c().text_bright.with_alpha(23))
        };
        let style = loog_ui::forms::ButtonStyle { fill: Some(rest), hover: Some(lit), ..super::controls::quiet() };
        super::controls::styled_face(canvas, &mut self.controls.ui, button, "", style);
        if folder.is_some() {
            let tile = Rect::new(button.x + 3.0, middle - 9.0, 18.0, 18.0);
            canvas.font(Font::BOLD, |canvas| loog_ui::display::tile(canvas, tile, 4.0, &name, 11.0, c().accent, c().sidebar));
        } else {
            icons::mark(canvas, Rect::new(button.x + 5.0, middle - 8.5, 24.0, 17.0));
        }
        let at = button.x + lead + 7.0;
        canvas.font(Font::BOLD, |canvas| canvas.text(at, text_top(bar, UI_SIZE), UI_SIZE, c().text_bright, &name));
        icons::draw(canvas, icondata::VsChevronDown, button.x + button.w - 14.0, middle, 12.0, c().text_muted);
        self.hits.push(button, Hit::Menu);
        let update = self.draw_update_button(canvas, width - WINDOW_BUTTON * 4.0);
        let restricted = self.draw_restricted(canvas, width - WINDOW_BUTTON * 4.0 - update);
        self.draw_path(canvas, button.x + button.w + 8.0, width - WINDOW_BUTTON * 4.0 - 8.0 - update - restricted);

        let toggle = Rect::new(width - WINDOW_BUTTON * 4.0, 0.0, WINDOW_BUTTON, TITLE_H - 1.0);
        let square = loog_ui::forms::ButtonStyle { radius: Some(0.0), ..super::controls::quiet() };
        super::controls::styled_face(canvas, &mut self.controls.ui, toggle, "", square);
        let tint = if self.sidebar { c().text_soft } else { c().text_dim };
        icons::draw(canvas, icondata::VsLayoutSidebarLeft, toggle.x + 18.0, middle, 15.0, tint);
        self.hits.push(toggle, Hit::ToggleSidebar);

        for (index, target) in [Hit::Minimize, Hit::Maximize, Hit::CloseWindow].into_iter().enumerate() {
            let button = Rect::new(width - WINDOW_BUTTON * (3 - index) as f32, 0.0, WINDOW_BUTTON, TITLE_H - 1.0);
            // The window's buttons sit against its edges, so they light up square.
            let mut ink = c().text_soft;
            if target == Hit::CloseWindow {
                let style = loog_ui::forms::ButtonStyle { hover: Some(c().error), ..square };
                let lit = super::controls::styled_face(canvas, &mut self.controls.ui, button, "", style).glow;
                // Dark ink on the red reads badly in either theme.
                ink = ink.mix(Color::rgb(0xffffff), lit);
            } else {
                super::controls::styled_face(canvas, &mut self.controls.ui, button, "", square);
            }
            let icon = match target {
                Hit::Minimize => icondata::VsChromeMinimize,
                Hit::Maximize if maximized => icondata::VsChromeRestore,
                Hit::Maximize => icondata::VsChromeMaximize,
                _ => icondata::VsChromeClose,
            };
            icons::draw(canvas, icon, button.x + 18.0, middle, 16.0, ink);
            self.hits.push(button, target);
        }
    }

    /// Says which folders nothing runs in, and asks again when clicked. Ends
    /// at `right`; returns the width it took.
    fn draw_restricted(&mut self, canvas: &mut Canvas<'_>, right: f32) -> f32 {
        let declined = self.restricted();
        let Some(first) = declined.first() else { return 0.0 };
        let label = if declined.len() == 1 {
            tr_with("{name} is restricted. Decide again", &[("name", &file_name(first))])
        } else {
            tr_with("{count} folders are restricted. Decide again", &[("count", &declined.len().to_string())])
        };
        let wide = canvas.text_width(UI_SIZE, &label);
        let button = Rect::new(right - wide - 32.0, TITLE_H * 0.5 - 12.0, wide + 24.0, 24.0);
        super::controls::styled_face(canvas, &mut self.controls.ui, button, "", super::controls::quiet());
        canvas.text(button.x + 12.0, text_top(button, UI_SIZE), UI_SIZE, c().warning, &label);
        self.hits.push(button, Hit::Restricted);
        wide + 32.0
    }

    /// Where the file being edited is, folder by folder.
    fn draw_path(&mut self, canvas: &mut Canvas<'_>, x: f32, limit: f32) {
        self.follow_document();
        let Some(path) = self.path_in_front() else { return };
        let root = self.folder_in_front().as_deref().map(plain_path);
        let shown = root.as_deref().and_then(|root| path.strip_prefix(root).ok()).unwrap_or(&path);
        // The separator after a drive is not a folder of its own.
        let parts: Vec<String> = shown
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .filter(|part| part != "\\" && part != "/")
            .collect();
        // The symbols around the caret follow the file.
        let tree = self.outline.tree.clone();
        let symbols: Vec<String> = self
            .symbol_trail()
            .into_iter()
            .filter_map(|node| tree.node(node))
            .map(|node| shortened(super::outline::symbol_name(&node.name)))
            .collect();
        let file = parts.len().wrapping_sub(1);
        let folders = parts.iter().enumerate().map(|(index, part)| loog_ui::surfaces::Crumb {
            name: part,
            lead: if index == file { 20.0 } else { 0.0 },
            ink: if index == file { c().text_soft } else { c().text_dim },
        });
        let named = symbols.iter().map(|name| loog_ui::surfaces::Crumb { name, lead: 0.0, ink: c().text_dim });
        let steps: Vec<_> = folders.chain(named).collect();
        let at = Rect::new(x, 6.0, (limit - x).max(0.0), TITLE_H - 12.0);
        let ui = &mut self.controls.ui;
        let places = loog_ui::surfaces::crumbs(canvas, ui, at, UI_SIZE, limit, &steps, c().text_faint, |canvas, index, x, y| {
            if index == file {
                icons::file(canvas, &parts[index], x, y, 14.0, c().text_muted);
            }
        });
        for (index, place) in places.into_iter().enumerate() {
            let hit = match index.checked_sub(parts.len()) {
                Some(depth) => Hit::Trail(depth),
                None => Hit::Path(parts.len() - 1 - index),
            };
            self.hits.push(place, hit);
        }
    }

    /// The folder of the workspace that what is in front belongs to; a tab
    /// that is no file leaves it with the shown repository.
    pub(super) fn folder_in_front(&self) -> Option<PathBuf> {
        let at = self.path_in_front().or_else(|| self.git.repository().map(|r| plain_path(&r.worktree_root)));
        at.and_then(|path| self.explorer.root_of(&path)).or_else(|| self.explorer.root()).map(Path::to_path_buf)
    }

    /// The path the title bar names. A diff's comes from the repository, in
    /// Windows' verbatim form, which neither the tree nor a reader writes.
    pub(super) fn path_in_front(&self) -> Option<PathBuf> {
        self.workspace.active_path().map(plain_path)
    }

    /// Draws what is in a docked panel. One on its way out takes no presses.
    fn in_panel(
        &mut self,
        canvas: &mut Canvas<'_>,
        panel: Docked,
        draw: impl FnOnce(&mut Self, &mut Canvas<'_>),
    ) {
        let taken = self.hits.len();
        let was = self.controls.ui.look_only(!panel.open);
        panel.draw(canvas, |canvas| draw(self, canvas));
        self.controls.ui.look_only(was);
        if !panel.open {
            self.hits.truncate(taken);
        }
    }

    fn draw_sidebar(&mut self, canvas: &mut Canvas<'_>) {
        let area = self.free.files;
        let width = area.w;
        canvas.fill(area, c().sidebar);
        // The search section sits under the tree, shut until asked for.
        let (section, outline) = self.section_heights(area.h);
        self.draw_outline_section(canvas, Rect::new(area.x, area.y + area.h - outline, width, outline));
        self.draw_search_section(canvas, Rect::new(area.x, area.y + area.h - outline - section, width, section));

        let tree = Rect::new(area.x, area.y, width, (area.h - section - outline).max(0.0));
        self.hits.push(tree, Hit::TreeArea);
        let Some(root) = self.explorer.root() else {
            self.draw_no_folder(canvas, tree);
            self.draw_sidebar_edge(canvas, area);
            return;
        };
        let title = if self.explorer.roots().len() > 1 { tr("Workspace").to_owned() } else { file_name(root) };
        let top = Rect::new(area.x, tree.y + 2.0, width, ROW_H);
        chevron(canvas, &mut self.controls.ui, "side-root", area.x + 14.0, top.y + ROW_H * 0.5, true);
        canvas.font(Font::BOLD, |canvas| {
            canvas.text_fit(area.x + 26.0, text_top(top, UI_SIZE), width - 34.0, UI_SIZE, c().text, &title);
        });
        // A workspace of several folders has no one path; its rows each have.
        if self.explorer.roots().len() == 1 && !self.covered() {
            let target = loog_ui::core::id("side-root-row");
            let root = root.to_path_buf();
            let ui = &mut self.controls.ui;
            ui.pointed(target, &title, top);
            path_tip(canvas, ui, target, Rect::new(area.x + 26.0, top.y, width - 34.0, ROW_H), PanelSide::Right, &root);
        }

        let list = Rect::new(area.x, top.y + ROW_H, width, (tree.h - ROW_H - 2.0).max(0.0));
        self.follow_active_file(list.h);
        let active = self.workspace.active_path().map(Path::to_path_buf);
        let changes = self.git.snapshot.clone();
        // What its repository says of each row that shows.
        let change_of = |row: &crate::ui::explorer::Row| {
            let repository = changes.as_ref()?.repository_for_path(&row.path)?;
            let path = repository.relative_path(&row.path)?;
            if row.is_dir {
                return repository.files.keys().any(|file| file.starts_with(&path)).then_some(("", c().warning));
            }
            let state = repository.files.get(&path)?;
            let kind = if state.worktree == ChangeKind::Unmodified { state.index } else { state.worktree };
            Some(match kind {
                ChangeKind::Unmodified => return None,
                ChangeKind::Added | ChangeKind::Untracked => ("A", Color::rgb(0x4ade80)),
                ChangeKind::Deleted => ("D", c().error),
                ChangeKind::Renamed | ChangeKind::Copied => ("R", c().accent),
                _ => ("M", c().warning),
            })
        };
        // A folder opening or closing shows part of the way.
        let turning = self.explorer.turning().map(|(first, inside, path, closing)| {
            let name = id(&format!("tree fold {closing} {}", path.display()));
            let p = loog_ui::display::fold_progress(&mut self.controls.ui, name, closing);
            (first, inside, closing, p)
        });
        let turning = match turning {
            Some((.., closing, p)) if p == if closing { 0.0 } else { 1.0 } => {
                self.explorer.settle();
                None
            }
            turning => turning.map(|(first, inside, _, p)| (first, inside, p)),
        };
        let rows: &[crate::ui::explorer::Row] = &self.explorer.rows;
        let (selected, focused) = (&self.explorer.selected, self.focus == Focus::Tree);
        let scrolled = self.explorer.scroll;
        let length = rows.len() as f32 * ROW_H;
        // Rows fade towards an end that has more beyond it.
        let fade = self.controls.ui.edge_fade(ScrollFade::BOTH, scrolled, length, list.h);
        // The folders held at the top hide what passes under them: the fade
        // starts below them.
        let pinned = super::sticky::pinned(rows, scrolled, ROW_H);
        let held = pinned.iter().map(|(_, top)| top + ROW_H).fold(0.0, f32::max);
        let under = Rect::new(list.x, list.y + held, list.w, (list.h - held).max(0.0));
        let mark_of = |index: usize| {
            let row = &rows[index];
            if focused && selected.as_ref() == Some(&row.path) {
                Some(Mark::Selected)
            } else if active.as_deref() == Some(row.path.as_path()) {
                Some(Mark::Current)
            } else {
                None
            }
        };
        let branch_of = |index: usize| {
            let row = &rows[index];
            let change = change_of(row);
            let plain = if row.is_dir { c().text_soft } else { c().text_muted };
            loog_ui::thread::Branch {
                depth: row.depth,
                name: &rows[index].name,
                color: change.map_or(plain, |(_, tint)| tint),
                letter: change,
                lead: 0.0,
                detail: "",
            }
        };
        let icon_of = |canvas: &mut Canvas<'_>, ui: &mut Ui, index: usize, x: f32, y: f32| {
            let row = &rows[index];
            if row.is_dir {
                let name = format!("tree {}", row.path.display());
                chevron(canvas, ui, &name, x, y, row.expanded);
            } else {
                icons::file(canvas, &row.name, x, y, 16.0, c().text_muted);
            }
        };
        // The guide of the row in front: the chosen folder's, else the file's
        // that is being looked at.
        let current = selected
            .as_ref()
            .and_then(|path| rows.iter().position(|row| row.is_dir && row.path == *path))
            .or_else(|| active.as_ref().and_then(|path| rows.iter().position(|row| row.path == *path)));
        // A workspace of several folders has no guide of its own at the left.
        let several = self.explorer.roots().len() > 1;
        let covered = self.covered();
        let pointed = guides_pointed(&mut self.controls.ui, "tree guides", tree, covered);
        let guides = super::sticky::Guides::new(
            pointed,
            rows.len(),
            |row| rows[row].depth,
            current.map(|at| (at, rows[at].is_dir && rows[at].expanded)),
            |folder| folder.map(|depth| depth + 1).or((!several).then_some(0)),
        );
        let guide_of = |row: usize, level: usize| if several && level == 0 { None } else { guides.color(row, level) };
        let mut shown = Vec::new();
        let mut tree = |canvas: &mut Canvas<'_>, below: f32| {
            let area = Rect::new(list.x, list.y, list.w, list.h + below);
            shown = tree_rows_guided(canvas, &mut self.controls.ui, loog_ui::core::id("draw-1"), area, ROW_H, rows.len(), &mut self.explorer.scroll, mark_of, branch_of, icon_of, guide_of);
        };
        canvas.clip_fade(under, fade, |canvas| match turning {
            Some((first, inside, p)) => {
                folding_within(canvas, list, list.y + first as f32 * ROW_H - scrolled, inside as f32 * ROW_H, p, tree);
            }
            None => tree(canvas, 0.0),
        });
        // Each row that shows, and where of it can be pointed at.
        let mut seen_rows = Vec::with_capacity(shown.len() + pinned.len());
        for row in shown {
            // What follows a folder part of the way has moved up.
            let mut seen = row.seen;
            if let Some((first, inside, p)) = turning {
                if row.index >= first + inside {
                    seen.y -= inside as f32 * ROW_H * (1.0 - p);
                } else if row.index >= first {
                    continue;
                }
            }
            self.hits.push(seen, Hit::Tree(row.index));
            seen_rows.push((loog_ui::core::id("draw-1"), row.index, row.index, row.at, seen));
        }
        // The held folders, the outer ones over the inner that are pushed out.
        self.tree_pinned.clear();
        for (level, &(index, top)) in pinned.iter().enumerate().rev() {
            let name = loog_ui::core::id(&format!("tree pinned {level}"));
            let at = Rect::new(list.x, list.y + top, list.w, ROW_H);
            let seen = Rect::new(at.x, at.y.max(list.y), at.w, (at.y + at.h - at.y.max(list.y)).max(0.0));
            canvas.clip(list, |canvas| {
                canvas.fill(at, c().sidebar);
                let ui = &mut self.controls.ui;
                tree_rows_guided(canvas, ui, name, at, ROW_H, 1, &mut 0.0, |_| mark_of(index), |_| branch_of(index), |canvas, ui, _, x, y| {
                    icon_of(canvas, ui, index, x, y)
                }, |_, level| guide_of(index, level));
            });
            // A row under it is not pressed through it.
            seen_rows.retain(|(.., other)| other.y + other.h * 0.5 > seen.y + seen.h || other.y > at.y + at.h - 0.5);
            self.hits.push(seen, Hit::Tree(index));
            self.tree_pinned.push(index);
            seen_rows.push((name, 0, index, at, seen));
        }
        self.explorer.scroll = self.controls.bar(canvas, "bar tree", list, length, scrolled);
        // Resting on any row tells where it leads.
        if !self.covered() && !self.controls.ui.holding() {
            for (name, at_in_list, index, at, seen) in seen_rows {
                let row = &self.explorer.rows[index];
                let ui = &mut self.controls.ui;
                let x = at.x + 38.0 + row.depth as f32 * 12.0;
                let room = at.x + at.w - x - 22.0;
                let target = loog_ui::core::part(name, at_in_list);
                rest_path(canvas, ui, target, Rect::new(x, at.y, room, at.h), seen, &row.path);
            }
        }
        self.draw_sidebar_edge(canvas, area);
    }

    fn draw_git_drawer(&mut self, canvas: &mut Canvas<'_>) {
        let area = self.free.git;
        canvas.fill(area, c().sidebar);
        loog_ui::display::rule(canvas, Rect::new(area.x, area.y, 1.0, area.h), c().border);
        self.draw_git(canvas, area);
        self.hits.push(Rect::new(area.x - 3.0, area.y, 6.0, area.h), Hit::GitSash);
    }

    fn draw_sidebar_edge(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        loog_ui::display::rule(canvas, Rect::new(area.x + area.w - 1.0, area.y, 1.0, area.h), c().border);
        self.hits.push(Rect::new(area.x + area.w - 3.0, area.y, 6.0, area.h), Hit::SidebarSash);
    }

    fn draw_pane(&mut self, canvas: &mut Canvas<'_>, pane: PaneId) {
        let Some(area) = self.pane_area_of(pane) else { return };
        // The tabs run over all of a pane the merge view takes the sides of.
        let merged = self.merge.as_ref().and_then(|merge| merge.placed).filter(|(held, _)| *held == pane);
        let blamed = self.blamed.iter().find(|(held, _)| *held == pane).map(|(_, full)| *full);
        let Some(strip) = self.strip_of(pane) else { return };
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
        if self.draw_diff(canvas, pane, area) {
            return;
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
        if merged.is_some() {
            self.draw_merge(canvas, pane);
        }
        self.draw_editor_head(canvas, pane);
        if blamed.is_some() {
            self.draw_blame(canvas, pane);
        }
        let Some(mut map) = self.display_map(pane) else { return };
        let unfolding = self.unfolding(pane, &map);
        if unfolding.is_none() {
            // A block that has just gone shut leaves the layout in this frame:
            // nothing asks for another one.
            let Some(now) = self.display_map(pane) else { return };
            map = now;
        }
        let pins = self.pinned(pane);
        let headers: Vec<usize> = self.blocks(pane).iter().map(|block| block.0).collect();
        // The arrows of what can be folded come with the pointer on the gutter.
        let gutter_name = loog_ui::core::part(loog_ui::core::id("gutter-arrows"), format!("{pane:?}").bytes().fold(0, |n, b| n * 31 + usize::from(b)));
        let wide = self.workspace.editor(pane).map_or(0.0, |editor| self.code.gutter(editor.buffer()));
        let gutter = Rect::new(area.x, area.y, wide, area.h);
        // Asked of the place, not of a control: the change bars' controls lie
        // over the gutter, and would keep the arrows of changed lines away.
        let on_gutter = self.controls.ui.points_at(gutter);
        let pointed = self.controls.ui.fade(gutter_name, loog_ui::motion::channel::HOVER, on_gutter, loog_ui::motion::HOVER);
        // What moves up from below the view is coloured before it arrives.
        let below = unfolding.map_or(0.0, |(_, rows, p)| rows as f32 * self.code.line_height * (1.0 - p));
        let spans = self.spans(pane, &map, &pins, below);
        let Some(view) = self.view_of(pane) else { return };
        let focused = self.workspace.active_pane() == pane && self.focus == Focus::Text && !self.covered();
        let marks = match &self.find {
            Some(find) if self.workspace.active_pane() == pane => find.matches.clone(),
            _ => {
                let marked = self.tinted(pane);
                if marked.is_empty() { self.occurrences(pane).to_vec() } else { marked }
            }
        };
        let underlines = self.underlines(pane);
        self.mark_git(pane);
        self.code.conflicts = self.conflicts_of(pane);
        let bars = self.light_change_bars(pane, area, &map, view.scroll.1);
        let composing = Composing { text: &self.composing.0, caret: self.composing.1 };
        let settings = self.editor_settings(pane);
        self.code.indent = settings.indent_guides.then_some(if settings.use_tabs { settings.tab_width } else { settings.indent_size }.max(1));
        self.code.tab = settings.tab_width.max(1);
        self.code.link = self.link_in(pane);
        self.code.caret.now = self.controls.ui.time;
        // Several carets move as one and a selection follows the pointer:
        // neither travels. A click does.
        let single = self.workspace.editor(pane).and_then(|editor| (editor.selections().len() == 1).then(|| editor.selections()[0]));
        let dragging = matches!(self.drag, Some(Drag::Text(_))) && single.is_some_and(|one| one.anchor.is_some_and(|anchor| anchor != one.cursor));
        let calm = self.controls.ui.reduced_motion;
        self.code.caret.manner = super::super::caret::Manner {
            moves: self.settings.smooth_caret && !calm && !dragging && single.is_some(),
            style: self.settings.caret_motion,
            squash: self.settings.caret_squash,
            ring: self.settings.caret_landing && !calm && !dragging,
            blinks: !self.terminals.away,
            blink: self.settings.caret_blink,
        };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let code = &mut self.code;
        // The arrow of a block on its way turns with it. Its rows start under
        // the last row of its header.
        let turn = unfolding.map(|(first, _, p)| (map.source_line(first.saturating_sub(1)), p));
        // All of the text; `below` asks for rows past the view's end.
        let text = |canvas: &mut Canvas<'_>, code: &mut Code, below: f32| {
            let view = View { area: Rect::new(area.x, area.y, area.w, area.h + below), ..view };
            let folds = Folds { headers: &headers, pointed, turn };
            let composing = Some(Composing { ..composing });
            code.draw(canvas, &editor, &map, view, &spans, focused, &marks, &underlines, composing, folds, pane);
        };
        canvas.clip(area, |canvas| {
            match unfolding {
                Some((first, rows, p)) => {
                    let line = code.line_height;
                    let top = area.y + first as f32 * line - view.scroll.1;
                    folding_within(canvas, area, top, rows as f32 * line, p, |canvas, below| {
                        text(canvas, code, below);
                    });
                }
                None => text(canvas, code, 0.0),
            }
            code.draw_pinned(canvas, editor.buffer(), &map, view, &spans, &pins);
        });
        let content = code.content_height(&map, area);
        let text_area = code.text_area(editor.buffer(), area);
        let across = code.most_across(editor.buffer(), &map, area);
        let gutter = code.gutter(editor.buffer());
        let line_height = code.line_height;
        self.hits.push(area, Hit::Code(pane));
        self.hits.push(Rect::new(area.x, area.y, gutter, area.h), Hit::Gutter(pane));
        // A lit bar reaches past the gutter, and is taken hold of there too.
        for bar in bars {
            self.hits.push(bar, Hit::Gutter(pane));
        }
        for pin in pins.iter().rev() {
            let top = (area.y + pin.top).max(area.y);
            let height = area.y + pin.top + line_height - top;
            self.hits.push(Rect::new(area.x, top, area.w, height), Hit::Pinned(pane, pin.line));
        }
        if let Some(line) = self.bulb_line(pane) {
            if let Some(editor) = self.workspace.editor(pane) {
                let row = map.row_of(editor.buffer(), editor.buffer().line_start(line));
                let top = area.y + row as f32 * line_height - view.scroll.1;
                if top >= area.y && top + line_height <= area.y + area.h {
                    let spot = Rect::new(area.x, top, 16.0, line_height);
                    icons::draw(canvas, icondata::VsLightbulb, spot.x + 8.0, top + line_height * 0.5, 13.0, c().warning);
                    self.hits.push(spot, Hit::Lightbulb);
                }
            }
        }
        self.draw_conflict_actions(canvas, pane, area);
        let block = self.active_block(pane);
        self.draw_rulers(canvas, pane, area, &map, content, &marks, &underlines, block);
        let name = loog_ui::core::id(&format!("bar code {pane:?}"));
        let next = scroll_bar_over(canvas, &mut self.controls.ui, name, area, content, view.scroll.1, false);
        let name = loog_ui::core::id(&format!("bar code across {pane:?}"));
        let along = scroll_bar_over(canvas, &mut self.controls.ui, name, text_area, text_area.w + across, view.scroll.0, true);
        if next != view.scroll.1 || along != view.scroll.0 {
            self.scroll_pane(pane, along, next);
        }
    }

    fn draw_empty(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        if self.workspace.pane_count() > 1 && pane != self.workspace.active_pane() {
            return;
        }
        self.draw_welcome(canvas, area);
    }

    fn draw_tabs(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, strip: Rect) {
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
        let focused = self.workspace.active_pane() == pane;
        // A file being read has its tab already, unless it is about to take the
        // place of a preview that is still quick enough to stay.
        let coming = self.loading.pending.as_ref().filter(|p| {
            p.pane == pane && (p.indicator || !self.workspace.core.replaces_clean_preview(p.pane, p.mode))
        });
        let coming_name = coming.map(|p| p.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()));
        let coming_slow = coming.is_some_and(|p| p.indicator);
        let coming_preview = coming.is_some_and(|p| p.mode == crate::app::workspace::OpenMode::Preview);
        let shown = shown.filter(|_| coming_name.is_none());
        let mut turning = None;
        let mut tabs: Vec<loog_ui::surfaces::Tab<'_>> = items
            .iter()
            .map(|&view| loog_ui::surfaces::Tab {
                label: labels.get(&view).map_or("", String::as_str),
                chosen: Some(view) == shown,
                dirty: self.workspace.is_view_dirty(view),
                provisional: preview == Some(view),
            })
            .collect();
        if let Some(name) = &coming_name {
            tabs.push(loog_ui::surfaces::Tab { label: name, chosen: true, dirty: false, provisional: coming_preview });
        }
        let chosen = items.iter().copied().zip(&tabs).find(|(_, tab)| tab.chosen).map(|(view, _)| view);
        let mut offset = self.strips.get(&pane).map_or(0.0, |strip| strip.offset);
        let options = self.strip_options(pane, strip, &items, &mut offset, chosen);
        let widths = loog_ui::surfaces::tab_widths(canvas, &self.controls.ui, &tabs);
        // A strip of its own for each pane, so that one's tabs do not move
        // another's.
        let name = loog_ui::core::id(&format!("tabs {pane:?}"));
        let places = tab_strip_with(canvas, &mut self.controls.ui, name, &inks(), strip, focused, &tabs, options, |canvas, index, x, y, color| {
            // Loog's own pages have their own icons; files have their type's.
            if index >= items.len() {
                if coming_slow {
                    turning = Some((x, y, color));
                } else {
                    icons::file(canvas, tabs[index].label, x, y, 15.0, c().text_muted);
                }
                return;
            }
            match self.workspace.core.page(items[index]) {
                Some(page) => {
                    let icon = match page {
                        crate::app::workspace::AppPage::Settings => icondata::VsSettingsGear,
                        crate::app::workspace::AppPage::Keymap => icondata::VsRecordKeys,
                        crate::app::workspace::AppPage::Extensions => icondata::VsExtensions,
                    };
                    icons::draw(canvas, icon, x, y, 14.0, color);
                }
                None if self.workspace.core.is_diff(items[index]) => {
                    // A commit's tab of all its files, or a diff of changes.
                    let commit = self
                        .workspace
                        .diff_tab(items[index])
                        .is_some_and(|diff| diff.revision.is_some() && diff.sections.is_some());
                    let icon = if commit { icondata::VsGitCommit } else { icondata::LuArrowLeftRight };
                    icons::draw(canvas, icon, x, y, 14.0, c().badge.diff);
                }
                None => icons::file(canvas, tabs[index].label, x, y, 15.0, c().text_muted),
            }
        });
        self.strips.insert(pane, super::carry::Strip { rect: strip, widths, offset, chosen });
        if let Some((x, y, color)) = turning {
            loog_ui::display::turning(canvas, &self.controls.ui, x, y, 5.0, color);
        }
        let tips = !self.covered() && self.drag.is_none();
        for place in places {
            let Some(&view) = items.get(place.index) else { continue };
            if tips {
                // The tab's own hover, as the strip keys it.
                let target = loog_ui::core::part(name, place.index);
                self.tab_tip(canvas, view, target, place.body);
            }
            self.hits.push(place.body, Hit::Tab(pane, view));
            if let Some(close) = place.close {
                self.hits.push(close, Hit::TabClose(pane, view));
            }
        }
    }

    /// The tree follows the tab in front: the folders of its file open and its
    /// row comes into sight, leaving the side bar and the keys where they are.
    fn follow_active_file(&mut self, height: f32) {
        let pane = self.workspace.active_pane();
        let now = self
            .workspace
            .pane(pane)
            .and_then(|state| state.active())
            .filter(|view| self.settings.explorer_auto_reveal && !self.workspace.is_diff(*view) && self.workspace.core.page(*view).is_none())
            .and_then(|view| Some((pane, view, plain_path(self.workspace.active_path()?))));
        if now == self.tree_followed {
            return;
        }
        self.tree_followed = now;
        let Some((.., path)) = &self.tree_followed else { return };
        self.explorer.reveal(path);
        if let Some(at) = self.explorer.rows.iter().position(|row| row.path == *path) {
            self.explorer.show_row(at, ROW_H, height);
        }
    }

    /// Where the file of a hovered tab is. Loog's own pages are nowhere.
    fn tab_tip(&mut self, canvas: &mut Canvas<'_>, view: ViewId, target: u64, tab: Rect) {
        if self.workspace.core.page(view).is_some() {
            return;
        }
        let Some(meta) = self.workspace.view_meta(view) else { return };
        let ui = &mut self.controls.ui;
        match meta.local_path() {
            Some(path) => path_tip(canvas, ui, target, tab, PanelSide::Bottom, path),
            None => text_tip(canvas, ui, target, tab, PanelSide::Bottom, meta.resource.display().to_string()),
        }
    }

    fn draw_palette(&mut self, canvas: &mut Canvas<'_>) {
        let Some(palette) = &self.palette else { return };
        self.hits.push(Rect::new(0.0, 0.0, self.window.0, self.window.1), Hit::Backdrop);
        loog_ui::surfaces::block(&mut self.controls.ui, loog_ui::core::id("under-palette"));
        let top = (self.window.1 * 0.13).max(36.0);
        let session = palette.session.as_ref();
        let inactive = session.is_some_and(|s| s.inactive);
        let typed = palette.field.text().trim();
        // A session that takes text, or has no rows yet, has nothing to count or list.
        let bare = session.is_some_and(|s| {
            matches!(s.mode, PaletteMode::Text | PaletteMode::Secret) || palette.shown.is_empty() && typed.is_empty()
        });
        let count = if bare { 0 } else { palette.rows_from(palette.top) };
        let at = palette.top..palette.top + count;
        let choices: Vec<Option<&PaletteChoice>> = at
            .clone()
            .map(|row| session.and_then(|s| s.choices.get(palette.shown[row])))
            .collect();
        // A command wears the initial of where it comes from; a row of a tree
        // wears a folder or a file instead.
        let marks: Vec<Option<(String, Color)>> = at
            .clone()
            .zip(&choices)
            .map(|(row, choice)| {
                let item = &palette.items[palette.shown[row]];
                let name = match &item.choice {
                    Choice::Run(_) => item.category.as_str(),
                    Choice::Extension(_) | Choice::Row(_) => tr("Extension"),
                    Choice::Picked(_) if choice.is_some_and(|c| c.icon.is_none()) => tr("Extension"),
                    _ => return None,
                };
                let initial = name.chars().take(1).flat_map(char::to_uppercase).collect();
                Some((initial, category_color(name)))
            })
            .collect();
        let rows: Vec<loog_ui::surfaces::Command<'_>> = at
            .clone()
            .zip(&choices)
            .zip(&marks)
            .map(|((row, choice), mark)| {
                let item = &palette.items[palette.shown[row]];
                let extension = matches!(item.choice, Choice::Extension(_) | Choice::Row(_) | Choice::Picked(_));
                let tree = choice.is_some_and(|c| c.icon.is_some());
                let word = choice.and_then(|c| c.trailing.as_deref());
                loog_ui::surfaces::Command {
                    title: &item.title,
                    detail: &item.detail,
                    dim: choice.is_some_and(|c| c.dim),
                    marked: palette.selected == row && !inactive,
                    depth: choice.map_or(0, |c| c.depth.into()),
                    open: choice.and_then(|c| c.expanded),
                    source: mark.as_ref().map(|(initial, _)| initial.as_str()),
                    tint: mark.as_ref().map(|(_, tint)| *tint),
                    slot: tree,
                    matched: &palette.matched[row],
                    header: palette.header(row),
                    trailing: match &item.choice {
                        _ if word.is_some() => word,
                        _ if tree => None,
                        Choice::Run(_) => Some(item.category.as_str()),
                        _ if extension => Some(tr("Extension")),
                        _ => None,
                    },
                    accented: extension,
                    action: choice.and_then(|c| c.action.as_deref()),
                    keys: item.shortcut.split(['+', ' ']).filter(|key| !key.is_empty() && choice.is_none()).collect(),
                }
            })
            .collect();
        let busy = session.and_then(|s| (s.activity != PaletteActivity::Idle).then_some(s.activity));
        // Where the chosen row stands among the matches.
        let total = if bare || busy.is_some() {
            String::new()
        } else if palette.shown.is_empty() {
            "0".to_owned()
        } else if inactive {
            palette.shown.len().to_string()
        } else {
            format!("{} / {}", palette.selected + 1, palette.shown.len())
        };
        let empty = if typed.is_empty() {
            tr("No commands").to_owned()
        } else {
            tr_with("No commands match \"{query}\"", &[("query", typed)])
        };
        let place = loog_ui::surfaces::palette(canvas, &mut self.controls.ui, &inks(), loog_ui::surfaces::Palette {
                window: self.window,
                top,
                // The steps taken stand before the field; what the session is doing after it.
                tags: session.map(|s| s.tags.as_slice()).unwrap_or_default(),
                rows: &rows,
                note: session.and_then(|s| s.note.as_deref()),
                hint: tr("↑ ↓ Select    Tab Complete    Enter Run    Esc Close"),
                count: &total,
                empty: Some(&empty),
                bare,
            }, |canvas, x, y| icons::draw(canvas, icondata::BsCommand, x, y, 15.0, c().accent));
        self.hits.push(place.area, Hit::Palette);
        palette.field.draw_bare(canvas, &mut self.controls.ui, place.field, &palette.placeholder, true);
        for (index, x, y) in &place.arrows {
            let open = choices[*index].and_then(|c| c.expanded) == Some(true);
            let name = format!("palette-arrow {}", palette.items[palette.shown[palette.top + index]].title);
            chevron(canvas, &mut self.controls.ui, &name, *x, *y, open);
        }
        for (index, x, y) in &place.slots {
            let Some(choice) = choices[*index] else { continue };
            let ink = if choice.dim { c().text_faint } else { c().text_muted };
            if choice.icon == Some(PaletteIcon::Folder) {
                let folder = if choice.expanded == Some(true) { icondata::VsFolderOpened } else { icondata::VsFolder };
                icons::draw(canvas, folder, *x, *y, 15.0, ink);
            } else {
                icons::file(canvas, &choice.title, *x, *y, 16.0, ink);
            }
        }
        // Work behind the list, or its failure, takes the count's place.
        match busy {
            Some(PaletteActivity::Busy) => {
                loog_ui::display::spinner(canvas, &mut self.controls.ui, loog_ui::core::id("palette-busy"), place.end.0 - 16.0, place.end.1 - 8.0, 16.0);
            }
            Some(_) => icons::draw(canvas, icondata::VsError, place.end.0 - 8.0, place.end.1, 15.0, c().error),
            None => {}
        }
        for (index, r) in place.rows.iter().enumerate() {
            self.hits.push(*r, Hit::PaletteRow(palette.top + index));
        }
        for (index, at) in place.actions {
            self.hits.push(at, Hit::PaletteAction(palette.top + index));
        }
        if let (Some(first), Some(last)) = (place.rows.first(), place.rows.last()) {
            let view = Rect::new(first.x, first.y, first.w, last.y + last.h - first.y);
            let top = self.controls.row_bar(canvas, "bar palette", view, palette.top, palette.last_top());
            if let Some(palette) = &mut self.palette {
                palette.top = top;
            }
        }
    }

    /// Draws a panel over the window on the library's modal layer. `draw` puts
    /// what is on it, which while it goes is only looked at. Says whether it
    /// is still there.
    pub(super) fn draw_modal(
        &mut self,
        canvas: &mut Canvas<'_>,
        name: &str,
        panel: Rect,
        dim: bool,
        open: bool,
        draw: impl FnOnce(&mut Shell, &mut Canvas<'_>),
    ) -> bool {
        if open {
            self.hits.push(Rect::new(0.0, 0.0, self.window.0, self.window.1), Hit::Backdrop);
        }
        let Some(p) = modal(canvas, &mut self.controls.ui, id(name), panel, dim, open) else { return false };
        let taken = self.hits.len();
        let was = self.controls.ui.look_only(!open);
        loog_ui::kit::settle(canvas, p, 6.0, |canvas| draw(self, canvas));
        self.controls.ui.look_only(was);
        if !open {
            self.hits.truncate(taken);
        }
        true
    }

    fn draw_dialog(&mut self, canvas: &mut Canvas<'_>) {
        let open = self.dialog.is_some();
        if open {
            self.dialog_leaving = self.dialog.clone();
        }
        let Some(dialog) = self.dialog_leaving.clone() else { return };
        // A question with something to read is wider.
        let wide = match (dialog.message.contains('\n'), dialog.parts.is_empty()) {
            (true, _) => 540.0_f32,
            (false, false) => 500.0,
            (false, true) => 420.0,
        };
        let width = wide.min(self.window.0 - 32.0);
        // A link's question also lists what it would hand over.
        let lines = dialog
            .buttons
            .iter()
            .find_map(|(_, command)| match command {
                Command::AllowLink(_, _, params) => Some(super::links::param_lines(params)),
                _ => None,
            })
            .unwrap_or_default();
        // A long message, such as one naming a deep folder, makes the box taller.
        let measure = Rect::new(0.0, 0.0, width - 40.0, 0.0);
        let said = canvas.paragraph(measure, UI_SIZE, c().text_muted, Default::default(), &dialog.message);
        let parts = part_heights(canvas, &dialog.parts, width - 40.0);
        let body: f32 = parts.iter().sum();
        let tall = (said + 108.0 + body).max(140.0) + lines.len() as f32 * 18.0;
        let area = Rect::new((self.window.0 - width) * 0.5, (self.window.1 - tall) * 0.4, width, tall);
        let there = self.draw_modal(canvas, "dialog", area, true, open, |shell, canvas| {
            shell.hits.push(area, Hit::Palette);
            let inner = area.inset(20.0);
            heading(canvas, &shell.controls.ui, inner, &dialog.title, "");
            let room = Rect::new(inner.x, inner.y + 30.0, inner.w, said);
            canvas.paragraph(room, UI_SIZE, c().text_muted, Default::default(), &dialog.message);
            for (at, line) in lines.iter().enumerate() {
                let y = area.y + 58.0 + said.max(18.0) + at as f32 * 18.0;
                canvas.text_fit(area.x + 20.0, y, width - 40.0, 12.0, c().text_muted, line);
            }
            let mut top = area.y + 58.0 + said.max(18.0);
            for (index, (part, height)) in dialog.parts.iter().zip(&parts).enumerate() {
                shell.draw_dialog_part(canvas, Rect::new(area.x + 20.0, top, width - 40.0, *height), part, index);
                top += height;
            }
            if let Some((label, _)) = &dialog.link {
                let w = canvas.text_width(12.0, label) + 20.0;
                let r = Rect::new(area.x + 10.0, area.y + area.h - 42.0, w, 24.0);
                shell.styled_control(canvas, r, label, super::controls::link(), Hit::DialogLink);
            }
            let mut right = area.x + width - 16.0;
            for (index, (label, _)) in dialog.buttons.iter().enumerate().rev() {
                let w = canvas.text_width(UI_SIZE, label) + 28.0;
                let r = Rect::new(right - w, area.y + area.h - 44.0, w, 28.0);
                right -= w + 8.0;
                let variant = if dialog.selected == index { Variant::Default } else { Variant::Outline };
                shell.control(canvas, r, label, variant, Hit::DialogButton(index));
            }
        });
        if !there {
            self.dialog_leaving = None;
        }
    }
}

impl Shell {
    fn draw_dialog_part(&mut self, canvas: &mut Canvas<'_>, r: Rect, part: &DialogPart, index: usize) {
        match part {
            // Set off by a rule above and below: it is what to decide by.
            DialogPart::Verdict { good, head, more } => {
                let rule = |canvas: &mut Canvas<'_>, y: f32| loog_ui::display::rule(canvas, Rect::new(r.x, y, r.w, 1.0), c().border);
                rule(canvas, r.y);
                let mut line = Rect::new(r.x, r.y + 8.0, r.w, 20.0);
                let (icon, ink) = match good {
                    true => (icondata::VsPass, c().git.added_text),
                    false => (icondata::VsWarning, c().warning),
                };
                icons::draw(canvas, icon, r.x + 7.0, line.y + 10.0, 14.0, ink);
                let wide = canvas.text_width(UI_SIZE, head).min(r.w - 22.0);
                canvas.text_fit(r.x + 22.0, text_top(line, UI_SIZE), wide.ceil(), UI_SIZE, c().text, head);
                if canvas.text_width(12.0, more) <= r.w - 30.0 - wide {
                    canvas.text(r.x + 30.0 + wide, text_top(line, 12.0), 12.0, c().text_muted, more);
                } else {
                    for words in wrap(canvas, more, r.w - 22.0) {
                        line.y += VERDICT_LINE;
                        canvas.text(r.x + 22.0, text_top(line, 12.0), 12.0, c().text_muted, &words);
                    }
                }
                rule(canvas, line.y + 27.0);
            }
            DialogPart::List { heading, rows, more } => {
                let mut line = Rect::new(r.x, r.y, r.w, 20.0);
                canvas.text_fit(line.x, text_top(line, 11.0), line.w, 11.0, c().text_faint, heading);
                for (id, what) in rows {
                    line.y += 20.0;
                    canvas.text(line.x, text_top(line, 12.0), 12.0, c().text_dim, id);
                    canvas.text_fit(line.x + 68.0, text_top(line, 12.0), line.w - 68.0, 12.0, c().text_soft, what);
                }
                if let Some((words, _)) = more {
                    let spot = Rect::new(r.x - 8.0, line.y + 20.0, canvas.text_width(12.0, words) + 20.0, 20.0);
                    self.styled_control(canvas, spot, words, super::controls::link(), Hit::DialogPart(index));
                }
            }
            DialogPart::Note(words) => {
                canvas.paragraph(Rect::new(r.x, r.y, r.w, r.h), 12.0, c().text_muted, Default::default(), words);
            }
            DialogPart::Warning(words) => {
                canvas.paragraph(Rect::new(r.x, r.y, r.w, r.h), 12.0, c().warning, Default::default(), words);
            }
            DialogPart::Choice { label, why, on, radio, .. } => {
                let line = Rect::new(r.x, r.y, r.w, 24.0);
                let wide = canvas.text_width(UI_SIZE, label) + 28.0;
                if *radio {
                    let id = loog_ui::core::id(&format!("dialog choice {index}"));
                    let mark = Rect::new(line.x, line.y + 4.0, 16.0, 16.0);
                    loog_ui::forms::radio_mark(canvas, &mut self.controls.ui, id, mark, *on, Default::default());
                    canvas.text(line.x + 24.0, text_top(line, UI_SIZE), UI_SIZE, c().text, label);
                } else {
                    super::controls::tick_face(canvas, &mut self.controls.ui, Rect::new(line.x, line.y, wide, line.h), label, *on);
                }
                let from = line.x + wide + 8.0;
                canvas.text_fit(from, text_top(line, 12.0), (line.x + line.w - from).max(0.0), 12.0, c().text_faint, why);
                self.hits.push(line, Hit::DialogPart(index));
            }
        }
    }
}

/// How tall each part of a dialog is, with the space after it.
fn part_heights(canvas: &mut Canvas<'_>, parts: &[DialogPart], wide: f32) -> Vec<f32> {
    parts
        .iter()
        .enumerate()
        .map(|(at, part)| match part {
            DialogPart::Verdict { head, more, .. } => {
                let taken = canvas.text_width(UI_SIZE, head).min(wide - 22.0);
                let below = match canvas.text_width(12.0, more) <= wide - 30.0 - taken {
                    true => 0,
                    false => wrap(canvas, more, wide - 22.0).len(),
                };
                46.0 + below as f32 * VERDICT_LINE
            }
            DialogPart::List { rows, more, .. } => 20.0 * (rows.len() + 1 + usize::from(more.is_some())) as f32 + 10.0,
            DialogPart::Note(words) | DialogPart::Warning(words) => {
                let measure = Rect::new(0.0, 0.0, wide, 0.0);
                canvas.paragraph(measure, 12.0, c().text_muted, Default::default(), words) + 10.0
            }
            // Choices that follow each other stand together.
            DialogPart::Choice { .. } => match parts.get(at + 1) {
                Some(DialogPart::Choice { .. }) => 24.0,
                _ => 34.0,
            },
        })
        .collect()
}

/// A colour for a category, the same every time.
fn category_color(category: &str) -> Color {
    let p = c();
    let ansi = |at: usize| Color::rgb(p.ansi[at]);
    let choices = [p.accent, ansi(4), ansi(5), ansi(3), ansi(2), ansi(6)];
    choices[category.bytes().map(usize::from).sum::<usize>() % choices.len()]
}

/// The arrow of a folder or a section, turning between right and down.
pub(super) fn chevron(canvas: &mut Canvas<'_>, ui: &mut Ui, name: &str, x: f32, y: f32, open: bool) {
    let r = Rect::new(x - 8.0, y - 8.0, 16.0, 16.0);
    disclosure_of(canvas, ui, loog_ui::core::id(name), r, 14.0, c().text_dim, open);
}

/// A symbol's name as the title bar shows it: long signatures are cut short.
fn shortened(name: &str) -> String {
    const MOST: usize = 32;
    if name.chars().count() <= MOST {
        return name.to_owned();
    }
    name.chars().take(MOST - 1).chain(['…']).collect()
}

/// A path without the verbatim prefix of a drive.
pub(super) fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// [`path_tip`] for a row of a list that scrolls, which shows at `seen`.
pub(super) fn rest_path(canvas: &mut Canvas<'_>, ui: &mut Ui, target: u64, anchor: Rect, seen: Rect, path: &Path) {
    let (x, y) = ui.hover_at();
    // Scrolled from under the pointer, a row is no longer rested on.
    if ui.resting(target).is_none() || seen.contains(x, y) {
        path_tip(canvas, ui, target, anchor, PanelSide::Right, path);
    }
}

/// The whole of where a row or a tab leads, on `side` of it, after the pointer
/// has rested there.
fn path_tip(canvas: &mut Canvas<'_>, ui: &mut Ui, target: u64, anchor: Rect, side: PanelSide, path: &Path) {
    // A repository's paths are written with the other separator.
    let path: PathBuf = path.components().collect();
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
    text_tip(canvas, ui, target, anchor, side, text);
}

/// [`path_tip`] for what is not a path of this machine.
fn text_tip(canvas: &mut Canvas<'_>, ui: &mut Ui, target: u64, anchor: Rect, side: PanelSide, text: String) {
    const WIDEST: f32 = 520.0;
    const LINE: f32 = 18.0;
    let wide = canvas.text_width(12.0, &text);
    let width = (wide + 22.0).min(WIDEST).min(ui.screen.w - 16.0);
    let lines = (wide / (width - 20.0)).ceil().max(1.0);
    let size = (width, lines * LINE + 10.0);
    let name = text.clone();
    hover_panel(canvas, ui, target, anchor, side, size, &name, move |ui, c, area| {
        let t = ui.theme;
        let body = Rect::new(area.x + 10.0, area.y + 5.0, area.w - 20.0, area.h - 8.0);
        c.paragraph(body, 12.0, t.foreground, Default::default(), &text);
    });
}
