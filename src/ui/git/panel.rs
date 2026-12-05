//! Source Control drawer.

use crate::features::highlighting::HighlightId;
use std::path::{Path, PathBuf};

use lgui::core::{
    CursorIcon, EventPolicy, PointerButton, SemanticRole, Semantics, UiElement, UiEventContext,
    UiEventKind, UiEventPayload, UiFocusHandle, UiId, WheelUnit, clip,
};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};

use crate::features::git::commit_selection::{CheckState, CommitChoice};
use crate::features::git::model::{ExpandedCommit, GitHistory};
use crate::features::git::{
    ChangeKind, CommitSummary, ConflictSide, DiffTarget, FileState, RepositorySnapshot,
    RepositoryState, StashInfo, TagInfo, WorktreeInfo,
};
use crate::ui::components::input::{AccessInputOptions, InputBinding, InputState, InputStyle};
use crate::ui::components::scrollbar;
use crate::ui::git::commands::{Binding, Command, Snapshot};
use crate::ui::git::menu::{GitMenu, GitMenuTarget};
use crate::ui::git::state::{GitPanelState, GitUiState};
use crate::ui::git::tree_guides::TreeGuides;
use crate::ui::theme;

pub(crate) const TOPLINE_H: f32 = 40.0;
/// The commit composer while idle: one quiet line.
pub(crate) const PROMPT_IDLE_H: f32 = 52.0;
/// The commit composer once it has focus or a message: the message box and its button.
pub(crate) const PROMPT_EXPANDED_H: f32 = 102.0;
/// The composer while an operation is unfinished: a title and one button.
pub(crate) const OPERATION_PROMPT_H: f32 = 84.0;
/// Opacity of the accent fill on a disabled commit button.
const DISABLED_ALPHA: u8 = 0x55;
pub(crate) const CHANGE_ROW_H: f32 = 24.0;
/// How far each folder level of a grouped change section is indented.
const TREE_INDENT: f32 = 14.0;
pub(crate) const SECTION_H: f32 = 26.0;
/// Space above the Changes header and between it and the first row.
const HEADER_TOP_PAD: f32 = 4.0;
const LIST_TOP_PAD: f32 = 2.0;
pub(crate) const ROW_H: f32 = 20.0;

/// Whether the commit composer shows its message box and button: while it has
/// focus, holds a message or an amend, or its options menu is open.
pub(crate) fn commit_expanded(ui: &GitUiState) -> bool {
    ui.commit_input.focused
        || !ui.commit_input.text().is_empty()
        || ui.commit_amend
        || ui
            .menu
            .as_ref()
            .is_some_and(|menu| menu.target == GitMenuTarget::Submit)
}

/// How far open the composer is, 0 idle to 1 open, mid-way while it animates.
pub(crate) fn composer_progress(ui: &GitUiState) -> f32 {
    ui.composer_t
        .unwrap_or(if commit_expanded(ui) { 1.0 } else { 0.0 })
        .clamp(0.0, 1.0)
}

/// Keep the composer anchored below the scrolling changes.
pub(crate) fn drawer_regions(
    body: UiRect,
    _changes_height: f32,
    operation: bool,
    progress: f32,
) -> (UiRect, UiRect) {
    let height = if operation {
        OPERATION_PROMPT_H
    } else {
        let e = progress * progress * (3.0 - 2.0 * progress);
        PROMPT_IDLE_H + (PROMPT_EXPANDED_H - PROMPT_IDLE_H) * e
    };
    let top = (body.bottom - height).max(body.top);
    (
        UiRect::new(body.left, body.top, body.right, top),
        UiRect::new(body.left, top, body.right, body.bottom),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollRegion {
    Changes,
    Details,
    /// The history navigator's reference list.
    Navigator,
    /// The commit detail pane's changed-file tree.
    CommitFiles,
    /// The compact commit summary below the changed-file tree.
    CommitSummary,
    /// The left panel's list of a commit's files.
    CommitChanges,
}

impl ScrollRegion {
    fn load_more_at_bottom(self, state: &Binding, max_scroll: f32) {
        if !matches!(self, Self::Details) {
            return;
        }
        let app = state.get();
        if self.scroll(&app) >= max_scroll
            && !app.ui.collapsed_sections.contains(&HISTORY)
            && app.model.history_can_load_more()
            && let Some(history) = app.model.history()
        {
            state.dispatch(Command::LoadMoreHistory {
                root: history.repository.clone(),
            });
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Changes => "git-changes-viewport",
            Self::Details => "git-details-viewport",
            Self::Navigator => "git-navigator-viewport",
            Self::CommitFiles => "git-commit-files-viewport",
            Self::CommitSummary => "git-commit-summary-viewport",
            Self::CommitChanges => "git-commit-changes-viewport",
        }
    }

    pub(crate) fn scroll(self, app: &GitPanelState) -> f32 {
        match self {
            Self::Changes => app.ui.scroll,
            Self::Details => app.ui.details_scroll,
            Self::Navigator => app.ui.history_branch_scroll,
            Self::CommitFiles => app.ui.history_files_scroll,
            Self::CommitSummary => app.ui.history_summary_scroll,
            Self::CommitChanges => app.ui.commit_view_scroll,
        }
    }

    pub(crate) fn set_scroll(self, app: &mut GitPanelState, value: f32) {
        match self {
            Self::Changes => app.ui.scroll = value,
            Self::Details => app.ui.details_scroll = value,
            Self::Navigator => app.ui.history_branch_scroll = value,
            Self::CommitFiles => app.ui.history_files_scroll = value,
            Self::CommitSummary => app.ui.history_summary_scroll = value,
            Self::CommitChanges => app.ui.commit_view_scroll = value,
        }
        app.ui.clear_hover_cards();
    }

    pub(crate) fn drag(self, app: &GitPanelState) -> (bool, f32) {
        match self {
            Self::Changes => (app.ui.scrollbar_dragging, app.ui.scrollbar_drag_offset),
            Self::Details => (
                app.ui.details_scrollbar_dragging,
                app.ui.details_scrollbar_drag_offset,
            ),
            Self::Navigator => (
                app.ui.navigator_scrollbar_dragging,
                app.ui.navigator_scrollbar_drag_offset,
            ),
            Self::CommitFiles => (
                app.ui.files_scrollbar_dragging,
                app.ui.files_scrollbar_drag_offset,
            ),
            Self::CommitSummary => (
                app.ui.summary_scrollbar_dragging,
                app.ui.summary_scrollbar_drag_offset,
            ),
            Self::CommitChanges => (
                app.ui.commit_view_scrollbar_dragging,
                app.ui.commit_view_scrollbar_drag_offset,
            ),
        }
    }

    pub(crate) fn set_drag(self, app: &mut GitPanelState, dragging: bool, offset: f32) {
        match self {
            Self::Changes => {
                app.ui.scrollbar_dragging = dragging;
                app.ui.scrollbar_drag_offset = offset;
            }
            Self::Details => {
                app.ui.details_scrollbar_dragging = dragging;
                app.ui.details_scrollbar_drag_offset = offset;
            }
            Self::Navigator => {
                app.ui.navigator_scrollbar_dragging = dragging;
                app.ui.navigator_scrollbar_drag_offset = offset;
            }
            Self::CommitFiles => {
                app.ui.files_scrollbar_dragging = dragging;
                app.ui.files_scrollbar_drag_offset = offset;
            }
            Self::CommitSummary => {
                app.ui.summary_scrollbar_dragging = dragging;
                app.ui.summary_scrollbar_drag_offset = offset;
            }
            Self::CommitChanges => {
                app.ui.commit_view_scrollbar_dragging = dragging;
                app.ui.commit_view_scrollbar_drag_offset = offset;
            }
        }
    }
}

pub(crate) fn scroll_region(
    rect: UiRect,
    content: Vec<Element>,
    content_bottom: f32,
    scroll: f32,
    max_scroll: f32,
    state: Binding,
    region: ScrollRegion,
) -> Element {
    if rect.height() <= 0.0 {
        return lgui::prelude::group(rect);
    }
    let mut clipped = clip(rect, 0.0, -scroll);
    for element in content {
        clipped = clipped.child(element);
    }
    let wheel_state = state.clone();
    let mut viewport = panel(rect, VisualStyle::default())
        .key(region.key())
        .child(clipped)
        .on_event(UiEventKind::Wheel, move |cx, payload| {
            if let UiEventPayload::Wheel { delta } = payload {
                let step = match delta.unit {
                    WheelUnit::Lines => delta.y * ROW_H * 3.0,
                    WheelUnit::Pixels => delta.y,
                };
                wheel_state.update(move |app| {
                    let next = (region.scroll(app) - step).clamp(0.0, max_scroll);
                    region.set_scroll(app, next);
                });
                if step < 0.0 {
                    region.load_more_at_bottom(&wheel_state, max_scroll);
                }
                cx.stop_propagation();
            }
        });
    let app = state.get();
    // Only the region under the pointer shows its bar, not every one in the drawer and panel.
    if max_scroll > 0.0 && (app.ui.scroll_hover == Some(region) || region.drag(&app).0) {
        viewport = viewport.child(git_vertical_scrollbar(
            rect,
            content_bottom,
            scroll,
            state,
            region,
        ));
    }
    viewport
}

/// What the Changes header needs beyond a plain section header.
struct ChangesInfo {
    /// How much of what the list shows the next commit takes.
    check: CheckState,
    /// Every file the box stands for, with whether it is new to Git.
    files: Vec<(PathBuf, bool)>,
    grouped: bool,
}

pub fn render(
    rect: UiRect,
    state: Binding,
    store: Snapshot,
    editor_focus: UiFocusHandle,
    commit_focus: UiFocusHandle,
    commit_id: UiId,
) -> Element {
    render_local(rect, state, store, editor_focus, commit_focus, commit_id)
}

/// The panel body when no repository is active: why there is none.
fn unavailable_message(rect: UiRect, git: &crate::features::git::GitStoreSnapshot) -> Element {
    let message = if git.initializing {
        "Detecting Git and scanning repositories…".to_owned()
    } else {
        git.last_error.as_ref().map_or(
            "Open a Git repository to use Source Control.".to_owned(),
            |error| error.user_message(),
        )
    };
    text(
        UiRect::new(
            rect.left + 14.0,
            rect.top + 18.0,
            rect.right - 14.0,
            rect.top + 58.0,
        ),
        message,
        theme::sans(theme::c().text_dim, theme::UI_SIZE),
    )
    .into()
}

/// Every change as one list: conflicts first, then the rest by path. A file
/// with both staged and unstaged changes shows once, as unstaged.
struct ChangeGroups {
    kinds: std::collections::HashMap<PathBuf, u8>,
    files: Vec<PathBuf>,
    /// Shift-click ranges stay inside one kind of change.
    orders: std::collections::HashMap<u8, std::sync::Arc<Vec<PathBuf>>>,
}

impl ChangeGroups {
    fn new(sections: Option<&[Vec<PathBuf>; 4]>) -> Self {
        let mut kinds: std::collections::HashMap<PathBuf, u8> = std::collections::HashMap::new();
        let mut files: Vec<PathBuf> = Vec::new();
        if let Some(sections) = sections {
            for filter in [CONFLICTS, UNSTAGED, UNTRACKED, STAGED] {
                for path in &sections[filter as usize] {
                    if !kinds.contains_key(path) {
                        kinds.insert(path.clone(), filter);
                        files.push(path.clone());
                    }
                }
            }
        }
        files.sort_by(|a, b| (kinds[a] != CONFLICTS, a).cmp(&(kinds[b] != CONFLICTS, b)));
        let orders = [CONFLICTS, STAGED, UNSTAGED, UNTRACKED]
            .into_iter()
            .map(|section| {
                let paths = files
                    .iter()
                    .filter(|path| kinds[*path] == section)
                    .cloned()
                    .collect::<Vec<_>>();
                (section, std::sync::Arc::new(paths))
            })
            .collect();
        Self {
            kinds,
            files,
            orders,
        }
    }

    /// How much of the list the next commit takes, and the files it can take.
    fn commit_info(&self, app: &GitPanelState) -> ChangesInfo {
        let chosen = self
            .files
            .iter()
            .filter(|path| self.kinds[*path] != CONFLICTS)
            .map(|path| (path.clone(), self.kinds[path] == UNTRACKED))
            .collect::<Vec<_>>();
        let taken = chosen
            .iter()
            .filter(|(path, untracked)| {
                app.ui.commit_selection.choice(path, *untracked) == CommitChoice::Included
            })
            .count();
        let check = if chosen.is_empty() || taken == 0 {
            CheckState::Unchecked
        } else if taken == chosen.len() {
            CheckState::Checked
        } else {
            CheckState::Partial
        };
        ChangesInfo {
            check,
            files: chosen,
            grouped: app.ui.tree_view,
        }
    }
}

/// What the Changes list draws: rows that scroll, rows pinned over them, and
/// the rows the pointer can hover.
#[derive(Default)]
struct ChangeListOut {
    content: Vec<Element>,
    sticky: Vec<Element>,
    /// In content coordinates (before scrolling).
    hover_targets: Vec<(UiRect, GitHover)>,
}

/// Everything the rows of the Changes list read.
struct ChangeListCx<'a> {
    rect: UiRect,
    content_rect: UiRect,
    scroll: f32,
    state: &'a Binding,
    store: &'a Snapshot,
    app: &'a GitPanelState,
    frame: &'a crate::ui::git::commands::Frame,
    repository: &'a RepositorySnapshot,
    groups: &'a ChangeGroups,
    editor_focus: &'a UiFocusHandle,
}

impl ChangeListCx<'_> {
    fn folder_actions(&self, files: &[PathBuf]) -> u8 {
        folder_actions_section(files.iter().map(|path| self.groups.kinds[path]))
    }

    /// Folders scrolled past the top stay pinned there, parents last so they
    /// sit above a child sliding under them.
    fn pin_folders(&self, rows: &[OwnedChangeRow], rows_top: f32, out: &mut ChangeListOut) {
        // Pinned rows are outside the scrolling clip, in viewport coordinates.
        let pinned_guides =
            TreeGuides::new(self.content_rect, 0.0, self.rect.left + 14.0, TREE_INDENT);
        for (index, top) in sticky_folders(rows, rows_top, self.content_rect.top, self.scroll) {
            let OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } = &rows[index]
            else {
                continue;
            };
            let row_rect = UiRect::new(
                self.rect.left,
                top,
                self.content_rect.right,
                top + CHANGE_ROW_H,
            );
            let actions = self.folder_actions(files);
            out.sticky.insert(
                0,
                pinned_guides.pinned(
                    panel(row_rect, VisualStyle::filled(theme::c().sidebar)).child(folder_row(
                        row_rect,
                        CHANGES,
                        actions,
                        path,
                        label,
                        *depth,
                        *expanded,
                        files.clone(),
                        false,
                        true,
                        self.state,
                        self.store,
                    )),
                    row_rect,
                    *depth,
                ),
            );
        }
    }

    fn draw_row(&self, row: &OwnedChangeRow, row_rect: UiRect, out: &mut ChangeListOut) {
        match row {
            OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } => {
                let hover = GitHover::Folder(CHANGES, path.clone());
                let hovered = self.app.ui.hover.as_ref() == Some(&hover);
                out.hover_targets.push((row_rect, hover));
                out.content.push(folder_row(
                    row_rect,
                    CHANGES,
                    self.folder_actions(files),
                    path,
                    label,
                    *depth,
                    *expanded,
                    files.clone(),
                    hovered,
                    false,
                    self.state,
                    self.store,
                ));
            }
            OwnedChangeRow::File { path, depth } => {
                let section = self.groups.kinds[path];
                let hover = GitHover::File(section, path.clone());
                let hovered = self.app.ui.hover.as_ref() == Some(&hover);
                out.hover_targets.push((row_rect, hover));
                // Every change shows against HEAD; a new file has nothing there.
                let target = match section {
                    UNTRACKED => DiffTarget::IndexToWorktree,
                    _ => DiffTarget::HeadToWorktree,
                };
                let active = [
                    self.frame.active_diff.as_ref(),
                    self.frame.active_diff_focus.as_ref(),
                ]
                .into_iter()
                .flatten()
                .any(|focus| {
                    focus.repository_root == self.repository.worktree_root
                        && focus.path == *path
                        && focus.target == target
                });
                out.content.push(file_row(
                    row_rect,
                    path.clone(),
                    *depth,
                    self.repository.files.get(path).cloned().unwrap_or_default(),
                    section,
                    target,
                    active,
                    hovered,
                    self.app.ui.selection.contains(&(section, path.clone())),
                    self.app
                        .ui
                        .commit_selection
                        .choice(path, section == UNTRACKED)
                        .check_state(),
                    self.groups.orders[&section].clone(),
                    self.repository.worktree_root.clone(),
                    self.state.clone(),
                    self.store.clone(),
                    self.editor_focus.clone(),
                ));
            }
        }
    }

    /// The pinned header and, unless collapsed, the rows from `rows_top`.
    fn draw_section(
        &self,
        rows: &[OwnedChangeRow],
        header_rect: UiRect,
        rows_top: f32,
        out: &mut ChangeListOut,
    ) -> Element {
        let collapsed = self.app.ui.collapsed_sections.contains(&CHANGES);
        let info = self.groups.commit_info(self.app);
        if !collapsed {
            self.draw_rows(rows, rows_top, out);
        }
        changes_header(header_rect, collapsed, info, self.state.clone())
    }

    /// Lays out the visible rows of the section from `rows_top`.
    fn draw_rows(&self, rows: &[OwnedChangeRow], rows_top: f32, out: &mut ChangeListOut) {
        let visible = visible_rows_with_height(
            rows_top,
            self.content_rect.top + self.scroll,
            self.content_rect.bottom + self.scroll,
            rows.len(),
            CHANGE_ROW_H,
        );
        if self.app.ui.tree_view {
            self.pin_folders(rows, rows_top, out);
        }
        for index in visible.clone() {
            let row_y = rows_top + index as f32 * CHANGE_ROW_H;
            let row_rect = UiRect::new(
                self.rect.left,
                row_y,
                self.content_rect.right,
                row_y + CHANGE_ROW_H,
            );
            self.draw_row(&rows[index], row_rect, out);
        }
        if self.app.ui.tree_view {
            let guides = TreeGuides::new(
                self.content_rect,
                self.scroll,
                self.rect.left + 14.0,
                TREE_INDENT,
            );
            guides.append(
                &mut out.content,
                visible
                    .clone()
                    .map(|index| (rows_top + index as f32 * CHANGE_ROW_H, rows[index].depth())),
                rows_top + visible.end as f32 * CHANGE_ROW_H,
            );
        }
    }
}

