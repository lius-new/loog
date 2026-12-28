//! Clicking and dragging.

use crate::features::localization::tr;
use super::super::kit;
use super::*;
use loog_editor_core::text::{Assoc, Selection};
use loog_extension_host::PaletteTrigger;
use crate::features::extensions::ui::PointerPhase;

impl Shell {
    pub(super) fn pressed(&mut self, x: f32, y: f32, button: Button, extend: bool, clicks: u8) -> bool {
        self.pointer = (x, y);
        let Some(hit) = self.hits.at(x, y) else { return false };
        if let Hit::Widget(spot) = hit {
            self.press_widget(spot, x, y, button);
            return true;
        }
        self.focus_widget(None);
        self.surfaces.focused = None;
        match hit {
            Hit::Surface(pane) => {
                self.focus = Focus::Text;
                self.surface_pointer(pane, x, y, button);
                return true;
            }
            Hit::SurfaceStatus(index) => {
                self.surface_status_click(index);
                return true;
            }
            _ => {}
        }
        if self.focus == Focus::Widget {
            self.focus = Focus::Text;
        }
        match (button, hit) {
            (Button::Primary, _) => self.primary(hit, x, y, extend, clicks),
            (Button::Middle, Hit::Tab(pane, view) | Hit::TabClose(pane, view)) => {
                self.run(Command::CloseTab(pane, view));
                true
            }
            (Button::Secondary, Hit::Tab(pane, view) | Hit::TabClose(pane, view)) => {
                self.popup = Some(Popup {
                    x,
                    y,
                    selected: None,
                    rows: vec![
                        (tr("Close").into(), Command::CloseTab(pane, view)),
                        (tr("Close Others").into(), Command::CloseOthers(pane, view)),
                        (tr("Split Right").into(), Command::Do(Action::SplitRight)),
                        (tr("Split Down").into(), Command::Do(Action::SplitDown)),
                    ],
                });
                self.workspace.core.activate(pane, view);
                true
            }
            (Button::Secondary, Hit::Tree(row)) => {
                self.focus = Focus::Tree;
                self.tree_menu(x, y, Some(row));
                true
            }
            (Button::Secondary, Hit::TreeArea) => {
                self.tree_menu(x, y, None);
                true
            }
            (Button::Secondary, Hit::Preview(pane)) => {
                self.workspace.core.activate_pane(pane);
                self.popup = Some(Popup {
                    x,
                    y,
                    selected: None,
                    rows: vec![(tr("Back to Source").into(), Command::Do(Action::ToggleMarkdown))],
                });
                true
            }
            (Button::Secondary, Hit::Code(pane)) => {
                self.workspace.core.activate_pane(pane);
                self.focus = Focus::Text;
                self.popup = Some(Popup {
                    x,
                    y,
                    selected: None,
                    rows: vec![
                        (tr("Undo").into(), Command::Do(Action::Undo)),
                        (tr("Redo").into(), Command::Do(Action::Redo)),
                        (tr("Select All").into(), Command::Do(Action::SelectAll)),
                        (tr("Toggle Comment").into(), Command::Do(Action::ToggleComment)),
                        (tr("Go To Definition").into(), Command::Do(Action::GoToDefinition)),
                        (tr("Find References").into(), Command::Do(Action::FindAllReferences)),
                        (tr("Rename Symbol").into(), Command::Do(Action::Rename)),
                        (tr("Code actions").into(), Command::Do(Action::ToggleCodeActions)),
                        (tr("Format").into(), Command::Do(Action::Format)),
                        (tr("Markdown Preview").into(), Command::Do(Action::ToggleMarkdown)),
                        (tr("Save").into(), Command::Do(Action::Save)),
                    ],
                });
                true
            }
            _ => false,
        }
    }

    /// A component standing for `hit` was clicked.
    pub(super) fn clicked(&mut self, hit: Hit) {
        let (x, y) = self.hits.rect_of(&hit).map_or((0.0, 0.0), |r| (r.x, r.y));
        self.primary(hit, x, y, false, 1);
    }

