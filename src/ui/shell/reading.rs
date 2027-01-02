//! A Markdown document laid out for reading and drawn on the renderer. The
//! layout and the reader's gestures are the application's
//! (`features::markdown`); this measures the text, paints it and turns input
//! into the reader's events.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use loog_render::{Canvas, Color, Fit, Font, Image, ImageStyle, Rect, Waker};
use unicode_segmentation::UnicodeSegmentation;

use super::card_text::Said;
use super::super::icons;
use crate::domain::view::ReaderPosition;
use crate::features::localization::tr;
use crate::features::markdown::layout::*;
use crate::features::markdown::model::*;
use crate::features::markdown::reader::{self, FrameKey, InteractionState, ParagraphGeometry, ReaderEvent, ReaderFrame, Viewport};
use crate::features::syntax::SnippetHighlighter;
use crate::ui::kit::text_top;
use crate::ui::theme::{self, c};

/// The body size the layout's scale is relative to.
const BODY: f32 = 16.0;
/// The sizes of the first four heading levels beside it.
const HEADINGS: [f32; 4] = [32.0, 26.0, 21.0, 18.0];
/// How long a copy button says that it copied.
const COPIED_FOR: Duration = Duration::from_millis(1500);

// ---- measuring ------------------------------------------------------------------

fn font_of(style: InlineStyle) -> Font {
    Font {
        bold: style.bold,
        italic: style.italic,
        mono: style.code,
        sans: !style.code,
        underline: style.link.is_some(),
        strike: style.strike,
    }
}

fn size_of(style: InlineStyle, scale: f32) -> f32 {
    let base = match style.heading {
        level @ 1..=4 => HEADINGS[usize::from(level) - 1],
        _ => BODY,
    };
    base * scale
}

/// The room left after a character of this style.
fn spacing_of(style: InlineStyle, scale: f32) -> f32 {
    let between = if style.spaced { size_of(style, 1.0) * 0.25 } else { 0.0 };
    (between + if style.pad { 3.0 } else { 0.0 }) * scale
}

struct Glyph {
    at: usize,
    ch: char,
    span: Option<usize>,
    advance: f32,
    x0: f32,
    x1: f32,
}

struct Row {
    glyphs: Range<usize>,
    top: f32,
    height: f32,
    width: f32,
}

/// A paragraph broken into rows: where each character stands.
struct Shaped {
    glyphs: Vec<Glyph>,
    rows: Vec<Row>,
}

impl Shaped {
    fn summary(&self) -> ParagraphSummary {
        let lines: Vec<LineSummary> = self
            .rows
            .iter()
            .map(|row| LineSummary {
                scalars: ScalarIndex(row.glyphs.start)..ScalarIndex(row.glyphs.end),
                top: row.top,
                baseline: row.top + row.height * 0.7,
                height: row.height.max(1.0),
                width: row.width,
            })
            .collect();
        ParagraphSummary {
            width: self.rows.iter().map(|row| row.width).fold(0.0, f32::max),
            height: self.rows.last().map_or(0.0, |row| row.top + row.height),
            lines,
        }
    }

    /// One box for each grapheme of the characters `from..to`.
    fn boxes(&self, text: &str, from: usize, to: usize, limit: usize) -> Result<Vec<GraphemeGeometry>, TextFailure> {
        let to = to.min(self.glyphs.len());
        if from >= to {
            return Ok(Vec::new());
        }
        let start = self.glyphs[from].at;
        let end = self.glyphs.get(to).map_or(text.len(), |glyph| glyph.at);
        let mut out = Vec::new();
        let (mut index, mut row) = (from, 0);
        for (byte, grapheme) in text[start..end].grapheme_indices(true) {
            if out.len() >= limit {
                return Err(TextFailure::GeometryBudget);
            }
            let count = grapheme.chars().count().max(1);
            let last = (index + count - 1).min(self.glyphs.len() - 1);
            while row + 1 < self.rows.len() && index >= self.rows[row].glyphs.end {
                row += 1;
            }
            let at = &self.rows[row];
            out.push(GraphemeGeometry {
                bytes: start + byte..start + byte + grapheme.len(),
                rect: TextRect { left: self.glyphs[index].x0, top: at.top, right: self.glyphs[last].x1, bottom: at.top + at.height },
            });
            index += count;
        }
        Ok(out)
    }
}

/// Scripts written without spaces, and the pictures set among them.
fn wide(ch: char) -> bool {
    ch >= '\u{2e80}'
}

fn may_break(glyphs: &[Glyph], at: usize) -> bool {
    let (before, ch) = (glyphs[at - 1].ch, glyphs[at].ch);
    if ch.is_whitespace() || matches!(ch, '\u{200d}' | '\u{fe0f}') || before == '\u{200d}' {
        return false;
    }
    if matches!(before, ' ' | '\t') {
        return true;
    }
    // Closing marks do not start a row, nor do opening ones end it.
    if "、，。．！？；：）」』】》〉”’".contains(ch) || "（「『【《〈“‘".contains(before) {
        return false;
    }
    wide(before) || wide(ch) || (before == '-' && ch.is_alphanumeric() && at >= 2 && glyphs[at - 2].ch.is_alphanumeric())
}

