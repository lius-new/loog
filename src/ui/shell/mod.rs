//! The window: what is open, and how input reaches it.

mod ambient;
mod branch_hub;
mod git_gutter;
mod rulers;
mod save_steps;
mod offers;
mod hover;
mod pick;
mod text_links;
mod app_commands;
mod git_ops;
mod merge_view;
mod rebase;
mod blame_column;
mod compare;
mod diff_head;
mod editor_head;
mod code_commands;
mod commands;
mod extension_input;
mod config;
mod draw;
mod extension_palette;
mod extensions_page;
mod files;
mod font_stack;
mod git_diff;
mod git_panel;
pub(crate) mod controls;
mod disk;
mod dock;
mod free;
mod history;
mod history_actions;
mod history_cards;
mod history_detail;
mod history_nav;
mod updates;
mod history_graph;
mod keymap_page;
mod layout;
mod restore;
mod settings_cards;
mod settings_extensions;
mod settings_page;
mod start;
mod status;
mod syntax_window;
mod highlighting;
mod language_panel;
mod links;
mod language;
mod loading;
mod menus;
mod notices;
mod panels;
mod pointer;
mod preview;
mod reading;
mod reach;
mod projects;
mod refactor;
mod replace_all;
mod search_panel;
mod sticky;
mod outline;
mod card_text;
mod carry;
mod surfaces;
mod terminal;
mod terminal_input;
mod terminal_map;
mod terminal_view;
mod widgets;
pub(crate) use menus::MenuItem;
#[cfg(test)]
mod tests;

use crate::features::localization::tr;
use super::code::{Code, View};
use super::explorer::Explorer;
use super::find::Find;
use super::search::Search;
pub(crate) use outline::OutlineHit;
use super::kit::Hits;
use super::palette::Palette;
use super::theme::{self, *};
use crate::app::documents;
use crate::app::workspace::{OpenMode, Workspace};
use crate::domain::identity::{FileId, PaneId, ViewId};
use crate::domain::pane_layout::{PaneNode, Sash};
use crate::features::keys::actions::Action;
use crate::features::keys::session::Session;
use crate::features::settings::font::FontSettings;
use crate::features::syntax::{Source, Window};
use crate::infrastructure::syntax_worker::Worker;
use loog_editor_core::normal;
use loog_render::{
    desktop::Request, App, Button, Canvas, Color, Event, FrameInfo, Rect, Wake, Waker,
};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The dialogs whose answer comes back later.
const OPEN_FILES: u32 = 1;
const OPEN_FOLDER: u32 = 2;
const ADD_FOLDER: u32 = 7;
const SAVE_AS: u32 = 3;
const IMPORT_EXTENSION: u32 = 4;
const EXTENSION_FILE: u32 = 5;
const CLONE_INTO: u32 = 6;

/// Where the keys go when nothing is open over the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Focus {
    #[default]
    Text,
    Tree,
    Find,
    Replace,
    Query,
    SearchReplace,
    SearchInclude,
    SearchExclude,
    Results,
    Terminal,
    /// The find box over a terminal.
    TerminalFind,
    /// The name of a terminal's tab, being typed.
    TerminalRename,
    /// The message of the next commit.
    Commit,
    /// The field that filters the log.
    LogFilter,
    /// The list of an interactive rebase.
    Todo,
    /// The messages of the Output panel, for selecting and copying.
    Output,
    OutputFilter,
    /// A text input of a view an extension shows.
    Widget,
    /// A field of a card of the Settings page.
    Form,
    /// No field has the keys: a blank place was pressed.
    Nowhere,
}

/// What the sidebar shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Side {
    #[default]
    Files,
    Search,
}

/// What to exchange with the remote.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sync {
    Fetch,
    Pull,
    Push,
}

/// Something a click or a key asks for.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Command {
    Do(Action),
    /// Takes back the change being looked at.
    DiscardHunk,
    /// A row of an extension's bar menu, by its words.
    ExtensionMenu(crate::features::extensions::ui::Origin, String),
    /// Takes the caret to a byte of the document in front.
    GoToOffset(usize),
    SelectSpan(usize, usize),
    /// Brings the Outline to the symbol with this key.
    RevealSymbol(String),
    /// The zoom of a picture; none fits it to its pane.
    Zoom(FileId, Option<f32>),
    /// What lies behind a picture.
    Backdrop(FileId, crate::domain::media::Background),
    NewFile,
    OpenFiles,
    OpenFolder,
    SaveAs,
    Quit,
    CloseTab(PaneId, ViewId),
    /// Close these tabs of a pane, asking about the first with unsaved work.
    CloseTabs(PaneId, Vec<ViewId>),
    /// Bring a tab forward and do something with it.
    TabDo(PaneId, ViewId, Action),
    KeepOpen(PaneId, ViewId),
    ReloadDisk(FileId),
    KeepVersion(FileId),
    RevealInTree(PathBuf),
    /// Choose another folder to show beside the open ones.
    AddFolder,
    RemoveFolder(PathBuf),
    /// Close without asking.
    Discard(PaneId, ViewId),
    SaveAndClose(PaneId, ViewId),
    Overwrite(FileId),
    Setting(&'static str, settings_page::Change),
    QuitUnsaved,
    SaveAllAndQuit,
    Dismiss,
    Git(git_panel::GitAct),
    /// Ask for a name.
    Name(files::Naming),
    Trust(PathBuf, bool),
    ReplaceEverywhere,
    /// Take a file or folder to copy, or with `true` to move.
    Clip(PathBuf, bool),
    PasteInto(PathBuf),
    RefreshTree,
    Delete(PathBuf),
    ConfirmDelete(PathBuf),
    Reveal(PathBuf),
    OpenRecent(crate::domain::recent::RecentId),
    /// Hand a link to its extension: its id, route and parameters.
    AllowLink(String, String, Vec<(String, String)>),
    /// Clone the address into the folder, under the name.
    Clone(String, PathBuf, String),
    Open(PathBuf),
    /// Copy the selection, or with `true` cut it.
    Copy(bool),
    Paste,
    SnippetChoice(String),
    CopyText(String),
    /// Everything the card over the code says.
    SelectCard,
    TerminalAt(PathBuf),
    Terminal(terminal::TerminalAct),
    /// Open a file as its preview.
    Preview(PathBuf),
    Indentation(crate::features::settings::editing::EditorOverrides),
    LineEnding(loog_editor_core::text::LineEnding),
    Encoding(crate::domain::encoding::TextFormat),
}

