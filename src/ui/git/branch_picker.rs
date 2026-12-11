//! Branch picker opened from the title bar's repository badge.
//!
//! Lists the repository's local branches, then its remote-tracking branches,
//! filtered by the query. A query that names no branch offers to create it.
//! Remote branches are refreshed only by the picker's explicit fetch, so
//! opening it is fast and never prompts for credentials.
use crate::features::git::actions::{BranchListing, Checkout};
use crate::features::localization::{tr, tr_with};

use std::collections::BTreeSet;
use std::path::PathBuf;

use std::sync::atomic::{AtomicU64, Ordering};

use lgui::core::{
    CursorIcon, EventPolicy, IconStyle, PointerButton, SemanticRole, Semantics, UiElement,
    UiEventContext, UiEventKind, UiEventPayload, UiFocusHandle, UiId, WheelUnit, clip, precompiled,
};
use lgui::prelude::{Color, Element, ShadowStyle, UiRect, VisualStyle, panel, text};

use crate::features::git::{BranchInfo, OperationKind, WorktreeInfo};
use crate::ui::components::input::{
    self, AccessInputOptions, InputBinding, InputState, InputStyle,
};
use crate::ui::git::commands::{Binding, Command, Snapshot};
use crate::ui::git::state::GitPanelState;
use crate::ui::theme;

pub(crate) const CARD_W: f32 = 420.0;
pub(crate) const PAD: f32 = 6.0;
pub(crate) const TITLE_H: f32 = 26.0;
pub(crate) const INPUT_H: f32 = 26.0;
pub(crate) const ROW_H: f32 = 22.0;
pub(crate) const HEADER_H: f32 = 22.0;
pub(crate) const WORKTREE_H: f32 = 24.0;
pub(crate) const MAX_LIST_H: f32 = ROW_H * 12.0;
pub(crate) const TEXT_MARGIN: f32 = 6.0;

static NEXT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq)]
pub struct BranchPicker {
    pub repository: PathBuf,
    pub repository_name: String,
    /// Left edge of the badge the picker opened from.
    pub anchor_x: f32,
    pub listing: BranchListing,
    pub collapsed_worktrees: BTreeSet<String>,
    /// Index into the selectable rows, valid for `query`.
    pub selected: usize,
    pub scroll: f32,
    /// The filter `selected` and `scroll` were chosen under; any other
    /// filter starts again from the top.
    pub query: String,
    /// Identifies this opening, so a late load cannot fill a newer picker.
    pub sequence: u64,
    /// Whether the terminal had focus when the picker opened.
    pub restore_terminal: bool,
    pub(crate) non_primary_press: bool,
}

impl BranchPicker {
    pub(crate) fn view(&self, query: &str) -> (usize, f32) {
        if self.query == query {
            (self.selected, self.scroll)
        } else {
            (0, 0.0)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Header(&'static str),
    Create(String),
    Branch(BranchInfo),
    Worktree(WorktreeInfo),
}

/// Rows for `query`: a create entry, then local branches (current first),
/// then remote branches, each in Git's most-recent-first order.
pub fn rows(branches: &[BranchInfo], query: &str) -> Vec<Row> {
    let query = query.trim();
    let needle = query.to_lowercase();
    let matches =
        |branch: &&BranchInfo| needle.is_empty() || branch.name.to_lowercase().contains(&needle);
    let mut rows = Vec::new();
    if valid_branch_name(query) && !branches.iter().any(|branch| branch.name == query) {
        rows.push(Row::Create(query.to_owned()));
    }
    let mut local = branches
        .iter()
        .filter(|branch| !branch.remote)
        .filter(matches)
        .collect::<Vec<_>>();
    local.sort_by_key(|branch| !branch.current);
    if !local.is_empty() {
        rows.push(Row::Header(tr("LOCAL")));
        rows.extend(local.into_iter().cloned().map(Row::Branch));
    }
    let remote = branches
        .iter()
        .filter(|branch| branch.remote)
        .filter(matches)
        .collect::<Vec<_>>();
    if !remote.is_empty() {
        rows.push(Row::Header(tr("REMOTE")));
        rows.extend(remote.into_iter().cloned().map(Row::Branch));
    }
    rows
}

/// What choosing `row` does, or `None` when it names the current branch.
pub fn checkout_for(row: &Row, branches: &[BranchInfo]) -> Option<Checkout> {
    match row {
        Row::Header(_) => None,
        Row::Worktree(worktree) => Some(Checkout::OpenWorktree {
            branch: worktree.branch.clone().unwrap_or_else(|| "HEAD".into()),
            path: worktree.path.clone(),
        }),
        Row::Create(name) => Some(Checkout::Create(name.clone())),
        Row::Branch(branch) => checkout_branch(branch, branches),
    }
}

pub(crate) fn checkout_branch(branch: &BranchInfo, branches: &[BranchInfo]) -> Option<Checkout> {
    if !branch.remote {
        return local_checkout(branch);
    }
    // Prefer an existing local branch before creating a tracking branch.
    match tracking_local(branch, branches) {
        Some(local) => local_checkout(local),
        None => Some(Checkout::Track(branch.name.clone())),
    }
}

pub(crate) fn tracking_local<'a>(
    remote: &BranchInfo,
    branches: &'a [BranchInfo],
) -> Option<&'a BranchInfo> {
    let short = remote.name.split_once('/').map(|(_, name)| name);
    branches
        .iter()
        .filter(|branch| !branch.remote)
        .find(|branch| branch.upstream.as_deref() == Some(remote.name.as_str()))
        .or_else(|| {
            branches
                .iter()
                .find(|branch| !branch.remote && Some(branch.name.as_str()) == short)
        })
}

pub(crate) fn branch_worktrees<'a>(
    branch: &BranchInfo,
    branches: &[BranchInfo],
    worktrees: &'a [WorktreeInfo],
) -> Vec<&'a WorktreeInfo> {
    let local = if branch.remote {
        tracking_local(branch, branches)
    } else {
        Some(branch)
    };
    let Some(local) = local else {
        return Vec::new();
    };
    worktrees
        .iter()
        .filter(|worktree| worktree.branch.as_deref() == Some(local.name.as_str()))
        .collect()
}

