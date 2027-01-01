//! The commit history in the panel: the refs at the left, the log with its
//! graph, and the commit picked at the right.

use loog_ui::display::{badge, badge_width, Badge};
use crate::features::git::{DiffRequest, DiffTarget};
use std::path::PathBuf;
use loog_ui::display::virtual_list;
use loog_ui::kit::Mark;
use crate::features::localization::{tr, tr_with};
use super::super::icons;
use super::super::kit::{text_top, Field};
use super::history_cards::{Card, CardKey};
use super::history_graph as graph;
use loog_ui::overlay::Side;
use std::collections::HashMap;
use super::history_nav::NavView;
use super::super::git::ChangeRow;
use std::collections::BTreeSet;
use super::*;
use crate::features::git::{ChangeKind, CommitDetails, CommitSummary, HeadState};
use crate::infrastructure::git;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Commits read at a time.
const PAGE: usize = 100;
const LINE: f32 = 20.0;
const NAV_W: f32 = 291.0;
const DETAIL_W: f32 = 253.0;
/// Narrowest panel with the refs, and with the detail pane always open.
const NAV_MIN_PANEL: f32 = 620.0;
const DETAIL_MIN_PANEL: f32 = 720.0;
/// Narrowest log with its author and time columns.
const COLUMNS_MIN_W: f32 = 420.0;
const AUTHOR_W: f32 = 96.0;
/// The room of the two side switches.
const SIDES_W: f32 = 56.0;
const TIME_W: f32 = 72.0;
const LANE: f32 = 12.0;
/// Lanes further out than this share the last one.
const LANES: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HistoryHit {
    Refresh,
    Filter,
    NavArea,
    /// Takes back this operation and those after it.
    Undo(u64),
    /// A ref, whose log is then shown.
    Ref(usize),
    LogArea,
    Commit(usize),
    DetailArea,
    File(usize),
    /// The button of a heading that makes one more of its kind.
    New(RefKind),
    View(NavView),
    /// A folder of branches, by [`key_of`] its path.
    NavFolder(u64),
    /// The button of a branch that is checked out elsewhere.
    Worktree(usize),
    Scope(Scope),
    /// Back from another branch's log to the checked-out one.
    Unnamed,
    /// Whether the filter is looked for in the changes themselves.
    ByContent,
    /// Hides or shows the refs, or with `true` the detail.
    Side(bool),
    Summary,
    CopyHash,
    /// What can be done with the commit picked, written under it.
    OpenChanges,
    BranchFrom,
    Revert,
    CherryPick,
    More,
    ApplyStash(bool),
    DropStash,
    /// The files as folders or as a list.
    Layout,
    FileFolder(usize),
}

/// Whose commits the log lists.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum Scope {
    /// The checked-out branch's, or the branch picked.
    #[default]
    Branch,
    All,
    /// Those that touched the file in front.
    File,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RefKind {
    Branch,
    Remote,
    Tag,
    Stash,
}

#[derive(Clone)]
pub(crate) struct Ref {
    pub(crate) kind: RefKind,
    pub(crate) name: String,
    /// What `git log` is asked for.
    pub(crate) revision: String,
    pub(crate) current: bool,
    /// Commits a branch has that its upstream lacks, and the other way.
    pub(crate) ahead: u32,
    pub(crate) behind: u32,
}

struct Page {
    skip: usize,
    commits: Result<Vec<CommitSummary>, String>,
    /// Sent with the first page.
    refs: Option<Vec<Ref>>,
    /// Incoming and outgoing commits, sent with the first page.
    apart: Option<(Vec<String>, Vec<String>)>,
    /// Whether the commit picked is still part of HEAD.
    in_head: Option<(String, bool)>,
}

type Detail = Result<(CommitDetails, Vec<(ChangeKind, PathBuf)>), String>;

/// The commit of a stash that holds the files new to Git.
fn new_files_of(stash: &str) -> String {
    format!("{stash}^3")
}

#[derive(Default)]
struct Inbox {
    page: Option<(u64, Page)>,
    detail: Option<(String, Detail)>,
    /// Whether HEAD already holds that commit.
    in_head: bool,
    /// Which of those files a stash keeps apart, being new to Git.
    apart: BTreeSet<PathBuf>,
}