fn shape(canvas: &mut Canvas<'_>, r: &ParagraphRequest<'_>) -> Shaped {
    let text = r.text;
    let mut runs: Vec<(Range<usize>, Option<usize>)> = Vec::with_capacity(r.spans.len() * 2 + 1);
    let mut at = 0;
    for (index, span) in r.spans.iter().enumerate() {
        if span.bytes.start < at || span.bytes.end > text.len() || !text.is_char_boundary(span.bytes.start) || !text.is_char_boundary(span.bytes.end) {
            continue;
        }
        if span.bytes.start > at {
            runs.push((at..span.bytes.start, None));
        }
        runs.push((span.bytes.clone(), Some(index)));
        at = span.bytes.end;
    }
    if at < text.len() {
        runs.push((at..text.len(), None));
    }

    let mut glyphs: Vec<Glyph> = Vec::with_capacity(text.len());
    let mut advances = Vec::new();
    for (range, span) in runs {
        let style = span.map_or_else(InlineStyle::default, |index| r.spans[index].style);
        let (size, extra) = (size_of(style, r.scale), spacing_of(style, r.scale));
        // Tabs and line breaks get their widths as they are placed.
        let measured = text[range.clone()].replace(['\t', '\n', '\r'], " ");
        advances.clear();
        canvas.font(font_of(style), |canvas| canvas.advances(size, &measured, &mut advances));
        let mut before = 0.0;
        for ((offset, ch), end) in text[range.clone()].char_indices().zip(&advances) {
            glyphs.push(Glyph { at: range.start + offset, ch, span, advance: end - before + extra, x0: 0.0, x1: 0.0 });
            before = *end;
        }
    }

    let tab = if text.contains('\t') {
        let space = canvas.font(Font::MONO, |canvas| canvas.text_width(BODY * r.scale, " "));
        (space * f32::from(r.tab_columns.max(1))).max(1.0)
    } else {
        1.0
    };

    let limit = if r.wrap { r.width + 0.5 } else { f32::INFINITY };
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let (mut start, mut x, mut cut, mut index) = (0, 0.0_f32, None, 0);
    while index < glyphs.len() {
        if index > start && may_break(&glyphs, index) {
            cut = Some(index);
        }
        let ch = glyphs[index].ch;
        let width = match ch {
            '\n' | '\r' => 0.0,
            '\t' => tab - (x % tab),
            _ => glyphs[index].advance,
        };
        // Spaces hang past the edge rather than start a row.
        if x + width > limit && index > start && !ch.is_whitespace() {
            let end = cut.filter(|&cut| cut > start).unwrap_or(index);
            ranges.push(start..end);
            (start, index, x, cut) = (end, end, 0.0, None);
            continue;
        }
        (glyphs[index].x0, glyphs[index].x1) = (x, x + width);
        x += width;
        index += 1;
        if ch == '\n' {
            ranges.push(start..index);
            (start, x, cut) = (index, 0.0, None);
        }
    }
    if start < glyphs.len() || ranges.is_empty() {
        ranges.push(start..glyphs.len());
    }

    // The line height setting is for body text; a large heading keeps closer rows.
    let multiplier = r.line_height / (BODY * r.scale).max(1.0);
    let mut top = 0.0;
    let rows = ranges
        .into_iter()
        .map(|range| {
            let height = glyphs[range.clone()]
                .iter()
                .map(|glyph| {
                    let style = glyph.span.map_or_else(InlineStyle::default, |index| r.spans[index].style);
                    let multiplier = if style.heading > 0 { multiplier.min(1.35) } else { multiplier };
                    size_of(style, r.scale) * multiplier
                })
                .fold(0.0_f32, f32::max);
            let height = if height > 0.0 { height } else { r.line_height };
            let width = glyphs[range.clone()].iter().rev().find(|glyph| !glyph.ch.is_whitespace()).map_or(0.0, |glyph| glyph.x1);
            let shift = match r.alignment {
                ColumnAlignment::Center if r.wrap => ((r.width - width) * 0.5).max(0.0),
                ColumnAlignment::Right if r.wrap => (r.width - width).max(0.0),
                _ => 0.0,
            };
            if shift > 0.0 {
                for glyph in &mut glyphs[range.clone()] {
                    glyph.x0 += shift;
                    glyph.x1 += shift;
                }
            }
            let row = Row { glyphs: range, top, height, width: width + shift };
            top += height;
            row
        })
        .collect();
    Shaped { glyphs, rows }
}

struct Measure<'a, 'b> {
    canvas: &'a mut Canvas<'b>,
}

impl ParagraphBackend for Measure<'_, '_> {
    fn summary(&mut self, request: &ParagraphRequest<'_>) -> Result<ParagraphSummary, TextFailure> {
        Ok(shape(self.canvas, request).summary())
    }

    fn geometry(&mut self, request: &ParagraphRequest<'_>, scalars: Range<ScalarIndex>, limit: usize) -> Result<Vec<GraphemeGeometry>, TextFailure> {
        shape(self.canvas, request).boxes(request.text, scalars.start.0, scalars.end.0, limit)
    }
}

/// Lays `document` out; the reason when it is past what is laid out.
fn lay(canvas: &mut Canvas<'_>, document: Arc<MarkdownDocument>, style: LayoutStyle, images: &HashMap<NodeId, ImageState>) -> Result<DocumentLayout, String> {
    layout_with_images(document, style, LayoutLimits::default(), &mut Measure { canvas }, || false, images)
        .map_err(|failure| format!("{:?}", failure.reason))
}

// ---- pictures -------------------------------------------------------------------

enum Picture {
    Loading(Receiver<Result<(Vec<u8>, u32, u32), String>>),
    Loaded(Image, ImageSize),
    Failed(String),
}

/// The images documents name, each loaded once, off the thread that draws.
#[derive(Default)]
pub(super) struct Pictures {
    found: HashMap<(Option<PathBuf>, String), Picture>,
    /// Bumped as one arrives, for what was laid out without it.
    version: u64,
}

