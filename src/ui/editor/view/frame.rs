//! What the layers of one document's editor share, and the layers that stack over the code.

use super::*;

/// What the layers of one document's editor share: the document, where it is
/// drawn and the geometry worked out from them.
pub(super) struct Frame<'a> {
    pub(super) s: &'a ViewState,
    pub(super) document: &'a ViewDocument,
    pub(super) pane: PaneId,
    pub(super) rect: UiRect,
    pub(super) state: &'a Binding,
    pub(super) editor_focus: &'a UiFocusHandle,
    pub(super) buffer: Editor<'a>,
    pub(super) projection: std::sync::Arc<DisplayMap>,
    pub(super) line_count: usize,
    pub(super) cursor_line: usize,
    pub(super) cursor_row: usize,
    pub(super) code_top: f32,
    pub(super) code_left: f32,
    pub(super) layout_right: f32,
    pub(super) code_viewport: UiRect,
    pub(super) metrics: ScrollMetrics,
    pub(super) scroll_x: f32,
    pub(super) scroll_y: f32,
    pub(super) visible_rows: Range<usize>,
    pub(super) visible_lines: Range<usize>,
    pub(super) has_vertical: bool,
    pub(super) has_horizontal: bool,
    /// How far the pinned headers reach below the top of the code.
    pub(super) sticky_cover: f32,
    pub(super) focused_pane: bool,
    pub(super) editor_focused: bool,
    pub(super) _tabs: TabScope,
}

impl<'a> Frame<'a> {
    pub(super) fn new(
        s: &'a ViewState,
        document: &'a ViewDocument,
        pane: PaneId,
        rect: UiRect,
        state: &'a Binding,
        editor_focus: &'a UiFocusHandle,
    ) -> Self {
        let buffer = document.editor();
        let tabs = TabScope::new(buffer.options().tab_width);
        let projection = document.projection.clone();
        let line_count = buffer.line_count();
        let cursor_line = buffer.line_of(buffer.cursor());
        let cursor_row =
            projection.caret_row(&buffer, buffer.cursor(), document.selection.wrap_affinity);
        let code_top = rect.top;
        let code_left =
            rect.left + fonts::editor().gutter_w_for_lines(line_count) + theme::CODE_PAD;
        let metrics = projection::metrics(rect, code_left, &buffer, &projection);
        let (stored_x, stored_y) = document.scroll;
        let scroll_x = stored_x.clamp(0.0, metrics.max_x);
        let scroll_y = stored_y.clamp(0.0, metrics.max_y);
        let visible_rows = visible_line_range(scroll_y, rect.height(), projection.len());
        let visible_lines = if visible_rows.is_empty() {
            0..0
        } else {
            projection.source_line(visible_rows.start)
                ..projection.source_line(visible_rows.end - 1) + 1
        };
        Self {
            s,
            document,
            pane,
            rect,
            state,
            editor_focus,
            line_count,
            cursor_line,
            cursor_row,
            code_top,
            code_left,
            layout_right: code_left + metrics.content_w,
            code_viewport: UiRect::new(code_left, code_top, rect.right, rect.bottom),
            metrics,
            scroll_x,
            scroll_y,
            visible_rows,
            visible_lines,
            has_vertical: metrics.max_y > 0.0,
            has_horizontal: metrics.max_x > 0.0,
            sticky_cover: sticky::cover(&document.sticky),
            focused_pane: s.focused_pane,
            editor_focused: s.focused && s.focused_pane,
            buffer,
            projection,
            _tabs: tabs,
        }
    }

    pub(super) fn gutter_viewport(&self) -> UiRect {
        UiRect::new(
            self.rect.left,
            self.code_top,
            self.code_left - theme::CODE_PAD,
            self.rect.bottom,
        )
    }

    /// The part of the viewport the pointer's hover reads; the scrollbars are
    /// not.
    pub(super) fn hover_area(&self) -> UiRect {
        let view = self.code_viewport;
        UiRect::new(
            view.left,
            view.top + self.sticky_cover,
            view.right
                - if self.has_vertical {
                    SCROLLBAR_SIZE
                } else {
                    0.0
                },
            view.bottom
                - if self.has_horizontal {
                    SCROLLBAR_SIZE
                } else {
                    0.0
                },
        )
    }
}