#[derive(Default)]
pub(crate) struct History {
    inbox: Arc<Mutex<Inbox>>,
    /// What the commits were read for; another value reads them again.
    key: Option<String>,
    /// Counts the reads, so that a late answer is told apart.
    read: u64,
    loading: bool,
    more: bool,
    commits: Vec<CommitSummary>,
    /// The short hashes only the upstream has, and only this branch has.
    incoming: Vec<String>,
    outgoing: Vec<String>,
    /// What the checked-out branch tracks.
    upstream: Option<String>,
    /// Whether HEAD holds the commit picked: it is reverted, not picked again.
    pub(super) in_head: bool,
    rows: Vec<graph::Row>,
    lanes: usize,
    pub(super) refs: Vec<Ref>,
    /// The ref whose log is shown; `None` for HEAD's.
    pub(super) revision: Option<String>,
    pub(super) nav_view: NavView,
    pub(super) folded: BTreeSet<String>,
    nav_width: Option<f32>,
    detail_width: Option<f32>,
    pub(super) summary_h: Option<f32>,
    pub(super) summary_scroll: f32,
    pub(super) body: Rect,
    scope: Scope,
    /// The filter is looked for in the changes, once Enter is pressed.
    by_content: bool,
    searched: Option<String>,
    /// The refs, or the detail, are put away.
    nav_off: bool,
    detail_off: bool,
    /// The file those commits are read for.
    path: Option<PathBuf>,
    /// The files of the commit picked, as a list rather than as folders.
    pub(super) flat: bool,
    /// What the hover cards say; `None` while it is read.
    pub(super) cards: HashMap<CardKey, Option<Card>>,
    pub(super) card_inbox: Arc<Mutex<Vec<(CardKey, Card)>>>,
    pub(super) closed: BTreeSet<PathBuf>,
    /// The rows of its files as they were drawn.
    pub(super) rows_shown: Vec<ChangeRow>,
    pub(crate) filter: Field,
    /// The files of the stash picked that were new to Git.
    apart: BTreeSet<PathBuf>,
    /// The commit picked, and what has been read of it.
    pub(super) selected: Option<String>,
    pub(super) detail: Option<Detail>,
    error: Option<String>,
    scroll: f32,
    tall: f32,
    pub(super) nav_scroll: f32,
    pub(super) nav_tall: f32,
    pub(super) detail_scroll: f32,
    pub(super) detail_tall: f32,
}

impl History {
    /// Shows the log of `revision`, or of HEAD.
    pub(crate) fn show_branch(&mut self, revision: Option<String>) {
        (self.revision, self.scroll, self.scope) = (revision, 0.0, Scope::Branch);
        self.forget();
    }

    /// Reads the log of the file in front.
    pub(crate) fn show_file(&mut self) {
        (self.scroll, self.scope) = (0.0, Scope::File);
        self.forget();
    }

    pub(crate) fn forget(&mut self) {
        self.key = None;
    }

    /// Lets go of what was picked and read in a repository that is no longer
    /// the one shown.
    pub(crate) fn leave(&mut self) {
        self.forget();
        (self.revision, self.selected, self.detail, self.error) = (None, None, None, None);
        (self.commits, self.rows, self.refs) = Default::default();
        (self.scroll, self.nav_scroll, self.detail_scroll, self.summary_scroll) = (0.0, 0.0, 0.0, 0.0);
    }

    fn take(&mut self) {
        let (page, detail) = {
            let mut inbox = self.inbox.lock().unwrap();
            (inbox.page.take(), inbox.detail.take())
        };
        if let Some((read, page)) = page.filter(|(read, _)| *read == self.read) {
            debug_assert_eq!(read, self.read);
            self.loading = false;
            if let Some(refs) = page.refs {
                self.refs = refs;
            }
            if let Some(apart) = page.apart {
                (self.incoming, self.outgoing) = apart;
            }
            if let Some((oid, held)) = page.in_head
                && self.selected.as_ref() == Some(&oid)
            {
                self.in_head = held;
            }
            match page.commits {
                Ok(commits) => {
                    self.more = commits.len() == PAGE;
                    if page.skip == 0 {
                        self.commits = commits;
                    } else {
                        self.commits.extend(commits);
                    }
                    (self.rows, self.lanes) = graph::layout(&self.commits);
                    self.error = None;
                }
                Err(error) => {
                    (self.more, self.error) = (false, Some(error));
                }
            }
        }
        if let Some((oid, detail)) = detail {
            if self.selected.as_ref() == Some(&oid) {
                self.detail = Some(detail);
                let mut inbox = self.inbox.lock().unwrap();
                (self.apart, self.in_head) = (std::mem::take(&mut inbox.apart), inbox.in_head);
            }
        }
    }

    /// Looks for the filter's text in the changes, when that is what is asked.
    pub(super) fn search_content(&mut self) {
        if !self.by_content {
            return;
        }
        let text = self.filter.text().trim();
        self.searched = (!text.is_empty()).then(|| text.to_owned());
        self.scroll = 0.0;
        self.forget();
    }