    fn primary(&mut self, hit: Hit, x: f32, y: f32, extend: bool, clicks: u8) -> bool {
        match hit {
            Hit::ToggleSidebar => self.sidebar = !self.sidebar,
            Hit::Problems => self.show_dock(dock::Dock::Problems),
            Hit::Menu | Hit::Manage => {
                // The menu at the title also offers what was opened before.
                let recent: Vec<(String, Command)> = if hit == Hit::Menu {
                    let entries = self.recents.list.entries().iter().take(start::RECENT_SHOWN);
                    entries.map(|entry| (entry.label.clone(), Command::OpenRecent(entry.id()))).collect()
                } else {
                    Vec::new()
                };
                let mut popup = Popup {
                    x: 4.0,
                    y: TITLE_H,
                    selected: None,
                    rows: vec![
                        (tr("New File").into(), Command::NewFile),
                        (tr("Open File…").into(), Command::OpenFiles),
                        (tr("Open Folder…").into(), Command::OpenFolder),
                        (tr("Save").into(), Command::Do(Action::Save)),
                        (tr("Save As…").into(), Command::SaveAs),
                        (tr("Command Palette").into(), Command::Do(Action::OpenCommandPalette)),
                        (tr("Settings").into(), Command::Do(Action::OpenSettings)),
                        (tr("Display language").into(), Command::Do(Action::SelectDisplayLanguage)),
                        (tr("Keyboard Shortcuts").into(), Command::Do(Action::OpenKeymap)),
                        (tr("Quit").into(), Command::Quit),
                    ],
                };
                let at = popup.rows.len() - 1;
                popup.rows.splice(at..at, recent);
                // From the gear the menu opens upwards, clear of the status bar.
                if hit == Hit::Manage {
                    popup.y = self.window.1 - STATUS_H - 2.0 - popup.height();
                }
                self.popup = Some(popup);
            }
            Hit::Minimize => self.requests.push(Request::Minimize),
            Hit::Maximize => self.requests.push(Request::ToggleMaximize),
            Hit::CloseWindow => self.requests.push(Request::Close),
            Hit::Tab(pane, view) => {
                self.workspace.core.activate(pane, view);
                if clicks == 2 {
                    self.workspace.core.promote_preview(pane, view);
                }
                self.focus = Focus::Text;
                self.follow = true;
                self.drag = Some(Drag::Tab(pane, view));
            }
            Hit::TabClose(pane, view) => self.run(Command::CloseTab(pane, view)),
            Hit::TabStrip(pane) => {
                self.workspace.core.activate_pane(pane);
                if clicks == 2 {
                    self.run(Command::NewFile);
                }
            }
            Hit::Code(pane) => self.press_text(pane, x, y, extend, clicks),
            Hit::Gutter(pane) => self.press_gutter(pane, x, y, extend, clicks),
            Hit::Pinned(pane, line) => self.go_to_pinned(pane, line),
            Hit::Settings(pane, hit) => {
                self.workspace.core.activate_pane(pane);
                self.focus = Focus::Text;
                self.settings_click(hit);
            }
            Hit::Keymap(pane, hit) => {
                self.workspace.core.activate_pane(pane);
                self.focus = Focus::Text;
                self.keymap_click(hit, clicks);
            }
            Hit::Preview(pane) => {
                self.workspace.core.activate_pane(pane);
                self.focus = Focus::Text;
            }
            Hit::Scrollbar(pane) => {
                let Some(area) = self.pane_area_of(pane) else { return false };
                let Some(map) = self.display_map(pane) else { return false };
                let content = self.code.content_height(&map, area);
                let Some(thumb) = kit::thumb(area, content, self.workspace.scroll(pane).1) else {
                    return false;
                };
                let held = if y >= thumb.y && y < thumb.y + thumb.h { y - thumb.y } else { thumb.h * 0.5 };
                self.drag = Some(Drag::Thumb(pane, held));
                self.moved(x, y);
            }
            Hit::Sash(index) => self.drag = Some(Drag::Sash(index)),
            Hit::SidebarSash => self.drag = Some(Drag::Sidebar),
            Hit::TerminalSash => self.drag = Some(Drag::TerminalSash),
            Hit::TerminalGrid => self.terminal_press(x, y, extend),
            Hit::TerminalTab(id) => {
                self.terminals.model.select(id);
                self.focus = Focus::Terminal;
            }
            Hit::TerminalClose(id) => self.close_terminal(id),
            Hit::TerminalNew => self.new_terminal(),
            Hit::Dock(hit) => self.dock_click(hit),
            Hit::History(hit) => self.history_click(hit, clicks),
            Hit::CommitField => self.focus = Focus::Commit,
            Hit::Commit => self.commit(),
            Hit::Sync(what) => self.git_sync(what),
            Hit::Change(entry) => {
                self.show_diff(entry);
                self.focus = Focus::Diff;
            }
            Hit::Stage(entry) => self.toggle_staged(entry),
            Hit::StageAll => self.stage_all(true),
            Hit::UnstageAll => self.stage_all(false),
            Hit::Amend => self.git.amend = !self.git.amend,
            Hit::ChangeSection(group) => {
                if !self.git.folded.remove(&group) {
                    self.git.folded.insert(group);
                }
            }
            Hit::DiscardEntry(entry) => self.ask_discard(entry),
            Hit::Diff => self.focus = Focus::Diff,
            Hit::DiffClose => {
                self.git.diff = None;
                self.focus = Focus::Text;
            }
            Hit::GitArea => return false,
            Hit::Tree(index) => {
                let Some(row) = self.explorer.rows.get(index) else { return false };
                let (path, is_dir) = (row.path.clone(), row.is_dir);
                self.focus = Focus::Tree;
                self.explorer.selected = Some(path.clone());
                if is_dir {
                    self.explorer.toggle(&path);
                } else {
                    let mode = if clicks >= 2 { OpenMode::Permanent } else { OpenMode::Preview };
                    self.open_path(path, mode);
                    // A single click leaves the keys with the list.
                    self.focus = if clicks < 2 { Focus::Tree } else { Focus::Text };
                }
            }
            Hit::TreeArea => self.focus = Focus::Tree,
            // The section under the tree opens and closes.
            Hit::SideTab(_) => {
                (self.side, self.focus) = match self.side {
                    Side::Files => (Side::Search, Focus::Query),
                    Side::Search => (Side::Files, Focus::Tree),
                };
            }
            Hit::Branch => self.open_branches(),
            Hit::Extensions(pane, hit) => {
                self.workspace.core.activate_pane(pane);
                self.focus = Focus::Text;
                self.extensions_click(hit);
            }
            Hit::SearchField => self.focus = Focus::Query,
            Hit::SearchReplaceField => self.focus = Focus::SearchReplace,
            Hit::SearchReplaceAll => self.ask_replace_everywhere(),
            Hit::SearchArea | Hit::Panel => return false,
            Hit::SearchOption(index) => self.toggle_option(index, true),
            Hit::SearchRow(row) => {
                let mode = if clicks >= 2 { OpenMode::Permanent } else { OpenMode::Preview };
                self.open_result(row, mode);
                self.focus = if clicks < 2 { Focus::Results } else { Focus::Text };
            }
            Hit::FindField => self.focus = Focus::Find,
            Hit::ReplaceField => self.focus = Focus::Replace,
            Hit::ReplaceToggle => {
                if let Some(find) = &mut self.find {
                    find.replacing = !find.replacing;
                }
                self.focus = Focus::Find;
            }
            Hit::FindOption(index) => self.toggle_option(index, false),
            Hit::FindPrevious => self.find_step(false),
            Hit::FindNext => self.find_step(true),
            Hit::FindClose => self.close_find(),
            Hit::ReplaceOne => self.replace_one(),
            Hit::ReplaceAll => self.replace_all(),
            Hit::OpenFolder => self.run(Command::OpenFolder),
            Hit::Recent(index) => {
                if let Some(id) = self.recents.list.entries().get(index).map(|entry| entry.id()) {
                    self.open_recent(&id);
                }
            }
            Hit::RecentForget(index) => {
                if let Some(id) = self.recents.list.entries().get(index).map(|entry| entry.id()) {
                    self.forget_recent(&id);
                }
            }
            Hit::CloneRow => self.run(Command::Do(Action::CloneRepository)),
            Hit::CancelClone => {
                if let Some(clone) = &self.cloning {
                    clone.cancel();
                }
            }
            Hit::Welcome(index) => {
                if let Some((_, _, command)) = start::welcome().get(index) {
                    self.run(command.clone());
                }
            }
            Hit::PaletteRow(row) if self.palette.as_ref().is_some_and(|p| p.session.is_some()) => {
                self.answer_session(Some(row), PaletteTrigger::Click);
            }
            Hit::PaletteAction(row) => self.answer_session(Some(row), PaletteTrigger::Action),
            Hit::PaletteRow(row) => {
                let choice = self.palette.as_ref().and_then(|p| p.choice(row));
                self.choose(choice);
            }
            Hit::Palette => return false,
            // Taken before this match.
            Hit::Widget(_) | Hit::Surface(_) | Hit::SurfaceStatus(_) => {}
            Hit::MenuRow(index) => {
                let command = self.popup.take().and_then(|p| p.rows.get(index).map(|r| r.1.clone()));
                if let Some(command) = command {
                    self.run(command);
                }
            }
            Hit::DialogButton(index) => {
                let command = self.dialog.as_ref().and_then(|d| d.buttons.get(index).map(|b| b.1.clone()));
                if let Some(command) = command {
                    self.run(command);
                }
            }
            // A dialog stays until it is answered.
            Hit::Backdrop => {
                self.prompt = None;
                self.popup = None;
                self.palette = None;
            }
        }
        true
    }