/// The document's layers, in the order they stack.
pub(super) fn document_layers(mut root: Element, f: &Frame) -> Element {
    let (s, document) = (f.s, f.document);
    crate::ui::editor::hints::publish(document.buffer.snapshot_identity(), &s.inlay_hints);
    root = pointer_handlers(root, f);
    let (decorations, conflict_lines) = gutter_decorations(f);
    let mut content = content_base(f, &conflict_lines);
    let fold_controls = gutter_controls(f, &decorations);
    root = track_gutter_hover(root, f);
    let ready = ready_tokens(f);
    let code = {
        #[cfg(feature = "editor-bench")]
        let _benchmark = crate::app::editor_bench::timing::scope("view.code-layout");
        code_layer(f, &ready)
    };
    content = content.child(code.element);
    // Only the editor that owns keyboard focus shows a caret.
    if f.editor_focused && f.visible_lines.contains(&f.cursor_line) {
        content = content.child(caret_layer(f, code.caret_span, code.caret_columns));
    }
    // Above the code layer, which would otherwise take the pointer and
    // its text cursor away from the buttons.
    if !s.conflicts.is_empty() {
        content = content.child(clip(f.rect, 0.0, 0.0).child(conflict_actions(
            &f.projection,
            &f.buffer,
            &s.conflicts,
            &f.visible_lines,
            ConflictFrame {
                rect: f.rect,
                code_top: f.code_top,
                scroll_y: f.scroll_y,
            },
            f.pane,
            f.state,
        )));
    }
    let gutter_viewport = f.gutter_viewport();
    root = root
        .child(content)
        .child(clip(gutter_viewport, 0.0, 0.0).child(fold_controls));
    if let Some(pinned) = pinned_headers(f, &ready) {
        root = root.child(pinned);
    }
    let floating;
    (root, floating) = hover_layers(root, f, code.diagnostic_hits);
    root = peek_overlay(root, f);
    root = rulers(root, f);
    root = scrollbars(root, f);
    for layer in [floating.card, floating.signature, floating.popup]
        .into_iter()
        .flatten()
    {
        root = root.child(layer);
    }
    if let Some(peek) = &s.language_peek {
        root = root.child(crate::ui::editor::peek::render(
            peek,
            f.rect,
            f.state.clone(),
            f.editor_focus.clone(),
        ));
    }
    root
}

pub(super) fn pointer_handlers(mut root: Element, f: &Frame) -> Element {
    let (state, editor_focus) = (f.state, f.editor_focus);
    let (rect, id, code_left, metrics) = (f.rect, f.document.id, f.code_left, f.metrics);
    let (has_vertical, has_horizontal) = (f.has_vertical, f.has_horizontal);
    let st_pointer = state.clone();
    let pointer_focus = editor_focus.clone();
    root = root.on_pointer_down_with_button(move |cx, pointer, button| {
        let point = pointer.point;
        let over_vertical_scrollbar = has_vertical && point.x >= rect.right - SCROLLBAR_SIZE;
        let over_horizontal_scrollbar = has_horizontal && point.y >= rect.bottom - SCROLLBAR_SIZE;
        if !matches!(button, PointerButton::Left | PointerButton::Right)
            || over_vertical_scrollbar
            || over_horizontal_scrollbar
        {
            return;
        }

        pointer_focus.focus();
        st_pointer.send(Event::PointerDown {
            document: id,
            point: (point.x, point.y),
            button,
            code_left,
            metrics,
        });
        cx.stop_propagation();
    });

    let st_drag = state.clone();
    root = root.on_pointer_drag(move |cx, pointer| {
        st_drag.send(Event::PointerDrag((pointer.point.x, pointer.point.y)));
        cx.stop_propagation();
    });
    let st_up = state.clone();
    root = root.on_pointer_up(move |_, _| st_up.send(Event::PointerUp));

    let st_wheel = state.clone();
    root = root.on_wheel(move |cx, delta| {
        if crate::ui::wheel_zoom::is_zoom(delta) {
            let steps = crate::ui::wheel_zoom::steps(delta);
            if steps != 0 {
                st_wheel.send(Event::Zoom(steps));
            }
            cx.stop_propagation();
            return;
        }
        let (step_x, step_y) = match delta.unit {
            WheelUnit::Lines => (
                delta.x * fonts::editor().line_h * 3.0,
                delta.y * fonts::editor().line_h * 3.0,
            ),
            WheelUnit::Pixels => (delta.x, delta.y),
        };
        st_wheel.send(Event::Wheel {
            x: step_x,
            y: step_y,
            metrics,
        });
        cx.stop_propagation();
    });
    root
}