impl Pictures {
    /// What is known of the images `document` names, asking for those not yet
    /// asked for.
    fn states(&mut self, document: &MarkdownDocument, base: Option<&Path>, waker: Option<&Waker>) -> HashMap<NodeId, ImageState> {
        let mut states = HashMap::new();
        for (index, node) in document.nodes.iter().enumerate() {
            let NodeKind::Image { destination, .. } = &node.kind else { continue };
            let key = (base.map(Path::to_path_buf), destination.clone());
            let found = self.found.entry(key).or_insert_with(|| {
                let (send, receive) = channel();
                let (base, destination, waker) = (base.map(Path::to_path_buf), destination.clone(), waker.cloned());
                std::thread::spawn(move || {
                    let loaded = crate::infrastructure::markdown_resources::load(base.as_deref(), &destination, true)
                        .map(|image| (image.encoded.to_vec(), image.width, image.height));
                    let _ = send.send(loaded);
                    if let Some(waker) = waker {
                        waker.wake();
                    }
                });
                Picture::Loading(receive)
            });
            if let Picture::Loading(receive) = found {
                if let Ok(loaded) = receive.try_recv() {
                    *found = match loaded {
                        Ok((bytes, width, height)) => Picture::Loaded(Image::encoded(bytes), ImageSize { width: width as f32, height: height as f32 }),
                        Err(error) => Picture::Failed(error),
                    };
                    self.version += 1;
                }
            }
            match found {
                Picture::Loading(_) => {}
                Picture::Loaded(_, size) => {
                    states.insert(NodeId(index), ImageState::Loaded(*size));
                }
                Picture::Failed(_) => {
                    states.insert(NodeId(index), ImageState::Failed);
                }
            }
        }
        states
    }

    fn get(&self, document: &MarkdownDocument, base: Option<&Path>, node: NodeId) -> Option<&Picture> {
        let NodeKind::Image { destination, .. } = &document.node(node)?.kind else { return None };
        self.found.get(&(base.map(Path::to_path_buf), destination.clone()))
    }
}

// ---- painting -------------------------------------------------------------------

/// Where the parts of a painted document that answer to a press are.
#[derive(Default)]
pub(super) struct Painted {
    pub(super) links: Vec<(Rect, NodeId)>,
    /// The copy buttons of the code blocks.
    pub(super) copies: Vec<(Rect, NodeId)>,
}

struct Brush<'a> {
    layout: &'a DocumentLayout,
    shaped: &'a mut HashMap<usize, Rc<Shaped>>,
    horizontal: &'a HashMap<NodeId, f32>,
    images: &'a Pictures,
    base: Option<&'a Path>,
    snippets: &'a mut SnippetHighlighter,
    /// Where the layout's top left is drawn.
    origin: (f32, f32),
    selected: Option<DisplayRange>,
    said: Option<&'a mut Said>,
    copied: Option<NodeId>,
    /// Where the pointer is, to light the button under it.
    pointer: (f32, f32),
    out: Painted,
}

fn ink_of(style: InlineStyle) -> Color {
    let pal = c();
    if let Some(foreground) = style.foreground {
        Color::rgb(foreground & 0x00ff_ffff)
    } else if style.link.is_some() {
        pal.accent
    } else if style.muted {
        pal.text_dim
    } else if style.quote {
        pal.text.mix(pal.text_dim, 0.5)
    } else if style.code {
        pal.text_bright
    } else {
        pal.text
    }
}

