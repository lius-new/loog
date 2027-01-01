//! Clicking and dragging.

use super::dock::DockHit;
use super::extensions_page::ExtensionHit;
use super::history::HistoryHit;
use super::keymap_page::KeymapHit;
use super::settings_page::SettingsHit;
use crate::features::localization::tr;
use super::*;
use loog_editor_core::text::{Assoc, Selection};
use loog_extension_host::PaletteTrigger;
use crate::features::extensions::ui::PointerPhase;

/// Whether nothing at this place does anything when pressed.
fn blank(hit: Option<Hit>) -> bool {
    matches!(
        hit,
        None | Some(
            Hit::Panel
                | Hit::GitArea
                | Hit::SearchArea
                | Hit::Settings(_, SettingsHit::Blank)
                | Hit::Keymap(_, KeymapHit::Blank)
                | Hit::Extensions(_, ExtensionHit::Blank)
                | Hit::History(HistoryHit::NavArea | HistoryHit::LogArea | HistoryHit::DetailArea)
                | Hit::Dock(DockHit::ProblemsArea)
        )
    )
}

impl Shell {
    pub(super) fn pressed(&mut self, x: f32, y: f32, button: Button, extend: bool, clicks: u8) -> bool {
        let done = self.press_place(x, y, button, extend, clicks);
        // Whatever the press gave the keys to, a field under it takes it too.
        if button != Button::Primary || !self.field().is_some_and(|field| field.press(x, y, clicks, extend)) {
            return done;
        }
        self.drag = Some(Drag::Field);
        true
    }

