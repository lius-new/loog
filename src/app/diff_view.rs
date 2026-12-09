//! Diff input coordination; geometry and painting stay in UI.
use crate::app::context::AppContext;
use crate::app::state::{AppState, MainSurface};
use crate::domain::identity::PaneId;
use crate::features::git::diff_document::ChangesLayout;
use crate::features::git::diff_selection::{DiffSelection, SelectionUnit};
use crate::features::keymap::action::Action;
use crate::ui::chrome::diff_binding::{Binding, Command, EditorFrame, Snapshot};
use crate::ui::diff_editor::{TOOLBAR_H, code_left, row_h, scroll_metrics};
use crate::ui::diff_selection::{Geometry, point_at};
use lgui::core::UiFocusHandle;
use lgui::prelude::{Element, UiRect};
pub fn binding(state: &AppContext) -> Binding {
    let reader = state.clone();
    let writer = state.clone();
    Binding::new(
        move || {
            let app = reader.get();
            Snapshot {
                workspace: app.workspace.core,
                split: app.git.ui.split_diff,
                change_highlight: app.git.ui.diff_change_highlight,
                editor: EditorFrame {
                    diff_split: app.editor.diff_split,
                    editor_hovered: app.editor.editor_hovered,
                    scrollbar_revealed: app.editor.scrollbar_reveal.shown,
                    focused: app.editor.focused,
                    editor_vertical_scrollbar_dragging: app
                        .editor
                        .editor_vertical_scrollbar_dragging,
                    editor_horizontal_scrollbar_dragging: app
                        .editor
                        .editor_horizontal_scrollbar_dragging,
                    selection: app.editor.diff_selection,
                    change_focus: app.editor.diff_change_focus.clone(),
                },
            }
        },
        move |c| run(&writer, c),
    )
}
pub fn run(state: &AppContext, c: Command) -> bool {
    if let Command::OpenResource(resource) = c {
        if let Some(path) = resource.local_path() {
            return run(state, Command::Open(path.to_path_buf()));
        }
        return super::environment_git::open_file(state, resource);
    }
    if let Command::Open(path) = c {
        let loader = state.services().and_then(|runtime| runtime.file_loader());
        let mut opened = false;
        state.update(|app| {
            opened = crate::app::explorer::open_tree_file(app, path, 2, loader.as_ref());
        });
        return opened;
    }
    state.update(|app| match c {
        Command::Wheel(pane, dx, dy, mx, my) => {
            let (dx, dy) = if app.editor.modifiers.shift() {
                (dx + dy, 0.0)
            } else {
                (dx, dy)
            };
            let (x, y) = app.workspace.scroll(pane);
            app.workspace
                .set_scroll(pane, (x - dx).clamp(0.0, mx), (y - dy).clamp(0.0, my));
        }
        Command::Zoom(steps) => app.zoom_editor_steps(steps),
        Command::Activate(pane) => {
            app.editor.diff_change_focus = None;
            app.workspace.activate_pane(pane);
        }
        Command::SplitStart(pane) => {
            app.editor.diff_change_focus = None;
            app.editor.diff_split.drag = Some(pane);
        }
        Command::SplitDrag(pane, rect, x) => {
            if app.editor.diff_split.drag == Some(pane) && rect.width() > 0.0 {
                let position = crate::ui::pane_sash::split_position(rect.left, rect.right, x);
                app.editor.diff_split.ratio = (position - rect.left) / rect.width();
            }
        }
        Command::SplitEnd => app.editor.diff_split.drag = None,
        Command::Layout(pane, split) => {
            app.editor.diff_selection = None;
            app.editor.diff_change_focus = None;
            app.git.ui.split_diff = split;
            app.workspace.activate_pane(pane);
            app.workspace.set_scroll(pane, 0.0, 0.0);
        }
        Command::ToggleChangeHighlight => {
            app.git.ui.diff_change_highlight ^= true;
            if !app.git.ui.diff_change_highlight {
                app.editor.diff_change_focus = None;
            }
        }
        Command::Navigate(pane, starts, next) => {
            app.workspace.activate_pane(pane);
            navigate_change(app, &starts, next);
        }
        Command::FocusChange(pane, focus, reveal_y) => focus_change(app, pane, focus, reveal_y),
        Command::DismissChangeFocus(view) => {
            if app
                .editor
                .diff_change_focus
                .as_ref()
                .is_some_and(|focus| focus.view == view)
            {
                app.editor.diff_change_focus = None;
            }
        }
        Command::Toggle(pane, request) => toggle_section(app, pane, request),
        Command::ToggleAll(pane) => toggle_all_sections(app, pane),
        Command::SelectStart(pane, body, point) => select_start(app, pane, body, point),
        Command::SelectDrag(pane, body, point) => select_drag(app, pane, body, point),
        Command::SelectEnd => {
            if let Some(selection) = &mut app.editor.diff_selection {
                selection.dragging = false;
            }
        }
        Command::Focus(focused) => {
            app.editor.focused = focused;
            if !focused && let Some(selection) = &mut app.editor.diff_selection {
                selection.dragging = false;
            }
        }
        Command::Open(_) | Command::OpenResource(_) => unreachable!(),
    });
    true
}
/// Moves the linked-change focus to a block, revealing it when it changed.
fn focus_change(
    app: &mut AppState,
    pane: PaneId,
    focus: crate::ui::chrome::diff_binding::ChangeFocus,
    reveal_y: Option<f32>,
) {
    let Some(view) = app.workspace.pane(pane).and_then(|pane| pane.active()) else {
        return;
    };
    if !app.git.ui.split_diff
        || !app.git.ui.diff_change_highlight
        || !app
            .workspace
            .diff_record(view)
            .is_some_and(|record| focus.is_current(view, &record.content))
    {
        return;
    }
    app.workspace.activate_pane(pane);
    let same_block = app
        .editor
        .diff_change_focus
        .as_ref()
        .is_some_and(|current| {
            current.view == focus.view
                && current.document.ptr_eq(&focus.document)
                && current.block == focus.block
        });
    app.editor.diff_change_focus = (!same_block).then_some(focus);
    if !same_block && let Some(y) = reveal_y {
        let (x, _) = app.workspace.scroll(pane);
        app.workspace.set_scroll(pane, x, y);
    }
}

