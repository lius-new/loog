//! The bar of a comparison of two versions: each side is chosen from the
//! branches, the tags and the working tree, and the two can change places.

use super::super::icons;
use super::menus::context_menu;
use super::super::kit::text_top;
use crate::domain::notification_center::Severity;
use loog_ui::forms::{icon_button, Variant};
use super::*;
use crate::features::git::diff_document::short_oid;
use crate::features::localization::{tr, tr_with};
use crate::infrastructure::git;
use git_panel::GitAct;

/// More than these of a kind are left to the history.
const LISTED: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ends {
    /// The older side and the newer; `None` is the working tree.
    from: Option<String>,
    to: Option<String>,
    /// Only what the newer side brings since the two parted.
    only: bool,
}

/// The two ends a revision names, when it is a comparison.
pub(super) fn ends(range: &str) -> Option<Ends> {
    let only = range.contains("...");
    let (from, to) = range.split_once(if only { "..." } else { ".." })?;
    let end = |name: &str| (!name.is_empty()).then(|| name.to_owned());
    Some(Ends { from: end(from), to: end(to), only })
}

impl Ends {
    fn range(&self) -> String {
        let dots = if self.only { "..." } else { ".." };
        format!("{}{dots}{}", self.from.as_deref().unwrap_or_default(), self.to.as_deref().unwrap_or_default())
    }

    fn side(&self, newer: bool) -> Option<&str> {
        if newer { self.to.as_deref() } else { self.from.as_deref() }
    }

    /// The sides whose own commits there are to list: each one's name and the
    /// range of them. The working tree stands on what is checked out.
    pub(super) fn apart(&self) -> Vec<(String, String)> {
        let from = self.from.clone().unwrap_or_else(|| "HEAD".into());
        let to = self.to.clone().unwrap_or_else(|| "HEAD".into());
        let mut sides = vec![(name_of(Some(&to)), format!("{from}..{to}"))];
        if !self.only {
            sides.insert(0, (name_of(Some(&from)), format!("{to}..{from}")));
        }
        sides
    }
}

fn name_of(side: Option<&str>) -> String {
    match side {
        None => tr("Working Tree").into(),
        Some(oid) if oid.len() >= 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()) => short_oid(oid).into(),
        Some(name) => name.into(),
    }
}

impl Shell {
    fn compared(&self, pane: PaneId) -> Option<Ends> {
        let view = self.workspace.pane(pane)?.active()?;
        ends(self.workspace.diff_tab(view)?.revision.as_deref()?)
    }

    /// Returns where what follows the choices goes.
    pub(super) fn draw_compare_picks(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, ends: &Ends, room: Rect) -> f32 {
        let mut x = room.x;
        let widest = ((room.w - 40.0) * 0.5).max(60.0);
        if ends.only {
            let words = tr_with("Only in {name}", &[("name", &name_of(ends.to.as_deref()))]);
            let width = canvas.text_width(UI_SIZE, &words).min(widest * 2.0);
            canvas.text_fit(x + 4.0, text_top(room, UI_SIZE), width, UI_SIZE, c().text, &words);
            x += width + 16.0;
            let label = tr("Compare Both Ways");
            let spot = Rect::new(x, room.y, canvas.text_width(UI_SIZE, label) + 20.0, room.h);
            self.control(canvas, spot, label, Variant::Ghost, Hit::CompareBoth(pane));
            x += spot.w + 4.0;
        } else {
            x = self.draw_pick(canvas, pane, ends, false, Rect::new(x, room.y, widest, room.h));
            let spot = Rect::new(x, room.y, 22.0, room.h);
            let id = loog_ui::core::id(&format!("compare swap {pane:?}"));
            icon_button(canvas, &mut self.controls.ui, id, spot, tr("Swap Sides"), false, |canvas, x, y, ink| {
                icons::draw(canvas, icondata::VsArrowSwap, x, y, 14.0, ink.fade(0.75));
            });
            self.hits.push(spot, Hit::CompareSwap(pane));
            x += 26.0;
            x = self.draw_pick(canvas, pane, ends, true, Rect::new(x, room.y, widest, room.h));
        }
        x
    }