pub(crate) fn picker_rows(picker: &BranchPicker, query: &str) -> Vec<Row> {
    let branches = picker.listing.branches();
    let worktrees = picker.listing.worktrees();
    rows(branches, query)
        .into_iter()
        .flat_map(|row| {
            let children = if let Row::Branch(branch) = &row {
                if picker.collapsed_worktrees.contains(&branch.name) {
                    Vec::new()
                } else {
                    branch_worktrees(branch, branches, worktrees)
                        .into_iter()
                        .cloned()
                        .map(Row::Worktree)
                        .collect()
                }
            } else {
                Vec::new()
            };
            std::iter::once(row).chain(children)
        })
        .collect()
}

pub(crate) fn toggle_worktrees(state: &Binding, branch: String, index: usize) {
    state.update(move |app| {
        let query = app.ui.branch_picker_input.text().to_owned();
        if let Some(picker) = app.ui.branch_picker.as_mut() {
            if !picker.collapsed_worktrees.insert(branch.clone()) {
                picker.collapsed_worktrees.remove(&branch);
            }
            picker.selected = index;
            picker.query = query;
        }
    });
}

pub(crate) fn local_checkout(branch: &BranchInfo) -> Option<Checkout> {
    if branch.current {
        None
    } else if let Some(path) = &branch.worktree_path {
        Some(Checkout::OpenWorktree {
            branch: branch.name.clone(),
            path: path.clone(),
        })
    } else {
        Some(Checkout::Switch(branch.name.clone()))
    }
}

/// An occupied branch must be opened in its existing worktree instead.
pub(crate) fn worktree_checkout_for(row: &Row, branches: &[BranchInfo]) -> Option<Checkout> {
    checkout_for(row, branches)
        .filter(|checkout| !matches!(checkout, Checkout::OpenWorktree { .. }))
}

/// A conservative subset of `git check-ref-format`; Git reports the rest.
pub(crate) fn valid_branch_name(name: &str) -> bool {
    !name.is_empty()
        && name != "@"
        && !name.starts_with(['-', '/', '.'])
        && !name.ends_with(['/', '.'])
        && !name.ends_with(".lock")
        && !name.contains("..")
        && !name.contains("//")
        && !name.contains("@{")
        && !name.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        })
}

pub(crate) fn row_height(row: &Row) -> f32 {
    match row {
        Row::Header(_) => HEADER_H,
        Row::Create(_) | Row::Branch(_) => ROW_H,
        Row::Worktree(_) => WORKTREE_H,
    }
}

/// Indices of the rows that can be selected.
pub(crate) fn selectable(rows: &[Row]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, row)| !matches!(row, Row::Header(_)))
        .map(|(index, _)| index)
        .collect()
}

pub(crate) struct ListLayout {
    tops: Vec<f32>,
    content_h: f32,
    view_h: f32,
}

pub(crate) fn layout(rows: &[Row]) -> ListLayout {
    let mut tops = Vec::with_capacity(rows.len());
    let mut y = 0.0;
    for row in rows {
        tops.push(y);
        y += row_height(row);
    }
    ListLayout {
        tops,
        content_h: y,
        view_h: y.min(MAX_LIST_H),
    }
}

impl ListLayout {
    pub(crate) fn max_scroll(&self) -> f32 {
        (self.content_h - self.view_h).max(0.0)
    }

    /// `scroll` adjusted so row `index` is visible, with its section header
    /// when the header directly precedes it.
    pub(crate) fn reveal(&self, rows: &[Row], index: usize, scroll: f32) -> f32 {
        let top = if index > 0 && matches!(rows[index - 1], Row::Header(_)) {
            self.tops[index - 1]
        } else {
            self.tops[index]
        };
        let bottom = self.tops[index] + row_height(&rows[index]);
        let scroll = if top < scroll {
            top
        } else if bottom > scroll + self.view_h {
            bottom - self.view_h
        } else {
            scroll
        };
        scroll.clamp(0.0, self.max_scroll())
    }
}

/// Move the selection by `delta` items, wrapping at either end.
pub fn move_selection(app: &mut GitPanelState, delta: isize) {
    let query = app.ui.branch_picker_input.text().to_owned();
    let Some(picker) = app.ui.branch_picker.as_mut() else {
        return;
    };
    let rows = picker_rows(picker, &query);
    let items = selectable(&rows);
    if items.is_empty() {
        return;
    }
    let (selected, scroll) = picker.view(&query);
    let next = (selected as isize + delta).rem_euclid(items.len() as isize) as usize;
    picker.scroll = layout(&rows).reveal(&rows, items[next], scroll);
    picker.selected = next;
    picker.query = query;
}

