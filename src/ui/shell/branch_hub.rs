//! The branch hub, which the status bar's branch opens: how the branch stands
//! with its remote, a search that also creates, every branch with its menu,
//! and the remotes.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use loog_render::{Key, Modifiers};
use loog_ui::display::{virtual_list, Heights, List};
use loog_ui::forms::{ButtonStyle, Joined, Variant};
use loog_ui::kit::Mark;

use super::super::icons;
use super::super::kit::{text_top, Field};
use super::controls::link;
use super::files::Naming;
use super::git_ops::PreviewKind;
use super::git_panel::GitAct;
use super::menus::{context_menu, MenuItem};
use super::*;
use crate::domain::notification_center::Severity;
use crate::features::git::types::{comparable_path, BranchInfo, PullMode, RemoteInfo, Undo};
use crate::features::git::HeadState;
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::git;

const WIDTH: f32 = 440.0;
const TALLEST: f32 = 540.0;
/// The branch's name and its sync buttons, and the search under them.
const HEAD_H: f32 = 72.0;
const SEARCH_H: f32 = 46.0;
const ROW: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum HubHit {
    /// The panel itself, which keeps presses from falling through it.
    Area,
    Field,
    Row(usize),
    More(usize),
    Fetch,
    Pull,
    PullMore,
    Push,
    PushMore,
    /// Back to what was checked out before a commit was.
    Back,
}

#[derive(Clone, Debug, PartialEq)]
enum HubRow {
    Create(String),
    CreateWorktree(String),
    Heading(&'static str),
    Branch(usize),
    Remote(usize),
    AddRemote,
}

impl HubRow {
    fn pressable(&self) -> bool {
        !matches!(self, HubRow::Heading(_))
    }
}

/// What a branch's menu has to know of it.
pub(super) struct BranchRows {
    pub(super) name: String,
    pub(super) remote: bool,
    pub(super) current: bool,
    /// HEAD already holds all of it.
    pub(super) merged: bool,
    /// Where it is checked out, when that is not here.
    pub(super) worktree: Option<PathBuf>,
}

pub(crate) struct Hub {
    root: PathBuf,
    pub(super) query: Field,
    branches: Vec<BranchInfo>,
    merged: HashSet<String>,
    remotes: Vec<RemoteInfo>,
    rows: Vec<HubRow>,
    /// The row Enter takes.
    selected: usize,
    scroll: f32,
    /// How many commands had ended when the repository was read.
    read: u64,
}

impl Hub {
    fn list(&mut self) {
        let typed = self.query.text().trim().to_owned();
        let wanted = typed.to_lowercase();
        let matches = |branch: &BranchInfo| branch.name.to_lowercase().contains(&wanted);
        let mut rows = Vec::new();
        if !typed.is_empty() && !self.branches.iter().any(|b| !b.remote && b.name == typed) {
            let name = typed.split_whitespace().collect::<Vec<_>>().join("-");
            rows.push(HubRow::Create(name.clone()));
            rows.push(HubRow::CreateWorktree(name));
        }
        for (heading, remote) in [("Local", false), ("Remote", true)] {
            let mut found: Vec<usize> = (0..self.branches.len())
                .filter(|&at| self.branches[at].remote == remote && matches(&self.branches[at]))
                .collect();
            if found.is_empty() {
                continue;
            }
            // The checked-out one first; the rest stay by their last commit.
            found.sort_by_key(|&at| !self.branches[at].current);
            rows.push(HubRow::Heading(heading));
            rows.extend(found.into_iter().map(HubRow::Branch));
        }
        if typed.is_empty() {
            rows.push(HubRow::Heading("Remotes"));
            rows.extend((0..self.remotes.len()).map(HubRow::Remote));
            rows.push(HubRow::AddRemote);
        }
        self.rows = rows;
        // The first row that can be taken: the match of a search or the name
        // to create, and unsearched the first branch not checked out.
        let first = self.rows.iter().position(HubRow::pressable).unwrap_or(0);
        let wanted = |row: &HubRow| match row {
            HubRow::Branch(at) => !typed.is_empty() || !self.branches[*at].current,
            _ => false,
        };
        self.selected = self.rows.iter().position(wanted).unwrap_or(first);
    }
}

impl Shell {
    /// Opens the hub of the repository shown.
    pub(super) fn open_hub(&mut self) {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        let mut hub = Hub {
            root,
            query: Field::default(),
            branches: Vec::new(),
            merged: HashSet::new(),
            remotes: Vec::new(),
            rows: Vec::new(),
            selected: 0,
            scroll: 0.0,
            read: self.git.finished,
        };
        if let Err(error) = read(&mut hub) {
            return self.tell(Severity::Error, error);
        }
        (self.popup, self.palette, self.prompt) = (None, None, None);
        self.hub = Some(hub);
        self.git.refresh();
    }

