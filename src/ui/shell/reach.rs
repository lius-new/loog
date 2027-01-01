//! Everything that can be worked from the keyboard or read by a screen reader.
//! It is made from the places that answer the pointer, so whatever can be
//! clicked is reached and there is no second list to keep: a place is named by
//! the words drawn on it, and worked by clicking it.
//!
//! F6 goes from one part of the window to the next, Tab and the arrows through
//! the controls of a part, Enter and Space work one, Shift+F10 opens its menu
//! and Escape goes back to the text.

use super::dock::DockHit;
use super::history::HistoryHit;
use super::notices::NoticeHit;
use super::outline::OutlineHit;
use super::search_panel::SearchTool;
use super::settings_page::SettingsHit;
use super::*;
use crate::features::localization::{tr, tr_with};
use loog_render::{AccessNode, AccessText, Action, Button, Canvas, Event, Key, Modifiers, Paint, Rect, Role};
use std::collections::HashSet;
use std::sync::Arc;

/// The most of a document a screen reader is given at once: the lines that
/// show and these many on either side, up to so many bytes.
const AROUND: usize = 200;
const MOST: usize = 200_000;

/// The parts of the window, in the order F6 goes through them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Region {
    Title,
    Side,
    Editor,
    Git,
    Panel,
    Status,
    /// What is open over the window, which has the pointer and the keys.
    Over,
}

impl Region {
    fn name(self) -> &'static str {
        match self {
            Region::Title => tr("Title bar"),
            Region::Side => tr("Side bar"),
            Region::Editor => tr("Editor"),
            Region::Git => tr("Source Control"),
            Region::Panel => tr("Panel"),
            Region::Status => tr("Status bar"),
            Region::Over => tr("Popup"),
        }
    }

    /// The name key files know the part by.
    fn id(self) -> &'static str {
        match self {
            Region::Title => "title",
            Region::Side => "side",
            Region::Editor => "editor",
            Region::Git => "git",
            Region::Panel => "panel",
            Region::Status => "status",
            Region::Over => "over",
        }
    }
}

pub(super) struct Entry {
    pub(super) hit: Hit,
    pub(super) rect: Rect,
    pub(super) region: Region,
    pub(super) node: AccessNode,
}

#[derive(Default)]
pub(super) struct Reach {
    /// A screen reader has asked for the window. Until one has, no words or
    /// text are gathered for it.
    pub(super) asked: std::cell::Cell<bool>,
    pub(super) entries: Vec<Entry>,
    /// The control the keyboard is on, when it is not in the text.
    pub(super) at: Option<Hit>,
    /// Its place among those of its part, for when it goes away.
    index: usize,
    /// A step past the last control shown, taken once the list has scrolled.
    onward: Option<(Hit, isize)>,
    /// The text of the terminal with the keys, and its caret.
    screen: Option<(u64, String, usize)>,
    /// Where the text given out starts in its document.
    base: usize,
    /// What has been said already.
    heard: Option<u64>,
    counted: usize,
    offered: Option<String>,
    /// A command is pressing a key on the person's behalf.
    replaying: bool,
}

fn key_of(hit: &Hit) -> u64 {
    loog_ui::core::id(&format!("{hit:?}"))
}

