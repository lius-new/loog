//! What a pane shows instead of text: a picture, or a Markdown file laid out for
//! reading.

use crate::domain::notification_center::Severity;
use crate::features::localization::{tr, tr_with};
use super::card_text::Said;
use super::*;
use super::menus::MenuItem;
use crate::domain::media::{Background, Position};
use crate::features::markdown::model::{
    ContentFormat, MarkdownDocument, NodeId, NodeKind, ParseLimits, SyntaxOptions,
};
use crate::ui::kit::text_top;
use loog_render::{Fit, Image, ImageStyle};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

const MARGIN: f32 = 32.0;
const HEADING_BASE: f32 = 14.0;
const LINE: f32 = 22.0;
const HEADINGS: [f32; 6] = [26.0, 21.0, 17.0, 15.0, 14.0, 13.0];

struct Loaded {
    image: Image,
    width: f32,
    height: f32,
    /// How long the first frame of a GIF stays.
    lasts: Duration,
    animation: Option<Arc<[u8]>>,
}

type Picture = Result<Loaded, String>;

/// What the status bar says about a picture.
pub(super) struct PictureWords {
    pub(super) format: String,
    pub(super) size: (u32, u32),
    pub(super) bytes: u64,
    pub(super) fitted: bool,
    pub(super) zoom: f32,
}