    fn load(&mut self, root: PathBuf, skip: usize, waker: Option<Waker>) {
        self.read += 1;
        self.loading = true;
        let upstream = self.upstream.clone();
        let (read, revision, inbox) = (self.read, self.revision.clone(), self.inbox.clone());
        let path = self.path.clone();
        let (all, containing) = (self.scope == Scope::All, self.searched.clone());
        // Every branch at once is not one branch's log.
        let revision = revision.filter(|_| !all);
        // This branch's log is read with what it tracks.
        let own = self.scope == Scope::Branch && revision.is_none();
        let selected = self.selected.clone();
        let work = move || {
            let page = match git::service() {
                Ok(service) => {
                    let backend = service.backend();
                    let revisions: Vec<&str> = match (&revision, &upstream) {
                        (Some(revision), _) => vec![revision],
                        (None, Some(upstream)) if own => vec!["HEAD", upstream],
                        (None, _) => Vec::new(),
                    };
                    let commits = backend
                        .history_matching(&root, &revisions, path.as_deref(), all, containing.as_deref(), skip, PAGE)
                        .map_err(|error| error.user_message());
                    let refs = (skip == 0).then(|| refs_of(backend, &root));
                    // Which commits one side has and the other lacks.
                    let apart = (skip == 0).then(|| {
                        let only = |range: String| {
                            let commits = backend.commits_in(&root, &range).unwrap_or_default();
                            commits.into_iter().map(|(hash, _)| hash).collect::<Vec<_>>()
                        };
                        upstream.as_ref().map_or_else(Default::default, |upstream| {
                            (only(format!("HEAD..{upstream}")), only(format!("{upstream}..HEAD")))
                        })
                    });
                    let in_head = selected.filter(|_| skip == 0).map(|oid| {
                        let held = backend.is_ancestor(&root, &oid, "HEAD");
                        (oid, held)
                    });
                    Page { skip, commits, refs, apart, in_head }
                }
                Err(error) => Page { skip, commits: Err(error.user_message()), refs: None, apart: None, in_head: None },
            };
            inbox.lock().unwrap().page = Some((read, page));
            if let Some(waker) = waker {
                waker.wake();
            }
        };
        std::thread::spawn(work);
    }

    /// The short hash and subject of `oid` and of the commits listed after it.
    pub(super) fn from(&self, oid: &str) -> Vec<(String, String)> {
        let at = self.commits.iter().position(|commit| commit.oid == oid).unwrap_or(self.commits.len());
        let short = |commit: &CommitSummary| commit.oid.chars().take(7).collect();
        self.commits[at..].iter().map(|commit| (short(commit), commit.subject.clone())).collect()
    }

    /// The first line of a commit's message, once it has been read.
    pub(super) fn subject(&self, oid: &str) -> Option<&str> {
        let picked = self.selected.as_deref() == Some(oid);
        let Some(Ok((details, _))) = self.detail.as_ref().filter(|_| picked) else { return None };
        details.message.lines().next()
    }

    /// The files of a commit, when it is the one picked and they are read.
    pub(super) fn files_of(&self, oid: &str) -> &[(ChangeKind, PathBuf)] {
        match &self.detail {
            Some(Ok((_, files))) if self.selected.as_deref() == Some(oid) => files,
            _ => &[],
        }
    }

    /// Which ref is the stash picked, if a stash is what is picked.
    pub(super) fn picked_stash(&self) -> Option<usize> {
        let oid = self.selected.as_ref()?;
        self.refs.iter().position(|r| r.kind == RefKind::Stash && r.revision == *oid)
    }

    /// The number Git knows the stash at `index` of the refs by.
    pub(super) fn stash_number(&self, index: usize) -> usize {
        self.refs[..index].iter().filter(|r| r.kind == RefKind::Stash).count()
    }

    pub(super) fn commit_of(&self, oid: &str) -> Option<CommitSummary> {
        self.commits.iter().find(|commit| commit.oid == oid).cloned()
    }

    #[cfg(test)]
    pub(super) fn subject_at(&self, index: usize) -> Option<&str> {
        self.commits.get(index).map(|commit| commit.subject.as_str())
    }

    pub(super) fn oid_at(&self, index: usize) -> Option<String> {
        self.commits.get(index).map(|commit| commit.oid.clone())
    }

    /// The kind, name, revision and whether it is checked out of a ref.
    pub(super) fn ref_at(&self, index: usize) -> Option<(RefKind, String, String, bool)> {
        self.refs.get(index).map(|r| (r.kind, r.name.clone(), r.revision.clone(), r.current))
    }

    #[cfg(test)]
    pub(super) fn picked(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub(super) fn pick(&mut self, root: PathBuf, oid: String, waker: Option<Waker>) {
        if self.selected.as_ref() == Some(&oid) {
            return;
        }
        self.selected = Some(oid.clone());
        self.detail = None;
        self.detail_scroll = 0.0;
        self.summary_scroll = 0.0;
        self.closed.clear();
        self.apart.clear();
        let stash = self.refs.iter().any(|r| r.kind == RefKind::Stash && r.revision == oid);
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let mut apart = BTreeSet::new();
            let mut in_head = false;
            let detail = git::service()
                .and_then(|service| {
                    let backend = service.backend();
                    in_head = backend.is_ancestor(&root, &oid, "HEAD");
                    let details = backend.commit_details(&root, &oid)?;
                    let mut files = backend.commit_files(&root, &oid)?;
                    // A stash without new files has no commit for them.
                    if stash && let Ok(new) = backend.commit_files(&root, &new_files_of(&oid)) {
                        apart.extend(new.iter().map(|(_, path)| path.clone()));
                        files.extend(new);
                    }
                    Ok((details, files))
                })
                .map_err(|error| error.user_message());
            let mut inbox = inbox.lock().unwrap();
            (inbox.detail, inbox.apart, inbox.in_head) = (Some((oid, detail)), apart, in_head);
            drop(inbox);
            if let Some(waker) = waker {
                waker.wake();
            }
        });
    }
}