/// Collapses or expands one file of the all-files view.
fn toggle_section(app: &mut AppState, pane: PaneId, request: crate::features::git::DiffRequest) {
    app.editor.diff_selection = None;
    if app.editor.diff_change_focus.as_ref().is_some_and(|focus| {
        app.workspace.pane(pane).and_then(|pane| pane.active()) == Some(focus.view)
            && focus
                .document
                .upgrade()
                .is_some_and(|doc| doc.request() == request)
    }) {
        app.editor.diff_change_focus = None;
    }
    app.workspace.activate_pane(pane);
    app.workspace.toggle_diff_section(pane, request);
}

/// Collapses every file, or expands them all when all are collapsed.
fn toggle_all_sections(app: &mut AppState, pane: PaneId) {
    app.editor.diff_selection = None;
    if app.editor.diff_change_focus.as_ref().is_some_and(|focus| {
        app.workspace.pane(pane).and_then(|pane| pane.active()) == Some(focus.view)
    }) {
        app.editor.diff_change_focus = None;
    }
    let Some(sections) = app
        .workspace
        .diff(pane)
        .and_then(|doc| doc.sections.as_ref())
    else {
        return;
    };
    let collapsed = app.workspace.collapsed_diffs(pane);
    let all_collapsed = sections
        .iter()
        .all(|section| collapsed.contains(&section.request()));
    let requests: Vec<_> = sections
        .iter()
        .map(|section| section.request())
        .filter(|request| collapsed.contains(request) == all_collapsed)
        .collect();
    for request in requests {
        app.workspace.toggle_diff_section(pane, request);
    }
    app.workspace.activate_pane(pane);
    if !all_collapsed {
        app.workspace.set_scroll(pane, 0.0, 0.0);
    }
}