/// One hit test per move finds the hovered row, so rows need no hover state of
/// their own and the pointer never leaves a stale highlight.
fn track_change_hover(
    root: Element,
    state: Binding,
    worktree_root: PathBuf,
    area: UiRect,
    scroll: f32,
    targets: Vec<(UiRect, GitHover)>,
) -> Element {
    root.on_event_capture(UiEventKind::PointerMove, move |cx, payload| {
        let UiEventPayload::PointerMove { pointer } = payload else {
            return;
        };
        let point = pointer.point;
        let target = area.contains(point).then(|| {
            targets.iter().find_map(|(rect, hover)| {
                let visible = UiRect::new(
                    rect.left,
                    rect.top - scroll,
                    rect.right,
                    rect.bottom - scroll,
                );
                visible.contains(point).then_some((visible, hover))
            })
        });
        let target = target.flatten();
        let next = target.as_ref().map(|(_, hover)| (*hover).clone());
        let region = area.contains(point).then_some(ScrollRegion::Changes);
        let mut entered = false;
        state.try_update(|app| {
            let changed = app.ui.hover != next;
            if changed {
                entered = true;
                app.ui.clear_hover_cards();
            }
            app.ui.hover = next;
            let region_changed = app.ui.scroll_hover != region;
            app.ui.scroll_hover = region;
            changed || region_changed
        });
        if entered && let Some((anchor, hover)) = target {
            // The card is drawn in the window, not in this panel's space.
            let anchor = cx.window_rect(anchor);
            match hover {
                GitHover::Commit(oid) => {
                    state.dispatch(Command::HoverCommit {
                        root: worktree_root.clone(),
                        oid: oid.clone(),
                        anchor,
                    });
                }
                GitHover::Tag(name) => {
                    state.dispatch(Command::HoverTag {
                        root: worktree_root.clone(),
                        name: name.clone(),
                        anchor,
                    });
                }
                _ => {}
            }
        }
    })
}

/// The Changes header stays put; only the rows below it scroll.
fn header_and_rows(area: UiRect) -> (UiRect, UiRect) {
    let header = UiRect::new(
        area.left,
        (area.top + HEADER_TOP_PAD).min(area.bottom),
        area.right,
        (area.top + HEADER_TOP_PAD + SECTION_H).min(area.bottom),
    );
    (
        header,
        UiRect::new(area.left, header.bottom, area.right, area.bottom),
    )
}

fn clean_message(rect: UiRect, content_rect: UiRect) -> Element {
    text(
        UiRect::new(
            rect.left + 16.0,
            content_rect.top + 8.0,
            rect.right - 12.0,
            content_rect.top + 34.0,
        ),
        "Working tree clean.",
        theme::sans(theme::c().text_ghost, 11.0),
    )
    .into()
}

/// The rows of a section's files, folded as the user left the folders.
fn section_rows(files: &[PathBuf], app: &GitPanelState, key: u8) -> Vec<OwnedChangeRow> {
    owned_change_rows(files, app.ui.tree_view, &|path| {
        app.ui.change_collapsed.contains(&(key, path.to_path_buf()))
    })
}

fn render_local(
    rect: UiRect,
    state: Binding,
    store: Snapshot,
    editor_focus: UiFocusHandle,
    commit_focus: UiFocusHandle,
    commit_id: UiId,
) -> Element {
    let app = state.get();
    let frame = state.frame();
    let resizing = frame.resizing;
    let git = store.get();
    let mut root = panel(rect, VisualStyle::filled(theme::c().sidebar));

    // A commit's diff on screen turns the panel into that commit's file list.
    if let Some(view) = frame.commit_changes.clone() {
        return render_commit_changes(rect, state, store, view, resizing);
    }
    let Some(repository) = git.active() else {
        return root
            .child(unavailable_message(rect, &git))
            .child(git_resize_handle(rect, state, resizing));
    };

    let groups = ChangeGroups::new(
        git.presentation
            .repositories
            .get(&repository.id)
            .map(|prepared| &prepared.sections),
    );
    let rows = section_rows(&groups.files, &app, CHANGES);
    let shown = !groups.files.is_empty();
    let collapsed = app.ui.collapsed_sections.contains(&CHANGES);
    let rows_height = if collapsed {
        0.0
    } else {
        rows.len() as f32 * CHANGE_ROW_H
    };
    let changes_height = LIST_TOP_PAD + if shown { rows_height + 10.0 } else { 0.0 };
    let (area_rect, prompt_rect) = drawer_regions(
        rect,
        changes_height,
        crate::features::git::operation::operation_text(repository.repository_state).is_some(),
        composer_progress(&app.ui),
    );
    let (header_rect, content_rect) = header_and_rows(area_rect);
    let max_scroll = (changes_height - content_rect.height()).max(0.0);
    let scroll = app.ui.scroll.clamp(0.0, max_scroll);
    let list = ChangeListCx {
        rect,
        content_rect,
        scroll,
        repository,
        app: &app,
        frame: &frame,
        state: &state,
        store: &store,
        groups: &groups,
        editor_focus: &editor_focus,
    };
    let mut out = ChangeListOut::default();
    let mut y = content_rect.top + LIST_TOP_PAD;
    let mut fixed_header = None;
    if shown {
        fixed_header = Some(list.draw_section(&rows, header_rect, y, &mut out));
        y += if collapsed { 0.0 } else { rows_height } + 10.0;
    } else {
        out.content.push(clean_message(rect, content_rect));
    }
    root = track_change_hover(
        root,
        state.clone(),
        repository.worktree_root.clone(),
        content_rect,
        scroll,
        out.hover_targets,
    );
    root = root.child(scroll_region(
        content_rect,
        out.content,
        y,
        scroll,
        max_scroll,
        state.clone(),
        ScrollRegion::Changes,
    ));
    // Pinned folders and the header sit above the rows that scroll beneath them.
    for element in out.sticky.into_iter().chain(fixed_header) {
        root = root.child(element);
    }
    root = root.child(crate::ui::git::drawer::composer(
        prompt_rect,
        state.clone(),
        store.clone(),
        commit_focus,
        commit_id,
    ));
    // Keep the header edge crisp and above scrolling rows and operation banners.
    root.child(git_resize_handle(rect, state, resizing))
}

pub(crate) fn visible_rows(
    rows_top: f32,
    viewport_top: f32,
    viewport_bottom: f32,
    count: usize,
) -> std::ops::Range<usize> {
    visible_rows_with_height(rows_top, viewport_top, viewport_bottom, count, ROW_H)
}

pub(crate) fn visible_worktree_rows(
    rows_top: f32,
    viewport_top: f32,
    viewport_bottom: f32,
    count: usize,
) -> std::ops::Range<usize> {
    visible_rows_with_height(rows_top, viewport_top, viewport_bottom, count, ROW_H * 2.0)
}

pub(crate) fn visible_rows_with_height(
    rows_top: f32,
    viewport_top: f32,
    viewport_bottom: f32,
    count: usize,
    height: f32,
) -> std::ops::Range<usize> {
    let start = ((viewport_top - rows_top) / height).floor().max(0.0) as usize;
    let end = ((viewport_bottom - rows_top) / height).ceil().max(0.0) as usize;
    start.saturating_sub(1).min(count)..end.saturating_add(1).min(count)
}

pub(crate) fn git_vertical_scrollbar(
    rect: UiRect,
    content_bottom: f32,
    scroll: f32,
    state: Binding,
    region: ScrollRegion,
) -> Element {
    let content_h = (content_bottom - rect.top).max(1.0);
    let viewport_h = rect.height();
    let max_scroll = (content_bottom - rect.bottom).max(0.0);
    let track = UiRect::new(
        rect.right - scrollbar::SIZE,
        rect.top + 8.0,
        rect.right,
        rect.bottom - 8.0,
    );
    if track.height() <= 0.0 {
        return lgui::prelude::group(rect);
    }
    let thumb_h = (track.height() * viewport_h / content_h)
        .max(scrollbar::MIN_THUMB_LENGTH)
        .min(track.height());
    let travel = track.height() - thumb_h;
    let thumb_top = if max_scroll == 0.0 {
        track.top
    } else {
        track.top + travel * (scroll / max_scroll)
    };
    let track_top = track.top;
    let drag_start = state.clone();
    let drag_move = state.clone();
    let drag_end = state;
    scrollbar::thumb(UiRect::new(
        track.left + scrollbar::INSET,
        thumb_top,
        track.right - scrollbar::INSET,
        thumb_top + thumb_h,
    ))
    .key(format!("{}-scrollbar-thumb", region.key()))
    .event_policy(EventPolicy::INTERACTIVE)
    .on_pointer_down(move |_cx, pointer| {
        drag_start.update(move |app| {
            region.set_drag(app, true, pointer.point.y - thumb_top);
        });
    })
    .on_pointer_drag(move |_cx, pointer| {
        drag_move.update(move |app| {
            let (dragging, offset) = region.drag(app);
            if dragging && travel > 0.0 {
                let next = (pointer.point.y - track_top - offset) / travel * max_scroll;
                region.set_scroll(app, next.clamp(0.0, max_scroll));
            }
        });
    })
    .on_pointer_up(move |_cx, _pointer| {
        drag_end.update(|app| region.set_drag(app, false, 0.0));
        region.load_more_at_bottom(&drag_end, max_scroll);
    })
}