/// Branches, tags and stashes; what cannot be read is left out.
fn refs_of(backend: &git::CliGitBackend, root: &Path) -> Vec<Ref> {
    let mut refs = Vec::new();
    for branch in backend.branches(root).unwrap_or_default() {
        refs.push(Ref {
            kind: if branch.remote { RefKind::Remote } else { RefKind::Branch },
            revision: branch.name.clone(),
            name: branch.name,
            current: branch.current,
            ahead: branch.ahead,
            behind: branch.behind,
        });
    }
    refs.sort_by_key(|r| r.kind == RefKind::Remote);
    for tag in backend.tags(root).unwrap_or_default() {
        refs.push(Ref {
            kind: RefKind::Tag,
            revision: tag.name.clone(),
            name: tag.name,
            current: false,
            ahead: 0,
            behind: 0,
        });
    }
    for stash in backend.stash_list(root).unwrap_or_default() {
        refs.push(Ref { kind: RefKind::Stash, revision: stash.oid, name: stash.message, current: false, ahead: 0, behind: 0 });
    }
    refs
}

/// How long ago, in the largest unit that fits.
pub(super) fn relative_time(timestamp: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let past = (now - timestamp).max(0);
    for (unit, label) in [
        (31_536_000, "{count} y ago"),
        (2_592_000, "{count} mo ago"),
        (86_400, "{count} d ago"),
        (3_600, "{count} h ago"),
        (60, "{count} min ago"),
    ] {
        if past >= unit {
            return tr_with(label, &[("count", &(past / unit).to_string())]);
        }
    }
    tr("just now").into()
}

/// What tells one folder of branches from another in a hit.
pub(super) fn key_of(path: &str) -> u64 {
    loog_ui::core::id(path)
}

/// The badge of one of git's decorations: its icon, name and colour.
pub(super) fn decoration_of(decoration: &str) -> Option<(icondata::Icon, &str, Color)> {
    let name = decoration.strip_prefix("HEAD -> ").unwrap_or(decoration);
    if let Some(branch) = name.strip_prefix("refs/heads/") {
        Some((icondata::VsSourceControl, branch, c().accent))
    } else if let Some(tag) = name.strip_prefix("tag: refs/tags/") {
        Some((icondata::VsTag, tag, c().warning))
    } else if let Some(remote) = name.strip_prefix("refs/remotes/") {
        (!remote.ends_with("/HEAD")).then(|| (icondata::VsCloud, remote, Color::rgb(0xa78bfa)))
    } else {
        None
    }
}

fn lane_color(index: usize) -> Color {
    [c().accent, Color::rgb(0xa78bfa), Color::rgb(0x34d399), Color::rgb(0xfbbf24), Color::rgb(0xfb7185)]
        [index % 5]
}

impl Shell {
    /// Reads the history again when the repository has moved on.
    fn refresh_history(&mut self) -> Option<PathBuf> {
        let repository = self.git.repository()?;
        let root = repository.worktree_root.clone();
        let head = match &repository.head {
            HeadState::Branch(name) | HeadState::Detached(name) | HeadState::Unborn(name) => name,
        };
        let path = self.history_file().filter(|_| self.history.scope == Scope::File);
        self.history.path = path.clone();
        self.history.upstream = repository.upstream.as_ref().map(|upstream| upstream.name.clone());
        let key = format!(
            "{root:?} {path:?} {head} {:?} {} {} {} {} {:?} {:?}",
            repository.head_oid,
            repository.ahead,
            repository.behind,
            repository.files.len(),
            self.git.finished,
            self.history.scope,
            self.history.searched
        );
        self.history.take();
        if self.history.key.as_ref() != Some(&key) {
            self.history.key = Some(key);
            self.history.cards.clear();
            self.history.load(root.clone(), 0, self.waker.clone());
        }
        Some(root)
    }

    pub(super) fn draw_history(&mut self, canvas: &mut Canvas<'_>, tools: Rect, body: Rect) {
        if self.refresh_history().is_none() {
            canvas.text(body.x + 12.0, body.y + 6.0, UI_SIZE, c().text_dim, tr("There is no Git repository here"));
            return;
        }
        // A rebase being arranged takes the log's place and the tools over
        // it; the commit looked at is still shown beside it.
        let arranging = self.arranging();
        if arranging {
            self.draw_side_switches(canvas, tools);
            self.draw_todo_tools(canvas, Rect::new(tools.x, tools.y, (tools.w - SIDES_W).max(0.0), tools.h));
            self.pick_arranged();
        } else {
            self.draw_log_tools(canvas, tools);
        }
        self.history.body = body;
        // The refs need a wide panel; the detail stays open where there is room.
        let nav_w = if body.w >= NAV_MIN_PANEL && !self.history.nav_off { self.history.nav_width.unwrap_or(NAV_W).clamp(148.0, 390.0).min(body.w * 0.35) } else { 0.0 };
        let detail_w = if !self.history.detail_off && (body.w >= DETAIL_MIN_PANEL || self.history.selected.is_some()) {
            self.history.detail_width.unwrap_or(DETAIL_W).clamp(180.0, 480.0).min(body.w * 0.45)
        } else {
            0.0
        };
        // The rows being arranged have their controls to fit as well.
        let (nav_w, detail_w) = if arranging { (nav_w.min(190.0), detail_w.min(220.0)) } else { (nav_w, detail_w) };
        if nav_w > 0.0 {
            self.draw_nav(canvas, Rect::new(body.x, body.y, nav_w, body.h));
        }
        let log = Rect::new(body.x + nav_w, body.y, (body.w - nav_w - detail_w).max(1.0), body.h);
        match arranging {
            true => self.draw_todo(canvas, log),
            false => self.draw_log(canvas, log),
        }
        if detail_w > 0.0 {
            self.draw_detail(canvas, Rect::new(log.x + log.w, body.y, detail_w, body.h));
            self.hits.push(Rect::new(log.x + log.w - 3.0, body.y, 7.0, body.h), Hit::HistorySash(1));
        }
        if nav_w > 0.0 {
            self.hits.push(Rect::new(log.x - 4.0, body.y, 7.0, body.h), Hit::HistorySash(0));
        }
    }

