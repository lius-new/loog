//! A tab of changes: one file's diff, or every change of a repository or a
//! commit under its own heading; in one column or side by side.

use crate::domain::notification_center::Severity;
use super::super::diff_loading::{self, DiffLoad, Part as LoadPart};
use super::super::git::{DiffView, Turning};
use super::super::icons;
use super::super::kit::text_top;
use super::controls::mark_band;
use super::git_panel::GitAct;
use super::*;
use crate::features::git::commit_selection::CheckState;
use crate::features::git::diff_document::{ChangeBlock, ChangesLayout, DiffDocument, DiffRowKind};
use crate::features::git::diff_selection::{row_text, DiffPoint, DiffSelection, DiffSide, SelectionUnit};
use crate::features::git::split_layout::{self, side_index};
use crate::features::git::{ChangeEntry, ChangeGroup, DiffRequest, DiffTarget};
use crate::features::git::LineChange;
use crate::features::localization::{tr, tr_with};
use loog_render::{Key, Modifiers};
use loog_ui::display::{folding_between, scroll_bar_over};
use loog_ui::motion::{channel, HOVER, MOVE, PRESS};
use loog_ui::forms::{icon_button, Variant};
use loog_ui::kit::disclosure_of;
use loog_ui::overlay::Side;
use loog_ui::surfaces::tooltip;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

const BAR_H: f32 = 34.0;
const HEADING_H: f32 = 40.0;
/// The room of a line number, and of the sign of an inline row.
const NUMBER_W: f32 = 56.0;
const MARKER_W: f32 = 20.0;
/// The room between the numbers of two sides, where their blocks are joined.
const BRIDGE_W: f32 = 56.0;
const DISCARD_W: f32 = 62.0;
/// The box of a block's button between the two sides, and its room.
const CONTROL: f32 = 20.0;
const SLOT: f32 = 22.0;

/// The strip a scrollbar of the library takes.
const SCROLL_W: f32 = 12.0;
/// The least a mark of a change is tall.
const MARK_MIN: f32 = 3.0;

/// The changes of a whole file, beside its scrollbar.
fn ruler(canvas: &mut Canvas<'_>, lane: Rect, line_height: f32, content: f32, marks: &[(usize, usize, LineChange)]) {
    // As many marks as that are a solid lane, and cost as much to draw.
    if marks.len() > 10_000 {
        return;
    }
    let scale = lane.h / content;
    let end = lane.y + lane.h;
    let mut last: Option<(f32, f32, LineChange)> = None;
    let flush = |canvas: &mut Canvas<'_>, (top, bottom, change): (f32, f32, LineChange)| {
        let colors = c().diff;
        let color = match change {
            LineChange::Added => colors.add_mark,
            LineChange::Modified => colors.mod_mark,
            LineChange::Deleted => colors.del_mark,
        };
        canvas.fill(Rect::new(lane.x, top, lane.w, bottom - top), color);
    };
    for &(first, lines, change) in marks {
        let top = (lane.y + first as f32 * line_height * scale).min(end - MARK_MIN);
        let bottom = (lane.y + (first + lines) as f32 * line_height * scale).max(top + MARK_MIN);
        // Marks closer than a pixel draw as one, so huge files stay cheap.
        match &mut last {
            Some((_, until, previous)) if *previous == change && top <= *until + 1.0 => {
                *until = until.max(bottom);
            }
            _ => {
                if let Some(previous) = last.replace((top, bottom, change)) {
                    flush(canvas, previous);
                }
            }
        }
    }
    if let Some(previous) = last {
        flush(canvas, previous);
    }
}

/// One file's part of a tab.
struct Part<'a> {
    index: usize,
    document: &'a DiffDocument,
    /// Its heading, its first row and the row after its last, in the rows
    /// that both sides share.
    top: usize,
    body: usize,
    end: usize,
    heading: bool,
    closed: bool,
    error: Option<&'a str>,
    /// The file is listed and still being read.
    loading: bool,
}

/// Where everything of a tab lies, in rows.
struct Plan<'a> {
    parts: Vec<Part<'a>>,
    rows: usize,
    heading_rows: usize,
    split: bool,
}

fn plan_of<'a>(document: &'a DiffDocument, overview: Option<&ChangesLayout>, split: bool) -> Plan<'a> {
    let heading_rows = overview.map_or(0, |o| o.heading_rows);
    let Some((files, overview)) = document.sections.as_ref().zip(overview) else {
        let end = if split { document.split_rows().len() } else { document.rows.len() };
        let part = Part { index: 0, document, top: 0, body: 0, end, heading: false, closed: false, error: None, loading: false };
        return Plan { parts: vec![part], rows: end, heading_rows, split };
    };
    let parts = overview
        .sections
        .iter()
        .map(|s| Part {
            index: s.index,
            document: &files[s.index].document,
            top: s.top,
            body: s.body_top,
            end: s.body_top + s.body_rows,
            heading: true,
            closed: s.body_rows == 0,
            error: files[s.index].error.as_deref(),
            loading: files[s.index].loading,
        })
        .collect();
    Plan { parts, rows: overview.row_count, heading_rows, split }
}

/// The rows of one file that are in view.
struct Placed<'p, 'a> {
    part: &'p Part<'a>,
    /// The part of the view that is the file's own: nothing of it is drawn
    /// outside this, and nothing of another file inside.
    clip: Rect,
    /// Where the first row of each side lies, inside the clip or above it.
    origin: [f32; 2],
}

/// Lays each file out by itself. The two sides of a split one scroll each by
/// its own rows, keeping what corresponds level a third of the way down.
fn place<'p, 'a>(plan: &'p Plan<'a>, body: Rect, scroll: f32, line_height: f32) -> Vec<Placed<'p, 'a>> {
    let mut found = Vec::new();
    for part in plan.parts.iter().filter(|p| !p.closed) {
        let start = body.y + part.body as f32 * line_height - scroll;
        let top = start.max(body.y);
        let bottom = (body.y + part.end as f32 * line_height - scroll).min(body.y + body.h);
        if bottom <= top {
            continue;
        }
        let clip = Rect::new(body.x, top, body.w, bottom - top);
        let origin = if plan.split {
            let layout = split_layout::Layout::new(part.document, None);
            [DiffSide::Old, DiffSide::New].map(|side| {
                top - layout.offset(side, (top - start) / line_height, clip.h / line_height) * line_height
            })
        } else {
            [start; 2]
        };
        found.push(Placed { part, clip, origin });
    }
    found
}

/// How many rows a file has to show on one side, the note of an empty one
/// among them.
fn rows_of(part: &Part<'_>, split: bool, side: DiffSide) -> usize {
    let file = part.document;
    let empty = if split { file.split_rows().is_empty() } else { file.rows.is_empty() };
    if empty {
        1
    } else if split {
        file.split_projection().rows(side).len()
    } else {
        file.rows.len()
    }
}

/// The document of one file of a tab.
fn file_of(document: &DiffDocument, section: usize) -> Option<&DiffDocument> {
    match &document.sections {
        Some(files) => files.get(section).map(|file| &*file.document),
        None => Some(document),
    }
}

/// What the painters of one frame of a tab read.
#[derive(Clone, Copy)]
struct Shown<'a> {
    pane: PaneId,
    tab: &'a Tab,
    plan: &'a Plan<'a>,
    spots: &'a [Column],
    scroll: f32,
    across: f32,
    selection: Option<DiffSelection>,
    /// The block under the pointer and the one held, as file and block.
    lit: Option<(usize, usize)>,
    locked: Option<(usize, usize)>,
}

/// Where the text of one side lies, or of both in one column.
#[derive(Clone, Copy)]
struct Column {
    /// Its numbers and its text.
    numbers: Rect,
    area: Rect,
    /// Where its characters start, before scrolling sideways.
    text: f32,
    side: DiffSide,
}

/// The sides of a split diff, the numbers facing each other across the joins;
/// or the one column of an inline diff.
fn columns(body: Rect, split: bool, ratio: f32, unit: f32) -> Vec<Column> {
    if !split {
        let numbers = Rect::new(body.x, body.y, NUMBER_W * 2.0, body.h);
        let text = body.x + NUMBER_W * 2.0 + MARKER_W + unit;
        return vec![Column { numbers, area: body, text, side: DiffSide::New }];
    }
    let number = NUMBER_W;
    let middle = (body.x + body.w * ratio).round();
    let width = (number * 2.0 + BRIDGE_W).min(body.w * 0.5);
    let left = (middle - width * 0.5).max(body.x).round();
    let right = (middle + width * 0.5).min(body.x + body.w).round();
    let number = number.min((right - left) / 3.0);
    let old = Rect::new(body.x, body.y, left - body.x, body.h);
    let new = Rect::new(right, body.y, body.x + body.w - right, body.h);
    vec![
        Column { numbers: Rect::new(left, body.y, number, body.h), area: old, text: old.x + unit, side: DiffSide::Old },
        Column { numbers: Rect::new(right - number, body.y, number, body.h), area: new, text: new.x + unit, side: DiffSide::New },
    ]
}

/// A block of changes and where it starts and ends on each side.
struct Band {
    section: usize,
    block: usize,
    /// The part of the view that its file has.
    clip: Rect,
    ends: [(f32, f32); 2],
    /// The working tree's own diff can discard it and choose it.
    acts: bool,
}

/// The blocks of a split diff that show within the files in view.
fn bands(places: &[Placed<'_, '_>], line_height: f32) -> Vec<Band> {
    let mut found = Vec::new();
    for placed in places {
        let file = placed.part.document;
        let projection = file.split_projection();
        for (block, rows) in projection.changes.iter().enumerate() {
            let ends = [DiffSide::Old, DiffSide::New].map(|side| {
                let origin = placed.origin[side_index(side)];
                let at = |row: usize| origin + projection.position(side, row as f32) * line_height;
                (at(rows.start), at(rows.end))
            });
            if ends[0].0.min(ends[1].0) > placed.clip.y + placed.clip.h {
                break;
            }
            if ends[0].1.max(ends[1].1) < placed.clip.y {
                continue;
            }
            let acts = file.target == DiffTarget::HeadToWorktree
                && file.revision.is_none()
                && block < file.blocks.len();
            found.push(Band { section: placed.part.index, block, clip: placed.clip, ends, acts });
        }
    }
    found
}