/// Open the picker for the active repository; without one, show Source
/// Control, which explains how to get one.
pub fn open(state: &Binding, store: &Snapshot, anchor_x: f32) {
    let Some(repository) = store
        .get()
        .active()
        .map(|repository| repository.worktree_root.clone())
    else {
        state.dispatch(Command::ShowSourceControl);
        return;
    };
    let sequence = NEXT_SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1;
    let repository_name = repository.file_name().map_or_else(
        || crate::ui::display_path(&repository),
        |name| name.to_string_lossy().into_owned(),
    );
    let picker_repository = repository.clone();
    let restore_terminal = state.frame().terminal_focused;
    state.update(move |app| {
        app.ui.branch_picker_input = InputState::default();
        app.ui.branch_picker = Some(BranchPicker {
            repository: picker_repository,
            repository_name,
            anchor_x,
            listing: BranchListing::Loading,
            collapsed_worktrees: BTreeSet::new(),
            selected: 0,
            scroll: 0.0,
            query: String::new(),
            sequence,
            restore_terminal,
            non_primary_press: false,
        });
    });
    {
        state.dispatch(Command::LoadBranches {
            repository,
            sequence,
        });
    };
}

/// Choose the selected row. Returns whether the picker was open.
pub fn confirm(state: &Binding, store: &Snapshot) -> bool {
    choose(state, store, None)
}

/// Choose item `index`, or the selected item without one.
pub(crate) fn choose(state: &Binding, _store: &Snapshot, index: Option<usize>) -> bool {
    let app = state.get();
    let Some(picker) = app.ui.branch_picker else {
        return false;
    };
    let query = app.ui.branch_picker_input.text();
    let branches = picker.listing.branches();
    let rows = picker_rows(&picker, query);
    let index = index.unwrap_or_else(|| picker.view(query).0);
    let Some(row) = selectable(&rows).get(index).map(|&row| &rows[row]) else {
        return true;
    };
    if let Row::Branch(branch) = row
        && !branch_worktrees(branch, branches, picker.listing.worktrees()).is_empty()
    {
        toggle_worktrees(state, branch.name.clone(), index);
        return true;
    }
    let checkout = checkout_for(row, branches);
    state.update(|app| app.ui.branch_picker = None);
    if let Some(checkout) = checkout {
        state.dispatch(Command::Checkout {
            root: picker.repository.to_path_buf(),
            checkout,
            mode: crate::features::git::actions::StashMode::Refuse,
        });
    }
    true
}

pub(crate) fn measure(s: &str, size: f32, weight: i32) -> f32 {
    crate::ui::tabs::measure(s, size, weight)
}

pub(crate) fn icon(id: impl Into<UiId>, key: &'static str, rect: UiRect, color: Color) -> Element {
    precompiled(UiElement::icon(id.into(), rect, key).icon_style(IconStyle::new(color)))
}

/// The card's surface: it eats non-primary presses and scrolls on the wheel.
fn picker_surface(card: UiRect, sequence: u64, max_scroll: f32, state: &Binding) -> Element {
    let press_state = state.clone();
    let click_state = state.clone();
    let wheel_state = state.clone();
    theme::bordered(card, theme::c().surface, theme::c().border, 6.0, 1.0)
        .shadow(
            ShadowStyle::new(Color::BLACK)
                .alpha(theme::c().shadow_alpha)
                .offset(0.0, 2.0)
                .blur(3.0),
        )
        .event_policy(EventPolicy::INTERACTIVE)
        // lgui's click event omits the mouse button. Carry it across a render
        // between press and click without invalidating the picker.
        .on_event_capture(UiEventKind::PointerDown, move |cx, payload| {
            if let UiEventPayload::PointerDown { button, .. } = payload {
                let non_primary = *button != PointerButton::Left;
                press_state.try_update(|app| {
                    if let Some(picker) = &mut app.ui.branch_picker
                        && picker.sequence == sequence
                    {
                        picker.non_primary_press = non_primary;
                    }
                    false
                });
                if non_primary {
                    cx.prevent_default();
                    cx.stop_propagation();
                }
            }
        })
        .on_click_capture(move |cx| {
            let mut non_primary = false;
            click_state.try_update(|app| {
                if let Some(picker) = &mut app.ui.branch_picker
                    && picker.sequence == sequence
                {
                    non_primary = std::mem::take(&mut picker.non_primary_press);
                }
                false
            });
            if non_primary {
                cx.prevent_default();
                cx.stop_propagation();
            }
        })
        .on_event(UiEventKind::Wheel, move |_cx, payload| {
            if let UiEventPayload::Wheel { delta } = payload {
                let step = match delta.unit {
                    WheelUnit::Lines => delta.y * ROW_H * 3.0,
                    WheelUnit::Pixels => delta.y,
                };
                wheel_state.update(move |app| {
                    let query = app.ui.branch_picker_input.text().to_owned();
                    if let Some(picker) = app.ui.branch_picker.as_mut() {
                        let (selected, scroll) = picker.view(&query);
                        picker.selected = selected;
                        picker.scroll = (scroll - step).clamp(0.0, max_scroll);
                        picker.query = query;
                    }
                });
            }
        })
}