/// Starts, extends or word/line-selects text where the pointer went down.
fn select_start(app: &mut AppState, pane: PaneId, body: UiRect, point: (f32, f32)) {
    app.workspace.activate_pane(pane);
    let Some(view) = app.workspace.active() else {
        return;
    };
    let clicks = app.editor.click_count(view, point.0, point.1);
    let extend = app
        .editor
        .modifiers
        .shift()
        .then_some(app.editor.diff_selection)
        .flatten();
    let split = app.git.ui.split_diff;
    let Some((geometry, layout)) = selection_geometry(app, pane, body) else {
        return;
    };
    let document = app.workspace.diff(pane).expect("geometry needs a diff");
    let hit = point_at(document, layout.as_ref(), geometry, None, point);
    app.editor.diff_selection = hit
        .filter(|(_, _, inside)| *inside)
        .map(|(side, point, _)| {
            let unit = match clicks {
                3 => SelectionUnit::Line,
                2 => SelectionUnit::Word,
                _ => SelectionUnit::Character,
            };
            DiffSelection::start(document, split, pane, side, point, unit, extend.as_ref())
        });
}

/// Extends the selection, scrolling toward an edge the pointer is held past.
fn select_drag(app: &mut AppState, pane: PaneId, body: UiRect, point: (f32, f32)) {
    let Some(mut selection) = app
        .editor
        .diff_selection
        .filter(|selection| selection.dragging && selection.pane == pane)
    else {
        return;
    };
    // Holding the pointer past an edge scrolls toward it.
    let (x, y) = app.workspace.scroll(pane);
    let step = row_h();
    let toward = |value: f32, low: f32, high: f32| {
        if value < low {
            -step
        } else if value > high {
            step
        } else {
            0.0
        }
    };
    let (max_x, max_y) = scroll_limits(app, pane, body);
    app.workspace.set_scroll(
        pane,
        (x + toward(point.0, body.left, body.right)).clamp(0.0, max_x),
        (y + toward(point.1, body.top, body.bottom)).clamp(0.0, max_y),
    );
    let split = app.git.ui.split_diff;
    let Some((geometry, layout)) = selection_geometry(app, pane, body) else {
        return;
    };
    let document = app.workspace.diff(pane).expect("geometry needs a diff");
    if let Some((_, point, _)) = point_at(
        document,
        layout.as_ref(),
        geometry,
        Some(selection.side),
        point,
    ) {
        selection.drag_to(document, split, point);
        app.editor.diff_selection = Some(selection);
    }
}