/// The top and bottom of the curve joining `ends`, `t` of the way across.
fn curve(ends: [(f32, f32); 2], t: f32) -> (f32, f32) {
    let blend = t * t * (3.0 - 2.0 * t);
    let [(a, b), (c, d)] = ends.map(|(top, bottom)| (top, bottom.max(top + 1.0)));
    (a + (c - a) * blend, b + (d - b) * blend)
}

/// The room between the two number columns.
fn bridge(spots: &[Column]) -> (f32, f32) {
    (spots[0].numbers.x + spots[0].numbers.w, spots[1].numbers.x)
}

/// Where the button that discards a block and the box that chooses it lie:
/// halfway between its two sides, unless one side has stopped moving under the
/// eye, where they keep to it.
fn controls_of(band: &Band, plan: &Plan<'_>, spots: &[Column], body: Rect, scroll: f32, line_height: f32) -> [Rect; 2] {
    let (left, right) = bridge(spots);
    let width = right - left;
    let [(a, b), (c, d)] = band.ends;
    let mut centre = (a + b + c + d) / 4.0;
    let held = plan.parts.iter().find(|p| p.index == band.section).and_then(|part| {
        let viewport = body.h / line_height;
        let focus = (scroll / line_height).clamp(0.0, (plan.rows as f32 - viewport).max(0.0)) + viewport / 3.0;
        let row = focus - part.body as f32;
        let projection = part.document.split_projection();
        let rows = projection.changes.get(band.block)?;
        if row < rows.start as f32 || row >= rows.end as f32 {
            return None;
        }
        let row = row.floor();
        [DiffSide::Old, DiffSide::New].into_iter().find_map(|side| {
            let stopped = projection.position(side, row) == projection.position(side, row + 1.0);
            let (top, bottom) = band.ends[side_index(side)];
            let middle = (top + bottom) * 0.5;
            let inside = (0..2).all(|slot| {
                let x = (width - 2.0 * SLOT) * 0.5 + slot as f32 * SLOT + CONTROL * 0.5;
                let (top, bottom) = curve(band.ends, (x / width).clamp(0.0, 1.0));
                middle >= top && middle <= bottom
            });
            (stopped && inside).then_some(middle)
        })
    });
    if let Some(middle) = held {
        centre = middle;
    }
    let top = (centre - CONTROL * 0.5).max(band.clip.y).round();
    [0, 1].map(|slot| {
        let x = left + (width - 2.0 * SLOT) * 0.5 + slot as f32 * SLOT;
        Rect::new(x.round(), top, CONTROL, CONTROL)
    })
}

/// Whether a point is on a block: its numbers on either side, the curve between
/// them, or its own buttons.
fn on_band(band: &Band, spots: &[Column], buttons: [Rect; 2], x: f32, y: f32) -> bool {
    if y < band.clip.y || y >= band.clip.y + band.clip.h {
        return false;
    }
    if band.acts && buttons.iter().any(|r| r.contains(x, y)) {
        return true;
    }
    for (column, &(top, bottom)) in spots.iter().zip(&band.ends) {
        if x >= column.numbers.x && x < column.numbers.x + column.numbers.w && y >= top && y < bottom {
            return true;
        }
    }
    let (left, right) = bridge(spots);
    if x < left || x >= right {
        return false;
    }
    let (top, bottom) = curve(band.ends, (x - left) / (right - left).max(1.0));
    y >= top - 2.0 && y < bottom + 2.0
}

/// The fill of a changed row and the mark its block is edged with.
fn change_colors(modified: bool, side: DiffSide) -> (Color, Color) {
    let colors = c();
    if modified {
        (colors.bg.mix(colors.diff.mod_mark, 0.2), colors.diff.mod_mark)
    } else if side == DiffSide::Old {
        (colors.diff.del_bg, colors.diff.del_mark)
    } else {
        (colors.diff.add_bg, colors.diff.add_mark)
    }
}

/// How far a block has lit under the pointer and how far it is held, each 0 to 1.
#[derive(Clone, Copy)]
struct Shade {
    lit: f32,
    held: f32,
}

impl Shade {
    /// How far the block stands out at all.
    fn any(self) -> f32 {
        self.lit.max(self.held)
    }
}

/// Stronger under the pointer, and stronger again once held.
fn emphasize(base: Color, mark: Color, shade: Shade) -> Color {
    base.mix(mark, 0.2 * shade.any()).mix(mark, 0.2 * shade.held)
}

/// What a frame of a tab needs of it, taken out so that the shell can be
/// drawn into while it is read.
struct Tab {
    view: ViewId,
    document: Arc<DiffDocument>,
    collapsed: BTreeSet<DiffRequest>,
    overview: Option<ChangesLayout>,
}

impl Shell {
    /// The diff a pane is showing.
    fn diff_tab_of(&self, pane: PaneId) -> Option<Tab> {
        let view = self.workspace.pane(pane)?.active()?;
        let document = self.workspace.diff_tab(view)?;
        let collapsed = self.workspace.core.collapsed_diffs(pane);
        let heading = (HEADING_H / self.code.line_height).round().max(1.0) as usize;
        let mut laid = collapsed.clone();
        if let Some(Turning { section, .. }) = self.git.views.get(&view).and_then(|v| v.turning) {
            if let Some(file) = document.sections.as_ref().and_then(|files| files.get(section)) {
                laid.remove(&file.request());
            }
        }
        let overview = document
            .sections
            .is_some()
            .then(|| document.changes_layout(self.git.split, &laid, heading));
        Some(Tab { view, document, collapsed, overview })
    }

    pub(super) fn diff_shown(&self) -> Option<ViewId> {
        let view = self.workspace.pane(self.workspace.active_pane())?.active()?;
        self.workspace.core.is_diff(view).then_some(view)
    }

    fn diff_body(&self, pane: PaneId) -> Option<Rect> {
        let area = self.pane_area_of(pane)?;
        let top = BAR_H + self.diff_head_height(pane, area.h);
        Some(Rect::new(area.x, area.y + top, area.w, (area.h - top).max(0.0)))
    }

    fn diff_view(&mut self, view: ViewId) -> &mut DiffView {
        self.git.views.entry(view).or_default()
    }

    pub(super) fn draw_diff(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) -> bool {
        let Some(tab) = self.diff_tab_of(pane) else { return false };
        self.hits.push(area, Hit::Diff(pane));
        self.read_diff_head(pane);
        self.draw_diff_bar(canvas, pane, &tab, Rect::new(area.x, area.y, area.w, BAR_H));
        let Some(body) = self.diff_body(pane) else { return true };
        if body.y > area.y + BAR_H {
            self.draw_diff_head(canvas, pane, Rect::new(area.x, area.y + BAR_H, area.w, body.y - area.y - BAR_H));
        }
        if let Some(note) = self.diff_note(&tab) {
            canvas.text(body.x + 24.0, body.y + 24.0, UI_SIZE, c().text_dim, &note);
            return true;
        }
        self.draw_diff_rows(canvas, pane, &tab, body);
        true
    }

    /// What is said in place of the rows, when there are none to show.
    fn diff_note(&mut self, tab: &Tab) -> Option<String> {
        let view = self.diff_view(tab.view);
        if let Some(error) = &view.error {
            return Some(error.clone());
        }
        let document = &tab.document;
        let empty = match &document.sections {
            Some(files) => files.is_empty(),
            None => document.rows.len() == 0,
        };
        if empty && view.loading {
            return Some(tr("Reading the diff…").into());
        }
        if !empty && !document.binary {
            return None;
        }
        if document.sections.is_some() {
            return Some(tr("No changes in this repository.").into());
        }
        let label = document.path_label();
        let words = if document.binary {
            "Binary file changed: {label}"
        } else if document.target == DiffTarget::HeadToWorktree {
            // Only unmerged files are compared with HEAD: the text is the
            // current side's, which is not yet a resolution.
            "Matches the current version, still unresolved: {label}"
        } else {
            "No textual changes: {label}"
        };
        Some(tr_with(words, &[("label", &label)]))
    }

