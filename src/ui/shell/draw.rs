//! Describes the whole window, and records where each thing in it is.

use super::super::kit::{self, text_top};
use super::super::code::{Composing, Folds};
use super::widgets;
use super::*;
use crate::domain::geometry;
use loog_extension_host::PaletteIcon;

pub(super) const PALETTE_ROWS: usize = 12;
const WINDOW_BUTTON: f32 = 46.0;
const MENU_WIDTH: f32 = 220.0;
const TAB_PADDING: f32 = 12.0;
const TAB_CLOSE: f32 = 22.0;
/// What the empty window offers.
pub(super) fn welcome() -> [(&'static str, Command); 3] {
    [
        ("打开文件夹…", Command::OpenFolder),
        ("打开文件…", Command::OpenFiles),
        ("新建文件", Command::NewFile),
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
        self.pane_area = Rect::new(left, TITLE_H, (self.window.0 - left).max(1.0), height);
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
        self.draw_title(canvas, info.maximized);
        if self.sidebar {
            self.draw_sidebar(canvas);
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
            self.draw_terminal(canvas, Rect::new(area.x, area.y + area.h, area.w, height));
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

    fn draw_title(&mut self, canvas: &mut Canvas<'_>, maximized: bool) {
        let width = self.window.0;
        canvas.fill(Rect::new(0.0, 0.0, width, TITLE_H), c().sidebar);
        canvas.fill(Rect::new(0.0, TITLE_H - 1.0, width, 1.0), c().border);

        let menu = Rect::new(4.0, 4.0, 32.0, TITLE_H - 8.0);
        if self.hovered(Hit::Menu) {
            canvas.round(menu, 4.0, c().active_line);
        }
        for row in 0..3 {
            canvas.fill(Rect::new(menu.x + 9.0, menu.y + 7.0 + row as f32 * 4.0, 14.0, 1.0), c().text_muted);
        }
        self.hits.push(menu, Hit::Menu);

        let name = self.explorer.root().map(file_name).unwrap_or_else(|| "Loog".into());
        canvas.text(48.0, text_top(Rect::new(0.0, 0.0, width, TITLE_H), UI_SIZE), UI_SIZE, c().text_soft, &name);

        for (index, target) in [Hit::Minimize, Hit::Maximize, Hit::CloseWindow].into_iter().enumerate() {
            let button = Rect::new(width - WINDOW_BUTTON * (3 - index) as f32, 0.0, WINDOW_BUTTON, TITLE_H - 1.0);
            if self.hovered(target) {
                let fill = if target == Hit::CloseWindow { c().error } else { c().active_tab };
                canvas.fill(button, fill);
            }
            let (x, y) = (button.x + button.w * 0.5, button.y + button.h * 0.5);
            let color = c().text_soft;
            match target {
                Hit::Minimize => canvas.fill(Rect::new(x - 5.0, y, 10.0, 1.0), color),
                Hit::Maximize => {
                    let size = if maximized { 8.0 } else { 10.0 };
                    let square = Rect::new(x - 5.0, y - 5.0 + 10.0 - size, size, size);
                    canvas.outline(square, 0.0, 1.0, Color::rgba(0, 0), color);
                    if maximized {
                        canvas.fill(Rect::new(x - 3.0, y - 5.0, 8.0, 1.0), color);
                        canvas.fill(Rect::new(x + 4.0, y - 5.0, 1.0, 8.0), color);
                    }
                }
                _ => {
                    canvas.line(x - 5.0, y - 5.0, x + 5.0, y + 5.0, 1.0, color);
                    canvas.line(x - 5.0, y + 5.0, x + 5.0, y - 5.0, 1.0, color);
                }
            }
            self.hits.push(button, target);
        }
    }

    fn draw_sidebar(&mut self, canvas: &mut Canvas<'_>) {
        let width = self.sidebar_shown();
        let area = Rect::new(0.0, TITLE_H, width, self.window.1 - TITLE_H - STATUS_H);
        canvas.fill(area, c().sidebar);
        let mut x = 8.0;
        for (side, label) in [(Side::Files, "文件"), (Side::Search, "搜索"), (Side::Git, "源代码管理"), (Side::Extensions, "扩展")] {
            let wide = canvas.text_width(12.0, label) + 16.0;
            let tab = Rect::new(x, area.y + 2.0, wide, ROW_H - 2.0);
            let color = if self.side == side { c().text_bright } else { c().text_dim };
            if self.hovered(Hit::SideTab(side)) {
                canvas.round(tab, 4.0, c().active_line);
            }
            canvas.text(x + 8.0, text_top(tab, 12.0), 12.0, color, label);
            self.hits.push(tab, Hit::SideTab(side));
            x += wide + 4.0;
        }
        if self.side == Side::Git {
            self.draw_git(canvas, Rect::new(0.0, area.y + ROW_H, width, area.h - ROW_H));
            self.draw_sidebar_edge(canvas, area);
            return;
        }
        if self.side == Side::Search {
            self.draw_search(canvas, Rect::new(0.0, area.y + ROW_H, width, area.h - ROW_H));
            self.draw_sidebar_edge(canvas, area);
            return;
        }
        let tree = Rect::new(0.0, area.y + ROW_H, width, area.h - ROW_H);
        self.hits.push(tree, Hit::TreeArea);

        let list = Rect::new(0.0, area.y + ROW_H, width, area.h - ROW_H);
        if self.explorer.root().is_none() {
            let button = Rect::new(12.0, list.y + 8.0, width - 24.0, 28.0);
            let fill = if self.hovered(Hit::OpenFolder) { c().active_tab } else { c().surface };
            canvas.round(button, 4.0, fill);
            canvas.text(button.x + 12.0, text_top(button, UI_SIZE), UI_SIZE, c().text, "打开文件夹…");
            self.hits.push(button, Hit::OpenFolder);
        }
        let first = (self.explorer.scroll / ROW_H).floor() as usize;
        let last = (((self.explorer.scroll + list.h) / ROW_H).ceil() as usize).min(self.explorer.rows.len());
        let active = self.workspace.active_path().map(Path::to_path_buf);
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
                let x = 12.0 + row.depth as f32 * 12.0;
                if row.is_dir {
                    chevron(canvas, x + 3.0, r.y + r.h * 0.5, row.expanded);
                }
                let color = if row.is_dir { c().text_soft } else { c().text_muted };
                canvas.text_fit(x + 14.0, text_top(r, UI_SIZE), width - x - 20.0, UI_SIZE, color, &row.name);
            }
        });
        for index in first..last {
            let y = list.y + index as f32 * ROW_H - self.explorer.scroll;
            let top = y.max(list.y);
            let bottom = (y + ROW_H).min(list.y + list.h);
            self.hits.push(Rect::new(0.0, top, width, bottom - top), Hit::Tree(index));
        }
        self.draw_sidebar_edge(canvas, area);
    }

    fn draw_sidebar_edge(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        canvas.fill(Rect::new(area.w - 1.0, area.y, 1.0, area.h), c().border);
        self.hits.push(Rect::new(area.w - 3.0, area.y, 6.0, area.h), Hit::SidebarSash);
    }

    fn draw_pane(&mut self, canvas: &mut Canvas<'_>, pane: PaneId) {
        let Some(area) = self.pane_area_of(pane) else { return };
        let strip = Rect::new(area.x, area.y - TABS_H, area.w, TABS_H);
        self.draw_tabs(canvas, pane, strip);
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
        let x = area.x + (area.w - 240.0) * 0.5;
        let mut y = area.y + (area.h - rows.len() as f32 * 32.0 - 40.0) * 0.5;
        canvas.text(x + 12.0, y, 22.0, c().text_bright, "Loog");
        y += 40.0;
        for (index, (label, _)) in rows.iter().enumerate() {
            let r = Rect::new(x, y + index as f32 * 32.0, 240.0, 30.0);
            if self.hovered(Hit::Welcome(index)) {
                canvas.round(r, 4.0, c().surface);
            }
            canvas.text(r.x + 12.0, text_top(r, UI_SIZE), UI_SIZE, c().accent, label);
            self.hits.push(r, Hit::Welcome(index));
        }
    }

    fn draw_tabs(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, strip: Rect) {
        canvas.fill(strip, c().sidebar);
        canvas.fill(Rect::new(strip.x, strip.y + strip.h - 1.0, strip.w, 1.0), c().border);
        self.hits.push(strip, Hit::TabStrip(pane));
        let Some(state) = self.workspace.pane(pane) else { return };
        let (items, shown, preview) = (state.items().to_vec(), state.active(), state.preview());
        let labels = self.workspace.tab_labels(pane);
        let widths: Vec<f32> = items
            .iter()
            .map(|view| {
                let label = labels.get(view).map_or("", String::as_str);
                (canvas.text_width(UI_SIZE, label) + TAB_PADDING + TAB_CLOSE + 8.0).clamp(80.0, 240.0)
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
            canvas.clip(strip, |canvas| {
                if active {
                    canvas.fill(r, c().active_tab);
                } else if hovered {
                    canvas.fill(r, c().active_line);
                }
                let color = match (active, focused) {
                    (true, true) => c().text_bright,
                    (true, false) => c().text_soft,
                    _ => c().text_dim,
                };
                let max = r.w - TAB_PADDING - TAB_CLOSE;
                canvas.text_fit(r.x + TAB_PADDING, text_top(r, UI_SIZE), max, UI_SIZE, color, label);
                if preview == Some(view) {
                    // A tab the next preview replaces.
                    let used = canvas.text_width(UI_SIZE, label).min(max);
                    canvas.fill(Rect::new(r.x + TAB_PADDING, r.y + r.h - 6.0, used, 1.0), c().text_faint);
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
        let mut left = 12.0;
        if let Some(branch) = self.branch() {
            let wide = canvas.text_width(size, &branch);
            let area = Rect::new(left - 6.0, r.y, wide + 12.0, r.h);
            if self.hover == Some(Hit::Branch) {
                canvas.fill(area, c().active_tab);
            }
            canvas.text(left, y, size, c().text_muted, &branch);
            self.hits.push(area, Hit::Branch);
            left += canvas.text_width(size, &branch) + 16.0;
        }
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
            "行 {}，列 {}    {format}    {ending}    {}",
            row + 1,
            column + 1,
            meta.lang.display_name()
        );
        let (errors, warnings) = self.problem_counts();
        if errors + warnings > 0 {
            right = format!("错误 {errors}  警告 {warnings}    {right}");
        }
        let count = editor.selections().len();
        if count > 1 {
            right = format!("{count} 个光标    {right}");
        }
        if meta.read_only {
            right = format!("只读    {right}");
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
        let area = Rect::new(x, top, width, 48.0 + count as f32 * 28.0 + foot);
        canvas.outline(area, 8.0, 1.0, c().surface, c().border);
        self.hits.push(area, Hit::Palette);
        let session = palette.session.as_ref();
        // The steps taken stand before the field; what the session is doing after it.
        let mut left = x + 8.0;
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
            let y = area.y + area.h - foot + 4.0;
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
            if let Some(hint) = action {
                let w = canvas.text_width(12.0, hint) + 16.0;
                let at = Rect::new(right - w + 6.0, r.y + 3.0, w, r.h - 6.0);
                canvas.outline(at, 4.0, 1.0, c().surface, c().border);
                canvas.text(at.x + 8.0, y, 12.0, c().text_dim, hint);
                right = at.x - 8.0;
                mark = Some(at);
            }
            for end in [Some(item.shortcut.as_str()), group].into_iter().flatten() {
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
    if open {
        canvas.line(x - 3.0, y - 1.5, x, y + 1.5, 1.0, c().text_dim);
        canvas.line(x, y + 1.5, x + 3.0, y - 1.5, 1.0, c().text_dim);
    } else {
        canvas.line(x - 1.5, y - 3.0, x + 1.5, y, 1.0, c().text_dim);
        canvas.line(x + 1.5, y, x - 1.5, y + 3.0, 1.0, c().text_dim);
    }
}
