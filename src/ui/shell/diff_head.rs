//! What stands between a diff's bar and its files: for a comparison the
//! commits only one side has, for a commit what it says and what can be done
//! with it, and the way back to an operation that is being looked into.

use std::path::PathBuf;

use loog_render::Rect;
use loog_ui::forms::Variant;

use super::compare::ends;
use super::controls::link;
use super::files::Naming;
use super::git_panel::GitAct;
use super::history::relative_time;
use super::*;
use super::super::kit::text_top;
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::git;

/// One line of a list of commits.
const ROW: f32 = 18.0;
/// A head of one line.
const ONE: f32 = 30.0;
/// The most commits listed of a side.
const LISTED: usize = 50;
/// The most heads kept.
const KEPT: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HeadAct {
    Area,
    CompareWork,
    BranchFrom,
    CopyLink,
    /// Back to the preview this diff was opened from.
    Back,
    /// A listed commit, by its place in all the lists.
    Show(usize),
}

#[derive(Clone)]
enum Kind {
    Commit { oid: String, subject: String, who: String },
    /// Each side's name, and the hash and subject of the commits only it has.
    Sides(Vec<(String, Vec<(String, String)>)>),
}

pub(super) struct DiffHead {
    /// The repository, the revision and where HEAD was when it was read.
    key: (PathBuf, String, Option<String>),
    kind: Kind,
    scroll: f32,
}

impl DiffHead {
    /// How far its lists reach.
    fn tall(&self) -> f32 {
        match &self.kind {
            Kind::Commit { .. } => 0.0,
            Kind::Sides(sides) => {
                6.0 + sides.iter().map(|(_, commits)| (commits.len().max(1) + 1) as f32 * ROW + 6.0).sum::<f32>()
            }
        }
    }
}

impl Shell {
    /// The repository and revision of the pane's diff, when it is a tab of
    /// every file a revision changes.
    fn revision_of(&self, pane: PaneId) -> Option<(PathBuf, String)> {
        let view = self.workspace.pane(pane)?.active()?;
        let document = self.workspace.diff_tab(view)?;
        document.sections.as_ref()?;
        Some((document.repository_root.clone(), document.revision.clone()?))
    }

    fn head_at(&self, pane: PaneId) -> Option<usize> {
        let (root, revision) = self.revision_of(pane)?;
        self.diff_heads.iter().position(|head| head.key.0 == root && head.key.1 == revision)
    }

    /// Reads the head of the pane's diff, unless it is read and still true.
    pub(super) fn read_diff_head(&mut self, pane: PaneId) {
        let Some((root, revision)) = self.revision_of(pane) else { return };
        let moved = self.git.repository().filter(|r| r.worktree_root == root).and_then(|r| r.head_oid.clone());
        let at = self.head_at(pane);
        if at.is_some_and(|at| self.diff_heads[at].key.2 == moved) {
            return;
        }
        let Ok(service) = git::service() else { return };
        let backend = service.backend();
        // What cannot be read is left out; the files still show.
        let kind = match ends(&revision) {
            Some(ends) => Kind::Sides(
                ends.apart()
                    .into_iter()
                    .map(|(name, range)| {
                        let mut commits = backend.commits_in(&root, &range).unwrap_or_default();
                        commits.truncate(LISTED);
                        (name, commits)
                    })
                    .collect(),
            ),
            None => {
                let commit = backend.history(&root, Some(&revision), None, 0, 1).ok().and_then(|c| c.into_iter().next());
                let Some(commit) = commit else { return };
                let who = format!("{}, {}", commit.author, relative_time(commit.timestamp));
                Kind::Commit { oid: commit.oid, subject: commit.subject, who }
            }
        };
        if let Some(at) = at {
            self.diff_heads.remove(at);
        }
        self.diff_heads.truncate(KEPT - 1);
        self.diff_heads.insert(0, DiffHead { key: (root, revision, moved), kind, scroll: 0.0 });
    }

    /// What the bar says of a commit shown: who made it, and when.
    pub(super) fn commit_byline(&self, pane: PaneId) -> Option<String> {
        match &self.diff_heads[self.head_at(pane)?].kind {
            Kind::Commit { who, .. } => Some(who.clone()),
            Kind::Sides(_) => None,
        }
    }

    /// The room the head takes of a pane `area` tall.
    pub(super) fn diff_head_height(&self, pane: PaneId, area: f32) -> f32 {
        let Some(at) = self.head_at(pane) else { return 0.0 };
        let head = &self.diff_heads[at];
        match head.kind {
            Kind::Commit { .. } => ONE,
            Kind::Sides(_) => {
                let back = if self.way_back(&head.key.1).is_some() { ONE } else { 0.0 };
                // The files keep most of the pane.
                (head.tall() + back).min((area * 0.4).max(ONE * 2.0)).floor()
            }
        }
    }