impl Brush<'_> {
    fn moved(&self, rect: TextRect) -> Rect {
        Rect::new(self.origin.0 + rect.left, self.origin.1 + rect.top, rect.right - rect.left, rect.bottom - rect.top)
    }

    /// How far the wide block holding `node` is scrolled sideways.
    fn across(&self, node: NodeId) -> f32 {
        self.layout.node_scroll_container(node).and_then(|node| self.horizontal.get(&node).copied()).unwrap_or(0.0)
    }

    fn shaped(&mut self, canvas: &mut Canvas<'_>, index: usize) -> Rc<Shaped> {
        let layout = self.layout;
        self.shaped
            .entry(index)
            .or_insert_with(|| Rc::new(shape(canvas, &layout.paragraphs[index].request(&layout.document, layout.style))))
            .clone()
    }

    fn all(&mut self, canvas: &mut Canvas<'_>) {
        self.images(canvas);
        self.decorations(canvas);
        let layout = self.layout;
        // Words that can be selected are taken in whole, whether seen or not.
        let visible = if self.said.is_some() {
            0..layout.boxes.len()
        } else {
            let area = canvas.clip_bounds();
            layout.visible_boxes((area.y - self.origin.1).max(0.0), area.h, layout.style.line_height * 2.0)
        };
        for index in visible {
            for paragraph in layout.boxes[index].paragraphs.clone() {
                self.paragraph(canvas, paragraph);
            }
        }
    }

    fn images(&mut self, canvas: &mut Canvas<'_>) {
        for found in &self.layout.images {
            let r = self.moved(found.rect);
            if !canvas.visible(r) {
                continue;
            }
            let alt = self.layout.document.text(found.display.clone()).unwrap_or_default();
            match self.images.get(&self.layout.document, self.base, found.node) {
                Some(Picture::Loaded(image, _)) => {
                    let style = ImageStyle { fit: Fit::Contain, radius: 0.0, tint: Color::WHITE };
                    canvas.image(r, image, style);
                }
                Some(Picture::Failed(error)) => {
                    canvas.fill(r, c().surface);
                    let size = 12.0;
                    canvas.clip(r, |canvas| {
                        canvas.font(Font::SANS, |canvas| {
                            canvas.text(r.x + 8.0, r.y + 6.0, size, c().text_soft, alt);
                            canvas.text(r.x + 8.0, r.y + 6.0 + size * 1.6, size, c().text_soft, error);
                        });
                    });
                }
                _ => {}
            }
            if let Some(link) = self.link_above(found.node) {
                self.out.links.push((r, link));
            }
            if self.selected.as_ref().is_some_and(|chosen| chosen.start < found.display.end && found.display.start < chosen.end) {
                canvas.fill(r, c().accent.with_alpha(55));
            }
        }
    }

    fn link_above(&self, node: NodeId) -> Option<NodeId> {
        let parent = self.layout.document.node(node)?.parent?;
        matches!(self.layout.document.node(parent)?.kind, NodeKind::Link { .. }).then_some(parent)
    }

    fn decorations(&mut self, canvas: &mut Canvas<'_>) {
        let layout = self.layout;
        let pal = c();
        for decoration in &layout.decorations {
            match decoration {
                Decoration::Rule { y, left, right } => {
                    let r = Rect::new(self.origin.0 + left, self.origin.1 + y, right - left, 1.0);
                    canvas.fill(r, pal.border);
                }
                Decoration::Quote { rect } => canvas.fill(self.moved(*rect), pal.border),
                Decoration::Well { rect } => canvas.outline(self.moved(*rect), 6.0, 1.0, pal.bg, pal.border),
                Decoration::Code { node, rect, .. } => self.code_block(canvas, *node, self.moved(*rect)),
                Decoration::ListMarker { node, display, x, y } => {
                    let row = Rect::new(self.origin.0 + x, self.origin.1 + y, layout.style.indent, layout.style.line_height);
                    if !canvas.visible(row) {
                        continue;
                    }
                    let mark = match layout.document.nodes[node.0].kind {
                        NodeKind::ListItem { task: Some(done), .. } => if done { "☑" } else { "☐" }.to_owned(),
                        _ => layout.document.text(display.clone()).unwrap_or("").trim().to_owned(),
                    };
                    let size = BODY * layout.style.scale;
                    canvas.font(Font::SANS, |canvas| canvas.text(row.x, text_top(row, size), size, pal.text_soft, &mark));
                }
                Decoration::TableCell { node, rect, header, stripe, first_column, .. } => {
                    let mut r = self.moved(*rect);
                    r.x -= self.across(*node);
                    if !canvas.visible(r) {
                        continue;
                    }
                    let table = layout.node_scroll_container(*node);
                    let block = layout.horizontal.iter().find(|block| Some(block.node) == table).map(|block| self.moved(block.rect));
                    let inside = block.map_or(r, |block| Rect::new(block.x, r.y, block.w + 1.0, r.h));
                    let (header, stripe, first) = (*header, *stripe, *first_column);
                    canvas.clip(inside, |canvas| {
                        if stripe {
                            canvas.fill(r, pal.active_line.with_alpha(80));
                        }
                        if header {
                            canvas.fill(r, pal.active_line);
                            canvas.fill(Rect::new(r.x, r.y, r.w, 1.0), pal.border);
                        }
                        if first {
                            canvas.fill(Rect::new(r.x, r.y, 1.0, r.h), pal.border);
                        }
                        canvas.fill(Rect::new(r.x + r.w - 1.0, r.y, 1.0, r.h), pal.border);
                        canvas.fill(Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0), pal.border);
                    });
                }
                Decoration::Fallback { node, rect } => {
                    let mut r = self.moved(*rect);
                    r.x -= self.across(*node);
                    canvas.fill(r, pal.surface);
                    canvas.clip(r, |canvas| {
                        canvas.font(Font::SANS, |canvas| {
                            let said = tr("This block is too large to preview. Show the source to read it.");
                            canvas.text(r.x + 8.0, r.y + 8.0, 13.0, pal.warning, said);
                        });
                    });
                }
            }
        }
    }

    /// A code block's surface, its language and the button that copies it.
    fn code_block(&mut self, canvas: &mut Canvas<'_>, node: NodeId, r: Rect) {
        if !canvas.visible(r) {
            return;
        }
        let pal = c();
        canvas.round(r, 4.0, pal.surface);
        if let NodeKind::CodeBlock { language: Some(language), .. } = &self.layout.document.nodes[node.0].kind {
            if !language.is_empty() {
                canvas.font(Font::MONO, |canvas| {
                    let wide = canvas.text_width(12.0, language);
                    let row = Rect::new((r.x + r.w - 36.0 - wide).max(r.x), r.y + 6.0, wide, 22.0);
                    canvas.text(row.x, text_top(row, 12.0), 12.0, pal.text_dim, language);
                });
            }
        }
        let button = Rect::new((r.x + r.w - 30.0).max(r.x), r.y + 6.0, 22.0, 22.0);
        let lit = button.contains(self.pointer.0, self.pointer.1) && canvas.clip_bounds().contains(self.pointer.0, self.pointer.1);
        canvas.round(button, 6.0, if lit { pal.active_line } else { pal.surface });
        let mark = if self.copied == Some(node) { icondata::VsCheck } else { icondata::VsCopy };
        let (x, y) = button.center();
        icons::draw(canvas, mark, x, y, 14.0, pal.text_soft);
        self.out.copies.push((button, node));
    }

    fn paragraph(&mut self, canvas: &mut Canvas<'_>, index: usize) {
        let layout = self.layout;
        let placed = &layout.paragraphs[index];
        let container = layout.scroll_container(index);
        let offset = container.and_then(|node| self.horizontal.get(&node).copied()).unwrap_or(0.0);
        let (x, y) = (self.origin.0 + placed.x - offset, self.origin.1 + placed.y);
        let shaped = self.shaped(canvas, index);
        let text = layout.document.text(placed.display.clone()).unwrap_or("");
        let tokens = match &layout.document.nodes[placed.node.0].kind {
            NodeKind::CodeBlock { language: Some(language), .. } => self.snippets.highlight(language, text, &AtomicBool::new(false)),
            _ => Vec::new(),
        };
        // What overflows a wide block is cut at its sides.
        let block = container.and_then(|node| layout.horizontal.iter().find(|block| block.node == node));
        let clip = block.map(|block| self.moved(block.rect)).map(|block| Rect::new(block.x, block.y, block.w, block.h));
        let mut brush = |canvas: &mut Canvas<'_>| self.rows(canvas, index, &shaped, text, &tokens, (x, y));
        match clip {
            Some(clip) => canvas.clip(clip, brush),
            None => brush(canvas),
        }
    }

    fn rows(
        &mut self,
        canvas: &mut Canvas<'_>,
        index: usize,
        shaped: &Shaped,
        text: &str,
        tokens: &[crate::features::syntax::TokenSpan],
        (x, y): (f32, f32),
    ) {
        let layout = self.layout;
        let placed = &layout.paragraphs[index];
        let style_of = |span: Option<usize>| span.map_or_else(InlineStyle::default, |span| placed.spans[span].style);
        let scale = layout.style.scale;
        let base = placed.display.start.0;
        for row in &shaped.rows {
            let glyphs = &shaped.glyphs[row.glyphs.clone()];
            let r = Rect::new(x, y + row.top, placed.viewport_width, row.height);
            let shown = canvas.visible(Rect::new(r.x - 4.0, r.y, r.w.max(row.width) + 8.0, r.h));
            if let Some(said) = self.said.as_deref_mut() {
                let start = glyphs.first().map_or(0, |glyph| glyph.at);
                let end = glyphs.last().map_or(start, |glyph| glyph.at + glyph.ch.len_utf8());
                let edges: Vec<f32> = if shown {
                    glyphs.iter().map(|glyph| x + glyph.x0).chain(glyphs.last().map(|glyph| x + glyph.x1)).collect()
                } else {
                    Vec::new()
                };
                said.push_edges(r, &text[start..end], edges);
            }
            if !shown {
                continue;
            }
            // Inline code stands on a chip.
            let mut from = 0;
            while from < glyphs.len() {
                let span = glyphs[from].span;
                let chip = style_of(span).chip;
                let mut to = from + 1;
                while to < glyphs.len() && style_of(glyphs[to].span).chip == chip {
                    to += 1;
                }
                if chip {
                    let size = size_of(style_of(span), scale);
                    let (left, right) = (glyphs[from].x0, glyphs[to - 1].x1);
                    let area = Rect::new(x + left - 3.0, y + row.top + (row.height - size * 1.3) * 0.5, right - left + 3.0, size * 1.3);
                    canvas.round(area, 4.0, c().border);
                }
                from = to;
            }
            // The taken part, one block for the row.
            if let Some(chosen) = &self.selected {
                let taken = |glyph: &&Glyph| base + glyph.at < chosen.end.0 && base + glyph.at + glyph.ch.len_utf8() > chosen.start.0;
                let left = glyphs.iter().filter(taken).map(|glyph| glyph.x0).fold(f32::MAX, f32::min);
                let right = glyphs.iter().filter(taken).map(|glyph| glyph.x1).fold(f32::MIN, f32::max);
                if right >= left {
                    canvas.fill(Rect::new(x + left, y + row.top, (right - left).max(3.0), row.height), c().accent.with_alpha(55));
                }
            }
            let token_at = |at: usize| tokens.iter().position(|token| token.range.contains(&at));
            let mut from = 0;
            while from < glyphs.len() {
                let first = &glyphs[from];
                if matches!(first.ch, '\n' | '\r' | '\t') {
                    from += 1;
                    continue;
                }
                let (span, token) = (first.span, token_at(first.at));
                let style = style_of(span);
                let mut to = from + 1;
                // A run ends with its style, and after a character with room behind it.
                while spacing_of(style, scale) == 0.0
                    && to < glyphs.len()
                    && glyphs[to].span == span
                    && !matches!(glyphs[to].ch, '\n' | '\r' | '\t')
                    && (tokens.is_empty() || token_at(glyphs[to].at) == token)
                {
                    to += 1;
                }
                let last = &glyphs[to - 1];
                let piece = &text[first.at..last.at + last.ch.len_utf8()];
                let size = size_of(style, scale);
                let ink = match token.and_then(|token| tokens[token].class) {
                    Some(class) => theme::syntax(Some(class)),
                    None => ink_of(style),
                };
                let (left, right) = (x + first.x0, x + last.x1);
                canvas.font(font_of(style), |canvas| canvas.text(left, text_top(r, size), size, ink, piece));
                if let Some(link) = style.link {
                    self.out.links.push((Rect::new(left, r.y, right - left, r.h), link));
                }
                from = to;
            }
        }
        if let Some(said) = self.said.as_deref_mut() {
            said.line();
        }
    }
}

