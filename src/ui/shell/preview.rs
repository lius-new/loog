//! What a pane shows instead of text: a picture, or a Markdown file laid out for
//! reading. Also where a read document takes its presses, keys and links.

use crate::domain::notification_center::Severity;
use crate::features::localization::{tr, tr_with};
use super::card_text::Said;
use super::reading::{self, Reading};
use super::*;
use super::menus::MenuItem;
use crate::domain::media::{Background, Position};
use crate::domain::view::Presentation;
use crate::features::markdown::model::{ContentFormat, MarkdownDocument, NodeId, ParseLimits, SyntaxOptions};
use crate::features::markdown::reader::Move;
use crate::features::markdown::resources::{resolve, Address};
use crate::features::settings::markdown::MarkdownSettings;
use crate::features::syntax::SnippetHighlighter;
use crate::domain::pane_layout::Direction;
use loog_render::{Fit, Image, ImageStyle, Key, Modifiers};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

/// How far a notch of the wheel moves a picture.
const NOTCH: f32 = 66.0;

/// Where a document is read.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Place {
    View(ViewId),
    /// The page of an extension.
    Readme,
}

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
    /// What is read, with its selection and where it is scrolled to.
    pub(super) readings: HashMap<Place, Reading>,
    /// The source's scroll and the preview's place as they were last paired.
    synced: HashMap<ViewId, (f32, usize)>,
    /// The extension and tab the readme on screen is of.
    pub(super) readme_of: Option<String>,
    /// The images documents name, and the colours of their code.
    pub(super) images: reading::Pictures,
    snippets: Option<SnippetHighlighter>,
    pictures: HashMap<PathBuf, (Option<SystemTime>, Rc<Picture>)>,
    /// The moving pictures on screen.
    playing: HashMap<PathBuf, Playing>,
    /// How each picture is looked at: its zoom, where it was moved to, and
    /// what lies behind it.
    positions: HashMap<FileId, Position>,
    /// The zoom each picture was drawn at last.
    shown: HashMap<FileId, f32>,
}

impl Preview {
    /// What drawing a document needs beside the canvas.
    pub(super) fn tools<'a>(snippets: &'a mut Option<SnippetHighlighter>, images: &'a mut reading::Pictures, waker: Option<loog_render::Waker>) -> reading::Tools<'a> {
        let snippets = snippets.get_or_insert_with(|| SnippetHighlighter::new(crate::infrastructure::language_packs::resources()));
        reading::Tools { snippets, pictures: images, waker }
    }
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
    /// Draws `document` compactly for a card over the code.
    pub(super) fn card_markdown(
        &mut self,
        canvas: &mut Canvas<'_>,
        document: &Rc<MarkdownDocument>,
        at: (f32, f32, f32),
        set: reading::Setting,
        said: Option<&mut Said>,
    ) -> (f32, reading::Painted, Vec<(NodeId, Rect, f32)>) {
        let tools = Preview::tools(&mut self.preview.snippets, &mut self.preview.images, self.waker.clone());
        let horizontal = self.language.info.as_ref().map(|info| info.across.clone()).unwrap_or_default();
        let base = self.workspace.active_path().map(Path::to_path_buf);
        reading::draw_card(canvas, tools, document, base.as_deref(), at, set, &horizontal, said)
    }

    /// The view in front of `pane` when it shows its document as it reads.
    pub(super) fn reading_view(&self, pane: PaneId) -> Option<ViewId> {
        let view = self.workspace.view(self.workspace.pane(pane)?.active()?)?;
        (view.presentation == Presentation::Markdown).then_some(view.id)
    }

    /// Whether the active pane shows something that is not typed into.
    pub(super) fn reading(&self) -> bool {
        self.reading_view(self.workspace.active_pane()).is_some()
    }

    fn previewable(&self, view: ViewId) -> bool {
        self.workspace.view_meta(view).is_some_and(|meta| crate::features::markdown::is_markdown_path(meta.language_hint()))
            && self.workspace.view_document(view).is_some()
    }