    pub(super) fn draw_diff_head(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) {
        let Some(at) = self.head_at(pane) else { return };
        let (kind, revision) = (self.diff_heads[at].kind.clone(), self.diff_heads[at].key.1.clone());
        let back = self.way_back(&revision);
        canvas.fill(area, c().sidebar);
        loog_ui::display::rule(canvas, Rect::new(area.x, area.y + area.h - 1.0, area.w, 1.0), c().border);
        self.hits.push(area, Hit::DiffHead(pane, HeadAct::Area));
        let line = Rect::new(area.x, area.y, area.w, ONE.min(area.h));
        let mut right = area.x + area.w - 10.0;
        if let Some(label) = &back {
            let wide = canvas.text_width(UI_SIZE, label) + 20.0;
            right -= wide;
            let spot = Rect::new(right, line.y + 4.0, wide, 22.0);
            self.control(canvas, spot, label, Variant::Secondary, Hit::DiffHead(pane, HeadAct::Back));
            right -= 12.0;
        }
        match kind {
            Kind::Commit { subject, .. } => {
                for (words, act) in [
                    (tr("Copy Link"), HeadAct::CopyLink),
                    (tr("Branch from Here"), HeadAct::BranchFrom),
                    (tr("Compare with Working Tree"), HeadAct::CompareWork),
                ] {
                    let wide = canvas.text_width(12.0, words);
                    // The subject keeps what it takes to be read.
                    if right - wide < area.x + 160.0 {
                        break;
                    }
                    right -= wide;
                    let spot = Rect::new(right, line.y + 5.0, wide, 20.0);
                    self.styled_control(canvas, spot, words, link(), Hit::DiffHead(pane, act));
                    right -= 14.0;
                }
                let room = (right - area.x - 12.0).max(0.0);
                canvas.text_fit(area.x + 12.0, text_top(line, UI_SIZE), room, UI_SIZE, c().text_bright, &subject);
            }
            Kind::Sides(sides) => {
                let top = if back.is_some() { ONE } else { 0.0 };
                let list = Rect::new(area.x, area.y + top, area.w, (area.h - top - 1.0).max(0.0));
                let scroll = self.diff_heads[at].scroll.clamp(0.0, (self.diff_heads[at].tall() - list.h).max(0.0));
                self.diff_heads[at].scroll = scroll;
                let mut seen = Vec::new();
                canvas.clip(list, |canvas| {
                    let mut y = list.y + 6.0 - scroll;
                    let mut listed = 0;
                    for (name, commits) in &sides {
                        let heading = Rect::new(list.x, y, list.w, ROW);
                        let words = tr_with("Only in {name}", &[("name", name)]);
                        canvas.text(list.x + 20.0, text_top(heading, 12.0), 12.0, c().text_dim, &words);
                        y += ROW;
                        if commits.is_empty() {
                            let none = Rect::new(list.x, y, list.w, ROW);
                            canvas.text(list.x + 20.0, text_top(none, 12.0), 12.0, c().text_faint, tr("No commits"));
                            y += ROW;
                        }
                        for (hash, subject) in commits {
                            let r = Rect::new(list.x, y, list.w, ROW);
                            canvas.text(list.x + 20.0, text_top(r, 11.0), 11.0, c().text_faint, hash);
                            let from = list.x + 28.0 + canvas.text_width(11.0, hash).max(52.0);
                            canvas.text_fit(from, text_top(r, 12.0), (list.x + list.w - from - 12.0).max(0.0), 12.0, c().text_soft, subject);
                            if r.y >= list.y && r.y + r.h <= list.y + list.h {
                                seen.push((r, listed));
                            }
                            listed += 1;
                            y += ROW;
                        }
                        y += 6.0;
                    }
                });
                for (spot, nth) in seen {
                    self.hits.push(spot, Hit::DiffHead(pane, HeadAct::Show(nth)));
                }
            }
        }
    }

    pub(super) fn press_diff_head(&mut self, pane: PaneId, act: HeadAct) {
        self.workspace.core.activate_pane(pane);
        let Some(at) = self.head_at(pane) else { return };
        let head = &self.diff_heads[at];
        let (root, kind) = (head.key.0.clone(), head.kind.clone());
        // What the head offers acts on the diff's own repository.
        if act != HeadAct::Area {
            self.choose_repository(&root);
        }
        match (act, kind) {
            (HeadAct::Back, _) => self.git_act(GitAct::PreviewBack),
            (HeadAct::CompareWork, Kind::Commit { oid, .. }) => self.git_act(GitAct::Compare(format!("{oid}.."))),
            (HeadAct::BranchFrom, Kind::Commit { oid, .. }) => self.prompt_name(Naming::BranchAt(oid)),
            (HeadAct::CopyLink, Kind::Commit { oid, .. }) => {
                self.copied = Some(crate::features::deeplink::commit_url(&root, &oid));
            }
            (HeadAct::Show(nth), Kind::Sides(sides)) => {
                let commit = sides.into_iter().flat_map(|(_, commits)| commits).nth(nth);
                if let Some((hash, _)) = commit {
                    self.git_act(GitAct::ShowCommit(hash));
                }
            }
            _ => {}
        }
    }

    pub(super) fn scroll_diff_head(&mut self, pane: PaneId, down: f32) -> bool {
        let Some(at) = self.head_at(pane) else { return false };
        let head = &mut self.diff_heads[at];
        let next = (head.scroll + down * ROW * 3.0).clamp(0.0, head.tall());
        std::mem::replace(&mut head.scroll, next) != next
    }
}
