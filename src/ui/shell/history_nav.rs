//! The refs beside the log: a rail choosing branches, tags or stashes, and the
//! list of the one chosen, branches in folders by the `/` in their names.

use std::collections::{BTreeMap, BTreeSet};

use loog_render::Rect;
use loog_ui::display::virtual_list;
use loog_ui::forms::icon_button;
use loog_ui::kit::{disclosure_of, Mark};

use super::history::{HistoryHit, Ref, RefKind};
use super::history_cards::CardKey;
use loog_ui::overlay::Side;
use super::*;
use super::super::icons;
use super::super::kit::text_top;
use crate::features::localization::tr;

pub(crate) const RAIL_W: f32 = 30.0;
const ROW_H: f32 = 22.0;
const HEADING_H: f32 = 24.0;
const INDENT: f32 = 12.0;
/// The folder of the remotes, which starts folded.
const REMOTE: &str = "g:remote";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum NavView {
    #[default]
    Branches,
    Tags,
    Stashes,
    /// What has been done here, each with a way back.
    Operations,
}

pub(crate) enum NavRow {
    Folder { key: String, name: String, depth: usize, open: bool, count: usize, holds: bool },
    Ref { index: usize, name: String, depth: usize },
    Empty(&'static str),
}

impl NavRow {
    fn depth(&self) -> usize {
        match self {
            Self::Folder { depth, .. } | Self::Ref { depth, .. } => *depth,
            Self::Empty(_) => 0,
        }
    }
}

#[derive(Default)]
struct Node {
    folders: BTreeMap<String, Node>,
    leaves: Vec<(String, usize)>,
    all: Vec<usize>,
}

impl Node {
    fn insert(&mut self, names: &[&str], index: usize) {
        self.all.push(index);
        match names {
            [] => {}
            [name] => self.leaves.push(((*name).to_owned(), index)),
            [first, rest @ ..] => self.folders.entry((*first).to_owned()).or_default().insert(rest, index),
        }
    }

    fn list(&self, path: &str, depth: usize, tree: &Tree<'_>, rows: &mut Vec<NavRow>) {
        for (name, child) in &self.folders {
            let key = format!("{path}/{name}");
            child.folder(key, name, depth, tree, rows);
        }
        let mut leaves = self.leaves.clone();
        leaves.sort();
        rows.extend(leaves.into_iter().map(|(name, index)| NavRow::Ref { index, name, depth }));
    }

    fn folder(&self, key: String, name: &str, depth: usize, tree: &Tree<'_>, rows: &mut Vec<NavRow>) {
        let open = tree.open(&key);
        let holds = !open && tree.selected.is_some_and(|at| self.all.contains(&at));
        rows.push(NavRow::Folder { key: key.clone(), name: name.to_owned(), depth, open, count: self.all.len(), holds });
        if open {
            self.list(&key, depth + 1, tree, rows);
        }
    }
}

struct Tree<'a> {
    /// The folders pressed, which are folded unless they start that way.
    toggled: &'a BTreeSet<String>,
    selected: Option<usize>,
}

impl Tree<'_> {
    fn open(&self, key: &str) -> bool {
        (key == REMOTE) == self.toggled.contains(key)
    }
}

pub(crate) fn nav_rows(refs: &[Ref], view: NavView, toggled: &BTreeSet<String>, selected: Option<usize>) -> Vec<NavRow> {
    let tree = Tree { toggled, selected };
    let mut rows = Vec::new();
    let of = |kind: RefKind| refs.iter().enumerate().filter(move |(_, r)| r.kind == kind);
    match view {
        NavView::Branches => {
            for (kind, key, title) in [(RefKind::Branch, "g:local", tr("Local")), (RefKind::Remote, REMOTE, tr("Remote"))] {
                let mut root = Node::default();
                // A remote's own HEAD repeats its default branch.
                for (index, branch) in of(kind).filter(|(_, r)| !r.name.ends_with("/HEAD")) {
                    root.insert(&branch.name.split('/').collect::<Vec<_>>(), index);
                }
                if !root.all.is_empty() {
                    root.folder(key.to_owned(), title, 0, &tree, &mut rows);
                }
            }
            if rows.is_empty() {
                rows.push(NavRow::Empty(tr("No branches yet.")));
            }
        }
        // These are not refs, and are listed by their own drawing.
        NavView::Operations => {}
        NavView::Tags | NavView::Stashes => {
            let (kind, empty) = if view == NavView::Tags {
                (RefKind::Tag, tr("No tags yet."))
            } else {
                (RefKind::Stash, tr("No stashes."))
            };
            rows.extend(of(kind).map(|(index, r)| NavRow::Ref { index, name: r.name.clone(), depth: 0 }));
            if rows.is_empty() {
                rows.push(NavRow::Empty(empty));
            }
        }
    }
    rows
}