    fn draw_diff_bar(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, tab: &Tab, bar: Rect) {
        let document = &tab.document;
        let overview = document.sections.is_some();
        let split = self.git.split;
        let starts = match &tab.overview {
            Some(overview) => overview.starts.len(),
            None => document.change_starts(split).len(),
        };
        let view = self.diff_view(tab.view);
        let current = view.at.map_or(0, |at| at + 1);
        let loading = view.loading;
        canvas.fill(bar, c().sidebar);
        loog_ui::display::rule(canvas, Rect::new(bar.x, bar.y + bar.h - 1.0, bar.w, 1.0), c().border);
        let narrow = bar.w < 560.0;
        let top = bar.y + 6.0;
        let mut right = bar.x + bar.w - 8.0;
        let mut take = |width: f32| {
            right -= width;
            let spot = Rect::new(right, top, width, 22.0);
            right -= 4.0;
            spot
        };
        if !overview {
            let spot = take(72.0);
            self.control(canvas, spot, tr("Open File"), Variant::Ghost, Hit::DiffOpenFile(pane, 0));
        }
        if overview {
            let all = document.sections.as_deref().unwrap_or_default();
            let shut = !all.is_empty() && all.iter().all(|file| tab.collapsed.contains(&file.request()));
            let spot = take(22.0);
            let (icon, name) = if shut {
                (icondata::VsExpandAll, tr("Expand All Files"))
            } else {
                (icondata::VsCollapseAll, tr("Collapse All Files"))
            };
            let id = loog_ui::core::id(&format!("diff all {pane:?}"));
            icon_button(canvas, &mut self.controls.ui, id, spot, name, false, |canvas, x, y, ink| {
                icons::draw(canvas, icon, x, y, 14.0, ink.fade(0.75));
            });
            self.hits.push(spot, Hit::DiffFoldAll(pane));
        }
        for (side_by_side, label, short) in [(true, tr("Split"), "S"), (false, tr("Inline"), "I")] {
            let spot = take(if narrow { 24.0 } else { 52.0 });
            let label = if narrow { short } else { label };
            super::controls::pressed_face(canvas, &mut self.controls.ui, spot, label, split == side_by_side);
            self.hits.push(spot, Hit::DiffLayout(side_by_side));
        }
        if split && bar.w >= 400.0 {
            let spot = take(22.0);
            let id = loog_ui::core::id(&format!("diff link {pane:?}"));
            let on = self.git.link;
            icon_button(canvas, &mut self.controls.ui, id, spot, tr("Highlight Linked Changes"), on, |canvas, x, y, ink| {
                icons::draw(canvas, icondata::VsLink, x, y, 14.0, ink.fade(if on { 1.0 } else { 0.5 }));
            });
            self.hits.push(spot, Hit::DiffLink);
        }
        // In words where they fit, beside the layouts.
        if narrow {
            let spot = take(22.0);
            let id = loog_ui::core::id(&format!("diff space {pane:?}"));
            let on = self.git.ignore_space;
            icon_button(canvas, &mut self.controls.ui, id, spot, tr("Ignore Spacing"), on, |canvas, x, y, ink| {
                icons::draw(canvas, icondata::VsWhitespace, x, y, 14.0, ink.fade(if on { 1.0 } else { 0.5 }));
            });
            self.hits.push(spot, Hit::DiffSpace);
        } else {
            let label = tr("Ignore Spacing");
            let spot = take(canvas.text_width(UI_SIZE, label) + 16.0);
            super::controls::pressed_face(canvas, &mut self.controls.ui, spot, label, self.git.ignore_space);
            self.hits.push(spot, Hit::DiffSpace);
        }
        for (down, icon, name) in [
            (true, icondata::VsArrowDown, tr("Next Change")),
            (false, icondata::VsArrowUp, tr("Previous Change")),
        ] {
            let spot = take(22.0);
            let id = loog_ui::core::id(&format!("diff step {down} {pane:?}"));
            icon_button(canvas, &mut self.controls.ui, id, spot, name, false, |canvas, x, y, ink| {
                icons::draw(canvas, icon, x, y, 14.0, ink.fade(0.75));
            });
            self.hits.push(spot, Hit::DiffStep(pane, down));
        }
        let title = if overview { document.title() } else { document.path.display().to_string() };
        let counts = if loading && document.additions() + document.deletions() == 0 {
            "…".into()
        } else {
            format!("+{}  −{}", document.additions(), document.deletions())
        };
        let mut left = right;
        for (words, pad, color) in [
            (format!("{current}/{starts}"), 8.0, c().text_faint),
            (counts, 12.0, c().text_dim),
        ] {
            let width = canvas.text_width(11.0, &words) + pad;
            if left - width < bar.x + 8.0 {
                break;
            }
            left -= width;
            let spot = Rect::new(left, top, width, 22.0);
            canvas.text(spot.x + pad * 0.5, text_top(spot, 11.0), 11.0, color, &words);
            left -= 4.0;
        }
        let room = left - bar.x - 16.0;
        let compared = document.revision.as_deref().filter(|_| overview).and_then(super::compare::ends);
        // What the diff holds, said after its title where there is room.
        let said = match &document.revision {
            _ if !overview => None,
            None => self.lines_ticked(document),
            Some(_) if compared.is_some() => {
                let files = document.sections.as_deref().map_or(0, <[_]>::len);
                Some(match files {
                    1 => tr("1 file differs").into(),
                    files => tr_with("{count} files differ", &[("count", &files.to_string())]),
                })
            }
            Some(_) => self.commit_byline(pane),
        };
        let mut x = bar.x + 12.0;
        if let Some(ends) = compared.filter(|_| room >= 200.0) {
            x = self.draw_compare_picks(canvas, pane, &ends, Rect::new(bar.x + 8.0, top, room, 22.0)) + 8.0;
        } else if room >= 48.0 {
            canvas.text_fit(x, text_top(bar, UI_SIZE), room, UI_SIZE, c().text, &title);
            x += canvas.text_width(UI_SIZE, &title).min(room) + 12.0;
        }
        if let Some(said) = said.filter(|said| x + canvas.text_width(12.0, said) <= left) {
            canvas.text(x, text_top(bar, 12.0), 12.0, c().text_dim, &said);
        }
    }

    /// How much of the uncommitted lines the next commit takes.
    fn lines_ticked(&self, document: &DiffDocument) -> Option<String> {
        let (mut taken, mut total) = (0, 0);
        for section in document.sections.as_deref()? {
            let file = &section.document;
            let lines = file.additions() + file.deletions();
            total += lines;
            let choices = self.git.choices_of(&file.repository_root);
            let untracked = self.is_untracked(&file.path);
            taken += match choices.map(|choices| choices.choice(&file.path, untracked).check_state()) {
                None | Some(CheckState::Checked) => lines,
                Some(CheckState::Unchecked) => 0,
                Some(CheckState::Partial) => choices.map_or(0, |choices| {
                    file.blocks
                        .iter()
                        .flat_map(|block| {
                            crate::features::git::commit_selection::lines_of(block).map(move |line| (block, line))
                        })
                        .filter(|(block, line)| choices.takes_line(&file.path, untracked, block, line))
                        .count()
                }),
            };
        }
        (total > 0).then(|| {
            tr_with("{taken} of {total} lines ticked", &[("taken", &taken.to_string()), ("total", &total.to_string())])
        })
    }

    fn is_untracked(&self, path: &std::path::Path) -> bool {
        self.git.entries.iter().any(|e| e.request.path == path && e.group == ChangeGroup::Untracked)
    }

    /// Ticks or unticks the whole file of a heading.
    pub(super) fn tick_diff_file(&mut self, pane: PaneId, section: usize) {
        let Some(path) = self.heading_path(pane, section) else { return };
        if let Some(entry) = self.git.entries.iter().position(|e| e.request.path == path) {
            self.tick_change(entry);
        }
    }

    pub(super) fn discard_diff_file(&mut self, pane: PaneId, section: usize) {
        if let Some(path) = self.heading_path(pane, section) {
            self.git_act(GitAct::Discard(vec![path]));
        }
    }

    /// The file of a heading, with its repository made the one shown.
    fn heading_path(&mut self, pane: PaneId, section: usize) -> Option<PathBuf> {
        let path = self.diff_tab_of(pane)?.document.sections.as_deref()?.get(section)?.document.path.clone();
        self.choose_repository_of(pane)?;
        Some(path)
    }

    fn draw_diff_rows(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, tab: &Tab, body: Rect) {
        let line_height = self.code.line_height;
        let unit = self.code.column;
        let (split, ratio) = (self.git.split, self.git.ratio);
        // A file that is folding shows part of the way.
        let turning = self.diff_view(tab.view).turning.map(|turn| {
            let name = loog_ui::core::id(&format!("diff fold {pane:?} {} {}", turn.section, turn.turn));
            // How far it has gone from where it first was.
            let on = turn.shutting == turn.began_shut;
            let gone = self.controls.ui.fade(name, channel::SIZE, on, MOVE);
            (turn, if turn.began_shut { 1.0 - gone } else { gone })
        });
        // The tab was laid out with the folding file still open: lay it out
        // again once it has finished, since no other frame may follow.
        let ended = turning.is_some_and(|(turn, p)| p == if turn.shutting { 0.0 } else { 1.0 });
        let settled;
        let tab = if ended {
            self.diff_view(tab.view).turning = None;
            let Some(fresh) = self.diff_tab_of(pane) else { return };
            settled = fresh;
            &settled
        } else {
            tab
        };
        let turning = turning.filter(|_| !ended);
        let plan = plan_of(&tab.document, tab.overview.as_ref(), split);
        let mut content = plan.rows as f32 * line_height;
        // The same tab with the folding file shut.
        let shut_layout = turning.and_then(|(turn, _)| {
            let file = tab.document.sections.as_ref()?.get(turn.section)?;
            let mut collapsed = tab.collapsed.clone();
            collapsed.insert(file.request());
            let heading = tab.overview.as_ref()?.heading_rows;
            Some(tab.document.changes_layout(split, &collapsed, heading))
        });
        let shut = shut_layout.as_ref().map(|layout| plan_of(&tab.document, Some(layout), split));
        // Shutting the last files leaves less to scroll: go there with the fold.
        let glide = turning.zip(shut.as_ref()).map(|((turn, p), shut)| {
            let to = turn.scroll.min((shut.rows as f32 * line_height - body.h).max(0.0));
            content = shut.rows as f32 * line_height + (content - shut.rows as f32 * line_height) * p;
            to + (turn.scroll - to) * p
        });
        let widest = plan.parts.iter().map(|p| p.document.longest_line(split)).max().unwrap_or(0) as f32 * unit;
        let spots = columns(body, split, ratio, unit);
        let room = spots.iter().map(|one| one.area.x + one.area.w - one.text).fold(f32::MAX, f32::min);
        let view = self.diff_view(tab.view);
        // The bar along the foot takes a strip that the last row can be scrolled clear of.
        let tall = body.h - if widest + unit * 2.0 > room { SCROLL_W } else { 0.0 };
        view.scroll = glide.unwrap_or_else(|| view.scroll.clamp(0.0, (content - tall).max(0.0)));
        view.scroll_x = view.scroll_x.clamp(0.0, (widest + unit * 2.0 - room).max(0.0));
        let (scroll, across, selection, locked) = (view.scroll, view.scroll_x, view.selection, view.locked);
        let lit = self.lit(&plan, &spots, body, scroll);
        if lit.is_some() {
            canvas.cursor(loog_render::Cursor::Pointer);
        }
        let shown = Shown { pane, tab, plan: &plan, spots: &spots, scroll, across, selection, lit, locked };
        match turning.zip(shut.as_ref()) {
            Some(((turn, p), shut)) => {
                let part = plan.parts.iter().find(|part| part.index == turn.section);
                let (top, height) = part.map_or((body.y, 0.0), |part| {
                    let top = body.y + part.body as f32 * line_height - scroll;
                    (top, (part.end - part.body) as f32 * line_height)
                });
                folding_between(canvas, body, top, height, p, |canvas, open| {
                    let plan = if open { &plan } else { shut };
                    self.draw_shown(canvas, &Shown { plan, ..shown }, body);
                });
            }
            None => self.draw_shown(canvas, &shown, body),
        }
        self.draw_diff_scrollbars(canvas, &shown, body, content, widest + unit * 2.0 - room);
    }