    /// Whose log is read, the search over it and how much of it there is.
    fn draw_log_tools(&mut self, canvas: &mut Canvas<'_>, tools: Rect) {
        let file = self.history_file();
        let scope = match self.history.scope {
            Scope::File if file.is_none() => Scope::Branch,
            scope => scope,
        };
        let file_label = match &file {
            Some(path) => {
                let name = file_name(path);
                let clipped: String = name.chars().take(18).collect();
                if clipped.len() < name.len() {
                    tr_with("File · {name}…", &[("name", &clipped)])
                } else {
                    tr_with("File · {name}", &[("name", &name)])
                }
            }
            None => tr("File").to_owned(),
        };
        let mut x = tools.x;
        let choices = [(tr("Branch").to_owned(), Scope::Branch), (tr("All").to_owned(), Scope::All), (file_label, Scope::File)];
        for (label, one) in choices {
            let (active, hit) = (scope == one, HistoryHit::Scope(one));
            let wide = canvas.text_width(UI_SIZE, &label) + 20.0;
            let spot = Rect::new(x, tools.y + 3.0, wide, tools.h - 6.0);
            let variant = if active { loog_ui::forms::Variant::Secondary } else { loog_ui::forms::Variant::Ghost };
            // There is no file to follow until one is open.
            if file.is_some() || one != Scope::File {
                self.control(canvas, spot, &label, variant, Hit::History(hit));
            } else {
                canvas.text(spot.x + 10.0, text_top(spot, UI_SIZE), UI_SIZE, c().text_faint, &label);
            }
            x += wide + 2.0;
        }
        if let Some(branch) = self.history.revision.clone().filter(|_| scope == Scope::Branch) {
            let wide = canvas.text_width(UI_SIZE, &branch) + 34.0;
            let spot = Rect::new(x + 4.0, tools.y + 3.0, wide.min(180.0), tools.h - 6.0);
            self.control(canvas, spot, "", loog_ui::forms::Variant::Secondary, Hit::History(HistoryHit::Unnamed));
            canvas.text_fit(spot.x + 10.0, text_top(spot, UI_SIZE), spot.w - 32.0, UI_SIZE, c().text, &branch);
            icons::draw(canvas, icondata::VsClose, spot.x + spot.w - 12.0, spot.y + spot.h * 0.5, 11.0, c().text_dim);
            x += spot.w + 6.0;
        }
        let count = match (self.history.loading, self.history.more) {
            (true, _) => tr("Loading…").into(),
            (false, more) => tr_with("{count} commits", &[("count", &format!("{}{}", self.history.commits.len(), if more { "+" } else { "" }))]),
        };
        // Content, refresh and the two side switches keep their places; the
        // search has the rest, and the count only what it can spare.
        let content_w = canvas.text_width(UI_SIZE, tr("Content")) + 16.0;
        let count_w = canvas.text_width(12.0, &count) + 12.0;
        let free = tools.x + tools.w - x - 6.0 - 4.0 - content_w - 2.0 - 22.0 - 56.0;
        let counted = free - count_w >= 150.0;
        let wide = if counted { free - count_w } else { free };
        let filter = Rect::new(x + 6.0, tools.y + 2.0, wide.clamp(80.0, 240.0), tools.h - 4.0);
        let focused = self.focus == Focus::LogFilter;
        let hint = match self.history.by_content {
            true => tr("Text added or removed, then Enter"),
            false => tr("Message, author or hash"),
        };
        panels::draw_field(canvas, &mut self.controls.ui, &self.history.filter, filter, hint, focused);
        self.hits.push(filter, Hit::History(HistoryHit::Filter));
        let content = Rect::new(filter.x + filter.w + 4.0, tools.y + 3.0, canvas.text_width(UI_SIZE, tr("Content")) + 16.0, tools.h - 6.0);
        let variant = if self.history.by_content { loog_ui::forms::Variant::Secondary } else { loog_ui::forms::Variant::Ghost };
        self.control(canvas, content, tr("Content"), variant, Hit::History(HistoryHit::ByContent));
        self.draw_side_switches(canvas, tools);
        let again = Rect::new(content.x + content.w + 2.0, tools.y + 3.0, 22.0, tools.h - 6.0);
        let id = loog_ui::core::id("log refresh");
        loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, again, tr("Refresh"), false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsRefresh, x, y, 14.0, ink.fade(0.75));
        });
        self.hits.push(again, Hit::History(HistoryHit::Refresh));
        if counted {
            canvas.text(again.x + 30.0, text_top(tools, 12.0), 12.0, c().text_dim, &count);
        }
    }

    /// The buttons that put the refs and the detail away, at the right end.
    fn draw_side_switches(&mut self, canvas: &mut Canvas<'_>, tools: Rect) {
        for (at, right, icon, name) in [
            (1.0, false, icondata::VsLayoutSidebarLeft, tr("Branches, tags and stashes")),
            (0.0, true, icondata::VsLayoutSidebarRight, tr("Commit details")),
        ] {
            let spot = Rect::new(tools.x + tools.w - 22.0 - at * 24.0, tools.y + 3.0, 22.0, tools.h - 6.0);
            let shown = !(if right { self.history.detail_off } else { self.history.nav_off });
            let id = loog_ui::core::id(&format!("log side {right}"));
            loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, spot, name, shown, |canvas, x, y, ink| {
                icons::draw(canvas, icon, x, y, 14.0, ink.fade(if shown { 1.0 } else { 0.5 }));
            });
            self.hits.push(spot, Hit::History(HistoryHit::Side(right)));
        }
    }

    fn draw_log(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::History(HistoryHit::LogArea));
        if let Some(error) = &self.history.error {
            canvas.text_fit(area.x + 12.0, area.y + 6.0, area.w - 24.0, UI_SIZE, c().error, error);
            return;
        }
        // What is searched for in the changes is not matched against the rows.
        let needle = match self.history.by_content {
            true => String::new(),
            false => self.history.filter.text().trim().to_lowercase(),
        };
        let shown: Vec<usize> = (0..self.history.commits.len())
            .filter(|&i| {
                let commit = &self.history.commits[i];
                needle.is_empty()
                    || commit.subject.to_lowercase().contains(&needle)
                    || commit.author.to_lowercase().contains(&needle)
                    || commit.oid.starts_with(&needle)
            })
            .collect();
        // Lanes mean nothing once commits are left out.
        let graph_w = if needle.is_empty() {
            self.history.lanes.min(LANES) as f32 * LANE + 12.0
        } else {
            12.0
        };
        self.history.tall = shown.len() as f32 * LINE;
        let wide = area.w >= COLUMNS_MIN_W;
        let area = if wide {
            let head = Rect::new(area.x, area.y, area.w, 22.0);
            let author = head.x + head.w - 12.0 - TIME_W - 12.0 - AUTHOR_W;
            for (x, label) in [(head.x + 28.0, tr("Message")), (author, tr("Author")), (head.x + head.w - 12.0 - TIME_W, tr("Time"))] {
                canvas.text(x, text_top(head, 11.0), 11.0, c().text_faint, label);
            }
            loog_ui::display::rule(canvas, Rect::new(head.x, head.y + head.h - 1.0, head.w, 1.0), c().border);
            Rect::new(area.x, area.y + head.h, area.w, (area.h - head.h).max(0.0))
        } else {
            area
        };
        let o = loog_ui::display::List {
            area,
            rows: loog_ui::display::Heights::Even(shown.len(), LINE),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: true,
        };
        let (commits, lanes) = (&self.history.commits, &self.history.rows);
        let (incoming, outgoing) = (&self.history.incoming, &self.history.outgoing);
        let selected = &self.history.selected;
        let hit = |index| Hit::History(HistoryHit::Commit(index));
        let chosen = |index: usize| selected.as_ref() == Some(&commits[index].oid);
        let mark = |at: usize| {
            let index = shown[at];
            if chosen(index) {
                Some(Mark::Selected)
            } else {
                None
            }
        };
        let mut scroll = self.history.scroll;
        let places = virtual_list(canvas, &mut self.controls.ui, loog_ui::core::id("history-1"), o, &mut scroll, mark, |canvas, ui, place| {
            let (index, r) = (shown[place.index], place.at);
            let (commit, row, selected) = (&commits[index], lanes.get(index), chosen(index));
            let x = |lane: usize| r.x + 12.0 + lane.min(LANES - 1) as f32 * LANE;
            let middle = r.y + LINE * 0.5;
            if let Some(row) = row.filter(|_| needle.is_empty()) {
                for track in &row.passing {
                    canvas.line(x(track.lane), r.y, x(track.lane), r.y + LINE, 1.5, lane_color(track.color));
                }
                let node = x(row.node.lane);
                if row.from_child {
                    canvas.line(node, r.y, node, middle, 1.5, lane_color(row.node.color));
                }
                for edge in &row.edges {
                    canvas.line(x(edge.from), middle, x(edge.to), r.y + LINE, 1.5, lane_color(edge.color));
                }
                canvas.circle(node, middle, 3.5, lane_color(row.node.color));
            }
            let y = text_top(r, 12.0);
            let mut right = r.x + r.w - 10.0;
            if wide {
                let time = r.x + r.w - 12.0 - TIME_W;
                canvas.text_fit(time, text_top(r, 11.0), TIME_W, 11.0, c().text_faint, &relative_time(commit.timestamp));
                canvas.text_fit(time - 12.0 - AUTHOR_W, y, AUTHOR_W, 12.0, c().text_muted, &commit.author);
                right = time - 12.0 - AUTHOR_W - 12.0;
            }
            // Which side of the upstream the commit is on.
            let on = |side: &[String]| side.iter().any(|hash| commit.oid.starts_with(hash.as_str()));
            let coming = on(incoming);
            let way = if coming {
                Some((icondata::VsArrowDown, tr("incoming"), c().warning))
            } else if on(outgoing) {
                Some((icondata::VsArrowUp, tr("outgoing"), Color::rgb(0x34d399)))
            } else {
                None
            };
            // A narrow log has only the arrow, so that the refs keep their room.
            if let Some((icon, words, color)) = way {
                if wide {
                    right -= canvas.text_width(11.0, words) + 16.0;
                    canvas.text(right + 14.0, text_top(r, 11.0), 11.0, color, words);
                } else {
                    right -= 14.0;
                }
                icons::draw(canvas, icon, right + 6.0, middle, 11.0, color);
                right -= 6.0;
            }
            for decoration in &commit.decorations {
                let Some((icon, name, color)) = decoration_of(decoration) else { continue };
                let tag = Badge { lead: true, small: true, tint: Some(color), most: Some(162.0), ..Default::default() };
                let wide = badge_width(canvas, name, tag);
                if right - wide < r.x + graph_w + 120.0 {
                    break;
                }
                let place = loog_ui::core::id(&format!("ref {} {name}", commit.subject));
                badge(canvas, ui, place, right - wide, r.y + (LINE - 16.0) * 0.5, name, tag);
                icons::draw(canvas, icon, right - wide + 12.0, middle, 11.0, color);
                right -= wide + 4.0;
            }
            let left = r.x + graph_w;
            // What is not here yet reads fainter.
            let color = if selected { c().text_bright } else if coming { c().text_dim } else { c().text_soft };
            canvas.text_fit(left, y, (right - left - 8.0).max(1.0), 12.0, color, &commit.subject);
        });
        if std::mem::replace(&mut self.history.scroll, scroll) != scroll {
            self.read_on();
        }
        let list = loog_ui::core::id("history-1");
        let rows: Vec<(u64, Rect, usize)> = places
            .iter()
            .map(|place| (loog_ui::core::part(list, place.index), place.at, shown[place.index]))
            .collect();
        for place in places {
            self.hits.push(place.seen, hit(shown[place.index]));
        }
        for (target, at, index) in rows {
            let commit = &self.history.commits[index];
            let refs: Vec<&str> = commit.decorations.iter().filter_map(|value| decoration_of(value).map(|found| found.1)).collect();
            let mut foot: String = commit.oid.chars().take(8).collect();
            if !refs.is_empty() {
                foot = format!("{foot}  {}", refs.join(", "));
            }
            let key = CardKey::Commit(commit.oid.clone());
            let anchor = Rect::new(at.x, at.y, at.w.min(240.0), at.h);
            self.history_card(canvas, target, anchor, Side::Top, key, &foot);
        }
    }

    pub(super) fn history_click(&mut self, hit: HistoryHit, clicks: u8) {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        match hit {
            HistoryHit::Filter => self.focus = Focus::LogFilter,
            HistoryHit::Refresh => {
                self.git.refresh();
                self.history.forget();
            }
            HistoryHit::Ref(index) => {
                let Some(one) = self.history.refs.get(index).cloned() else { return };
                // A stash shows what it holds; the log stays where it is.
                if one.kind == RefKind::Stash {
                    self.history.pick(root, one.revision, self.waker.clone());
                    return;
                }
                let branch = matches!(one.kind, RefKind::Branch | RefKind::Remote);
                if clicks >= 2 && branch {
                    if !one.current {
                        self.switch_branch(one.name, one.kind == RefKind::Remote);
                    }
                    return;
                }
                if self.history.picked_stash().is_some() {
                    self.history.selected = None;
                }
                // The branch checked out is HEAD, which needs no scope.
                let revision = (!one.current).then_some(one.revision);
                if self.history.revision != revision {
                    self.history.revision = revision;
                    self.history.scroll = 0.0;
                    self.history.load(root, 0, self.waker.clone());
                }
            }
            HistoryHit::Scope(scope) => {
                self.history.scope = scope;
                self.history.scroll = 0.0;
            }
            HistoryHit::Unnamed => self.history.show_branch(None),
            HistoryHit::ByContent => {
                self.history.by_content = !self.history.by_content;
                self.focus = Focus::LogFilter;
                if self.history.by_content {
                    self.history.search_content();
                } else if self.history.searched.take().is_some() {
                    self.history.forget();
                }
            }
            HistoryHit::Side(true) => self.history.detail_off = !self.history.detail_off,
            HistoryHit::Side(false) => self.history.nav_off = !self.history.nav_off,
            HistoryHit::Undo(id) => self.git_act(super::git_panel::GitAct::UndoOperation(id)),
            HistoryHit::View(view) => {
                self.history.nav_view = view;
                self.history.nav_scroll = 0.0;
            }
            HistoryHit::NavFolder(key) => {
                let rows = super::history_nav::nav_rows(&self.history.refs, self.history.nav_view, &self.history.folded, None);
                let found = rows.into_iter().find_map(|row| match row {
                    super::history_nav::NavRow::Folder { key: name, .. } if key_of(&name) == key => Some(name),
                    _ => None,
                });
                if let Some(name) = found {
                    if !self.history.folded.remove(&name) {
                        self.history.folded.insert(name);
                    }
                }
            }
            HistoryHit::Worktree(index) => {
                let (x, y) = self.pointer;
                self.ref_menu(x, y, index);
            }
            hit @ (HistoryHit::CopyHash
            | HistoryHit::OpenChanges
            | HistoryHit::BranchFrom
            | HistoryHit::Revert
            | HistoryHit::CherryPick
            | HistoryHit::More
            | HistoryHit::ApplyStash(_)
            | HistoryHit::DropStash
            | HistoryHit::Layout
            | HistoryHit::FileFolder(_)) => self.detail_click(hit),
            HistoryHit::Commit(index) => {
                let Some(oid) = self.history.commits.get(index).map(|c| c.oid.clone()) else { return };
                self.history.pick(root, oid, self.waker.clone());
            }
            HistoryHit::File(index) => {
                let Some(Ok((_, files))) = &self.history.detail else { return };
                let (Some((_, path)), Some(oid)) = (files.get(index), self.history.selected.clone()) else { return };
                let request = DiffRequest { repository_root: root, path: PathBuf::new(), target: DiffTarget::Commit };
                let path = path.clone();
                let oid = if self.history.apart.contains(&path) { new_files_of(&oid) } else { oid };
                self.open_diff(request, Some(oid), Some(path), None);
            }
            HistoryHit::New(RefKind::Branch | RefKind::Remote) => self.prompt_name(super::files::Naming::Branch),
            HistoryHit::New(RefKind::Tag) => {
                // On the commit picked, or on the current one.
                let target = self.history.selected.clone().filter(|_| self.history.picked_stash().is_none());
                self.prompt_name(super::files::Naming::Tag(target));
            }
            HistoryHit::New(RefKind::Stash) => self.git_act(super::git_panel::GitAct::StashAll),
            HistoryHit::NavArea | HistoryHit::LogArea | HistoryHit::DetailArea | HistoryHit::Summary => {}
        }
    }

    pub(super) fn history_wheel(&mut self, hit: HistoryHit, down: f32) -> bool {
        if hit == HistoryHit::Summary {
            // Bounded when it is next drawn.
            self.history.summary_scroll = (self.history.summary_scroll + down * LINE * 3.0).max(0.0);
            return true;
        }
        let (scroll, tall) = match hit {
            HistoryHit::NavArea
            | HistoryHit::Ref(_)
            | HistoryHit::NavFolder(_)
            | HistoryHit::Worktree(_)
            | HistoryHit::View(_)
            | HistoryHit::New(_) => (&mut self.history.nav_scroll, self.history.nav_tall),
            HistoryHit::LogArea | HistoryHit::Commit(_) => (&mut self.history.scroll, self.history.tall),
            HistoryHit::DetailArea | HistoryHit::File(_) | HistoryHit::FileFolder(_) | HistoryHit::Layout => {
                (&mut self.history.detail_scroll, self.history.detail_tall)
            }
            _ => return false,
        };
        let next = (*scroll + down * LINE * 3.0).clamp(0.0, (tall - LINE).max(0.0));
        let moved = std::mem::replace(scroll, next) != next;
        if matches!(hit, HistoryHit::LogArea | HistoryHit::Commit(_)) {
            self.read_on();
        }
        moved
    }

    /// The next page is read as the end comes into view.
    pub(super) fn drag_history_sash(&mut self, which: u8, x: f32, y: f32) -> bool {
        let body = self.history.body;
        match which {
            0 => self.history.nav_width = Some((x - body.x).clamp(148.0, 390.0)),
            1 => self.history.detail_width = Some((body.x + body.w - x).clamp(180.0, 480.0)),
            _ => self.history.summary_h = Some((body.y + body.h - y).max(0.0)),
        }
        true
    }

    /// The file in front, when it is one of the repository's.
    fn history_file(&self) -> Option<PathBuf> {
        let root = &self.git.repository()?.worktree_root;
        let path = self.workspace.active_path()?;
        (path != root.as_path() && path.starts_with(root)).then(|| path.to_path_buf())
    }

    pub(super) fn in_worktree(&self, branch: &str) -> bool {
        let Some(repository) = self.git.repository() else { return false };
        repository.worktrees.iter().any(|w| {
            w.path != repository.worktree_root
                && w.branch.as_deref().is_some_and(|held| held.trim_start_matches("refs/heads/") == branch)
        })
    }

    fn read_on(&mut self) {
        if self.history.scroll + 600.0 < self.history.tall || !self.history.more || self.history.loading {
            return;
        }
        if let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) {
            self.history.load(root, self.history.commits.len(), self.waker.clone());
        }
    }
}