impl Shell {
    pub(super) fn draw_nav(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.hits.push(area, Hit::History(HistoryHit::NavArea));
        loog_ui::display::rule(canvas, Rect::new(area.x + area.w - 1.0, area.y, 1.0, area.h), c().border);
        let view = self.history.nav_view;
        let rail = [
            (NavView::Branches, icondata::VsSourceControl, tr("Branches")),
            (NavView::Tags, icondata::VsTag, tr("Tags")),
            (NavView::Stashes, icondata::VsArchive, tr("Stashes")),
            (NavView::Operations, icondata::VsHistory, tr("Operations")),
        ];
        for (at, (nav, icon, name)) in rail.into_iter().enumerate() {
            let button = Rect::new(area.x + 3.0, area.y + 8.0 + at as f32 * 32.0, RAIL_W - 6.0, 24.0);
            let id = loog_ui::core::id(&format!("log rail {nav:?}"));
            icon_button(canvas, &mut self.controls.ui, id, button, name, view == nav, |canvas, x, y, ink| {
                let color = if view == nav { c().accent } else { ink.fade(0.75) };
                icons::draw(canvas, icon, x, y, 15.0, color);
            });
            self.hits.push(button, Hit::History(HistoryHit::View(nav)));
        }

        let list = Rect::new(area.x + RAIL_W, area.y, (area.w - RAIL_W - 1.0).max(0.0), area.h);
        let heading = Rect::new(list.x, list.y + 6.0, list.w, HEADING_H);
        if view == NavView::Operations {
            return self.draw_operations(canvas, list, heading);
        }
        let (title, label, create) = match view {
            NavView::Branches => (tr("BRANCHES"), tr("New Branch…"), RefKind::Branch),
            NavView::Tags => (tr("TAGS"), tr("New Tag at Selected Commit"), RefKind::Tag),
            NavView::Stashes => (tr("STASHES"), tr("Stash Changes"), RefKind::Stash),
            NavView::Operations => return,
        };
        canvas.text(heading.x + 14.0, text_top(heading, 11.0), 11.0, c().text_faint, title);
        let button = Rect::new(heading.x + heading.w - 26.0, heading.y + 2.0, 20.0, 20.0);
        let id = loog_ui::core::id(&format!("log new {create:?}"));
        icon_button(canvas, &mut self.controls.ui, id, button, label, false, |canvas, x, y, ink| {
            icons::draw(canvas, icondata::VsAdd, x, y, 13.0, ink.fade(0.75));
        });
        self.hits.push(button, Hit::History(HistoryHit::New(create)));

        let body = Rect::new(list.x, heading.y + heading.h, list.w, (list.y + list.h - heading.y - heading.h).max(0.0));
        let stash = self.history.picked_stash();
        // The branch whose log is shown, unless a stash is what is picked.
        let selected = match (&self.history.revision, stash) {
            (_, Some(at)) => Some(at),
            (Some(revision), None) => self.history.refs.iter().position(|r| r.revision == *revision && r.kind != RefKind::Stash),
            (None, None) => self.history.refs.iter().position(|r| r.current),
        };
        let rows = nav_rows(&self.history.refs, view, &self.history.folded, selected);
        self.history.nav_tall = rows.len() as f32 * ROW_H;
        let mut scroll = self.history.nav_scroll;
        let mark = |at: usize| match &rows[at] {
            NavRow::Ref { index, .. } if Some(*index) == selected => Some(Mark::Selected),
            NavRow::Ref { .. } | NavRow::Folder { .. } => None,
            NavRow::Empty(_) => Some(Mark::Still),
        };
        let o = loog_ui::display::List {
            area: body,
            rows: loog_ui::display::Heights::Even(rows.len(), ROW_H),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: true,
        };
        let worktrees: Vec<usize> = rows
            .iter()
            .filter_map(|row| match row {
                NavRow::Ref { index, .. } => Some(*index),
                _ => None,
            })
            .filter(|&index| self.history.refs[index].kind == RefKind::Branch && !self.history.refs[index].current)
            .filter(|&index| self.in_worktree(&self.history.refs[index].name))
            .collect();
        let covered = self.covered();
        let pointed = super::sticky::guides_pointed(&mut self.controls.ui, "log guides", body, covered);
        let current = rows
            .iter()
            .position(|row| matches!(row, NavRow::Ref { index, .. } if Some(*index) == selected))
            .map(|at| (at, false));
        let guides = super::sticky::Guides::new(pointed, rows.len(), |at| rows[at].depth(), current, |folder| folder);
        let refs = &self.history.refs;
        let draw = |canvas: &mut Canvas<'_>, ui: &mut loog_ui::core::Ui, at: usize, r: Rect| {
            let row = &rows[at];
            let left = r.x + row.depth() as f32 * INDENT;
            loog_ui::thread::guides(canvas, r, row.depth(), INDENT, |level| guides.color(at, level));
            let middle = r.y + r.h * 0.5;
            match row {
                NavRow::Empty(words) => {
                    canvas.text(r.x + 14.0, text_top(r, 12.0), 12.0, c().text_faint, words);
                }
                NavRow::Folder { key, name, open, count, holds, .. } => {
                    let arrow = Rect::new(left + 6.0, middle - 8.0, 16.0, 16.0);
                    let id = loog_ui::core::id(&format!("log folder {key}"));
                    disclosure_of(canvas, ui, id, arrow, 12.0, c().text_faint, *open);
                    let color = if *holds { c().accent } else { c().text_muted };
                    let label = format!("{name}  {count}");
                    canvas.text_fit(left + 24.0, text_top(r, 12.0), r.x + r.w - left - 30.0, 12.0, color, &label);
                }
                NavRow::Ref { index, name, .. } => {
                    let one = &refs[*index];
                    let icon = match one.kind {
                        RefKind::Branch => icondata::VsSourceControl,
                        RefKind::Remote => icondata::VsCloud,
                        RefKind::Tag => icondata::VsTag,
                        RefKind::Stash => icondata::VsArchive,
                    };
                    let color = if Some(*index) == selected { c().accent } else { c().text_muted };
                    icons::draw(canvas, icon, left + 14.0, middle, 13.0, color);
                    let ink = if one.current { c().text_bright } else { c().text_soft };
                    // How far the branch is from its upstream, from the right.
                    let mut end = r.x + r.w - if worktrees.contains(index) { 24.0 } else { 6.0 };
                    for (count, icon, color) in [
                        (one.behind, icondata::VsArrowDown, c().warning),
                        (one.ahead, icondata::VsArrowUp, c().text_dim),
                    ] {
                        if count == 0 {
                            continue;
                        }
                        let text = count.to_string();
                        end -= canvas.text_width(11.0, &text);
                        canvas.text(end, text_top(r, 11.0), 11.0, color, &text);
                        end -= 7.0;
                        icons::draw(canvas, icon, end, middle, 11.0, color);
                        end -= 12.0;
                    }
                    canvas.text_fit(left + 24.0, text_top(r, 12.0), (end - left - 28.0).max(0.0), 12.0, ink, name);
                }
            }
        };
        let shown = virtual_list(canvas, &mut self.controls.ui, loog_ui::core::id("log nav"), o, &mut scroll, mark, |canvas, ui, place| {
            draw(canvas, ui, place.index, place.at);
        });
        self.history.nav_scroll = scroll;
        let hit = |at: usize| match &rows[at] {
            NavRow::Ref { index, .. } => Some(Hit::History(HistoryHit::Ref(*index))),
            NavRow::Folder { key, .. } => self.history.refs.first().map(|_| Hit::History(HistoryHit::NavFolder(super::history::key_of(key)))),
            NavRow::Empty(_) => None,
        };
        let mut hits: Vec<(Rect, Hit)> = shown.iter().filter_map(|row| Some((row.seen, hit(row.index)?))).collect();
        // The folders a row is in stay at the top while their rows pass under.
        let pinned = super::sticky::pinned_of(
            rows.len(),
            |at| rows[at].depth(),
            |at| matches!(rows[at], NavRow::Folder { open: true, .. }),
            scroll,
            ROW_H,
        );
        canvas.clip(body, |canvas| {
            for &(at, top) in pinned.iter().rev() {
                let r = Rect::new(body.x, body.y + top, body.w, ROW_H);
                canvas.fill(r, c().sidebar);
                draw(canvas, &mut self.controls.ui, at, r);
                if let Some(hit) = hit(at) {
                    hits.push((r, hit));
                }
            }
        });
        // A branch checked out elsewhere has a button for what that allows.
        for row in &shown {
            let NavRow::Ref { index, .. } = &rows[row.index] else { continue };
            if !worktrees.contains(index) || pinned.iter().any(|(_, top)| row.at.y - body.y < top + ROW_H) {
                continue;
            }
            let button = Rect::new(row.at.x + row.at.w - 22.0, row.at.y + 2.0, 18.0, 18.0);
            let id = loog_ui::core::id(&format!("log worktree {}", self.history.refs[*index].name));
            icon_button(canvas, &mut self.controls.ui, id, button, tr("Worktree"), false, |canvas, x, y, ink| {
                icons::draw(canvas, icondata::VsFolder, x, y, 12.0, ink.fade(0.75));
            });
            hits.push((button, Hit::History(HistoryHit::Worktree(*index))));
        }
        for (rect, hit) in hits {
            self.hits.push(rect, hit);
        }
        let list = loog_ui::core::id("log nav");
        let tags: Vec<(u64, Rect, String)> = shown
            .iter()
            .filter_map(|row| match &rows[row.index] {
                NavRow::Ref { index, .. } if self.history.refs[*index].kind == RefKind::Tag => {
                    Some((loog_ui::core::part(list, row.index), row.at, self.history.refs[*index].name.clone()))
                }
                _ => None,
            })
            .collect();
        for (target, at, name) in tags {
            self.history_card(canvas, target, at, Side::Right, CardKey::Tag(name), "");
        }
    }
}

