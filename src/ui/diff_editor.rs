//! Read-only inline and side-by-side diff editor.

use loog_workspace_api::ResourceRef;

use lgui::core::{
    Color, CursorIcon, EventPolicy, IconStyle, SemanticRole, Semantics, UiElement, UiFocusHandle,
    UiId, WheelUnit, clip, precompiled,
};
use lgui::prelude::{Element, TextAlign, UiRect, VisualStyle, panel, text};

use crate::domain::pane_layout::PaneId;
use crate::features::git::DiffTarget;
use crate::features::git::actions::BlockAction;
use crate::features::git::diff_document::{ChangesLayout, DiffDocument, DiffRowKind};
use crate::ui::chrome::diff_binding::{Binding, Command};
use crate::ui::diff_selection::Geometry;
use crate::ui::diff_split::Interaction as SplitInteraction;
use crate::ui::editor::view::{self as editor_view, SCROLLBAR_SIZE, ScrollMetrics};
use crate::ui::fonts;
use crate::ui::git::commands::{Binding as GitBinding, Command as GitCommand};
use crate::ui::theme;

mod controls;
use self::controls::*;
mod headings;
pub(crate) use self::headings::*;
mod lines;
pub(crate) use self::lines::*;
mod scrolling;
pub(crate) use self::scrolling::*;
pub(crate) const TOOLBAR_H: f32 = 34.0;
pub(crate) const NUMBER_W: f32 = 44.0;
const MARKER_W: f32 = 20.0;
const BUTTON_H: f32 = 22.0;
const BUTTON_GAP: f32 = 4.0;
/// Height a file heading aims for, whatever the font size.
const HEADING_H: f32 = 40.0;

/// Height of one diff row; rows grow with the editor font size.
pub(crate) fn row_h() -> f32 {
    crate::features::git::diff_document::row_height_for(crate::ui::fonts::editor().size)
}

/// Render the diff shown by `pane` into `rect`.
/// What the diff pane's pieces share once layout and scroll are settled.
struct Body<'a> {
    pane: PaneId,
    view: crate::domain::identity::ViewId,
    rect: UiRect,
    body_rect: UiRect,
    split: bool,
    scroll_x: f32,
    scroll_y: f32,
    max_x: f32,
    max_y: f32,
    metrics: ScrollMetrics,
    overview: Option<ChangesLayout>,
    starts: std::sync::Arc<Vec<usize>>,
    document: &'a std::sync::Arc<DiffDocument>,
    app: &'a crate::ui::chrome::diff_binding::Snapshot,
    state: &'a Binding,
    git_commands: &'a GitBinding,
    editor_focus: &'a UiFocusHandle,
}

pub fn render(
    pane: PaneId,
    rect: UiRect,
    state: Binding,
    git_commands: GitBinding,
    surface_id: UiId,
    editor_focus: UiFocusHandle,
    scrollbars: crate::ui::editor_binding::Binding,
) -> Element {
    let app = state.snapshot();
    let Some(view) = app.workspace.pane(pane).and_then(|pane| pane.active()) else {
        return panel(rect, VisualStyle::filled(theme::c().bg));
    };
    let Some(record) = app.workspace.diff_record(view) else {
        return panel(rect, VisualStyle::filled(theme::c().bg));
    };
    let document = &record.content;

    let split = app.split;
    let collapsed = app.workspace.collapsed_diffs(pane);
    let overview = document
        .sections
        .as_ref()
        .map(|_| document.changes_layout(split, &collapsed, heading_rows()));
    let starts = overview.as_ref().map_or_else(
        || document.change_starts(split),
        |layout| layout.starts.clone(),
    );
    let absolute_path = document.sections.is_none().then(|| document.resource());
    let path_label = toolbar_label(document);
    let (stored_x, stored_y) = app.workspace.scroll(pane);
    let current_change = current_change_at(&starts, stored_y, overview.is_some());

    let body_top = rect.top + TOOLBAR_H;
    let body_rect = UiRect::new(rect.left, body_top, rect.right, rect.bottom);
    let row_count = visible_rows(document, overview.as_ref(), split);
    let metrics = scroll_metrics(
        body_rect,
        split,
        row_count,
        document.longest_line(split),
        app.editor.diff_split.ratio,
    );
    let max_y = metrics.max_y;
    let max_x = metrics.max_x;
    let scroll_x = stored_x.clamp(0.0, max_x);
    let scroll_y = stored_y.clamp(0.0, max_y);

    let body = Body {
        pane,
        view,
        rect,
        body_rect,
        split,
        scroll_x,
        scroll_y,
        max_x,
        max_y,
        metrics,
        overview,
        starts: starts.clone(),
        document,
        app: &app,
        state: &state,
        git_commands: &git_commands,
        editor_focus: &editor_focus,
    };
    let mut root = diff_root(&body, surface_id);
    root = root.child(toolbar(
        pane,
        UiRect::new(rect.left, rect.top, rect.right, rect.top + TOOLBAR_H),
        state.clone(),
        editor_focus.clone(),
        ToolbarInfo {
            path: path_label,
            additions: document.additions(),
            deletions: document.deletions(),
            loading: document.loading.is_some(),
            split,
            change_highlight: app.change_highlight,
            starts: starts.clone(),
            current_change,
            absolute_path,
            all_collapsed: document
                .sections
                .as_ref()
                .filter(|sections| !sections.is_empty())
                .map(|sections| {
                    sections
                        .iter()
                        .all(|section| collapsed.contains(&section.request()))
                }),
        },
    ));

    if row_count == 0 {
        return empty_message(&body, root);
    }
    root = diff_content(root, &body);
    root = diff_sashes(root, &body);
    diff_scrollbars(root, &body, &scrollbars)
}