    /// Where the changes of one file lie, and the bars: one at the right, one
    /// beside the old column of a split file, one along the foot when a line is
    /// wider than its column.
    fn draw_diff_scrollbars(&mut self, canvas: &mut Canvas<'_>, shown: &Shown<'_>, body: Rect, content: f32, past: f32) {
        let &Shown { pane, tab, plan, spots, scroll, across, .. } = shown;
        let corner = if past > 0.0 { SCROLL_W } else { 0.0 };
        let mut lanes = vec![("bar diff", body)];
        if tab.document.sections.is_none() {
            if plan.split {
                lanes.push(("bar diff old", spots[0].area));
            }
            let marks = if plan.split {
                tab.document.split_change_marks()
            } else {
                tab.document.inline_change_marks()
            };
            for (_, lane) in &lanes {
                let lane = Rect::new(lane.x + lane.w - SCROLL_W + 1.0, body.y, 4.0, body.h - corner);
                ruler(canvas, lane, self.code.line_height, content.max(body.h), marks);
            }
        }
        for (name, lane) in lanes {
            let view = Rect::new(lane.x, body.y, lane.w, body.h - corner);
            let name = loog_ui::core::id(&format!("{name} {pane:?}"));
            let next = scroll_bar_over(canvas, &mut self.controls.ui, name, view, content, scroll, false);
            if next != scroll {
                self.diff_view(tab.view).scroll = next;
            }
        }
        if past > 0.0 {
            let left = if plan.split { body.x } else { spots[0].numbers.x + spots[0].numbers.w + MARKER_W };
            let view = Rect::new(left, body.y, body.x + body.w - left - SCROLL_W, body.h);
            let name = loog_ui::core::id(&format!("bar diff across {pane:?}"));
            let next = scroll_bar_over(canvas, &mut self.controls.ui, name, view, view.w + past, across, true);
            if next != across {
                self.diff_view(tab.view).scroll_x = next;
            }
        }
    }

    /// The block under the pointer, when its two sides light up together.
    fn lit(&self, plan: &Plan<'_>, spots: &[Column], body: Rect, scroll: f32) -> Option<(usize, usize)> {
        if !plan.split || !self.git.link || self.covered() {
            return None;
        }
        self.band_at(plan, spots, body, scroll).map(|band| (band.section, band.block))
    }

    fn band_at(&self, plan: &Plan<'_>, spots: &[Column], body: Rect, scroll: f32) -> Option<Band> {
        let (x, y) = self.controls.ui.hover_at();
        let line_height = self.code.line_height;
        if !self.controls.ui.points_at(body) {
            return None;
        }
        bands(&place(plan, body, scroll, line_height), line_height).into_iter().find(|band| {
            let buttons = controls_of(band, plan, spots, body, scroll, line_height);
            on_band(band, spots, buttons, x, y)
        })
    }

    /// A block's colors follow the pointer and a press as the library's
    /// controls do.
    fn shade(&mut self, shown: &Shown<'_>, at: (usize, usize)) -> Shade {
        let id = loog_ui::core::id(&format!("diff block shade {:?} {} {}", shown.pane, at.0, at.1));
        let ui = &mut self.controls.ui;
        Shade {
            lit: ui.fade(id, channel::HOVER, shown.lit == Some(at), HOVER),
            held: ui.fade(id, channel::PRESS, shown.locked == Some(at), PRESS),
        }
    }

    fn draw_shown(&mut self, canvas: &mut Canvas<'_>, shown: &Shown<'_>, body: Rect) {
        let split = shown.plan.split;
        if split {
            let spots = shown.spots;
            let gutter = Rect::new(spots[0].numbers.x, body.y, spots[1].numbers.x + spots[1].numbers.w - spots[0].numbers.x, body.h);
            canvas.fill(gutter, c().sidebar);
        }
        let places = place(shown.plan, body, shown.scroll, self.code.line_height);
        self.draw_columns(canvas, shown, &places, body);
        if split {
            self.draw_joins(canvas, shown, &places, body);
        }
        self.draw_blocks(canvas, shown, &places, body);
        self.draw_line_ticks(canvas, shown, &places, body);
        self.draw_headings(canvas, shown, body);
    }

    fn draw_columns(&mut self, canvas: &mut Canvas<'_>, shown: &Shown<'_>, places: &[Placed<'_, '_>], body: Rect) {
        let &Shown { pane, tab, plan, spots, across, selection, .. } = shown;
        let line_height = self.code.line_height;
        let split = plan.split;
        for column in spots {
            let side = side_index(column.side);
            let across_all = Rect::new(
                column.area.x.min(column.numbers.x),
                body.y,
                column.area.w + if split { column.numbers.w } else { 0.0 },
                body.h,
            );
            canvas.clip(across_all, |canvas| {
                for placed in places {
                    let (part, clip) = (placed.part, placed.clip);
                    let origin = placed.origin[side];
                    let count = rows_of(part, split, column.side);
                    let first = ((clip.y - origin) / line_height).floor().max(0.0) as usize;
                    let many = (clip.h / line_height).ceil() as usize + 2;
                    canvas.clip(Rect::new(across_all.x, clip.y, across_all.w, clip.h), |canvas| {
                    for compact in first..count.min(first + many) {
                        let top = origin + compact as f32 * line_height;
                        if top + line_height <= clip.y || top >= clip.y + clip.h {
                            continue;
                        }
                        let whole = Rect::new(across_all.x, top, across_all.w, line_height);
                        let file = part.document;
                        let row = if split {
                            file.split_projection().rows(column.side).get(compact)
                        } else {
                            Some(compact)
                        };
                        let empty = if split { file.split_rows().len() } else { file.rows.len() } == 0;
                        let Some(row) = row.filter(|_| !empty) else {
                            let note = part.error.unwrap_or(if part.loading {
                                tr("Loading diff…")
                            } else if file.binary {
                                tr("Binary file changed.")
                            } else if file.target == DiffTarget::HeadToWorktree {
                                tr("Matches the current version. Mark it as resolved to finish.")
                            } else {
                                tr("No textual changes.")
                            });
                            canvas.text(column.text, text_top(whole, 12.0), 12.0, c().text_faint, note);
                            continue;
                        };
                        let (kind, numbers, words) = if split {
                            let Some(pair) = file.split_rows().get(row) else { continue };
                            if let Some(hunk) = pair.hunk {
                                (DiffRowKind::Hunk, [None, None], Some(Arc::from(hunk.as_str())))
                            } else {
                                let old = column.side == DiffSide::Old;
                                let (number, words) = if old {
                                    (pair.old_line, pair.old_text)
                                } else {
                                    (pair.new_line, pair.new_text)
                                };
                                let kind = match (pair.changed, old) {
                                    (true, true) => DiffRowKind::Deletion,
                                    (true, false) => DiffRowKind::Addition,
                                    (false, _) => DiffRowKind::Context,
                                };
                                (kind, [number, None], words)
                            }
                        } else {
                            let Some(one) = file.rows.get(row) else { continue };
                            (one.kind, [one.old_line, one.new_line], Some(one.text))
                        };
                        let mut number_ink = c().text_faint;
                        let mut ink = c().text_soft;
                        match kind {
                            DiffRowKind::Hunk => {
                                let across_row = if split { Rect::new(column.area.x, top, column.area.w, line_height) } else { whole };
                                canvas.fill(across_row, c().surface);
                                ink = c().text_dim;
                            }
                            DiffRowKind::Addition | DiffRowKind::Deletion if split => {
                                let changes = &file.split_projection().changes;
                                let block = changes.partition_point(|range| range.end <= row);
                                // A change with rows on both sides is one of lines that were altered.
                                let modified = changes.get(block).is_some_and(|range| {
                                    let projection = file.split_projection();
                                    [DiffSide::Old, DiffSide::New].into_iter().all(|s| {
                                        projection.position(s, range.end as f32) > projection.position(s, range.start as f32)
                                    })
                                });
                                let (back, mark) = change_colors(modified, column.side);
                                let shade = self.shade(shown, (part.index, block));
                                canvas.fill(Rect::new(column.area.x, top, column.area.w, line_height), emphasize(back, mark, shade));
                                let any = shade.any();
                                if any > 0.0 {
                                    let room = Rect::new(column.numbers.x, top, column.numbers.w, line_height);
                                    canvas.fill(room, c().sidebar.mix(mark, 0.2).fade(any));
                                    number_ink = number_ink.mix(c().text_bright, any);
                                }
                                if !modified {
                                    ink = if column.side == DiffSide::Old { c().diff.del_fg } else { c().diff.add_fg };
                                }
                            }
                            DiffRowKind::Addition => {
                                canvas.fill(whole, c().diff.add_bg);
                                ink = c().diff.add_fg;
                            }
                            DiffRowKind::Deletion => {
                                canvas.fill(whole, c().diff.del_bg);
                                ink = c().diff.del_fg;
                            }
                            DiffRowKind::Context => {}
                        }
                        let code = &mut self.code;
                        let font_size = code.font_size;
                        let baseline = top + line_height * 0.5 + font_size * 0.36;
                        for (place, number) in numbers.into_iter().enumerate() {
                            if let Some(value) = number {
                                let text = code.shape(&value.to_string());
                                // Numbers end against the same edge.
                                let right = column.numbers.x + NUMBER_W.min(column.numbers.w) * (place + 1) as f32 - 8.0;
                                canvas.line_colored(right - text.width, baseline, &text, |_| number_ink);
                            }
                        }
                        let sign = match kind {
                            DiffRowKind::Addition => "+",
                            DiffRowKind::Deletion => "−",
                            _ => "",
                        };
                        if !split && !sign.is_empty() {
                            let mark = code.shape(sign);
                            canvas.line_colored(column.numbers.x + NUMBER_W * 2.0 + 4.0, baseline, &mark, |_| ink);
                        }
                        let Some(words) = words else { continue };
                        let line = code.shape(&words);
                        let text = Rect::new(column.text, top, column.area.x + column.area.w - column.text, line_height);
                        canvas.clip(text, |canvas| {
                            let chosen = selection.filter(|s| s.side == column.side);
                            if let Some(span) = chosen.and_then(|s| s.span(&tab.document, split, part.index, row)) {
                                let byte = |at: usize| words.char_indices().nth(at).map_or(words.len(), |(b, _)| b);
                                let (from, to) = (line.x_of(byte(span.start)), line.x_of(byte(span.end)));
                                let spot = Rect::new(column.text - across + from, top, to - from, line_height);
                                canvas.fill(spot, c().selection);
                            }
                            canvas.line_colored(column.text - across, baseline, &line, |_| ink);
                        });
                    }
                    });
                }
            });
            if !split {
                for x in [body.x + NUMBER_W, body.x + NUMBER_W * 2.0 + MARKER_W] {
                    loog_ui::display::rule(canvas, Rect::new(x - 1.0, body.y, 1.0, body.h), c().border);
                }
            }
            self.hits.push(column.area, Hit::DiffColumn(pane, column.side));
        }
    }