pub(crate) fn git_resize_handle(rect: UiRect, state: Binding, resizing: bool) -> Element {
    if !state.frame().resizable {
        // Cursor resolution includes passive nodes. A full-size placeholder
        // would mask every hover cursor beneath it in the application layout.
        return lgui::prelude::group(UiRect::new(rect.left, rect.top, rect.left, rect.top));
    }
    let handle_rect = UiRect::new(rect.right - 8.0, rect.top, rect.right, rect.bottom);
    let drawer_left = rect.left;
    let drag_start = state.clone();
    let drag_move = state.clone();
    let drag_end = state;
    crate::ui::components::resize_handle::render(
        "git-resize-handle",
        handle_rect,
        UiRect::new(rect.right - 1.0, rect.top, rect.right, rect.bottom),
        CursorIcon::ResizeHorizontal,
        resizing,
    )
    .on_pointer_down_with_button(move |_cx, _pointer, button| {
        if button == PointerButton::Left {
            drag_start.dispatch(Command::ResizeStart);
        }
    })
    .on_pointer_drag(move |_cx, pointer| {
        drag_move.dispatch(Command::Resize {
            width: (pointer.point.x - drawer_left)
                .clamp(theme::SIDEBAR_MIN_W, theme::SIDEBAR_MAX_W),
        });
    })
    .on_pointer_up(move |_cx, _pointer| {
        drag_end.dispatch(Command::ResizeEnd);
    })
}

pub(crate) fn commit_input(
    rect: UiRect,
    state: Binding,
    focus: UiFocusHandle,
    id: UiId,
) -> Element {
    let app = state.get();
    let placeholder = if app.ui.commit_amend {
        "Amend message (empty keeps it)"
    } else {
        "Write a commit message…"
    };
    crate::ui::components::input::render_portable(
        rect,
        id,
        focus,
        InputBinding::new_access(
            state.panel.clone(),
            commit_input_state,
            commit_input_state_mut,
        ),
        AccessInputOptions {
            label: "Commit message",
            placeholder,
            style: InputStyle {
                text: theme::sans(theme::c().text, 12.0),
                placeholder: theme::sans(theme::c().text_ghost, 12.0),
                caret: theme::c().text,
                selection: theme::c().accent,
            },
            on_submit: None,
            on_cancel: None,
            on_blur: None,
        },
        // Center the idle line; focus or content restores multiline editing immediately.
        commit_expanded(&app.ui),
    )
}

pub(crate) fn commit_input_state(app: &GitPanelState) -> &InputState {
    &app.ui.commit_input
}

pub(crate) fn commit_input_state_mut(app: &mut GitPanelState) -> &mut InputState {
    &mut app.ui.commit_input
}

/// Opens the commit options menu: amend, sign-off and undo.
pub(crate) fn commit_options_button(rect: UiRect, state: Binding, enabled: bool) -> Element {
    let app = state.get();
    let open = app
        .ui
        .menu
        .as_ref()
        .is_some_and(|menu| menu.target == GitMenuTarget::Submit);
    // Amend and sign-off stay visible while the menu is closed.
    let click_state = state.clone();
    panel(
        rect,
        if open {
            VisualStyle::filled(theme::c().active_line)
        } else {
            VisualStyle::filled(theme::c().accent).alpha(if enabled { 255 } else { DISABLED_ALPHA })
        },
    )
    .key("git-commit-options")
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(Semantics::new(SemanticRole::Button).name("Commit options"))
    .cursor(CursorIcon::Pointer)
    .on_click(move || {
        click_state.update(|app| {
            app.ui.menu = Some(GitMenu {
                pos: (rect.left, rect.top),
                target: GitMenuTarget::Submit,
                hover: None,
            });
        });
    })
    .child(crate::ui::drawer::drawer_icon(
        "git-commit-options-icon",
        "chevron-down",
        theme::icon_rect(rect),
        if enabled {
            theme::c().on_accent
        } else {
            theme::c().text_soft
        },
    ))
}

pub(crate) fn commit_button(rect: UiRect, state: Binding, store: Snapshot) -> Element {
    let app = state.get();
    let reason = crate::ui::git::drawer::commit_reason(&app, &store.get());
    let amend = app.ui.commit_amend;
    let click_state = state.clone();
    primary_button(
        rect,
        PrimaryButton {
            key: "git-commit-button",
            label: if amend { "Amend" } else { "Commit" },
            name: if amend {
                "Amend last commit"
            } else {
                "Commit changes"
            },
            reason,
        },
        move || {
            click_state.dispatch(Command::Commit);
        },
    )
}

/// The button that finishes an operation in progress: Continue, or End for a
/// bisect.
pub(crate) fn operation_button(
    rect: UiRect,
    state: Binding,
    label: &'static str,
    continues: bool,
    reason: Option<&'static str>,
) -> Element {
    primary_button(
        rect,
        PrimaryButton {
            key: "git-operation-button",
            label,
            name: label,
            reason,
        },
        move || {
            state.dispatch(if continues {
                Command::ContinueOperation
            } else {
                Command::RequestAbort
            });
        },
    )
}

pub(crate) struct PrimaryButton {
    key: &'static str,
    label: &'static str,
    name: &'static str,
    /// Why it cannot be used now; `None` when it can.
    reason: Option<&'static str>,
}

fn primary_button(
    rect: UiRect,
    button: PrimaryButton,
    on_click: impl Fn() + Send + Sync + 'static,
) -> Element {
    let PrimaryButton {
        key,
        label,
        name,
        reason,
    } = button;
    let enabled = reason.is_none();
    let mut semantics = Semantics::new(SemanticRole::Button).name(name);
    semantics.state.disabled = !enabled;
    if let Some(reason) = reason {
        semantics = semantics.description(reason);
    }
    Element::new(move |cx| {
        let hovered = cx.context.interaction_flags(&cx.id).hovered;
        let fill = if enabled {
            if hovered {
                theme::c().accent_hover
            } else {
                theme::c().accent
            }
        } else {
            theme::c().accent
        };
        UiElement::panel(
            cx.id,
            rect,
            VisualStyle::filled(fill).alpha(if enabled { 255 } else { DISABLED_ALPHA }),
        )
        .children(cx.children)
    })
    .key(key)
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(semantics)
    .cursor(if enabled {
        CursorIcon::Pointer
    } else {
        CursorIcon::NotAllowed
    })
    .on_click(move || {
        if enabled {
            on_click();
        }
    })
    .child(text(
        rect,
        label,
        theme::sans_semibold(
            if enabled {
                theme::c().on_accent
            } else {
                theme::c().text_soft
            },
            12.0,
        )
        .centered(),
    ))
}

/// Change-section indices in `RepositoryPresentation::sections`, plus stable
/// identifiers used by `git_collapsed_sections` for the bottom detail sections.
pub const CONFLICTS: u8 = 0;
pub const STAGED: u8 = 1;
pub const UNSTAGED: u8 = 2;
pub const UNTRACKED: u8 = 3;
/// Listed after the change sections; its rows come from the snapshot.
pub const STASHES: u8 = 4;
/// The recent commits, last in the drawer.
pub const HISTORY: u8 = 5;
pub const WORKTREES: u8 = 6;
pub const TAGS: u8 = 7;
/// The single section holding every change in the drawer.
pub const CHANGES: u8 = 8;

/// The drawer row under the pointer, which shows its action buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitHover {
    Worktree(PathBuf),
    Section(u8),
    File(u8, PathBuf),
    /// A folder row of a section grouped by folder.
    Folder(u8, PathBuf),
    /// A stash, by commit id.
    Stash(String),
    /// A tag, by its full name.
    Tag(String),
    /// A history commit, by commit id.
    Commit(String),
    /// A file of an expanded history commit.
    CommitFile(String, PathBuf),
}

/// A history commit's hover card, beside its row.
#[derive(Clone, Debug, PartialEq)]
pub struct CommitCard {
    pub oid: String,
    /// The commit's row on screen when the card was requested.
    pub anchor: UiRect,
    pub details: Result<crate::features::git::CommitDetails, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TagCard {
    pub repository: PathBuf,
    pub tag: TagInfo,
    pub anchor: UiRect,
    pub details: Result<crate::features::git::TagDetails, String>,
}

pub(crate) const CARD_W: f32 = 420.0;
pub(crate) const CARD_PAD: f32 = 12.0;
pub(crate) const CARD_LINE_H: f32 = 18.0;
pub(crate) const CARD_MAX_MESSAGE_LINES: usize = 16;

pub(crate) enum CardLine {
    Text(Vec<(String, lgui::prelude::Color)>, bool),
    Separator,
}

/// The hovered history commit's card, to the right of Source Control.
pub fn render_commit_card(viewport: UiRect, app: &GitPanelState) -> Option<Element> {
    let card = app.ui.commit_card.as_ref()?;
    if app.ui.hover.as_ref() != Some(&GitHover::Commit(card.oid.clone())) {
        return None;
    }
    let summary = app
        .model
        .history()
        .and_then(|history| history.commits.as_ref().ok())
        .and_then(|commits| commits.iter().find(|commit| commit.oid == card.oid));
    let width = CARD_W.min(viewport.width() - 16.0).max(160.0);
    let inner = width - CARD_PAD * 2.0;

    let mut lines = Vec::new();
    append_commit_card_lines(&mut lines, &card.details, inner);
    lines.push(CardLine::Separator);
    let mut footer = vec![(
        crate::features::git::diff_document::short_oid(&card.oid).to_owned(),
        theme::c().text_soft,
    )];
    if let Some(summary) = summary.filter(|summary| !summary.decorations.is_empty()) {
        footer.push((
            format!(
                "  {}",
                summary
                    .decorations
                    .iter()
                    .map(|value| super::history_badges::display_name(value))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            theme::c().text_dim,
        ));
    }
    lines.push(CardLine::Text(footer, false));

    Some(render_hover_card(viewport, card.anchor, lines))
}

pub(crate) fn append_commit_card_lines(
    lines: &mut Vec<CardLine>,
    details: &Result<crate::features::git::CommitDetails, String>,
    inner: f32,
) {
    match details {
        Ok(details) => {
            lines.push(CardLine::Text(
                vec![(details.author.clone(), theme::c().text_bright)],
                true,
            ));
            lines.push(CardLine::Text(
                vec![(
                    format!("{}  ·  {}", details.author_email, details.date),
                    theme::c().text_dim,
                )],
                false,
            ));
            lines.push(CardLine::Separator);
            let mut message = wrap_text(&details.message.replace('\t', "    "), inner);
            if message.len() > CARD_MAX_MESSAGE_LINES {
                message.truncate(CARD_MAX_MESSAGE_LINES);
                message.push("…".into());
            }
            lines.extend(
                message
                    .into_iter()
                    .map(|line| CardLine::Text(vec![(line, theme::c().text)], false)),
            );
            if details.files_changed > 0 {
                lines.push(CardLine::Separator);
                let plural = |count: usize, word: &str| {
                    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
                };
                let mut stats = vec![(
                    format!("{} changed", plural(details.files_changed, "file")),
                    theme::c().text_soft,
                )];
                if details.insertions > 0 {
                    stats.push((", ".into(), theme::c().text_soft));
                    stats.push((
                        format!("{}(+)", plural(details.insertions, "insertion")),
                        theme::c().git.added,
                    ));
                }
                if details.deletions > 0 {
                    stats.push((", ".into(), theme::c().text_soft));
                    stats.push((
                        format!("{}(-)", plural(details.deletions, "deletion")),
                        theme::c().git.deleted,
                    ));
                }
                lines.push(CardLine::Text(stats, false));
            }
        }
        Err(error) => lines.extend(
            wrap_text(error, inner)
                .into_iter()
                .map(|line| CardLine::Text(vec![(line, theme::c().error_text)], false)),
        ),
    }
}

pub(crate) fn render_hover_card(
    viewport: UiRect,
    anchor: UiRect,
    mut lines: Vec<CardLine>,
) -> Element {
    let width = CARD_W.min(viewport.width() - 16.0).max(160.0);
    let separator = CARD_SEPARATOR_H;
    let available = (viewport.height() - 16.0 - CARD_PAD * 2.0).max(0.0);
    fit_card_lines(&mut lines, available);
    let height = CARD_PAD * 2.0 + card_lines_height(&lines);
    let left = (anchor.right + 6.0)
        .min(viewport.right - width - 8.0)
        .max(viewport.left + 8.0);
    let top = anchor
        .top
        .min(viewport.bottom - height - 8.0)
        .max(viewport.top + 8.0);
    let rect = UiRect::new(left, top, left + width, top + height);
    let mut surface = theme::bordered(rect, theme::c().surface, theme::c().border, 6.0, 1.0)
        .shadow(
            lgui::prelude::ShadowStyle::new(lgui::prelude::Color::BLACK)
                .alpha(theme::c().shadow_alpha)
                .offset(0.0, 2.0)
                .blur(3.0),
        );
    let mut y = rect.top + CARD_PAD;
    for line in lines {
        match line {
            CardLine::Separator => {
                let line_y = y + (separator - 1.0) / 2.0;
                surface = surface.child(panel(
                    UiRect::new(
                        rect.left + CARD_PAD,
                        line_y,
                        rect.right - CARD_PAD,
                        line_y + 1.0,
                    ),
                    VisualStyle::filled(theme::c().border),
                ));
                y += separator;
            }
            CardLine::Text(pieces, bold) => {
                surface = card_text_line(surface, rect, y, pieces, bold);
                y += CARD_LINE_H;
            }
        }
    }
    surface
}

const CARD_SEPARATOR_H: f32 = 11.0;

fn card_line_height(line: &CardLine) -> f32 {
    match line {
        CardLine::Text(..) => CARD_LINE_H,
        CardLine::Separator => CARD_SEPARATOR_H,
    }
}

fn card_lines_height(lines: &[CardLine]) -> f32 {
    lines.iter().map(card_line_height).sum()
}

/// Drops the lines that do not fit in `available` height, ending with an
/// ellipsis line when there is room for one.
fn fit_card_lines(lines: &mut Vec<CardLine>, available: f32) {
    let mut used = 0.0;
    let keep = lines
        .iter()
        .take_while(|line| {
            used += card_line_height(line);
            used <= available
        })
        .count();
    if keep == lines.len() {
        return;
    }
    lines.truncate(keep);
    while !lines.is_empty() && card_lines_height(lines) + CARD_LINE_H > available {
        lines.pop();
    }
    if available >= CARD_LINE_H {
        lines.push(CardLine::Text(
            vec![("…".into(), theme::c().text_dim)],
            false,
        ));
    }
}

/// One line of text pieces, each ellipsized to what is left of the card.
fn card_text_line(
    mut surface: Element,
    rect: UiRect,
    y: f32,
    pieces: Vec<(String, lgui::prelude::Color)>,
    bold: bool,
) -> Element {
    let weight = if bold { 700 } else { 400 };
    let mut x = rect.left + CARD_PAD;
    for (piece, color) in pieces {
        let piece_w = crate::ui::tabs::measure(&piece, theme::UI_SIZE, weight);
        let piece = crate::ui::tabs::ellipsize(
            &piece,
            (rect.right - CARD_PAD - x).max(0.0),
            theme::UI_SIZE,
            weight,
        );
        surface = surface.child(text(
            UiRect::new(x, y, rect.right - CARD_PAD, y + CARD_LINE_H),
            piece,
            if bold {
                theme::mono_bold(color, theme::UI_SIZE)
            } else {
                theme::mono(color, theme::UI_SIZE)
            },
        ));
        x += piece_w;
    }
    surface
}

/// Break `text` into lines no wider than `width`: at spaces where possible,
/// otherwise between characters, as CJK text needs.
pub(crate) fn wrap_text(text: &str, width: f32) -> Vec<String> {
    wrap_text_sized(text, width, theme::UI_SIZE)
}

/// `wrap_text` for text drawn in the monospace font at `size`.
pub(crate) fn wrap_text_sized(text: &str, width: f32, size: f32) -> Vec<String> {
    let fits = |line: &str| crate::ui::tabs::measure(line, size, 400) <= width;
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            if fits(format!("{line}{word}").trim_end()) {
                line.push_str(word);
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line).trim_end().to_owned());
            }
            for ch in word.chars() {
                line.push(ch);
                if !fits(&line) && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(ch);
                }
            }
        }
        lines.push(line.trim_end().to_owned());
    }
    lines
}