/// The gutter decorations of each line on screen.
pub(super) type Decorations = BTreeMap<usize, Vec<gutter::GutterDecoration>>;

/// The gutter marks of the lines on screen: Git changes and conflicts.
pub(super) fn gutter_decorations(f: &Frame) -> (Decorations, Vec<(usize, ConflictPart)>) {
    let (s, visible_lines) = (f.s, &f.visible_lines);
    let mut decorations = s
        .line_changes
        .range(visible_lines.start + 1..visible_lines.end + 1)
        .map(|(line, change)| {
            let decoration = match change {
                LineChange::Added => gutter::GutterDecoration::GitAdded,
                LineChange::Modified => gutter::GutterDecoration::GitModified,
                LineChange::Deleted => gutter::GutterDecoration::GitDeleted,
            };
            (*line, vec![decoration])
        })
        .collect::<BTreeMap<_, _>>();
    let conflict_lines = conflict_lines(&s.conflicts, visible_lines);
    for &(line, part) in &conflict_lines {
        decorations.insert(line, vec![conflict_decoration(part)]);
    }
    (decorations, conflict_lines)
}

/// What sits under the code: conflict bands and the caret line's highlight.
pub(super) fn content_base(f: &Frame, conflict_lines: &[(usize, ConflictPart)]) -> Element {
    let (s, pane, rect) = (f.s, f.pane, f.rect);
    let (buffer, projection) = (&f.buffer, &f.projection);
    let (code_top, code_left, scroll_y) = (f.code_top, f.code_left, f.scroll_y);
    let (visible_lines, cursor_line, cursor_row) = (&f.visible_lines, f.cursor_line, f.cursor_row);
    // Default cursors inherit from ancestors in lgui. Keep the text cursor
    // on the content subtree so sibling scrollbars retain the arrow cursor.
    // Content runs under the overlay scrollbars, whose tracks are transparent.
    let mut content = group(rect)
        .key(format!("editor-content-{}", pane.get()))
        .cursor(if s.link.is_some() {
            CursorIcon::Pointer
        } else {
            CursorIcon::Text
        });
    if !conflict_lines.is_empty() {
        let mut rows = group(rect);
        for &(line, part) in conflict_lines {
            let at = buffer.line_start(line - 1);
            if projection.hidden(buffer, at) {
                continue;
            }
            let first = projection.row_of(buffer, at);
            let after = if line < buffer.line_count() {
                projection.row_of(buffer, buffer.line_start(line))
            } else {
                projection.len()
            };
            let top = code_top + first as f32 * fonts::editor().line_h;
            rows = rows.child(panel(
                UiRect::new(
                    code_left,
                    top,
                    rect.right,
                    top + (after - first).max(1) as f32 * fonts::editor().line_h,
                ),
                VisualStyle::filled(conflict_row_color(part)),
            ));
        }
        content = content.child(clip(rect, 0.0, -scroll_y).child(rows));
    }
    if visible_lines.contains(&cursor_line) {
        let highlight_y = code_top + cursor_row as f32 * fonts::editor().line_h;
        let highlight = panel(
            UiRect::new(
                code_left,
                highlight_y,
                rect.right,
                highlight_y + fonts::editor().line_h,
            ),
            VisualStyle::filled(theme::c().active_line),
        );
        content = content.child(clip(rect, 0.0, -scroll_y).child(highlight));
    }
    content
}