/// The part a place belongs to and what it is; none for what only takes the
/// pointer: blank ground, edges that are dragged and lists as a whole.
fn classify(hit: &Hit) -> Option<(Region, Role)> {
    use self::Region::*;
    use loog_render::Role::{Button, Checkbox, ComboBox, Document, ListItem, MenuItem, Switch, Tab, TextField};
    Some(match hit {
        Hit::Sash(_)
        | Hit::SidebarSash
        | Hit::GitSash
        | Hit::DiffSash
        | Hit::HistorySash(_)
        | Hit::TerminalSash
        | Hit::TerminalSplitSash(..)
        | Hit::FreeSash(..)
        | Hit::TabStrip(_)
        | Hit::TreeArea
        | Hit::SearchArea
        | Hit::GitArea
        | Hit::Hub(branch_hub::HubHit::Area)
        | Hit::ChangesTree
        | Hit::Gutter(_)
        | Hit::DiffColumn(..)
        | Hit::DiffChange(_)
        | Hit::Palette
        | Hit::Panel
        | Hit::Backdrop
        | Hit::Dock(DockHit::OutputArea | DockHit::ProblemsArea)
        | Hit::History(HistoryHit::NavArea | HistoryHit::LogArea | HistoryHit::DetailArea)
        | Hit::Outline(OutlineHit::Area)
        | Hit::Settings(_, SettingsHit::Blank)
        | Hit::Keymap(_, keymap_page::KeymapHit::Blank)
        | Hit::Extensions(_, extensions_page::ExtensionHit::Blank)
        | Hit::Notice(NoticeHit::Panel | NoticeHit::Line)
        | Hit::SearchTool(SearchTool::Thumb) => return None,
        Hit::Menu | Hit::Update | Hit::Restricted | Hit::ToggleSidebar | Hit::Minimize | Hit::Maximize | Hit::CloseWindow | Hit::Path(_) | Hit::Trail(_) => (Title, Button),
        Hit::Tree(_) | Hit::Recent(_) | Hit::SearchRow(_) | Hit::Outline(OutlineHit::Row(_)) => (Side, ListItem),
        Hit::SideTab(_) => (Side, Tab),
        Hit::SearchField | Hit::SearchReplaceField => (Side, TextField),
        Hit::SearchOption(_) => (Side, Checkbox),
        Hit::RecentForget(_) | Hit::CloneRow | Hit::CancelClone | Hit::OpenFolder | Hit::SearchTool(_) | Hit::SearchReplaceAll | Hit::Outline(_) => (Side, Button),
        Hit::Tab(..) => (Editor, Tab),
        Hit::Code(_) => (Editor, Document),
        Hit::FindField | Hit::ReplaceField => (Editor, TextField),
        Hit::FindOption(_) | Hit::DiffTick(..) | Hit::DiffLine(..) => (Editor, Checkbox),
        Hit::Settings(_, SettingsHit::Search | SettingsHit::AssocField(_) | SettingsHit::ShellField(_)) | Hit::Keymap(_, keymap_page::KeymapHit::Search) | Hit::Extensions(_, extensions_page::ExtensionHit::Search) => {
            (Editor, TextField)
        }
        Hit::Settings(_, SettingsHit::Toggle(_) | SettingsHit::ExtensionToggle(..)) => (Editor, Switch),
        Hit::Settings(_, SettingsHit::Choose(_) | SettingsHit::ExtensionChoose(..)) => (Editor, ComboBox),
        Hit::Keymap(_, keymap_page::KeymapHit::Row(_)) | Hit::Extensions(_, extensions_page::ExtensionHit::Row(_)) => (Editor, ListItem),
        Hit::TabClose(..)
        | Hit::Welcome(_)
        | Hit::Extensions(..)
        | Hit::Preview(_)
        | Hit::Reading(_)
        | Hit::ReadingCopy(..)
        | Hit::ReplaceToggle
        | Hit::FindPrevious
        | Hit::FindNext
        | Hit::FindClose
        | Hit::ReplaceOne
        | Hit::ReplaceAll
        | Hit::Lightbulb
        | Hit::GitPeek(_)
        | Hit::Conflict(..)
        | Hit::QuickFix(_)
        | Hit::Hover
        | Hit::HoverAct(_)
        | Hit::PickRow(_)
        | Hit::PickClose
        | Hit::Diff(_)
        | Hit::DiffOpenFile(..)
        | Hit::DiffOpenChanges(..)
        | Hit::DiffHeading(..)
        | Hit::DiffFoldAll(_)
        | Hit::DiffLink
        | Hit::DiffSpace
        | Hit::DiffLayout(_)
        | Hit::DiffStep(..)
        | Hit::DiffDiscard(..)
        | Hit::DiffFileDiscard(..)
        | Hit::DiffHead(..)
        | Hit::Surface(_)
        | Hit::Widget(_)
        | Hit::Pinned(..)
        | Hit::Settings(..)
        | Hit::Keymap(..) => (Editor, Button),
        Hit::Change(_) | Hit::Folder(_) => (Git, ListItem),
        Hit::ChangeTick(_) | Hit::ChangesTick | Hit::DiffFileTick(..) => (Git, Checkbox),
        Hit::CommitField => (Git, TextField),
        Hit::BlameLine(..) | Hit::CompareSide(..) | Hit::CompareSwap(_) | Hit::CompareBoth(_) | Hit::TodoArea | Hit::TodoRow(_) | Hit::TodoAction(_) | Hit::TodoStart | Hit::TodoCancel | Hit::MergeDone | Hit::MergeClose | Hit::MergeSide(_) | Hit::Commit | Hit::CommitOptions | Hit::CommitHistory | Hit::Continue | Hit::Sync(_) | Hit::ChangesHeader | Hit::ChangeAct(..) | Hit::FolderDiscard(_) => (Git, Button),
        Hit::Repositories | Hit::BranchHere | Hit::AbortOperation => (Git, Button),
        Hit::EditorHead(..) | Hit::OpenThreeWay(_) => (Editor, Button),
        Hit::MergeAgain => (Git, Button),
        Hit::Hub(branch_hub::HubHit::Field) => (Over, TextField),
        Hit::Hub(branch_hub::HubHit::Row(_)) => (Over, ListItem),
        Hit::Hub(_) => (Over, Button),
        Hit::TerminalGrid(_) => (Panel, Document),
        Hit::TerminalTab(_) | Hit::Dock(DockHit::Tab(_)) => (Panel, Tab),
        Hit::Dock(DockHit::Problem(_)) | Hit::CommitFile(_) | Hit::CommitFolder(_) | Hit::History(HistoryHit::Commit(_) | HistoryHit::File(_) | HistoryHit::Ref(_)) => (Panel, ListItem),
        Hit::History(HistoryHit::Filter) | Hit::TerminalFindField | Hit::TerminalRenameField
        | Hit::Dock(DockHit::OutputFilter) => (Panel, TextField),
        Hit::Dock(_) | Hit::History(_) | Hit::TerminalClose(_) | Hit::TerminalStrip(_) | Hit::TerminalTool(_) | Hit::TerminalFind(_) => (Panel, Button),
        Hit::Problems | Hit::Manage | Hit::Branch | Hit::Status(_) | Hit::SurfaceStatus(_) | Hit::Notice(NoticeHit::Bell) => (Status, Button),
        Hit::MenuRow(_) | Hit::SubRow(..) => (Over, MenuItem),
        Hit::PaletteRow(_) => (Over, ListItem),
        Hit::Notice(_) | Hit::MenuForget(_) | Hit::PaletteAction(_) | Hit::DialogButton(_) | Hit::DialogPart(_) | Hit::DialogLink | Hit::Highlighting(_) | Hit::Services(_) => (Over, Button),
    })
}