// ---- a card's words -------------------------------------------------------------

/// What drawing a document in a card needs of the shell.
pub(super) struct Tools<'a> {
    pub(super) snippets: &'a mut SnippetHighlighter,
    pub(super) pictures: &'a mut Pictures,
    pub(super) waker: Option<Waker>,
}

/// How a card sets its running text.
#[derive(Clone, Copy)]
pub(super) struct Setting {
    pub(super) body: f32,
    pub(super) leading: f32,
}

/// Draws `document` compactly from `(left, top)` over `width`, its words noted
/// for selecting, and returns its height and where the links are.
pub(super) fn draw_card(
    canvas: &mut Canvas<'_>,
    tools: Tools<'_>,
    document: &Rc<MarkdownDocument>,
    base: Option<&Path>,
    (left, top, width): (f32, f32, f32),
    set: Setting,
    horizontal: &HashMap<NodeId, f32>,
    said: Option<&mut Said>,
) -> (f32, Painted, Vec<(NodeId, Rect, f32)>) {
    let document = Arc::new(MarkdownDocument::clone(document));
    let images = tools.pictures.states(&document, base, tools.waker.as_ref());
    let style = LayoutStyle {
        width,
        scale: set.body / BODY,
        line_height: set.leading,
        padding: 0.0,
        gap: 8.0,
        card: true,
        ..Default::default()
    };
    let Ok(layout) = lay(canvas, document, style, &images) else { return (0.0, Painted::default(), Vec::new()) };
    let mut shaped = HashMap::new();
    let mut brush = Brush {
        layout: &layout,
        shaped: &mut shaped,
        horizontal,
        images: tools.pictures,
        base,
        snippets: tools.snippets,
        origin: (left, top),
        selected: None,
        said,
        copied: None,
        pointer: (-1.0, -1.0),
        out: Painted::default(),
    };
    brush.all(canvas);
    let painted = brush.out;
    let wide = layout
        .horizontal
        .iter()
        .filter(|block| layout.max_scroll(block.node) > 0.0)
        .map(|block| {
            let r = Rect::new(left + block.rect.left, top + block.rect.top, block.rect.right - block.rect.left, block.rect.bottom - block.rect.top);
            (block.node, r, block.extent)
        })
        .collect();
    (layout.height, painted, wide)
}