/// The gutter's fold chevrons, change bars, line numbers and light bulb.
pub(super) fn gutter_controls(
    f: &Frame,
    decorations: &BTreeMap<usize, Vec<gutter::GutterDecoration>>,
) -> Element {
    let (s, pane, state, editor_focus) = (f.s, f.pane, f.state, f.editor_focus);
    let (document, id) = (f.document, f.document.id);
    let (buffer, projection) = (&f.buffer, &f.projection);
    let (code_top, scroll_y, metrics) = (f.code_top, f.scroll_y, f.metrics);
    let visible_rows = &f.visible_rows;
    let gutter_viewport = f.gutter_viewport();
    let gutter_content = UiRect::new(
        gutter_viewport.left,
        code_top,
        gutter_viewport.right - theme::GUTTER_FOLD_W - theme::GUTTER_FOLD_PAD,
        code_top + metrics.content_h,
    );
    let gutter_hover = s
        .editor_gutter_hover
        .filter(|(hovered_pane, _)| *hovered_pane == pane)
        .map(|(_, line)| line);
    let fold_viewport = UiRect::new(
        gutter_viewport.right - theme::GUTTER_FOLD_W - theme::GUTTER_FOLD_PAD,
        gutter_viewport.top,
        gutter_viewport.right - theme::GUTTER_FOLD_PAD,
        gutter_viewport.bottom,
    );
    let fold_rows: Vec<_> = visible_rows
        .clone()
        .filter_map(|row| {
            let source = projection.row(buffer, row);
            if source.continuation {
                return None;
            }
            document
                .folds
                .iter()
                .find(|f| f.line == source.line)
                .map(|marker| (row, marker))
        })
        .collect();
    let fold_column =
        crate::ui::editor::fold::Column::new(id, fold_rows.iter().map(|(_, marker)| marker.line));
    let mut fold_controls = fold_column
        .render(gutter_viewport, fold_viewport.left)
        .child(
            clip(gutter_viewport, 0.0, -scroll_y).child(gutter::render_rows(
                gutter_content,
                visible_rows.clone().filter_map(|row| {
                    let source = projection.row(buffer, row);
                    (!source.continuation).then_some((source.line, row))
                }),
                decorations,
                gutter_hover,
            )),
        );
    for (row, marker) in fold_rows {
        let y = code_top + row as f32 * fonts::editor().line_h - scroll_y;
        fold_controls = fold_controls.child(crate::ui::editor::fold::button(
            UiRect::new(
                fold_viewport.left,
                y,
                fold_viewport.right,
                y + fonts::editor().line_h,
            ),
            format!(
                "{} code at line {}",
                if marker.collapsed { "Unfold" } else { "Fold" },
                marker.line + 1
            ),
            crate::ui::editor::fold::Content::Chevron {
                collapsed: marker.collapsed,
                column: fold_column.clone(),
                line: marker.line,
            },
            state.clone(),
            editor_focus.clone(),
            crate::ui::editor::fold::Fold {
                view: id,
                stamp: document.stamp,
                start: marker.start,
                line: marker.line,
            },
        ));
    }
    if let Some(button) = change_peek_button(f, decorations, gutter_hover, &fold_column) {
        fold_controls = fold_controls.child(button);
    }
    if let Some(bulb) = lightbulb_button(f, &fold_column) {
        fold_controls = fold_controls.child(bulb);
    }
    fold_controls
}

/// The hovered change bar opens its peek, like a link.
pub(super) fn change_peek_button(
    f: &Frame,
    decorations: &BTreeMap<usize, Vec<gutter::GutterDecoration>>,
    gutter_hover: Option<usize>,
    fold_column: &crate::ui::editor::fold::Column,
) -> Option<Element> {
    let (s, pane, state) = (f.s, f.pane, f.state);
    let (buffer, projection) = (&f.buffer, &f.projection);
    let (code_top, scroll_y) = (f.code_top, f.scroll_y);
    let gutter_viewport = f.gutter_viewport();
    let fold_viewport_left = gutter_viewport.right - theme::GUTTER_FOLD_W - theme::GUTTER_FOLD_PAD;
    let run = gutter::hovered_run(decorations, gutter_hover)?;
    let line = gutter_hover?;
    if !s.has_repository {
        return None;
    }
    let top = (code_top
        + projection.row_of(buffer, buffer.line_start(*run.start() - 1)) as f32
            * fonts::editor().line_h
        - scroll_y)
        .max(gutter_viewport.top);
    let bottom = (code_top
        + (if *run.end() < buffer.line_count() {
            projection.row_of(buffer, buffer.line_start(*run.end()))
        } else {
            projection.len()
        }) as f32
            * fonts::editor().line_h
        - scroll_y)
        .min(gutter_viewport.bottom);
    let st_peek = state.clone();
    let change_id = fold_column.change_id();
    let change_rect = UiRect::new(
        gutter_viewport.left + theme::GUTTER_ACTION_W,
        top,
        fold_viewport_left,
        bottom,
    );
    Some(
        Element::new(move |cx| {
            UiElement::panel(change_id.clone(), change_rect, VisualStyle::default())
                .children(cx.children)
        })
        .key(format!("gutter-change-{}", pane.get()))
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name("Show change"))
        .on_pointer_down(move |cx, _pointer| {
            cx.stop_propagation();
            st_peek.send(Event::Peek { line });
        }),
    )
}

