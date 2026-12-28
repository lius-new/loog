//! The commit history in the panel: the refs at the left, the log with its
//! graph, and the commit picked at the right.

use loog_ui::display::{badge, badge_width, Badge};
use crate::features::git::{DiffRequest, DiffTarget};
use std::path::PathBuf;
use super::controls::mark_row;
use loog_ui::display::virtual_list;
use loog_ui::kit::Mark;
use crate::features::localization::{tr, tr_with};
use super::super::icons;
use super::super::kit::{text_top, Field};
use super::history_graph as graph;
use super::*;
use crate::features::git::{ChangeKind, CommitDetails, CommitSummary, HeadState};
use crate::infrastructure::git;
use loog_render::Font;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Commits read at a time.
const PAGE: usize = 100;
const LINE: f32 = 20.0;
const NAV_W: f32 = 200.0;
const DETAIL_W: f32 = 300.0;
const LANE: f32 = 12.0;
/// Lanes further out than this share the last one.
const LANES: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HistoryHit {
    Refresh,
    Filter,
    NavArea,
    /// A ref, whose log is then shown.
    Ref(usize),
    LogArea,
    Commit(usize),
    DetailArea,
    File(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefKind {
    Branch,
    Remote,
    Tag,
    Stash,
}

#[derive(Clone)]
struct Ref {
    kind: RefKind,
    name: String,
    /// What `git log` is asked for.
    revision: String,
    current: bool,
}

struct Page {
    skip: usize,
    commits: Result<Vec<CommitSummary>, String>,
    /// Sent with the first page.
    refs: Option<Vec<Ref>>,
}

type Detail = Result<(CommitDetails, Vec<(ChangeKind, PathBuf)>), String>;

#[derive(Default)]
struct Inbox {
    page: Option<(u64, Page)>,
    detail: Option<(String, Detail)>,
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
    rows: Vec<graph::Row>,
    lanes: usize,
    refs: Vec<Ref>,
    /// The ref whose log is shown; `None` for HEAD's.
    revision: Option<String>,
    pub(crate) filter: Field,
    /// The commit picked, and what has been read of it.
    selected: Option<String>,
    detail: Option<Detail>,
    error: Option<String>,
    scroll: f32,
    tall: f32,
    nav_scroll: f32,
    nav_tall: f32,
    detail_scroll: f32,
    detail_tall: f32,
}

impl History {
    pub(crate) fn forget(&mut self) {
        self.key = None;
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
            }
        }
    }

    fn load(&mut self, root: PathBuf, skip: usize, waker: Option<Waker>) {
        self.read += 1;
        self.loading = true;
        let (read, revision, inbox) = (self.read, self.revision.clone(), self.inbox.clone());
        let work = move || {
            let page = match git::service() {
                Ok(service) => {
                    let backend = service.backend();
                    let commits = backend
                        .history(&root, revision.as_deref(), None, skip, PAGE)
                        .map_err(|error| error.user_message());
                    let refs = (skip == 0).then(|| refs_of(backend, &root));
                    Page { skip, commits, refs }
                }
                Err(error) => Page { skip, commits: Err(error.user_message()), refs: None },
            };
            inbox.lock().unwrap().page = Some((read, page));
            if let Some(waker) = waker {
                waker.wake();
            }
        };
        std::thread::spawn(work);
    }

    /// The first line of a commit's message, once it has been read.
    pub(super) fn subject(&self, oid: &str) -> Option<&str> {
        let picked = self.selected.as_deref() == Some(oid);
        let Some(Ok((details, _))) = self.detail.as_ref().filter(|_| picked) else { return None };
        details.message.lines().next()
    }

    fn pick(&mut self, root: PathBuf, oid: String, waker: Option<Waker>) {
        if self.selected.as_ref() == Some(&oid) {
            return;
        }
        self.selected = Some(oid.clone());
        self.detail = None;
        self.detail_scroll = 0.0;
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let detail = git::service()
                .and_then(|service| {
                    let backend = service.backend();
                    Ok((backend.commit_details(&root, &oid)?, backend.commit_files(&root, &oid)?))
                })
                .map_err(|error| error.user_message());
            inbox.lock().unwrap().detail = Some((oid, detail));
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
        });
    }
    refs.sort_by_key(|r| r.kind == RefKind::Remote);
    for tag in backend.tags(root).unwrap_or_default() {
        refs.push(Ref {
            kind: RefKind::Tag,
            revision: tag.name.clone(),
            name: tag.name,
            current: false,
        });
    }
    for stash in backend.stash_list(root).unwrap_or_default() {
        refs.push(Ref { kind: RefKind::Stash, revision: stash.oid, name: stash.message, current: false });
    }
    refs
}