    fn press_place(&mut self, x: f32, y: f32, button: Button, extend: bool, clicks: u8) -> bool {
        self.pointer = (x, y);
        // Whoever presses on has stopped waiting for a menu.
        self.git.starts_wanted = None;
        // A press beside the card over the code takes the keys from it.
        if !matches!(self.hits.at(x, y), Some(Hit::Hover | Hit::HoverAct(_) | Hit::MenuRow(_))) && self.popup.is_none() {
            self.leave_card();
        }
        // A press on a blank place takes the keys from the field that has them.
        let target = self.hits.at(x, y);
        // A press beside the history closes it, and goes where it was aimed.
        if self.notices.open && !matches!(target, Some(Hit::Notice(_))) {
            self.notices.close();
        }
        // A press beside a list over the code closes it.
        if !matches!(target, Some(Hit::PickRow(_) | Hit::PickClose | Hit::Panel)) {
            self.language.picker = None;
        }
        if button == Button::Primary && blank(target) && !self.covered() && self.field().is_some() {
            self.focus_widget(None);
            self.focus = Focus::Nowhere;
            return true;
        }
        let Some(hit) = target else { return false };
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
            (Button::Secondary, Hit::Hover) => {
                self.card_menu(x, y);
                true
            }
            (Button::Primary, _) => self.primary(hit, x, y, extend, clicks),
            (Button::Middle, Hit::Tab(pane, view) | Hit::TabClose(pane, view)) => {
                self.run(Command::CloseTab(pane, view));
                true
            }
            (Button::Secondary, Hit::Tab(pane, view) | Hit::TabClose(pane, view)) => {
                self.tab_menu(x, y, pane, view);
                true
            }
            (Button::Secondary, Hit::TerminalGrid(id)) => {
                self.terminal_secondary(id);
                true
            }
            (Button::Secondary, Hit::TerminalTab(id) | Hit::TerminalClose(id)) => {
                self.terminal_tab_menu(x, y, id);
                true
            }
            (Button::Middle, Hit::TerminalTab(id) | Hit::TerminalClose(id)) => {
                self.close_terminal(id);
                true
            }
            (Button::Secondary, Hit::Trail(depth)) => {
                self.symbol_menu(x, y, depth);
                true
            }
            (Button::Secondary, Hit::Tree(row)) => {
                self.focus = Focus::Tree;
                self.tree_menu(x, y, Some(row));
                true
            }
            (Button::Secondary, Hit::Change(entry) | Hit::ChangeTick(entry) | Hit::ChangeAct(entry, _)) => {
                self.change_menu(x, y, entry);
                true
            }
            (Button::Secondary, Hit::History(super::history::HistoryHit::Commit(index))) => {
                if let Some(oid) = self.history.oid_at(index) {
                    self.log_commit_menu(x, y, oid);
                }
                true
            }
            (Button::Secondary, Hit::History(super::history::HistoryHit::Ref(index))) => {
                self.ref_menu(x, y, index);
                true
            }
            (Button::Secondary, Hit::Hub(branch_hub::HubHit::Row(row) | branch_hub::HubHit::More(row))) => {
                self.hub_menu(x, y, row);
                true
            }
            (Button::Secondary, Hit::TreeArea) => {
                self.tree_menu(x, y, None);
                true
            }
            (Button::Secondary, Hit::Reading(preview::Place::View(view))) => {
                let Some(pane) = self.workspace.pane_of(view) else { return false };
                self.workspace.core.activate_pane(pane);
                self.popup = Some(super::menus::list_menu(x, y, vec![MenuItem::new(tr("Back to Source"), Command::Do(Action::ToggleMarkdown))]));
                true
            }
            (Button::Secondary, Hit::Code(pane)) => {
                self.workspace.core.activate_pane(pane);
                self.focus = Focus::Text;
                self.editor_menu(x, y);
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
        // A menu opened by pressing a control hangs from it, so the control
        // stays in sight. A row of a menu is no such control.
        let control = self.hits.rect_of(&hit).filter(|_| !matches!(hit, Hit::MenuRow(_) | Hit::SubRow(..)));
        let done = self.act_on_press(hit, x, y, extend, clicks);
        if let Some(control) = control {
            self.hang_menu(control, (x, y));
        }
        done
    }

    fn act_on_press(&mut self, hit: Hit, x: f32, y: f32, extend: bool, clicks: u8) -> bool {
        match hit {
            Hit::ToggleSidebar => self.sidebar = !self.sidebar,
            Hit::Problems => self.show_dock(dock::Dock::Problems),
            Hit::Menu => self.project_menu(),
            Hit::Manage => self.manage_menu(),
            Hit::Notice(hit) => self.notice_hit(hit),
            Hit::Path(up) => self.path_menu(up),
            Hit::Trail(_) => self.trail_menu(),
            Hit::Outline(hit) => self.press_outline(hit),
            Hit::Status(part) => self.status_menu(part),
            Hit::Highlighting(hit) => self.highlight_hit(hit),
            Hit::Services(hit) => self.service_hit(hit),
            Hit::Minimize => self.requests.push(Request::Minimize),
            Hit::Maximize => self.requests.push(Request::ToggleMaximize),
            Hit::CloseWindow => self.requests.push(Request::Close),
            Hit::Update => self.activate_update(),
            Hit::Restricted => self.review_trust(),
            Hit::Lightbulb => self.ask_code_actions(),
            Hit::GitPeek(hit) => self.peek_hit(hit),
            Hit::QuickFix(index) => self.choose_fix(index),
            Hit::Hover => self.press_card(x, y, extend, clicks),
            Hit::HoverAct(act) => self.hover_act(act),
            Hit::PickRow(row) if self.picker_open() => self.take_pick(row),
            Hit::PickRow(row) => self.pick_completion(row),
            Hit::PickClose => self.language.picker = None,
            Hit::Conflict(pane, line, resolution) => self.resolve_conflict(pane, line, resolution),
            Hit::Tab(pane, view) => {
                self.workspace.core.activate(pane, view);
                if clicks == 2 {
                    self.workspace.core.promote_preview(pane, view);
                }
                self.focus = Focus::Text;
                self.follow = true;
                self.pick_up(Drag::Tab(pane, view), x, y, clicks, None);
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
            Hit::Reading(place) => {
                if let preview::Place::View(view) = place {
                    if let Some(pane) = self.workspace.pane_of(view) {
                        self.workspace.core.activate_pane(pane);
                    }
                }
                self.press_reading(place, x, y, extend);
            }
            Hit::ReadingCopy(place, node) => self.copy_code(place, node),
            Hit::Sash(index) => self.drag = Some(Drag::Sash(index)),
            Hit::SidebarSash => self.drag = Some(Drag::Sidebar),
            Hit::GitSash => self.drag = Some(Drag::GitSash),
            Hit::TerminalSash => self.drag = Some(Drag::TerminalSash),
            Hit::TerminalGrid(id) => self.terminal_press(id, x, y, extend, self.ctrl_held),
            Hit::TerminalTab(id) => {
                self.terminals.select(id);
                self.focus = Focus::Terminal;
                self.press_terminal_tab(id, x, y);
            }
            Hit::TerminalClose(id) => self.close_terminal(id),
            Hit::TerminalStrip(_) => return false,
            Hit::TerminalTool(tool) => {
                self.aim_tool(tool, x, y);
                self.terminal_tool_click(tool);
            }
            Hit::FreeSash(index, _) => self.drag = Some(Drag::FreeSash(index)),
            Hit::TerminalSplitSash(left, right) => self.drag = Some(Drag::TerminalSplit(left, right)),
            Hit::TerminalFind(0) => self.close_terminal_find(),
            Hit::TerminalFind(step) => self.step_terminal_search(i32::from(step)),
            Hit::TerminalFindField => self.focus = Focus::TerminalFind,
            Hit::TerminalRenameField => self.focus = Focus::TerminalRename,
            Hit::Dock(DockHit::OutputArea) => {
                self.press_output(x, y);
                self.drag = Some(Drag::Output);
            }
            Hit::Dock(hit) => self.dock_click(hit),
            Hit::History(hit) => self.history_click(hit, clicks),
            Hit::CommitField => self.focus = Focus::Commit,
            Hit::Commit => self.commit(),
            Hit::Sync(what) => self.git_sync(what),
            Hit::Change(entry) => self.press_change(entry, self.ctrl_held, extend),
            Hit::ChangeTick(entry) => self.tick_change(entry),
            Hit::ChangeAct(entry, act) => self.act_on_change(entry, act),
            Hit::ChangesHeader => self.fold_changes(),
            Hit::Repositories => self.target_menu(x, y),
            Hit::BranchHere => self.branch_here(),
            Hit::AbortOperation => self.git_act(super::git_panel::GitAct::Abort),
            Hit::ChangesTree => {
                self.git.tree = !self.git.tree;
                self.keep_git_choices();
            }
            Hit::ChangesTick => self.tick_all(),
            Hit::Folder(row) => self.fold_folder(row),
            Hit::FolderDiscard(row) => self.discard_folder(row),
            Hit::MergeDone => self.finish_merge(),
            Hit::BlameLine(pane, line) => self.show_blamed(pane, line),
            Hit::EditorHead(pane, act) => self.press_editor_head(pane, act),
            Hit::CompareSide(pane, newer) => self.press_compare_side(pane, newer),
            Hit::CompareSwap(pane) => self.swap_compared(pane),
            Hit::CompareBoth(pane) => self.compare_both_ways(pane),
            Hit::DiffHead(pane, act) => self.press_diff_head(pane, act),
            Hit::DiffFileTick(pane, section) => self.tick_diff_file(pane, section),
            Hit::DiffFileDiscard(pane, section) => self.discard_diff_file(pane, section),
            Hit::TodoRow(at) => self.press_todo(at),
            Hit::TodoAction(at) => {
                if let Some(r) = self.hits.rect_of(&Hit::TodoAction(at)) {
                    self.todo_menu(at, r);
                }
            }
            Hit::TodoStart => self.start_todo(),
            Hit::TodoCancel => self.close_todo(),
            Hit::TodoArea => {}
            Hit::MergeClose => self.merge = None,
            Hit::MergeAgain => self.start_merge_over(),
            Hit::OpenThreeWay(pane) => self.open_three_way(pane),
            Hit::MergeSide(_) => {}
            Hit::CommitHistory => {
                if let Some(r) = self.hits.rect_of(&Hit::CommitHistory) {
                    self.message_menu(r);
                }
            }
            Hit::CommitOptions => {
                if let Some(r) = self.hits.rect_of(&Hit::CommitOptions) {
                    self.commit_menu(r);
                }
            }
            Hit::Continue => self.continue_operation(),
            Hit::Diff(pane) => {
                self.workspace.core.activate_pane(pane);
                self.focus = Focus::Text;
            }
            Hit::DiffOpenFile(pane, section) => self.open_diff_file(pane, section),
            Hit::DiffOpenChanges(pane, section) => self.open_diff_changes(pane, section),
            Hit::DiffHeading(pane, section) => self.fold_diff(pane, section),
            Hit::DiffFoldAll(pane) => self.fold_all_diffs(pane),
            Hit::DiffSpace => self.toggle_ignore_space(),
            Hit::DiffLink => {
                self.git.link = !self.git.link;
                self.keep_git_choices();
            }
            Hit::DiffLayout(split) => self.set_diff_layout(split),
            Hit::DiffStep(pane, down) => self.step_change(pane, down),
            Hit::DiffColumn(pane, side) => self.press_diff(pane, side, x, y, extend, clicks),
            Hit::DiffSash => self.drag = Some(Drag::DiffSash),
            Hit::HistorySash(which) => self.drag = Some(Drag::HistorySash(which)),
            Hit::DiffChange(pane) => self.press_change_block(pane),
            Hit::DiffDiscard(pane, section, at) => self.ask_discard_block(pane, section, at),
            Hit::DiffTick(pane, section, at) => self.tick_block(pane, section, at),
            Hit::DiffLine(pane, section, at, nth) => {
                // Held, it does the same to every line it passes.
                if let Some(take) = self.tick_line(pane, section, at, nth, None) {
                    self.drag = Some(Drag::Ticks(pane, take));
                }
            }
            Hit::CommitFile(row) => self.press_commit_file(row),
            Hit::CommitFolder(row) => self.fold_commit_folder(row),
            Hit::GitArea => return false,
            Hit::Tree(index) => {
                let Some(row) = self.explorer.rows.get(index) else { return false };
                let (path, is_dir) = (row.path.clone(), row.is_dir);
                self.focus = Focus::Tree;
                self.explorer.selected = Some(path.clone());
                // Closed from where it is held, a folder stays in sight there.
                if is_dir && self.tree_pinned.contains(&index) {
                    let above = index.saturating_sub(self.explorer.rows[index].depth);
                    self.explorer.scroll = above as f32 * ROW_H;
                }
                if is_dir {
                    self.explorer.toggle(&path);
                } else {
                    // Opened when it is let go, unless it is carried off first.
                    self.pick_up(Drag::File, x, y, clicks, Some(path));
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
            Hit::Branch => self.open_hub(),
            Hit::Hub(hit) => self.hub_click(hit, x, y),
            Hit::Extensions(pane, hit) => {
                self.workspace.core.activate_pane(pane);
                self.focus = Focus::Text;
                self.extensions_click(hit);
            }
            Hit::SearchField => self.focus = Focus::Query,
            Hit::SearchReplaceField => self.focus = Focus::SearchReplace,
            Hit::SearchReplaceAll => self.ask_replace_everywhere(),
            Hit::SearchArea | Hit::Panel => return false,
            Hit::SearchTool(tool) => self.press_search_tool(tool),
            Hit::SearchOption(index) => self.toggle_search_option(index),
            Hit::SearchRow(row) => self.press_result(row, clicks),
            Hit::FindField => self.focus = Focus::Find,
            Hit::ReplaceField => self.focus = Focus::Replace,
            Hit::ReplaceToggle => {
                if let Some(find) = &mut self.find {
                    find.replacing = !find.replacing;
                }
                self.focus = Focus::Find;
            }
            Hit::FindOption(index) => self.toggle_option(index),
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
            Hit::PaletteRow(row) => self.choose_row(row),
            Hit::Palette => return false,
            // Taken before this match.
            Hit::Widget(_) | Hit::Surface(_) | Hit::SurfaceStatus(_) => {}
            Hit::MenuRow(index) => self.press_menu_row(0, index),
            Hit::SubRow(depth, index) => self.press_menu_row(depth, index),
            Hit::MenuForget(index) => self.forget_menu_row(index),
            Hit::DialogButton(index) => {
                let command = self.dialog.as_ref().and_then(|d| d.buttons.get(index).map(|b| b.1.clone()));
                if let Some(command) = command {
                    self.run(command);
                }
            }
            Hit::DialogPart(index) => {
                let command = self.dialog.as_ref().and_then(|d| match d.parts.get(index) {
                    Some(DialogPart::Choice { command, .. }) => Some(command.clone()),
                    Some(DialogPart::List { more: Some((_, command)), .. }) => Some(command.clone()),
                    _ => None,
                });
                if let Some(command) = command {
                    self.run(command);
                }
            }
            Hit::DialogLink => {
                if let Some((_, command)) = self.dialog.as_ref().and_then(|d| d.link.clone()) {
                    self.run(command);
                }
            }
            // A dialog stays until it is answered.
            Hit::Backdrop => {
                // A menu over the hub closes first.
                if self.popup.is_none() && self.prompt.is_none() {
                    self.hub = None;
                }
                self.prompt = None;
                self.popup = None;
                self.highlighting = None;
                self.language_panel = false;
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

    /// The offset the pointer is on. Unlike `offset_under`, none in the blank
    /// past the end of a line, below the text or left of it.
    pub(super) fn offset_at_pointer(&mut self, pane: PaneId, x: f32, y: f32) -> Option<usize> {
        let offset = self.offset_under(pane, x, y)?;
        let (at_x, at_y) = self.point_of(pane, offset)?;
        let line = self.code.line_height;
        if y < at_y || y >= at_y + line {
            return None;
        }
        let buffer = self.workspace.editor(pane)?.buffer();
        let ends = offset == buffer.line_end(buffer.line_of(offset));
        (!ends || x <= at_x + 1.0).then_some(offset)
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
        if line.is_some_and(|line| self.press_change_bar(pane, x, line)) {
            return;
        }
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
        let before = self.hits.at(self.pointer.0, self.pointer.1);
        self.pointer = (x, y);
        if self.drag == Some(Drag::CardText) {
            self.drag_card(x, y);
            return true;
        }
        if let Some(Drag::Reading(place)) = self.drag {
            self.drag_reading(place, x, y);
            return true;
        }
        if self.drag_widget(x, y, PointerPhase::Move) || self.surface_moved(x, y, false) {
            return true;
        }
        self.hover_widget(x, y);
        let hover = self.hits.at(x, y);
        let changed = before != hover;
        // The pointer chooses the row it moves onto; a list scrolled under it
        // keeps the row the keys left.
        if let (Some(Hit::PaletteRow(row) | Hit::PaletteAction(row)), Some(palette)) = (hover, &mut self.palette) {
            palette.hover(row);
        }
        // Resting on a row of a menu lists its folder, and leaving it closes the list.
        if changed && self.popup.is_some() {
            match hover {
                Some(Hit::MenuRow(index)) => self.list_beside(0, index),
                Some(Hit::SubRow(depth, index)) => self.list_beside(depth, index),
                _ => {}
            }
        }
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
            Some(Drag::Sash(index)) => {
                let Some(sash) = self.sashes.get(index).cloned() else { return changed };
                let position = match sash.axis {
                    crate::domain::pane_layout::Axis::Horizontal => x,
                    crate::domain::pane_layout::Axis::Vertical => y,
                };
                let min = crate::domain::pane_layout::MinSize { width: 160.0, height: 100.0 };
                self.workspace.core.layout_mut().resize(&sash, position, min)
            }
            Some(Drag::Output) => self.drag_output(x, y),
            // Taken up where the pointer is noted.
            Some(Drag::CardText | Drag::Reading(_)) => true,
            Some(Drag::Field) => {
                if let Some(field) = self.field() {
                    field.drag(x, y);
                }
                true
            }
            Some(Drag::Terminal(id)) => {
                self.terminal_drag(id, x, y);
                true
            }
            Some(Drag::TerminalSplit(left, right)) => self.drag_terminal_split(left, right, x),
            Some(Drag::FreeSash(index)) => self.drag_free_sash(index, x, y),
            Some(Drag::TerminalTab { id, grab, from, to }) => self.drag_terminal_tab(id, grab, from, to, x, y),
            Some(Drag::TerminalSash) => {
                let height = self.window.1 - STATUS_H - y;
                // Dragging the edge of a maximized panel sizes it by hand again.
                let restored = std::mem::take(&mut self.terminals.maximized);
                std::mem::replace(&mut self.terminals.height, height) != height || restored
            }
            Some(Drag::DiffText(pane, side)) => self.drag_diff(pane, side, x, y),
            Some(Drag::Change(_)) => self.carried(x, y),
            Some(Drag::DiffSash) => self.drag_diff_sash(x),
            Some(Drag::HistorySash(which)) => self.drag_history_sash(which, x, y),
            Some(Drag::GitSash) => {
                self.git_width = (self.window.0 - x).clamp(220.0, (self.window.0 * 0.6).max(220.0));
                true
            }
            Some(Drag::Sidebar) => {
                let width = x.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
                std::mem::replace(&mut self.sidebar_width, width) != width
            }
            Some(Drag::OutlineSplit) => {
                self.drag_outline(y);
                true
            }
            Some(Drag::SearchSplit) => {
                self.drag_search(y);
                true
            }
            // The sides of a split diff light up under the pointer.
            None => match hover {
                Some(Hit::TerminalGrid(id)) => self.terminal_moved(id, x, y),
                _ => {
                    let unlinked = self.hover_link(false);
                    // The gutter answers by place: its fold arrows and change
                    // bars light apart from each other.
                    unlinked
                        || matches!(hover, Some(Hit::Gutter(_)))
                        || matches!(hover, Some(Hit::DiffChange(..) | Hit::DiffDiscard(..) | Hit::DiffTick(..) | Hit::DiffLine(..))) && self.git.link
                }
            },
            Some(Drag::Tab(..) | Drag::File) => self.carried(x, y),
            Some(Drag::Todo(from)) => match self.hits.at(x, y) {
                Some(Hit::TodoRow(to) | Hit::TodoAction(to)) => self.drag_todo(from, to),
                _ => false,
            },
            Some(Drag::Ticks(held, take)) => match self.hits.at(x, y) {
                Some(Hit::DiffLine(pane, section, at, nth)) if pane == held => {
                    self.tick_line(pane, section, at, nth, Some(take)).is_some()
                }
                _ => false,
            },
        };
        changed || dragged
    }

    pub(super) fn released(&mut self, x: f32, y: f32) -> bool {
        if self.drag_widget(x, y, PointerPhase::Up) || self.surface_moved(x, y, true) {
            return true;
        }
        match self.drag.take() {
            Some(Drag::Reading(place)) => {
                self.release_reading(place, x, y);
                return true;
            }
            Some(drag @ (Drag::Tab(..) | Drag::File | Drag::Change(_))) => {
                self.put_down(drag);
                return true;
            }
            Some(Drag::TerminalTab { id, .. }) if self.terminal_map.is_some() => {
                self.drop_terminal(id);
                return true;
            }
            Some(Drag::TerminalTab { id, to: Some(to), .. }) => {
                // `to` counts within the tab's own strip.
                let beside = self.region_ids(self.region_of(id)).get(to).copied();
                let at = beside.and_then(|beside| self.terminals.ids().iter().position(|&one| one == beside));
                if let Some(at) = at {
                    self.terminals.model.move_to(id, at);
                }
                return true;
            }
            _ => {}
        }
        true
    }
}