    /// Reads the hub again once a command has changed what it lists, and
    /// closes it when another repository is shown.
    fn follow_hub(&mut self) {
        let shown = self.git.repository().map(|r| r.worktree_root.clone());
        let finished = self.git.finished;
        let Some(hub) = &mut self.hub else { return };
        if shown.as_ref() != Some(&hub.root) {
            self.hub = None;
            return;
        }
        if hub.read != finished {
            hub.read = finished;
            let scroll = hub.scroll;
            if let Err(error) = read(hub) {
                self.hub = None;
                return self.tell(Severity::Error, error);
            }
            hub.scroll = scroll;
        }
    }

    pub(super) fn hub_typed(&mut self) {
        if let Some(hub) = &mut self.hub {
            hub.list();
            hub.scroll = 0.0;
        }
    }

    pub(super) fn hub_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(hub) = &mut self.hub else { return false };
        match key {
            Key::Escape => self.hub = None,
            Key::Enter => {
                let row = hub.selected;
                self.take_hub_row(row);
            }
            Key::Up | Key::Down => {
                let pressable: Vec<usize> = (0..hub.rows.len()).filter(|&at| hub.rows[at].pressable()).collect();
                let at = pressable.iter().position(|&at| at == hub.selected).unwrap_or(0);
                let next = if key == Key::Up { at.saturating_sub(1) } else { (at + 1).min(pressable.len().saturating_sub(1)) };
                if let Some(&row) = pressable.get(next) {
                    hub.selected = row;
                    let view = (TALLEST - HEAD_H - SEARCH_H).min(self.window.1 - 140.0);
                    let top = row as f32 * ROW;
                    hub.scroll = hub.scroll.clamp((top + ROW - view).max(0.0), top);
                }
            }
            _ => {
                if hub.query.key(key, mods) {
                    self.hub_typed();
                } else {
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn hub_click(&mut self, hit: HubHit, x: f32, y: f32) {
        match hit {
            HubHit::Area => {}
            HubHit::Field => {
                if let Some(hub) = &mut self.hub {
                    hub.query.press(x, y, 1, false);
                }
            }
            HubHit::Row(row) => self.take_hub_row(row),
            HubHit::More(row) => self.hub_menu(x, y, row),
            HubHit::Fetch => self.git_sync(Sync::Fetch),
            HubHit::Pull => self.git_sync(Sync::Pull),
            HubHit::Push => self.git_sync(Sync::Push),
            HubHit::PullMore => {
                let rebases = self.hub_pulls_with_rebase();
                let (first, second) = match rebases {
                    true => (("Pull with Rebase (your git config)", PullMode::Default), ("Pull with Merge", PullMode::Merge)),
                    false => (("Pull with Merge (your git config)", PullMode::Default), ("Pull with Rebase", PullMode::Rebase)),
                };
                let mut rows: Vec<MenuItem> = [first, second, ("Pull, Fast-Forward Only", PullMode::FastForward)]
                    .map(|(label, mode)| self.git_item(label, GitAct::Pull(mode)))
                    .into();
                if let Some(upstream) = self.git.repository().and_then(|r| r.upstream.as_ref()) {
                    let incoming = GitAct::ShowHistory(upstream.name.clone());
                    rows.push(self.git_item("Show Incoming Commits", incoming).ruled());
                }
                self.popup = Some(context_menu(x, y, rows));
            }
            HubHit::PushMore => {
                let published = self.git.repository().is_some_and(|r| r.upstream.is_some());
                let rows = vec![
                    self.git_item("Push Tags Too", GitAct::PushTags).enabled(published),
                    self.git_item("Force Push with Lease…", GitAct::AskForcePush).enabled(published),
                ];
                self.popup = Some(context_menu(x, y, rows));
            }
            HubHit::Back => self.git_act(GitAct::SwitchBack),
        }
    }

    fn hub_pulls_with_rebase(&self) -> bool {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return false };
        let branch = self.branch().unwrap_or_default();
        git::service().is_ok_and(|service| service.backend().pulls_with_rebase(&root, &branch).unwrap_or(false))
    }

    /// A row of a menu that acts on the repository shown.
    pub(super) fn git_item(&self, label: &'static str, act: GitAct) -> MenuItem {
        MenuItem::new(tr(label), Command::Git(self.in_shown(act)))
    }

    fn take_hub_row(&mut self, row: usize) {
        let Some(hub) = &self.hub else { return };
        match hub.rows.get(row).cloned() {
            Some(HubRow::Create(name)) => self.git_act(GitAct::CreateBranch(name, None)),
            Some(HubRow::CreateWorktree(name)) => self.git_act(GitAct::CreateWorktree(name, true)),
            Some(HubRow::Branch(at)) => {
                let Some(branch) = hub.branches.get(at).cloned() else { return };
                if branch.current {
                    self.hub = None;
                } else if let Some(path) = elsewhere(&hub.root, &branch) {
                    self.hub = None;
                    self.git_act(GitAct::OpenWorktree(path));
                } else {
                    self.git_act(GitAct::SwitchBranch(branch.name, branch.remote));
                    self.hub = None;
                }
            }
            Some(HubRow::Remote(_)) => {
                let (x, y) = self.pointer;
                self.hub_menu(x, y, row);
            }
            Some(HubRow::AddRemote) => self.prompt_name(Naming::AddRemote),
            Some(HubRow::Heading(_)) | None => {}
        }
    }

    /// The menu of a branch or a remote of the hub.
    pub(super) fn hub_menu(&mut self, x: f32, y: f32, row: usize) {
        let Some(hub) = &self.hub else { return };
        let rows = match hub.rows.get(row) {
            Some(&HubRow::Remote(at)) => {
                let Some(remote) = hub.remotes.get(at) else { return };
                let name = remote.name.clone();
                vec![
                    self.git_item("Fetch", GitAct::FetchRemote(name.clone())),
                    MenuItem::new(tr("Edit URL…"), Command::Name(Naming::RemoteUrl(name.clone()))),
                    MenuItem::new(tr("Rename…"), Command::Name(Naming::RemoteName(name.clone()))),
                    self.git_item("Remove…", GitAct::AskRemoveRemote(name)).ruled(),
                ]
            }
            Some(&HubRow::Branch(at)) => {
                let Some(branch) = hub.branches.get(at) else { return };
                let of = BranchRows {
                    name: branch.name.clone(),
                    remote: branch.remote,
                    current: branch.current,
                    merged: hub.merged.contains(&branch.name),
                    worktree: elsewhere(&hub.root, branch),
                };
                self.branch_rows(of)
            }
            _ => return,
        };
        self.popup = Some(context_menu(x, y, rows));
    }

    /// The menu of a branch, wherever it is listed.
    pub(super) fn branch_rows(&self, of: BranchRows) -> Vec<MenuItem> {
        let BranchRows { name, remote, current, merged, worktree } = of;
        let repository = self.git.repository();
        let here = self.branch().unwrap_or_else(|| "HEAD".into());
        let item = |label: &str, act: GitAct| MenuItem::new(label, Command::Git(self.in_shown(act)));
        let mut rows = vec![match &worktree {
            Some(path) => self.git_item("Open Worktree", GitAct::OpenWorktree(path.clone())),
            None => self.git_item("Switch to It", GitAct::SwitchBranch(name.clone(), remote)).enabled(!current),
        }];
        rows.push(MenuItem::new(tr("New Branch from Here…"), Command::Name(Naming::BranchAt(name.clone()))));
        // What HEAD already holds has nothing to bring.
        let brings = !current && !merged;
        let merge = tr_with("Merge into {here}…", &[("here", &here)]);
        let rebase = tr_with("Rebase {here} onto This…", &[("here", &here)]);
        rows.push(item(&merge, GitAct::Preview(PreviewKind::Merge, name.clone())).enabled(brings).ruled());
        rows.push(item(&rebase, GitAct::Preview(PreviewKind::Rebase, name.clone())).enabled(brings));
        rows.push(if current {
            self.git_item("Compare with Working Tree", GitAct::Compare(format!("{name}..")))
        } else {
            let words = tr_with("Compare with {name}", &[("name", &here)]);
            item(&words, GitAct::Compare(format!("{here}..{name}")))
        });
        rows.push(self.git_item("Show Its History", GitAct::ShowHistory(name.clone())));
        if remote {
            // The branch that is pushed to stays.
            let upstream = repository.and_then(|r| r.upstream.as_ref()).is_some_and(|u| u.name == name);
            rows.push(self.git_item("Delete on the Remote…", GitAct::AskDeleteRemoteBranch(name)).enabled(!upstream).ruled());
        } else {
            rows.push(MenuItem::new(tr("Rename…"), Command::Name(Naming::RenameBranch(name.clone()))).ruled());
            rows.push(match &worktree {
                Some(path) => self
                    .git_item("Remove Worktree…", GitAct::AskRemoveWorktree(path.clone()))
                    .enabled(self.removable_worktree(path)),
                None => self.git_item("New Worktree", GitAct::CreateWorktree(name.clone(), false)).enabled(!current),
            });
            let free = !current && worktree.is_none();
            rows.push(self.git_item("Delete…", GitAct::AskDeleteBranch(name)).enabled(free));
        }
        rows
    }

    /// The operations of the hub and its menus.
    pub(super) fn branch_act(&mut self, act: GitAct) {
        let waker = self.waker.clone();
        match act {
            GitAct::CreateBranch(name, start) => {
                if self.unsaved_in_repository("Save or revert the open editor changes before switching branches") {
                    return;
                }
                let done = tr_with("Switched to {name}", &[("name", &name)]);
                let started = self.git.run_undoable(waker, done, move |git, root| {
                    git.create_branch(root, &name, start.as_deref())?;
                    Ok(Some(Undo::Switch { created: Some(name) }))
                });
                if started {
                    self.hub = None;
                }
            }
            GitAct::CreateWorktree(name, new) => {
                let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
                let folder = format!("{}-{}", file_name(&root), name.replace(['/', '\\'], "-"));
                let path = root.parent().unwrap_or(&root).join(folder);
                let done = tr_with("Added a worktree at {path}", &[("path", &path.display().to_string())]);
                let (branch, into) = (name.clone(), path.clone());
                if self.git.run(waker, done, move |git, root| git.add_worktree(root, &into, Some(&branch), new)) {
                    self.hub = None;
                    // It joins the workspace once Git has made the folder.
                    self.adding_worktree = Some(path);
                }
            }
            GitAct::AskDeleteBranch(name) => {
                let merged = self.hub.as_ref().is_some_and(|hub| hub.merged.contains(&name));
                let message = if merged {
                    tr("Its commits are also on the checked-out branch.")
                } else {
                    tr("It has commits the checked-out branch does not have.")
                };
                let title = tr_with("Delete {name}?", &[("name", &name)]);
                self.ask(&title, message.into(), tr("Delete"), GitAct::DeleteBranch(name, !merged));
            }
            GitAct::DeleteBranch(name, force) => {
                self.dialog = None;
                let done = tr_with("Deleted the branch {name}", &[("name", &name)]);
                self.git.run_undoable(waker, done, move |git, root| {
                    let commit = git.commit_of(root, &name)?;
                    git.delete_branch(root, &name, force)?;
                    Ok(Some(Undo::Branch { name, commit }))
                });
            }
            GitAct::AskDeleteRemoteBranch(name) => {
                let title = tr_with("Delete {name}?", &[("name", &name)]);
                let message = tr("The branch is removed for everyone. This cannot be undone from here.");
                self.ask(&title, message.into(), tr("Delete on Remote"), GitAct::DeleteRemoteBranch(name));
            }
            GitAct::DeleteRemoteBranch(name) => {
                self.dialog = None;
                let done = tr_with("Deleted {name}", &[("name", &name)]);
                self.git.run(waker, done, move |git, root| match name.split_once('/') {
                    Some((remote, branch)) => git.delete_remote_branch(root, remote, branch),
                    None => Ok(()),
                });
            }
            GitAct::ShowHistory(name) => {
                self.hub = None;
                self.show_history_of(name);
            }
            GitAct::Pull(mode) => self.git_pull(mode),
            GitAct::Push => self.git_sync(Sync::Push),
            GitAct::PushTags => {
                self.git.syncing = Some(Sync::Push);
                if !self.git.run(waker, tr("Pushed, with its tags").into(), |git, root| git.push_with_tags(root)) {
                    self.git.syncing = None;
                }
            }
            GitAct::AskForcePush => {
                let message = tr("The remote branch is replaced. It is refused if the remote has moved since the last fetch.");
                self.ask(tr("Force push?"), message.into(), tr("Force Push"), GitAct::ForcePush);
            }
            GitAct::ForcePush => {
                self.dialog = None;
                self.git.syncing = Some(Sync::Push);
                if !self.git.run(waker, tr("Pushed").into(), |git, root| git.push(root, None, true)) {
                    self.git.syncing = None;
                }
            }
            GitAct::SwitchBack => {
                if !self.unsaved_in_repository("Save or revert the open editor changes before switching branches") {
                    self.git.run(waker, tr("Switched back").into(), |git, root| git.switch_previous(root));
                }
            }
            GitAct::FetchRemote(name) => {
                let done = tr_with("Fetched {name}", &[("name", &name)]);
                self.git.run(waker, done, move |git, root| git.fetch(root, Some(&name), true));
            }
            GitAct::AskRemoveRemote(name) => {
                let title = tr_with("Remove {name}?", &[("name", &name)]);
                let message = tr("Its remote branches go with it. The repository it points at is not touched.");
                self.ask(&title, message.into(), tr("Remove"), GitAct::RemoveRemote(name));
            }
            GitAct::RemoveRemote(name) => {
                self.dialog = None;
                let done = tr_with("Removed {name}", &[("name", &name)]);
                self.git.run(waker, done, move |git, root| git.remove_remote(root, &name));
            }
            _ => {}
        }
    }

    pub(super) fn draw_hub(&mut self, canvas: &mut Canvas<'_>) {
        self.follow_hub();
        let Some(hub) = &self.hub else {
            // Seen out the way it came in.
            if let Some(area) = self.hub_area {
                if !self.draw_modal(canvas, "branch hub", area, false, false, |_, _| {}) {
                    self.hub_area = None;
                }
            }
            return;
        };
        let tall = TALLEST.min(self.window.1 - TITLE_H - STATUS_H - 16.0).max(160.0);
        let wide = WIDTH.min(self.window.0 - 16.0);
        // Only as tall as what it lists, and its foot on the status bar.
        let tall = tall.min(HEAD_H + SEARCH_H + hub.rows.len() as f32 * ROW + 8.0);
        let area = Rect::new(8.0, self.window.1 - STATUS_H - tall - 4.0, wide, tall);
        self.hub_area = Some(area);
        self.draw_modal(canvas, "branch hub", area, false, true, |shell, canvas| {
            shell.hits.push(area, Hit::Hub(HubHit::Area));
            shell.draw_hub_head(canvas, Rect::new(area.x, area.y, area.w, HEAD_H));
            // The search stands between two rules, with the same room to each.
            let search = Rect::new(area.x + 10.0, area.y + HEAD_H + 7.0, area.w - 20.0, 26.0);
            let Some(hub) = &shell.hub else { return };
            hub.query.draw_search(canvas, &mut shell.controls.ui, search, tr("Find a branch, or type a new name"));
            shell.hits.push(search, Hit::Hub(HubHit::Field));
            loog_ui::display::rule(canvas, Rect::new(area.x, search.y + search.h + 8.0, area.w, 1.0), c().border);
            let body = Rect::new(area.x + 4.0, area.y + HEAD_H + SEARCH_H, area.w - 8.0, area.h - HEAD_H - SEARCH_H - 4.0);
            shell.draw_hub_rows(canvas, body);
        });
    }

    fn draw_hub_head(&mut self, canvas: &mut Canvas<'_>, r: Rect) {
        let Some(repository) = self.git.repository() else { return };
        let detached = matches!(repository.head, HeadState::Detached(_));
        let title = match &repository.head {
            HeadState::Branch(name) | HeadState::Unborn(name) => name.clone(),
            HeadState::Detached(oid) => tr_with("Detached at {commit}", &[("commit", &oid.chars().take(8).collect::<String>())]),
        };
        let upstream = repository.upstream.as_ref().map(|up| up.name.clone());
        let (ahead, behind) = (repository.ahead, repository.behind);
        let busy = self.git.busy;
        let line = Rect::new(r.x + 12.0, r.y + 8.0, r.w - 24.0, 22.0);
        icons::draw(canvas, icondata::LuGitBranch, line.x + 7.0, line.y + 11.0, 14.0, c().text_muted);
        let left = line.x + 20.0;
        let wide = canvas.text_width(UI_SIZE, &title).min(line.w - 120.0);
        canvas.text_fit(left, text_top(line, UI_SIZE), wide.ceil(), UI_SIZE, c().text, &title);
        if detached {
            let words = tr("Back");
            let spot = Rect::new(line.x + line.w - 50.0, line.y, 50.0, line.h);
            self.styled_control(canvas, spot, words, link(), Hit::Hub(HubHit::Back));
        } else {
            let note = upstream.as_ref().map_or_else(|| tr("not published").to_owned(), |name| tr_with("tracks {name}", &[("name", name)]));
            let at = left + wide.ceil() + 10.0;
            canvas.text_fit(at, text_top(line, 12.0), (line.x + line.w - at).max(0.0), 12.0, c().text_faint, &note);
        }
        let pull = if behind > 0 { format!("{} {behind}", tr("Pull")) } else { tr("Pull").to_owned() };
        let push = match &upstream {
            None => tr("Publish").to_owned(),
            Some(_) if ahead > 0 => format!("{} {ahead}", tr("Push")),
            Some(_) => tr("Push").to_owned(),
        };
        let top = r.y + 38.0;
        let mut x = r.x + 12.0;
        let mut button = |shell: &mut Shell, canvas: &mut Canvas<'_>, icon: icondata::Icon, label: &str, hit: HubHit, ready: bool| {
            let arrow = label.is_empty();
            let wide = if arrow { 22.0 } else { canvas.text_width(UI_SIZE, label) + 36.0 };
            let spot = Rect::new(x, top, wide, 26.0);
            // A button and its arrow stand as one, apart from the next.
            let joined = match hit {
                HubHit::Pull | HubHit::Push => Joined::First,
                HubHit::PullMore | HubHit::PushMore => Joined::Last,
                _ => Joined::Alone,
            };
            x += wide + if joined == Joined::First { 0.0 } else { 8.0 };
            let style = ButtonStyle { variant: Variant::Secondary, joined, ..Default::default() };
            let mut draw = |canvas: &mut Canvas<'_>| {
                if ready {
                    shell.styled_control(canvas, spot, "", style, Hit::Hub(hit));
                } else {
                    super::controls::styled_face(canvas, &mut shell.controls.ui, spot, "", style);
                }
                if arrow {
                    let (cx, cy) = spot.center();
                    icons::draw(canvas, icon, cx, cy, 12.0, c().text_dim);
                } else {
                    icons::draw(canvas, icon, spot.x + 15.0, spot.y + spot.h * 0.5, 13.0, c().text);
                    canvas.text(spot.x + 26.0, text_top(spot, UI_SIZE), UI_SIZE, c().text, label);
                }
            };
            match ready {
                true => draw(canvas),
                false => canvas.opacity(0.4, draw),
            }
        };
        let push_icon = if upstream.is_some() { icondata::VsArrowUp } else { icondata::VsCloudUpload };
        button(self, canvas, icondata::VsSync, tr("Fetch"), HubHit::Fetch, !busy);
        button(self, canvas, icondata::VsArrowDown, &pull, HubHit::Pull, !busy && upstream.is_some() && behind > 0);
        button(self, canvas, icondata::VsChevronDown, "", HubHit::PullMore, !busy && upstream.is_some());
        button(self, canvas, push_icon, &push, HubHit::Push, !busy && !detached && (upstream.is_none() || ahead > 0));
        button(self, canvas, icondata::VsChevronDown, "", HubHit::PushMore, !busy && upstream.is_some());
        loog_ui::display::rule(canvas, Rect::new(r.x, r.y + r.h - 2.0, r.w, 1.0), c().border);
    }