/// What a control that shows no words is called.
fn icon_name(hit: &Hit) -> Option<&'static str> {
    use super::history::HistoryHit as H;
    Some(match hit {
        Hit::Menu => tr("Project menu"),
        Hit::ToggleSidebar => tr("Toggle side bar"),
        Hit::Minimize => tr("Minimize"),
        Hit::Maximize => tr("Maximize"),
        Hit::CloseWindow => tr("Close window"),
        Hit::Manage => tr("Manage"),
        Hit::TabClose(..) => tr("Close tab"),
        Hit::RecentForget(_) | Hit::MenuForget(_) => tr("Remove from list"),
        Hit::Notice(NoticeHit::Bell) => tr("Notifications"),
        Hit::Notice(NoticeHit::Close) => tr("Close notifications"),
        Hit::Notice(NoticeHit::Dismiss(_)) => tr("Dismiss notification"),
        Hit::Notice(NoticeHit::Copy(_)) => tr("Copy notification"),
        Hit::Notice(NoticeHit::Details(_)) => tr("Show details"),
        Hit::Notice(NoticeHit::HideDetails) => tr("Hide details"),
        Hit::SearchTool(SearchTool::Split) => tr("Open results in a pane"),
        Hit::SearchTool(SearchTool::Refresh) => tr("Search again"),
        Hit::SearchTool(SearchTool::Clear) => tr("Clear search"),
        Hit::SearchTool(SearchTool::Replace) => tr("Toggle replace"),
        Hit::SearchTool(SearchTool::Filters) => tr("Toggle file filters"),
        Hit::SearchTool(SearchTool::CollapseAll) => tr("Collapse all"),
        Hit::SearchTool(SearchTool::ReplaceMatch(_)) => tr("Replace this match"),
        Hit::SearchReplaceAll | Hit::ReplaceAll => tr("Replace all"),
        Hit::SearchOption(0) | Hit::FindOption(0) => tr("Match case"),
        Hit::SearchOption(1) | Hit::FindOption(1) => tr("Whole word"),
        Hit::SearchOption(_) | Hit::FindOption(_) => tr("Regular expression"),
        Hit::ReplaceToggle => tr("Toggle replace"),
        Hit::ReplaceOne => tr("Replace"),
        Hit::FindPrevious | Hit::TerminalFind(-1) => tr("Previous match"),
        Hit::FindNext | Hit::TerminalFind(1) => tr("Next match"),
        Hit::FindClose | Hit::TerminalFind(_) => tr("Close find"),
        Hit::Outline(OutlineHit::ExpandAll) => tr("Expand all"),
        Hit::Outline(OutlineHit::CollapseAll) => tr("Collapse all"),
        Hit::Outline(OutlineHit::Sort) => tr("Sort symbols"),
        Hit::Outline(OutlineHit::Split) => tr("Resize outline"),
        Hit::Outline(OutlineHit::Fold(_)) => tr("Expand or collapse"),
        Hit::TerminalClose(_) => tr("Close terminal"),
        Hit::TerminalTool(tool) => match tool {
            terminal::Tool::Stop => tr("Stop process"),
            terminal::Tool::New => tr("New terminal"),
            terminal::Tool::Shells => tr("Choose shell"),
            terminal::Tool::Split => tr("Split terminal"),
            terminal::Tool::Find => tr("Find in terminal"),
            terminal::Tool::More => tr("More actions"),
            terminal::Tool::Maximize => tr("Maximize panel"),
            _ => tr("All terminals"),
        },
        Hit::Dock(DockHit::Hide) => tr("Hide panel"),
        Hit::Dock(DockHit::ClearOutput) => tr("Clear output"),
        Hit::History(H::Refresh) => tr("Refresh history"),
        Hit::History(H::Layout) => tr("Change history layout"),
        Hit::History(H::CopyHash) => tr("Copy commit hash"),
        Hit::DiffDiscard(..) | Hit::FolderDiscard(_) => tr("Discard change"),
        Hit::DiffOpenFile(..) => tr("Open file"),
        Hit::DiffOpenChanges(..) => tr("Open changes"),
        Hit::DiffFoldAll(_) => tr("Collapse all"),
        Hit::DiffStep(_, true) => tr("Next change"),
        Hit::DiffStep(_, false) => tr("Previous change"),
        Hit::ChangeAct(_, act) => match act {
            git_panel::ChangeAct::OpenFile => tr("Open file"),
            git_panel::ChangeAct::Discard => tr("Discard change"),
            git_panel::ChangeAct::KeepCurrent => tr("Keep current"),
            git_panel::ChangeAct::TakeIncoming => tr("Take incoming"),
            git_panel::ChangeAct::Resolve => tr("Mark resolved"),
        },
        Hit::ChangeTick(_) => tr("Stage"),
        Hit::ChangesTick => tr("Stage all"),
        Hit::PaletteAction(_) => tr("Row action"),
        Hit::Settings(_, SettingsHit::Reset(_) | SettingsHit::ScaleReset | SettingsHit::ExtensionReset(..)) => tr("Reset"),
        Hit::Settings(_, SettingsHit::Step(_, up) | SettingsHit::ScaleStep(up) | SettingsHit::ExtensionStep(_, _, up)) => {
            if *up {
                tr("Increase")
            } else {
                tr("Decrease")
            }
        }
        Hit::Settings(_, SettingsHit::ListRemove(..) | SettingsHit::ShellRemove(_)) => tr("Remove"),
        Hit::Settings(_, SettingsHit::ListShift(_, _, up)) => {
            if *up {
                tr("Move up")
            } else {
                tr("Move down")
            }
        }
        Hit::Keymap(_, keymap_page::KeymapHit::Record) => tr("Record keys"),
        Hit::Keymap(_, keymap_page::KeymapHit::Edit(_)) => tr("Change shortcut"),
        Hit::Keymap(_, keymap_page::KeymapHit::Reset(_)) => tr("Reset shortcut"),
        Hit::Keymap(_, keymap_page::KeymapHit::Unbind(_)) => tr("Remove shortcut"),
        _ => return None,
    })
}

/// A list's rows that may go on past what shows.
fn scrolls(hit: &Hit) -> bool {
    matches!(
        hit,
        Hit::Tree(_)
            | Hit::SearchRow(_)
            | Hit::Outline(OutlineHit::Row(_) | OutlineHit::Fold(_))
            | Hit::Change(_)
            | Hit::ChangeTick(_)
            | Hit::ChangeAct(..)
            | Hit::Folder(_)
            | Hit::History(HistoryHit::Commit(_) | HistoryHit::File(_) | HistoryHit::Ref(_))
            | Hit::CommitFile(_)
            | Hit::Dock(DockHit::Problem(_))
            | Hit::Settings(..)
            | Hit::Keymap(..)
            | Hit::Extensions(..)
    )
}

