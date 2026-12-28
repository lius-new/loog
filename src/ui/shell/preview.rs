//! What a pane shows instead of text: a picture, or a Markdown file laid out for
//! reading.

use crate::features::localization::{tr, tr_with};
use super::*;
use crate::features::markdown::model::{
    ContentFormat, MarkdownDocument, NodeId, NodeKind, ParseLimits, SyntaxOptions,
};
use crate::ui::kit::text_top;
use loog_render::{Fit, Image, ImageStyle};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

const MARGIN: f32 = 32.0;
const HEADING_BASE: f32 = 14.0;
const LINE: f32 = 22.0;
const HEADINGS: [f32; 6] = [26.0, 21.0, 17.0, 15.0, 14.0, 13.0];

type Picture = Result<(Image, f32, f32), String>;

#[derive(Default)]
pub(crate) struct Preview {
    /// Markdown files shown as they read.
    reading: HashSet<FileId>,
    documents: HashMap<FileId, (u64, Rc<Result<MarkdownDocument, String>>)>,
    scroll: HashMap<FileId, f32>,
    /// The height of each document as it was last laid out.
    heights: HashMap<FileId, f32>,
    pictures: HashMap<PathBuf, (Option<SystemTime>, Rc<Picture>)>,
}

fn picture(path: &Path) -> Picture {
    let (decoded, _) = crate::infrastructure::image_filesystem::load(path)?;
    let frame = decoded.frames.first().ok_or(tr("Image has no frames"))?;
    Ok((
        Image::encoded(frame.bytes.to_vec()),
        decoded.width as f32,
        decoded.height as f32,
    ))
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// A stretch of text in one color.
struct Run {
    text: String,
    color: Color,
    /// A line break comes before it.
    broken: bool,
}

fn inline(document: &MarkdownDocument, node: NodeId, color: Color, out: &mut Vec<Run>) {
    let Some(found) = document.node(node) else { return };
    let color = match &found.kind {
        NodeKind::Code => c().warning,
        NodeKind::Link { .. } | NodeKind::Image { .. } => c().accent,
        NodeKind::Strong => c().text_bright,
        NodeKind::Emphasis | NodeKind::Strikethrough => c().text_muted,
        _ => color,
    };
    let text = |out: &mut Vec<Run>, text: &str| {
        out.push(Run { text: text.to_owned(), color, broken: false })
    };
    match found.kind {
        NodeKind::SoftBreak => text(out, " "),
        NodeKind::HardBreak => out.push(Run { text: String::new(), color, broken: true }),
        _ if found.first_child.is_none() => {
            if let Some(shown) = document.text(found.display.clone()) {
                text(out, shown);
            }
        }
        _ => {
            for child in document.children(node) {
                inline(document, child, color, out);
            }
        }
    }
}

/// The pieces a line may break between: words with the space after them, and
/// each character of text written without spaces.
fn pieces(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        let wide = c >= '\u{2e80}';
        if wide && at > start {
            out.push(&text[start..at]);
            start = at;
        }
        if wide || c == ' ' {
            out.push(&text[start..at + c.len_utf8()]);
            start = at + c.len_utf8();
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

struct Page<'a, 'b> {
    canvas: &'a mut Canvas<'b>,
    document: &'a MarkdownDocument,
    code: &'a mut Code,
    y: f32,
    /// The size of running text and the height of its lines.
    body: f32,
    leading: f32,
}

impl Page<'_, '_> {
    /// Lays the runs out from `left` over `width`, moving `y` past them.
    fn flow(&mut self, runs: &[Run], left: f32, width: f32, size: f32) {
        let height = (size * self.leading / self.body).round();
        let mut x = left;
        for run in runs {
            if run.broken {
                x = left;
                self.y += height;
            }
            for piece in pieces(&run.text) {
                let wide = self.canvas.text_width(size, piece);
                if x + wide > left + width && x > left {
                    x = left;
                    self.y += height;
                }
                let row = Rect::new(x, self.y, wide, height);
                if self.canvas.visible(row) {
                    self.canvas.text(x, text_top(row, size), size, run.color, piece);
                }
                x += wide;
            }
        }
        self.y += height;
    }

    fn runs(&self, node: NodeId, color: Color) -> Vec<Run> {
        let mut runs = Vec::new();
        for child in self.document.children(node) {
            inline(self.document, child, color, &mut runs);
        }
        runs
    }

    fn blocks(&mut self, node: NodeId, left: f32, width: f32, color: Color) {
        let children: Vec<NodeId> = self.document.children(node).collect();
        let mut loose = Vec::new();
        for child in children {
            let Some(found) = self.document.node(child) else { continue };
            // A tight list item holds its text without a paragraph around it.
            if !found.kind.is_block() {
                inline(self.document, child, color, &mut loose);
                continue;
            }
            if !loose.is_empty() {
                self.flow(&std::mem::take(&mut loose), left, width, self.body);
            }
            self.block(child, left, width, color);
        }
        if !loose.is_empty() {
            self.flow(&loose, left, width, self.body);
        }
    }

    fn block(&mut self, node: NodeId, left: f32, width: f32, color: Color) {
        let document = self.document;
        let Some(found) = document.node(node) else { return };
        match &found.kind {
            NodeKind::Heading { level } => {
                let level = (*level).clamp(1, 6);
                self.y += 8.0;
                let runs = self.runs(node, c().text_bright);
                self.flow(&runs, left, width, HEADINGS[usize::from(level) - 1] * self.body / HEADING_BASE);
                if level <= 2 {
                    self.canvas.fill(Rect::new(left, self.y + 2.0, width, 1.0), c().border);
                    self.y += 6.0;
                }
                self.y += 6.0;
            }
            NodeKind::Paragraph => {
                let runs = self.runs(node, color);
                self.flow(&runs, left, width, self.body);
                self.y += 10.0;
            }
            NodeKind::Quote => {
                let top = self.y;
                self.blocks(node, left + 16.0, width - 16.0, c().text_muted);
                self.canvas.fill(Rect::new(left, top, 3.0, (self.y - top - 10.0).max(0.0)), c().border);
            }
            NodeKind::CodeBlock { .. } => self.code_block(node, left, width),
            NodeKind::List { start } => {
                let start = *start;
                for (index, item) in document.children(node).enumerate() {
                    let task = match document.node(item).map(|n| &n.kind) {
                        Some(NodeKind::ListItem { task, .. }) => *task,
                        _ => None,
                    };
                    let mark = match (task, start) {
                        (Some(true), _) => "☑".to_owned(),
                        (Some(false), _) => "☐".to_owned(),
                        (None, Some(first)) => format!("{}.", first + index as u64),
                        (None, None) => "•".to_owned(),
                    };
                    let row = Rect::new(left, self.y, 24.0, LINE);
                    self.canvas.text(left + 4.0, text_top(row, self.body), self.body, c().text_dim, &mark);
                    let before = self.y;
                    self.blocks(item, left + 24.0, width - 24.0, color);
                    self.y = self.y.max(before + LINE);
                }
                self.y += 8.0;
            }
            NodeKind::Table { columns } => {
                let each = width / columns.len().max(1) as f32;
                for row in document.children(node) {
                    let header =
                        matches!(document.node(row).map(|n| &n.kind), Some(NodeKind::TableRow { header: true }));
                    let top = self.y;
                    let mut bottom = top + LINE;
                    for (index, cell) in document.children(row).enumerate() {
                        self.y = top + 4.0;
                        let runs = self.runs(cell, if header { c().text_bright } else { color });
                        self.flow(&runs, left + index as f32 * each + 8.0, each - 16.0, self.body);
                        bottom = bottom.max(self.y + 4.0);
                    }
                    self.y = bottom;
                    self.canvas.fill(Rect::new(left, bottom, width, 1.0), c().border);
                }
                self.y += 12.0;
            }
            NodeKind::ThematicBreak => {
                self.canvas.fill(Rect::new(left, self.y + 6.0, width, 1.0), c().border);
                self.y += 18.0;
            }
            // Raw HTML is shown as it is written.
            NodeKind::Html { .. } => {
                let runs = self.runs(node, c().text_faint);
                self.flow(&runs, left, width, self.body);
            }
            _ => self.blocks(node, left, width, color),
        }
    }

    fn code_block(&mut self, node: NodeId, left: f32, width: f32) {
        let document = self.document;
        let mut text = String::new();
        let mut runs = Vec::new();
        for child in document.children(node) {
            inline(document, child, c().text, &mut runs);
        }
        for run in runs {
            text.push_str(&run.text);
            if run.broken {
                text.push('\n');
            }
        }
        if text.is_empty() {
            if let Some(found) = document.node(node) {
                text = document.text(found.display.clone()).unwrap_or_default().to_owned();
            }
        }
        let text = text.trim_end_matches('\n');
        let line = self.code.line_height;
        let height = text.split('\n').count() as f32 * line + 16.0;
        let area = Rect::new(left, self.y, width, height);
        self.canvas.round(area, 6.0, c().surface);
        let (code, top) = (&mut *self.code, self.y);
        self.canvas.clip(area, |canvas| {
            for (index, row) in text.split('\n').enumerate() {
                let y = top + 8.0 + index as f32 * line;
                if canvas.visible(Rect::new(left, y, width, line)) {
                    let shaped = code.shape(row);
                    let baseline = y + line * 0.5 + code.font_size * 0.36;
                    canvas.line_glyphs(left + 12.0, baseline, &shaped, c().text);
                }
            }
        });
        self.y += height + 12.0;
    }
}

/// How a reading view sets its running text.
#[derive(Clone, Copy)]
pub(super) struct Type {
    pub(super) body: f32,
    pub(super) leading: f32,
}

/// Lays `document` out from `top` over `width` and returns its height.
pub(super) fn draw_markdown(
    canvas: &mut Canvas<'_>,
    code: &mut Code,
    document: &MarkdownDocument,
    (left, top, width): (f32, f32, f32),
    set: Type,
) -> f32 {
    let mut page = Page { canvas, document, code, y: top, body: set.body, leading: set.leading };
    page.blocks(NodeId(0), left, width, c().text);
    page.y - top
}

pub(super) fn parse_markdown(text: Arc<String>, format: ContentFormat) -> Result<MarkdownDocument, String> {
    crate::features::markdown::parser::parse_document(
        text,
        format,
        SyntaxOptions::default(),
        ParseLimits::default(),
        || false,
    )
    .map_err(|failure| format!("{:?}", failure.reason))
}

impl Shell {
    /// Whether the active pane shows something that is not typed into.
    pub(super) fn reading(&self) -> bool {
        self.workspace
            .pane_document(self.workspace.active_pane())
            .is_some_and(|file| self.preview.reading.contains(&file))
    }

    pub(super) fn toggle_reading(&mut self) {
        let Some(file) = self.workspace.pane_document(self.workspace.active_pane()) else { return };
        if !self.workspace.active_path().is_some_and(is_markdown) {
            self.message = Some(tr("Only Markdown files can be previewed").into());
            return;
        }
        if !self.preview.reading.remove(&file) {
            self.preview.reading.insert(file);
        }
    }

    pub(super) fn preview_wheel(&mut self, pane: PaneId, down: f32) -> bool {
        let Some(file) = self.workspace.pane_document(pane) else { return false };
        let Some(area) = self.pane_area_of(pane) else { return false };
        let most = (self.preview.heights.get(&file).copied().unwrap_or(0.0) - area.h).max(0.0);
        let scroll = self.preview.scroll.entry(file).or_default();
        let next = (*scroll + down * LINE * 3.0).clamp(0.0, most);
        std::mem::replace(scroll, next) != next
    }

    /// Draws the pane's picture or reading view; false when it shows its text.
    pub(super) fn draw_preview(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) -> bool {
        let Some(file) = self.workspace.pane_document(pane) else { return false };
        let Some(document) = self.workspace.core.documents.get(&file) else { return false };
        let path = document.meta.local_path().map(Path::to_path_buf);
        if let Some(path) = path.filter(|p| crate::domain::media::is_raster(p)) {
            self.draw_picture(canvas, pane, area, path);
            return true;
        }
        if !self.preview.reading.contains(&file) {
            return false;
        }
        let version = document.buffer.version();
        let parsed = match self.preview.documents.get(&file) {
            Some((of, parsed)) if *of == version => parsed.clone(),
            _ => {
                let parsed = Rc::new(
                    crate::features::markdown::parser::parse_document(
                        document.buffer.text_snapshot(),
                        ContentFormat::Markdown,
                        SyntaxOptions::default(),
                        ParseLimits::default(),
                        || false,
                    )
                    .map_err(|failure| format!("{:?}", failure.reason)),
                );
                self.preview.documents.insert(file, (version, parsed.clone()));
                parsed
            }
        };
        self.hits.push(area, Hit::Preview(pane));
        let width = (area.w - MARGIN * 2.0).clamp(1.0, f32::from(self.settings.markdown.max_width));
        let left = area.x + (area.w - width) * 0.5;
        let scroll = self.preview.scroll.get(&file).copied().unwrap_or(0.0);
        let markdown = self.settings.markdown;
        let (body, leading) = (f32::from(markdown.font_size), f32::from(markdown.line_height));
        let code = &mut self.code;
        let mut height = 0.0;
        canvas.clip(area, |canvas| match parsed.as_ref() {
            Ok(document) => {
                let start = area.y + MARGIN * 0.5 - scroll;
                let mut page = Page { canvas, document, code, y: start, body, leading };
                page.blocks(NodeId(0), left, width, c().text);
                height = page.y - start + MARGIN;
            }
            Err(problem) => {
                canvas.text(left, area.y + 24.0, UI_SIZE, c().text_muted, &tr_with("Cannot preview: {problem}", &[("problem", &problem.to_string())]));
            }
        });
        self.preview.heights.insert(file, height);
        let next = self.controls.bar(canvas, &format!("bar preview {pane:?}"), area, height, scroll);
        if next != scroll {
            self.preview.scroll.insert(file, next);
        }
        true
    }

    fn draw_picture(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect, path: PathBuf) {
        self.hits.push(area, Hit::Preview(pane));
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let found = match self.preview.pictures.get(&path) {
            Some((of, found)) if *of == modified => found.clone(),
            _ => {
                let found = Rc::new(picture(&path));
                self.preview.pictures.insert(path, (modified, found.clone()));
                found
            }
        };
        match found.as_ref() {
            Ok((image, width, height)) => {
                // Shown at its own size, or smaller to fit.
                let scale = canvas.scale();
                let (width, height) = (width / scale, height / scale);
                let shrink = ((area.w - 32.0) / width).min((area.h - 56.0) / height).min(1.0);
                let (w, h) = (width * shrink.max(0.0), height * shrink.max(0.0));
                let r = Rect::new(area.x + (area.w - w) * 0.5, area.y + (area.h - h - 24.0) * 0.5, w, h);
                let style = ImageStyle { fit: Fit::Contain, radius: 0.0, tint: Color::WHITE };
                canvas.image(r, image, style);
                let note = format!("{} × {}", (width * scale) as u32, (height * scale) as u32);
                let wide = canvas.text_width(12.0, &note);
                canvas.text(area.x + (area.w - wide) * 0.5, r.y + r.h + 8.0, 12.0, c().text_dim, &note);
            }
            Err(problem) => {
                canvas.text(area.x + 24.0, area.y + 24.0, UI_SIZE, c().text_muted, problem);
            }
        }
    }
}