/// The toolbar title: the file path, or the summary of an all-files view.
fn toolbar_label(document: &DiffDocument) -> String {
    document.sections.as_ref().map_or_else(
        || document.path_label(),
        |_| {
            let files = document.changed_file_count();
            match &document.revision {
                Some(revision) => format!(
                    "Commit {} · {files} files",
                    crate::features::git::diff_document::short_oid(revision)
                ),
                None => format!("All Changes · {files} files"),
            }
        },
    )
}

/// How many rows the pane lists in the current layout.
fn visible_rows(document: &DiffDocument, overview: Option<&ChangesLayout>, split: bool) -> usize {
    if let Some(overview) = overview {
        overview.row_count
    } else if split {
        document.split_rows().len()
    } else {
        document.rows.len()
    }
}

/// The change under the top of the viewport; the pinned file heading of the
/// all-files view covers the first rows.
fn current_change_at(starts: &[usize], scroll_y: f32, all_files: bool) -> Option<usize> {
    let heading_inset = if all_files { file_heading_h() } else { 0.0 };
    let current_line = ((scroll_y + heading_inset) / row_h()).floor() as usize;
    current_change_number(starts, current_line)
}

/// The pane's surface: wheel, press, selection drag and focus handlers.
fn diff_root(b: &Body<'_>, surface_id: UiId) -> Element {
    let pane = b.pane;
    let view = b.view;
    let rect = b.rect;
    let body_rect = b.body_rect;
    let split = b.split;
    let max_x = b.max_x;
    let max_y = b.max_y;
    let state = b.state;
    let editor_focus = b.editor_focus;
    let app = b.app;
    let document = b.document;
    let wheel_state = state.clone();
    let mut root = Element::new(move |cx| {
        UiElement::panel(surface_id, rect, VisualStyle::filled(theme::c().bg))
            .semantics(Semantics::new(SemanticRole::Group).name("Changes view"))
            .children(cx.children)
    })
    .event_policy(EventPolicy::INTERACTIVE)
    .on_wheel(move |cx, delta| {
        if crate::ui::wheel_zoom::is_zoom(delta) {
            let steps = crate::ui::wheel_zoom::steps(delta);
            if steps != 0 {
                wheel_state.run(Command::Zoom(steps));
            }
            cx.stop_propagation();
            return;
        }
        let (step_x, step_y) = match delta.unit {
            WheelUnit::Lines => (delta.x * row_h() * 3.0, delta.y * row_h() * 3.0),
            WheelUnit::Pixels => (delta.x, delta.y),
        };
        wheel_state.run(Command::Wheel(pane, step_x, step_y, max_x, max_y));
        cx.stop_propagation();
    });
    let pointer_state = state.clone();
    let pointer_focus = editor_focus.clone();
    root = root.on_pointer_down(move |_cx, _pointer| {
        pointer_state.run(Command::Activate(pane));
        pointer_focus.focus();
    });
    if app
        .editor
        .change_focus
        .as_ref()
        .is_some_and(|focus| focus.view == view)
    {
        let dismiss = state.clone();
        root = root.on_outside_pointer(move |_, _, _| {
            dismiss.run(Command::DismissChangeFocus(view));
        });
    }
    let select_state = state.clone();
    let split_columns = super::diff_split::Columns::new(body_rect, app.editor.diff_split.ratio);
    let mirrored_scrollbar = split && document.sections.is_none();
    root = root.on_pointer_down_with_button(move |_cx, pointer, button| {
        let point = pointer.point;
        let over_scrollbar = (max_y > 0.0 && point.x >= body_rect.right - SCROLLBAR_SIZE)
            || (mirrored_scrollbar
                && max_y > 0.0
                && point.x >= split_columns.old.right - SCROLLBAR_SIZE
                && point.x < split_columns.old.right)
            || (max_x > 0.0 && point.y >= body_rect.bottom - SCROLLBAR_SIZE);
        if button == lgui::core::PointerButton::Left && point.y >= body_rect.top && !over_scrollbar
        {
            select_state.run(Command::SelectStart(pane, body_rect, (point.x, point.y)));
        }
    });
    let drag_state = state.clone();
    root = root.on_pointer_drag(move |_cx, pointer| {
        drag_state.run(Command::SelectDrag(
            pane,
            body_rect,
            (pointer.point.x, pointer.point.y),
        ));
    });
    let end_state = state.clone();
    root = root.on_pointer_up(move |_cx, _pointer| {
        end_state.run(Command::SelectEnd);
    });
    let focus_state = state.clone();
    let blur_state = state.clone();
    root = root
        .on_focus(move |_| {
            focus_state.run(Command::Focus(true));
        })
        .on_blur(move |_| {
            blur_state.run(Command::Focus(false));
        });

    root
}