/// A terminal's screen as lines of text, and where its cursor is in them.
pub(super) fn screen_text(snapshot: &crate::features::terminal::TerminalSnapshot) -> (String, usize) {
    let mut text = String::new();
    let mut caret = 0;
    for (row, runs) in snapshot.lines.iter().enumerate() {
        let mut line = String::new();
        let mut column = 0;
        for run in runs {
            line.extend(std::iter::repeat_n(' ', usize::from(run.start_col.saturating_sub(column))));
            line.push_str(&run.text);
            column = run.start_col + run.columns;
        }
        if row == usize::from(snapshot.cursor.0) {
            let at = usize::from(snapshot.cursor.1);
            let short = at.saturating_sub(line.chars().count());
            line.extend(std::iter::repeat_n(' ', short));
            caret = text.len() + line.char_indices().nth(at).map_or(line.len(), |(i, _)| i);
        }
        text.push_str(&line);
        text.push('\n');
    }
    (text, caret)
}

impl Shell {
    /// Whether something is open that takes the keys for itself.
    fn under_something(&self) -> bool {
        self.popup.is_some() || self.palette.is_some() || self.dialog.is_some() || self.prompt.is_some()
    }

    /// Records a terminal's screen for the screen reader.
    pub(super) fn note_screen(&mut self, id: u64, snapshot: &crate::features::terminal::TerminalSnapshot) {
        if self.reach.asked.get() {
            let (text, caret) = screen_text(snapshot);
            self.reach.screen = Some((id, text, caret));
        }
    }

    /// Makes the list of this frame, moves along it if a step is waiting, rings
    /// the control the keyboard is on and says what is new.
    pub(super) fn survey(&mut self, canvas: &mut Canvas<'_>) {
        let over = self.under_something() || self.covered() || self.notices.open;
        let library = {
            let mut nodes = Vec::new();
            self.controls.ui.access(&mut nodes);
            nodes
        };
        let places: Vec<(Rect, Hit)> = self.hits.iter().map(|(r, hit)| (r, *hit)).collect();
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        // Extensions draw in several places; what stands in the status bar is of it.
        let status = places.iter().find(|(_, hit)| *hit == Hit::Manage).map(|(rect, _)| rect.y);
        for (rect, hit) in places {
            let Some((mut region, role)) = classify(&hit) else { continue };
            if matches!(hit, Hit::Widget(_)) && status.is_some_and(|y| (rect.y - y).abs() < 4.0) {
                region = Region::Status;
            }
            // What lies under something open is not to be had.
            if over && region != Region::Over && !(self.prompt.is_some() && matches!(role, Role::TextField)) {
                continue;
            }
            let id = key_of(&hit);
            if rect.w < 1.0 || rect.h < 1.0 || !seen.insert(id) {
                continue;
            }
            let drawn = library.iter().find(|n| n.id == id).or_else(|| library.iter().find(|n| n.rect == rect));
            let name = icon_name(&hit)
                .map(str::to_owned)
                .or_else(|| drawn.filter(|n| !n.name.is_empty()).map(|n| n.name.clone()))
                .or_else(|| Some(canvas.words_in(rect)).filter(|words| !words.is_empty()))
                .unwrap_or_else(|| tr(if role == Role::TextField { "Text field" } else { "Button" }).to_owned());
            // A count alone does not say of what.
            let name = if hit == Hit::Problems { format!("{}: {name}", tr("Problems")) } else { name };
            let mut node = AccessNode {
                id,
                role,
                name,
                value: drawn.and_then(|n| n.value.clone()),
                checked: drawn.and_then(|n| n.checked),
                expanded: drawn.and_then(|n| n.expanded),
                selected: drawn.is_some_and(|n| n.selected),
                disabled: drawn.is_some_and(|n| n.disabled),
                focused: false,
                rect,
                parent: 0,
                range: None,
                text: None,
            };
            self.describe(&hit, rect, &mut node);
            entries.push(Entry { hit, rect, region, node });
        }
        self.reach.entries = entries;
        self.settle_reach();
        self.say_what_is_new(canvas);
        if let Some(entry) = self.reach.at.and_then(|at| self.reach.entries.iter().find(|e| e.hit == at)) {
            let r = entry.rect;
            let ring = Rect::new(r.x + 1.0, r.y + 1.0, (r.w - 2.0).max(2.0), (r.h - 2.0).max(2.0));
            canvas.ring(ring, 4.0, 2.0, &Paint::Solid(c().accent));
        }
    }