// ---- a page that is read ---------------------------------------------------------

/// What a layout was made for.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    width: f32,
    scale: f32,
    leading: f32,
    density: f32,
    pictures: u64,
    families: u64,
}

/// One surface a document is read on: its layout, what is selected and where it
/// is scrolled to.
pub(super) struct Reading {
    document: Arc<MarkdownDocument>,
    /// Where its relative links and images start from.
    pub(super) base: Option<PathBuf>,
    parse: u64,
    revision: u64,
    laid: Option<(Key, Arc<DocumentLayout>)>,
    failure: Option<String>,
    shaped: HashMap<usize, Rc<Shaped>>,
    state: InteractionState,
    top: f32,
    height: f32,
    /// Where the column was last drawn, and the whole of the surface.
    origin: (f32, f32),
    pub(super) area: Rect,
    painted: Painted,
    /// The position last taken from or given to the view, to tell when
    /// something else has moved it.
    at: Option<ReaderPosition>,
    /// The reader has scrolled it since that was taken.
    moved: bool,
    copied: Option<(NodeId, Instant)>,
    /// A heading to scroll to once laid out.
    pub(super) fragment: Option<String>,
}

/// What a gesture asks of the application.
#[derive(Default)]
pub(super) struct Asked {
    pub(super) copy: Option<String>,
    /// The destination of a link to follow.
    pub(super) open: Option<String>,
}

impl Reading {
    pub(super) fn new(document: MarkdownDocument, parse: u64, base: Option<PathBuf>) -> Self {
        Self {
            document: Arc::new(document),
            base,
            parse,
            revision: 0,
            laid: None,
            failure: None,
            shaped: HashMap::new(),
            state: InteractionState { revision: parse, ..Default::default() },
            top: 0.0,
            height: 1.0,
            origin: (0.0, 0.0),
            area: Rect::default(),
            painted: Painted::default(),
            at: None,
            moved: false,
            copied: None,
            fragment: None,
        }
    }

    pub(super) fn parse(&self) -> u64 {
        self.parse
    }

    /// The document was edited: the new one is read from the same place.
    pub(super) fn update(&mut self, document: MarkdownDocument, parse: u64) {
        self.document = Arc::new(document);
        self.parse = parse;
        self.laid = None;
        self.shaped.clear();
    }

    /// Whether something in it was pressed on or selected, and not let go.
    pub(super) fn has_caret(&self) -> bool {
        self.state.selection.is_some()
    }

    fn key(&self) -> FrameKey {
        FrameKey { parse: self.parse, layout: self.revision }
    }

    fn viewport(&self) -> Viewport {
        Viewport { top: self.top, height: self.height }
    }

    /// Where the rows that show stand, for the pointer and the arrow keys.
    fn geometry(&mut self, layout: &DocumentLayout) -> Vec<ParagraphGeometry> {
        let mut out = Vec::new();
        for index in layout.visible_boxes(self.top, self.height, layout.style.line_height * 2.0) {
            for paragraph in layout.boxes[index].paragraphs.clone() {
                let Some(shaped) = self.shaped.get(&paragraph) else { continue };
                let text = layout.document.text(layout.paragraphs[paragraph].display.clone()).unwrap_or("");
                if let Ok(boxes) = shaped.boxes(text, 0, shaped.glyphs.len(), usize::MAX) {
                    out.push(ParagraphGeometry { paragraph, glyphs: boxes.into() });
                }
            }
        }
        out
    }

    fn frame(&mut self) -> Option<ReaderFrame> {
        let layout = self.laid.as_ref()?.1.clone();
        let geometry = self.geometry(&layout);
        Some(ReaderFrame {
            scrollbar_drag: None,
            key: self.key(),
            document: self.document.clone(),
            viewport: self.viewport(),
            selection: self.state.selection,
            geometry: geometry.into(),
            geometry_key: self.key(),
            horizontal: self.state.horizontal.clone(),
            focused: true,
            extend_selection: false,
            layout,
        })
    }

    fn apply(&mut self, frame: &ReaderFrame, event: ReaderEvent) -> Asked {
        let (viewport, effects) = reader::reduce(&mut self.state, frame, event);
        self.moved |= self.top != viewport.top;
        self.top = viewport.top;
        let open = effects.link.and_then(|node| match &self.document.node(node)?.kind {
            NodeKind::Link { destination, .. } => Some(destination.clone()),
            _ => None,
        });
        Asked { copy: effects.copy, open }
    }

    fn send(&mut self, event: impl FnOnce(FrameKey) -> ReaderEvent) -> Asked {
        let Some(frame) = self.frame() else { return Asked::default() };
        self.apply(&frame, event(frame.key))
    }

