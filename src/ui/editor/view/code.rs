//! The code rows, with the caret and the text being composed.

use std::cell::OnceCell;

use super::*;

/// The code rows and what drawing them found out.
pub(super) struct CodeLayer {
    pub(super) element: Element,
    /// Where each underlined diagnostic is on screen, least serious first.
    pub(super) diagnostic_hits: Vec<(UiRect, Range<usize>)>,
    pub(super) caret_span: Option<Range<f32>>,
    pub(super) caret_columns: usize,
}

pub(super) fn code_layer(f: &Frame, ready: &[crate::features::syntax::WindowTokens]) -> CodeLayer {
    let active_guide = f
        .buffer
        .options()
        .indent_guides
        .then(|| indent::active(&f.buffer, f.cursor_line))
        .flatten();
    let viewport = f.code_viewport;
    let line_h = fonts::editor().line_h;
    let mut layer = CodeLayer {
        element: group(viewport),
        diagnostic_hits: Vec::new(),
        caret_span: None,
        caret_columns: 1,
    };
    // Cohorts of rows share a clip. This gives software painting a bounded
    // set of tokens per dirty strip without introducing a clip for every row.
    const ROWS_PER_CLIP: usize = 6;
    let first = f.visible_rows.start / ROWS_PER_CLIP;
    let last = f.visible_rows.end.div_ceil(ROWS_PER_CLIP);
    for band in first..last {
        let first_row = band * ROWS_PER_CLIP;
        let next_band = first_row + ROWS_PER_CLIP;
        let top = f.code_top + first_row as f32 * line_h - f.scroll_y;
        let Some(paint) = viewport.intersect(UiRect::new(
            viewport.left,
            // Allow overhanging decorations while preserving the viewport edge.
            top - line_h,
            viewport.right,
            top + (ROWS_PER_CLIP + 1) as f32 * line_h,
        )) else {
            continue;
        };
        // The decorations may overhang the rows of the band, so what is painted does,
        // but the group is only the pointer's for its own rows. The next band is drawn
        // after this one, and over the last row of it, it would take the pointer and
        // its cursor from what is on that row, such as the label of a folded block.
        let own_rows = viewport
            .intersect(UiRect::new(
                viewport.left,
                top,
                viewport.right,
                top + ROWS_PER_CLIP as f32 * line_h,
            ))
            .unwrap_or_default();
        let (offset_x, offset_y) = (-f.scroll_x, -f.scroll_y);
        let mut clipped = Element::new(move |cx| {
            lgui::core::UiElement::clip(cx.id, paint, offset_x, offset_y)
                .hit_rect(own_rows)
                .children(cx.children)
        })
        .key(format!("editor-row-band-{}-{band}", f.pane.get()));
        for row_index in first_row.max(f.visible_rows.start)..next_band.min(f.visible_rows.end) {
            let row = f
                .state
                .measure(RenderStage::CodeRow, || Row::new(f, row_index));
            row.measure_caret(&mut layer);
            // Keyed rows keep a token insertion from changing the identities of
            // nodes on unrelated lines and adding them to this frame's damage.
            let mut code = group(UiRect::new(
                f.code_left,
                row.y,
                f.layout_right,
                row.y + line_h,
            ))
            .key(format!("editor-row-{}-{row_index}", f.pane.get()));
            code = f.state.measure(RenderStage::CodeDecor, || {
                let mut decorated = row.marks(code, &mut layer.diagnostic_hits);
                decorated = row.guides_and_brackets(decorated, active_guide.as_ref());
                decorated = row.whitespace(decorated);
                decorated = row.hints_and_fold(decorated);
                row.blame(decorated)
            });
            clipped = clipped.child(row.text(code, ready));
        }
        layer.element = std::mem::replace(&mut layer.element, group(viewport)).child(clipped);
    }
    layer
}

/// One row of code: where its text window is and how it is laid out.
pub(super) struct Row<'a> {
    f: &'a Frame<'a>,
    row_index: usize,
    line_index: usize,
    /// The first column of the row's source line the row shows.
    column: usize,
    y: f32,
    window: Range<usize>,
    line: std::borrow::Cow<'a, str>,
    initial_column: usize,
    line_left: f32,
    line_hints: Vec<(usize, &'a str)>,
    layout: OnceCell<Option<LineLayout>>,
    /// Where the next row's text starts.
    next: usize,
}