    /// The states that the application holds rather than the control.
    fn describe(&mut self, hit: &Hit, rect: Rect, node: &mut AccessNode) {
        match *hit {
            Hit::Tab(pane, view) => node.selected = self.workspace.pane(pane).and_then(|p| p.active()) == Some(view),
            Hit::Tree(row) => {
                if let Some(row) = self.explorer.rows.get(row) {
                    node.selected = self.explorer.selected.as_ref() == Some(&row.path);
                    node.expanded = row.is_dir.then_some(row.expanded);
                }
            }
            Hit::Settings(_, SettingsHit::Toggle(index)) => {
                let on = crate::features::settings::registry::defs().get(index).map(|def| def.get(&self.settings));
                if let Some(crate::features::settings::registry::Value::Bool(on)) = on {
                    node.checked = Some(on);
                }
            }
            Hit::Settings(_, SettingsHit::ExtensionToggle(section, index)) => {
                let shown = self.pages.settings.extension_value(section, index);
                node.checked = shown.and_then(|value| value.as_bool());
            }
            Hit::Settings(_, SettingsHit::Toggle(_) | SettingsHit::Choose(_)) => {}
            Hit::MenuRow(index) => {
                node.selected = self.popup.as_mut().and_then(|p| p.level_mut(0)).is_some_and(|p| p.selected == Some(index));
            }
            Hit::SubRow(depth, index) => {
                node.selected = self.popup.as_mut().and_then(|p| p.level_mut(depth)).is_some_and(|p| p.selected == Some(index));
            }
            Hit::PaletteRow(row) => node.selected = self.palette.as_ref().is_some_and(|p| p.selected == row),
            Hit::DialogButton(index) => node.selected = self.dialog.as_ref().is_some_and(|d| d.selected == index),
            Hit::Code(pane) => {
                node.name = self
                    .workspace
                    .pane_document(pane)
                    .map(|file| self.workspace.core.documents[&file].meta.name.clone())
                    .unwrap_or_else(|| tr("Editor").to_owned());
                if self.reach.asked.get() {
                    node.text = self.editor_text(pane, rect).map(Arc::new);
                }
            }
            Hit::TerminalGrid(id) => {
                node.name = tr("Terminal").to_owned();
                if let Some((_, text, caret)) = self.reach.screen.as_ref().filter(|screen| screen.0 == id) {
                    let rows = self.terminals.cell.1;
                    let lines = std::iter::once(0)
                        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
                        .take_while(|&at| at < text.len())
                        .enumerate()
                        .map(|(row, at)| (at, Rect::new(rect.x, rect.y + row as f32 * rows, rect.w, rows)))
                        .collect();
                    node.text = Some(Arc::new(AccessText { text: text.clone(), anchor: *caret, caret: *caret, lines }));
                }
            }
            _ => {}
        }
    }

    /// The part of a pane's document a screen reader reads through.
    fn editor_text(&mut self, pane: PaneId, rect: Rect) -> Option<AccessText> {
        let view = self.view_of(pane)?;
        let map = self.display_map(pane)?;
        let line_height = self.code.line_height;
        let editor = self.workspace.editor(pane)?;
        let buffer = editor.buffer();
        let count = buffer.line_count().max(1);
        let first = map.source_line(self.code.row_at(&map, view, view.area.y + 1.0)).min(count - 1);
        let last = map.source_line(self.code.row_at(&map, view, view.area.y + view.area.h - 1.0)).min(count - 1);
        let end_of = |line: usize| if line + 1 < count { buffer.line_start(line + 1) } else { buffer.len() };
        let start = buffer.line_start(first.saturating_sub(AROUND));
        let mut end = end_of((last + AROUND).min(count - 1));
        if end - start > MOST {
            end = start + MOST;
            while end > start && !buffer.is_grapheme_boundary(end) {
                end -= 1;
            }
        }
        let text = buffer.slice(start..end).into_owned();
        let place = |offset: usize| offset.clamp(start, end) - start;
        let selection = editor.selection_state();
        let lines = (first..=last)
            .map(|line| buffer.line_start(line))
            .filter(|&at| at >= start && at < end)
            .map(|at| {
                let y = view.area.y + map.row_of(buffer, at) as f32 * line_height - view.scroll.1;
                (at - start, Rect::new(rect.x, y, rect.w, line_height))
            })
            .collect();
        if pane == self.workspace.active_pane() {
            self.reach.base = start;
        }
        Some(AccessText {
            text,
            anchor: place(selection.anchor.unwrap_or(selection.cursor)),
            caret: place(selection.cursor),
            lines,
        })
    }

    /// Keeps the keyboard on a control that is there, and takes a step that
    /// waited for a list to scroll.
    fn settle_reach(&mut self) {
        let reach = &mut self.reach;
        if let Some((from, by)) = reach.onward.take() {
            let region = classify(&from).map(|c| c.0);
            let part: Vec<Hit> = reach.entries.iter().filter(|e| Some(e.region) == region).map(|e| e.hit).collect();
            let next = match part.iter().position(|hit| *hit == from) {
                Some(at) => part.get((at as isize + by).rem_euclid(part.len() as isize) as usize),
                None if by > 0 => part.first(),
                None => part.last(),
            };
            reach.at = next.copied().or(reach.at);
        }
        let Some(at) = reach.at else { return };
        let region = classify(&at).map(|c| c.0);
        let part: Vec<Hit> = reach.entries.iter().filter(|e| Some(e.region) == region).map(|e| e.hit).collect();
        match part.iter().position(|hit| *hit == at) {
            Some(index) => reach.index = index,
            None => reach.at = part.get(reach.index.min(part.len().saturating_sub(1))).copied(),
        }
    }

    fn say_what_is_new(&mut self, canvas: &mut Canvas<'_>) {
        let newest = self.notices.center.all().iter().map(|n| n.id).max().unwrap_or(0);
        if self.reach.heard.is_some_and(|heard| newest > heard) {
            if let Some(notice) = self.notices.center.get(newest) {
                canvas.request(Request::Announce(format!("{}. {}", notice.title, notice.summary)));
            }
        }
        self.reach.heard = Some(newest.max(self.reach.heard.unwrap_or(0)));
        let found = self.search.rows.iter().filter(|row| matches!(row, crate::ui::search::Row::Match(..))).count();
        if found != self.reach.counted {
            self.reach.counted = found;
            canvas.request(Request::Announce(tr_with("{count} results", &[("count", &found.to_string())])));
        }
        let offered = self.offered_completion();
        if offered != self.reach.offered {
            if let Some(label) = &offered {
                canvas.request(Request::Announce(label.clone()));
            }
            self.reach.offered = offered;
        }
    }

