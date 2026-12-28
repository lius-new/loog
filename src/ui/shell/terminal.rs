//! The terminals of the panel: which there are, where each starts and what
//! its menus do.

use super::dock::Dock;
use super::menus::{context_menu, list_menu, MenuItem};
use super::*;
use crate::features::localization::{tr_dynamic, tr_with};
use crate::features::terminal::actions::{close_targets_in, MenuAction};
use crate::features::terminal::activity::CommandActivity;
use crate::features::terminal::model::{TerminalMetadata, TerminalModel};
use crate::features::terminal::profiles::{ShellOption, ShellProfile};
use crate::features::terminal::program::SustainedProgram;
use crate::features::terminal::screen::Palette;
use crate::features::terminal::{SearchStatus, ShellKind, TerminalStatus, TERMINAL_PURPOSES};
use crate::infrastructure::terminal::integration::starting_directory;
use crate::infrastructure::terminal::notification::FrameNotifier;
use crate::infrastructure::terminal::profiles as shells;
use crate::infrastructure::terminal::program::ProgramProbe;
use crate::infrastructure::terminal::runtime::{TerminalHandle, TerminalRuntime};
use loog_render::RawKey;
use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) const HEADER: f32 = 28.0;
/// How often running programs and working directories are looked at.
const PROBE_INTERVAL: Duration = Duration::from_millis(250);

/// What a button, a menu row or a shortcut asks of the terminals.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum TerminalAct {
    /// A new terminal starting in this folder of the workspace.
    NewIn(PathBuf),
    New,
    /// The shell the next new terminal runs.
    ChooseShell(ShellKind),
    Split(u64),
    Close(u64),
    CloseOthers(u64),
    CloseRight(u64),
    /// Every terminal of the place the given one is in.
    CloseAll(u64),
    Rename(u64),
    Purposes(u64),
    Purpose(u64, Option<&'static str>),
    Clear(u64),
    Show(u64),
}

/// A button of the terminals' header.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tool {
    Stop,
    New,
    Shells,
    Split,
    Find,
    More,
    Maximize,
    /// The list of every terminal, for when the tabs do not fit.
    Sessions,
}

/// The find box over a terminal.
pub(crate) struct TerminalFind {
    pub(crate) target: u64,
    pub(crate) field: super::super::kit::Field,
    pub(crate) status: SearchStatus,
    /// The box has come to this terminal with words it has not searched yet.
    pub(super) unsearched: bool,
}