impl<'a> Row<'a> {
    fn new(f: &'a Frame<'a>, row_index: usize) -> Self {
        let y = f.code_top + row_index as f32 * fonts::editor().line_h;
        Self::at(f, row_index, y)
    }

    /// The row `row_index` drawn with its top at `y`.
    pub(super) fn at(f: &'a Frame<'a>, row_index: usize, y: f32) -> Self {
        let (buffer, projection) = (&f.buffer, &f.projection);
        let (s, code_left) = (f.s, f.code_left);
        let (scroll_x, metrics) = (f.scroll_x, f.metrics);
        let source_row = projection.row(buffer, row_index);
        let line_index = source_row.line;
        let window =
            projection::window(buffer, projection, row_index, scroll_x, metrics.viewport_w);
        let line = buffer.slice(window.clone());
        let initial_column = buffer.display_column(window.start);
        let line_left =
            code_left + (initial_column - source_row.column) as f32 * fonts::editor().char_w;
        let line_hints =
            crate::ui::editor::hints::in_window(&s.inlay_hints, buffer.text(), window.clone());
        let next = if window.end < buffer.line_end(line_index) {
            window.end
        } else {
            buffer.line_range_with_break(line_index).end
        };
        Self {
            f,
            row_index,
            line_index,
            column: source_row.column,
            y,
            window,
            line,
            initial_column,
            line_left,
            line_hints,
            layout: OnceCell::new(),
            next,
        }
    }

    fn layout(&self) -> Option<&LineLayout> {
        self.layout
            .get_or_init(|| {
                self.f.state.measure(RenderStage::CodeShape, || {
                    layout_line_hinted(
                        &self.line,
                        &self.line_hints,
                        self.line_left,
                        self.y,
                        self.f.layout_right,
                        self.initial_column,
                    )
                })
            })
            .as_ref()
    }

    /// Where the block caret of a Vim mode sits, when this row holds it.
    fn measure_caret(&self, found: &mut CodeLayer) {
        let f = self.f;
        let (buffer, window) = (&f.buffer, &self.window);
        let (editor_focused, row_index, cursor_row, shape) = (
            f.editor_focused,
            self.row_index,
            f.cursor_row,
            f.s.cursor_shape,
        );
        let (start, end) = (window.start, window.end);
        let (caret_span, caret_columns) = (&mut found.caret_span, &mut found.caret_columns);
        if editor_focused
            && row_index == cursor_row
            && shape != CursorShape::Bar
            && window.contains(&buffer.cursor())
        {
            let cursor = buffer.cursor();
            let after = buffer.next_grapheme(cursor).min(end);
            let chars = buffer.slice(start..cursor).chars().count()
                ..buffer.slice(start..after).chars().count();
            *caret_span = self.layout().and_then(|line| {
                crate::ui::editor::caret::grapheme_span(
                    &line.layout,
                    &line.source_to_display,
                    &line.hints,
                    chars,
                )
                .map(|span| span.start + line.origin.0..span.end + line.origin.0)
            });
            if caret_span.is_none() {
                *caret_columns = buffer
                    .display_column(after)
                    .saturating_sub(buffer.display_column(cursor))
                    .max(1);
            }
        }
    }

    /// The part of `range` on this row, as a highlight rectangle.
    fn rect_of(&self, range: &Range<usize>) -> Option<UiRect> {
        let f = self.f;
        let (buffer, window) = (&f.buffer, &self.window);
        let (start, end, next, y, code_left, column) = (
            window.start,
            window.end,
            self.next,
            self.y,
            f.code_left,
            self.column,
        );
        if range.start >= next || range.end <= start || range.start > end {
            return None;
        }
        let from = range.start.max(start).min(end);
        let to = range.end.min(end).max(start);
        let layout = self.layout();
        let left =
            caret_x(layout, buffer.slice(start..from).chars().count()).unwrap_or_else(|| {
                code_left + (buffer.display_column(from) - column) as f32 * fonts::editor().char_w
            });
        let mut right =
            caret_x(layout, buffer.slice(start..to).chars().count()).unwrap_or_else(|| {
                code_left + (buffer.display_column(to) - column) as f32 * fonts::editor().char_w
            });
        if range.end > end && next > end {
            right += fonts::editor().char_w;
        }
        Some(UiRect::new(
            left,
            y,
            right.max(left + 2.0),
            y + fonts::editor().line_h,
        ))
    }