/// The folder name shown for a repository.
pub(crate) fn repository_name(root: &std::path::Path) -> String {
    root.file_name().map_or_else(
        || crate::ui::display_path(root),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// A row of a change section.
#[derive(Clone, Debug, PartialEq, Eq)]
enum OwnedChangeRow {
    Folder {
        path: PathBuf,
        label: String,
        depth: usize,
        expanded: bool,
        files: Vec<PathBuf>,
    },
    File {
        path: PathBuf,
        depth: usize,
    },
}

impl OwnedChangeRow {
    fn depth(&self) -> usize {
        match self {
            Self::Folder { depth, .. } | Self::File { depth, .. } => *depth,
        }
    }
}

pub(crate) enum ChangeRow<'a> {
    /// A folder, with every section file below it. A chain of folders that
    /// each hold only one folder joins into one row, as in `src/ui/git`;
    /// `path` is the innermost folder.
    Folder {
        path: PathBuf,
        label: String,
        depth: usize,
        expanded: bool,
        files: Vec<PathBuf>,
    },
    /// A file, `depth` folders below the repository root.
    File { path: &'a PathBuf, depth: usize },
}

#[derive(Default)]
struct ChangeDir<'a> {
    dirs: std::collections::BTreeMap<String, ChangeDir<'a>>,
    files: Vec<&'a PathBuf>,
    all: Vec<PathBuf>,
}

impl<'a> ChangeDir<'a> {
    fn insert(&mut self, folders: &[String], path: &'a PathBuf) {
        self.all.push(path.clone());
        match folders {
            [] => self.files.push(path),
            [first, rest @ ..] => self
                .dirs
                .entry(first.clone())
                .or_default()
                .insert(rest, path),
        }
    }

    fn flatten(
        &self,
        prefix: &Path,
        depth: usize,
        collapsed: &dyn Fn(&Path) -> bool,
        rows: &mut Vec<ChangeRow<'a>>,
    ) {
        for (name, child) in &self.dirs {
            let (mut label, mut path, mut node) = (name.clone(), prefix.join(name), child);
            while node.files.is_empty() && node.dirs.len() == 1 {
                let (next, inner) = node.dirs.iter().next().expect("one folder");
                label = format!("{label}/{next}");
                path = path.join(next);
                node = inner;
            }
            let expanded = !collapsed(&path);
            rows.push(ChangeRow::Folder {
                path: path.clone(),
                label,
                depth,
                expanded,
                files: node.all.clone(),
            });
            if expanded {
                node.flatten(&path, depth + 1, collapsed, rows);
            }
        }
        rows.extend(
            self.files
                .iter()
                .map(|&path| ChangeRow::File { path, depth }),
        );
    }
}

/// `files` as rows: as given, or as a folder tree, folders before files,
/// without the rows of folders `collapsed` reports as folded shut.
pub(crate) fn change_rows<'a>(
    files: &'a [PathBuf],
    grouped: bool,
    collapsed: &dyn Fn(&Path) -> bool,
) -> Vec<ChangeRow<'a>> {
    if !grouped {
        return files
            .iter()
            .map(|path| ChangeRow::File { path, depth: 0 })
            .collect();
    }
    let mut root = ChangeDir::default();
    for path in files {
        let folders = path
            .parent()
            .map(|parent| {
                parent
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        root.insert(&folders, path);
    }
    let mut rows = Vec::new();
    // Start one level in, so the tree reads as the section header's children.
    root.flatten(Path::new(""), 1, collapsed, &mut rows);
    rows
}

/// A section's bulk actions for `paths`, as buttons.
pub(crate) fn group_buttons(
    filter: u8,
    paths: Vec<PathBuf>,
    key: &str,
    state: &Binding,
    store: &Snapshot,
) -> Vec<RowButton> {
    section_actions(filter)
        .iter()
        .map(|&action| {
            let action_state = state.clone();
            let action_store = store.clone();
            let paths = paths.clone();
            RowButton {
                key: format!("git-{key}-{filter}-{action:?}"),
                icon: action.icon(),
                name: action.section_name(filter),
                on_click: Box::new(move || {
                    action.run(&action_state, &action_store, filter, paths.clone());
                }),
            }
        })
        .collect()
}

/// A folder of a grouped section, with the section's actions for its files.
pub(crate) fn folder_row(
    rect: UiRect,
    filter: u8,
    actions: u8,
    path: &std::path::Path,
    label: &str,
    depth: usize,
    expanded: bool,
    files: Vec<PathBuf>,
    hovered: bool,
    // Drawn pinned over the scrolled rows, so it needs ids of its own.
    sticky: bool,
    state: &Binding,
    store: &Snapshot,
) -> Element {
    let key = if sticky {
        format!("sticky-folder-{}", path.display())
    } else {
        format!("folder-{}", path.display())
    };
    let left = rect.left + depth as f32 * TREE_INDENT;
    let toggle = state.clone();
    let toggle_key = (filter, path.to_path_buf());
    let mut row = Element::new(move |cx| {
        UiElement::panel(
            cx.id,
            rect,
            if hovered {
                VisualStyle::filled(theme::c().surface)
            } else {
                VisualStyle::default()
            },
        )
        .children(cx.children)
    })
    .key(format!("git-{key}-{filter}"))
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(Semantics::new(SemanticRole::Button).name(format!("{label} folder")))
    .cursor(CursorIcon::Pointer)
    .on_click(move || {
        let toggle_key = toggle_key.clone();
        toggle.update(move |app| {
            if !app.ui.change_collapsed.remove(&toggle_key) {
                app.ui.change_collapsed.insert(toggle_key);
            }
        });
    })
    .child(crate::ui::drawer::drawer_icon(
        UiId::owned(format!("git-{key}-{filter}-chevron")),
        if expanded {
            "chevron-down"
        } else {
            "chevron-right"
        },
        theme::icon_rect(UiRect::new(
            left + 8.0,
            rect.top + 4.0,
            left + 20.0,
            rect.bottom - 4.0,
        )),
        theme::c().text_faint,
    ))
    .child(
        clip(
            UiRect::new(left + 24.0, rect.top, rect.right - 52.0, rect.bottom),
            0.0,
            0.0,
        )
        .child(text(
            UiRect::new(left + 24.0, rect.top, left + 2000.0, rect.bottom),
            label.to_owned(),
            theme::mono(theme::c().text_muted, theme::SMALL),
        )),
    );
    if hovered {
        let buttons = group_buttons(actions, files, &key, state, store);
        row = row_buttons(row, rect, rect.right - 8.0, buttons);
    }
    row
}

/// `path`'s file name, then its folder dimmed when `show_folder`, clipped
/// to `viewport`. The name leads so a deep path still shows which file it
/// is; a long folder is cut at the right.
pub(crate) fn path_label(
    viewport: UiRect,
    path: &std::path::Path,
    show_folder: bool,
    emphasized: bool,
) -> Element {
    let name_style = theme::sans(
        if emphasized {
            theme::c().text
        } else {
            theme::c().text_soft
        },
        12.0,
    );
    styled_path_label(viewport, path, show_folder, name_style, false)
}

/// Shared change styling for the drawer and the selected history entry's files.
pub(crate) fn change_color(kind: ChangeKind) -> lgui::prelude::Color {
    match kind {
        ChangeKind::Added | ChangeKind::Untracked | ChangeKind::Copied => theme::c().git.added_text,
        ChangeKind::Deleted => theme::c().git.deleted,
        ChangeKind::Unmerged => theme::c().error_text,
        ChangeKind::Unmodified => theme::c().text_soft,
        ChangeKind::Modified | ChangeKind::Renamed | ChangeKind::TypeChanged => {
            theme::c().git.modified
        }
    }
}

pub(crate) fn change_path_label(
    viewport: UiRect,
    path: &std::path::Path,
    show_folder: bool,
    kind: ChangeKind,
) -> Element {
    styled_path_label(
        viewport,
        path,
        show_folder,
        theme::sans(change_color(kind), 12.0),
        kind == ChangeKind::Deleted,
    )
}

fn styled_path_label(
    viewport: UiRect,
    path: &std::path::Path,
    show_folder: bool,
    name_style: lgui::core::TextStyle,
    deleted: bool,
) -> Element {
    let (name, folder) = split_path(path);
    let folder_style = theme::sans(theme::c().text_ghost, 10.0);
    // Lay each text out at its natural width and let the viewport clip it.
    // Narrower rects make the text engine wrap at path separators instead.
    let name_w = crate::ui::components::text::SingleLineText::new(
        &name,
        UiRect::new(0.0, 0.0, 10000.0, viewport.height()),
        name_style,
    )
    .width()
        + TEXT_PAD;
    let mut label = clip(viewport, 0.0, 0.0).child(text(
        UiRect::new(
            viewport.left,
            viewport.top,
            viewport.left + name_w,
            viewport.bottom,
        ),
        name,
        name_style,
    ));
    if deleted {
        // Match the measured filename, excluding layout padding and folder text.
        // The surrounding clip also trims the strike in narrow drawers.
        let y = (viewport.top + viewport.height() / 2.0).floor();
        label = label.child(panel(
            UiRect::new(
                viewport.left,
                y,
                viewport.left + (name_w - TEXT_PAD).max(0.0),
                y + 1.0,
            ),
            VisualStyle::filled(name_style.color),
        ));
    }
    if let Some(folder) = folder.filter(|_| show_folder) {
        let left = viewport.left + name_w + 4.0;
        let folder_w = crate::ui::components::text::SingleLineText::new(
            &folder,
            UiRect::new(0.0, 0.0, 10000.0, viewport.height()),
            folder_style,
        )
        .width()
            + TEXT_PAD;
        label = label.child(text(
            UiRect::new(left, viewport.top, left + folder_w, viewport.bottom),
            folder,
            folder_style,
        ));
    }
    label
}

/// Extra width past a measured text so its last glyph is never clipped.
pub(crate) const TEXT_PAD: f32 = 6.0;

/// `path` as its file name and its folder, `None` at the repository root.
pub(crate) fn split_path(path: &std::path::Path) -> (String, Option<String>) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let folder = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.display().to_string());
    (name, folder)
}

/// A row of the history section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HistoryRow {
    /// A commit, and whether it is expanded.
    Commit(CommitSummary, bool),
    /// A file changed by the expanded commit `oid`.
    File {
        oid: String,
        kind: ChangeKind,
        path: PathBuf,
    },
    /// Loading, empty or failure text.
    Message(String),
}

pub(crate) fn history_rows(
    history: Option<&GitHistory>,
    expanded: Option<&ExpandedCommit>,
) -> Vec<HistoryRow> {
    history_rows_matching(history, expanded, "", false)
}