/// How long ago, in the largest unit that fits.
fn ago(timestamp: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let past = (now - timestamp).max(0);
    for (unit, label) in [
        (31_536_000, "{count} years ago"),
        (2_592_000, "{count} months ago"),
        (86_400, "{count} days ago"),
        (3_600, "{count} hours ago"),
        (60, "{count} minutes ago"),
    ] {
        if past >= unit {
            return tr_with(label, &[("count", &(past / unit).to_string())]);
        }
    }
    tr("just now").into()
}

/// The badge of one of git's decorations: its icon, name and colour.
fn decoration_of(decoration: &str) -> Option<(icondata::Icon, &str, Color)> {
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
        let key = format!(
            "{root:?} {head} {} {} {} {}",
            repository.ahead,
            repository.behind,
            repository.files.len(),
            self.git.finished
        );
        self.history.take();
        if self.history.key.as_ref() != Some(&key) {
            self.history.key = Some(key);
            self.history.load(root.clone(), 0, self.waker.clone());
        }
        Some(root)
    }

    pub(super) fn draw_history(&mut self, canvas: &mut Canvas<'_>, tools: Rect, body: Rect) {
        if self.refresh_history().is_none() {
            canvas.text(body.x + 12.0, body.y + 6.0, UI_SIZE, c().text_dim, tr("There is no Git repository here"));
            return;
        }
        let filter = Rect::new(tools.x, tools.y + 2.0, 240.0_f32.min(tools.w - 120.0).max(80.0), tools.h - 4.0);
        let focused = self.focus == Focus::LogFilter;
        panels::draw_field(canvas, &mut self.controls.ui, &self.history.filter, filter, tr("Filter by message, author or hash"), focused);
        self.hits.push(filter, Hit::History(HistoryHit::Filter));
        let again = Rect::new(filter.x + filter.w + 4.0, tools.y + 3.0, 22.0, tools.h - 6.0);
        let hit = Hit::History(HistoryHit::Refresh);
        let id = loog_ui::core::id("log refresh");
        loog_ui::forms::icon_button(canvas, &mut self.controls.ui, id, again, tr("Refresh"), false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsRefresh, x, y, 14.0, ink.fade(0.75));
        });
        self.hits.push(again, hit);
        let count = match (self.history.loading, self.history.more) {
            (true, _) => tr("Loading…").into(),
            (false, more) => tr_with("{count} commits", &[("count", &format!("{}{}", self.history.commits.len(), if more { "+" } else { "" }))]),
        };
        canvas.text_fit(again.x + 30.0, text_top(tools, 12.0), tools.x + tools.w - again.x - 30.0, 12.0, c().text_dim, &count);

        let nav_w = if body.w > 620.0 { NAV_W } else { 0.0 };
        let detail_w = if self.history.selected.is_some() {
            DETAIL_W.min(body.w * 0.45)
        } else {
            0.0
        };
        if nav_w > 0.0 {
            self.draw_refs(canvas, Rect::new(body.x, body.y, nav_w, body.h));
        }
        let log = Rect::new(body.x + nav_w, body.y, (body.w - nav_w - detail_w).max(1.0), body.h);
        self.draw_log(canvas, log);
        if detail_w > 0.0 {
            self.draw_commit(canvas, Rect::new(log.x + log.w, body.y, detail_w, body.h));
        }
    }

    fn draw_refs(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::History(HistoryHit::NavArea));
        canvas.fill(Rect::new(area.x + area.w - 1.0, area.y, 1.0, area.h), c().border);
        // A heading for each kind that has any, then its refs.
        let mut rows: Vec<Result<usize, &str>> = Vec::new();
        for (kind, title) in [
            (RefKind::Branch, tr("Branches")),
            (RefKind::Remote, tr("Remote")),
            (RefKind::Tag, tr("Tags")),
            (RefKind::Stash, tr("Stashes")),
        ] {
            let of_kind: Vec<usize> =
                (0..self.history.refs.len()).filter(|&i| self.history.refs[i].kind == kind).collect();
            if !of_kind.is_empty() {
                rows.push(Err(title));
                rows.extend(of_kind.into_iter().map(Ok));
            }
        }
        self.history.nav_tall = rows.len() as f32 * LINE;
        let refs = &self.history.refs;
        let revision = &self.history.revision;
        let hit = |index| Hit::History(HistoryHit::Ref(index));
        let mark = |row: usize| {
            let &Ok(index) = &rows[row] else { return Some(Mark::Still) };
            if revision.as_ref() == Some(&refs[index].revision) {
                Some(Mark::Selected)
            } else {
                None
            }
        };
        let o = loog_ui::display::List {
            area: Rect::new(area.x, area.y, area.w - 1.0, area.h),
            rows: loog_ui::display::Heights::Even(rows.len(), LINE),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: true,
        };
        let mut scroll = self.history.nav_scroll;
        let shown = virtual_list(canvas, &mut self.controls.ui, loog_ui::core::id("history-0"), o, &mut scroll, mark, |canvas, _, row| {
            let r = row.at;
            let index = match rows[row.index] {
                Err(title) => {
                    canvas.text(r.x + 12.0, text_top(r, 11.0), 11.0, c().text_dim, title);
                    return;
                }
                Ok(index) => index,
            };
            let one = &refs[index];
            let icon = match one.kind {
                RefKind::Branch => icondata::VsSourceControl,
                RefKind::Remote => icondata::VsCloud,
                RefKind::Tag => icondata::VsTag,
                RefKind::Stash => icondata::VsArchive,
            };
            let color = if one.current { c().accent } else { c().text_muted };
            icons::draw(canvas, icon, r.x + 20.0, r.y + LINE * 0.5, 13.0, color);
            let text = if one.current { c().text_bright } else { c().text_soft };
            canvas.text_fit(r.x + 32.0, text_top(r, 12.0), r.w - 40.0, 12.0, text, &one.name);
        });
        self.history.nav_scroll = scroll;
        for row in shown {
            if let Ok(index) = rows[row.index] {
                self.hits.push(row.seen, hit(index));
            }
        }
    }

    fn draw_log(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::History(HistoryHit::LogArea));
        if let Some(error) = &self.history.error {
            canvas.text_fit(area.x + 12.0, area.y + 6.0, area.w - 24.0, UI_SIZE, c().error, error);
            return;
        }
        let needle = self.history.filter.text().trim().to_lowercase();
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
        let wide = area.w > 520.0;
        let o = loog_ui::display::List {
            area,
            rows: loog_ui::display::Heights::Even(shown.len(), LINE),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: true,
        };
        let (commits, lanes) = (&self.history.commits, &self.history.rows);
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
                let time = ago(commit.timestamp);
                let taken = canvas.text_width(11.0, &time);
                canvas.text(right - taken, text_top(r, 11.0), 11.0, c().text_faint, &time);
                right -= 80.0;
                canvas.text_fit(right - 90.0, y, 90.0, 12.0, c().text_muted, &commit.author);
                right -= 100.0;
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
            let color = if selected { c().text_bright } else { c().text_soft };
            canvas.text_fit(left, y, (right - left - 8.0).max(1.0), 12.0, color, &commit.subject);
        });
        if std::mem::replace(&mut self.history.scroll, scroll) != scroll {
            self.read_on();
        }
        for place in places {
            self.hits.push(place.seen, hit(shown[place.index]));
        }
    }

    fn draw_commit(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::History(HistoryHit::DetailArea));
        canvas.fill(Rect::new(area.x, area.y, 1.0, area.h), c().border);
        let width = area.w - 24.0;
        let (details, files) = match &self.history.detail {
            None => {
                canvas.text(area.x + 12.0, area.y + 6.0, 12.0, c().text_dim, tr("Reading…"));
                return;
            }
            Some(Err(error)) => {
                canvas.text_fit(area.x + 12.0, area.y + 6.0, width, 12.0, c().error, error);
                return;
            }
            Some(Ok(read)) => read,
        };
        let message: Vec<&str> = details.message.lines().collect();
        let tall = (message.len() + files.len() + 3) as f32 * LINE + 8.0;
        self.history.detail_tall = tall;
        self.history.detail_scroll = self.history.detail_scroll.min((tall - area.h).max(0.0));
        let oid = self.history.selected.clone().unwrap_or_default();
        let hits = &mut self.hits;
        let top = area.y + 4.0 - self.history.detail_scroll;
        canvas.clip(area, |canvas| {
            let mut y = top;
            let mut line = |canvas: &mut Canvas<'_>, color: Color, text: &str| {
                let r = Rect::new(area.x, y, area.w, LINE);
                canvas.text_fit(area.x + 12.0, text_top(r, 12.0), width, 12.0, color, text);
                y += LINE;
            };
            canvas.font(Font::MONO, |canvas| {
                line(canvas, c().accent, oid.get(..10).unwrap_or(&oid));
            });
            line(canvas, c().text_dim, &format!("{}  {}", details.author, details.date));
            for (index, text) in message.iter().enumerate() {
                line(canvas, if index == 0 { c().text_bright } else { c().text_muted }, text);
            }
            let changed = format!(
                "{}  +{}  -{}",
                tr_with("{count} files", &[("count", &details.files_changed.to_string())]),
                details.insertions,
                details.deletions
            );
            line(canvas, c().text_dim, &changed);
            for (index, (kind, path)) in files.iter().enumerate() {
                let r = Rect::new(area.x + 1.0, y + index as f32 * LINE, area.w - 1.0, LINE);
                let upper = r.y.max(area.y);
                let height = (r.y + r.h).min(area.y + area.h) - upper;
                if height <= 0.0 {
                    continue;
                }
                let hit = Hit::History(HistoryHit::File(index));
                mark_row(canvas, &mut self.controls.ui, r, None);
                let (letter, color) = match kind {
                    ChangeKind::Added | ChangeKind::Untracked => ("A", Color::rgb(0x4ade80)),
                    ChangeKind::Deleted => ("D", c().error),
                    ChangeKind::Renamed | ChangeKind::Copied => ("R", c().accent),
                    _ => ("M", c().warning),
                };
                let name = file_name(path);
                icons::file(canvas, &name, r.x + 18.0, r.y + LINE * 0.5, 14.0, c().text_muted);
                canvas.text_fit(r.x + 30.0, text_top(r, 12.0), r.w - 56.0, 12.0, color, &name);
                let taken = canvas.text_width(12.0, &name) + 8.0;
                if let Some(folder) = path.parent().filter(|_| r.w - 56.0 > taken) {
                    let folder = folder.display().to_string();
                    canvas.text_fit(r.x + 30.0 + taken, text_top(r, 11.0), r.w - 56.0 - taken, 11.0, c().text_faint, &folder);
                }
                canvas.text(r.x + r.w - 18.0, text_top(r, 11.0), 11.0, color, letter);
                hits.push(Rect::new(r.x, upper, r.w, height), hit);
            }
        });
        self.history.detail_scroll = self.controls.bar(canvas, "bar commit", area, tall, self.history.detail_scroll);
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
                // Twice on a branch checks it out; once shows its log, and once
                // more goes back to HEAD's.
                if clicks >= 2 && matches!(one.kind, RefKind::Branch | RefKind::Remote) {
                    self.history.revision = None;
                    if !one.current {
                        self.switch_branch(one.name, one.kind == RefKind::Remote);
                    }
                } else if self.history.revision.as_ref() == Some(&one.revision) {
                    self.history.revision = None;
                } else {
                    self.history.revision = Some(one.revision);
                }
                self.history.scroll = 0.0;
                self.history.load(root, 0, self.waker.clone());
            }
            HistoryHit::Commit(index) => {
                let Some(oid) = self.history.commits.get(index).map(|c| c.oid.clone()) else { return };
                self.history.pick(root, oid, self.waker.clone());
            }
            HistoryHit::File(index) => {
                let Some(Ok((_, files))) = &self.history.detail else { return };
                let (Some((_, path)), Some(oid)) = (files.get(index), self.history.selected.clone()) else { return };
                let request = DiffRequest { repository_root: root, path: PathBuf::new(), target: DiffTarget::Commit };
                let path = path.clone();
                self.open_diff(request, Some(oid), Some(path), None);
            }
            HistoryHit::NavArea | HistoryHit::LogArea | HistoryHit::DetailArea => {}
        }
    }

    pub(super) fn history_wheel(&mut self, hit: HistoryHit, down: f32) -> bool {
        let (scroll, tall) = match hit {
            HistoryHit::NavArea | HistoryHit::Ref(_) => (&mut self.history.nav_scroll, self.history.nav_tall),
            HistoryHit::LogArea | HistoryHit::Commit(_) => (&mut self.history.scroll, self.history.tall),
            HistoryHit::DetailArea | HistoryHit::File(_) => {
                (&mut self.history.detail_scroll, self.history.detail_tall)
            }
            HistoryHit::Refresh | HistoryHit::Filter => return false,
        };
        let next = (*scroll + down * LINE * 3.0).clamp(0.0, (tall - LINE).max(0.0));
        let moved = std::mem::replace(scroll, next) != next;
        if matches!(hit, HistoryHit::LogArea | HistoryHit::Commit(_)) {
            self.read_on();
        }
        moved
    }

    /// The next page is read as the end comes into view.
    fn read_on(&mut self) {
        if self.history.scroll + 600.0 < self.history.tall || !self.history.more || self.history.loading {
            return;
        }
        if let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) {
            self.history.load(root, self.history.commits.len(), self.waker.clone());
        }
    }
}