/// What is under a point of the last frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Hit {
    Menu,
    /// The title bar's update button.
    Update,
    /// The title bar's note about folders nothing runs in.
    Restricted,
    /// The bulb beside a line that has something to fix.
    Lightbulb,
    /// A button of the card of a change.
    GitPeek(git_gutter::PeekHit),
    /// The card over the code, and a fix it offers.
    Hover,
    HoverAct(hover::HoverAct),
    /// A row of a list over the code.
    PickRow(usize),
    PickClose,
    QuickFix(usize),
    /// Keeps a side of the conflict that opens on this line.
    Conflict(PaneId, usize, crate::features::git::conflict::Resolution),
    /// The gear at the left of the status bar.
    Manage,
    Problems,
    ToggleSidebar,
    Minimize,
    Maximize,
    CloseWindow,
    Tab(PaneId, ViewId),
    TabClose(PaneId, ViewId),
    TabStrip(PaneId),
    Code(PaneId),
    Sash(usize),
    SidebarSash,
    Tree(usize),
    TreeArea,
    Notice(notices::NoticeHit),
    /// A row of the recent list, and the button that takes it off.
    Recent(usize),
    RecentForget(usize),
    /// The clone row of the side bar.
    CloneRow,
    CancelClone,
    OpenFolder,
    Welcome(usize),
    SideTab(Side),
    Extensions(PaneId, extensions_page::ExtensionHit),
    Branch,
    Preview(PaneId),
    /// A document being read, and the copy button of one of its code blocks.
    Reading(preview::Place),
    ReadingCopy(preview::Place, crate::features::markdown::model::NodeId),
    SearchArea,
    SearchTool(search_panel::SearchTool),
    SearchField,
    SearchReplaceField,
    SearchReplaceAll,
    SearchOption(usize),
    SearchRow(usize),
    Outline(OutlineHit),
    /// A symbol around the caret in the title bar, counted from the outermost.
    Trail(usize),
    FindField,
    ReplaceField,
    ReplaceToggle,
    FindOption(usize),
    FindPrevious,
    FindNext,
    FindClose,
    ReplaceOne,
    ReplaceAll,
    Dock(dock::DockHit),
    History(history::HistoryHit),
    TerminalGrid(u64),
    TerminalSash,
    TerminalTab(u64),
    TerminalClose(u64),
    /// Where the panel's terminal tabs are.
    /// The tabs of the bottom panel (0) or of a region of terminals.
    TerminalStrip(u64),
    /// An edge between two parts of a freely arranged window, and whether it
    /// lies across.
    FreeSash(usize, bool),
    TerminalTool(terminal::Tool),
    /// The edge between two screens side by side.
    TerminalSplitSash(u64, u64),
    /// Previous match, close, or next match, as -1, 0 and 1.
    TerminalFind(i8),
    TerminalFindField,
    TerminalRenameField,
    GitArea,
    Hub(branch_hub::HubHit),
    /// The repository shown in Source Control, which lists the others.
    Repositories,
    /// Starts a branch at a detached HEAD.
    BranchHere,
    /// Gives up the operation in progress.
    AbortOperation,
    CommitField,
    Commit,
    CommitOptions,
    /// The messages a commit can start from.
    CommitHistory,
    /// A side column of the merge view, over the pane of its editor.
    MergeSide(PaneId),
    MergeDone,
    MergeClose,
    /// Puts the merged text back as it was in conflict.
    MergeAgain,
    /// Sets the sides of a conflicted file beside it.
    OpenThreeWay(PaneId),
    /// A line of the blame column: its pane and line.
    BlameLine(PaneId, usize),
    EditorHead(PaneId, editor_head::EditorAct),
    /// One side of a comparison's bar; true for the newer.
    CompareSide(PaneId, bool),
    CompareSwap(PaneId),
    CompareBoth(PaneId),
    /// The head over a diff's files: its commits and what it offers.
    DiffHead(PaneId, diff_head::HeadAct),
    /// The box and the button of a file's heading in the diff of what is
    /// uncommitted.
    DiffFileTick(PaneId, usize),
    DiffFileDiscard(PaneId, usize),
    TodoArea,
    TodoRow(usize),
    TodoAction(usize),
    TodoStart,
    TodoCancel,
    /// Finishes the operation Git is in the middle of.
    Continue,
    Sync(Sync),
    GitSash,
    ChangesHeader,
    ChangesTree,
    ChangesTick,
    Change(usize),
    ChangeTick(usize),
    ChangeAct(usize, git_panel::ChangeAct),
    /// A folder row of the changes, by its place in the list.
    Folder(usize),
    FolderDiscard(usize),
    Diff(PaneId),
    /// Of the file in this part of the tab.
    DiffOpenFile(PaneId, usize),
    DiffOpenChanges(PaneId, usize),
    DiffHeading(PaneId, usize),
    DiffFoldAll(PaneId),
    DiffLink,
    /// Whether changes of spacing are left out.
    DiffSpace,
    /// Side by side, or in one column.
    DiffLayout(bool),
    /// To the next change, or the one before.
    DiffStep(PaneId, bool),
    DiffColumn(PaneId, crate::features::git::diff_selection::DiffSide),
    DiffSash,
    HistorySash(u8),
    /// A row of the list of a commit's files.
    CommitFile(usize),
    CommitFolder(usize),
    /// The numbers and curves between the sides of a split diff.
    DiffChange(PaneId),
    DiffDiscard(PaneId, usize, usize),
    DiffTick(PaneId, usize, usize),
    /// A changed line's box: pane, file, block and line.
    DiffLine(PaneId, usize, usize, usize),
    /// A surface that takes clicks so that they do not fall through.
    Panel,
    PaletteRow(usize),
    /// The preview of a pane.
    Surface(PaneId),
    SurfaceStatus(usize),
    /// A part of a view an extension shows.
    Widget(usize),
    /// The mark at the end of a row an extension gave an action.
    PaletteAction(usize),
    Palette,
    MenuRow(usize),
    /// A row of a list opened beside a menu, and how far in it is.
    SubRow(usize, usize),
    /// The button that takes a row of a menu off its list.
    MenuForget(usize),
    /// A part of the path in the title bar, counted up from the file.
    Path(usize),
    Status(StatusPart),
    Highlighting(HighlightHit),
    Services(language_panel::ServiceHit),
    DialogButton(usize),
    /// A choice, or the rest of a list, by its place among the dialog's parts.
    DialogPart(usize),
    DialogLink,
    Gutter(PaneId),
    /// A header pinned over a pane, and its line.
    Pinned(PaneId, usize),
    Settings(PaneId, settings_page::SettingsHit),
    Keymap(PaneId, keymap_page::KeymapHit),
    /// Outside what is open over the window.
    Backdrop,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Drag {
    Text(PaneId),
    /// Ticking, or with `false` unticking, the changed lines passed over.
    Ticks(PaneId, bool),
    /// A commit of the rebase list, carried to another place in it.
    Todo(usize),
    /// Selecting among the words of the card over the code.
    CardText,
    /// Selecting in a document being read.
    Reading(preview::Place),
    /// Selecting among the messages of the Output panel.
    Output,
    Sash(usize),
    Sidebar,
    GitSash,
    DiffText(PaneId, crate::features::git::diff_selection::DiffSide),
    DiffSash,
    /// An edge of the history's panes.
    HistorySash(u8),
    /// A change of the list, on its way to a pane once it moves.
    Change(usize),
    /// A file of the tree, likewise.
    File,
    SearchSplit,
    OutlineSplit,
    Tab(PaneId, ViewId),
    /// Selecting text in a terminal.
    Terminal(u64),
    /// Selecting text in the field that has the keys.
    Field,
    FreeSash(usize),
    TerminalSash,
    TerminalSplit(u64, u64),
    /// A terminal's tab being put elsewhere in the strip: taken `grab` from its
    /// left, to stand `to`th once the pointer has moved far enough to say so.
    TerminalTab { id: u64, grab: f32, from: (f32, f32), to: Option<usize> },
}