/// Whether `commit` matches every word of `query` in its subject, author or hash.
pub(crate) fn commit_matches(commit: &CommitSummary, query: &str) -> bool {
    let haystack = format!(
        "{} {} {} {}",
        commit.subject, commit.author, commit.author_email, commit.oid
    )
    .to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

/// The list narrowed to `query`. A narrowed or file-scoped list is drawn without
/// lanes, since its commits are no longer neighbours in the graph (`plain`).
pub(crate) fn history_rows_matching(
    history: Option<&GitHistory>,
    expanded: Option<&ExpandedCommit>,
    query: &str,
    plain: bool,
) -> Vec<HistoryRow> {
    let commits = match history.map(|history| &history.commits) {
        None => return vec![HistoryRow::Message("Loading commits…".into())],
        Some(Err(error)) => return vec![HistoryRow::Message(error.clone())],
        Some(Ok(commits)) if commits.is_empty() => {
            return vec![HistoryRow::Message("No commits yet.".into())];
        }
        Some(Ok(commits)) => commits,
    };
    let query = query.trim();
    let mut rows = Vec::new();
    let matching = commits
        .iter()
        .filter(|commit| commit_matches(commit, query))
        .collect::<Vec<_>>();
    for (index, commit) in matching.iter().enumerate() {
        let open = expanded.filter(|expanded| expanded.oid == commit.oid);
        let mut shown = (*commit).clone();
        if plain {
            // Neighbours in the list are chained into one lane, as the real
            // parents are not necessarily listed.
            shown.parents = matching
                .get(index + 1)
                .map(|next| vec![next.oid.clone()])
                .unwrap_or_default();
        }
        rows.push(HistoryRow::Commit(shown, open.is_some()));
        let Some(open) = open else {
            continue;
        };
        match &open.files {
            None => rows.push(HistoryRow::Message("Loading files…".into())),
            Some(Err(error)) => rows.push(HistoryRow::Message(error.clone())),
            Some(Ok(files)) => rows.extend(files.iter().map(|(kind, path)| HistoryRow::File {
                oid: commit.oid.clone(),
                kind: *kind,
                path: path.clone(),
            })),
        }
    }
    if rows.is_empty() {
        rows.push(HistoryRow::Message("No commits match.".into()));
    }
    rows
}

/// Width of the history list's author and time columns.
pub(crate) const AUTHOR_W: f32 = 96.0;
pub(crate) const TIME_W: f32 = 72.0;
const COLUMN_GAP: f32 = 12.0;

/// Where the author column starts, counted back from the row's right edge.
pub(crate) fn author_left(right: f32) -> f32 {
    right - 12.0 - TIME_W - COLUMN_GAP - AUTHOR_W
}

/// How long ago `timestamp` (Unix seconds) was, for the history's time column.
pub(crate) fn relative_time(timestamp: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    let seconds = (now - timestamp).max(0);
    let (value, unit) = match seconds {
        0..=59 => return "just now".to_owned(),
        60..=3599 => (seconds / 60, "min"),
        3600..=86_399 => (seconds / 3600, "h"),
        86_400..=2_591_999 => (seconds / 86_400, "d"),
        2_592_000..=31_535_999 => (seconds / 2_592_000, "mo"),
        _ => (seconds / 31_536_000, "y"),
    };
    format!("{value} {unit} ago")
}

/// What the three kinds of history row share.
struct HistoryRowFrame<'a> {
    rect: UiRect,
    /// Where the row's text starts, right of the graph lane.
    content: UiRect,
    background: VisualStyle,
    hovered: bool,
    columns: bool,
    repository: &'a std::path::Path,
    state: &'a Binding,
}

pub(crate) fn history_row(
    rect: UiRect,
    row: &HistoryRow,
    hovered: bool,
    columns: bool,
    graph: super::history_graph::RenderedRow,
    repository: &std::path::Path,
    state: &Binding,
    editor_focus: &UiFocusHandle,
) -> Element {
    let content = UiRect::new(
        rect.left + graph.width + 6.0,
        rect.top,
        rect.right,
        rect.bottom,
    );
    let background = if hovered || matches!(row, HistoryRow::Commit(_, true)) {
        VisualStyle::filled(theme::c().surface)
    } else {
        VisualStyle::default()
    };
    let frame = HistoryRowFrame {
        rect,
        content,
        background,
        hovered,
        columns,
        repository,
        state,
    };
    match row {
        HistoryRow::Message(message) => history_message_row(&frame, message, graph),
        HistoryRow::Commit(commit, open) => history_commit_row(&frame, commit, *open, graph),
        HistoryRow::File { oid, kind, path } => {
            history_file_row(&frame, oid, *kind, path, graph, editor_focus)
        }
    }
}

fn history_message_row(
    frame: &HistoryRowFrame,
    message: &str,
    graph: super::history_graph::RenderedRow,
) -> Element {
    let (rect, content) = (frame.rect, frame.content);
    panel(rect, VisualStyle::default())
        .child(graph.element)
        .child(text(
            UiRect::new(content.left, rect.top, rect.right - 12.0, rect.bottom),
            message.to_owned(),
            theme::mono(theme::c().text_ghost, theme::SMALL),
        ))
}

/// A commit's click toggles its files; a right press opens its menu.
fn history_commit_row(
    frame: &HistoryRowFrame,
    commit: &CommitSummary,
    open: bool,
    graph: super::history_graph::RenderedRow,
) -> Element {
    let HistoryRowFrame {
        rect,
        content,
        hovered,
        columns,
        ..
    } = *frame;
    let toggle_state = frame.state.clone();
    let root = frame.repository.to_path_buf();
    let oid = commit.oid.clone();
    let menu_state = frame.state.clone();
    let menu_root = frame.repository.to_path_buf();
    let menu_oid = commit.oid.clone();
    let author_left = author_left(rect.right);
    // Badges keep their right edge; the columns take the row's end.
    let badge_area = if columns {
        UiRect::new(
            content.left,
            rect.top,
            author_left - COLUMN_GAP + 12.0,
            rect.bottom,
        )
    } else {
        content
    };
    let (badges, subject_right) =
        super::history_badges::render(badge_area, &commit.oid, &commit.decorations);
    let subject = crate::ui::tabs::ellipsize(
        &commit.subject,
        (subject_right - content.left).max(0.0),
        theme::SMALL,
        400,
    );
    let mut row = panel(rect, frame.background)
        .key(format!("git-commit-{}", commit.oid))
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics({
            let mut semantics = Semantics::new(SemanticRole::Button).name(commit.subject.clone());
            semantics.state.expanded = Some(open);
            semantics
        })
        .cursor(CursorIcon::Pointer)
        .on_click(move || {
            // A right-click that opened this row's menu is not a click.
            let mut menu_open = false;
            toggle_state.try_update(|app| {
                menu_open = app.ui.menu.is_some();
                false
            });
            if !menu_open {
                toggle_state.dispatch(Command::ToggleCommit {
                    root: root.clone(),
                    oid: oid.clone(),
                });
            }
        })
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Right {
                let target = GitMenuTarget::HistoryCommit {
                    repository: menu_root.clone(),
                    oid: menu_oid.clone(),
                };
                let at = cx.window_point(pointer.point);
                menu_state.update(move |app| {
                    app.ui.menu = Some(GitMenu {
                        pos: (at.x, at.y),
                        target,
                        hover: None,
                    });
                });
            }
        })
        .child(graph.element)
        .child(commit_subject_label(
            rect,
            content.left,
            subject_right,
            subject,
            hovered,
        ));
    for badge in badges {
        row = row.child(badge);
    }
    if columns {
        row = history_commit_columns(row, rect, author_left, commit);
    }
    row
}

/// A commit's subject, clipped where the badges begin.
fn commit_subject_label(
    rect: UiRect,
    left: f32,
    right: f32,
    subject: String,
    hovered: bool,
) -> Element {
    clip(UiRect::new(left, rect.top, right, rect.bottom), 0.0, 0.0).child(text(
        UiRect::new(left, rect.top, rect.left + 2000.0, rect.bottom),
        subject,
        theme::mono(
            if hovered {
                theme::c().text
            } else {
                theme::c().text_dim
            },
            theme::SMALL,
        ),
    ))
}

/// The author and time columns at the end of a commit row.
fn history_commit_columns(
    row: Element,
    rect: UiRect,
    author_left: f32,
    commit: &CommitSummary,
) -> Element {
    row.child(
        clip(
            UiRect::new(author_left, rect.top, author_left + AUTHOR_W, rect.bottom),
            0.0,
            0.0,
        )
        .child(text(
            UiRect::new(author_left, rect.top, author_left + AUTHOR_W, rect.bottom),
            crate::ui::tabs::ellipsize(&commit.author, AUTHOR_W, theme::SMALL, 400),
            theme::mono(theme::c().text_muted, theme::SMALL),
        )),
    )
    .child(text(
        UiRect::new(
            rect.right - 12.0 - TIME_W,
            rect.top,
            rect.right - 12.0,
            rect.bottom,
        ),
        relative_time(commit.timestamp),
        theme::mono_right(theme::c().text_ghost, theme::SMALL),
    ))
}

/// A file of an expanded commit: a click opens that commit's changes at it.
fn history_file_row(
    frame: &HistoryRowFrame,
    oid: &str,
    kind: ChangeKind,
    path: &Path,
    graph: super::history_graph::RenderedRow,
    editor_focus: &UiFocusHandle,
) -> Element {
    let (rect, content) = (frame.rect, frame.content);
    let open_state = frame.state.clone();
    let open_focus = editor_focus.clone();
    let root = frame.repository.to_path_buf();
    let open_oid = oid.to_owned();
    let open_path = path.to_path_buf();
    let color = match kind {
        ChangeKind::Added | ChangeKind::Copied => theme::c().git.added,
        ChangeKind::Deleted => theme::c().git.deleted,
        _ => theme::c().git.modified,
    };
    panel(rect, frame.background)
        .key(format!("git-commit-{oid}-{}", path.display()))
        .child(graph.element)
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || {
            open_state.dispatch(Command::OpenCommitChanges {
                root: root.clone(),
                oid: open_oid.clone(),
                focus: Some(open_path.clone()),
            });
            open_focus.focus();
        })
        .child(text(
            UiRect::new(
                content.left + 12.0,
                rect.top,
                content.left + 24.0,
                rect.bottom,
            ),
            kind.indicator(),
            theme::mono_bold(color, theme::SMALL),
        ))
        .child(path_label(
            UiRect::new(
                content.left + 26.0,
                rect.top,
                rect.right - 12.0,
                rect.bottom,
            ),
            path,
            true,
            frame.hovered,
        ))
}

/// Tag rows expose hover details and context actions.
pub(crate) fn tag_row(
    rect: UiRect,
    tag: &TagInfo,
    hovered: bool,
    repository: &std::path::Path,
    state: &Binding,
) -> Element {
    let label_rect = UiRect::new(rect.left + 30.0, rect.top, rect.right - 12.0, rect.bottom);
    let label =
        crate::ui::tabs::ellipsize(&tag.name, label_rect.width().max(0.0), theme::SMALL, 400);
    let row = panel(
        rect,
        if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        },
    )
    .key(format!("git-tag-{}", tag.name))
    .semantics(Semantics::new(SemanticRole::Label).name(format!("Tag: {}", tag.name)))
    .child(crate::ui::drawer::drawer_icon(
        UiId::owned(format!("git-tag-icon-{}", tag.name)),
        "git-ref-tag",
        theme::icon_rect(UiRect::new(
            rect.left + 10.0,
            rect.top + 4.0,
            rect.left + 22.0,
            rect.bottom - 4.0,
        )),
        theme::syntax_color(HighlightId::TYPE),
    ))
    .child(clip(label_rect, 0.0, 0.0).child(text(
        label_rect,
        label,
        theme::mono(
            if hovered {
                theme::c().text
            } else {
                theme::c().text_dim
            },
            theme::SMALL,
        ),
    )));
    tag_context_menu(row, repository, tag.name.clone(), state)
}

pub(crate) fn tag_context_menu(
    element: Element,
    repository: &std::path::Path,
    name: String,
    state: &Binding,
) -> Element {
    let state = state.clone();
    let repository = repository.to_path_buf();
    element
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Right {
                let at = cx.window_point(pointer.point);
                state.update(|app| {
                    app.ui.clear_hover_cards();
                    app.ui.menu = Some(GitMenu {
                        pos: (at.x, at.y),
                        target: GitMenuTarget::Tags {
                            repository: repository.clone(),
                            name: name.clone(),
                        },
                        hover: None,
                    });
                });
                cx.stop_propagation();
            }
        })
}