    /// The curves that join each block on the old side to it on the new one.
    fn draw_joins(&mut self, canvas: &mut Canvas<'_>, shown: &Shown<'_>, places: &[Placed<'_, '_>], body: Rect) {
        let &Shown { pane, plan, spots, .. } = shown;
        let line_height = self.code.line_height;
        let (left, right) = bridge(spots);
        let (c1, c2) = (left + (right - left) / 3.0, right - (right - left) / 3.0);
        canvas.clip(body, |canvas| {
            for band in bands(places, line_height) {
                let Some(part) = plan.parts.iter().find(|p| p.index == band.section) else { continue };
                let [(a, b), (c_, d)] = band.ends.map(|(top, bottom)| (top, bottom.max(top + 1.0)));
                let old = band.ends[0].1 > band.ends[0].0;
                let new = band.ends[1].1 > band.ends[1].0;
                let side = if new { DiffSide::New } else { DiffSide::Old };
                let (back, mark) = change_colors(old && new, side);
                let shade = self.shade(shown, (part.index, band.block));
                let fill = emphasize(back, mark, shade);
                // On the middle of a pixel, so that a flat stretch stays one line.
                let (a, b, c_, d) = (a.round() + 0.5, b.round() - 0.5, c_.round() + 0.5, d.round() - 0.5);
                let upper = loog_render::Path::new().move_to(left, a).cubic_to((c1, a), (c2, c_), (right, c_));
                let lower = loog_render::Path::new().move_to(right, d).cubic_to((c2, d), (c1, b), (left, b));
                let outline: Vec<(f32, f32)> = upper.parts[0].iter().chain(&lower.parts[0]).copied().collect();
                canvas.clip(band.clip, |canvas| {
                canvas.polygon(&outline, &fill.into());
                let edge = fill.mix(mark, 0.4);
                canvas.stroke_path(&upper, 1.0, edge);
                canvas.stroke_path(&lower, 1.0, edge);
                // A side with no rows of the block shows where they would be.
                if shade.any() > 0.0 {
                    for (column, &(top, bottom)) in spots.iter().zip(&band.ends) {
                        if top == bottom {
                            let mut x = column.numbers.x + 2.0;
                            let end = column.numbers.x + column.numbers.w - 2.0;
                            while x < end {
                                canvas.fill(Rect::new(x, top, 4.0f32.min(end - x), 1.0), mark.fade(shade.any()));
                                x += 7.0;
                            }
                        }
                    }
                }
                });
            }
        });
        for x in [spots[0].numbers.x, left, right, spots[1].numbers.x + spots[1].numbers.w - 1.0] {
            loog_ui::display::rule(canvas, Rect::new(x, body.y, 1.0, body.h), c().border);
        }
        let gutter = Rect::new(spots[0].numbers.x, body.y, spots[1].numbers.x + spots[1].numbers.w - spots[0].numbers.x, body.h);
        self.hits.push(gutter, Hit::DiffChange(pane));
        let grip = Rect::new(spots[0].numbers.x - 3.0, body.y, 6.0, body.h);
        let dragged = self.drag == Some(Drag::DiffSash);
        self.controls.sash(canvas, grip, spots[0].numbers.x + 0.5, false, dragged);
        self.hits.push(grip, Hit::DiffSash);
    }

    /// What each block of the working tree's own diff can have done to it.
    fn draw_blocks(&mut self, canvas: &mut Canvas<'_>, shown: &Shown<'_>, places: &[Placed<'_, '_>], body: Rect) {
        // Blocks read without the spacing cannot be cut out of the files.
        if self.git.ignore_space {
            return;
        }
        let &Shown { pane, plan, spots, scroll, .. } = shown;
        let line_height = self.code.line_height;
        // The place of each block that acts: its file, itself, the button and the box.
        let placed: Vec<(usize, usize, Rect, Rect)> = if plan.split {
            bands(places, line_height)
                .into_iter()
                .filter(|band| band.acts)
                .map(|band| {
                    let [discard, tick] = controls_of(&band, plan, spots, body, scroll, line_height);
                    (band.section, band.block, discard, tick)
                })
                .collect()
        } else {
            let mut placed = Vec::new();
            for shown in places {
                let (part, clip) = (shown.part, shown.clip);
                let file = part.document;
                if file.target != DiffTarget::HeadToWorktree || file.revision.is_some() {
                    continue;
                }
                for (at, (&row, _)) in file.change_starts(false).iter().zip(&file.blocks).enumerate() {
                    let top = shown.origin[0] + row as f32 * line_height;
                    if top < clip.y || top + line_height > clip.y + clip.h + 1.0 {
                        continue;
                    }
                    let discard = Rect::new(body.x + body.w - 16.0 - DISCARD_W, top + 1.0, DISCARD_W, line_height - 2.0);
                    let tick = Rect::new(discard.x - 24.0, top, 20.0, line_height);
                    placed.push((part.index, at, discard, tick));
                }
            }
            placed
        };
        canvas.clip(body, |canvas| {
            for (section, at, discard, tick) in placed {
                let Some(part) = plan.parts.iter().find(|p| p.index == section) else { continue };
                let file = part.document;
                let Some(block) = file.blocks.get(at) else { continue };
                let hit = Hit::DiffDiscard(pane, section, at);
                let key = format!("{pane:?} {section} {at}");
                if plan.split {
                    // The arrow alone: it brightens under the pointer.
                    let over = loog_ui::core::id(&format!("diff discard ink {key}"));
                    let id = loog_ui::core::id(&format!("diff discard {key}"));
                    let on = self.controls.ui.pointed(id, tr("Revert Change"), discard);
                    let over = self.controls.ui.fade(over, channel::HOVER, on, HOVER);
                    let ink = c().text_dim.mix(c().text_bright, over);
                    icons::draw(canvas, icondata::VsArrowLeft, discard.x + 10.0, discard.y + 10.0, 14.0, ink);
                    tooltip(canvas, &mut self.controls.ui, id, discard, Side::Top, tr("Revert Change"), "");
                    self.hits.push(discard, hit);
                } else {
                    self.control(canvas, discard, tr("Discard"), Variant::Secondary, hit);
                }
                // The boxes are those of the diff's own repository, shown or not.
                let choices = self.git.choices_of(&file.repository_root);
                let state = choices.map_or(CheckState::Checked, |choices| choices.block_state(&file.path, false, block));
                let id = loog_ui::core::id(&format!("diff block {key}"));
                let name = if state == CheckState::Checked { tr("Leave out of commit") } else { tr("Include in commit") };
                super::git_panel::tick(canvas, &mut self.controls.ui, id, tick, name, state, true);
                self.controls.named(id, Hit::DiffTick(pane, section, at));
                self.hits.push(tick, Hit::DiffTick(pane, section, at));
            }
        });
    }

    /// A box on each changed line, beside its number: shown under the
    /// pointer, and all down a block that is taken in part.
    fn draw_line_ticks(&mut self, canvas: &mut Canvas<'_>, shown: &Shown<'_>, places: &[Placed<'_, '_>], body: Rect) {
        let &Shown { pane, plan, spots, .. } = shown;
        let line_height = self.code.line_height;
        let mut ticks = Vec::new();
        if self.git.ignore_space {
            return;
        }
        for placed in places {
            let file = placed.part.document;
            if file.target != DiffTarget::HeadToWorktree || file.revision.is_some() {
                continue;
            }
            let choices = self.git.choices_of(&file.repository_root);
            let starts = file.change_starts(plan.split);
            let seen = placed.clip;
            for (at, (&start, block)) in starts.iter().zip(&file.blocks).enumerate() {
                let state = choices.map_or(CheckState::Checked, |choices| choices.block_state(&file.path, false, block));
                for (nth, line) in crate::features::git::commit_selection::lines_of(block).enumerate() {
                    // Removed lines stand in the old column, added in the new.
                    let added = line.new_lines == 1;
                    let (cell, top) = if plan.split {
                        let side = if added { DiffSide::New } else { DiffSide::Old };
                        let row = (start + nth - if added { block.old_lines } else { 0 }) as f32;
                        let top = placed.origin[side_index(side)] + file.split_projection().position(side, row) * line_height;
                        (spots[side_index(side)].numbers, top)
                    } else {
                        let x = body.x + if added { NUMBER_W } else { 0.0 };
                        (Rect::new(x, body.y, NUMBER_W, body.h), placed.origin[0] + (start + nth) as f32 * line_height)
                    };
                    if top < seen.y || top + line_height > seen.y + seen.h + 1.0 {
                        continue;
                    }
                    let taken = choices.is_none_or(|choices| choices.takes_line(&file.path, false, block, &line));
                    let spot = Rect::new(cell.x, top, cell.w.min(18.0), line_height);
                    ticks.push((placed.part.index, at, nth, spot, taken, state == CheckState::Partial));
                }
            }
        }
        canvas.clip(body, |canvas| {
            for (section, at, nth, spot, taken, part) in ticks {
                let id = loog_ui::core::id(&format!("diff line {pane:?} {section} {at} {nth}"));
                let name = if taken { tr("Leave line out of commit") } else { tr("Include line in commit") };
                let look = loog_ui::kit::hot(&mut self.controls.ui, id, name, spot);
                if look.hover || part {
                    let state = if taken { CheckState::Checked } else { CheckState::Unchecked };
                    super::git_panel::tick_face(canvas, &mut self.controls.ui, id, spot, state, true, look);
                }
                self.hits.push(spot, Hit::DiffLine(pane, section, at, nth));
            }
        });
    }