pub(super) fn lightbulb_button(
    f: &Frame,
    fold_column: &crate::ui::editor::fold::Column,
) -> Option<Element> {
    let (s, state) = (f.s, f.state);
    let (code_top, scroll_y) = (f.code_top, f.scroll_y);
    let gutter_viewport = f.gutter_viewport();
    if !(f.focused_pane && f.visible_lines.contains(&f.cursor_line)) {
        return None;
    }
    let revision = s.lightbulb?;
    let top = code_top + f.cursor_row as f32 * fonts::editor().line_h - scroll_y;
    let st_actions = state.clone();
    // The bulb gives way to the list it opens, which types into the editor.
    let focus = f.editor_focus.clone();
    Some(crate::ui::editor::lightbulb::render(
        UiRect::new(
            gutter_viewport.left,
            top,
            gutter_viewport.left + theme::GUTTER_ACTION_W,
            top + fonts::editor().line_h,
        ),
        fold_column.actions_id(),
        move || {
            focus.focus();
            st_actions.send(Event::CodeActions { revision })
        },
    ))
}

/// The pointer over the gutter tells the application which line it is on.
pub(super) fn track_gutter_hover(root: Element, f: &Frame) -> Element {
    let (state, pane, code_top, scroll_y) = (f.state, f.pane, f.code_top, f.scroll_y);
    let (line_count, projection) = (f.line_count, &f.projection);
    let gutter_viewport = f.gutter_viewport();
    // The pinned headers cover the gutter's top rows; the lines under them are not hovered.
    let gutter_viewport = UiRect::new(
        gutter_viewport.left,
        gutter_viewport.top + f.sticky_cover,
        gutter_viewport.right,
        gutter_viewport.bottom,
    );
    let st_gutter_hover = state.clone();
    let gutter_projection = projection.clone();
    let mut root = root;
    root = root.on_event_capture(UiEventKind::PointerMove, move |_cx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let point = pointer.point;
            let hovered = gutter_viewport.contains(point).then(|| {
                let line =
                    ((point.y - code_top + scroll_y) / fonts::editor().line_h).floor() as usize;
                (pane, gutter_projection.source_line(line) + 1)
            });
            let hovered = hovered.filter(|(_, line)| *line <= line_count + 1);
            st_gutter_hover.send(Event::GutterHover(hovered));
        }
    });
    root
}

/// The syntax tokens the worker has ready for the rows on screen.
pub(super) fn ready_tokens(f: &Frame) -> Vec<crate::features::syntax::WindowTokens> {
    let (buffer, projection, visible_rows) = (&f.buffer, &f.projection, &f.visible_rows);
    let (scroll_x, metrics) = (f.scroll_x, f.metrics);
    // The pinned headers are above the rows on screen and are coloured too.
    let pinned = f
        .document
        .sticky
        .iter()
        .map(|slot| slot.row)
        .filter(|row| !visible_rows.contains(row));
    let windows: Vec<_> = visible_rows
        .clone()
        .chain(pinned)
        .map(|row| {
            let source = projection.row(buffer, row);
            crate::features::syntax::Window {
                line: buffer.line_range(source.line),
                range: projection::window(buffer, projection, row, scroll_x, metrics.viewport_w),
            }
        })
        .collect();
    f.state.highlights(f.document, windows)
}