/// A collapsible section title with right-hand buttons.
pub(crate) fn section_header(
    rect: UiRect,
    filter: u8,
    title: &'static str,
    collapsed: bool,
    buttons: Vec<RowButton>,
    count: usize,
    state: Binding,
) -> Element {
    let visual_title = match filter {
        CONFLICTS => "Conflicts",
        STAGED => "Staged",
        UNSTAGED => "Unstaged",
        UNTRACKED => "Untracked",
        _ => title,
    };
    let title_width = crate::ui::components::text::SingleLineText::new(
        visual_title,
        UiRect::new(0.0, 0.0, 1000.0, rect.height()),
        theme::sans(theme::c().text_muted, 11.0),
    )
    .width();
    let count_left = rect.left + 31.0 + title_width;
    let chevron_id = match filter {
        CONFLICTS => "git-section-conflicts-chevron",
        STAGED => "git-section-staged-chevron",
        UNSTAGED => "git-section-unstaged-chevron",
        UNTRACKED => "git-section-untracked-chevron",
        STASHES => "git-section-stashes-chevron",
        WORKTREES => "git-section-worktrees-chevron",
        TAGS => "git-section-tags-chevron",
        _ => "git-section-history-chevron",
    };
    let section = panel(rect, VisualStyle::filled(theme::c().sidebar))
        .key(format!("git-section-{filter}"))
        .semantics({
            let mut semantics = Semantics::new(SemanticRole::Button).name(title);
            semantics.state.expanded = Some(!collapsed);
            semantics
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || {
            state.update(move |app| {
                if filter == TAGS && app.ui.menu.is_some() {
                    return;
                }
                if !app.ui.collapsed_sections.insert(filter) {
                    app.ui.collapsed_sections.remove(&filter);
                }
                if filter >= STASHES {
                    app.ui.details_scroll = 0.0;
                    app.ui.clear_hover_cards();
                }
            });
        })
        .child(crate::ui::drawer::drawer_icon(
            chevron_id,
            if collapsed {
                "chevron-right"
            } else {
                "chevron-down"
            },
            theme::icon_rect(UiRect::new(
                rect.left + 9.0,
                rect.top + 5.0,
                rect.left + 21.0,
                rect.top + 17.0,
            )),
            theme::c().text_ghost,
        ))
        .child(text(
            UiRect::new(rect.left + 25.0, rect.top, rect.right - 12.0, rect.bottom),
            visual_title,
            theme::sans(theme::c().text_muted, 11.0),
        ))
        .child(text(
            UiRect::new(count_left, rect.top, count_left + 42.0, rect.bottom),
            count.to_string(),
            theme::sans(theme::c().text_ghost, 10.0),
        ));
    if buttons.is_empty() {
        section
    } else {
        row_buttons(section, rect, rect.right - 12.0, buttons)
    }
}

#[allow(clippy::too_many_arguments)]
/// The hover buttons of a worktree row: open, add, and delete when allowed.
fn worktree_buttons(
    worktree: &WorktreeInfo,
    repository: &RepositorySnapshot,
    main: bool,
    current: bool,
    state: &Binding,
) -> Vec<RowButton> {
    let mut buttons = Vec::new();
    let open_state = state.clone();
    let path = worktree.path.clone();
    buttons.push(RowButton {
        key: format!("worktree-open-{}", path.display()),
        icon: "worktree-open",
        name: "Open Worktree (Add and Select)",
        on_click: Box::new(move || {
            open_state.dispatch(Command::OpenWorktree { path: path.clone() });
        }),
    });
    let add_state = state.clone();
    let path = worktree.path.clone();
    buttons.push(RowButton {
        key: format!("worktree-add-{}", path.display()),
        icon: "plus",
        name: "Add Worktree to Workspace",
        on_click: Box::new(move || {
            add_state.dispatch(Command::AddWorktreeFolder { path: path.clone() });
        }),
    });
    if !main && !current && worktree.locked.is_none() {
        let source = repository.worktree_root.clone();
        let path = worktree.path.clone();
        let delete_state = state.clone();
        buttons.push(RowButton {
            key: format!("worktree-delete-{}", path.display()),
            icon: "trash",
            name: "Delete Worktree",
            on_click: Box::new(move || {
                delete_state.dispatch(Command::RequestRemoveWorktree {
                    repository: source.clone(),
                    path: path.clone(),
                    force: false,
                });
            }),
        });
    }
    buttons
}

/// The second line of a worktree row: its branch and what is special about it.
fn worktree_detail(worktree: &WorktreeInfo, current: bool) -> String {
    let mut detail = worktree.branch.clone().unwrap_or_else(|| {
        if worktree.bare {
            "Bare repository".into()
        } else {
            format!(
                "Detached HEAD · {}",
                worktree.oid.chars().take(8).collect::<String>()
            )
        }
    });
    if current {
        detail.insert_str(0, "Current · ");
    }
    if let Some(reason) = &worktree.locked {
        detail.insert_str(0, "Locked · ");
        if !reason.is_empty() {
            detail.push_str(&format!(": {reason}"));
        }
    }
    detail
}

pub(crate) fn worktree_row(
    rect: UiRect,
    worktree: &WorktreeInfo,
    repository: &RepositorySnapshot,
    main: bool,
    hovered: bool,
    enabled: bool,
    state: Binding,
    _store: Snapshot,
) -> Element {
    let current = worktree.path == repository.worktree_root;
    let buttons = if hovered && enabled && !worktree.bare {
        worktree_buttons(worktree, repository, main, current, &state)
    } else {
        Vec::new()
    };
    let label_right = rect.right - BUTTON_W * buttons.len() as f32 - 12.0;
    let detail = worktree_detail(worktree, current);
    let name = crate::ui::tabs::ellipsize(
        &repository_name(&worktree.path),
        (label_right - rect.left - 26.0).max(0.0),
        theme::UI_SIZE,
        400,
    );
    let detail_label = crate::ui::tabs::ellipsize(
        &detail,
        (label_right - rect.left - 26.0).max(0.0),
        theme::SMALL,
        400,
    );
    let open_state = state;
    let path = worktree.path.clone();
    let bare = worktree.bare;
    let mut row = panel(
        rect,
        if hovered {
            VisualStyle::filled(theme::c().active_line)
        } else {
            VisualStyle::default()
        },
    )
    .key(format!("git-worktree-{}", worktree.path.display()))
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(Semantics::new(SemanticRole::Button).name(format!(
        "{} · {detail}",
        crate::ui::display_path(&worktree.path)
    )))
    .cursor(if bare {
        CursorIcon::Default
    } else {
        CursorIcon::Pointer
    })
    .on_click(move || {
        if !bare {
            open_state.dispatch(Command::OpenWorktree { path: path.clone() });
        }
    })
    .child(text(
        UiRect::new(rect.left + 20.0, rect.top, label_right, rect.top + ROW_H),
        name,
        theme::mono(
            if current {
                theme::c().accent
            } else {
                theme::c().text
            },
            theme::UI_SIZE,
        ),
    ))
    .child(text(
        UiRect::new(rect.left + 20.0, rect.top + ROW_H, label_right, rect.bottom),
        detail_label,
        theme::mono(theme::c().text_dim, theme::SMALL),
    ));
    row = row_buttons(row, rect, rect.right - 8.0, buttons);
    row
}

/// A stash: its message, and apply, pop and drop while hovered.
pub(crate) fn stash_row(
    rect: UiRect,
    stash: &StashInfo,
    hovered: bool,
    state: Binding,
    _store: Snapshot,
) -> Element {
    let trailing_w = if hovered { BUTTON_W * 3.0 + 12.0 } else { 64.0 };
    let mut row = panel(
        rect,
        if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        },
    )
    .key(format!("git-stash-{}", stash.oid))
    .child(crate::ui::drawer::drawer_icon(
        "git-stash-row-icon",
        "git-stash",
        UiRect::new(
            rect.left + 11.0,
            rect.top + (rect.height() - 12.0) / 2.0,
            rect.left + 23.0,
            rect.top + (rect.height() + 12.0) / 2.0,
        ),
        theme::c().text_ghost,
    ))
    .child(
        clip(
            UiRect::new(
                rect.left + 30.0,
                rect.top,
                rect.right - trailing_w,
                rect.bottom,
            ),
            0.0,
            0.0,
        )
        .child(text(
            UiRect::new(rect.left + 30.0, rect.top, rect.left + 2000.0, rect.bottom),
            stash.message.clone(),
            theme::mono(
                if hovered {
                    theme::c().text
                } else {
                    theme::c().text_dim
                },
                theme::SMALL,
            ),
        )),
    );
    if !hovered {
        return row.child(text(
            UiRect::new(rect.right - 62.0, rect.top, rect.right - 12.0, rect.bottom),
            format!("stash@{{{}}}", stash.index),
            theme::mono_right(theme::c().text_ghost, 9.0),
        ));
    }
    let buttons = [
        ("git-stash-apply", "Apply Stash", StashAction::Apply),
        ("git-stash-pop", "Pop Stash", StashAction::Pop),
        ("trash", "Drop Stash", StashAction::Drop),
    ]
    .into_iter()
    .map(|(icon, name, action)| {
        let action_state = state.clone();

        let oid = stash.oid.clone();
        RowButton {
            key: format!("git-stash-{}-{action:?}", stash.oid),
            icon,
            name,
            on_click: Box::new(move || match action {
                StashAction::Apply => {
                    action_state.dispatch(Command::ApplyStash {
                        oid: oid.clone(),
                        pop: false,
                    });
                }
                StashAction::Pop => {
                    action_state.dispatch(Command::ApplyStash {
                        oid: oid.clone(),
                        pop: true,
                    });
                }
                StashAction::Drop => {
                    action_state.dispatch(Command::RequestDropStash { oid: oid.clone() });
                }
            }),
        }
    })
    .collect();
    row = row_buttons(row, rect, rect.right - 8.0, buttons);
    row
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum StashAction {
    Apply,
    Pop,
    Drop,
}

/// The title bar label for an operation in progress, with its progress.
pub(crate) fn operation_label(repository: &RepositorySnapshot) -> Option<String> {
    let label = match repository.repository_state {
        RepositoryState::MergeInProgress => "MERGING",
        RepositoryState::RebaseInProgress => "REBASING",
        RepositoryState::CherryPickInProgress => "CHERRY-PICKING",
        RepositoryState::RevertInProgress => "REVERTING",
        RepositoryState::Bisecting => "BISECTING",
        RepositoryState::Normal | RepositoryState::DetachedHead | RepositoryState::UnbornBranch => {
            return None;
        }
    };
    Some(match repository.operation_step {
        Some((step, total)) => format!("{label} {step}/{total}"),
        None => label.to_owned(),
    })
}

pub(crate) const BUTTON_W: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowAction {
    OpenFile,
    Stage,
    Unstage,
    Discard,
    /// Resolve a conflict with the checked-out side (`--ours`).
    KeepCurrent,
    /// Resolve a conflict with the side being merged in (`--theirs`).
    TakeIncoming,
}

/// Buttons on a section header, left to right.
pub(crate) fn section_actions(section: u8) -> &'static [RowAction] {
    match section {
        STAGED => &[],
        UNSTAGED | UNTRACKED => &[RowAction::Discard],
        // Marking every conflict resolved at once is too easy to regret.
        _ => &[],
    }
}

/// Buttons on a file row, left to right.
pub(crate) fn file_actions(section: u8) -> &'static [RowAction] {
    match section {
        STAGED => &[RowAction::OpenFile],
        CONFLICTS => &[
            RowAction::OpenFile,
            RowAction::KeepCurrent,
            RowAction::TakeIncoming,
            RowAction::Stage,
        ],
        _ => &[RowAction::OpenFile, RowAction::Discard],
    }
}

impl RowAction {
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::OpenFile => "go-to-file",
            Self::Stage => "plus",
            Self::Unstage => "minus",
            Self::Discard => "discard",
            Self::KeepCurrent => "arrow-left",
            Self::TakeIncoming => "arrow-right",
        }
    }

    pub(crate) fn section_name(self, section: u8) -> &'static str {
        match self {
            Self::OpenFile | Self::KeepCurrent | Self::TakeIncoming => self.file_name(section),
            Self::Stage => "Stage All Changes",
            Self::Unstage => "Unstage All Changes",
            Self::Discard if section == UNTRACKED => "Delete All Untracked Files",
            Self::Discard => "Discard All Changes",
        }
    }

    pub(crate) fn file_name(self, section: u8) -> &'static str {
        match self {
            Self::OpenFile => "Open File",
            Self::Stage if section == CONFLICTS => "Mark as Resolved",
            Self::Stage => "Stage Changes",
            Self::Unstage => "Unstage Changes",
            Self::Discard if section == UNTRACKED => "Delete File",
            Self::Discard => "Discard Changes",
            Self::KeepCurrent => "Keep Current (Ours)",
            Self::TakeIncoming => "Take Incoming (Theirs)",
        }
    }

    /// Run a Git action on `paths` from `section`. Opening a file needs the
    /// editor, so rows handle it themselves.
    pub(crate) fn run(self, state: &Binding, store: &Snapshot, section: u8, paths: Vec<PathBuf>) {
        match self {
            Self::OpenFile => {}
            Self::Stage => {
                state.dispatch(Command::StagePaths { paths });
            }
            Self::Unstage => {
                state.dispatch(Command::UnstagePaths { paths });
            }
            Self::Discard if section == UNTRACKED => {
                state.dispatch(Command::RequestDiscard {
                    tracked: Vec::new(),
                    untracked: paths,
                });
            }
            Self::Discard => {
                // A mixed list holds untracked files too, which are deleted, not restored.
                let snapshot = store.get();
                let (untracked, tracked): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| {
                    snapshot
                        .active()
                        .and_then(|repository| repository.files.get(path))
                        .is_some_and(|file| file.worktree == ChangeKind::Untracked)
                });
                state.dispatch(Command::RequestDiscard { tracked, untracked });
            }
            Self::KeepCurrent | Self::TakeIncoming => {
                let side = if self == Self::KeepCurrent {
                    ConflictSide::Ours
                } else {
                    ConflictSide::Theirs
                };
                for path in paths {
                    state.dispatch(Command::ResolveConflict { path, side });
                }
            }
        }
    }
}

pub(crate) struct RowButton {
    key: String,
    icon: &'static str,
    name: &'static str,
    on_click: Box<dyn Fn() + Send + Sync>,
}

/// Add `buttons` to `row`, right-aligned to end at `right`.
pub(crate) fn row_buttons(
    mut row: Element,
    rect: UiRect,
    right: f32,
    buttons: Vec<RowButton>,
) -> Element {
    let mut left = right - BUTTON_W * buttons.len() as f32;
    for button in buttons {
        let slot = UiRect::new(left, rect.top + 1.0, left + BUTTON_W, rect.bottom - 1.0);
        let on_click = button.on_click;
        let icon_key = button.key.clone();
        row = row.child(
            Element::new(move |cx| {
                let style = if cx.context.interaction_flags(&cx.id).hovered {
                    VisualStyle::filled(theme::c().active_line).radius(3.0)
                } else {
                    VisualStyle::default()
                };
                UiElement::panel(cx.id, slot, style).children(cx.children)
            })
            .key(button.key)
            .event_policy(EventPolicy::INTERACTIVE)
            .semantics(Semantics::new(SemanticRole::Button).name(button.name))
            .cursor(CursorIcon::Pointer)
            .on_pointer_down_with_button(move |cx, _pointer, button| {
                if button == PointerButton::Left {
                    cx.stop_propagation();
                }
            })
            .on_click(move |cx: &mut UiEventContext| {
                on_click();
                cx.stop_propagation();
            })
            .child(crate::ui::drawer::drawer_icon(
                lgui::core::UiId::owned(format!("{icon_key}-icon")),
                button.icon,
                UiRect::new(
                    slot.left + 3.0,
                    slot.top + (slot.height() - 14.0) / 2.0,
                    slot.left + 17.0,
                    slot.top + (slot.height() + 14.0) / 2.0,
                ),
                theme::c().text_muted,
            )),
        );
        left += BUTTON_W;
    }
    row
}