    fn draw_hub_rows(&mut self, canvas: &mut Canvas<'_>, body: Rect) {
        let Some(hub) = &mut self.hub else { return };
        let list = List {
            area: body,
            rows: Heights::Even(hub.rows.len(), ROW),
            shape: Default::default(),
            scrollbar: true,
        };
        let selected = hub.selected;
        // A heading has nothing to press, and does not light up.
        let rows = &hub.rows;
        let marked = |at: usize| match at {
            _ if !rows[at].pressable() => Some(Mark::Still),
            _ => (at == selected).then_some(Mark::Selected),
        };
        let mut scroll = hub.scroll;
        let hits = &mut self.hits;
        let name = loog_ui::core::id("branch hub rows");
        virtual_list(canvas, &mut self.controls.ui, name, list, &mut scroll, marked, |canvas, _, placed| {
            let r = placed.at;
            let row = &hub.rows[placed.index];
            if row.pressable() {
                hits.push(placed.seen, Hit::Hub(HubHit::Row(placed.index)));
            }
            let menu = matches!(row, HubRow::Branch(_) | HubRow::Remote(_));
            let more = Rect::new(r.x + r.w - 26.0, r.y, 22.0, r.h);
            if menu {
                icons::draw(canvas, icondata::VsEllipsis, more.x + 11.0, more.y + more.h * 0.5, 13.0, c().text_faint);
                // Only as much of it as the list shows.
                let top = more.y.max(placed.seen.y);
                let tall = (more.y + more.h).min(placed.seen.y + placed.seen.h) - top;
                if tall > 0.0 {
                    hits.push(Rect::new(more.x, top, more.w, tall), Hit::Hub(HubHit::More(placed.index)));
                }
            }
            let (left, middle, top) = (r.x + 30.0, r.y + r.h * 0.5, text_top(r, 12.0));
            let mark = |canvas: &mut Canvas<'_>, icon: icondata::Icon| {
                icons::draw(canvas, icon, r.x + 16.0, middle, 13.0, c().text_dim);
            };
            let right = r.x + r.w - 32.0;
            match row {
                HubRow::Heading(title) => {
                    canvas.text(r.x + 10.0, text_top(r, 11.0), 11.0, c().text_faint, tr(title));
                }
                HubRow::Create(name) => {
                    mark(canvas, icondata::VsAdd);
                    let words = tr_with("Create {name} from here", &[("name", name)]);
                    canvas.text_fit(left, top, right - left, 12.0, c().text, &words);
                }
                HubRow::CreateWorktree(_) => {
                    mark(canvas, icondata::VsFolder);
                    canvas.text_fit(left, top, right - left, 12.0, c().text_muted, tr("Create it in a new worktree"));
                }
                HubRow::AddRemote => {
                    mark(canvas, icondata::VsAdd);
                    canvas.text_fit(left, top, right - left, 12.0, c().text_muted, tr("Add Remote…"));
                }
                HubRow::Remote(at) => {
                    let remote = &hub.remotes[*at];
                    mark(canvas, icondata::VsSettingsGear);
                    canvas.text_fit(left, top, 120.0, 12.0, c().text, &remote.name);
                    let url = remote.fetch_url.as_deref().unwrap_or_default();
                    let from = left + canvas.text_width(12.0, &remote.name).min(120.0) + 10.0;
                    canvas.text_fit(from, top, (right - from).max(0.0), 11.0, c().text_faint, url);
                }
                HubRow::Branch(at) => {
                    let branch = &hub.branches[*at];
                    mark(canvas, match (branch.current, branch.remote) {
                        (true, _) => icondata::VsCheck,
                        (false, true) => icondata::VsCloud,
                        (false, false) => icondata::LuGitBranch,
                    });
                    // From the right: the last commit, then how far the
                    // branch is from its upstream.
                    let mut end = right;
                    let age = brief_age(branch.updated);
                    end -= canvas.text_width(11.0, &age);
                    canvas.text(end, text_top(r, 11.0), 11.0, c().text_faint, &age);
                    // What is still to be pulled asks for attention.
                    for (count, icon, color) in [
                        (branch.behind, icondata::VsArrowDown, c().warning),
                        (branch.ahead, icondata::VsArrowUp, c().text_dim),
                    ] {
                        if count == 0 {
                            continue;
                        }
                        let text = count.to_string();
                        end -= 8.0 + canvas.text_width(11.0, &text);
                        canvas.text(end, text_top(r, 11.0), 11.0, color, &text);
                        end -= 12.0;
                        icons::draw(canvas, icon, end + 6.0, middle, 11.0, color);
                    }
                    let held = elsewhere(&hub.root, branch);
                    let note: Option<String> = match &held {
                        Some(path) => Some(beside(&hub.root, path)),
                        None if !branch.current && !branch.remote && hub.merged.contains(&branch.name) => {
                            Some(tr("merged").into())
                        }
                        None => None,
                    };
                    let icon_w = if held.is_some() { 17.0 } else { 0.0 };
                    // The name comes first; the note has what it leaves.
                    let room = (end - left - 10.0).max(0.0);
                    let name_w = canvas.text_width(12.0, &branch.name).min(room);
                    let ink = if branch.current { c().text } else { c().text_muted };
                    canvas.text_fit(left, top, name_w.ceil(), 12.0, ink, &branch.name);
                    let from = left + name_w + 8.0;
                    if let Some(note) = note.filter(|_| end - from - icon_w > 24.0) {
                        if held.is_some() {
                            icons::draw(canvas, icondata::VsFolder, from + 6.0, middle, 12.0, c().text_faint);
                        }
                        let room = end - from - icon_w - 10.0;
                        canvas.text_fit(from + icon_w, text_top(r, 11.0), room, 11.0, c().text_faint, &note);
                    }
                }
            }
        });
        hub.scroll = scroll;
    }
}