    pub(super) fn offset_under(&mut self, pane: PaneId, x: f32, y: f32) -> Option<usize> {
        let view = self.view_of(pane)?;
        let map = self.display_map(pane)?;
        let editor = self.workspace.editor(pane)?;
        Some(self.code.offset_at(editor.buffer(), &map, view, x, y))
    }

    /// Which side of a wrap the caret is on when put at `offset` under `y`.
    fn affinity_under(&mut self, pane: PaneId, y: f32, offset: usize) -> Option<Assoc> {
        let view = self.view_of(pane)?;
        let map = self.display_map(pane)?;
        let editor = self.workspace.editor(pane)?;
        Some(map.affinity_at(editor.buffer(), self.code.row_at(&map, view, y), offset))
    }

    /// A click left of the text: it opens or closes the block of its row.
    fn press_gutter(&mut self, pane: PaneId, x: f32, y: f32, extend: bool, clicks: u8) {
        self.workspace.core.activate_pane(pane);
        let line = self.view_of(pane).zip(self.display_map(pane)).map(|(view, map)| {
            map.source_line(self.code.row_at(&map, view, y))
        });
        let blocks = self.blocks(pane);
        match line {
            Some(line) if blocks.iter().any(|block| block.0 == line) => self.toggle_fold(pane, line),
            _ => self.press_text(pane, x, y, extend, clicks),
        }
    }