    /// The button that chooses one side, at the start of `room`; returns where
    /// the next thing goes.
    fn draw_pick(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, ends: &Ends, newer: bool, room: Rect) -> f32 {
        let name = name_of(ends.side(newer));
        let width = (canvas.text_width(UI_SIZE, &name) + 34.0).min(room.w);
        let spot = Rect::new(room.x, room.y, width, room.h);
        self.control(canvas, spot, "", Variant::Ghost, Hit::CompareSide(pane, newer));
        canvas.text_fit(spot.x + 8.0, text_top(spot, UI_SIZE), width - 30.0, UI_SIZE, c().text, &name);
        icons::draw(canvas, icondata::VsChevronDown, spot.x + width - 12.0, spot.y + spot.h * 0.5, 11.0, c().text_dim);
        room.x + width + 4.0
    }

    /// Where a menu of the bar's button `hit` opens.
    fn below(&self, hit: &Hit) -> (f32, f32) {
        self.hits.rect_of(hit).map_or((0.0, 0.0), |spot| (spot.x, spot.y + spot.h + 2.0))
    }

    pub(super) fn press_compare_side(&mut self, pane: PaneId, newer: bool) {
        self.workspace.core.activate_pane(pane);
        let Some(ends) = self.compared(pane) else { return };
        let (x, y) = self.below(&Hit::CompareSide(pane, newer));
        self.git_act(GitAct::PickSide(ends.range(), newer, x, y));
    }

    pub(super) fn swap_compared(&mut self, pane: PaneId) {
        self.workspace.core.activate_pane(pane);
        let Some(ends) = self.compared(pane) else { return };
        let swapped = Ends { from: ends.to, to: ends.from, only: false };
        self.git_act(GitAct::Compare(swapped.range()));
    }

    pub(super) fn compare_both_ways(&mut self, pane: PaneId) {
        self.workspace.core.activate_pane(pane);
        let Some(ends) = self.compared(pane) else { return };
        self.git_act(GitAct::Compare(Ends { only: false, ..ends }.range()));
    }

    /// The versions one side can be: the working tree, unless the other side
    /// is it already, then the branches and the tags.
    pub(super) fn side_menu(&mut self, range: &str, newer: bool, x: f32, y: f32) {
        let (Some(ends), Some(root)) = (ends(range), self.git.repository().map(|r| r.worktree_root.clone())) else {
            return;
        };
        let service = match git::service() {
            Ok(service) => service,
            Err(error) => return self.tell(Severity::Error, error.user_message()),
        };
        let mut sides: Vec<(Option<String>, bool)> = Vec::new();
        if ends.side(!newer).is_some() {
            sides.push((None, false));
        }
        let branches = service.backend().branches(&root).unwrap_or_default();
        for (at, branch) in branches.into_iter().take(LISTED).enumerate() {
            sides.push((Some(branch.name), at == 0 && !sides.is_empty()));
        }
        let tags = service.backend().tags(&root).unwrap_or_default();
        for (at, tag) in tags.into_iter().take(LISTED).enumerate() {
            sides.push((Some(tag.name), at == 0));
        }
        // The commit picked in the history can be a side too.
        let picked = self.history.selected.clone();
        if let Some(oid) = &picked {
            sides.push((Some(oid.clone()), false));
        }
        let last = sides.len().saturating_sub(1);
        let rows = sides
            .into_iter()
            .enumerate()
            .map(|(at, (side, ruled))| {
                let chosen = ends.side(newer) == side.as_deref();
                let name = match &picked {
                    Some(oid) if at == last => tr_with("Selected commit {hash}", &[("hash", short_oid(oid))]),
                    _ => name_of(side.as_deref()),
                };
                let mut next = ends.clone();
                if newer {
                    next.to = side;
                } else {
                    next.from = side;
                }
                let command = Command::Git(self.in_shown(GitAct::Compare(next.range())));
                let row = MenuItem::new(&name, command).checked(chosen);
                if ruled { row.ruled() } else { row }
            })
            .collect();
        self.popup = Some(context_menu(x, y, rows));
    }
}