/// How long ago, in as few words as say it.
fn brief_age(timestamp: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let past = (now - timestamp).max(0);
    for (unit, one, many) in [
        (31_536_000, "{count} y", "{count} y"),
        (2_592_000, "{count} mo", "{count} mo"),
        (86_400, "{count} day", "{count} days"),
        (3_600, "{count} h", "{count} h"),
        (60, "{count} min", "{count} min"),
    ] {
        if past >= unit {
            let label = if past / unit == 1 { one } else { many };
            return tr_with(label, &[("count", &(past / unit).to_string())]);
        }
    }
    tr("now").into()
}

/// `path` as it is reached from the folder `root` stands in.
fn beside(root: &Path, path: &Path) -> String {
    match root.parent().and_then(|parent| path.strip_prefix(parent).ok()) {
        Some(rest) => format!("../{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The folder `branch` is checked out in, when that is not `root`.
fn elsewhere(root: &Path, branch: &BranchInfo) -> Option<PathBuf> {
    let held = branch.worktree_path.as_ref()?;
    (comparable_path(held) != comparable_path(root)).then(|| held.clone())
}

fn read(hub: &mut Hub) -> Result<(), String> {
    let service = git::service().map_err(|error| error.user_message())?;
    let backend = service.backend();
    hub.branches = backend.branches(&hub.root).map_err(|error| error.user_message())?;
    // Either list missing only leaves its part of the hub empty.
    hub.merged = backend.merged_branches(&hub.root).unwrap_or_default().into_iter().collect();
    hub.remotes = backend.remotes(&hub.root).unwrap_or_default();
    hub.list();
    Ok(())
}