/// Lays what is behind a picture, within `shown`.
fn lay_backdrop(canvas: &mut Canvas<'_>, r: Rect, shown: Rect, backdrop: Background) {
    const CELL: f32 = 8.0;
    let (light, dark) = (Color::rgb(0xffffff), Color::rgb(0x18181b));
    match backdrop {
        Background::Light => canvas.fill(r, light),
        Background::Dark => canvas.fill(r, dark),
        Background::Checkerboard => {
            canvas.fill(r, light);
            // Only the cells that can be seen are drawn.
            let first = |from: f32, seen: f32| ((seen - from) / CELL).floor().max(0.0) as usize;
            let last = |from: f32, size: f32, seen: f32| (size.min(seen - from) / CELL).ceil().max(0.0) as usize;
            for row in first(r.y, shown.y)..last(r.y, r.h, shown.y + shown.h) {
                for column in first(r.x, shown.x)..last(r.x, r.w, shown.x + shown.w) {
                    if (row + column) % 2 == 1 {
                        let (x, y) = (r.x + column as f32 * CELL, r.y + row as f32 * CELL);
                        let cell = Rect::new(x, y, CELL.min(r.x + r.w - x), CELL.min(r.y + r.h - y));
                        canvas.fill(cell, Color::rgb(0xd4d4d8));
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Preview {
    /// Markdown files shown as they read.
    reading: HashSet<FileId>,
    documents: HashMap<FileId, (u64, Rc<Result<MarkdownDocument, String>>)>,
    scroll: HashMap<FileId, f32>,
    /// The height of each document as it was last laid out.
    heights: HashMap<FileId, f32>,
    pictures: HashMap<PathBuf, (Option<SystemTime>, Rc<Picture>)>,
    /// The moving pictures on screen.
    playing: HashMap<PathBuf, Playing>,
    /// How each picture is looked at: its zoom, where it was moved to, and
    /// what lies behind it.
    positions: HashMap<FileId, Position>,
    /// The zoom each picture was drawn at last.
    shown: HashMap<FileId, f32>,
}

fn picture(path: &Path) -> Picture {
    let (decoded, _) = crate::infrastructure::image_filesystem::load(path)?;
    let frame = decoded.frames.first().ok_or(tr("Image has no frames"))?;
    Ok(Loaded {
        image: Image::encoded(frame.bytes.to_vec()),
        width: decoded.width as f32,
        height: decoded.height as f32,
        lasts: Duration::from_millis(frame.duration_ms),
        animation: decoded.animation.clone(),
    })
}

/// A GIF on screen: the frame shown and the decoder that readies the next,
/// which stops once this is dropped.
struct Playing {
    frames: Receiver<(Vec<u8>, u64)>,
    shown: Image,
    until: Instant,
    drawn: bool,
}

impl Playing {
    fn new(source: Arc<[u8]>, first: Image, lasts: Duration) -> Self {
        let (send, frames) = sync_channel(1);
        std::thread::spawn(move || {
            let Ok(mut stream) = crate::infrastructure::gif_stream::Stream::new(source) else { return };
            // The first frame is already on screen.
            let _ = stream.next_frame();
            while let Ok(frame) = stream.next_frame() {
                if send.send((frame.bytes.to_vec(), frame.duration_ms)).is_err() {
                    break;
                }
            }
        });
        Playing { frames, shown: first, until: Instant::now() + lasts, drawn: true }
    }

    /// The frame to show now.
    fn frame(&mut self) -> Image {
        self.drawn = true;
        let now = Instant::now();
        if now >= self.until {
            match self.frames.try_recv() {
                Ok((bytes, lasts)) => {
                    self.shown = Image::encoded(bytes);
                    self.until = now + Duration::from_millis(lasts);
                }
                Err(_) => self.until = now + Duration::from_millis(10),
            }
        }
        self.shown.clone()
    }
}

impl Preview {
    /// Call as a frame begins: a picture the last one did not show stops.
    pub(super) fn begin_frame(&mut self) {
        self.playing.retain(|_, playing| std::mem::take(&mut playing.drawn));
    }

    /// How long until a moving picture has another frame.
    pub(super) fn animation_due(&self) -> Option<Duration> {
        let now = Instant::now();
        self.playing.values().map(|p| p.until.saturating_duration_since(now)).min()
    }

    pub(super) fn animation_ready(&self) -> bool {
        self.animation_due().is_some_and(|wait| wait.is_zero())
    }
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
    /// Where it leads.
    url: Option<std::rc::Rc<str>>,
}

fn inline(document: &MarkdownDocument, node: NodeId, color: Color, out: &mut Vec<Run>) {
    let Some(found) = document.node(node) else { return };
    let first = out.len();
    let color = match &found.kind {
        NodeKind::Code => c().warning,
        NodeKind::Link { .. } | NodeKind::Image { .. } => c().accent,
        NodeKind::Strong => c().text_bright,
        NodeKind::Emphasis | NodeKind::Strikethrough => c().text_muted,
        _ => color,
    };
    let text = |out: &mut Vec<Run>, text: &str| {
        out.push(Run { text: text.to_owned(), color, broken: false, url: None })
    };
    match found.kind {
        NodeKind::SoftBreak => text(out, " "),
        NodeKind::HardBreak => out.push(Run { text: String::new(), color, broken: true, url: None }),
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
    if let NodeKind::Link { destination, .. } = &found.kind {
        let url: std::rc::Rc<str> = destination.as_str().into();
        out[first..].iter_mut().for_each(|run| run.url = Some(url.clone()));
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
    /// Where the words of a link were drawn, and where they lead.
    links: Vec<(Rect, String)>,
    /// A card over the code is set closer, its code in quiet wells.
    card: bool,
    /// Where the words are noted, for them to be selected.
    said: Option<&'a mut Said>,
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
                if let Some(said) = self.said.as_deref_mut() {
                    said.line();
                }
            }
            for piece in pieces(&run.text) {
                let wide = self.canvas.text_width(size, piece);
                if x + wide > left + width && x > left {
                    x = left;
                    self.y += height;
                }
                let row = Rect::new(x, self.y, wide, height);
                let shown = self.canvas.visible(row);
                if shown {
                    self.canvas.text(x, text_top(row, size), size, run.color, piece);
                }
                if let Some(said) = self.said.as_deref_mut() {
                    let canvas = &mut *self.canvas;
                    let mut measure = |start: &str| canvas.text_width(size, start);
                    said.push(row, piece, shown.then_some(&mut measure as &mut dyn FnMut(&str) -> f32));
                }
                if let Some(url) = &run.url {
                    self.links.push((row, url.to_string()));
                }
                x += wide;
            }
        }
        self.y += height;
        if let Some(said) = self.said.as_deref_mut() {
            said.line();
        }
    }

    fn runs(&self, node: NodeId, color: Color) -> Vec<Run> {
        let mut runs = Vec::new();
        for child in self.document.children(node) {
            let first = runs.len();
            inline(self.document, child, color, &mut runs);
            // Inline code in a card is tinted like a value in the lists.
            if self.card && self.document.node(child).is_some_and(|found| matches!(found.kind, NodeKind::Code)) {
                for run in &mut runs[first..] {
                    run.color = Color::rgb(0xa78bfa);
                }
            }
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
            NodeKind::Heading { .. } if self.card => {
                // Headings stay the size of the words, with a little air above.
                self.y += 4.0;
                let runs = self.runs(node, c().text_muted);
                self.canvas.font(loog_render::Font::SANS_BOLD, |canvas| {
                    let mut page = Page { canvas, document: self.document, code: &mut *self.code, y: self.y, body: self.body, leading: self.leading, links: Vec::new(), card: true, said: self.said.as_deref_mut() };
                    page.flow(&runs, left, width, page.body);
                    self.y = page.y + 6.0;
                });
            }
            NodeKind::Heading { level } => {
                let level = (*level).clamp(1, 6);
                self.y += 8.0;
                let runs = self.runs(node, c().text_bright);
                self.flow(&runs, left, width, HEADINGS[usize::from(level) - 1] * self.body / HEADING_BASE);
                if level <= 2 {
                    loog_ui::display::rule(self.canvas, Rect::new(left, self.y + 2.0, width, 1.0), c().border);
                    self.y += 6.0;
                }
                self.y += 6.0;
            }
            NodeKind::Paragraph => {
                let runs = self.runs(node, color);
                self.flow(&runs, left, width, self.body);
                self.y += if self.card { 8.0 } else { 10.0 };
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
                    loog_ui::display::rule(self.canvas, Rect::new(left, bottom, width, 1.0), c().border);
                }
                self.y += 12.0;
            }
            NodeKind::ThematicBreak if self.card => {
                loog_ui::display::rule(self.canvas, Rect::new(left, self.y + 2.0, width, 1.0), c().border);
                self.y += 13.0;
            }
            NodeKind::ThematicBreak => {
                loog_ui::display::rule(self.canvas, Rect::new(left, self.y + 6.0, width, 1.0), c().border);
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
        // Where the symbol lives, above its signature, is said quietly with no well.
        let mut top = document.children(NodeId(0));
        let path = self.card
            && top.next() == Some(node)
            && top.next().and_then(|next| document.node(next)).is_some_and(|next| matches!(next.kind, NodeKind::CodeBlock { .. }))
            && super::hover::is_container(text);
        if path {
            let height = self.leading;
            self.canvas.text_fit(left, text_top(Rect::new(left, self.y, width, height), self.body), width, self.body, c().text_faint, text);
            if let Some(said) = self.said.as_deref_mut() {
                let (canvas, size) = (&mut *self.canvas, self.body);
                let shown = canvas.visible(Rect::new(left, self.y, width, height));
                let mut measure = |start: &str| canvas.text_width(size, start);
                said.push(Rect::new(left, self.y, width, height), text, shown.then_some(&mut measure as &mut dyn FnMut(&str) -> f32));
                said.line();
            }
            self.y += height + 8.0;
            return;
        }
        let line = if self.card { self.leading.max(self.code.font_size + 6.0) } else { self.code.line_height };
        let (pad, pad_y, gap) = if self.card { (8.0, 6.0, 8.0) } else { (12.0, 8.0, 12.0) };
        let height = text.split('\n').count() as f32 * line + pad_y * 2.0;
        let area = Rect::new(left, self.y, width, height);
        if self.card {
            self.canvas.outline(area, 6.0, 1.0, c().bg, c().border);
        } else {
            self.canvas.round(area, 6.0, c().surface);
        }
        let (code, top) = (&mut *self.code, self.y);
        let mut said = self.said.as_deref_mut();
        self.canvas.clip(area.inset(1.0), |canvas| {
            for (index, row) in text.split('\n').enumerate() {
                let y = top + pad_y + index as f32 * line;
                let shown = canvas.visible(Rect::new(left, y, width, line));
                if shown {
                    let shaped = code.shape(row);
                    let baseline = y + line * 0.5 + code.font_size * 0.36;
                    canvas.line_glyphs(left + pad, baseline, &shaped, c().text);
                }
                if let Some(said) = said.as_deref_mut() {
                    let mut measure = |start: &str| code.shape(row).x_of(start.len()) / code.scale;
                    said.push(Rect::new(left + pad, y, width - pad * 2.0, line), row, shown.then_some(&mut measure as &mut dyn FnMut(&str) -> f32));
                    said.line();
                }
            }
        });
        self.y += height + gap;
    }
}

/// How a reading view sets its running text.
#[derive(Clone, Copy)]
pub(super) struct Type {
    pub(super) body: f32,
    pub(super) leading: f32,
    /// Set for a card over the code.
    pub(super) card: bool,
}

/// Lays `document` out from `top` over `width` and returns its height.
pub(super) fn draw_markdown(
    canvas: &mut Canvas<'_>,
    code: &mut Code,
    document: &MarkdownDocument,
    at: (f32, f32, f32),
    set: Type,
) -> f32 {
    draw_linked(canvas, code, document, at, set, None).0
}

/// As [`draw_markdown`], also saying where the links are.
pub(super) fn draw_linked(
    canvas: &mut Canvas<'_>,
    code: &mut Code,
    document: &MarkdownDocument,
    (left, top, width): (f32, f32, f32),
    set: Type,
    said: Option<&mut Said>,
) -> (f32, Vec<(Rect, String)>) {
    let mut page = Page { canvas, document, code, y: top, body: set.body, leading: set.leading, links: Vec::new(), card: set.card, said };
    page.blocks(NodeId(0), left, width, c().text);
    (page.y - top, page.links)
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
            self.tell(Severity::Info, tr("Only Markdown files can be previewed"));
            return;
        }
        if !self.preview.reading.remove(&file) {
            self.preview.reading.insert(file);
        }
    }

    /// The picture in front, if the active pane shows one: the file, what its
    /// format is called, its size in pixels, its size in bytes and its zoom.
    pub(super) fn picture_in_front(&self) -> Option<PictureWords> {
        let file = self.workspace.pane_document(self.workspace.active_pane())?;
        let path = self.workspace.core.documents.get(&file)?.meta.local_path()?;
        let (_, found) = self.preview.pictures.get(path)?;
        let Loaded { width, height, .. } = found.as_ref().as_ref().ok()?;
        let extension = path.extension()?.to_string_lossy().to_uppercase();
        let format = if extension == "JPG" { "JPEG".to_owned() } else { extension };
        let bytes = std::fs::metadata(path).map(|data| data.len()).unwrap_or(0);
        Some(PictureWords {
            format,
            size: (*width as u32, *height as u32),
            bytes,
            fitted: self.preview.positions.get(&file).is_none_or(|at| at.scale.is_none()),
            zoom: self.preview.shown.get(&file).copied().unwrap_or(1.0),
        })
    }

    pub(super) fn zoom_picture(&mut self, file: FileId, scale: Option<f32>) {
        let at = self.preview.positions.entry(file).or_default();
        (at.scale, at.x, at.y) = (scale, 0.0, 0.0);
    }

    pub(super) fn picture_backdrop(&mut self, file: FileId, backdrop: Background) {
        self.preview.positions.entry(file).or_default().background = backdrop;
    }

    pub(super) fn zoom_rows(&self) -> Vec<MenuItem> {
        let Some(file) = self.workspace.pane_document(self.workspace.active_pane()) else { return Vec::new() };
        let now = self.preview.positions.get(&file).and_then(|at| at.scale);
        std::iter::once((tr("Fit to Window").to_owned(), None))
            .chain([0.25, 0.5, 1.0, 2.0, 4.0].map(|scale: f32| (format!("{}%", (scale * 100.0) as u32), Some(scale))))
            .map(|(label, scale)| MenuItem::new(label, Command::Zoom(file, scale)).checked(scale == now))
            .collect()
    }

    pub(super) fn backdrop_rows(&self) -> Vec<MenuItem> {
        let Some(file) = self.workspace.pane_document(self.workspace.active_pane()) else { return Vec::new() };
        let now = self.preview.positions.get(&file).map(|at| at.background).unwrap_or_default();
        [(tr("Checkerboard"), Background::Checkerboard), (tr("Light"), Background::Light), (tr("Dark"), Background::Dark)]
            .into_iter()
            .map(|(label, backdrop)| MenuItem::new(label, Command::Backdrop(file, backdrop)).checked(backdrop == now))
            .collect()
    }

    pub(super) fn preview_wheel(&mut self, pane: PaneId, down: f32) -> bool {
        let Some(file) = self.workspace.pane_document(pane) else { return false };
        // A picture larger than its pane moves under the wheel.
        if self.picture_in_front().is_some() {
            let at = self.preview.positions.entry(file).or_default();
            at.y -= down * LINE * 3.0;
            return true;
        }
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
                let mut page = Page { canvas, document, code, y: start, body, leading, links: Vec::new(), card: false, said: None };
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
                self.preview.playing.remove(&path);
                self.preview.pictures.insert(path.clone(), (modified, found.clone()));
                found
            }
        };
        match found.as_ref() {
            Ok(Loaded { image, width, height, lasts, animation }) => {
                let image = match animation {
                    Some(source) => self
                        .preview
                        .playing
                        .entry(path)
                        .or_insert_with(|| Playing::new(source.clone(), image.clone(), *lasts))
                        .frame(),
                    None => image.clone(),
                };
                let file = self.workspace.pane_document(pane);
                let mut at = file.and_then(|file| self.preview.positions.get(&file).copied()).unwrap_or_default();
                // Shown at its own size, or smaller to fit.
                let scale = canvas.scale();
                let (width, height) = (width / scale, height / scale);
                let fit = ((area.w - 32.0) / width).min((area.h - 32.0) / height).min(1.0);
                let zoom = at.scale.unwrap_or(fit).max(0.0);
                let (w, h) = (width * zoom, height * zoom);
                // Moved no further than to see each side, with some room past it.
                let reach = |size: f32, room: f32| ((size - room) / 2.0 + 24.0).max(0.0);
                let (across, down) = (reach(w, area.w), reach(h, area.h));
                at.x = if w > area.w { at.x.clamp(-across, across) } else { 0.0 };
                at.y = if h > area.h { at.y.clamp(-down, down) } else { 0.0 };
                if let Some(file) = file {
                    self.preview.shown.insert(file, zoom);
                    if let Some(kept) = self.preview.positions.get_mut(&file) {
                        (kept.x, kept.y) = (at.x, at.y);
                    }
                }
                let r = Rect::new(area.x + (area.w - w) * 0.5 + at.x, area.y + (area.h - h) * 0.5 + at.y, w, h);
                let style = ImageStyle { fit: Fit::Contain, radius: 0.0, tint: Color::WHITE };
                canvas.clip(area, |canvas| {
                    lay_backdrop(canvas, r, area, at.background);
                    canvas.image(r, &image, style);
                });
            }
            Err(problem) => {
                canvas.text(area.x + 24.0, area.y + 24.0, UI_SIZE, c().text_muted, problem);
            }
        }
    }
}