/// What the watcher thread looks at.
struct Watched {
    id: u64,
    handle: TerminalHandle,
    program: SustainedProgram,
    generation: Option<u64>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Seen {
    id: u64,
    generation: u64,
    program: Option<String>,
    cwd: Option<PathBuf>,
    running: bool,
}

/// A thread that reads what runs in each terminal and where.
struct Watcher {
    tracked: Sender<Vec<(u64, TerminalHandle)>>,
    seen: Receiver<Vec<Seen>>,
    ids: Vec<u64>,
}

impl Watcher {
    fn start(notify: impl Fn() + Send + 'static) -> Option<Watcher> {
        let (tracked, lists) = mpsc::channel::<Vec<(u64, TerminalHandle)>>();
        let (report, seen) = mpsc::channel();
        std::thread::Builder::new()
            .name("loog-terminal-programs".into())
            .spawn(move || {
                let mut watched: Vec<Watched> = Vec::new();
                let mut previous = Vec::new();
                let mut last = Instant::now();
                loop {
                    match lists.recv_timeout(PROBE_INTERVAL) {
                        Ok(list) => {
                            let mut old = std::mem::take(&mut watched);
                            watched = list
                                .into_iter()
                                .map(|(id, handle)| {
                                    match old.iter().position(|w| w.id == id) {
                                        Some(at) => old.swap_remove(at),
                                        None => Watched {
                                            id,
                                            handle,
                                            program: SustainedProgram::default(),
                                            generation: None,
                                        },
                                    }
                                })
                                .collect();
                            if last.elapsed() < PROBE_INTERVAL {
                                continue;
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    if watched.is_empty() {
                        continue;
                    }
                    last = Instant::now();
                    let probe = ProgramProbe::new();
                    let now = Instant::now();
                    let next: Vec<Seen> = watched
                        .iter_mut()
                        .filter_map(|w| {
                            let generation = w.handle.generation()?;
                            if w.generation != Some(generation) {
                                w.program = SustainedProgram::default();
                                w.generation = Some(generation);
                            }
                            let preferred = w.program.sustained_pid(now);
                            let candidate = w.handle.program_candidate(&probe, preferred);
                            Some(Seen {
                                id: w.id,
                                generation,
                                program: w.program.observe(candidate, now),
                                cwd: w.handle.working_directory(),
                                running: w.handle.command_activity() == CommandActivity::Running,
                            })
                        })
                        .collect();
                    if next != previous {
                        previous = next.clone();
                        if report.send(next).is_err() {
                            break;
                        }
                        notify();
                    }
                }
            })
            .ok()?;
        Some(Watcher { tracked, seen, ids: Vec::new() })
    }
}

pub(crate) struct Terminals {
    pub(crate) model: TerminalModel,
    pub(super) runtime: Arc<TerminalRuntime>,
    pub(crate) open: bool,
    pub(crate) height: f32,
    /// The shell new terminals run unless another was chosen.
    pub(crate) shell: ShellKind,
    /// The shell picked from the header, for new terminals.
    pub(super) chosen: Option<ShellKind>,
    profiles: Vec<ShellProfile>,
    /// The panel takes the whole height.
    pub(crate) maximized: bool,
    /// Where each terminal shown last frame has its cells.
    pub(super) grids: Vec<(u64, Rect)>,
    pub(super) cell: (f32, f32),
    pub(super) find: Option<TerminalFind>,
    pub(super) rename: Option<(u64, super::super::kit::Field)>,
    /// Where each tab of the header rests: its terminal, how far from the start
    /// of the strip, and how wide.
    pub(super) places: std::collections::HashMap<u64, Vec<(u64, f32, f32)>>,
    /// How far the panel is on its way to covering the panes, 0 to 1.
    pub(super) covering: f32,
    /// The find box closed last, while it goes.
    pub(super) find_leaving: Option<TerminalFind>,
    /// How wide the tabs of the header are, all told.
    pub(super) tabs_width: std::collections::HashMap<u64, f32>,
    /// The header button pressed last, under which its menu opens.
    pub(super) pressed_tool: Option<(Tool, Rect)>,
    /// The workspace folder last chosen to start a terminal in.
    last_root: Option<PathBuf>,
    watcher: Option<Watcher>,
    pub(super) running: HashSet<u64>,
    /// Keys whose release the shell is still to be told of.
    pub(super) pressed: Vec<(u64, RawKey)>,
    pub(super) last_raw: Option<RawKey>,
    /// Since when the caret has been blinking.
    pub(super) blink_from: Instant,
    pub(super) blink_on: bool,
    pub(super) away: bool,
    pub(super) scrolled: Instant,
}

impl Default for Terminals {
    fn default() -> Self {
        Terminals {
            model: TerminalModel::restored(Vec::new(), None),
            runtime: Arc::new(TerminalRuntime::default()),
            open: false,
            height: 240.0,
            shell: ShellKind::default(),
            chosen: None,
            profiles: Vec::new(),
            maximized: false,
            grids: Vec::new(),
            cell: (8.0, 16.0),
            find: None,
            rename: None,
            tabs_width: Default::default(),
            pressed_tool: None,
            covering: 0.0,
            places: Default::default(),
            find_leaving: None,
            last_root: None,
            watcher: None,
            running: HashSet::new(),
            pressed: Vec::new(),
            last_raw: None,
            blink_from: Instant::now(),
            blink_on: true,
            away: false,
            scrolled: Instant::now(),
        }
    }
}

impl Terminals {
    pub(super) fn tab(&self, id: u64) -> Option<&TerminalMetadata> {
        self.model.tabs().iter().find(|tab| tab.id() == id)
    }

    pub(super) fn handle(&self, id: u64) -> Option<TerminalHandle> {
        self.tab(id).map(|tab| self.runtime.handle(id, tab.shell()))
    }

    pub(crate) fn active(&self) -> Option<TerminalHandle> {
        self.handle(self.model.active_id()?)
    }

    pub(super) fn ids(&self) -> Vec<u64> {
        self.model.tabs().iter().map(|tab| tab.id()).collect()
    }

    /// The terminals side by side with the chosen one.
    pub(super) fn group(&self) -> Vec<(u64, f32)> {
        self.model.active_group().iter().map(|tab| (tab.id(), tab.width_weight())).collect()
    }

    pub(super) fn select(&mut self, id: u64) {
        self.model.select(id);
        self.blink_from = Instant::now();
    }

    /// Puts back the terminals of an earlier session, each with a new shell.
    pub(crate) fn restore(&mut self, model: TerminalModel, open: bool) {
        self.model = model;
        self.open = open;
        self.runtime.synchronize(&self.model);
    }

    pub(crate) fn add(&mut self, shell: Option<ShellKind>, cwd: Option<PathBuf>) -> u64 {
        let shell = shell.or(self.chosen).unwrap_or(self.shell);
        let id = self.model.add_at(shell, cwd);
        self.runtime.synchronize(&self.model);
        id
    }

    pub(super) fn split(&mut self, id: u64) -> Option<u64> {
        let new = self.model.split(id)?;
        self.runtime.synchronize(&self.model);
        Some(new)
    }

    pub(super) fn remove(&mut self, id: u64, notifier: FrameNotifier) {
        if let Some(tab) = self.model.close(id) {
            self.runtime.handle(id, tab.shell()).terminate(notifier);
        }
        self.running.remove(&id);
        self.pressed.retain(|(pressed, _)| *pressed != id);
        // With another terminal left, the find box goes on to it.
        if self.model.is_empty() {
            self.find = None;
        }
        if self.rename.as_ref().is_some_and(|(renamed, _)| *renamed == id) {
            self.rename = None;
        }
        if self.model.is_empty() {
            self.open = false;
            self.maximized = false;
        }
    }

    /// The shells the user added to the built-in ones.
    pub(crate) fn set_profiles(&mut self, profiles: Vec<ShellProfile>) {
        self.profiles = profiles.clone();
        self.runtime.set_profile_source(move || profiles.clone());
        self.runtime.refresh_profiles(&self.model);
    }

    pub(super) fn shell_options(&self) -> Vec<ShellOption> {
        shells::options(&self.profiles)
    }

    pub(crate) fn shutdown(&mut self) {
        self.watcher = None;
        self.runtime.shutdown();
    }

    /// The name on a terminal's tab.
    pub(super) fn label(&self, id: u64) -> String {
        let Some(tab) = self.tab(id) else { return String::new() };
        let short = self.runtime.handle(id, tab.shell()).short_label();
        let title = tab.title();
        let name = title.clone().unwrap_or(short);
        match (tab.purpose(), tab.running_program()) {
            (Some(purpose), _) => format!("{name} · {}", tr_dynamic(&purpose)),
            // A program in an unnamed terminal is all the tab says.
            (None, Some(program)) if title.is_none() => program,
            (None, Some(program)) => format!("{name} · {program}"),
            (None, None) => name,
        }
    }

    /// The shell of a terminal and the folder it is in.
    pub(super) fn detail(&self, id: u64) -> String {
        let Some(tab) = self.tab(id) else { return String::new() };
        let handle = self.runtime.handle(id, tab.shell());
        let short = handle.short_label();
        match handle.working_directory().or_else(|| tab.cwd()) {
            Some(folder) => format!("{short} · {}", folder.display()),
            None => short,
        }
    }

    pub(super) fn exited(&self, id: u64) -> bool {
        self.handle(id).is_some_and(|handle| {
            let status = handle.snapshot_with_palette(&colors()).status;
            matches!(status, TerminalStatus::Exited(_) | TerminalStatus::Failed(_))
        })
    }
}

/// The terminal's colours, from the theme in use.
pub(super) fn colors() -> Palette {
    let theme = c();
    Palette {
        ansi: theme.ansi,
        ansi_backgrounds: theme.ansi_backgrounds,
        foreground: theme.text_soft.hex(),
        background: theme.bg.hex(),
    }
}

impl Shell {
    pub(super) fn notifier(&self) -> FrameNotifier {
        let waker = self.waker.clone();
        FrameNotifier::new(move || {
            if let Some(waker) = &waker {
                waker.wake();
            }
        })
    }

    /// The folder a new terminal starts in: that of the file in front, else the
    /// one chosen last, else the only one. `None` with several to choose from.
    fn workspace_directory(&self) -> Option<PathBuf> {
        let roots = self.explorer.roots();
        self.workspace
            .active_meta()
            .and_then(|meta| meta.local_path())
            .and_then(|path| roots.iter().find(|root| path.starts_with(root)))
            .or_else(|| self.terminals.last_root.as_ref().filter(|root| roots.contains(root)))
            .or_else(|| (roots.len() == 1).then(|| &roots[0]))
            .cloned()
    }

    /// Where the shell of a terminal is started.
    pub(super) fn start_directory(&self, id: u64) -> Option<PathBuf> {
        let cwd = self.terminals.tab(id).and_then(|tab| tab.cwd());
        starting_directory(cwd.as_deref(), self.explorer.root())
    }

    pub(super) fn new_terminal(&mut self) {
        let folder = self.workspace_directory();
        if folder.is_none() && self.explorer.roots().len() > 1 {
            return self.choose_terminal_folder();
        }
        self.new_terminal_in(folder);
    }

    pub(super) fn new_terminal_in(&mut self, folder: Option<PathBuf>) {
        let shell = self
            .terminals
            .chosen
            .or_else(|| folder.as_deref().and_then(|folder| self.project_shell(folder)))
            .or_else(|| self.terminals.model.active().map(|tab| tab.shell()));
        let id = self.terminals.add(shell, folder);
        self.reveal_terminal(id);
    }

    /// Shows the panel on a terminal of its own and gives it the keys.
    fn reveal_terminal(&mut self, id: u64) {
        if !self.place_beside(id) {
            self.terminals.open = true;
            self.dock.tab = Dock::Terminal;
        }
        self.terminals.select(id);
        self.focus = Focus::Terminal;
    }

    fn choose_terminal_folder(&mut self) {
        let rows: Vec<MenuItem> = self
            .explorer
            .roots()
            .iter()
            .map(|root| {
                let command = Command::Terminal(TerminalAct::NewIn(root.clone()));
                MenuItem::new(file_name(root), command)
            })
            .collect();
        let (x, y) = self.pointer;
        self.popup = Some(list_menu(x, y, rows));
    }

    pub(super) fn toggle_terminal(&mut self) {
        if self.terminals.open && self.focus == Focus::Terminal {
            self.close_terminal_panel();
        } else if self.terminals.model.is_empty() {
            self.new_terminal();
        } else {
            self.show_dock(Dock::Terminal);
        }
    }

    pub(super) fn close_terminal(&mut self, id: u64) {
        let notifier = self.notifier();
        self.terminals.remove(id, notifier);
        if self.terminals.model.is_empty() && matches!(self.focus, Focus::Terminal | Focus::TerminalFind) {
            self.focus = Focus::Text;
        }
    }

    pub(super) fn close_terminal_panel(&mut self) {
        self.terminals.open = false;
        self.terminals.maximized = false;
        self.terminals.find = None;
        if matches!(self.focus, Focus::Terminal | Focus::TerminalFind | Focus::TerminalRename) {
            self.focus = Focus::Text;
        }
        self.terminals.rename = None;
    }

    pub(super) fn run_terminal(&mut self, act: TerminalAct) {
        match act {
            TerminalAct::New => self.new_terminal(),
            TerminalAct::NewIn(folder) => {
                self.terminals.last_root = Some(folder.clone());
                self.new_terminal_in(Some(folder));
            }
            TerminalAct::ChooseShell(shell) => {
                self.terminals.chosen = Some(shell);
                self.focus = Focus::Terminal;
            }
            TerminalAct::Split(id) => {
                if let Some(new) = self.terminals.split(id) {
                    self.reveal_terminal(new);
                }
            }
            TerminalAct::Close(id) => self.close_terminal(id),
            TerminalAct::CloseOthers(id) => self.close_terminals(id, MenuAction::Others),
            TerminalAct::CloseRight(id) => self.close_terminals(id, MenuAction::Right),
            TerminalAct::CloseAll(of) => {
                for id in self.region_ids(self.region_of(of)) {
                    self.close_terminal(id);
                }
            }
            TerminalAct::Rename(id) => {
                let mut field = super::super::kit::Field::default();
                field.set(&self.terminals.tab(id).and_then(|tab| tab.title()).unwrap_or_default());
                self.terminals.rename = Some((id, field));
                self.focus = Focus::TerminalRename;
            }
            TerminalAct::Purposes(id) => self.purpose_menu(id),
            TerminalAct::Purpose(id, purpose) => {
                self.terminals.model.set_purpose(id, purpose);
                self.focus = Focus::Terminal;
            }
            TerminalAct::Clear(id) => {
                if let Some(terminal) = self.terminals.handle(id) {
                    terminal.clear_output();
                }
                self.focus = Focus::Terminal;
            }
            TerminalAct::Show(id) => self.reveal_terminal(id),
        }
    }

    fn close_terminals(&mut self, target: u64, action: MenuAction) {
        let strip = self.region_ids(self.region_of(target));
        for id in close_targets_in(&self.terminals.model, target, action, &strip) {
            self.close_terminal(id);
        }
    }

    /// The menu of a tab.
    pub(super) fn terminal_tab_menu(&mut self, x: f32, y: f32, id: u64) {
        let strip = self.region_ids(self.region_of(id));
        let any = |action| !close_targets_in(&self.terminals.model, id, action, &strip).is_empty();
        let row = |label: &'static str, act| MenuItem::new(tr(label), Command::Terminal(act));
        let rows = vec![
            row("New Terminal", TerminalAct::New),
            row("Split Horizontally", TerminalAct::Split(id)),
            row("Close", TerminalAct::Close(id)).ruled(),
            row("Close Others", TerminalAct::CloseOthers(id)).enabled(any(MenuAction::Others)),
            row("Close to the Right", TerminalAct::CloseRight(id)).enabled(any(MenuAction::Right)),
            row("Close All", TerminalAct::CloseAll(id)),
        ];
        self.popup = Some(context_menu(x, y, rows));
    }

    pub(super) fn terminal_more_menu(&mut self) {
        let Some(id) = self.terminals.model.active_id() else { return };
        let row = |label: &'static str, act| MenuItem::new(tr(label), Command::Terminal(act));
        let rows = vec![
            row("Rename Session", TerminalAct::Rename(id)),
            row("Session Purpose…", TerminalAct::Purposes(id)),
            row("Clear Output", TerminalAct::Clear(id)),
        ];
        self.popup = Some(self.under_tool(Tool::More, rows));
    }

    /// A menu of a header button: their right edges in line, under it, or
    /// over it where there is no room below.
    fn under_tool(&self, tool: Tool, rows: Vec<MenuItem>) -> super::menus::Popup {
        const WIDTH: f32 = 224.0;
        const GAP: f32 = 4.0;
        let pressed = self.terminals.pressed_tool.filter(|(pressed, _)| *pressed == tool).map(|(_, at)| at);
        let at = pressed.or_else(|| self.hits.rect_of(&Hit::TerminalTool(tool)));
        let button = at.unwrap_or(Rect::new(self.pointer.0, self.pointer.1, 0.0, 0.0));
        let mut menu = list_menu(button.x + button.w - WIDTH, button.y + button.h + GAP, rows);
        menu.measures.width = WIDTH;
        // The area is pushed up where the menu would leave the window.
        if menu.area(self.window).y < menu.y {
            menu.above = Some(button.y - GAP);
        }
        menu
    }

    fn purpose_menu(&mut self, id: u64) {
        let current = self.terminals.tab(id).and_then(|tab| tab.purpose());
        let mut rows: Vec<MenuItem> = TERMINAL_PURPOSES
            .iter()
            .map(|&purpose| {
                let command = Command::Terminal(TerminalAct::Purpose(id, Some(purpose)));
                MenuItem::new(tr_dynamic(purpose), command).checked(current.as_deref() == Some(purpose))
            })
            .collect();
        let automatic = Command::Terminal(TerminalAct::Purpose(id, None));
        rows.push(MenuItem::new(tr("Automatic name"), automatic).checked(current.is_none()).ruled());
        self.popup = Some(self.under_tool(Tool::More, rows));
    }

    pub(super) fn terminal_shell_menu(&mut self) {
        let chosen = self.terminals.chosen.unwrap_or(self.terminals.shell);
        let rows = self
            .terminals
            .shell_options()
            .into_iter()
            .map(|option| {
                let name = if option.available() {
                    option.name.clone()
                } else {
                    tr_with("{name} (unavailable)", &[("name", &option.name)])
                };
                let command = Command::Terminal(TerminalAct::ChooseShell(option.kind));
                MenuItem::new(name, command).checked(option.kind == chosen).enabled(option.available())
            })
            .collect();
        self.popup = Some(self.under_tool(Tool::Shells, rows));
    }

    pub(super) fn terminal_sessions_menu(&mut self) {
        let active = self.terminals.model.active_id();
        // Those of the place whose header was pressed, and no others.
        let region = active.map_or(super::free::DOCK, |id| self.region_of(id));
        let rows = self
            .region_ids(region)
            .into_iter()
            .map(|id| {
                let command = Command::Terminal(TerminalAct::Show(id));
                MenuItem::new(self.terminals.label(id), command).checked(active == Some(id))
            })
            .collect();
        self.popup = Some(self.under_tool(Tool::Sessions, rows));
    }

    /// Keeps the terminals in step with where the keys went.
    pub(super) fn settle_terminals(&mut self) {
        // A rename ends when the keys go elsewhere.
        if self.focus != Focus::TerminalRename && self.popup.is_none() {
            self.commit_terminal_rename();
        }
        self.watch_terminals();
    }

    pub(super) fn commit_terminal_rename(&mut self) {
        if let Some((id, field)) = self.terminals.rename.take() {
            self.terminals.model.set_title(id, Some(field.text()));
        }
    }

    fn watch_terminals(&mut self) {
        let ids: Vec<u64> = self.terminals.model.tabs().iter().map(|tab| tab.id()).collect();
        if self.terminals.watcher.is_none() {
            let Some(waker) = self.waker.clone() else { return };
            if ids.is_empty() {
                return;
            }
            self.terminals.watcher = Watcher::start(move || waker.wake());
        }
        let terminals = &mut self.terminals;
        let Some(watcher) = &mut terminals.watcher else { return };
        if watcher.ids == ids {
            return;
        }
        let handles = ids
            .iter()
            .filter_map(|id| {
                let tab = terminals.model.tabs().iter().find(|tab| tab.id() == *id)?;
                Some((*id, terminals.runtime.handle(*id, tab.shell())))
            })
            .collect();
        watcher.ids = ids;
        let _ = watcher.tracked.send(handles);
    }

    /// Takes in what the watcher saw; true if a tab changes.
    pub(super) fn poll_terminals(&mut self) -> bool {
        let Some(watcher) = &self.terminals.watcher else { return false };
        let Some(seen) = watcher.seen.try_iter().last() else { return false };
        let seen: Vec<Seen> = seen
            .into_iter()
            .filter(|seen| {
                self.terminals
                    .handle(seen.id)
                    .is_some_and(|handle| handle.generation() == Some(seen.generation))
            })
            .collect();
        let programs: Vec<_> = seen.iter().map(|s| (s.id, s.program.clone())).collect();
        // A shell that has reported nothing keeps the folder it started in.
        let folders: Vec<_> = seen
            .iter()
            .filter(|s| s.cwd.is_some())
            .map(|s| (s.id, s.cwd.clone()))
            .collect();
        self.terminals.model.update_programs(&programs);
        self.terminals.model.update_directories(&folders);
        self.terminals.running = seen.iter().filter(|s| s.running).map(|s| s.id).collect();
        true
    }
}