/// The hunk the gutter's change bar opened, over the code.
pub(super) fn peek_overlay(mut root: Element, f: &Frame) -> Element {
    let (s, state, rect, code_top) = (f.s, f.state, f.rect, f.code_top);
    let (code_left, scroll_y, metrics) = (f.code_left, f.scroll_y, f.metrics);
    if s.peek_visible
        && let Some(overlay) = state.overlay(PeekPlacement {
            rect: UiRect::new(rect.left, code_top, rect.right, rect.bottom),
            code_left,
            scroll_y,
            metrics,
        })
    {
        root = root.child(overlay);
    }
    root
}

/// The thin marks under the scrollbar: occurrences, Git changes and conflicts, diagnostics.
pub(super) fn rulers(mut root: Element, f: &Frame) -> Element {
    let (s, rect) = (f.s, f.rect);
    let (buffer, projection, metrics) = (&f.buffer, &f.projection, f.metrics);
    let has_horizontal = f.has_horizontal;
    if !s.occurrence_lines.is_empty() {
        root = root.child(occurrence_ruler(
            rect,
            metrics,
            has_horizontal,
            fonts::editor().line_h,
            s.occurrence_lines
                .iter()
                .map(|&line| displayed_span(buffer, projection, line, 1).0),
        ));
    }
    if !s.overview_marks.is_empty() || !s.conflicts.is_empty() {
        root = root.child(overview_ruler(
            rect,
            metrics,
            has_horizontal,
            fonts::editor().line_h,
            s.overview_marks
                .iter()
                .map(|mark| {
                    let (first, lines) = displayed_span(buffer, projection, mark.first, mark.lines);
                    (first, lines, change_color(mark.change))
                })
                // Conflicts come last so they draw over the additions Git
                // sees in their lines.
                .chain(s.conflicts.iter().map(|region| {
                    let (first, lines) =
                        displayed_span(buffer, projection, region.start - 1, region.lines().len());
                    (first, lines, theme::c().warning)
                })),
        ));
    }
    if !s.diagnostics.is_empty() {
        root = root.child(diagnostic_ruler(
            rect,
            metrics,
            has_horizontal,
            fonts::editor().line_h,
            s.diagnostics
                .iter()
                .filter(|d| d.severity != Severity::Hint)
                .map(|d| (projection.row_of(buffer, d.range.start), d.severity)),
        ));
    }
    root
}

pub(super) fn scrollbars(mut root: Element, f: &Frame) -> Element {
    let (s, pane, state, rect, focused_pane) = (f.s, f.pane, f.state, f.rect, f.focused_pane);
    let (code_left, metrics) = (f.code_left, f.metrics);
    let (scroll_x, scroll_y) = (f.scroll_x, f.scroll_y);
    let (has_vertical, has_horizontal) = (f.has_vertical, f.has_horizontal);
    let dragging = focused_pane
        && (s.editor_vertical_scrollbar_dragging || s.editor_horizontal_scrollbar_dragging);
    // Like VS Code, the scrollbars show only while the pointer is over the
    // pane, a thumb is dragged, or the text just scrolled by other means,
    // such as the caret moving. Keyboard focus alone does not keep them.
    // They overlay the text, so hiding them does not move it.
    let show_scrollbars =
        s.editor_hovered == Some(pane) || dragging || s.scrollbar_revealed == Some(pane);
    if has_vertical && show_scrollbars {
        root = root.child(vertical_scrollbar(
            pane,
            rect,
            metrics,
            scroll_y,
            has_horizontal,
            state.clone(),
        ));
    }
    if has_horizontal && show_scrollbars {
        root = root.child(horizontal_scrollbar(
            pane,
            rect,
            code_left,
            metrics,
            scroll_x,
            has_vertical,
            state.clone(),
        ));
    }
    if has_vertical && has_horizontal && show_scrollbars {
        root = root.child(scrollbar_corner(pane, rect));
    }
    // Paint the active block over the thumb so it stays visible while dragging.
    let buffer = &f.buffer;
    if buffer.options().indent_guides
        && let Some(lines) = indent::block_span(buffer, f.document.id, f.cursor_line)
    {
        let (first, rows) = displayed_span(
            buffer,
            &f.projection,
            *lines.start(),
            lines.end() - lines.start() + 1,
        );
        root = root.child(active_block_ruler(
            rect,
            metrics,
            has_horizontal,
            fonts::editor().line_h,
            first,
            rows,
        ));
    }
    root
}