/// Title: what the picker does, the repository it acts on, and fetch.
fn title_bar(
    title: UiRect,
    repository_name: &str,
    state: &Binding,
    store: &Snapshot,
) -> Vec<Element> {
    let mut out = Vec::new();
    let title_label = tr("Switch Branch");
    let title_w = measure(title_label, theme::UI_SIZE, 600) + TEXT_MARGIN;
    out.push(
        text(
            UiRect::new(title.left, title.top, title.left + title_w, title.bottom),
            title_label,
            theme::sans_semibold(theme::c().text_bright, theme::UI_SIZE),
        )
        .into(),
    );
    let operation = store.get().operation;
    let fetching = operation
        .as_ref()
        .is_some_and(|operation| operation.kind == OperationKind::Fetch);
    let fetch_rect = UiRect::new(
        title.right - 24.0,
        title.top + 1.0,
        title.right,
        title.bottom - 1.0,
    );
    let repository_right = if fetching {
        let label = tr("Fetching…");
        let width = measure(label, theme::SMALL, 400) + TEXT_MARGIN;
        out.push(
            text(
                UiRect::new(title.right - width, title.top, title.right, title.bottom),
                label,
                theme::mono_right(theme::c().text_dim, theme::SMALL),
            )
            .into(),
        );
        title.right - width - 8.0
    } else {
        out.push(fetch_button(fetch_rect, operation.is_none(), state));
        fetch_rect.left - 6.0
    };
    out.push(
        text(
            UiRect::new(
                title.left + title_w + 8.0,
                title.top,
                repository_right,
                title.bottom,
            ),
            repository_name.to_owned(),
            theme::mono_right(theme::c().text_dim, theme::SMALL),
        )
        .into(),
    );
    out
}

fn fetch_button(fetch_rect: UiRect, enabled: bool, state: &Binding) -> Element {
    let fetch_state = state.clone();
    panel(fetch_rect, VisualStyle::default().radius(4.0))
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics(Semantics::new(SemanticRole::Button).name(tr("Fetch from remotes")))
        .cursor(if enabled {
            CursorIcon::Pointer
        } else {
            CursorIcon::NotAllowed
        })
        .on_click(move || {
            if enabled {
                fetch_state.dispatch(Command::FetchBranches);
            }
        })
        .child(icon(
            "branch-picker.fetch",
            "refresh",
            theme::icon_rect(fetch_rect),
            if enabled {
                theme::c().text_muted
            } else {
                theme::c().text_ghost
            },
        ))
}

/// The filter box with its icon and input.
fn filter_field(
    field: UiRect,
    state: &Binding,
    input_focus: UiFocusHandle,
    input_id: UiId,
) -> [Element; 3] {
    let search_icon = UiRect::new(
        field.left + 7.0,
        field.top + (INPUT_H - 12.0) / 2.0,
        field.left + 19.0,
        field.top + (INPUT_H + 12.0) / 2.0,
    );
    [
        theme::bordered(field, theme::c().bg, theme::c().accent, 4.0, 1.0),
        icon(
            "branch-picker.search",
            "search",
            search_icon,
            theme::c().text_dim,
        ),
        input::render_access(
            UiRect::new(
                field.left + 22.0,
                field.top + 1.0,
                field.right - 4.0,
                field.bottom - 1.0,
            ),
            input_id,
            input_focus,
            InputBinding::new_access(state.panel.clone(), filter_state, filter_state_mut),
            AccessInputOptions {
                label: tr("Branch name"),
                placeholder: tr("Filter branches, or type a name to create one"),
                style: InputStyle {
                    text: theme::mono(theme::c().text, theme::UI_SIZE),
                    placeholder: theme::mono(theme::c().text_faint, theme::UI_SIZE),
                    caret: theme::c().text,
                    selection: theme::c().selection,
                },
                on_submit: None,
                on_cancel: None,
                on_blur: None,
            },
        ),
    ]
}

/// The scrolling list of the picker: headers and the rows in sight.
struct PickerList<'a> {
    picker: &'a BranchPicker,
    rows: &'a [Row],
    list: &'a ListLayout,
    list_rect: UiRect,
    scroll: f32,
    selected_row: Option<usize>,
    /// No repository operation is running.
    idle: bool,
    state: &'a Binding,
    store: &'a Snapshot,
}

impl PickerList<'_> {
    fn render(&self) -> Element {
        let picker = self.picker;
        let branches = picker.listing.branches();
        let worktrees = picker.listing.worktrees();
        let (list_rect, scroll) = (self.list_rect, self.scroll);
        let head_label = branches
            .iter()
            .find(|branch| branch.current)
            .map_or("HEAD", |branch| branch.name.as_str())
            .to_owned();
        let mut viewport_list = clip(list_rect, 0.0, -scroll);
        // Numbers the rows that are not headers, in order.
        let mut item_numbers = 0usize..;
        for (index, row) in self.rows.iter().enumerate() {
            let top = list_rect.top + self.list.tops[index];
            let row_rect = UiRect::new(list_rect.left, top, list_rect.right, top + row_height(row));
            let visible = row_rect.bottom >= list_rect.top + scroll
                && row_rect.top <= list_rect.bottom + scroll;
            let Row::Header(label) = row else {
                let item = item_numbers.next().unwrap_or_default();
                if visible {
                    let attached = match row {
                        Row::Branch(branch) => branch_worktrees(branch, branches, worktrees).len(),
                        _ => 0,
                    };
                    let expanded = match row {
                        Row::Branch(branch) => !picker.collapsed_worktrees.contains(&branch.name),
                        _ => false,
                    };
                    let checkout = worktree_checkout_for(row, branches)
                        .filter(|_| self.idle && (attached == 0 || !matches!(row, Row::Branch(_))));
                    viewport_list = viewport_list.child(item_row(
                        row_rect,
                        row,
                        item,
                        self.selected_row == Some(index),
                        RowRepo {
                            head: &head_label,
                            repository: &picker.repository,
                            worktree_count: attached,
                            expanded,
                            main_worktree: worktrees
                                .first()
                                .map(|worktree| worktree.path.as_path()),
                            worktree_checkout: checkout,
                        },
                        self.state.clone(),
                        self.store.clone(),
                    ));
                }
                continue;
            };
            if visible {
                viewport_list = viewport_list.child(text(
                    UiRect::new(
                        row_rect.left + 10.0,
                        row_rect.top + 2.0,
                        row_rect.right - 10.0,
                        row_rect.bottom,
                    ),
                    *label,
                    theme::mono_bold(theme::c().text_dim, theme::SMALL).tracking(0.8),
                ));
            }
        }
        viewport_list
    }
}