    /// The control that has the keys, for a screen reader to follow.
    fn focused_place(&self) -> Option<Hit> {
        if let Some(at) = self.reach.at.filter(|_| !self.under_something()) {
            return Some(at);
        }
        let chosen = |want: &dyn Fn(&Entry) -> bool| self.reach.entries.iter().find(|e| want(e)).map(|e| e.hit);
        if self.under_something() {
            return chosen(&|e| e.region == Region::Over && e.node.selected).or_else(|| chosen(&|e| matches!(e.node.role, Role::TextField)));
        }
        let pane = self.workspace.active_pane();
        match self.focus {
            Focus::Tree => chosen(&|e| matches!(e.hit, Hit::Tree(_)) && e.node.selected),
            Focus::Terminal => chosen(&|e| matches!(e.hit, Hit::TerminalGrid(_))),
            Focus::Find => Some(Hit::FindField),
            Focus::Replace => Some(Hit::ReplaceField),
            Focus::Query => Some(Hit::SearchField),
            Focus::SearchReplace => Some(Hit::SearchReplaceField),
            Focus::Commit => Some(Hit::CommitField),
            _ => Some(Hit::Code(pane)),
        }
    }

    /// The window as a screen reader sees it: its parts, and what is in each.
    pub(super) fn access_tree(&self, out: &mut Vec<AccessNode>) {
        self.reach.asked.set(true);
        let focused = self.focused_place();
        for region in [Region::Title, Region::Side, Region::Editor, Region::Git, Region::Panel, Region::Status, Region::Over] {
            let inside: Vec<&Entry> = self.reach.entries.iter().filter(|e| e.region == region).collect();
            let Some(first) = inside.first() else { continue };
            let around = inside.iter().fold(first.rect, |a, e| {
                let (x, y) = (a.x.min(e.rect.x), a.y.min(e.rect.y));
                let (right, bottom) = ((a.x + a.w).max(e.rect.x + e.rect.w), (a.y + a.h).max(e.rect.y + e.rect.h));
                Rect::new(x, y, right - x, bottom - y)
            });
            let group = loog_ui::core::id(&format!("region:{region:?}"));
            out.push(AccessNode {
                id: group,
                role: Role::Group,
                name: region.name().to_owned(),
                value: None,
                checked: None,
                expanded: None,
                selected: false,
                disabled: false,
                focused: false,
                rect: around,
                parent: 0,
                range: None,
                text: None,
            });
            for entry in inside {
                let mut node = entry.node.clone();
                node.parent = group;
                node.focused = focused == Some(entry.hit);
                out.push(node);
            }
        }
        // What the components show that answers no click of its own: words,
        // scrollbars and the rows of an open list.
        let mut library = Vec::new();
        self.controls.ui.access(&mut library);
        for mut node in library {
            let known = self.reach.entries.iter().any(|e| e.node.id == node.id || e.rect == node.rect);
            if known || (node.name.is_empty() && !matches!(node.role, Role::Slider | Role::TextField)) {
                continue;
            }
            if node.role == Role::Slider && node.name.is_empty() {
                node.name = tr("Scrollbar").to_owned();
            }
            node.focused = false;
            out.push(node);
        }
    }

    /// What assistive technology asks of a control.
    pub(super) fn access_act(&mut self, id: u64, action: Action) -> bool {
        let Some(entry) = self.reach.entries.iter().find(|e| e.node.id == id) else {
            return self.controls.ui.act(id, action);
        };
        let (hit, role) = (entry.hit, entry.node.role);
        match action {
            Action::Invoke => self.work(hit, Button::Primary),
            Action::Focus => match role {
                Role::Document | Role::TextField => self.work(hit, Button::Primary),
                _ => {
                    self.reach.at = Some(hit);
                    true
                }
            },
            Action::SetValue(value) => {
                if role != Role::TextField {
                    return false;
                }
                self.work(hit, Button::Primary);
                let Some(field) = self.field() else { return false };
                field.set(&value);
                self.field_changed();
                true
            }
            Action::Select { anchor, caret } => {
                let Hit::Code(pane) = hit else { return false };
                let base = self.reach.base;
                self.work(hit, Button::Primary);
                let Some(mut editor) = self.workspace.editor_mut(pane) else { return false };
                let length = editor.buffer().len();
                let place = |at: usize| {
                    let mut at = (base + at).min(length);
                    while !editor.buffer().is_grapheme_boundary(at) {
                        at -= 1;
                    }
                    at
                };
                let (anchor, caret) = (place(anchor), place(caret));
                editor.set_selection(loog_editor_core::text::Selection::spanning(anchor, caret));
                self.follow = true;
                true
            }
        }
    }

    /// Does what clicking a control does.
    fn work(&mut self, hit: Hit, button: Button) -> bool {
        // Text takes the keys without its caret being moved.
        if button == Button::Primary {
            match hit {
                Hit::Code(pane) => {
                    self.workspace.core.activate_pane(pane);
                    self.focus = Focus::Text;
                    self.reach.at = None;
                    return true;
                }
                Hit::Settings(_, SettingsHit::Choose(_) | SettingsHit::ExtensionChoose(..)) => {
                    let id = key_of(&hit);
                    return self.controls.ui.act(id, Action::Invoke);
                }
                _ => {}
            }
        }
        let Some(rect) = self.hits.rect_of(&hit) else { return false };
        // A point of it that no control of its own covers.
        let spots = [(0.5, 0.5), (0.08, 0.5), (0.3, 0.5), (0.7, 0.5), (0.92, 0.5), (0.5, 0.15)];
        let point = spots
            .iter()
            .map(|(x, y)| (rect.x + rect.w * x, rect.y + rect.h * y))
            .find(|&(x, y)| self.hits.at(x, y) == Some(hit))
            .unwrap_or((rect.x + rect.w * 0.5, rect.y + rect.h * 0.5));
        let (was, at, focus) = (self.pointer, self.reach.at, self.focus);
        let (x, y) = point;
        let mods = Modifiers::default();
        self.handle(Event::PointerMove { x, y });
        self.handle(Event::PointerDown { x, y, button, mods, clicks: 1 });
        self.handle(Event::PointerUp { x, y, button });
        self.handle(Event::PointerMove { x: was.0, y: was.1 });
        // Where the keys went to the text, the keyboard goes with them.
        let typing = classify(&hit).is_some_and(|c| c.1 == Role::TextField);
        self.reach.at = if typing || self.focus != focus { None } else { at };
        true
    }