    /// The heading of each file, held at the top while its rows pass under it.
    fn draw_headings(&mut self, canvas: &mut Canvas<'_>, shown: &Shown<'_>, body: Rect) {
        let &Shown { pane, tab, plan, scroll, .. } = shown;
        let line_height = self.code.line_height;
        let height = plan.heading_rows as f32 * line_height;
        let files = tab.document.sections.as_deref().unwrap_or_default();
        let turning = self.git.views.get(&tab.view).and_then(|v| v.turning);
        canvas.clip(body, |canvas| {
            for part in plan.parts.iter().filter(|p| p.heading) {
                let Some(file) = files.get(part.index) else { continue };
                let natural = body.y + part.top as f32 * line_height - scroll;
                let end = body.y + part.end as f32 * line_height - scroll;
                let top = natural.max(body.y.min(end - height));
                if top + height <= body.y || top >= body.y + body.h {
                    continue;
                }
                let bar = Rect::new(body.x, top, body.w - 12.0, height);
                canvas.fill(Rect::new(body.x, top, body.w, height), c().sidebar);
                mark_band(canvas, &mut self.controls.ui, Rect::new(body.x, top, body.w, height));
                loog_ui::display::rule(canvas, Rect::new(body.x, top + height - 1.0, body.w, 1.0), c().border);
                self.hits.push(bar, Hit::DiffHeading(pane, part.index));
                let middle = top + height * 0.5;
                // It turns as soon as it is pressed, ahead of the rows, and
                // says the same in both layouts of a fold.
                let open = turning
                    .filter(|turn| turn.section == part.index)
                    .map_or(!part.closed, |turn| !turn.shutting);
                let arrow = Rect::new(bar.x + 8.0, middle - 8.0, 16.0, 16.0);
                let name = loog_ui::core::id(&format!("diff arrow {pane:?} {}", file.document.path.display()));
                disclosure_of(canvas, &mut self.controls.ui, name, arrow, 13.0, c().text_muted, open);
                let mut right = bar.x + bar.w - 4.0;
                let uncommitted = file.document.target == DiffTarget::HeadToWorktree && file.document.revision.is_none();
                // Where the path starts: after the box that takes the file.
                let mut from = bar.x + 32.0;
                if uncommitted {
                    let untracked = self.is_untracked(&file.document.path);
                    let choices = self.git.choices_of(&file.document.repository_root);
                    let state = choices
                        .map_or(CheckState::Checked, |choices| choices.choice(&file.document.path, untracked).check_state());
                    let id = loog_ui::core::id(&format!("diff file {pane:?} {}", file.document.path.display()));
                    let name = if state == CheckState::Checked { tr("Leave out of commit") } else { tr("Include in commit") };
                    let spot = Rect::new(from - 2.0, middle - 10.0, 20.0, 20.0);
                    super::git_panel::tick(canvas, &mut self.controls.ui, id, spot, name, state, true);
                    self.controls.named(id, Hit::DiffFileTick(pane, part.index));
                    self.hits.push(spot, Hit::DiffFileTick(pane, part.index));
                    from += 24.0;
                }
                {
                    let compact = bar.w < 360.0;
                    for (label, width, hit) in [
                        (
                            if compact { tr("File") } else { tr("Open File") },
                            if compact { 44.0 } else { 76.0 },
                            Some(Hit::DiffOpenFile(pane, part.index)),
                        ),
                        (
                            if compact { tr("Changes") } else { tr("Open Changes") },
                            if compact { 66.0 } else { 100.0 },
                            Some(Hit::DiffOpenChanges(pane, part.index)),
                        ),
                        (
                            tr("Discard"),
                            64.0,
                            (uncommitted && !compact).then_some(Hit::DiffFileDiscard(pane, part.index)),
                        ),
                    ] {
                        let Some(hit) = hit else { continue };
                        right -= width;
                        let spot = Rect::new(right, middle - 11.0, width, 22.0);
                        self.control(canvas, spot, label, Variant::Ghost, hit);
                        right -= 4.0;
                    }
                }
                let stats = if file.loading {
                    "…".into()
                } else if file.document.binary {
                    tr("Binary").into()
                } else {
                    format!("+{}  −{}", file.document.additions(), file.document.deletions())
                };
                if bar.w >= 460.0 {
                    right -= canvas.text_width(11.0, &stats) + 8.0;
                    canvas.text(right, text_top(bar, 11.0), 11.0, c().text_dim, &stats);
                }
                let room = (right - from - 8.0).max(0.0);
                let path = file.document.path.display().to_string();
                canvas.text_fit(from, text_top(bar, UI_SIZE), room, UI_SIZE, c().text, &path);
            }
        });
    }

    /// Holds a block that is pressed, or lets go of the one held; a side of
    /// it that is out of sight is brought in.
    pub(super) fn press_change_block(&mut self, pane: PaneId) {
        self.workspace.core.activate_pane(pane);
        self.focus = Focus::Text;
        if !self.git.link {
            return;
        }
        let (Some(body), Some(tab)) = (self.diff_body(pane), self.diff_tab_of(pane)) else { return };
        let line_height = self.code.line_height;
        let plan = plan_of(&tab.document, tab.overview.as_ref(), self.git.split);
        let spots = columns(body, self.git.split, self.git.ratio, self.code.column);
        let scroll = self.diff_view(tab.view).scroll;
        if !plan.split {
            return;
        }
        let Some(band) = self.band_at(&plan, &spots, body, scroll) else { return };
        let at = (band.section, band.block);
        let (above, below) = (band.clip.y, band.clip.y + band.clip.h);
        let away = band.ends.iter().any(|&(top, bottom)| top >= below || (top < above && bottom <= above));
        let start = plan.parts.iter().find(|p| p.index == band.section).and_then(|part| {
            let rows = part.document.split_projection().changes.get(band.block)?;
            Some((part.body + rows.start) as f32 * line_height)
        });
        let view = self.diff_view(tab.view);
        if view.locked.replace(at) == Some(at) {
            view.locked = None;
        } else if let Some(start) = start.filter(|_| away) {
            view.scroll = (start - body.h / 3.0).max(0.0);
        }
    }

    /// Shows a diff: in the tab that already holds it, or a new one in `pane`.
    pub(super) fn open_diff(&mut self, request: DiffRequest, revision: Option<String>, reveal: Option<PathBuf>, pane: Option<PaneId>) {
        let root = request.repository_root.clone();
        let mut document = DiffDocument::from_unified(root, request.path.clone(), request.target, Default::default());
        document.revision = revision.clone();
        if request.path.as_os_str().is_empty() {
            document.sections = Some(Vec::new());
        }
        let existing = self.workspace.diff_tab_like(&document);
        let view = match existing {
            Some(view) => {
                self.workspace.show_tab(view);
                if let Some(pane) = pane {
                    if let Some(from) = self.workspace.core.pane_of(view).filter(|from| *from != pane) {
                        self.workspace.move_item(from, view, pane, usize::MAX);
                    }
                }
                // Another commit takes over the tab of the one before.
                let other = self.workspace.diff_tab(view).is_some_and(|held| held.revision != revision);
                if other {
                    self.workspace.set_diff_tab(view, document);
                    *self.diff_view(view) = DiffView::default();
                }
                view
            }
            None => {
                let pane = pane.unwrap_or_else(|| self.workspace.active_pane());
                let view = self.workspace.insert_diff_tab(pane, document);
                self.git.views.insert(view, DiffView::default());
                view
            }
        };
        self.focus = Focus::Text;
        self.load_diff(view, request, revision, reveal);
        self.follow_diffs();
        self.reveal_file(view);
    }

    /// Reads what a tab shows, unless it has it already: the poller keeps an
    /// open diff current, and a commit does not change.
    fn load_diff(&mut self, view: ViewId, request: DiffRequest, revision: Option<String>, reveal: Option<PathBuf>) {
        let entries = self.listing(&request, revision.as_deref());
        let first = reveal.as_deref().and_then(|path| {
            diff_loading::first_of(&entries, &request.repository_root, path, revision.is_some())
        });
        let Some(held) = self.workspace.diff_tab(view) else { return };
        let listed = match (&held.sections, &first) {
            (Some(files), Some(first)) => files.iter().find(|file| file.request() == *first).map(|file| file.loading),
            (Some(files), None) => (!files.is_empty()).then_some(false),
            (None, _) => (!held.rows.is_empty() || held.binary).then_some(false),
        };
        let state = self.diff_view(view);
        state.reveal = reveal;
        let mut load = DiffLoad { request, revision, sequence: state.sequence, first, entries };
        match listed {
            Some(waiting) if state.error.is_none() => {
                if waiting && state.loading {
                    self.git.read_next(load, self.waker.clone());
                }
            }
            _ => {
                state.loading = true;
                state.error = None;
                self.git.reads += 1;
                load.sequence = self.git.reads;
                self.diff_view(view).sequence = load.sequence;
                self.git.read(load, self.waker.clone());
            }
        }
    }