impl Shell {
    fn draw_operations(&mut self, canvas: &mut Canvas<'_>, list: Rect, heading: Rect) {
        canvas.text(heading.x + 14.0, text_top(heading, 11.0), 11.0, c().text_faint, tr("WHAT YOU DID"));
        let body = Rect::new(list.x, heading.y + heading.h, list.w, (list.y + list.h - heading.y - heading.h).max(0.0));
        let root = self.git.repository().map(|r| r.worktree_root.clone());
        let rows: Vec<(u64, String, bool, bool)> = self
            .git
            .operations
            .iter()
            .filter(|one| Some(&one.root) == root.as_ref())
            .map(|one| (one.id, one.title.clone(), one.undo.is_some(), one.remote))
            .collect();
        if rows.is_empty() {
            canvas.text(body.x + 14.0, body.y + 4.0, 12.0, c().text_faint, tr("Nothing yet"));
            return;
        }
        self.history.nav_tall = rows.len() as f32 * ROW_H;
        let mut scroll = self.history.nav_scroll;
        let o = loog_ui::display::List {
            area: body,
            rows: loog_ui::display::Heights::Even(rows.len(), ROW_H),
            shape: loog_ui::display::Shape::Edge,
            scrollbar: true,
        };
        let words = tr("Undo");
        let wide = canvas.text_width(12.0, words) + 16.0;
        let mut buttons = Vec::new();
        virtual_list(canvas, &mut self.controls.ui, loog_ui::core::id("log operations"), o, &mut scroll, |_| None, |canvas, ui, place| {
            let (id, title, undo, remote) = &rows[place.index];
            let r = place.at;
            let end = r.x + r.w - 6.0;
            let room = if *undo || *remote { end - wide - r.x - 16.0 } else { end - r.x - 14.0 };
            canvas.text_fit(r.x + 14.0, text_top(r, 12.0), room.max(0.0), 12.0, c().text_muted, title);
            if *remote && !*undo {
                let words = tr("remote");
                let x = end - 8.0 - canvas.text_width(11.0, words);
                canvas.text(x, text_top(r, 11.0), 11.0, c().text_faint, words);
            }
            if *undo {
                let button = Rect::new(end - wide, r.y + 1.0, wide, r.h - 2.0);
                super::controls::styled_face(canvas, ui, button, words, super::controls::link());
                // Only as much of it as the list shows can be pressed.
                if button.y >= place.seen.y && button.y + button.h <= place.seen.y + place.seen.h {
                    buttons.push((button, *id));
                }
            }
        });
        self.history.nav_scroll = scroll;
        for (button, id) in buttons {
            self.hits.push(button, Hit::History(HistoryHit::Undo(id)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_group_by_folder_and_remotes_start_folded() {
        let one = |kind, name: &str| Ref { kind, name: name.into(), revision: name.into(), current: false, ahead: 0, behind: 0 };
        let refs = [
            one(RefKind::Branch, "main"),
            one(RefKind::Branch, "feat/a"),
            one(RefKind::Remote, "origin/main"),
        ];
        let rows = nav_rows(&refs, NavView::Branches, &BTreeSet::new(), None);
        let names: Vec<(usize, String)> = rows
            .iter()
            .map(|row| match row {
                NavRow::Folder { name, depth, .. } | NavRow::Ref { name, depth, .. } => (*depth, name.clone()),
                NavRow::Empty(words) => (0, (*words).to_owned()),
            })
            .collect();
        let expected = [(0, "Local"), (1, "feat"), (2, "a"), (1, "main"), (0, "Remote")];
        assert_eq!(names, expected.map(|(depth, name)| (depth, name.to_owned())));
    }
}