    /// The squiggles under diagnostics, the link's underline and the tints
    /// of other occurrences, search matches and selections.
    fn marks(
        &self,
        mut code: Element,
        diagnostic_hits: &mut Vec<(UiRect, Range<usize>)>,
    ) -> Element {
        let f = self.f;
        let (s, scroll_x, scroll_y) = (f.s, f.scroll_x, f.scroll_y);
        let (selections, matches) = (&s.selections, &s.search_matches);
        let line_rect = |range: &Range<usize>| self.rect_of(range);
        // Hints (a compiler's "add `;` here") are not underlined: they only
        // repeat a nearby error. Of the rest, the more serious is drawn last so
        // it stays on top where two share a place.
        for severity in [Severity::Information, Severity::Warning, Severity::Error] {
            for diagnostic in s.diagnostics.iter().filter(|d| d.severity == severity) {
                if let Some(r) = line_rect(&diagnostic.range) {
                    code = code.child(squiggle(r, severity_colour(severity)));
                    let on_screen = UiRect::new(
                        r.left - scroll_x,
                        r.top - scroll_y,
                        r.right - scroll_x,
                        r.bottom - scroll_y,
                    );
                    diagnostic_hits.push((on_screen, diagnostic.range.clone()));
                }
            }
        }
        if let Some(link) = &s.link
            && let Some(r) = line_rect(link)
        {
            code = code.child(panel(
                UiRect::new(r.left, r.bottom - 3.0, r.right, r.bottom - 2.0),
                VisualStyle::filled(theme::c().accent),
            ));
        }
        for found in s.symbol_highlights.iter() {
            if let Some(r) = line_rect(found) {
                code = code.child(panel(r, VisualStyle::filled(theme::c().accent).alpha(38)));
            }
        }
        for found in matches {
            if let Some(r) = line_rect(found) {
                code = code.child(panel(r, VisualStyle::filled(theme::c().warning).alpha(45)));
            }
        }
        for selection in selections {
            if let Some(r) = line_rect(selection) {
                code = code.child(panel(r, VisualStyle::filled(theme::c().accent).alpha(55)));
            }
        }
        code
    }

    fn guides_and_brackets(
        &self,
        mut code: Element,
        active_guide: Option<&indent::ActiveGuide>,
    ) -> Element {
        let f = self.f;
        let (buffer, line_index, y) = (&f.buffer, self.line_index, self.y);
        let (code_left, scroll_x, scroll_y) = (f.code_left, f.scroll_x, f.scroll_y);
        let (rect, code_viewport, column_of_row) = (f.rect, f.code_viewport, self.column);
        let line_rect = |range: &Range<usize>| self.rect_of(range);
        if buffer.options().indent_guides {
            for column in indent::columns(buffer, line_index) {
                let active = active_guide.is_some_and(|guide| {
                    guide.column == column && guide.lines.contains(&line_index)
                });
                let x = code_left + (column as f32 - column_of_row as f32) * fonts::editor().char_w;
                if x >= code_left + scroll_x && x < rect.right + scroll_x {
                    code = code.child(indent::guide(
                        Point::new(x, y),
                        y + fonts::editor().line_h,
                        code_viewport,
                        (scroll_x, scroll_y),
                        guide_color(active),
                    ));
                }
            }
        }
        if buffer.options().match_brackets
            && let Some((a, b)) = buffer.matching_brackets(buffer.cursor())
        {
            for at in [a, b] {
                if let Some(r) = line_rect(&(at..at + 1)) {
                    code = code.child(
                        panel(r, VisualStyle::filled(theme::c().accent).alpha(70)).semantics(
                            Semantics::new(SemanticRole::Group).name("Matching bracket"),
                        ),
                    );
                }
            }
        }
        code
    }