/// The message shown in place of rows when nothing is to be listed.
fn empty_message(b: &Body<'_>, root: Element) -> Element {
    let body_rect = b.body_rect;
    let document = b.document;
    let overview = &b.overview;
    let source_label = document.source_label();
    if overview.is_some() {
        return root.child(text(
            UiRect::new(
                body_rect.left + 24.0,
                body_rect.top + 24.0,
                body_rect.right - 24.0,
                body_rect.top + 64.0,
            ),
            crate::features::localization::tr("No changes in this repository."),
            theme::mono(theme::c().text_dim, theme::UI_SIZE),
        ));
    }
    let label = format!("{} — {source_label}", document.path_label());
    let message = if document.binary {
        crate::features::localization::tr_with(
            "Binary file changed: {label}",
            &[("label", &label)],
        )
    } else if document.target == DiffTarget::HeadToWorktree {
        // Only unmerged files are compared with HEAD. An empty diff means
        // the text is the current side's, not that nothing is left to do.
        crate::features::localization::tr_with(
            "Matches the current version, still unresolved: {label}",
            &[("label", &label)],
        )
    } else {
        crate::features::localization::tr_with(
            "No textual changes: {label}",
            &[("label", &label)],
        )
    };
    root.child(text(
        UiRect::new(
            body_rect.left + 24.0,
            body_rect.top + 24.0,
            body_rect.right - 24.0,
            body_rect.top + 64.0,
        ),
        message,
        theme::mono(theme::c().text_dim, theme::UI_SIZE),
    ))
}

/// Rows (inline, side by side or the all-files list), the selection layer and
/// the per-block action buttons.
fn diff_content(mut root: Element, b: &Body<'_>) -> Element {
    let pane = b.pane;
    let view = b.view;
    let body_rect = b.body_rect;
    let split = b.split;
    let scroll_x = b.scroll_x;
    let scroll_y = b.scroll_y;
    let max_y = b.max_y;
    let state = b.state;
    let git_commands = b.git_commands;
    let editor_focus = b.editor_focus;
    let app = b.app;
    let document = b.document;
    let overview = &b.overview;
    let starts = &b.starts;
    let ratio = b.app.editor.diff_split.ratio;
    // Rows run under the overlay scrollbars, whose tracks are transparent.
    let interaction = SplitInteraction {
        pane,
        view,
        state: state.clone(),
        focus: editor_focus.clone(),
        enabled: app.change_highlight,
        locked: app.editor.change_focus.clone(),
        viewport_height: body_rect.height(),
        max_y,
    };
    root = if let Some(overview) = &overview {
        root.child(render_changes(
            pane,
            body_rect,
            document,
            overview,
            split,
            crate::ui::diff_split::SplitScroll {
                scroll_x,
                scroll_y,
                ratio,
            },
            ChangesHost {
                state,
                git_commands,
                editor_focus: editor_focus.clone(),
                interaction: &interaction,
            },
        ))
    } else if split {
        root.child(super::diff_split::render(
            body_rect,
            document,
            crate::ui::diff_split::SplitScroll {
                scroll_x,
                scroll_y,
                ratio,
            },
            git_commands,
            &interaction,
            0,
        ))
    } else {
        root.child(render_inline(body_rect, &document.rows, scroll_x, scroll_y))
    };

    if let Some(selection) = app
        .editor
        .selection
        .filter(|selection| selection.pane == pane && !selection.is_empty())
    {
        root = root.child(crate::ui::diff_selection::layer(
            document,
            overview.as_ref(),
            Geometry {
                body: body_rect,
                split,
                ratio,
                scroll_x,
                scroll_y,
            },
            &selection,
        ));
    }

    if !split && !document.blocks.is_empty() {
        root = root.child(block_buttons(
            body_rect,
            document,
            starts,
            scroll_y,
            state,
            git_commands,
        ));
    }

    root
}
