//! Scroll regions, visible row counts, the drawer scrollbar and its resize handle.

use super::*;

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
    pub(super) fn load_more_at_bottom(self, state: &Binding, max_scroll: f32) {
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
    // The thumb stays mounted and only fades, so leaving the region repaints it in one step;
    // mounting and unmounting it left stale blocks of it on screen.
    if max_scroll > 0.0 {
        let shown = app.ui.scroll_hover == Some(region) || region.drag(&app).0;
        viewport = viewport.child(git_scrollbar(
            rect,
            (content_bottom, scroll),
            shown,
            state,
            region,
        ));
    }
    viewport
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
    git_scrollbar(rect, (content_bottom, scroll), true, state, region)
}

fn git_scrollbar(
    rect: UiRect,
    (content_bottom, scroll): (f32, f32),
    shown: bool,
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
    scrollbar::thumb_shown(
        UiRect::new(
            track.left + scrollbar::INSET,
            thumb_top,
            track.right - scrollbar::INSET,
            thumb_top + thumb_h,
        ),
        shown,
    )
    .key(format!("{}-scrollbar-thumb", region.key()))
    .event_policy(if shown {
        EventPolicy::INTERACTIVE
    } else {
        EventPolicy::NONE
    })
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