    /// The marks of tabs, spaces and the line break, when shown.
    fn whitespace(&self, mut code: Element) -> Element {
        let f = self.f;
        let (buffer, line, y) = (&f.buffer, &self.line, self.y);
        let (line_left, end, next, line_index) =
            (self.line_left, self.window.end, self.next, self.line_index);
        if buffer.options().show_whitespace {
            for (column, ch) in line.chars().enumerate() {
                if ch != ' ' && ch != '\t' {
                    continue;
                }
                let x = caret_x(self.layout(), column).unwrap_or(line_left);
                let mark = if ch == '\t' { "→" } else { "·" };
                code = code.child(text(
                    UiRect::new(x, y, x + fonts::editor().char_w, y + fonts::editor().line_h),
                    mark,
                    fonts::editor().style(theme::c().text_faint),
                ));
            }
            if end == buffer.line_end(line_index) && next > end {
                let x = caret_x(self.layout(), line.chars().count()).unwrap_or(line_left);
                code = code.child(text(
                    UiRect::new(x, y, x + fonts::editor().char_w, y + fonts::editor().line_h),
                    "¬",
                    fonts::editor().style(theme::c().text_faint),
                ));
            }
        }
        code
    }

    /// Inlay hints and the placeholder of a folded block.
    fn hints_and_fold(&self, mut code: Element) -> Element {
        let f = self.f;
        let (buffer, line, y) = (&f.buffer, &self.line, self.y);
        let (document, line_hints) = (f.document, &self.line_hints);
        let (state, editor_focus, id) = (f.state, f.editor_focus, f.document.id);
        let code_left = f.code_left;
        let (line_left, line_index, window) = (self.line_left, self.line_index, &self.window);
        // Hints are drawn in the room the layout left for them.
        for (n, (_, hint)) in line_hints.iter().enumerate() {
            if let Some(hint_x) = self.layout().and_then(|l| l.hint_x(n)) {
                let width = hint.chars().count() as f32 * fonts::editor().char_w;
                code = code.child(text(
                    UiRect::new(hint_x, y, hint_x + width + 4.0, y + fonts::editor().line_h),
                    (*hint).to_owned(),
                    fonts::editor().style(theme::c().text_faint),
                ));
            }
        }
        if window.end == buffer.line_end(line_index)
            && let Some(marker) = document
                .folds
                .iter()
                .find(|f| f.line == line_index && f.collapsed)
        {
            let count = buffer
                .line_of(marker.end.saturating_sub(1))
                .saturating_sub(marker.line);
            use crate::ui::editor::fold::{PLACEHOLDER_GAP, placeholder_label, placeholder_width};
            let width = placeholder_width(count);
            let edge = caret_x(self.layout(), line.chars().count()).unwrap_or(line_left);
            // It follows the end of the text. Pulling it back into the viewport put it on
            // top of the code whenever the line ran past the right edge.
            let left = (edge + PLACEHOLDER_GAP).max(code_left);
            code = code.child(crate::ui::editor::fold::button(
                UiRect::new(left, y, left + width, y + fonts::editor().line_h),
                crate::features::localization::tr("Expand folded lines").into(),
                crate::ui::editor::fold::Content::Placeholder(placeholder_label(count)),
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
        code
    }

    /// What Git knows about the caret line's last change, after the end of the line.
    fn blame(&self, mut code: Element) -> Element {
        let f = self.f;
        let Some((line_index, label)) = &f.s.inline_blame else {
            return code;
        };
        // Only the last row of a wrapped line has an end to follow, and a folded block
        // already has its placeholder there.
        if *line_index != self.line_index
            || self.window.end != f.buffer.line_end(self.line_index)
            || f.document
                .folds
                .iter()
                .any(|fold| fold.line == self.line_index && fold.collapsed)
        {
            return code;
        }
        let char_w = fonts::editor().char_w;
        let edge = caret_x(self.layout(), self.line.chars().count()).unwrap_or(self.line_left);
        let left = edge + char_w * 4.0;
        let room = ((f.code_viewport.right - left) / char_w).floor();
        if room < 8.0 {
            return code;
        }
        let room = room as usize;
        let shown: String = if label.chars().count() > room {
            label.chars().take(room - 1).chain(['…']).collect()
        } else {
            label.to_string()
        };
        let width = shown.chars().count() as f32 * char_w;
        code = code.child(text(
            UiRect::new(
                left,
                self.y,
                left + width + 4.0,
                self.y + fonts::editor().line_h,
            ),
            shown,
            fonts::editor().style(theme::c().text_faint),
        ));
        code
    }

    /// The row's text, in the colours the highlighter found.
    pub(super) fn text(
        &self,
        mut code: Element,
        ready: &[crate::features::syntax::WindowTokens],
    ) -> Element {
        // Tabs expand to spaces, and any visible whitespace marks are drawn separately.
        if self.line.bytes().all(|byte| matches!(byte, b' ' | b'\t')) {
            return code;
        }
        let f = self.f;
        let (s, buffer, y) = (f.s, &f.buffer, self.y);
        let (line_hints, line_left, initial_column) =
            (&self.line_hints, self.line_left, self.initial_column);
        let window = self.window.clone();
        let mut char_offset = 0;
        let mut display_column = initial_column;
        let hint_positions: Vec<usize> = line_hints.iter().map(|(at, _)| *at).collect();
        let spans = f.state.measure(RenderStage::CodeSpans, || {
            crate::ui::editor::hints::split_spans(
                syntax::highlight_window(
                    buffer,
                    window.clone(),
                    ready
                        .iter()
                        .find(|tokens| tokens.range == window)
                        .map(|tokens| tokens.spans.as_ref()),
                ),
                &hint_positions,
            )
        });
        let spans = match &s.link {
            Some(link) => tint_range(spans, window.start, link, theme::c().accent),
            None => spans,
        };
        let layout = self.layout();
        let mut x = caret_x(layout, 0).unwrap_or(line_left);
        for (span, color) in spans {
            let (display, column, chars) = if span.bytes().all(|byte| (b' '..=b'~').contains(&byte))
            {
                let len = span.len();
                (span, display_column + len, len)
            } else {
                let chars = span.chars().count();
                let (display, _, column) = expand_tabs(&span, display_column);
                (display, column, chars)
            };
            char_offset += chars;
            let next_x = caret_x(layout, char_offset)
                .unwrap_or_else(|| x + (column - display_column) as f32 * fonts::editor().char_w);
            display_column = column;
            // Tabs already became spaces. Keep their width and caret positions
            // without creating an empty glyph run or painting it in every strip.
            if !display.bytes().all(|byte| byte == b' ') {
                let span_rect = UiRect::new(x, y, next_x.max(x) + 4.0, y + fonts::editor().line_h);
                code = code.child(text(span_rect, display, fonts::editor().style(color)));
            }
            x = next_x;
        }
        code
    }
}

/// The caret and, while composing, the text the input method has not yet
/// committed.
pub(super) fn caret_layer(
    f: &Frame,
    caret_span: Option<Range<f32>>,
    caret_columns: usize,
) -> Element {
    let (s, pane, document, id) = (f.s, f.pane, f.document, f.document.id);
    let (buffer, projection) = (&f.buffer, &f.projection);
    let (code_top, code_left, scroll_x, scroll_y) =
        (f.code_top, f.code_left, f.scroll_x, f.scroll_y);
    let (metrics, code_viewport, cursor_row) = (f.metrics, f.code_viewport, f.cursor_row);
    let (selections, shape) = (&s.selections, s.cursor_shape);
    let cursor_y = code_top + cursor_row as f32 * fonts::editor().line_h;
    let (cursor_x, _) = projection::caret(
        buffer,
        projection,
        document.selection,
        code_left,
        code_top,
        scroll_x,
        metrics.viewport_w,
    );
    let cell = [cursor_x, cursor_y];
    let (cursor_rect, cursor_style) = if shape == CursorShape::Bar {
        (
            crate::ui::editor::caret::bar(cell),
            VisualStyle::filled(theme::c().accent),
        )
    } else {
        let span = caret_span
            .unwrap_or_else(|| cursor_x..cursor_x + caret_columns as f32 * fonts::editor().char_w);
        let top = match shape {
            CursorShape::Underline => cursor_y + fonts::editor().line_h - 3.0,
            CursorShape::HalfBlock => cursor_y + fonts::editor().line_h / 2.0,
            _ => cursor_y + 1.0,
        };
        (
            UiRect::new(
                span.start,
                top,
                span.end,
                cursor_y + fonts::editor().line_h - 1.0,
            ),
            VisualStyle::filled(theme::c().accent).alpha(140),
        )
    };
    // Every shape shares one caret element so mode switches keep the motion.
    // Selections (core or Vim visual) are painted immediately, so the caret
    // must not lag behind their edge.
    let preedit = s.preedit_for(pane, id);
    let blink =
        (!s.dragging && preedit.is_none()).then_some(crate::ui::editor::caret::BlinkActivity {
            document_version: document.stamp.version,
            selection: document.selection,
            shape,
        });
    // The retained animation reports damage in the layer's own coordinates.
    // Keep the caret layers in viewport space even though the text scrolls.
    let mut carets = clip(code_viewport, 0.0, 0.0).child(crate::ui::editor::caret::render(
        shape,
        cursor_rect,
        cell,
        cursor_style,
        crate::ui::editor::caret::CaretContext {
            pane,
            document: id,
            viewport: code_viewport,
            scroll: (scroll_x, scroll_y),
            edit_version: document.stamp.version,
        },
        s.smooth_caret
            && !(s.dragging && s.caret_dragging)
            && selections.is_empty()
            && preedit.is_none(),
        blink,
    ));
    carets = secondary_carets(carets, f);
    if let Some(session) = preedit {
        carets = preedit_box(carets, f, session, cursor_x, cursor_y);
    }
    // The layer's clip group spans the whole code viewport and is drawn after the code, so
    // as the frontmost node under every point it took the pointer and its cursor from
    // what lies below, such as the label of a folded block, whenever the caret was on
    // screen in the focused editor. Nothing in it takes input.
    carets.inert(true)
}

pub(super) fn secondary_carets(mut carets: Element, f: &Frame) -> Element {
    let (buffer, projection, document, rect) = (&f.buffer, &f.projection, f.document, f.rect);
    let (code_top, code_left, scroll_x, scroll_y) =
        (f.code_top, f.code_left, f.scroll_x, f.scroll_y);
    let metrics = f.metrics;
    for selection in &document.secondary {
        let (x, y) = projection::caret(
            buffer,
            projection,
            *selection,
            code_left,
            code_top,
            scroll_x,
            metrics.viewport_w,
        );
        if y + fonts::editor().line_h >= scroll_y + rect.top && y <= scroll_y + rect.bottom {
            carets = carets.child(crate::ui::editor::caret::secondary_bar(
                [x, y],
                (scroll_x, scroll_y),
                VisualStyle::filled(theme::c().accent),
            ));
        }
    }
    carets
}

pub(super) fn preedit_box(
    mut carets: Element,
    f: &Frame,
    session: &crate::ui::editor_binding::Preedit,
    cursor_x: f32,
    cursor_y: f32,
) -> Element {
    let (metrics, scroll_x, scroll_y) = (f.metrics, f.scroll_x, f.scroll_y);
    let width = layout_line(&session.text, 0.0, 0.0, metrics.content_w)
        .map_or(80.0, |l| l.width)
        .max(2.0);
    let r = UiRect::new(
        cursor_x,
        cursor_y,
        cursor_x + width + 4.0,
        cursor_y + fonts::editor().line_h,
    )
    .translate(-scroll_x, -scroll_y);
    carets = carets.child(
        panel(r, VisualStyle::filled(theme::c().surface))
            .child(text(
                r,
                session.text.clone(),
                fonts::editor().style(theme::c().text_bright),
            ))
            .child(panel(
                UiRect::new(r.left, r.bottom - 2.0, r.right, r.bottom - 1.0),
                VisualStyle::filled(theme::c().accent),
            )),
    );
    carets
}
