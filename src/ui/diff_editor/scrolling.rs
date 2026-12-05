//! Sashes, scrollbars and scroll metrics of the diff body.
use super::*;

/// Resize handles between the two columns of the side-by-side view.
pub(super) fn diff_sashes(mut root: Element, b: &Body<'_>) -> Element {
    let pane = b.pane;
    let body_rect = b.body_rect;
    let split = b.split;
    let scroll_y = b.scroll_y;
    let state = b.state;
    let app = b.app;
    let overview = &b.overview;
    if split {
        let columns =
            super::super::diff_split::Columns::new(body_rect, app.editor.diff_split.ratio);
        let sash_offset = columns.gutter.width() / 2.0;
        // A file heading spans the whole Changes view; the resize divider
        // belongs only to the code below it.
        let spans = overview.as_ref().map_or_else(
            || vec![(body_rect.top, body_rect.bottom)],
            |layout| {
                layout
                    .sections
                    .iter()
                    .filter_map(|item| {
                        let top = body_rect.top + item.body_top as f32 * row_h() - scroll_y;
                        let bottom = top + item.body_rows as f32 * row_h();
                        let top = top.max(body_rect.top);
                        let bottom = bottom.min(body_rect.bottom);
                        (bottom > top).then_some((top, bottom))
                    })
                    .collect()
            },
        );
        for (index, span) in spans.into_iter().enumerate() {
            let down = state.clone();
            let moving = state.clone();
            let up = state.clone();
            root = root.child(crate::ui::pane_sash::horizontal(
                format!("git-split-{}-{index}", pane.get()),
                columns.gutter.left,
                span,
                app.editor.diff_split.drag == Some(pane),
                move || {
                    down.run(Command::SplitStart(pane));
                },
                move |x| {
                    moving.run(Command::SplitDrag(pane, body_rect, x + sash_offset));
                },
                move || {
                    up.run(Command::SplitEnd);
                },
            ));
        }
    }

    root
}

/// Change ruler and scrollbars, shown while the pane is hovered or scrolled.
pub(super) fn diff_scrollbars(
    mut root: Element,
    b: &Body<'_>,
    scrollbars: &crate::ui::editor_binding::Binding,
) -> Element {
    let pane = b.pane;
    let body_rect = b.body_rect;
    let split = b.split;
    let scroll_x = b.scroll_x;
    let scroll_y = b.scroll_y;
    let max_x = b.max_x;
    let max_y = b.max_y;
    let metrics = b.metrics;
    let app = b.app;
    let document = b.document;
    let dragging = app.workspace.active_pane() == pane
        && (app.editor.editor_vertical_scrollbar_dragging
            || app.editor.editor_horizontal_scrollbar_dragging);
    // As in the text editor, the scrollbars show only while the pointer is over
    // the pane, a thumb is dragged, or the text just scrolled by other means.
    let show_scrollbars = app.editor.editor_hovered == Some(pane)
        || dragging
        || app.editor.scrollbar_revealed == Some(pane);
    if document.sections.is_none() {
        let marks = if split {
            document.split_change_marks()
        } else {
            document.inline_change_marks()
        };
        if !marks.is_empty() && marks.len() <= 10_000 {
            // The side-by-side view has a scrollbar beside each column; each gets the marks.
            let mut lanes = vec![body_rect];
            if split {
                lanes.push(
                    super::super::diff_split::Columns::new(body_rect, app.editor.diff_split.ratio)
                        .old,
                );
            }
            for (index, lane) in lanes.into_iter().enumerate() {
                root = root.child(
                    editor_view::overview_ruler(
                        lane,
                        metrics,
                        max_x > 0.0,
                        row_h(),
                        marks.iter().map(|&(first, lines, change)| {
                            (first, lines, editor_view::change_color(change))
                        }),
                    )
                    .key(format!("diff-ruler-{}-{index}", pane.get())),
                );
            }
        }
    }
    if max_y > 0.0 && show_scrollbars {
        if split && document.sections.is_none() {
            let columns =
                super::super::diff_split::Columns::new(body_rect, app.editor.diff_split.ratio);
            root = root.child(
                editor_view::vertical_scrollbar(
                    pane,
                    columns.old,
                    metrics,
                    scroll_y,
                    max_x > 0.0,
                    scrollbars.clone(),
                )
                .key(format!("diff-old-scrollbar-{}", pane.get())),
            );
        }
        root = root.child(editor_view::vertical_scrollbar(
            pane,
            body_rect,
            metrics,
            scroll_y,
            max_x > 0.0,
            scrollbars.clone(),
        ));
    }
    if max_x > 0.0 && show_scrollbars {
        root = root.child(editor_view::horizontal_scrollbar(
            pane,
            body_rect,
            code_left(body_rect, split),
            metrics,
            scroll_x,
            max_y > 0.0,
            scrollbars.clone(),
        ));
    }
    if max_x > 0.0 && max_y > 0.0 {
        root = root.child(editor_view::scrollbar_corner(pane, body_rect));
    }

    root
}

pub(crate) fn code_left(rect: UiRect, split: bool) -> f32 {
    rect.left
        + if split {
            0.0
        } else {
            NUMBER_W * 2.0 + MARKER_W
        }
}

pub(crate) fn split_middle(rect: UiRect, ratio: f32) -> f32 {
    crate::ui::pane_sash::split_position(rect.left, rect.right, rect.left + rect.width() * ratio)
}

pub(crate) fn scroll_metrics(
    rect: UiRect,
    split: bool,
    rows: usize,
    longest_line: usize,
    ratio: f32,
) -> ScrollMetrics {
    let content_h = rows as f32 * row_h();
    let content_w = longest_line as f32 * fonts::editor().char_w + theme::CODE_PAD * 2.0;
    let mut viewport_h = rect.height().max(1.0);
    let mut viewport_w = 1.0;
    for _ in 0..3 {
        // Columns span the full width; only the text under the vertical
        // scrollbar must still scroll into view.
        let reserved = if content_h > viewport_h {
            SCROLLBAR_SIZE
        } else {
            0.0
        };
        viewport_w = (if split {
            let columns = super::super::diff_split::Columns::new(rect, ratio);
            columns.old.width().min(columns.new.width()) - reserved
        } else {
            rect.width() - reserved - NUMBER_W * 2.0 - MARKER_W
        })
        .max(1.0);
        viewport_h = (rect.height()
            - if content_w > viewport_w {
                SCROLLBAR_SIZE
            } else {
                0.0
            })
        .max(1.0);
    }
    ScrollMetrics {
        viewport_w,
        viewport_h,
        content_w: content_w.max(viewport_w),
        content_h,
        max_x: (content_w - viewport_w).max(0.0),
        max_y: (content_h - viewport_h).max(0.0),
    }
}