/// The side of a change a file row shows: the staged or the working one, as
/// the section it sits in decides.
fn file_side_kind(file_state: &FileState, section: u8) -> ChangeKind {
    let side_kind = if section == STAGED {
        file_state.index
    } else {
        file_state.worktree
    };
    if file_state.conflict.is_some() || section == CONFLICTS {
        ChangeKind::Unmerged
    } else if side_kind == ChangeKind::Unmodified {
        file_state.display_kind()
    } else {
        side_kind
    }
}

/// What a pointer press on a changed file's row acts on.
#[derive(Clone)]
struct FilePress {
    repository: PathBuf,
    path: PathBuf,
    target: DiffTarget,
    section: u8,
    order: std::sync::Arc<Vec<PathBuf>>,
    state: Binding,
}

impl FilePress {
    fn pressed(
        &self,
        cx: &mut UiEventContext,
        pointer: lgui::core::PointerData,
        button: PointerButton,
    ) {
        match button {
            PointerButton::Left => {
                // Like Explorer, defer opening until release so a drag can
                // land on a pane or create a split instead of opening Changes.
                let request = crate::features::git::DiffRequest {
                    repository_root: self.repository.clone(),
                    path: self.path.clone(),
                    target: self.target,
                };
                let at = cx.window_point(pointer.point);
                self.state.dispatch(Command::PressChange {
                    request,
                    untracked: self.section == UNTRACKED,
                    point: (at.x, at.y),
                    section: self.section,
                    order: self.order.clone(),
                });
            }
            PointerButton::Right => {
                let at = cx.window_point(pointer.point);
                self.open_menu((at.x, at.y));
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn open_menu(&self, pos: (f32, f32)) {
        let target = GitMenuTarget::File {
            repository: self.repository.clone(),
            path: self.path.clone(),
            section: self.section,
        };
        let selection_key = (self.section, self.path.clone());
        self.state.update(move |app| {
            // Right-clicking outside the selection starts over.
            if !app.ui.selection.contains(&selection_key) {
                app.ui.selection.clear();
                app.ui.selection_anchor = None;
            }
            app.ui.menu = Some(GitMenu {
                pos,
                target,
                hover: None,
            });
        });
    }
}

/// The hover actions of a file row, right-aligned over its indicator.
fn file_action_buttons(
    actions: &[RowAction],
    row_key: &str,
    press: &FilePress,
    store: &Snapshot,
    editor_focus: &UiFocusHandle,
) -> Vec<RowButton> {
    let section = press.section;
    actions
        .iter()
        .map(|&action| {
            let action_state = press.state.clone();
            let action_store = store.clone();
            let action_path = press.path.clone();
            let open_path = press.repository.join(&press.path);
            let open_focus = editor_focus.clone();
            RowButton {
                key: format!("{row_key}-{action:?}"),
                icon: action.icon(),
                name: action.file_name(section),
                on_click: Box::new(move || {
                    if action == RowAction::OpenFile {
                        if action_state.dispatch(Command::OpenFile {
                            path: open_path.clone(),
                        }) {
                            open_focus.focus();
                        }
                    } else {
                        action.run(
                            &action_state,
                            &action_store,
                            section,
                            vec![action_path.clone()],
                        );
                    }
                }),
            }
        })
        .collect()
}

/// The box that only chooses what the next commit takes; nothing is staged here.
fn commit_choice_box(
    rect: UiRect,
    row_key: &str,
    path: &Path,
    section: u8,
    check: CheckState,
    state: &Binding,
) -> Element {
    let choose_state = state.clone();
    let choose_path = path.to_path_buf();
    let untracked = section == UNTRACKED;
    crate::ui::git::drawer::check_box(
        UiRect::new(rect.right - 26.0, rect.top, rect.right - 6.0, rect.bottom),
        format!("{row_key}-staged"),
        format!(
            "{} {}",
            if check == CheckState::Checked {
                "Leave out of commit"
            } else {
                "Include in commit"
            },
            path.display()
        ),
        check,
        section != CONFLICTS,
        move || {
            let path = choose_path.clone();
            choose_state.update(move |app| app.ui.commit_selection.toggle_file(path, untracked));
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn file_row(
    rect: UiRect,
    path: PathBuf,
    // Folders above it in a grouped section: indented, by file name.
    depth: usize,
    file_state: FileState,
    section: u8,
    target: DiffTarget,
    active: bool,
    hovered: bool,
    // Picked with Ctrl/Shift-click, together with `order`: the section's
    // visible files in row order, for Shift range selection.
    selected: bool,
    check: CheckState,
    order: std::sync::Arc<Vec<PathBuf>>,
    repository_root: PathBuf,
    state: Binding,
    store: Snapshot,
    editor_focus: UiFocusHandle,
) -> Element {
    let side_kind = file_side_kind(&file_state, section);
    let actions = file_actions(section)
        .iter()
        .copied()
        .filter(|action| {
            section == CONFLICTS || !matches!(action, RowAction::Stage | RowAction::Unstage)
        })
        .collect::<Vec<_>>();
    // Reserve room for action buttons only while the row is hovered.
    let trailing_w = if hovered {
        BUTTON_W * actions.len() as f32 + 34.0
    } else {
        44.0
    };
    let indent = depth as f32 * TREE_INDENT;
    let name_left = rect.left + 32.0 + indent;
    let name_viewport = UiRect::new(name_left, rect.top, rect.right - trailing_w, rect.bottom);
    let row_key = format!("git-file-{target:?}-{}", path.display());
    let press = FilePress {
        repository: repository_root,
        path: path.clone(),
        target,
        section,
        order,
        state: state.clone(),
    };
    let pressed = press.clone();
    let mut row = Element::new(move |cx| {
        let style = if active || selected {
            VisualStyle::filled(theme::c().active_line)
        } else if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        };
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .key(row_key.clone())
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .on_pointer_down_with_button(move |cx, pointer, button| pressed.pressed(cx, pointer, button))
    .child(crate::ui::drawer::drawer_icon(
        UiId::owned(format!("{row_key}-file-icon")),
        crate::ui::file_icons::icon_for_file(
            &path.file_name().unwrap_or_default().to_string_lossy(),
        ),
        UiRect::new(
            rect.left + 10.0 + indent,
            rect.top + (rect.height() - 16.0) / 2.0,
            rect.left + 26.0 + indent,
            rect.top + (rect.height() + 16.0) / 2.0,
        ),
        theme::c().text_muted,
    ))
    .child(change_path_label(
        name_viewport,
        &path,
        // Grouped rows sit under their folder row already.
        depth == 0,
        side_kind,
    ))
    .child(commit_choice_box(
        rect, &row_key, &path, section, check, &state,
    ));
    if active {
        row = row.child(panel(
            UiRect::new(rect.left, rect.top, rect.left + 2.0, rect.bottom),
            VisualStyle::filled(theme::c().accent),
        ));
    }
    if !hovered {
        return row.child(text(
            UiRect::new(rect.right - 40.0, rect.top, rect.right - 26.0, rect.bottom),
            side_kind.indicator(),
            theme::mono(change_color(side_kind), 10.0).centered(),
        ));
    }
    let buttons = file_action_buttons(&actions, &row_key, &press, &store, &editor_focus);
    row_buttons(row, rect, rect.right - 30.0, buttons)
}

/// Which section's folder actions suit files of these kinds: unstaging when all
/// are staged, discarding untracked files when all are untracked, else the
/// unstaged actions.
fn folder_actions_section(kinds: impl Iterator<Item = u8>) -> u8 {
    let kinds = kinds.collect::<Vec<_>>();
    let all = |kind: u8| kinds.iter().all(|&k| k == kind);
    if all(STAGED) {
        STAGED
    } else if all(UNTRACKED) {
        UNTRACKED
    } else {
        UNSTAGED
    }
}

/// The collapsible Changes header: label, folder grouping and commit selection.
fn changes_header(rect: UiRect, collapsed: bool, info: ChangesInfo, state: Binding) -> Element {
    let ChangesInfo {
        check,
        files,
        grouped,
    } = info;
    let toggle_state = state.clone();
    let stage_state = state.clone();
    let group_state = state.clone();
    let c = theme::c();
    // The collapse target is its own layer under the controls: a click on a
    // control must not also reach it, so the controls are siblings above it.
    let collapse = panel(rect, VisualStyle::default())
        .key(format!("git-section-{CHANGES}"))
        .semantics({
            let mut semantics = Semantics::new(SemanticRole::Button).name("Changes");
            semantics.state.expanded = Some(!collapsed);
            semantics
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || {
            toggle_state.update(|app| {
                if !app.ui.collapsed_sections.insert(CHANGES) {
                    app.ui.collapsed_sections.remove(&CHANGES);
                }
            });
        });
    let section = panel(rect, VisualStyle::filled(c.sidebar))
        .child(collapse)
        .child(crate::ui::drawer::drawer_icon(
            "git-section-changes-chevron",
            if collapsed {
                "chevron-right"
            } else {
                "chevron-down"
            },
            theme::icon_rect(UiRect::new(
                rect.left + 6.0,
                rect.top + 7.0,
                rect.left + 18.0,
                rect.top + 19.0,
            )),
            c.text_ghost,
        ))
        .child(crate::ui::git::drawer::check_box(
            UiRect::new(rect.right - 26.0, rect.top, rect.right - 6.0, rect.bottom),
            "git-changes-staged".into(),
            if check == CheckState::Checked {
                "Leave all changes out of the commit".into()
            } else {
                "Include all changes in the commit".into()
            },
            check,
            !files.is_empty(),
            move || {
                let all = check != CheckState::Checked;
                let files = files.clone();
                stage_state.update(move |app| {
                    app.ui.commit_selection.set_all(
                        files
                            .iter()
                            .map(|(path, untracked)| (path.as_path(), *untracked)),
                        all,
                    )
                });
            },
        ))
        .child(text(
            UiRect::new(rect.left + 24.0, rect.top, rect.right - 52.0, rect.bottom),
            "Changes",
            theme::sans(c.text_soft, 12.0),
        ));
    // Repository operations live beside the branch in the title bar.
    let toggle = UiRect::new(
        rect.right - 48.0,
        rect.top + 1.0,
        rect.right - 28.0,
        rect.bottom - 1.0,
    );
    section.child(group_toggle(toggle, grouped, &group_state))
}

/// Every changed file of the active repository that a commit may take, with
/// whether it is new to Git. Conflicted files are left out: they are resolved,
/// not chosen.
pub(crate) fn changed_files(git: &crate::features::git::GitStoreSnapshot) -> Vec<(PathBuf, bool)> {
    let Some(repository) = git.active() else {
        return Vec::new();
    };
    let Some(sections) = git
        .presentation
        .repositories
        .get(&repository.id)
        .map(|prepared| &prepared.sections)
    else {
        return Vec::new();
    };
    let conflicts = sections[CONFLICTS as usize]
        .iter()
        .collect::<std::collections::HashSet<_>>();
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    for filter in [UNSTAGED, UNTRACKED, STAGED] {
        for path in &sections[filter as usize] {
            if !conflicts.contains(path) && seen.insert(path) {
                files.push((path.clone(), filter == UNTRACKED));
            }
        }
    }
    files
}

/// The folder rows of a grouped list that stay pinned at the top while their
/// contents scroll: the folders around the first row in sight, outermost first,
/// as `(row index, top)`. The innermost slides up as its folder ends.
fn sticky_folders(
    rows: &[OwnedChangeRow],
    rows_top: f32,
    viewport_top: f32,
    scroll: f32,
) -> Vec<(usize, f32)> {
    if scroll <= 0.0 {
        return Vec::new();
    }
    let row_y = |index: usize| rows_top + index as f32 * CHANGE_ROW_H - scroll;
    let mut stack: Vec<usize> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let depth = row.depth();
        while stack.last().is_some_and(|&top| rows[top].depth() >= depth) {
            stack.pop();
        }
        // The first row not hidden under the pinned folders above it.
        if row_y(index) >= viewport_top + stack.len() as f32 * CHANGE_ROW_H - 0.5 {
            break;
        }
        if matches!(row, OwnedChangeRow::Folder { .. }) {
            stack.push(index);
        }
    }
    stack
        .iter()
        .enumerate()
        .map(|(slot, &folder)| {
            let slot_top = viewport_top + slot as f32 * CHANGE_ROW_H;
            let depth = rows[folder].depth();
            let ends = rows
                .iter()
                .enumerate()
                .skip(folder + 1)
                .find(|(_, row)| row.depth() <= depth)
                .map(|(index, _)| row_y(index) - CHANGE_ROW_H);
            (folder, ends.map_or(slot_top, |end| slot_top.min(end)))
        })
        .collect()
}

/// Folder collapse key of the commit changes list, apart from the repository's own.
const COMMIT_CHANGES: u8 = 9;

/// The button that flips the changes list between a flat list and folders.
fn group_toggle(toggle: UiRect, grouped: bool, state: &Binding) -> Element {
    let state = state.clone();
    panel(toggle, VisualStyle::default().radius(4.0))
        .key("git-group-by-folder")
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name(if grouped {
            "View as List"
        } else {
            "Group by Folder"
        }))
        .on_click(move || state.update(|app| app.ui.tree_view = !app.ui.tree_view))
        .child(crate::ui::drawer::drawer_icon(
            "git-group-icon",
            if grouped { "list-flat" } else { "list-tree" },
            theme::icon_rect(toggle),
            theme::c().text_muted,
        ))
        .into()
}

/// What the commit's file list draws, in viewport or content coordinates as
/// each part needs.
#[derive(Default)]
struct CommitListOut {
    content: Vec<Element>,
    sticky: Vec<Element>,
    hover_targets: Vec<(UiRect, GitHover)>,
}

/// Everything the rows of a commit's file list read.
struct CommitListCx<'a> {
    rect: UiRect,
    list: UiRect,
    scroll: f32,
    rows_top: f32,
    rows: &'a [OwnedChangeRow],
    kinds: std::collections::HashMap<PathBuf, ChangeKind>,
    view: &'a crate::ui::git::commands::CommitChangesView,
    app: &'a GitPanelState,
    state: &'a Binding,
    store: &'a Snapshot,
}

impl CommitListCx<'_> {
    fn draw_rows(&self, out: &mut CommitListOut) {
        let visible = visible_rows_with_height(
            self.rows_top,
            self.list.top + self.scroll,
            self.list.bottom + self.scroll,
            self.rows.len(),
            CHANGE_ROW_H,
        );
        for index in visible.clone() {
            let row_y = self.rows_top + index as f32 * CHANGE_ROW_H;
            let row_rect =
                UiRect::new(self.rect.left, row_y, self.rect.right, row_y + CHANGE_ROW_H);
            self.draw_row(&self.rows[index], row_rect, out);
        }
        if self.app.ui.tree_view {
            TreeGuides::new(self.list, self.scroll, self.rect.left + 14.0, TREE_INDENT).append(
                &mut out.content,
                visible.clone().map(|index| {
                    (
                        self.rows_top + index as f32 * CHANGE_ROW_H,
                        self.rows[index].depth(),
                    )
                }),
                self.rows_top + visible.end as f32 * CHANGE_ROW_H,
            );
            self.pin_folders(out);
        }
    }

    fn draw_row(&self, row: &OwnedChangeRow, row_rect: UiRect, out: &mut CommitListOut) {
        let hover = match row {
            OwnedChangeRow::Folder { path, .. } => GitHover::Folder(COMMIT_CHANGES, path.clone()),
            OwnedChangeRow::File { path, .. } => {
                GitHover::CommitFile(self.view.revision.clone(), path.clone())
            }
        };
        let hovered = self.app.ui.hover.as_ref() == Some(&hover);
        out.hover_targets.push((
            UiRect::new(
                row_rect.left,
                row_rect.top - self.scroll,
                row_rect.right,
                row_rect.bottom - self.scroll,
            ),
            hover,
        ));
        out.content.push(match row {
            OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } => folder_row(
                row_rect,
                COMMIT_CHANGES,
                STAGED,
                path,
                label,
                *depth,
                *expanded,
                files.clone(),
                hovered,
                false,
                self.state,
                self.store,
            ),
            OwnedChangeRow::File { path, depth } => commit_file_row(
                row_rect,
                path.clone(),
                *depth,
                self.kinds
                    .get(path)
                    .copied()
                    .unwrap_or(ChangeKind::Modified),
                hovered,
                self.view,
                self.state,
            ),
        });
    }

    /// Folders scrolled past the top stay pinned there.
    fn pin_folders(&self, out: &mut CommitListOut) {
        // Pinned rows are outside the scrolling clip, in viewport coordinates.
        let pinned_guides = TreeGuides::new(self.list, 0.0, self.rect.left + 14.0, TREE_INDENT);
        let mut pinned = 0;
        for (index, top) in sticky_folders(self.rows, self.rows_top, self.list.top, self.scroll) {
            let OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } = &self.rows[index]
            else {
                continue;
            };
            let row_rect = UiRect::new(self.rect.left, top, self.rect.right, top + CHANGE_ROW_H);
            let hover = GitHover::Folder(COMMIT_CHANGES, path.clone());
            let hovered = self.app.ui.hover.as_ref() == Some(&hover);
            // Match the pinned layers below: parents paint last, above their children.
            out.hover_targets
                .insert(out.hover_targets.len() - pinned, (row_rect, hover));
            pinned += 1;
            out.sticky.insert(
                0,
                pinned_guides.pinned(
                    panel(row_rect, VisualStyle::filled(theme::c().sidebar)).child(folder_row(
                        row_rect,
                        COMMIT_CHANGES,
                        STAGED,
                        path,
                        label,
                        *depth,
                        *expanded,
                        files.clone(),
                        hovered,
                        true,
                        self.state,
                        self.store,
                    )),
                    row_rect,
                    *depth,
                ),
            );
        }
    }
}

/// The commit, its subject once known, and the repository when it is not the
/// one the panel otherwise follows.
fn commit_changes_title(
    app: &GitPanelState,
    git: &crate::features::git::GitStoreSnapshot,
    view: &crate::ui::git::commands::CommitChangesView,
) -> String {
    let mut title = crate::features::git::diff_document::short_oid(&view.revision).to_owned();
    if let Some(Ok(details)) = app.model.commit_detail(&view.revision)
        && let Some(subject) = details.message.lines().next()
    {
        title.push_str("  ");
        title.push_str(subject);
    }
    if git
        .active()
        .is_some_and(|repository| repository.worktree_root != view.root)
        && let Some(name) = view.root.file_name()
    {
        title.push_str("  ·  ");
        title.push_str(&name.to_string_lossy());
    }
    title
}

/// The title strip of the commit's file list, with its group toggle.
fn commit_changes_header(
    header_rect: UiRect,
    title: String,
    grouped: bool,
    state: &Binding,
) -> [Element; 2] {
    let c = theme::c();
    let toggle = UiRect::new(
        header_rect.right - 30.0,
        header_rect.top + 1.0,
        header_rect.right - 6.0,
        header_rect.bottom - 1.0,
    );
    let strip = panel(header_rect, VisualStyle::filled(c.sidebar))
        .key("git-commit-changes-header")
        .semantics(Semantics::new(SemanticRole::Group).name("Commit changes"))
        .child(
            clip(
                UiRect::new(
                    header_rect.left + 12.0,
                    header_rect.top,
                    toggle.left - 6.0,
                    header_rect.bottom,
                ),
                0.0,
                0.0,
            )
            .child(text(
                UiRect::new(
                    header_rect.left + 12.0,
                    header_rect.top,
                    header_rect.left + 4000.0,
                    header_rect.bottom,
                ),
                title,
                theme::sans(c.text_soft, 12.0),
            )),
        );
    [strip, group_toggle(toggle, grouped, state)]
}

/// Hover follows the pointer over the rows, last drawn first.
fn track_commit_hover(
    root: Element,
    state: Binding,
    list: UiRect,
    hover_targets: Vec<(UiRect, GitHover)>,
) -> Element {
    root.on_event_capture(UiEventKind::PointerMove, move |_cx, payload| {
        let UiEventPayload::PointerMove { pointer } = payload else {
            return;
        };
        let inside = list.contains(pointer.point);
        let region = inside.then_some(ScrollRegion::CommitChanges);
        let next = if inside {
            hover_targets
                .iter()
                .rev()
                .find(|(rect, _)| rect.contains(pointer.point))
                .map(|(_, hover)| hover.clone())
        } else {
            None
        };
        state.try_update(|app| {
            let changed = app.ui.hover != next || app.ui.scroll_hover != region;
            if app.ui.hover != next {
                app.ui.clear_hover_cards();
            }
            app.ui.hover = next;
            app.ui.scroll_hover = region;
            changed
        });
    })
}

/// The left panel while a commit's diff is on screen: that commit's files, to
/// browse only. There are no checkboxes, commit box or discard here; a click
/// scrolls the diff to the file.
fn render_commit_changes(
    rect: UiRect,
    state: Binding,
    store: Snapshot,
    view: crate::ui::git::commands::CommitChangesView,
    resizing: bool,
) -> Element {
    let app = state.get();
    let git = store.get();
    let header_rect = UiRect::new(
        rect.left,
        (rect.top + HEADER_TOP_PAD).min(rect.bottom),
        rect.right,
        (rect.top + HEADER_TOP_PAD + SECTION_H).min(rect.bottom),
    );
    let list = UiRect::new(rect.left, header_rect.bottom, rect.right, rect.bottom);
    let files = view
        .files
        .iter()
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    let rows = section_rows(&files, &app, COMMIT_CHANGES);
    let rows_top = list.top + LIST_TOP_PAD;
    let content_bottom = rows_top + rows.len() as f32 * CHANGE_ROW_H + 10.0;
    let max_scroll = (content_bottom - list.bottom).max(0.0);
    let scroll = app.ui.commit_view_scroll.clamp(0.0, max_scroll);
    let cx = CommitListCx {
        rect,
        list,
        scroll,
        rows_top,
        rows: &rows,
        kinds: view
            .files
            .iter()
            .map(|(path, kind)| (path.clone(), *kind))
            .collect(),
        view: &view,
        app: &app,
        state: &state,
        store: &store,
    };
    let mut out = CommitListOut::default();
    cx.draw_rows(&mut out);
    let CommitListOut {
        content,
        sticky,
        hover_targets,
    } = out;
    let mut root = track_commit_hover(
        panel(rect, VisualStyle::filled(theme::c().sidebar)),
        state.clone(),
        list,
        hover_targets,
    )
    .child(scroll_region(
        list,
        content,
        content_bottom,
        scroll,
        max_scroll,
        state.clone(),
        ScrollRegion::CommitChanges,
    ));
    for element in sticky {
        root = root.child(element);
    }
    let title = commit_changes_title(&app, &git, &view);
    for element in commit_changes_header(header_rect, title, app.ui.tree_view, &state) {
        root = root.child(element);
    }
    root.child(git_resize_handle(rect, state, resizing))
}

// A file of the commit shown in the left panel.
fn commit_file_row(
    rect: UiRect,
    path: PathBuf,
    depth: usize,
    kind: ChangeKind,
    hovered: bool,
    view: &crate::ui::git::commands::CommitChangesView,
    state: &Binding,
) -> Element {
    let indent = depth as f32 * TREE_INDENT;
    let key = format!("commit-file-{}", path.display());
    let click_state = state.clone();
    let (pane, root) = (view.pane, view.root.clone());
    let click_path = path.clone();
    Element::new(move |cx| {
        let style = if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        };
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .key(key.clone())
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .semantics(Semantics::new(SemanticRole::Button).name(format!("Show {}", path.display())))
    .on_click(move || {
        click_state.dispatch(Command::FocusCommitFile {
            pane,
            root: root.clone(),
            path: click_path.clone(),
        });
    })
    .child(crate::ui::drawer::drawer_icon(
        UiId::owned(format!("{key}-file-icon")),
        crate::ui::file_icons::icon_for_file(
            &path.file_name().unwrap_or_default().to_string_lossy(),
        ),
        UiRect::new(
            rect.left + 10.0 + indent,
            rect.top + (rect.height() - 16.0) / 2.0,
            rect.left + 26.0 + indent,
            rect.top + (rect.height() + 16.0) / 2.0,
        ),
        theme::c().text_muted,
    ))
    .child(change_path_label(
        UiRect::new(
            rect.left + 32.0 + indent,
            rect.top,
            rect.right - 30.0,
            rect.bottom,
        ),
        &path,
        depth == 0,
        kind,
    ))
    .child(text(
        UiRect::new(rect.right - 26.0, rect.top, rect.right - 8.0, rect.bottom),
        kind.indicator(),
        theme::mono(change_color(kind), 10.0),
    ))
}

/// The rows of a list of changed files, as owned values the renderer can keep.
fn owned_change_rows(
    files: &[PathBuf],
    grouped: bool,
    collapsed: &dyn Fn(&Path) -> bool,
) -> Vec<OwnedChangeRow> {
    change_rows(files, grouped, collapsed)
        .into_iter()
        .map(|row| match row {
            ChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } => OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            },
            ChangeRow::File { path, depth } => OwnedChangeRow::File {
                path: path.clone(),
                depth,
            },
        })
        .collect()
}

#[cfg(test)]
mod sticky_tests {
    use super::*;