fn picker_card(viewport: UiRect, edge: f32, above: bool, anchor_x: f32, list_h: f32) -> UiRect {
    let card_h = PAD + TITLE_H + INPUT_H + PAD + list_h + PAD;
    let card_w = CARD_W.min(viewport.width() - 16.0).max(0.0);
    let left = anchor_x.clamp(
        viewport.left + 8.0,
        (viewport.right - 8.0 - card_w).max(viewport.left + 8.0),
    );
    let top = if above {
        (edge - 4.0 - card_h).max(viewport.top + 4.0)
    } else {
        edge + 4.0
    };
    UiRect::new(left, top, left + card_w, top + card_h)
}

/// The picker card, dropped down below an edge at `edge`, or lifted above it when `above`: the
/// status bar's branch opens it above the bar.
/// Where the picker card opens: below the edge at `edge`, or above it when `above`.
pub struct Placement {
    pub edge: f32,
    pub above: bool,
}

/// The picker's search field: its focus handle and id.
pub struct PickerField {
    pub focus: UiFocusHandle,
    pub id: UiId,
}

pub fn render(
    viewport: UiRect,
    placement: Placement,
    picker: &BranchPicker,
    query: &str,
    state: Binding,
    store: Snapshot,
    field: PickerField,
) -> Element {
    let Placement { edge, above } = placement;
    let PickerField {
        focus: input_focus,
        id: input_id,
    } = field;
    let rows = picker_rows(picker, query);
    let items = selectable(&rows);
    let list = layout(&rows);
    let (selected, scroll) = picker.view(query);
    let selected_row = items.get(selected).copied();
    let scroll = scroll.clamp(0.0, list.max_scroll());
    let message = match &picker.listing {
        BranchListing::Loading => Some(tr("Loading branches…").to_owned()),
        BranchListing::Failed(error) => Some(error.clone()),
        BranchListing::Ready { .. } if rows.is_empty() => Some(tr("No branches match.").to_owned()),
        BranchListing::Ready { .. } => None,
    };
    let list_h = if message.is_some() {
        ROW_H
    } else {
        list.view_h
    };
    let card = picker_card(viewport, edge, above, picker.anchor_x, list_h);

    // Invisible backdrop: a press outside the card closes the picker.
    let close_state = state.clone();
    let overlay = panel(viewport, VisualStyle::default())
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down_with_button(move |_cx, pointer, _button| {
            if !card.contains(pointer.point) {
                close_state.update(|app| app.ui.branch_picker = None);
            }
        });

    let mut surface = picker_surface(card, picker.sequence, list.max_scroll(), &state);

    let title = UiRect::new(
        card.left + PAD + 4.0,
        card.top + PAD,
        card.right - PAD,
        card.top + PAD + TITLE_H,
    );
    for element in title_bar(title, &picker.repository_name, &state, &store) {
        surface = surface.child(element);
    }

    let field = UiRect::new(
        card.left + PAD,
        title.bottom,
        card.right - PAD,
        title.bottom + INPUT_H,
    );
    for element in filter_field(field, &state, input_focus, input_id) {
        surface = surface.child(element);
    }

    let list_rect = UiRect::new(
        card.left + 1.0,
        field.bottom + PAD,
        card.right - 1.0,
        field.bottom + PAD + list_h,
    );
    if let Some(message) = message {
        surface = surface.child(text(
            UiRect::new(
                list_rect.left + 10.0,
                list_rect.top,
                list_rect.right - 10.0,
                list_rect.bottom,
            ),
            message,
            theme::sans(theme::c().text_dim, theme::UI_SIZE),
        ));
        return overlay.child(surface);
    }

    let view = PickerList {
        picker,
        rows: &rows,
        list: &list,
        list_rect,
        scroll,
        selected_row,
        idle: store.get().operation.is_none(),
        state: &state,
        store: &store,
    };
    let viewport_list = view.render();
    surface = surface.child(viewport_list);
    overlay.child(surface)
}

/// The icon, label, secondary text and current-ness of a create or branch row.
fn branch_item_parts(
    row: &Row,
    head: &str,
    worktree_count: usize,
) -> (&'static str, String, String, bool) {
    match row {
        Row::Create(name) => (
            "plus",
            tr_with("Create branch {name}", &[("name", name)]),
            tr_with("from {head}", &[("head", head)]),
            false,
        ),
        Row::Branch(branch) if branch.remote => (
            "cloud",
            branch.name.clone(),
            if worktree_count > 0 {
                format!(
                    "{worktree_count} worktree{}",
                    if worktree_count == 1 { "" } else { "s" }
                )
            } else {
                String::new()
            },
            false,
        ),
        Row::Branch(branch) => (
            if branch.current {
                "check"
            } else {
                "git-branch"
            },
            branch.name.clone(),
            if worktree_count > 0 {
                format!(
                    "{worktree_count} worktree{}",
                    if worktree_count == 1 { "" } else { "s" }
                )
            } else {
                branch.upstream.clone().unwrap_or_default()
            },
            branch.current,
        ),
        Row::Header(_) | Row::Worktree(_) => unreachable!("not branch items"),
    }
}