    /// The active view, when it can be previewed; says why when not.
    fn view_to_preview(&mut self) -> Option<ViewId> {
        let view = self.workspace.active()?;
        if !self.previewable(view) {
            self.tell(Severity::Info, tr("Only Markdown files can be previewed"));
            return None;
        }
        Some(view)
    }

    /// Switches the tab in front between its text and its preview.
    pub(super) fn toggle_reading(&mut self) {
        let Some(view) = self.view_to_preview() else { return };
        let next = if self.reading() { Presentation::Source } else { Presentation::Markdown };
        self.workspace.core.set_presentation(view, next);
    }

    /// Opens the preview beside its source, or goes to the one already there.
    pub(super) fn preview_to_side(&mut self) {
        let Some(mut source) = self.view_to_preview() else { return };
        if self.reading() {
            let paired = self.workspace.view(source).and_then(|view| view.associated_source);
            if paired.and_then(|id| self.workspace.view(id)).is_some_and(|view| view.accepts_text()) {
                return;
            }
            self.open_source();
            let Some(active) = self.workspace.active() else { return };
            source = active;
        }
        let existing = self
            .workspace
            .views
            .values()
            .find(|view| view.associated_source == Some(source) && view.presentation == Presentation::Markdown)
            .map(|view| view.id);
        if let Some(existing) = existing {
            if let Some(pane) = self.workspace.pane_of(existing) {
                self.workspace.core.activate(pane, existing);
                return;
            }
        }
        let pane = self.workspace.active_pane();
        let Some(new) = self.workspace.core.split_empty(pane, Direction::Right) else { return };
        if !self.workspace.core.copy_item(pane, source, new, 0) {
            return;
        }
        let Some(view) = self.workspace.active() else { return };
        self.workspace.core.set_presentation(view, Presentation::Markdown);
        if let Some(view) = self.workspace.core.views.get_mut(&view) {
            view.associated_source = Some(source);
        }
    }

    /// Goes back to the text a preview is of: the editor it was opened beside,
    /// or else this tab as text.
    pub(super) fn open_source(&mut self) {
        let Some(current) = self.workspace.active() else { return };
        let Some(document) = self.workspace.view_document(current) else { return };
        let writes = |view: &&crate::domain::view::DocumentView| view.document() == Some(document) && view.accepts_text();
        let paired = self
            .workspace
            .view(current)
            .and_then(|view| view.associated_source)
            .filter(|id| self.workspace.view(*id).as_ref().is_some_and(writes));
        let source = paired.or_else(|| self.workspace.views.values().find(writes).map(|view| view.id)).unwrap_or(current);
        self.workspace.core.set_presentation(source, Presentation::Source);
        if let Some(pane) = self.workspace.pane_of(source) {
            self.workspace.core.activate(pane, source);
        }
    }

    /// The document that has the keys, when it is one being read. An
    /// extension's page has them once it was pressed on, until its search box
    /// is again.
    fn keyed_place(&self) -> Option<Place> {
        if self.focus != Focus::Text {
            return None;
        }
        if let Some(view) = self.reading_view(self.workspace.active_pane()) {
            return Some(Place::View(view));
        }
        let page = self.page_focus() == Some(crate::app::workspace::AppPage::Extensions);
        (page && self.preview.readings.get(&Place::Readme).is_some_and(Reading::has_caret)).then_some(Place::Readme)
    }

    fn keyed_reading(&mut self) -> Option<&mut Reading> {
        let place = self.keyed_place()?;
        self.preview.readings.get_mut(&place)
    }

    pub(super) fn select_reading(&mut self) {
        if let Some(reading) = self.keyed_reading() {
            reading.select_all();
        }
    }

    /// The text selected in the document that has the keys.
    pub(super) fn reading_selection(&mut self) -> Option<String> {
        self.keyed_reading()?.selection()
    }