    fn part_of(&self, region: Region) -> Vec<Hit> {
        self.reach.entries.iter().filter(|e| e.region == region).map(|e| e.hit).collect()
    }

    fn step_reach(&mut self, at: Hit, by: isize) {
        let Some((region, _)) = classify(&at) else { return };
        let part = self.part_of(region);
        let Some(index) = part.iter().position(|hit| *hit == at) else { return };
        let next = index as isize + by;
        // Past the end of what shows, a list is scrolled for more.
        if (next < 0 || next >= part.len() as isize) && scrolls(&at) {
            if let Some(rect) = self.hits.rect_of(&at) {
                let (x, y) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
                if self.wheel(x, y, 0.0, -3.0 * by.signum() as f32) {
                    self.reach.onward = Some((at, by.signum()));
                    return;
                }
            }
        }
        self.reach.at = part.get(next.rem_euclid(part.len() as isize) as usize).copied();
    }

    /// F6 and Shift+F6: the next part of the window that has anything.
    fn cycle_region(&mut self, by: isize) -> bool {
        let regions = [Region::Title, Region::Side, Region::Editor, Region::Git, Region::Panel, Region::Status];
        let now = self.reach.at.and_then(|at| classify(&at)).map_or(
            match self.focus {
                Focus::Tree | Focus::Query | Focus::SearchReplace | Focus::SearchInclude | Focus::SearchExclude | Focus::Results => Region::Side,
                Focus::Terminal | Focus::Output | Focus::OutputFilter => Region::Panel,
                Focus::Commit => Region::Git,
                _ => Region::Editor,
            },
            |c| c.0,
        );
        let from = regions.iter().position(|&r| r == now).unwrap_or(2) as isize;
        for turn in 1..=regions.len() as isize {
            let region = regions[(from + by * turn).rem_euclid(regions.len() as isize) as usize];
            let part = self.part_of(region);
            // The editor is entered at its text.
            let text = part.iter().find(|hit| matches!(hit, Hit::Code(_) if region == Region::Editor));
            // Else at what stands highest, furthest left.
            let top = self.reach.entries.iter().filter(|e| e.region == region).min_by(|a, b| (a.rect.y, a.rect.x).partial_cmp(&(b.rect.y, b.rect.x)).unwrap_or(std::cmp::Ordering::Equal));
            if let Some(first) = text.copied().or(top.map(|e| e.hit)) {
                self.reach.at = Some(first);
                return true;
            }
        }
        false
    }

    /// The keys of moving about the window. Returns whether the key was one.
    pub(super) fn reach_key(&mut self, key: Key, mods: Modifiers) -> bool {
        if self.under_something() {
            return false;
        }
        if key == Key::F(6) && !mods.ctrl && !mods.alt && !mods.meta {
            return self.cycle_region(if mods.shift { -1 } else { 1 });
        }
        let Some(at) = self.reach.at else { return false };
        if mods.ctrl || mods.alt || mods.meta {
            return false;
        }
        match key {
            Key::Tab => self.step_reach(at, if mods.shift { -1 } else { 1 }),
            Key::Down | Key::Right => self.step_reach(at, 1),
            Key::Up | Key::Left => self.step_reach(at, -1),
            Key::Home | Key::End => {
                let part = classify(&at).map(|c| self.part_of(c.0)).unwrap_or_default();
                self.reach.at = if key == Key::Home { part.first() } else { part.last() }.copied();
            }
            Key::Enter | Key::Space => {
                self.work(at, Button::Primary);
            }
            Key::F(10) if mods.shift => {
                self.work(at, Button::Secondary);
            }
            Key::Escape => {
                self.reach.at = None;
                self.focus = Focus::Text;
            }
            // Function keys stay shortcuts; nothing else types anywhere.
            Key::F(_) => return false,
            _ => {}
        }
        true
    }