    /// The files of an overview, as far as they are known before it is read.
    fn listing(&self, request: &DiffRequest, revision: Option<&str>) -> Vec<ChangeEntry> {
        if !request.path.as_os_str().is_empty() {
            return Vec::new();
        }
        let root = &request.repository_root;
        match revision {
            Some(oid) => self.history.files_of(oid).iter().map(|(_, path)| ChangeEntry {
                request: DiffRequest { repository_root: root.clone(), path: path.clone(), target: DiffTarget::Commit },
                group: ChangeGroup::Commit,
            }).collect(),
            None => self
                .git
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.repository_for_path(root))
                .map_or_else(Vec::new, |repository| repository.change_entries()),
        }
    }

    /// Scrolls a tab to the file it was opened for, once the file is listed.
    pub(super) fn reveal_file(&mut self, view: ViewId) {
        let Some(path) = self.git.views.get(&view).and_then(|v| v.reveal.clone()) else { return };
        let Some(document) = self.workspace.diff_tab(view) else { return };
        let Some(files) = &document.sections else { return };
        let Some(index) = files.iter().position(|file| file.document.path == path) else { return };
        let request = files[index].request();
        let Some(pane) = self.workspace.core.pane_of(view) else { return };
        if self.workspace.core.collapsed_diffs(pane).contains(&request) {
            self.workspace.core.toggle_diff_section(pane, request);
        }
        let Some(tab) = self.diff_tab_of(pane).filter(|tab| tab.view == view) else { return };
        let Some(overview) = &tab.overview else { return };
        let Some(item) = overview.sections.iter().find(|item| item.index == index) else { return };
        let scroll = item.top as f32 * self.code.line_height;
        let state = self.diff_view(view);
        state.scroll = scroll;
        state.reveal = None;
    }

    /// Takes in the diffs that were read, and what the repository's last look
    /// found in those that are open.
    pub(super) fn apply_diffs(&mut self) {
        for read in self.git.take_diffs() {
            // A tab that has asked again since takes only the newer answer.
            let tabs: Vec<ViewId> = self
                .git
                .views
                .iter()
                .filter(|(_, state)| state.sequence == read.sequence)
                .map(|(view, _)| *view)
                .collect();
            for view in tabs {
                match (read.part, &read.document) {
                    (LoadPart::Preview, Ok(document)) => self.replace_diff(view, document.clone()),
                    (LoadPart::File, document) => self.fill_diff_file(view, document),
                    (LoadPart::Whole, Ok(document)) => {
                        let state = self.diff_view(view);
                        state.loading = false;
                        state.error = None;
                        self.replace_diff(view, document.clone());
                    }
                    (_, Err(error)) => {
                        let state = self.diff_view(view);
                        state.loading = false;
                        state.error = Some(error.clone());
                        self.fail_diff_files(view, error);
                    }
                }
                self.reveal_file(view);
            }
        }
        // Comparing is only worth its cost when the repository was looked at.
        let looked = std::mem::take(&mut self.git.fresh);
        for (view, held) in self.workspace.diff_tabs().into_iter().filter(|_| looked) {
            if held.revision.is_some() || self.git.views.get(&view).is_some_and(|v| v.loading) {
                continue;
            }
            let Some(next) = self.git.polled(&held.request()).cloned() else { continue };
            if Arc::ptr_eq(&held, &next) {
                continue;
            }
            if *held == *next {
                // Holding the same one spares the comparison next time.
                self.workspace.set_prepared_diff_tab(view, next);
            } else {
                self.replace_diff(view, next);
            }
        }
        let open: BTreeSet<ViewId> = self.workspace.diff_tabs().into_iter().map(|(view, _)| view).collect();
        if self.git.views.keys().any(|view| !open.contains(view)) {
            self.git.views.retain(|view, _| open.contains(view));
            self.follow_diffs();
        }
    }

    /// Puts one file that was read ahead into its place in the listing.
    fn fill_diff_file(&mut self, view: ViewId, read: &Result<Arc<DiffDocument>, String>) {
        let Some(held) = self.workspace.diff_tab(view) else { return };
        let mut next = (*held).clone();
        let wanted = match read {
            Ok(document) => Some(document.request()),
            Err(_) => None,
        };
        let Some(file) = next.sections.iter_mut().flatten().find(|file| file.loading && Some(file.request()) == wanted) else {
            return;
        };
        if let Ok(document) = read {
            file.document = document.clone();
        }
        file.loading = false;
        self.replace_diff(view, Arc::new(next));
    }

    /// Says why on every file of a listing that was never read.
    fn fail_diff_files(&mut self, view: ViewId, error: &str) {
        let Some(held) = self.workspace.diff_tab(view) else { return };
        if !held.sections.iter().flatten().any(|file| file.loading) {
            return;
        }
        let mut next = (*held).clone();
        next.loading = None;
        for file in next.sections.iter_mut().flatten().filter(|file| file.loading) {
            file.loading = false;
            file.error = Some(error.to_owned());
        }
        self.replace_diff(view, Arc::new(next));
    }

    fn replace_diff(&mut self, view: ViewId, next: Arc<DiffDocument>) {
        let Some(held) = self.workspace.diff_tab(view) else { return };
        if *held == *next {
            return;
        }
        self.keep_diff_place(view, &held, &next);
        // What was selected may no longer be there.
        let state = self.diff_view(view);
        (state.selection, state.at) = (None, None);
        (state.locked, state.turning) = (None, None);
        self.workspace.set_prepared_diff_tab(view, next);
    }

    /// Keeps the file at the top of an overview where it is while the files
    /// above it change length.
    fn keep_diff_place(&mut self, view: ViewId, held: &DiffDocument, next: &DiffDocument) {
        let (Some(old), Some(new)) = (&held.sections, &next.sections) else { return };
        let Some(pane) = self.workspace.core.pane_of(view) else { return };
        let collapsed = self.workspace.core.collapsed_diffs(pane);
        let line_height = self.code.line_height;
        let heading = (HEADING_H / line_height).round().max(1.0) as usize;
        let row = self.git.views.get(&view).map_or(0.0, |v| v.scroll) / line_height;
        let before = held.changes_layout(self.git.split, &collapsed, heading);
        let Some(top) = before.sections.iter().rfind(|s| s.top as f32 <= row) else { return };
        let request = old[top.index].request();
        let after = next.changes_layout(self.git.split, &collapsed, heading);
        if let Some(found) = after.sections.iter().find(|s| new[s.index].request() == request) {
            self.diff_view(view).scroll = (found.top as f32 + row - top.top as f32).max(0.0) * line_height;
        }
    }

    fn follow_diffs(&mut self) {
        let mut diffs: Vec<DiffRequest> = self
            .workspace
            .diff_tabs()
            .into_iter()
            .filter(|(_, held)| held.revision.is_none())
            .map(|(_, held)| held.request())
            .collect();
        diffs.sort();
        diffs.dedup();
        self.git.follow(diffs);
    }

    fn block_of(&self, pane: PaneId, section: usize, at: usize) -> Option<(PathBuf, ChangeBlock, Vec<ChangeBlock>)> {
        let document = self.diff_tab_of(pane)?.document;
        let file = file_of(&document, section)?;
        Some((file.path.clone(), *file.blocks.get(at)?, file.blocks.clone()))
    }

    /// Shows the repository of the diff in `pane`, which a press there is about.
    fn choose_repository_of(&mut self, pane: PaneId) -> Option<PathBuf> {
        let root = self.diff_tab_of(pane)?.document.repository_root.clone();
        self.choose_repository(&root);
        Some(root)
    }

    pub(super) fn tick_block(&mut self, pane: PaneId, section: usize, at: usize) {
        if self.choose_repository_of(pane).is_none() {
            return;
        }
        let Some((path, block, all)) = self.block_of(pane, section, at) else { return };
        self.git.choices.toggle_block(path, false, block, &all);
    }

    /// Reads every open diff again with the spacing left out, or back in.
    pub(super) fn toggle_ignore_space(&mut self) {
        self.git.ignore_space = !self.git.ignore_space;
        if let Ok(service) = crate::infrastructure::git::service() {
            service.set_ignore_space(self.git.ignore_space);
        }
        let tabs: Vec<(ViewId, DiffRequest, Option<String>)> = self
            .workspace
            .diff_tabs()
            .into_iter()
            .map(|(view, held)| {
                let request = DiffRequest {
                    repository_root: held.repository_root.clone(),
                    path: held.path.clone(),
                    target: held.target,
                };
                (view, request, held.revision.clone())
            })
            .collect();
        for (view, request, revision) in tabs {
            let mut blank =
                DiffDocument::from_unified(request.repository_root.clone(), request.path.clone(), request.target, Default::default());
            blank.revision = revision.clone();
            if request.path.as_os_str().is_empty() {
                blank.sections = Some(Vec::new());
            }
            self.workspace.set_diff_tab(view, blank);
            self.load_diff(view, request, revision, None);
        }
        self.git.refresh();
    }

    /// Takes or leaves a changed line, and returns which of the two it did.
    pub(super) fn tick_line(&mut self, pane: PaneId, section: usize, at: usize, nth: usize, take: Option<bool>) -> Option<bool> {
        self.choose_repository_of(pane)?;
        let (path, block, all) = self.block_of(pane, section, at)?;
        let line = crate::features::git::commit_selection::lines_of(&block).nth(nth)?;
        let take = take.unwrap_or_else(|| !self.git.choices.takes_line(&path, false, &block, &line));
        self.git.choices.set_line(path, false, block, line, take, &all);
        Some(take)
    }

    pub(super) fn ask_discard_block(&mut self, pane: PaneId, section: usize, at: usize) {
        let Some(root) = self.choose_repository_of(pane) else { return };
        let Some((path, block, _)) = self.block_of(pane, section, at) else { return };
        if self.unsaved(std::iter::once(path.as_path())) {
            self.tell(Severity::Warning, tr("Save or revert the open editor changes before discarding"));
            return;
        }
        let lines = block.new_lines.max(block.old_lines);
        let message = tr_with(
            "The change to {count} lines in {name} will be lost. This cannot be undone.",
            &[("count", &lines.to_string()), ("name", &file_name(&path))],
        );
        self.dialog = Some(Dialog {
            title: tr("Discard this change?").into(),
            message,
            parts: Vec::new(),
            link: None,
            buttons: vec![
                (tr("Cancel"), Command::Dismiss),
                (tr("Discard"), Command::Git(GitAct::In(root, Box::new(GitAct::DiscardBlock(path, block))))),
            ],
            selected: 0,
        });
    }

    pub(super) fn open_diff_file(&mut self, pane: PaneId, section: usize) {
        let Some(tab) = self.diff_tab_of(pane) else { return };
        let Some(file) = file_of(&tab.document, section) else { return };
        let path = file.repository_root.join(&file.path);
        self.workspace.core.activate_pane(pane);
        self.focus = Focus::Text;
        self.run(Command::Open(path));
    }

    /// One file of the changes in a tab of its own.
    pub(super) fn open_diff_changes(&mut self, pane: PaneId, section: usize) {
        let Some(tab) = self.diff_tab_of(pane) else { return };
        let Some(file) = file_of(&tab.document, section) else { return };
        let request = file.request();
        self.workspace.core.activate_pane(pane);
        match tab.document.revision.clone() {
            // A commit's changes are one tab, brought to the file.
            Some(oid) => {
                let whole = DiffRequest { path: PathBuf::new(), ..request.clone() };
                self.open_diff(whole, Some(oid), Some(request.path), None);
            }
            None => self.open_diff(request, None, None, None),
        }
    }

    pub(super) fn fold_diff(&mut self, pane: PaneId, section: usize) {
        let Some(tab) = self.diff_tab_of(pane) else { return };
        let Some(file) = tab.document.sections.as_ref().and_then(|s| s.get(section)) else { return };
        self.workspace.core.activate_pane(pane);
        let request = file.request();
        let shutting = !tab.collapsed.contains(&request);
        self.workspace.core.toggle_diff_section(pane, request);
        let top = tab
            .overview
            .as_ref()
            .and_then(|o| o.sections.iter().find(|s| s.index == section))
            .map(|s| s.top as f32 * self.code.line_height);
        let view = self.diff_view(tab.view);
        match &mut view.turning {
            Some(turn) if turn.section == section => turn.shutting = shutting,
            _ => {
                // A heading held at the top stays there, over what follows.
                if let Some(top) = top.filter(|&top| shutting && view.scroll > top) {
                    view.scroll = top;
                }
                view.turns = view.turns.wrapping_add(1);
                view.turning = Some(Turning {
                    section,
                    shutting,
                    began_shut: shutting,
                    turn: view.turns,
                    scroll: view.scroll,
                });
            }
        }
        (view.selection, view.locked) = (None, None);
    }

    pub(super) fn fold_all_diffs(&mut self, pane: PaneId) {
        let Some(tab) = self.diff_tab_of(pane) else { return };
        let view = self.diff_view(tab.view);
        (view.selection, view.locked, view.turning) = (None, None, None);
        let files = tab.document.sections.as_deref().unwrap_or_default();
        let shut = files.iter().all(|file| tab.collapsed.contains(&file.request()));
        for file in files {
            if tab.collapsed.contains(&file.request()) == shut {
                self.workspace.core.toggle_diff_section(pane, file.request());
            }
        }
    }

    pub(super) fn set_diff_layout(&mut self, split: bool) {
        if self.git.split == split {
            return;
        }
        self.git.split = split;
        self.keep_git_choices();
        for view in self.git.views.values_mut() {
            // Rows are numbered differently in the two layouts.
            (view.selection, view.at, view.scroll) = (None, None, 0.0);
            (view.locked, view.turning) = (None, None);
        }
    }

    /// Goes to the change after, or before, the one last gone to.
    pub(super) fn step_change(&mut self, pane: PaneId, down: bool) {
        let Some(tab) = self.diff_tab_of(pane) else { return };
        let starts = match &tab.overview {
            Some(overview) => overview.starts.clone(),
            None => Arc::new(tab.document.change_starts(self.git.split).to_vec()),
        };
        if starts.is_empty() {
            return;
        }
        let line_height = self.code.line_height;
        let above = tab.overview.as_ref().map_or(0, |o| o.heading_rows) + 3;
        let state = self.diff_view(tab.view);
        let last = starts.len() - 1;
        let at = match (state.at, down) {
            (None, true) => 0,
            (None, false) => last,
            (Some(at), true) => (at + 1) % starts.len(),
            (Some(at), false) => at.checked_sub(1).unwrap_or(last),
        };
        state.at = Some(at);
        // With a few lines above it, so that the change is read in its place.
        state.scroll = starts[at].saturating_sub(above) as f32 * line_height;
    }

    /// The character of one side under a point.
    fn diff_point(&mut self, pane: PaneId, side: DiffSide, x: f32, y: f32) -> Option<DiffPoint> {
        let line_height = self.code.line_height;
        let unit = self.code.column;
        let body = self.diff_body(pane)?;
        let tab = self.diff_tab_of(pane)?;
        let (split, ratio) = (self.git.split, self.git.ratio);
        let plan = plan_of(&tab.document, tab.overview.as_ref(), split);
        let state = self.diff_view(tab.view);
        let (scroll, across) = (state.scroll, state.scroll_x);
        // The file under the point, or the nearest one when it has left them.
        let places = place(&plan, body, scroll, line_height);
        let away = |p: &Placed<'_, '_>| (p.clip.y - y).max(y - p.clip.y - p.clip.h).max(0.0);
        let under = places.iter().min_by(|a, b| away(a).total_cmp(&away(b)))?;
        let file = under.part.document;
        let count = if split { file.split_projection().rows(side).len() } else { file.rows.len() };
        let compact = ((y - under.origin[if split { side_index(side) } else { 0 }]) / line_height).floor().max(0.0) as usize;
        let compact = compact.min(count.checked_sub(1)?);
        let row = if split { file.split_projection().rows(side).get(compact)? } else { compact };
        let section = under.part.index;
        let column = columns(body, split, ratio, unit).into_iter().find(|one| one.side == side)?;
        let along = x - column.text + across;
        let column = row_text(&tab.document, split, section, row, side).map_or(0, |words| {
            let byte = self.code.shape(&words).offset_at(along);
            words[..byte].chars().count()
        });
        Some(DiffPoint { section, row, column })
    }

    pub(super) fn press_diff(&mut self, pane: PaneId, side: DiffSide, x: f32, y: f32, extend: bool, clicks: u8) {
        self.workspace.core.activate_pane(pane);
        self.focus = Focus::Text;
        let Some(point) = self.diff_point(pane, side, x, y) else { return };
        let Some(tab) = self.diff_tab_of(pane) else { return };
        let split = self.git.split;
        let unit = match clicks {
            0 | 1 => SelectionUnit::Character,
            2 => SelectionUnit::Word,
            _ => SelectionUnit::Line,
        };
        let state = self.diff_view(tab.view);
        let previous = state.selection.filter(|_| extend);
        state.selection = Some(DiffSelection::start(&tab.document, split, pane, side, point, unit, previous.as_ref()));
        self.drag = Some(Drag::DiffText(pane, side));
    }

    pub(super) fn drag_diff(&mut self, pane: PaneId, side: DiffSide, x: f32, y: f32) -> bool {
        let Some(point) = self.diff_point(pane, side, x, y) else { return false };
        let Some(tab) = self.diff_tab_of(pane) else { return false };
        let split = self.git.split;
        let Some(selection) = &mut self.diff_view(tab.view).selection else { return false };
        selection.drag_to(&tab.document, split, point);
        true
    }

    pub(super) fn drag_diff_sash(&mut self, x: f32) -> bool {
        let Some(body) = self.diff_body(self.workspace.active_pane()) else { return false };
        self.git.ratio = ((x - body.x) / body.w.max(1.0)).clamp(0.2, 0.8);
        true
    }

    /// What a copy takes from the diff, when one is in front.
    pub(super) fn copy_diff(&self) -> Option<String> {
        let tab = self.diff_tab_of(self.workspace.active_pane())?;
        let selection = self.git.views.get(&tab.view)?.selection?;
        selection.text(&tab.document, self.git.split, &tab.collapsed)
    }

    pub(super) fn diff_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let pane = self.workspace.active_pane();
        let Some(tab) = self.diff_tab_of(pane) else { return false };
        let line_height = self.code.line_height;
        let page = self.diff_body(pane).map_or(1.0, |body| (body.h / line_height).floor().max(2.0) - 1.0);
        let split = self.git.split;
        let state = self.diff_view(tab.view);
        if mods.ctrl && key == Key::Char('A') {
            state.selection = DiffSelection::all(&tab.document, split, pane, &tab.collapsed);
            return true;
        }
        let lines = match key {
            Key::Up => -1.0,
            Key::Down => 1.0,
            Key::PageUp => -page,
            Key::PageDown => page,
            Key::Home => f32::MIN,
            Key::End => f32::MAX,
            _ => return false,
        };
        state.scroll = (state.scroll + lines * line_height).max(0.0);
        true
    }

    pub(super) fn diff_wheel(&mut self, pane: PaneId, across: f32, down: f32) -> bool {
        let (line_height, unit) = (self.code.line_height, self.code.column);
        let Some(tab) = self.diff_tab_of(pane) else { return false };
        let state = self.diff_view(tab.view);
        state.scroll = (state.scroll + down * line_height * 3.0).max(0.0);
        state.scroll_x = (state.scroll_x + across * unit * 6.0).max(0.0);
        true
    }
}