    fn hit(&self, frame: &ReaderFrame, x: f32, y: f32) -> Option<reader::Hit> {
        reader::hit_at(&frame.layout, &frame.geometry, &frame.horizontal, frame.viewport, (x - self.origin.0, y - self.area.y))
    }

    pub(super) fn press(&mut self, x: f32, y: f32, extend: bool) {
        let Some(frame) = self.frame() else { return };
        let hit = self.hit(&frame, x, y);
        self.apply(&frame, ReaderEvent::PointerDown { key: frame.key, hit, extend });
    }

    pub(super) fn drag(&mut self, x: f32, y: f32) {
        let Some(frame) = self.frame() else { return };
        let hit = self.hit(&frame, x, y);
        let point = (x - self.origin.0, y - self.area.y);
        self.apply(&frame, ReaderEvent::PointerDrag { key: frame.key, hit, point });
    }

    pub(super) fn release(&mut self, x: f32, y: f32) -> Asked {
        let Some(frame) = self.frame() else { return Asked::default() };
        let hit = self.hit(&frame, x, y);
        self.apply(&frame, ReaderEvent::PointerUp { key: frame.key, hit })
    }

    pub(super) fn scroll(&mut self, delta: f32) -> bool {
        let before = self.top;
        self.send(|key| ReaderEvent::Scroll { key, delta });
        before != self.top
    }

    /// Scrolls the wide block under the pointer sideways.
    pub(super) fn scroll_across(&mut self, x: f32, y: f32, delta: f32) -> bool {
        let Some((_, layout)) = &self.laid else { return false };
        let (x, y) = (x - self.origin.0, y - self.area.y + self.top);
        let found = layout.horizontal.iter().find(|block| x >= block.rect.left && x <= block.rect.right && y >= block.rect.top && y <= block.rect.bottom);
        let Some(node) = found.map(|block| block.node).filter(|node| layout.max_scroll(*node) > 0.0) else { return false };
        self.send(|key| ReaderEvent::HorizontalScroll { key, node, delta });
        true
    }

    pub(super) fn copy_code(&mut self, node: NodeId) -> Asked {
        let asked = self.send(|key| ReaderEvent::CopyNode { key, node });
        if asked.copy.is_some() {
            self.copied = Some((node, Instant::now()));
        }
        asked
    }

    /// The selected text.
    pub(super) fn selection(&self) -> Option<String> {
        let selection = self.state.selection?;
        selection.copy(&self.document, self.parse).filter(|text| !text.is_empty()).map(str::to_owned)
    }

    pub(super) fn select_all(&mut self) {
        self.send(|key| ReaderEvent::SelectAll { key });
    }

    pub(super) fn clear(&mut self) -> bool {
        let had = self.state.selection.is_some();
        self.send(|key| ReaderEvent::ClearSelection { key });
        had
    }

    pub(super) fn step(&mut self, direction: reader::Move, extend: bool) {
        self.send(|key| ReaderEvent::Move { key, direction, extend });
    }

    pub(super) fn page(&mut self, forward: bool) {
        let delta = self.height * 0.9 * if forward { 1.0 } else { -1.0 };
        self.send(|key| ReaderEvent::Scroll { key, delta });
    }

    /// Moves to the next or the previous link.
    pub(super) fn next_link(&mut self, backward: bool) {
        if let Some(node) = reader::next_link(&self.document, self.state.selection, self.parse, backward) {
            self.send(|key| ReaderEvent::FocusLink { key, node });
        }
    }

    /// Follows the link the selection is in.
    pub(super) fn open_focused(&mut self) -> Asked {
        match reader::active_link(&self.document, self.state.selection, self.parse) {
            Some(node) => self.send(|key| ReaderEvent::OpenLink { key, node }),
            None => Asked::default(),
        }
    }

    /// Scrolls to the heading a fragment names; false when there is none.
    pub(super) fn go_to(&mut self, fragment: &str) -> bool {
        let found = crate::features::markdown::resources::headings(&self.document).into_iter().find(|(slug, _)| slug == fragment);
        let Some((_, node)) = found else { return false };
        let source = self.document.nodes[node.0].source.start;
        if let Some((_, layout)) = &self.laid {
            let mut viewport = self.viewport();
            viewport.restore(layout, reader::ReadingAnchor { source, fraction: 0.0 });
            self.moved |= self.top != viewport.top;
            self.top = viewport.top;
        }
        true
    }

    /// The pointer's shape at a point: none outside the column of words.
    pub(super) fn cursor(&self, x: f32, y: f32) -> Option<loog_render::Cursor> {
        if self.state.pressed.is_some() {
            return Some(loog_render::Cursor::Text);
        }
        let column = Rect::new(self.origin.0, self.area.y, self.width(), self.area.h);
        if !self.area.contains(x, y) || !column.contains(x, y) {
            None
        } else if self.painted.links.iter().any(|(r, _)| r.contains(x, y)) {
            Some(loog_render::Cursor::Pointer)
        } else {
            Some(loog_render::Cursor::Text)
        }
    }

    fn width(&self) -> f32 {
        self.laid.as_ref().map_or(0.0, |(made, _)| made.width)
    }

    pub(super) fn copies(&self) -> &[(Rect, NodeId)] {
        &self.painted.copies
    }

    /// Where the reader has scrolled to, if it did since this was last asked.
    pub(super) fn take_moved(&mut self) -> Option<ReaderPosition> {
        std::mem::take(&mut self.moved).then(|| self.position()).flatten()
    }

    /// The view now keeps `position` for what is shown.
    pub(super) fn kept_at(&mut self, position: ReaderPosition) {
        self.at = Some(position);
    }