/// A part of the status bar that opens something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusPart {
    Services,
    Zoom,
    Backdrop,
    Indent,
    Encoding,
    LineEnding,
    Language,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HighlightHit {
    ToggleMore,
    Field,
    Install(usize),
    Extensions,
}

#[derive(Clone)]
pub(crate) struct Dialog {
    pub(crate) title: String,
    pub(crate) message: String,
    /// What the question shows to be answered by, under its message.
    pub(crate) parts: Vec<DialogPart>,
    /// A way to look at what is asked about, beside the buttons.
    pub(crate) link: Option<(&'static str, Command)>,
    pub(crate) buttons: Vec<(&'static str, Command)>,
    pub(crate) selected: usize,
}

impl Dialog {
    /// A question with nothing but its message and buttons.
    pub(crate) fn new(title: String, message: String, buttons: Vec<(&'static str, Command)>, selected: usize) -> Dialog {
        Dialog { title, message, parts: Vec::new(), link: None, buttons, selected }
    }
}

/// A piece of a dialog's body.
#[derive(Clone)]
pub(crate) enum DialogPart {
    /// Whether it will go well, and what that rests on.
    Verdict { good: bool, head: String, more: String },
    /// Rows of an identifier and what it is, under a heading, and a way to
    /// see the rest.
    List { heading: String, rows: Vec<(String, String)>, more: Option<(String, Command)> },
    Note(String),
    /// A note of what stands to be lost or moved.
    Warning(String),
    /// A tick, or with `radio` one of the several that follow each other.
    Choice { label: String, why: String, on: bool, radio: bool, command: Command },
}

#[derive(Default)]
pub(crate) struct Pages {
    pub(crate) settings: settings_page::SettingsPage,
    pub(crate) keymap: keymap_page::KeymapPage,
    pub(crate) extensions: extensions_page::ExtensionsPage,
}

/// The three docked panels as they were last laid out.
#[derive(Clone, Copy, Default)]
struct Panels {
    sidebar: loog_ui::surfaces::Docked,
    git: loog_ui::surfaces::Docked,
    dock: loog_ui::surfaces::Docked,
}

pub(crate) struct Shell {
    pub(crate) workspace: Workspace,
    pub(crate) explorer: Explorer,
    /// The tab and file the tree last opened up to.
    tree_followed: Option<(PaneId, ViewId, PathBuf)>,
    pub(crate) recents: super::recents::Recents,
    /// Where the window's layout is kept between runs.
    store: Option<restore::Store>,
    /// The repository being cloned.
    cloning: Option<super::cloning::Cloning>,
    pub(crate) code: Code,
    highlighter: Option<Worker>,
    session: Session,
    /// When a key sequence that waits for more is resolved as it stands.
    pending_keys: Option<(Instant, u64)>,
    pub(crate) hits: Hits<Hit>,
    pub(crate) pointer: (f32, f32),
    pub(crate) drag: Option<Drag>,
    pub(crate) window: (f32, f32),
    pub(crate) sidebar: bool,
    pub(crate) sidebar_width: f32,
    /// The source control drawer at the right.
    pub(crate) git_open: bool,
    /// The width the Source Control drawer was dragged to.
    pub(crate) git_width: f32,
    /// Ctrl was held at the last press.
    pub(crate) ctrl_held: bool,
    link: Option<text_links::Link>,
    git_gutter: git_gutter::GitGutter,
    /// What is pressed and may be dragged to a pane.
    pub(super) carry: Option<carry::Carry>,
    /// Each pane's tab strip as it was last drawn.
    pub(super) strips: std::collections::HashMap<PaneId, carry::Strip>,
    panels: Panels,
    pub(crate) focus: Focus,
    pub(crate) side: Side,
    pub(crate) find: Option<Find>,
    /// The find bar closed last, while it goes.
    pub(super) find_leaving: Option<Find>,
    pub(crate) search: Search,
    pub(super) outline: outline::OutlineState,
    pub(crate) terminals: terminal::Terminals,
    /// What the panel the terminals are in shows.
    controls: controls::Controls,
    pub(crate) dock: dock::DockState,
    pub(crate) history: history::History,
    pub(crate) git: super::git::Git,
    waker: Option<Waker>,
    pub(crate) language: language::Language,
    pub(crate) preview: preview::Preview,
    pub(crate) settings: crate::features::settings::rules::Settings,
    pub(crate) pages: Pages,
    layouts: layout::Layouts,
    /// Where changes made on the pages are written; nothing is written without.
    pub(crate) settings_file: Option<PathBuf>,
    pub(crate) keymap_file: Option<PathBuf>,
    /// The text of a terminal, measured apart from that of the editor.
    pub(crate) terminal_code: Code,
    /// What each open document was last set up with.
    configured: std::collections::HashMap<FileId, crate::features::settings::editing::EditorSettings>,
    /// The project settings of the folders that have them, and the folders they
    /// were last read for.
    projects: Vec<(PathBuf, crate::infrastructure::project_settings::ProjectSettings)>,
    project_roots: Vec<PathBuf>,
    /// Folders whose trust has been asked about since the window opened.
    asked: Vec<PathBuf>,
    offered: refactor::Offered,
    /// Questions, cards and snippet stops of the code commands.
    code_state: code_commands::CodeState,
    /// Where jumps were made from, for going back.
    places: crate::app::jump_history::History,
    /// Files of the tabs closed, the last one first to come back.
    closed: Vec<PathBuf>,
    clipped: Option<(PathBuf, bool)>,
    pub(crate) palette: Option<Palette>,
    /// Commands run lately from the list, the latest first.
    palette_recent: Vec<String>,
    /// The extension session the palette was last showing.
    open_session: Option<(String, u64, u64)>,
    /// The input mode an extension announced, which key rules can ask for.
    input_mode: Option<(String, String)>,
    /// The hook that takes the editor's keys instead of the editor.
    input_capture: Option<String>,
    /// Ranges an extension marked in a document, at the version it marked them.
    highlighted: Option<(crate::domain::identity::FileId, u64, Vec<std::ops::Range<usize>>)>,
    /// Writes waiting for the clipboard's text.
    clipboard_wanted: Vec<crate::features::extensions::input::Write>,
    /// The document whose undo step an extension's write left open.
    write_group: Option<crate::domain::identity::FileId>,
    widgets: widgets::Widgets,
    surfaces: surfaces::Surfaces,
    /// Text a preview asked to have put on the clipboard.
    copied: Option<String>,
    updates: updates::Updates,
    pub(crate) links: links::Links,
    /// What the launch asked for that needs the window to be ready.
    pub(crate) launch: crate::features::deeplink::Batch,
    /// The keys that matched the key rule being run, in key file notation.
    typed_keys: String,
    /// Files the save participants are working on, and what follows the save.
    saving: std::collections::HashMap<FileId, commands::Saving>,
    /// Saves waiting for the servers.
    save_runs: Vec<save_steps::SaveRun>,
    /// Files extensions want chosen, one dialog at a time.
    file_picks: std::collections::VecDeque<crate::app::palette::FilePick>,
    picking: Option<crate::app::palette::FilePick>,
    pub(crate) popup: Option<menus::Popup>,
    /// How the window is arranged once a terminal left the bottom panel.
    pub(super) free: free::Free,
    /// The miniature a dragged terminal is dropped on.
    pub(super) terminal_map: Option<terminal_map::Map>,
    highlighting: Option<highlighting::Highlighting>,
    /// Whether the language services panel is open.
    language_panel: bool,
    /// The indentation chosen for a document, over what its settings say.
    indentation: std::collections::HashMap<FileId, crate::features::settings::editing::EditorOverrides>,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) prompt: Option<files::Prompt>,
    /// Text an input method is composing, and the caret in it, in characters.
    pub(crate) composing: (String, usize),
    /// Bring the caret of the active pane into view at the next frame.
    pub(crate) follow: bool,
    pub(crate) notices: notices::Notices,
    pub(crate) requests: Vec<Request>,
    /// Where each pane's text was drawn last.
    pub(crate) views: Vec<(PaneId, Rect)>,
    pub(crate) sashes: Vec<Sash>,
    /// The rows of the file tree held at its top.
    tree_pinned: Vec<usize>,
    /// The last menu shown, drawn while it goes.
    popup_leaving: Option<menus::Popup>,
    /// The panels over the window as last shown, drawn while they go.
    dialog_leaving: Option<Dialog>,
    pub(crate) hub: Option<branch_hub::Hub>,
    /// Where the hub was last drawn, until it has gone.
    hub_area: Option<Rect>,
    /// The folder of a worktree Git is making, to join the workspace.
    adding_worktree: Option<PathBuf>,
    /// The operation the dialog is about.
    preview_op: Option<git_ops::Preview>,
    /// The heads of the diffs of a revision, as last read.
    diff_heads: Vec<diff_head::DiffHead>,
    /// The conflicted file shown with both sides beside it.
    merge: Option<merge_view::MergeView>,
    /// The interactive rebase being arranged in the history.
    todo: Option<rebase::Todo>,
    /// A column beside each editor names who last changed every line.
    blame_column: bool,
    /// Where that column lies, and all of the room of its pane.
    blamed: Vec<(PaneId, Rect)>,
    /// The bar over each editor that has one, as it was placed.
    headed: Vec<(PaneId, Rect)>,
    prompt_leaving: Option<files::Prompt>,
    highlighting_leaving: Option<highlighting::Highlighting>,
    /// The guides of the list of changes being drawn.
    change_guides: sticky::Guides,
    pub(crate) pane_area: Rect,
    /// The document a dialog is choosing a name for.
    naming: Option<(FileId, Option<(PaneId, ViewId)>)>,
    disk: disk::Disk,
    /// The cuts of documents too large to highlight whole.
    chunks: syntax_window::Chunks,
    loading: loading::Loading,
    quitting: bool,
    /// Keyboard and screen reader access to what is on screen.
    reach: reach::Reach,
    /// How much larger than the system asks the window was last told to draw.
    zoom: f32,
}

impl Shell {
    pub(crate) fn new(font: &FontSettings) -> Result<Shell, String> {
        Ok(Shell {
            workspace: Workspace::new(),
            explorer: Explorer::default(),
            tree_followed: None,
            recents: Default::default(),
            store: None,
            cloning: None,
            code: Code::new(font)?,
            terminal_code: Code::new(font)?,
            pages: Pages::default(),
            layouts: Default::default(),
            settings_file: None,
            keymap_file: None,
            configured: Default::default(),
            projects: Vec::new(),
            project_roots: Vec::new(),
            highlighter: None,
            session: Session::default(),
            pending_keys: None,
            hits: Hits::default(),
            pointer: (0.0, 0.0),
            drag: None,
            window: (1100.0, 720.0),
            sidebar: true,
            sidebar_width: SIDEBAR_W,
            git_open: false,
            git_width: 300.0,
            ctrl_held: false,
            link: None,
            git_gutter: Default::default(),
            carry: None,
            strips: Default::default(),
            panels: Panels::default(),
            focus: Focus::Text,
            side: Side::Files,
            find: None,
            find_leaving: None,
            search: Search::default(),
            outline: Default::default(),
            terminals: terminal::Terminals::default(),
            controls: Default::default(),
            dock: Default::default(),
            history: Default::default(),
            git: Default::default(),
            waker: None,
            updates: Default::default(),
            links: Default::default(),
            launch: Default::default(),
            language: Default::default(),
            preview: Default::default(),
            settings: Default::default(),
            asked: Vec::new(),
            offered: Vec::new(),
            code_state: Default::default(),
            places: Default::default(),
            closed: Vec::new(),
            clipped: None,
            palette: None,
            palette_recent: Vec::new(),
            open_session: None,
            input_mode: None,
            input_capture: None,
            highlighted: None,
            clipboard_wanted: Vec::new(),
            write_group: None,
            widgets: Default::default(),
            surfaces: Default::default(),
            copied: None,
            typed_keys: String::new(),
            saving: Default::default(),
            save_runs: Vec::new(),
            file_picks: Default::default(),
            picking: None,
            popup: None,
            free: Default::default(),
            terminal_map: None,
            highlighting: None,
            language_panel: false,
            indentation: Default::default(),
            dialog: None,
            prompt: None,
            composing: (String::new(), 0),
            follow: false,
            notices: Default::default(),
            requests: Vec::new(),
            views: Vec::new(),
            sashes: Vec::new(),
            tree_pinned: Vec::new(),
            popup_leaving: None,
            dialog_leaving: None,
            hub: None,
            hub_area: None,
            adding_worktree: None,
            preview_op: None,
            diff_heads: Vec::new(),
            merge: None,
            todo: None,
            blame_column: false,
            blamed: Vec::new(),
            headed: Vec::new(),
            prompt_leaving: None,
            highlighting_leaving: None,
            change_guides: Default::default(),
            pane_area: Rect::new(0.0, 0.0, 0.0, 0.0),
            naming: None,
            disk: Default::default(),
            chunks: Default::default(),
            loading: Default::default(),
            quitting: false,
            reach: Default::default(),
            zoom: 1.0,
        })
    }

    /// Opens what was named on the command line or dropped on the window.
    pub(crate) fn open_path(&mut self, path: PathBuf, mode: OpenMode) {
        if path.is_dir() {
            self.recents.remember_folder(&path);
            self.explorer.open(path.clone());
            self.watch_git();
            self.sidebar = true;
            return;
        }
        self.open_file(path, mode, None);
    }

    pub(crate) fn add_folder(&mut self, path: PathBuf) {
        if self.explorer.root().is_none() {
            return self.open_path(path, OpenMode::Permanent);
        }
        if path.is_dir() && self.explorer.add(path.clone()) {
            self.recents.remember_folder(&path);
            self.watch_git();
            self.sidebar = true;
        }
    }

    fn remove_folder(&mut self, path: &Path) {
        self.explorer.remove(path);
        self.watch_git();
    }

    /// Source Control reads the repositories of every folder of the workspace.
    fn watch_git(&mut self) {
        let folders = self.explorer.roots().iter().map(|root| root.to_path_buf()).collect();
        self.git.watch(folders, self.waker.clone());
    }

    /// The page the keys go to, if the active pane shows one.
    pub(crate) fn page_focus(&self) -> Option<crate::app::workspace::AppPage> {
        (matches!(self.focus, Focus::Text | Focus::Nowhere) && !self.covered())
            .then(|| self.workspace.core.pane_page(self.workspace.active_pane()))
            .flatten()
    }

    /// Whether the search field of the page in `pane` takes what is typed.
    pub(super) fn page_typing(&self, pane: PaneId) -> bool {
        self.focus == Focus::Text && self.workspace.active_pane() == pane
    }

    pub(crate) fn pane_area_of(&self, pane: PaneId) -> Option<Rect> {
        self.views.iter().find(|(id, _)| *id == pane).map(|(_, r)| *r)
    }

    pub(crate) fn view_of(&self, pane: PaneId) -> Option<View> {
        let area = self.pane_area_of(pane)?;
        Some(View { area, scroll: self.workspace.scroll(pane) })
    }

    pub(crate) fn scroll_pane(&mut self, pane: PaneId, x: f32, y: f32) -> bool {
        let Some(area) = self.pane_area_of(pane) else { return false };
        let Some(map) = self.display_map(pane) else { return false };
        let most = (self.code.content_height(&map, area) - area.h).max(0.0);
        let across = self.workspace.editor(pane).map_or(0.0, |editor| self.code.most_across(editor.buffer(), &map, area));
        // A caret followed past what the widest line suggests stays in view.
        let x = if map.wrapped() { 0.0 } else { x.clamp(0.0, across.max(self.workspace.scroll(pane).0)) };
        let next = (x, y.clamp(0.0, most));
        let changed = next != self.workspace.scroll(pane);
        self.workspace.set_scroll(pane, next.0, next.1);
        changed
    }

    fn follow_caret(&mut self) {
        let pane = self.workspace.active_pane();
        let Some(view) = self.view_of(pane) else { return };
        self.reveal_caret(pane);
        let Some(map) = self.display_map(pane) else { return };
        let Some(editor) = self.workspace.editor(pane) else { return };
        let caret = editor.selection_state();
        let caret = (caret.cursor, caret.wrap_affinity);
        let (x, y) = self.code.follow(editor.buffer(), &map, caret, view);
        self.workspace.set_scroll(pane, x, y);
        // The caret stays clear of the headers pinned over the text.
        for _ in 0..2 {
            let pins = self.pinned(pane);
            let line_height = self.code.line_height;
            let cover = pins.iter().map(|pin| pin.top + line_height).fold(0.0, f32::max);
            let Some(editor) = self.workspace.editor(pane) else { return };
            let top = map.caret_row(editor.buffer(), caret.0, caret.1) as f32 * line_height;
            let y = self.workspace.scroll(pane).1;
            if top - y >= cover {
                break;
            }
            self.workspace.set_scroll(pane, x, (top - cover).max(0.0));
        }
    }

    /// The highlight spans of the lines in view and of the pinned headers.
    pub(crate) fn spans(
        &mut self,
        pane: PaneId,
        map: &loog_editor_core::text::DisplayMap,
        pins: &[super::code::Pin],
        below: f32,
    ) -> Vec<crate::features::syntax::TokenSpan> {
        let Some(worker) = &self.highlighter else { return Vec::new() };
        let Some(mut view) = self.view_of(pane) else { return Vec::new() };
        view.area.h += below;
        let Some(id) = self.workspace.pane_document(pane) else { return Vec::new() };
        let Some(document) = self.workspace.core.documents.get(&id) else { return Vec::new() };
        let buffer = &document.buffer;
        if !document.is_text() {
            return Vec::new();
        }
        let mut lines: Vec<usize> = pins
            .iter()
            .map(|pin| pin.line)
            .chain(self.code.visible(map, view).map(|row| map.source_line(row)))
            .collect();
        lines.sort_unstable();
        lines.dedup();
        let windows = lines
            .into_iter()
            .map(|line| {
                let range = buffer.line_range(line);
                Window { line: range.clone(), range }
            })
            .collect();
        let stamp = document.stamp(id);
        let tokens = if syntax_window::is_windowed(buffer) {
            self.chunks.query(worker, pane, buffer, stamp, &document.meta.lang, windows)
        } else {
            worker.query(pane, stamp, Source::new(buffer), document.meta.lang.clone(), windows)
        };
        // What the servers know of the names is drawn over the tree's classes.
        let semantic = (self.settings.language_features.semantic_highlighting == "combined")
            .then(|| self.language.services.as_ref()?.semantic_colours(document, id))
            .flatten();
        tokens
            .into_iter()
            .flat_map(|tokens| match &semantic {
                Some(semantic) => crate::features::language_service::semantic::compose(&tokens.spans, semantic, tokens.range.clone()),
                None => tokens.spans.to_vec(),
            })
            .collect()
    }

    /// Changes the text of the active pane.
    pub(crate) fn edit<R>(
        &mut self,
        apply: impl FnOnce(&mut loog_editor_core::text::EditorMut<'_>) -> R,
    ) -> Option<R> {
        // What is being read is not typed into.
        if self.reading() {
            return None;
        }
        let pane = self.workspace.active_pane();
        let mut editor = self.workspace.editor_mut(pane)?;
        let result = apply(&mut editor);
        self.workspace.promote_active_preview();
        self.follow = true;
        Some(result)
    }

    fn type_text(&mut self, typed: &str) {
        let language = self
            .workspace
            .active_meta()
            .map(|meta| meta.lang.name().to_owned())
            .unwrap_or_default();
        self.edit(|editor| normal::type_text(editor, typed, &language));
        if let Some(last) = typed.chars().last() {
            self.typed_for_completion(last);
            self.typed_for_formatting(last);
            self.typed_for_signature(last);
        }
    }


    /// Whether something is open over the window and takes its input.
    pub(crate) fn covered(&self) -> bool {
        self.palette.is_some()
            || self.popup.is_some()
            || self.highlighting.is_some()
            || self.language_panel
            || self.dialog.is_some()
            || self.prompt.is_some()
            || self.hub.is_some()
    }

    fn wheel(&mut self, x: f32, y: f32, across: f32, down: f32) -> bool {
        if self.notices.covers(x, y) {
            self.notices.scroll_by(-down * 40.0);
            return true;
        }
        if self.popup.is_some() {
            return self.scroll_menu(x, y, down.signum() as isize * 3);
        }
        if let Some(palette) = &mut self.palette {
            palette.scroll(down.signum() as isize * 3);
            return true;
        }
        if self.covered() {
            return false;
        }
        match self.hits.at(x, y) {
            Some(Hit::Surface(pane)) => self.surface_wheel(pane, across, down),
            Some(Hit::TodoArea | Hit::TodoRow(_) | Hit::TodoAction(_)) => self.todo_wheel(down),
            Some(Hit::BlameLine(pane, _)) => {
                let (x, y) = self.workspace.scroll(pane);
                self.scroll_pane(pane, x, y + down * self.code.line_height * 3.0)
            }
            // The sides keep level with the editor, which is what scrolls.
            Some(Hit::MergeSide(pane)) => {
                let (x, y) = self.workspace.scroll(pane);
                self.scroll_pane(pane, x, y + down * self.code.line_height * 3.0)
            }
            Some(Hit::Widget(spot)) => self.wheel_widget(spot, across, down),
            Some(Hit::Settings(..)) => {
                // The drawing keeps both within their pages.
                let scroll = &mut self.pages.settings.scroll;
                let next = (*scroll + down * ROW_H * 3.0).max(0.0);
                std::mem::replace(scroll, next) != next
            }
            Some(Hit::Keymap(..)) => {
                let scroll = &mut self.pages.keymap.scroll;
                let next = (*scroll + down * ROW_H * 3.0).max(0.0);
                std::mem::replace(scroll, next) != next
            }
            Some(Hit::TerminalGrid(id)) => self.terminal_wheel(id, x, y, down),
            Some(Hit::TerminalStrip(_) | Hit::TerminalTab(_) | Hit::TerminalClose(_)) => {
                let region = self.region_at(x, y);
                self.scroll_terminal_tabs(region, (down + across) * 60.0)
            }
            Some(Hit::Dock(hit)) => self.dock_wheel(hit, down),
            Some(Hit::History(hit)) => self.history_wheel(hit, down),
            Some(Hit::Preview(pane)) => self.preview_wheel(pane, down),
            Some(Hit::Reading(place) | Hit::ReadingCopy(place, _)) => self.reading_wheel(place, x, y, across, down),
            Some(Hit::Hover | Hit::HoverAct(_)) if across != 0.0 => self.scroll_hover_across(x, y, across),
            Some(
                Hit::Diff(pane)
                | Hit::DiffColumn(pane, _)
                | Hit::DiffChange(pane)
                | Hit::DiffDiscard(pane, ..)
                | Hit::DiffTick(pane, ..)
                | Hit::DiffLine(pane, ..)
                | Hit::DiffHeading(pane, _)
                | Hit::DiffFileTick(pane, _)
                | Hit::DiffFileDiscard(pane, _)
                | Hit::DiffOpenFile(pane, _)
                | Hit::DiffOpenChanges(pane, _),
            ) => self.diff_wheel(pane, across, down),
            Some(Hit::DiffHead(pane, _)) => self.scroll_diff_head(pane, down),
            Some(Hit::DiffSash) => self.diff_wheel(self.workspace.active_pane(), across, down),
            
            Some(
                Hit::GitArea
                | Hit::CommitFile(_)
                | Hit::CommitFolder(_)
                | Hit::Change(_)
                | Hit::ChangeTick(_)
                | Hit::ChangeAct(..)
                | Hit::Folder(_)
                | Hit::FolderDiscard(_),
            ) => {
                let scroll = if self.shown_commit().is_some() { &mut self.git.commit.scroll } else { &mut self.git.scroll };
                let next = (*scroll + down * ROW_H * 3.0).max(0.0);
                std::mem::replace(scroll, next) != next
            }
            Some(Hit::SearchRow(_) | Hit::SearchArea | Hit::SearchTool(_)) => self.scroll_search(down),
            Some(Hit::Extensions(pane, _)) => self.extensions_wheel(x, pane, down),
            Some(Hit::Outline(_)) => self.scroll_outline(down),
            Some(Hit::GitPeek(_)) => self.scroll_peek(down),
            Some(Hit::TabStrip(pane) | Hit::Tab(pane, _) | Hit::TabClose(pane, _)) => {
                self.scroll_tabs(pane, (down + across) * 48.0)
            }
            Some(Hit::Tree(_) | Hit::TreeArea) => {
                // What the sections under the tree leave of it.
                let whole = self.window.1 - TITLE_H - STATUS_H;
                let height = self.hits.rect_of(&Hit::TreeArea).map_or(whole, |tree| tree.h) - ROW_H;
                let most = (self.explorer.rows.len() as f32 * ROW_H - height).max(0.0);
                let next = (self.explorer.scroll + down * ROW_H * 3.0).clamp(0.0, most);
                std::mem::replace(&mut self.explorer.scroll, next) != next
            }
            Some(Hit::Code(pane) | Hit::Gutter(pane) | Hit::Pinned(pane, _)) => {
                let (sx, sy) = self.workspace.scroll(pane);
                self.scroll_pane(
                    pane,
                    sx + across * self.code.column * 6.0,
                    sy + down * self.code.line_height * 3.0,
                )
            }
            _ => false,
        }
    }
}

impl App for Shell {
    fn start(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        let woken = waker.clone();
        self.loading.start(move || woken.wake());
        self.reload_keymap();
        self.start_updates();
        let output_waker = waker.clone();
        crate::features::output::hub().on_change(move || output_waker.wake());
        self.highlighter = Some(Worker::new(move |_| waker.wake()));
        let waker_of_services = self.waker.clone().expect("set above");
        self.language.services =
            Some(super::services::Services::start(&self.settings, waker_of_services));
        // A folder named on the command line was opened before there was a waker.
        if self.explorer.root().is_some() {
            self.watch_git();
        }
        let woken = self.waker.clone().expect("set above");
        crate::infrastructure::single_instance::set_notifier(Some(std::sync::Arc::new(move || woken.wake())));
        // `--trust` answers for the folders it names.
        for path in crate::infrastructure::launch::trusted_paths() {
            self.trust(path, true);
        }
        let launch = std::mem::take(&mut self.launch);
        if !launch.is_empty() {
            self.apply_links(launch);
        }
    }

    fn background(&self) -> Color {
        c().bg
    }

    fn caption(&self, x: f32, y: f32) -> bool {
        y < TITLE_H && !self.covered() && self.hits.at(x, y).is_none()
    }

    fn maximize_button(&self, x: f32, y: f32) -> bool {
        !self.covered() && self.hits.at(x, y) == Some(Hit::Maximize)
    }

    fn raw_key(&mut self, key: loog_render::RawKey) -> bool {
        self.terminal_raw(key)
    }

    fn keys_lost(&mut self) -> bool {
        self.release_terminal_keys(|_| true, loog_render::Modifiers::default());
        self.terminals.last_raw = None;
        self.terminals.away = true;
        self.git.set_paused(true);
        self.hover_link(false);
        true
    }

    fn compose(&mut self, text: &str, caret: usize) -> bool {
        if self.component_focused() {
            let bytes = text.char_indices().nth(caret).map_or(text.len(), |(at, _)| at);
            return self.controls.ui.set_compose(text, bytes);
        }
        if let Some(field) = self.field() {
            field.composing = text.to_owned();
            return true;
        }
        if self.composing.0 == text && self.composing.1 == caret {
            return false;
        }
        self.composing = (text.to_owned(), caret);
        self.follow = true;
        true
    }

    fn copy(&mut self, cut: bool) -> Option<String> {
        // The card that was pressed on has the chord.
        if let Some(text) = self.card_selection() {
            return (!cut).then_some(text);
        }
        if let Some(text) = self.reading_selection() {
            return (!cut).then_some(text);
        }
        if self.component_focused() {
            return self.controls.ui.copy(cut);
        }
        if self.focus == Focus::Text && self.diff_shown().is_some() && !cut {
            return self.copy_diff();
        }
        if !self.covered() && self.focus == Focus::Output {
            return if cut { None } else { self.copy_output() };
        }
        // What a preview has selected comes back with its next reply.
        if self.surface_copy() {
            return None;
        }
        if let Some(field) = self.field() {
            let text = field.edit.selected().to_owned();
            if cut && !text.is_empty() {
                field.edit.delete_selection();
                self.field_changed();
            }
            return (!text.is_empty()).then_some(text);
        }
        if !self.covered() && self.focus == Focus::Tree {
            let path = self.explorer.selected.clone()?;
            let text = path.display().to_string();
            self.clipped = Some((path, cut));
            return Some(text);
        }
        if !self.covered() && self.focus == Focus::Terminal {
            // With nothing selected the chord goes to the shell.
            return if cut { None } else { self.take_terminal_selection() };
        }
        if self.covered() || self.focus != Focus::Text {
            return None;
        }
        let editor = self.workspace.active_editor()?;
        let text = editor.selected_texts()?;
        if cut {
            self.edit(|editor| editor.cut_selections());
        }
        Some(text.replace("\r\n", "\n"))
    }

    fn clipboard_read(&mut self, text: &str) -> bool {
        self.clipboard_arrived(text);
        true
    }

    fn claims_chord(&mut self, key: loog_render::Key, mods: loog_render::Modifiers) -> bool {
        self.extension_claims(key, mods)
    }

    fn paste(&mut self, text: &str) -> bool {
        if self.component_focused() {
            return self.controls.ui.paste(text);
        }
        if self.surface_paste(text) {
            return true;
        }
        // The commit message is the one field of several lines.
        let lines = self.focus == Focus::Commit;
        if let Some(field) = self.field() {
            let text = if lines { text.to_owned() } else { text.replace('\n', " ") };
            field.edit.insert(&text);
            self.field_changed();
            return true;
        }
        if !self.covered() && self.focus == Focus::Tree && self.clipped.is_some() {
            let chosen = self.explorer.selected.clone().or_else(|| self.explorer.root().map(Path::to_path_buf));
            let folder = chosen.and_then(|path| if path.is_dir() { Some(path) } else { path.parent().map(Path::to_path_buf) });
            if let Some(folder) = folder {
                self.paste_into(folder);
            }
            return true;
        }
        if !self.covered() && self.focus == Focus::Terminal {
            return self.terminal_paste(text);
        }
        if self.covered() || self.focus != Focus::Text {
            return false;
        }
        self.edit(|editor| normal::paste(editor, text)).is_some()
    }

    fn paths(&mut self, tag: u32, paths: Vec<PathBuf>) -> bool {
        match tag {
            OPEN_FILES | OPEN_FOLDER => {
                self.open_files(paths);
            }
            ADD_FOLDER => {
                for path in paths {
                    self.add_folder(path);
                }
            }
            SAVE_AS => self.name_chosen(paths.into_iter().next()),
            CLONE_INTO => {
                if let Some(path) = paths.into_iter().next() {
                    self.clone_into(path);
                }
            }
            IMPORT_EXTENSION => {
                if let (Some(services), Some(path)) = (&self.language.services, paths.first()) {
                    services.import_extension(path);
                    self.serve();
                    self.refresh_extensions();
                }
            }
            EXTENSION_FILE => self.file_picked(paths.into_iter().next()),
            _ => return false,
        }
        true
    }

    fn dropped_paths(&mut self, _x: f32, _y: f32, paths: &[PathBuf]) -> bool {
        self.open_files(paths.to_vec());
        true
    }

    fn close(&mut self) -> bool {
        if self.quitting || !self.workspace.core.documents.values().any(|d| d.is_dirty()) {
            self.save_session();
            self.terminals.shutdown();
            return true;
        }
        self.palette = None;
        self.popup = None;
        self.dialog = Some(Dialog {
            title: tr("There are unsaved files").into(),
            message: tr("Save them before quitting?").into(),
            parts: Vec::new(),
            link: None,
            buttons: vec![
                (tr("Save All"), Command::SaveAllAndQuit),
                (tr("Don't Save"), Command::QuitUnsaved),
                (tr("Cancel"), Command::Dismiss),
            ],
            selected: 0,
        });
        false
    }

    fn event(&mut self, event: Event) -> bool {
        let changed = self.handle(event);
        self.settle_terminals();
        let served = self.serve();
        self.configure_documents();
        served || changed
    }

    fn access(&self, out: &mut Vec<loog_render::AccessNode>) {
        self.access_tree(out);
    }

    fn act(&mut self, id: u64, action: loog_render::Action) -> bool {
        let done = self.access_act(id, action);
        self.settle_terminals();
        let served = self.serve();
        self.configure_documents();
        served || done
    }

    fn draw(&mut self, canvas: &mut Canvas<'_>, info: &FrameInfo<'_>) {
        theme::set(self.shown_theme());
        theme::set_contrast(info.preferences.contrast);
        let zoom = crate::features::settings::scale::clamped(self.settings.ui_scale).map_or(1.0, |percent| f32::from(percent) / 100.0);
        if zoom != self.zoom {
            self.zoom = zoom;
            canvas.request(Request::Zoom(zoom));
        }
        canvas.keep_words(self.reach.asked.get());
        self.controls.begin(info);
        self.preview.begin_frame();
        // Words that do not fit fade out, unless nothing may be hard to read.
        canvas.fade_overflow(!self.controls.ui.high_contrast);
        for request in self.requests.drain(..) {
            canvas.request(request);
        }
        self.window = (info.width, info.height);
        self.note_session();
        theme::set(self.shown_theme());
        self.code.resize(canvas.scale());
        self.terminal_code.resize(canvas.scale());
        self.follow_projects();
        self.follow_git();
        self.configure_documents();
        self.layout();
        if std::mem::take(&mut self.follow) {
            self.follow_caret();
        }
        self.read_widgets();
        if let Some(waker) = &self.waker {
            self.disk.follow(self.explorer.roots(), waker);
        }
        self.ask_about_link();
        self.paint(canvas, info);
        // The notices components raise; nothing when there are none.
        loog_ui::surfaces::toaster(canvas, &mut self.controls.ui);
        self.controls.end(canvas);
        // Hover cards and toasts are drawn last, over whatever the window
        // hit-tests.
        for &area in self.controls.ui.overlaid() {
            self.hits.push(area, Hit::Panel);
        }
        if let Some(text) = self.copied.take() {
            canvas.set_clipboard(&text);
        }
        self.name_parts();
        self.tell_widgets();
        // Whatever changed the palette has drawn it since.
        self.tell_palette();
    }

    fn wake(&self) -> Wake {
        let keys = self.pending_keys.map(|(at, _)| at.saturating_duration_since(Instant::now()));
        match keys.into_iter().chain(self.language.due().into_iter().chain((self.code_waiting() || self.save_steps_waiting()).then(|| std::time::Duration::from_millis(16)))).chain(self.terminal_due()).chain(self.outline.due()).chain(self.preview.animation_due()).min() {
            Some(after) => Wake::After(after),
            None => Wake::Idle,
        }
    }
}

impl Shell {
    fn handle(&mut self, event: Event) -> bool {
        if matches!(event, Event::PointerDown { .. } | Event::PointerUp { .. } | Event::PointerMove { .. } | Event::Wheel { .. } | Event::Key { .. } | Event::Text(_)) && self.controls.listing(event) {
            return true;
        }
        if self.component_keys(event) {
            return true;
        }
        if let Some(clicked) = self.controls.pointer(event) {
            if let Some(hit) = clicked {
                self.clicked(hit);
            }
            // A component that was pressed into has the keys from here on.
            if matches!(event, Event::PointerDown { .. }) && self.component_focused() {
                self.focus_widget(None);
                self.focus = Focus::Widget;
            }
            return true;
        }
        let changed = match event {
            Event::Text(c) => self.typed(c),
            Event::Key { key, mods } => self.key(key, mods),
            Event::PointerDown { x, y, button, mods, clicks } => {
                self.reach.at = None;
                // A press beside the completion list closes it; one on it picks.
                if !self.language.list.as_ref().is_some_and(|list| list.area.contains(x, y)) {
                    self.close_completion();
                }
                if !matches!(self.hits.at(x, y), Some(Hit::Hover)) {
                    self.language.info = None;
                }
                self.ctrl_held = mods.ctrl;
                let changed = self.pressed(x, y, button, mods.shift, clicks);
                if button == Button::Primary && mods.ctrl {
                    if let Some(Hit::Code(pane)) = self.hits.at(x, y) {
                        if let Some(offset) = self.offset_under(pane, x, y) {
                            self.follow_link(pane, offset);
                        }
                    }
                }
                changed
            }
            Event::PointerMove { x, y } => {
                let moved = self.moved(x, y);
                let over = match self.hits.at(x, y) {
                    Some(Hit::Code(pane)) if self.drag.is_none() && !self.covered() => {
                        self.offset_at_pointer(pane, x, y).map(|offset| (pane, offset))
                    }
                    _ => None,
                };
                // The box itself is a panel: resting on it keeps it.
                let kept = matches!(self.hits.at(x, y), Some(Hit::Panel | Hit::PickRow(_) | Hit::Hover | Hit::HoverAct(_) | Hit::QuickFix(_))) || self.over_card(x, y)
                    // Nor does selecting in it, or its own menu.
                    || self.drag == Some(Drag::CardText) || self.popup.is_some();
                let linked = self.watch_link(over);
                let picked = match self.hits.at(x, y) {
                    Some(Hit::PickRow(row)) if self.drag.is_none() => self.hover_pick(row),
                    _ => false,
                };
                (!kept && self.rest(over)) || linked || picked || moved
            }
            Event::PointerUp { x, y, button: Button::Primary } => self.released(x, y),
            Event::PointerUp { .. } => false,
            Event::PointerLeave => {
                self.pointer = (-1.0, -1.0);
                // A selection being drawn out of the card, or its menu, keeps it.
                if self.drag != Some(Drag::CardText) && self.popup.is_none() {
                    self.drop_hover();
                }
                true
            }
            Event::Wheel { x, y, delta } if matches!(self.hits.at(x, y), Some(Hit::Hover | Hit::HoverAct(_) | Hit::QuickFix(_))) => {
                self.scroll_hover(delta);
                true
            }
            Event::Wheel { x, y, delta } if matches!(self.hits.at(x, y), Some(Hit::PickRow(_))) => {
                if self.picker_open() {
                    self.scroll_picker(delta);
                } else {
                    self.scroll_completion(delta);
                }
                true
            }
            Event::Wheel { x, y, delta } => self.wheel(x, y, 0.0, delta),
            Event::Sideways { x, y, delta } => self.wheel(x, y, delta, 0.0),
            Event::Zoom { x, y, delta } => {
                if matches!(self.hits.at(x, y), Some(Hit::Reading(_) | Hit::ReadingCopy(..))) {
                    self.zoom_reading(delta.signum() as i32);
                } else if matches!(self.hits.at(x, y), Some(Hit::TerminalGrid(_))) {
                    self.terminal_code.zoom(delta.signum());
                } else {
                    self.code.zoom(delta.signum());
                }
                true
            }
            // Highlighting or a search has something new.
            Event::Woken => {
                self.search.take();
                self.poll_clone();
                // Only failures are told, by `report_git_failure`.
                self.git.take();
                self.open_wanted_messages();
                self.report_git_failure();
                self.report_operations();
                if !self.git.busy {
                    if let Some(path) = self.adding_worktree.take().filter(|path| path.is_dir()) {
                        self.add_folder(path);
                    }
                }
                self.apply_diffs();
                self.apply_disk();
                self.apply_loads();
                self.take_updates();
                self.take_links();
                self.poll_git_gutter();
                self.poll_terminals();
                true
            }
            // What changed while the window was away may not have been seen.
            Event::Focused => {
                self.terminals.away = false;
                self.git.set_paused(false);
                self.git.refresh();
                // Later launches find this window once the one that had them is gone.
                crate::infrastructure::single_instance::claim_if_free();
                if let Some(waker) = &self.waker {
                    self.disk.rescan(waker);
                }
                true
            }
            Event::Tick => {
                let answered = self.poll_language();
                let ticked = self.terminal_tick();
                let outlined = self.poll_outline();
                self.expire_keys() || answered || ticked || outlined || self.preview.animation_ready()
            }
        };
        changed || std::mem::take(&mut self.controls.stirred)
    }
}

/// The name of a path's last part, or all of it.
pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn leaves(node: &PaneNode) -> Vec<PaneId> {
    node.leaves()
}