    /// The keys of a document being read; false leaves the key to the keymap.
    pub(super) fn reading_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let shift = mods.shift;
        let Some(place) = self.keyed_place() else { return false };
        let Some(reading) = self.preview.readings.get_mut(&place) else { return false };
        if key == Key::Enter && !mods.command() {
            if let Some(open) = reading.open_focused().open {
                self.follow_document_link(place, &open);
            }
            return true;
        }
        let direction = match key {
            Key::Left => Some(Move::Left),
            Key::Right => Some(Move::Right),
            Key::Up => Some(Move::Up),
            Key::Down => Some(Move::Down),
            Key::Home => Some(Move::Start),
            Key::End => Some(Move::End),
            _ => None,
        };
        match key {
            Key::Char('A') if mods.ctrl => reading.select_all(),
            _ if mods.command() || mods.alt => return false,
            Key::Tab => reading.next_link(shift),
            Key::Escape => return reading.clear(),
            Key::PageDown => reading.page(true),
            Key::PageUp => reading.page(false),
            _ => match direction {
                Some(direction) => reading.step(direction, shift),
                // Nothing is typed into what is read.
                // An extension's search box still takes what edits it.
                None => return place != Place::Readme && matches!(key, Key::Backspace | Key::Delete | Key::Space),
            },
        }
        true
    }

    pub(super) fn press_reading(&mut self, place: Place, x: f32, y: f32, extend: bool) {
        self.focus = Focus::Text;
        if let Some(reading) = self.preview.readings.get_mut(&place) {
            reading.press(x, y, extend);
            self.drag = Some(Drag::Reading(place));
        }
    }

    pub(super) fn drag_reading(&mut self, place: Place, x: f32, y: f32) {
        if let Some(reading) = self.preview.readings.get_mut(&place) {
            reading.drag(x, y);
        }
    }

    pub(super) fn release_reading(&mut self, place: Place, x: f32, y: f32) {
        let Some(reading) = self.preview.readings.get_mut(&place) else { return };
        if let Some(open) = reading.release(x, y).open {
            self.follow_document_link(place, &open);
        }
    }

    pub(super) fn copy_code(&mut self, place: Place, node: NodeId) {
        if let Some(text) = self.preview.readings.get_mut(&place).and_then(|reading| reading.copy_code(node).copy) {
            self.copied = Some(text);
        }
    }

    /// Goes where a link of a read document leads.
    fn follow_document_link(&mut self, place: Place, destination: &str) {
        let base = self.preview.readings.get(&place).and_then(|reading| reading.base.clone());
        match resolve(base.as_deref(), destination) {
            Some(Address::Web(url)) => {
                if let Err(error) = crate::infrastructure::update::open_page(&url) {
                    self.tell(Severity::Error, error.to_string());
                }
            }
            Some(Address::Anchor(fragment)) => {
                let found = self.preview.readings.get_mut(&place).is_some_and(|reading| reading.go_to(&fragment));
                if !found {
                    self.tell(Severity::Error, tr_with("Heading not found: {name}", &[("name", &fragment)]));
                }
            }
            Some(Address::Local { path, .. }) if path.is_dir() => self.run(Command::RevealInTree(path)),
            Some(Address::Local { path, fragment }) => {
                let after = move |shell: &mut Shell| {
                    let Some(view) = shell.workspace.active().filter(|view| shell.previewable(*view)) else { return };
                    shell.workspace.core.set_presentation(view, Presentation::Markdown);
                    let Some(file) = shell.workspace.view_document(view) else { return };
                    // Read already, so that the heading is there to go to.
                    let Some(document) = shell.workspace.core.documents.get(&file) else { return };
                    let version = document.buffer.version();
                    let base = document.meta.local_path().map(Path::to_path_buf);
                    if let Ok(parsed) = parse_markdown(document.buffer.text_snapshot(), ContentFormat::Markdown) {
                        let reading = shell.preview.readings.entry(Place::View(view)).or_insert_with(|| Reading::new(parsed, version, base));
                        reading.fragment = fragment;
                    }
                };
                self.open_file(path, OpenMode::Permanent, Some(Box::new(after)));
            }
            None => self.tell(Severity::Error, tr("Unsupported Markdown link")),
        }
    }

    /// Makes the text of previews larger or smaller; no steps restores it.
    pub(super) fn zoom_reading(&mut self, steps: i32) {
        let mut next = self.settings.clone();
        let (current, defaults) = (next.markdown, MarkdownSettings::default());
        let size = if steps == 0 { i32::from(defaults.font_size) } else { i32::from(current.font_size) + steps };
        let size = size.clamp(i32::from(MarkdownSettings::MIN_FONT_SIZE), i32::from(MarkdownSettings::MAX_FONT_SIZE)) as u16;
        if size == current.font_size {
            return;
        }
        // The line height keeps its proportion to the text.
        let height = if size == defaults.font_size {
            defaults.line_height
        } else {
            (f32::from(current.line_height) * f32::from(size) / f32::from(current.font_size)).round() as u16
        };
        next.markdown.font_size = size;
        next.markdown.line_height = height.clamp(MarkdownSettings::MIN_LINE_HEIGHT, MarkdownSettings::MAX_LINE_HEIGHT);
        self.save_settings("markdown.font_size", next);
    }

    /// Scrolls a read document by wheel notches, `across` sideways in a wide
    /// block.
    pub(super) fn reading_wheel(&mut self, place: Place, x: f32, y: f32, across: f32, down: f32) -> bool {
        let line = f32::from(self.settings.markdown.line_height) * 3.0;
        let Some(reading) = self.preview.readings.get_mut(&place) else { return false };
        if across != 0.0 {
            return reading.scroll_across(x, y, across * line);
        }
        reading.scroll(down * line)
    }

    /// Draws one read document and takes its copy buttons.
    pub(super) fn draw_reading(
        &mut self,
        canvas: &mut Canvas<'_>,
        place: Place,
        area: Rect,
        column: (f32, f32),
        set: (f32, f32),
        position: Option<crate::domain::view::ReaderPosition>,
    ) {
        let waker = self.waker.clone();
        // Under a menu or a dialog nothing of it lights up.
        let pointer = if self.covered() || !self.controls.ui.points_at(area) { (-1.0, -1.0) } else { self.pointer };
        let Some(reading) = self.preview.readings.get_mut(&place) else { return };
        let tools = Preview::tools(&mut self.preview.snippets, &mut self.preview.images, waker);
        let name = match place {
            Place::View(view) => loog_ui::core::id(&format!("bar reading {view:?}")),
            Place::Readme => loog_ui::core::id("bar readme"),
        };
        self.hits.push(area, Hit::Reading(place));
        reading.draw(canvas, &mut self.controls.ui, name, tools, area, column, set, position, pointer);
        for (r, node) in reading.copies() {
            self.hits.push(*r, Hit::ReadingCopy(place, *node));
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

    /// Moves a picture larger than its pane under the wheel.
    pub(super) fn preview_wheel(&mut self, pane: PaneId, down: f32) -> bool {
        let Some(file) = self.workspace.pane_document(pane) else { return false };
        if self.picture_in_front().is_none() {
            return false;
        }
        let at = self.preview.positions.entry(file).or_default();
        at.y -= down * NOTCH;
        true
    }

    /// Draws the pane's picture or reading view; false when it shows its text.
    pub(super) fn draw_preview(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) -> bool {
        let Some(file) = self.workspace.pane_document(pane) else { return false };
        let Some(document) = self.workspace.core.documents.get(&file) else { return false };
        let path = document.meta.local_path().map(Path::to_path_buf);
        if let Some(path) = path.clone().filter(|p| crate::domain::media::is_raster(p)) {
            self.draw_picture(canvas, pane, area, path);
            return true;
        }
        let Some(view) = self.reading_view(pane) else { return false };
        let place = Place::View(view);
        let version = document.buffer.version();
        if self.preview.readings.get(&place).is_none_or(|reading| reading.parse() != version) {
            match parse_markdown(document.buffer.text_snapshot(), ContentFormat::Markdown) {
                Ok(parsed) => match self.preview.readings.get_mut(&place) {
                    Some(reading) => reading.update(parsed, version),
                    None => {
                        self.preview.readings.insert(place, Reading::new(parsed, version, path));
                    }
                },
                Err(problem) => {
                    let said = tr_with("Cannot preview: {problem}", &[("problem", &problem)]);
                    canvas.text(area.x + 24.0, area.y + 24.0, UI_SIZE, c().text_muted, &said);
                    return true;
                }
            }
        }
        let workspace = &self.workspace;
        self.preview.readings.retain(|place, _| !matches!(place, Place::View(view) if workspace.view(*view).is_none()));
        let markdown = self.settings.markdown;
        let width = area.w.min(f32::from(markdown.max_width)).max(1.0);
        let column = (area.x + (area.w - width) * 0.5, width);
        let position = self.workspace.view(view).map(|view| view.reader);
        let set = (f32::from(markdown.font_size), f32::from(markdown.line_height));
        self.draw_reading(canvas, place, area, column, set, position);
        if let Some(position) = self.preview.readings.get_mut(&place).and_then(Reading::take_moved) {
            self.workspace.core.set_reader_position(view, position);
            let kept = self.workspace.view(view).map(|view| view.reader);
            if let (Some(reading), Some(kept)) = (self.preview.readings.get_mut(&place), kept) {
                reading.kept_at(kept);
            }
        }
        true
    }

    /// Keeps a preview and the editor of its source at the same place: the
    /// side that moved since the last frame leads the other. True when either
    /// moved, and so has to be drawn again.
    pub(super) fn sync_previews(&mut self) -> bool {
        let mut active: Vec<(u64, PaneId, ViewId)> = self.workspace.panes.iter().filter_map(|(id, pane)| Some((id.get(), *id, pane.active()?))).collect();
        active.sort_by_key(|(order, ..)| *order);
        let mut pairs = Vec::new();
        for &(_, _, preview) in &active {
            let Some(view) = self.workspace.view(preview) else { continue };
            if view.presentation != Presentation::Markdown {
                continue;
            }
            let document = view.document();
            let writes = |other: &&(u64, PaneId, ViewId)| {
                self.workspace.view(other.2).is_some_and(|other| other.accepts_text() && other.document() == document)
            };
            // The editor it was opened beside, else any of the same document.
            let source = active
                .iter()
                .filter(writes)
                .find(|other| Some(other.2) == view.associated_source)
                .or_else(|| active.iter().find(writes));
            if let Some(&(_, pane, source)) = source {
                pairs.push((preview, pane, source));
            }
        }
        self.preview.synced.retain(|view, _| pairs.iter().any(|(preview, ..)| preview == view));
        let line = self.code.line_height.max(1.0);
        let mut changed = false;
        for (preview, pane, source) in pairs {
            let (Some(reader), Some(view)) = (self.workspace.view(preview).map(|view| view.reader), self.workspace.view(source)) else { continue };
            let (across, scroll) = (view.source.scroll_x, view.source.scroll_y);
            let Some(document) = view.document().and_then(|file| self.workspace.core.documents.get(&file)) else { continue };
            let last = self.preview.synced.get(&preview).copied();
            if last.is_some_and(|(_, byte)| byte != reader.source_byte) {
                let target = document.buffer.line_of(reader.source_byte) as f32 * line;
                self.workspace.core.set_scroll(pane, across, target);
                changed = true;
            } else if last.is_none_or(|(y, _)| y != scroll) {
                let row = ((scroll / line).max(0.0) as usize).min(document.buffer.line_count().saturating_sub(1));
                let position = crate::domain::view::ReaderPosition { source_byte: document.buffer.line_start(row), block_fraction: 0.0 };
                changed |= self.workspace.core.set_reader_position(preview, position);
            }
            let scroll = self.workspace.view(source).map_or(scroll, |view| view.source.scroll_y);
            let byte = self.workspace.view(preview).map_or(reader.source_byte, |view| view.reader.source_byte);
            self.preview.synced.insert(preview, (scroll, byte));
        }
        changed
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