/// The right end of a branch row: its actions, metadata and what is left for the label.
struct ItemTrailing {
    action_rect: UiRect,
    tag_rect: UiRect,
    meta: String,
    meta_w: f32,
    label_right: f32,
    label: String,
}

impl ItemTrailing {
    fn new(rect: UiRect, meta: String, label: String, has_action: bool, has_tag: bool) -> Self {
        let action_w = super::action_button::width("New Worktree");
        let trailing_right = rect.right - 10.0;
        let action_rect = UiRect::new(
            trailing_right - action_w,
            rect.top + 2.0,
            trailing_right,
            rect.bottom - 2.0,
        );
        let tag_right = if has_action {
            action_rect.left - 6.0
        } else {
            trailing_right
        };
        let tag_rect = UiRect::new(
            tag_right - super::action_button::width("New Tag"),
            rect.top + 2.0,
            tag_right,
            rect.bottom - 2.0,
        );
        let meta = if has_action || has_tag {
            String::new()
        } else {
            meta
        };
        let meta_w = if meta.is_empty() {
            0.0
        } else {
            (measure(&meta, theme::SMALL, 400) + TEXT_MARGIN).min(rect.width() * 0.58)
        };
        let meta =
            crate::ui::tabs::ellipsize(&meta, (meta_w - TEXT_MARGIN).max(0.0), theme::SMALL, 400);
        let label_right = if has_tag {
            tag_rect.left - 8.0
        } else if has_action {
            action_rect.left - 8.0
        } else {
            trailing_right - meta_w - 8.0
        }
        .max(rect.left + 50.0);
        let label = crate::ui::tabs::ellipsize(
            &label,
            (label_right - rect.left - 50.0 - TEXT_MARGIN).max(0.0),
            theme::UI_SIZE,
            400,
        );
        Self {
            action_rect,
            tag_rect,
            meta,
            meta_w,
            label_right,
            label,
        }
    }
}

/// What a picker row knows about the repository: the checked-out branch, its worktrees and the checkout action.
pub(crate) struct RowRepo<'a> {
    pub head: &'a str,
    pub repository: &'a std::path::Path,
    pub worktree_count: usize,
    pub expanded: bool,
    pub main_worktree: Option<&'a std::path::Path>,
    pub worktree_checkout: Option<Checkout>,
}

pub(crate) fn item_row(
    rect: UiRect,
    row: &Row,
    index: usize,
    selected: bool,
    repo: RowRepo<'_>,
    state: Binding,
    store: Snapshot,
) -> Element {
    let RowRepo {
        head,
        repository,
        worktree_count,
        expanded,
        main_worktree,
        worktree_checkout,
    } = repo;
    if let Row::Worktree(worktree) = row {
        return worktree_item(
            rect,
            worktree,
            index,
            selected,
            Repo {
                repository,
                main_worktree,
            },
            state,
            store,
        );
    }
    let (key, label, meta, current) = branch_item_parts(row, head, worktree_count);
    let mut item = branch_item_panel(rect, &label, selected, index, &state, &store);
    for element in branch_item_icons(
        rect,
        index,
        key,
        current,
        selected,
        worktree_count,
        expanded,
    ) {
        item = item.child(element);
    }
    // Secondary actions live on the selected branch row, in the same
    // trailing slot as its metadata. They never add another list item.
    let action = worktree_checkout.filter(|_| selected);
    let tag_action = match row {
        Row::Branch(branch)
            if selected && !branch.oid.is_empty() && store.get().operation.is_none() =>
        {
            Some(branch.clone())
        }
        _ => None,
    };
    let trailing = ItemTrailing::new(rect, meta, label, action.is_some(), tag_action.is_some());
    item = item.child(text(
        UiRect::new(
            rect.left + 50.0,
            rect.top,
            trailing.label_right,
            rect.bottom,
        ),
        trailing.label.clone(),
        theme::mono(
            if selected {
                theme::c().text_bright
            } else {
                theme::c().text
            },
            theme::UI_SIZE,
        ),
    ));
    if !trailing.meta.is_empty() {
        item = item.child(text(
            UiRect::new(
                rect.right - 10.0 - trailing.meta_w,
                rect.top,
                rect.right - 10.0,
                rect.bottom,
            ),
            trailing.meta.clone(),
            theme::mono_right(theme::c().text_dim, theme::SMALL),
        ));
    }
    for element in branch_row_actions(index, repository, &trailing, action, tag_action, &state) {
        item = item.child(element);
    }
    item
}