    /// The top of what is read, for what follows it.
    fn position(&self) -> Option<ReaderPosition> {
        let (_, layout) = self.laid.as_ref()?;
        let anchor = self.viewport().anchor(layout);
        Some(ReaderPosition { source_byte: anchor.source.0, block_fraction: anchor.fraction })
    }

    /// Draws the page over `area` in the column from `left` over `width`, at
    /// `position` when something else has moved it there.
    pub(super) fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        ui: &mut loog_ui::core::Ui,
        name: loog_ui::core::Id,
        tools: Tools<'_>,
        area: Rect,
        (left, width): (f32, f32),
        (font_size, line_height): (f32, f32),
        position: Option<ReaderPosition>,
        pointer: (f32, f32),
    ) {
        let images = tools.pictures.states(&self.document, self.base.as_deref(), tools.waker.as_ref());
        let key = Key {
            width,
            scale: font_size / BODY,
            leading: line_height.max(font_size * 1.2),
            density: canvas.scale(),
            pictures: tools.pictures.version,
            families: canvas.families_changed(),
        };
        self.height = area.h.max(1.0);
        self.area = area;
        self.origin = (left, area.y);
        if self.laid.as_ref().is_none_or(|(made, _)| *made != key) {
            let style = LayoutStyle { width, scale: key.scale, line_height: key.leading, padding: 12.0, ..Default::default() };
            let anchor = self.position();
            match lay(canvas, self.document.clone(), style, &images) {
                Ok(layout) => {
                    self.revision += 1;
                    self.shaped.clear();
                    self.laid = Some((key, Arc::new(layout)));
                    self.failure = None;
                    // Where it was read stays in view as it is laid out again.
                    self.at = None;
                    if let Some(anchor) = anchor.filter(|_| position.is_none()) {
                        self.restore(anchor);
                    }
                }
                Err(failure) => {
                    self.laid = None;
                    self.failure = Some(failure);
                }
            }
        }
        if let Some(failure) = &self.failure {
            let said = crate::features::localization::tr_with("Cannot preview: {problem}", &[("problem", failure)]);
            canvas.font(Font::SANS, |canvas| canvas.text(left + 12.0, area.y + 24.0, 14.0, c().text_muted, &said));
            return;
        }
        if let Some(position) = position.filter(|position| self.at != Some(*position)) {
            self.restore(position);
            self.at = Some(position);
        }
        if let Some(fragment) = self.fragment.take() {
            self.go_to(&fragment);
        }
        // A selection dragged past an edge goes on scrolling while held there.
        if self.state.pressed.is_some() && (pointer.1 < area.y || pointer.1 > area.y + area.h) {
            self.drag(pointer.0, pointer.1);
            canvas.animate();
        }
        let Some((_, layout)) = self.laid.clone() else { return };
        self.top = self.top.clamp(0.0, (layout.height - self.height).max(0.0));

        let copied = self.copied.filter(|(_, at)| at.elapsed() < COPIED_FOR).map(|(node, _)| node);
        if copied.is_some() {
            canvas.animate();
        }
        let selected = self.state.selection.and_then(|selection| selection.range(&self.document, self.parse)).filter(|range| range.start < range.end);
        let (top, horizontal) = (self.top, self.state.horizontal.clone());
        let base = self.base.clone();
        let shaped = &mut self.shaped;
        let mut painted = Painted::default();
        canvas.clip(area, |canvas| {
            let mut brush = Brush {
                layout: &layout,
                shaped,
                horizontal: &horizontal,
                images: tools.pictures,
                base: base.as_deref(),
                snippets: tools.snippets,
                origin: (left, area.y - top),
                selected,
                said: None,
                copied,
                pointer,
                out: Painted::default(),
            };
            brush.all(canvas);
            painted = brush.out;
        });
        self.painted = painted;

        // Wide blocks scroll sideways under their own bars.
        for block in &layout.horizontal {
            if layout.max_scroll(block.node) <= 0.0 {
                continue;
            }
            let r = Rect::new(left + block.rect.left, area.y - top + block.rect.top, block.rect.right - block.rect.left, block.rect.bottom - block.rect.top);
            if !canvas.visible(r) {
                continue;
            }
            let offset = self.state.horizontal.get(&block.node).copied().unwrap_or(0.0);
            let id = loog_ui::core::part(name, block.node.0 + 1);
            let mut next = offset;
            canvas.clip(area, |canvas| next = loog_ui::display::scroll_bar(canvas, ui, id, r, block.extent, offset, true));
            if next != offset {
                self.state.horizontal.insert(block.node, next);
            }
        }
        let next = loog_ui::display::scroll_bar(canvas, ui, name, area, layout.height, self.top, false);
        if next != self.top {
            (self.top, self.moved) = (next, true);
            canvas.animate();
        }
    }

    fn restore(&mut self, position: ReaderPosition) {
        // The start of a document is its very top, above the first block.
        if position.source_byte == 0 && position.block_fraction == 0.0 {
            self.top = 0.0;
            return;
        }
        if let Some((_, layout)) = &self.laid {
            let mut viewport = self.viewport();
            viewport.restore(layout, reader::ReadingAnchor { source: SourceByte(position.source_byte), fraction: position.block_fraction });
            self.top = viewport.top;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs(text: &str) -> Vec<Glyph> {
        text.char_indices().map(|(at, ch)| Glyph { at, ch, span: None, advance: 0.0, x0: 0.0, x1: 0.0 }).collect()
    }

    #[test]
    fn rows_break_between_words_and_wide_characters_but_not_before_closing_marks() {
        let found = glyphs("ab cd中文。x");
        let breaks: Vec<usize> = (1..found.len()).filter(|&at| may_break(&found, at)).collect();
        // Before "c", before "中", between "中" and "文", and after "。".
        assert_eq!(breaks, [3, 5, 6, 8]);
    }
}