fn selection_geometry(
    app: &AppState,
    pane: PaneId,
    body: UiRect,
) -> Option<(Geometry, Option<ChangesLayout>)> {
    let document = app.workspace.diff(pane)?;
    let split = app.git.ui.split_diff;
    let layout = document.sections.as_ref().map(|_| {
        document.changes_layout(
            split,
            &app.workspace.collapsed_diffs(pane),
            crate::ui::diff_editor::heading_rows(),
        )
    });
    let (scroll_x, scroll_y) = app.workspace.scroll(pane);
    let geometry = Geometry {
        body,
        split,
        ratio: app.editor.diff_split.ratio,
        scroll_x,
        scroll_y,
    };
    Some((geometry, layout))
}
fn scroll_limits(app: &AppState, pane: PaneId, body: UiRect) -> (f32, f32) {
    let Some((_, layout)) = selection_geometry(app, pane, body) else {
        return (0.0, 0.0);
    };
    let Some(document) = app.workspace.diff(pane) else {
        return (0.0, 0.0);
    };
    let split = app.git.ui.split_diff;
    let rows = layout.map_or_else(
        || {
            if split {
                document.split_rows().len()
            } else {
                document.rows.len()
            }
        },
        |layout| layout.row_count,
    );
    let metrics = scroll_metrics(
        body,
        split,
        rows,
        document.longest_line(split),
        app.editor.diff_split.ratio,
    );
    (metrics.max_x, metrics.max_y)
}
/// Copy, select-all and clear for text selected in the diff view.
pub(crate) fn key_action(
    state: &AppContext,
    action: Action,
    clipboard: lgui::services::ClipboardHandle,
) -> bool {
    let app = state.get();
    if app.main_surface() != MainSurface::Diff || !app.editor.focused {
        return false;
    }
    let pane = app.workspace.active_pane();
    let split = app.git.ui.split_diff;
    let selection = app
        .editor
        .diff_selection
        .filter(|selection| selection.pane == pane);
    let change_focused = action == Action::Cancel
        && split
        && app.workspace.active().is_some_and(|view| {
            app.workspace.diff_record(view).is_some_and(|record| {
                app.editor
                    .diff_change_focus
                    .as_ref()
                    .is_some_and(|focus| focus.is_current(view, &record.content))
            })
        });
    match action {
        Action::Copy => {
            let Some(text) =
                selection
                    .zip(app.workspace.diff(pane))
                    .and_then(|(selection, document)| {
                        selection.text(document, split, &app.workspace.collapsed_diffs(pane))
                    })
            else {
                return false;
            };
            drop(app);
            if let Err(error) = clipboard.write_text(&text) {
                state.update(|app| app.show_error(format!("Clipboard: {error}")));
            }
            true
        }
        Action::SelectAll => {
            let all = app.workspace.diff(pane).and_then(|document| {
                DiffSelection::all(document, split, pane, &app.workspace.collapsed_diffs(pane))
            });
            drop(app);
            state.update(|app| app.editor.diff_selection = all);
            true
        }
        Action::Cancel if selection.is_some() || change_focused => {
            drop(app);
            state.update(|app| {
                app.editor.diff_selection = None;
                if change_focused {
                    app.editor.diff_change_focus = None;
                }
            });
            true
        }
        _ => false,
    }
}
pub fn render(
    pane: PaneId,
    rect: UiRect,
    state: AppContext,
    git: crate::ui::git::commands::Binding,
    surface_id: lgui::core::UiId,
    focus: UiFocusHandle,
    scrollbars: crate::ui::editor_binding::Binding,
) -> Element {
    crate::ui::diff_editor::render(
        pane,
        rect,
        binding(&state),
        git,
        surface_id,
        focus,
        scrollbars,
    )
}
/// Use the same window-level drag handling as the text editor, including
/// movements outside the scrollbar strip.
pub(crate) fn drag_scrollbars(app: &mut AppState, rect: UiRect, x: f32, y: f32) -> bool {
    if !app.editor.editor_vertical_scrollbar_dragging
        && !app.editor.editor_horizontal_scrollbar_dragging
    {
        return false;
    }
    let split = app.git.ui.split_diff;
    let Some(document) = app.workspace.diff(app.workspace.active_pane()) else {
        return crate::app::editor::finish_scrollbar_drag(app);
    };
    let body = UiRect::new(rect.left, rect.top + TOOLBAR_H, rect.right, rect.bottom);
    let rows = if document.sections.is_some() {
        document
            .changes_layout(
                split,
                &app.workspace.collapsed_diffs(app.workspace.active_pane()),
                crate::ui::diff_editor::heading_rows(),
            )
            .row_count
    } else if split {
        document.split_rows().len()
    } else {
        document.rows.len()
    };
    let metrics = scroll_metrics(
        body,
        split,
        rows,
        document.longest_line(split),
        app.editor.diff_split.ratio,
    );
    crate::app::editor::drag_scrollbars_with_metrics(
        app,
        body,
        code_left(body, split),
        metrics,
        x,
        y,
    )
}
fn navigate_change(app: &mut AppState, starts: &[usize], next: bool) {
    if starts.is_empty() {
        return;
    }
    let (x, y) = app.workspace.active_scroll();
    // In the all-files view a pinned heading covers the top rows, so a change
    // counts as at the top when it sits just below it.
    let inset = if app
        .workspace
        .active_diff()
        .is_some_and(|diff| diff.sections.is_some())
    {
        crate::ui::diff_editor::file_heading_h()
    } else {
        0.0
    };
    let current = ((y + inset) / row_h()).floor() as usize;
    let target = if next {
        starts
            .iter()
            .copied()
            .find(|start| *start > current)
            .unwrap_or(starts[0])
    } else {
        starts
            .iter()
            .rev()
            .copied()
            .find(|start| *start < current)
            .unwrap_or(*starts.last().expect("change list is not empty"))
    };
    app.workspace
        .set_active_scroll(x, (target as f32 * row_h() - inset).max(0.0));
}
#[cfg(test)]
mod tests;