    /// The part of the window that has the keys while they are not in text, which
    /// is where key rules get what is typed.
    pub(super) fn navigating(&self) -> Option<&'static str> {
        if self.palette.is_some() || self.prompt.is_some() || self.highlighting.is_some() {
            return None;
        }
        if self.popup.is_some() || self.dialog.is_some() || self.language_panel || self.notices.open {
            return Some("over");
        }
        if let Some(at) = self.reach.at {
            let (region, role) = classify(&at)?;
            return (role != Role::TextField).then_some(region.id());
        }
        match self.focus {
            Focus::Tree | Focus::Results => Some("side"),
            Focus::Nowhere => Some("editor"),
            // A diff, a document being read and the welcome screen take no text.
            Focus::Text => {
                let page = self.workspace.core.pane_page(self.workspace.active_pane());
                (self.diff_shown().is_some() || self.reading() || (page.is_none() && self.workspace.active_editor().is_none()))
                    .then_some("editor")
            }
            _ => None,
        }
    }

    /// Does what `key` does where the keys are.
    pub(super) fn navigate(&mut self, key: Key, shift: bool) {
        // A rule that names the key itself would come back here.
        if std::mem::replace(&mut self.reach.replaying, true) {
            return;
        }
        let mods = Modifiers { shift, ..Modifiers::default() };
        let listed = self.reach.at.is_some() || self.focus == Focus::Tree;
        // The tree's menu is the menu of its chosen row.
        if key == Key::F(10) && self.reach.at.is_none() && self.focus == Focus::Tree {
            let chosen = self.explorer.selected.as_ref();
            let row = self.explorer.rows.iter().position(|row| Some(&row.path) == chosen);
            self.reach.at = row.map(Hit::Tree);
        }
        match key {
            // Lists with no pages of their own go ten at a time.
            Key::PageUp | Key::PageDown if listed && self.popup.is_none() => {
                let step = if key == Key::PageUp { Key::Up } else { Key::Down };
                for _ in 0..10 {
                    self.key(step, mods);
                }
            }
            _ => {
                // Where nothing has the keys yet, the first of them is taken.
                if !self.key(key, mods) && matches!(key, Key::Up | Key::Down) {
                    let region = match self.focus {
                        Focus::Nowhere | Focus::Text => Region::Editor,
                        _ => Region::Side,
                    };
                    self.reach.at = self.first_of(region);
                }
            }
        }
        self.reach.replaying = false;
    }

    /// Where a part of the window is entered: its first list row, else what
    /// stands highest, furthest left.
    fn first_of(&self, region: Region) -> Option<Hit> {
        let order = |e: &&Entry| (e.node.role != Role::ListItem, e.rect.y as i32, e.rect.x as i32);
        self.reach.entries.iter().filter(|e| e.region == region).min_by_key(order).map(|e| e.hit)
    }

    fn region_rect(&self, region: Region) -> Option<Rect> {
        self.reach.entries.iter().filter(|e| e.region == region).map(|e| e.rect).reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
        })
    }

    fn region_with_keys(&self) -> Region {
        if let Some((region, _)) = self.reach.at.and_then(|at| classify(&at)) {
            return region;
        }
        match self.focus {
            Focus::Tree | Focus::Query | Focus::SearchReplace | Focus::SearchInclude | Focus::SearchExclude | Focus::Results => Region::Side,
            Focus::Terminal | Focus::TerminalFind | Focus::TerminalRename | Focus::LogFilter | Focus::Todo | Focus::Output | Focus::OutputFilter => Region::Panel,
            Focus::Commit => Region::Git,
            _ => Region::Editor,
        }
    }

    /// The pane that way, and past the last pane the part of the window that way.
    pub(super) fn focus_toward(&mut self, way: crate::domain::pane_layout::Direction) {
        use crate::domain::pane_layout::Direction;
        if self.under_something() {
            return;
        }
        let now = self.region_with_keys();
        if now == Region::Editor && self.workspace.core.activate_neighbor(way) {
            (self.focus, self.reach.at) = (Focus::Text, None);
            return;
        }
        let Some(from) = self.region_rect(now).or_else(|| self.region_rect(Region::Editor)) else { return };
        // How far a part lies that way, and how much of this one it is beside.
        let lies = |to: Rect| {
            let across = |a: f32, along: f32, b: f32, other: f32| (a + along).min(b + other) - a.max(b);
            let (gap, beside) = match way {
                Direction::Left => (from.x - (to.x + to.w), across(from.y, from.h, to.y, to.h)),
                Direction::Right => (to.x - (from.x + from.w), across(from.y, from.h, to.y, to.h)),
                Direction::Up => (from.y - (to.y + to.h), across(from.x, from.w, to.x, to.w)),
                Direction::Down => (to.y - (from.y + from.h), across(from.x, from.w, to.x, to.w)),
            };
            (gap > -8.0 && beside > 0.0).then_some((gap, beside))
        };
        let sideways = matches!(way, Direction::Left | Direction::Right);
        let next = [Region::Title, Region::Side, Region::Editor, Region::Git, Region::Panel, Region::Status]
            .into_iter()
            // The strips along the top and bottom are not to either side.
            .filter(|&region| region != now && !(sideways && matches!(region, Region::Title | Region::Status)))
            .filter_map(|region| Some((region, lies(self.region_rect(region)?)?)))
            .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)))
            .map(|(region, _)| region);
        if let Some(region) = next {
            self.enter_region(region);
        }
    }

    fn enter_region(&mut self, region: Region) {
        let pane = self.workspace.active_pane();
        match region {
            Region::Editor if self.hits.rect_of(&Hit::Code(pane)).is_some() => {
                (self.focus, self.reach.at) = (Focus::Text, None);
                return;
            }
            Region::Side => {
                // The tree has keys of its own, which fold and unfold.
                let shown = self.reach.entries.iter().any(|e| matches!(e.hit, Hit::Tree(_)));
                if shown {
                    let rows = &self.explorer.rows;
                    let chosen = self.explorer.selected.as_ref().filter(|path| rows.iter().any(|row| row.path == **path));
                    if chosen.is_none() {
                        self.explorer.selected = rows.first().map(|row| row.path.clone());
                    }
                    (self.focus, self.reach.at) = (Focus::Tree, None);
                    return;
                }
            }
            Region::Panel => {
                let terminal = self.reach.entries.iter().find(|e| matches!(e.hit, Hit::TerminalGrid(_))).map(|e| e.hit);
                if let Some(terminal) = terminal {
                    self.reach.at = None;
                    self.work(terminal, Button::Primary);
                    return;
                }
            }
            _ => {}
        }
        if let Some(first) = self.first_of(region) {
            // Text must not keep the keys while a control has them.
            self.focus = Focus::Nowhere;
            self.reach.at = Some(first);
        }
    }

    /// A list of every open tab.
    pub(super) fn show_open_tabs(&mut self) {
        let mut items = Vec::new();
        for pane in self.workspace.core.pane_ids() {
            let Some(state) = self.workspace.pane(pane) else { continue };
            let mut labels = self.workspace.tab_labels(pane);
            for &view in state.items() {
                let mut title = labels.remove(&view).unwrap_or_default();
                if self.workspace.core.page(view).is_some() {
                    title = crate::features::localization::tr_dynamic(&title);
                }
                items.push(crate::ui::palette::Item {
                    title,
                    category: String::new(),
                    detail: String::new(),
                    shortcut: String::new(),
                    choice: crate::ui::palette::Choice::Tab(pane, view),
                });
            }
        }
        self.popup = None;
        self.palette = Some(crate::ui::palette::Palette::new(items, tr("Type a tab name")));
    }
}