/// The New Worktree and New Tag buttons of the selected branch row.
fn branch_row_actions(
    index: usize,
    repository: &std::path::Path,
    trailing: &ItemTrailing,
    action: Option<Checkout>,
    tag_action: Option<BranchInfo>,
    state: &Binding,
) -> Vec<Element> {
    let mut out = Vec::new();
    if let Some(checkout) = action {
        let repository = repository.to_path_buf();
        let name = tr_with(
            "Check out {target} in a new worktree",
            &[("target", &checkout.target().to_string())],
        );
        let state = state.clone();
        out.push(super::action_button::render(
            trailing.action_rect,
            format!("branch-picker.worktree-{index}"),
            tr("New Worktree"),
            name,
            move || {
                state.dispatch(Command::RequestCreateWorktree {
                    repository: repository.clone(),
                    checkout: checkout.clone(),
                });
            },
        ));
    }
    if let Some(branch) = tag_action {
        let repository = repository.to_path_buf();
        let name = tr_with("Create tag from {name}", &[("name", &branch.name)]);
        let state = state.clone();
        out.push(super::action_button::render(
            trailing.tag_rect,
            format!("branch-picker.tag-{index}"),
            tr("New Tag"),
            name,
            move || {
                state.dispatch(Command::RequestCreateTag {
                    root: repository.clone(),
                    branch: Some(branch.name.clone()),
                    target: branch.oid.clone(),
                });
            },
        ));
    }
    out
}

/// The row's panel: it selects on hover and chooses on click.
fn branch_item_panel(
    rect: UiRect,
    label: &str,
    selected: bool,
    index: usize,
    state: &Binding,
    store: &Snapshot,
) -> Element {
    let hover_state = state.clone();
    let click_state = state.clone();
    let click_store = store.clone();
    panel(
        rect,
        if selected {
            VisualStyle::filled(theme::c().selection)
        } else {
            VisualStyle::default()
        },
    )
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(Semantics::new(SemanticRole::Button).name(label.to_owned()))
    .cursor(CursorIcon::Pointer)
    .on_event(UiEventKind::PointerMove, move |_cx, _payload| {
        select_hovered(&hover_state, index);
    })
    .on_click(move || {
        choose(&click_state, &click_store, Some(index));
    })
}

/// The branch icon and, with worktrees below it, the fold chevron.
fn branch_item_icons(
    rect: UiRect,
    index: usize,
    key: &'static str,
    current: bool,
    selected: bool,
    worktree_count: usize,
    expanded: bool,
) -> Vec<Element> {
    let icon_color = if current {
        theme::c().accent
    } else if selected {
        theme::c().text
    } else {
        theme::c().text_muted
    };
    let mut icons = vec![icon(
        UiId::owned(format!("branch-picker.row-icon-{index}")),
        key,
        UiRect::new(
            rect.left + 28.0,
            rect.top + (rect.height() - 14.0) / 2.0,
            rect.left + 42.0,
            rect.top + (rect.height() + 14.0) / 2.0,
        ),
        icon_color,
    )];
    if worktree_count > 0 {
        icons.push(icon(
            UiId::owned(format!("branch-picker.chevron-{index}")),
            if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            },
            UiRect::new(
                rect.left + 10.0,
                rect.top + 5.0,
                rect.left + 22.0,
                rect.bottom - 5.0,
            ),
            theme::c().text_dim,
        ));
    }
    icons
}

pub(crate) fn select_hovered(state: &Binding, index: usize) {
    // Moves over a row button stop at the button, so this one is over the row itself.
    super::hover::set(state, None);
    state.try_update(move |app| {
        let query = app.ui.branch_picker_input.text().to_owned();
        let Some(picker) = app.ui.branch_picker.as_mut() else {
            return false;
        };
        let (selected, scroll) = picker.view(&query);
        if selected == index && picker.query == query {
            return false;
        }
        picker.selected = index;
        picker.scroll = scroll;
        picker.query = query;
        true
    });
}

#[derive(Clone, Copy)]
pub(crate) enum WorktreeAction {
    Open,
    Add,
    Delete,
}

/// The actions a worktree row offers while it is selected.
fn worktree_actions(
    selected: bool,
    deletable: bool,
) -> Vec<(WorktreeAction, &'static str, &'static str)> {
    let mut actions = Vec::new();
    if selected {
        actions.push((WorktreeAction::Open, "worktree-open", tr("Open Worktree")));
        actions.push((
            WorktreeAction::Add,
            "plus",
            tr("Add Worktree to Workspace"),
        ));
        if deletable {
            actions.push((WorktreeAction::Delete, "trash", tr("Delete Worktree")));
        }
    }
    actions
}

/// A worktree row's panel with the tree guide lines that tie it to its branch.
fn worktree_item_panel(
    rect: UiRect,
    worktree: &WorktreeInfo,
    index: usize,
    selected: bool,
    state: &Binding,
    store: &Snapshot,
) -> Element {
    let hover_state = state.clone();
    let click_state = state.clone();
    let click_store = store.clone();
    panel(
        rect,
        if selected {
            VisualStyle::filled(theme::c().active_line)
        } else {
            VisualStyle::default()
        },
    )
    .key(format!("branch-picker.worktree-path-{index}"))
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(Semantics::new(SemanticRole::Button).name(tr_with(
        "Open worktree {path}",
        &[("path", &crate::ui::display_path(&worktree.path))],
    )))
    .cursor(CursorIcon::Pointer)
    .on_event(UiEventKind::PointerMove, move |_, _| {
        select_hovered(&hover_state, index)
    })
    .on_click(move || {
        choose(&click_state, &click_store, Some(index));
    })
    .child(panel(
        UiRect::new(rect.left + 34.0, rect.top, rect.left + 35.0, rect.bottom),
        VisualStyle::filled(theme::c().border),
    ))
    .child(panel(
        UiRect::new(
            rect.left + 35.0,
            rect.top + WORKTREE_H / 2.0,
            rect.left + 50.0,
            rect.top + WORKTREE_H / 2.0 + 1.0,
        ),
        VisualStyle::filled(theme::c().border),
    ))
}