    fn folder(name: &str, depth: usize) -> OwnedChangeRow {
        OwnedChangeRow::Folder {
            path: name.into(),
            label: name.into(),
            depth,
            expanded: true,
            files: Vec::new(),
        }
    }

    fn file(name: &str, depth: usize) -> OwnedChangeRow {
        OwnedChangeRow::File {
            path: name.into(),
            depth,
        }
    }

    #[test]
    fn folders_around_the_first_visible_row_stay_pinned_and_slide_out() {
        let rows = [
            folder("src", 1),
            folder("ui", 2),
            file("a", 3),
            file("b", 3),
            file("c", 2),
            file("readme", 1),
        ];
        let row = CHANGE_ROW_H;
        // Nothing is pinned until the list scrolls.
        assert!(sticky_folders(&rows, 0.0, 0.0, 0.0).is_empty());
        // Row `b` leads the view, under both folders that hold it.
        let pinned = sticky_folders(&rows, 0.0, 0.0, row);
        assert_eq!(
            pinned.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(pinned[0].1, 0.0);
        // Once the first row in sight is `c`, only `src` still holds it.
        let pinned = sticky_folders(&rows, 0.0, 0.0, 2.0 * row);
        assert_eq!(
            pinned.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [0]
        );
        // A row outside every folder leaves nothing pinned.
        assert!(sticky_folders(&rows, 0.0, 0.0, 4.5 * row).is_empty());
    }
}