    fn press_text(&mut self, pane: PaneId, x: f32, y: f32, extend: bool, clicks: u8) {
        self.workspace.core.activate_pane(pane);
        self.focus = Focus::Text;
        let Some(offset) = self.offset_under(pane, x, y) else { return };
        let affinity = self.affinity_under(pane, y, offset);
        let Some(mut editor) = self.workspace.editor_mut(pane) else { return };
        let selection = match clicks {
            1 if extend => {
                let state = editor.selection_state();
                Selection::spanning(state.anchor.unwrap_or(state.cursor), offset)
            }
            1 => {
                let mut caret = Selection::caret(offset);
                caret.wrap_affinity = affinity.unwrap_or(caret.wrap_affinity);
                caret
            }
            2 => {
                let word = editor.word_range(offset);
                Selection::spanning(word.start, word.end)
            }
            _ => {
                let line = editor.line_range_with_break(editor.line_of(offset));
                Selection::spanning(line.start, line.end)
            }
        };
        editor.set_selection(selection);
        self.drag = (clicks == 1).then_some(Drag::Text(pane));
    }

    pub(super) fn moved(&mut self, x: f32, y: f32) -> bool {
        self.pointer = (x, y);
        if self.drag_widget(x, y, PointerPhase::Move) || self.surface_moved(x, y, false) {
            return true;
        }
        let hover = self.hits.at(x, y);
        let changed = std::mem::replace(&mut self.hover, hover) != hover;
        let dragged = match self.drag {
            Some(Drag::Text(pane)) => {
                let Some(offset) = self.offset_under(pane, x, y) else { return changed };
                let Some(mut editor) = self.workspace.editor_mut(pane) else { return changed };
                let state = editor.selection_state();
                if state.cursor == offset {
                    false
                } else {
                    let anchor = state.anchor.unwrap_or(state.cursor);
                    editor.set_selection(Selection::spanning(anchor, offset));
                    self.follow = true;
                    true
                }
            }
            Some(Drag::Thumb(pane, held)) => {
                let Some(area) = self.pane_area_of(pane) else { return changed };
                let Some(map) = self.display_map(pane) else { return changed };
                let content = self.code.content_height(&map, area);
                let sx = self.workspace.scroll(pane).0;
                self.scroll_pane(pane, sx, kit::thumb_offset(area, content, y, held))
            }
            Some(Drag::Sash(index)) => {
                let Some(sash) = self.sashes.get(index).cloned() else { return changed };
                let position = match sash.axis {
                    crate::domain::pane_layout::Axis::Horizontal => x,
                    crate::domain::pane_layout::Axis::Vertical => y,
                };
                let min = crate::domain::pane_layout::MinSize { width: 160.0, height: 100.0 };
                self.workspace.core.layout_mut().resize(&sash, position, min)
            }
            Some(Drag::Terminal) => {
                self.terminal_drag(x, y);
                true
            }
            Some(Drag::TerminalSash) => {
                let height = self.window.1 - STATUS_H - y;
                std::mem::replace(&mut self.terminals.height, height) != height
            }
            Some(Drag::Sidebar) => {
                let width = x.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
                std::mem::replace(&mut self.sidebar_width, width) != width
            }
            Some(Drag::Tab(..)) | None => false,
        };
        changed || dragged
    }

    pub(super) fn released(&mut self, x: f32, y: f32) -> bool {
        if self.drag_widget(x, y, PointerPhase::Up) || self.surface_moved(x, y, true) {
            return true;
        }
        let Some(Drag::Tab(from, view)) = self.drag.take() else { return true };
        match self.hits.at(x, y) {
            Some(Hit::Tab(to, target) | Hit::TabClose(to, target)) if target != view => {
                let index = self
                    .workspace
                    .pane(to)
                    .and_then(|p| p.items().iter().position(|v| *v == target));
                if let Some(index) = index {
                    if to == from {
                        self.workspace.move_tab(from, view, index);
                    } else {
                        self.workspace.move_item(from, view, to, index);
                    }
                }
            }
            Some(Hit::TabStrip(to) | Hit::Code(to)) if to != from => {
                let end = self.workspace.pane(to).map_or(0, |p| p.items().len());
                self.workspace.move_item(from, view, to, end);
            }
            _ => return false,
        }
        true
    }
}