/// The repository a worktree row belongs to and its main worktree.
pub(crate) struct Repo<'a> {
    pub repository: &'a std::path::Path,
    pub main_worktree: Option<&'a std::path::Path>,
}

pub(crate) fn worktree_item(
    rect: UiRect,
    worktree: &WorktreeInfo,
    index: usize,
    selected: bool,
    repo: Repo<'_>,
    state: Binding,
    store: Snapshot,
) -> Element {
    let Repo {
        repository,
        main_worktree,
    } = repo;
    let current = worktree.path == repository;
    let locked = worktree.locked.is_some();
    let deletable = !current
        && main_worktree != Some(worktree.path.as_path())
        && !locked
        && store.get().operation.is_none();
    let actions = worktree_actions(selected, deletable);
    let status = match (current, locked) {
        (true, true) => tr("Current / Locked"),
        (true, false) => tr("Current"),
        (false, true) => tr("Locked"),
        (false, false) => "",
    };
    let buttons_right = rect.right - 10.0;
    let buttons_left = buttons_right - actions.len() as f32 * 20.0;
    let status_w = if status.is_empty() {
        0.0
    } else {
        measure(status, theme::SMALL, 400) + 10.0
    };
    let label_right = (buttons_left - status_w - 8.0).max(rect.left + 54.0);
    let path_label = crate::ui::tabs::ellipsize(
        &worktree_label(&worktree.path, repository),
        (label_right - rect.left - 54.0).max(0.0),
        theme::SMALL,
        400,
    );
    let mut item =
        worktree_item_panel(rect, worktree, index, selected, &state, &store).child(text(
            UiRect::new(rect.left + 54.0, rect.top, label_right, rect.bottom),
            path_label,
            theme::mono(
                if selected {
                    theme::c().text
                } else {
                    theme::c().text_muted
                },
                theme::SMALL,
            ),
        ));
    if !status.is_empty() {
        item = item.child(text(
            UiRect::new(
                buttons_left - status_w,
                rect.top,
                buttons_left - 6.0,
                rect.bottom,
            ),
            status,
            theme::mono_right(
                if current {
                    theme::c().accent
                } else {
                    theme::c().text_dim
                },
                theme::SMALL,
            ),
        ));
    }
    for element in worktree_buttons(
        rect,
        buttons_left,
        actions,
        index,
        worktree,
        repository,
        &state,
    ) {
        item = item.child(element);
    }
    item
}

/// The hover actions of a selected worktree row, from `buttons_left` rightward.
fn worktree_buttons(
    rect: UiRect,
    buttons_left: f32,
    actions: Vec<(WorktreeAction, &'static str, &'static str)>,
    index: usize,
    worktree: &WorktreeInfo,
    repository: &std::path::Path,
    state: &Binding,
) -> Vec<Element> {
    let mut out = Vec::new();
    let hover = state.get().ui.control_hover;
    for (slot, (action, key, label)) in actions.into_iter().enumerate() {
        let left = buttons_left + slot as f32 * 20.0;
        let action_rect = UiRect::new(left, rect.top + 2.0, left + 20.0, rect.bottom - 2.0);
        let action_state = state.clone();

        let source = repository.to_path_buf();
        let path = worktree.path.clone();
        let button_key = format!("branch-picker.worktree-{index}-{slot}");
        let hovered = super::hover::is(hover.as_deref(), &button_key);
        let tracked = state.clone();
        let control = Element::new(move |cx| {
            let style = if hovered {
                VisualStyle::filled(theme::c().surface).radius(3.0)
            } else {
                VisualStyle::default()
            };
            UiElement::panel(cx.id, action_rect, style).children(cx.children)
        })
        .key(button_key.clone())
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics(Semantics::new(SemanticRole::Button).name(label))
        .cursor(CursorIcon::Pointer)
        .on_click(move |cx: &mut UiEventContext| {
            cx.stop_propagation();
            action_state.update(|app| app.ui.branch_picker = None);
            match action {
                WorktreeAction::Open => {
                    action_state.dispatch(Command::OpenWorktree { path: path.clone() });
                }
                WorktreeAction::Add => {
                    action_state.dispatch(Command::AddWorktreeFolder { path: path.clone() });
                }
                WorktreeAction::Delete => {
                    action_state.dispatch(Command::RequestRemoveWorktree {
                        repository: source.clone(),
                        path: path.clone(),
                        force: false,
                    });
                }
            }
        })
        .child(icon(
            UiId::owned(format!("branch-picker.worktree-action-{index}-{slot}")),
            key,
            theme::icon_rect(action_rect),
            theme::c().text_muted,
        ));
        out.push(super::hover::track(control, &tracked, button_key));
    }
    out
}

pub(crate) fn worktree_label(path: &std::path::Path, repository: &std::path::Path) -> String {
    if let Some(parent) = repository.parent()
        && let Ok(relative) = path.strip_prefix(parent)
    {
        format!("../{}", crate::ui::display_path(relative))
    } else {
        crate::ui::display_path(path)
    }
}

pub(crate) fn filter_state(app: &GitPanelState) -> &InputState {
    &app.ui.branch_picker_input
}

pub(crate) fn filter_state_mut(app: &mut GitPanelState) -> &mut InputState {
    &mut app.ui.branch_picker_input
}
