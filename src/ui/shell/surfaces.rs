//! Files an extension previews: its process draws the pixels, the window shows
//! them and passes on what the person does over them.

use crate::domain::notification_center::Severity;
use crate::features::localization::tr;
use super::super::kit::text_top;
use super::*;
use crate::app::workspace::PreparedTextFile;
use crate::domain::extension_ui::{TextEdit, TextInputUpdate};
use crate::domain::preview::{
    Event, Held, Owner, Reply, Status, StatusKind, ThemeSnapshot, Viewport, MAX_EDGE,
};
use crate::infrastructure::extensions::preview::{Input, Renderer, Session};
use loog_render::{Fit, Image, ImageStyle, Key, Modifiers};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

type Replies = Arc<Mutex<Vec<(u64, Result<Reply, String>)>>>;

#[derive(Default)]
pub(super) struct Surfaces {
    open: HashMap<FileId, Surface>,
    replies: Replies,
    next: u64,
    /// The preview keys go to.
    pub(super) focused: Option<FileId>,
    /// The preview the pointer was pressed on.
    pressed: Option<FileId>,
}

struct Surface {
    generation: u64,
    /// The incarnation of the document this was started for.
    source: u64,
    session: Option<Session>,
    viewport: Viewport,
    /// Where it was drawn last.
    area: Rect,
    image: Option<Image>,
    status: Option<Status>,
    /// The field of the view that takes text, when it has one.
    text: Option<String>,
    error: Option<String>,
}

impl Surface {
    fn send(&self, event: Event) -> bool {
        self.session.as_ref().is_some_and(|session| session.send(event))
    }

    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.area.x) * self.viewport.width as f32 / self.area.w.max(1.0),
            (y - self.area.y) * self.viewport.height as f32 / self.area.h.max(1.0),
        )
    }
}

fn theme_snapshot() -> ThemeSnapshot {
    let palette = c();
    let rgb = |color: Color| color.hex();
    ThemeSnapshot {
        background: rgb(palette.bg),
        panel: rgb(palette.sidebar),
        surface: rgb(palette.surface),
        foreground: rgb(palette.text),
        muted_foreground: rgb(palette.text_dim),
        border: rgb(palette.border),
        hover: rgb(palette.active_line),
        selection: rgb(palette.selection),
        selection_foreground: rgb(palette.text),
        accent: rgb(palette.accent),
        accent_hover: rgb(palette.accent_hover),
        on_accent: rgb(palette.on_accent),
        scrollbar: rgb(palette.scrollbar),
        warning: rgb(palette.warning),
        error: rgb(palette.error),
    }
}

/// A file that an extension previews, opened without reading its contents.
pub(super) fn prepared(path: &Path, owner: Owner) -> Result<PreparedTextFile, String> {
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err(tr("A preview needs a regular file").into());
    }
    let disk = crate::domain::document::DiskState {
        modified_time: metadata.modified().ok(),
        size: metadata.len(),
        ..crate::domain::document::DiskState::from_contents("")
    };
    Ok(PreparedTextFile::with_disk_state(path.to_path_buf(), String::new(), disk)
        .with_preview(None, owner))
}

/// The name a preview knows a key by.
fn key_name(key: Key) -> Option<String> {
    Some(match key {
        Key::Up => "ArrowUp".into(),
        Key::Down => "ArrowDown".into(),
        Key::Left => "ArrowLeft".into(),
        Key::Right => "ArrowRight".into(),
        Key::Char(c) => c.to_ascii_lowercase().to_string(),
        Key::F(n) => format!("F{n}"),
        key => format!("{key:?}"),
    })
}

impl Shell {
    /// Whether the pane shows a preview, which it then draws.
    pub(super) fn draw_surface(&mut self, canvas: &mut Canvas<'_>, pane: PaneId, area: Rect) -> bool {
        let Some(view) = self.workspace.pane(pane).and_then(|pane| pane.active()) else { return false };
        let Some(file) = self.workspace.view_document(view) else { return false };
        let Some(document) = self.workspace.core.documents.get(&file) else { return false };
        if document.preview.is_none() || document.open_error.is_some() {
            return false;
        }
        let source = document.incarnation;
        let (w, h) = (area.w * canvas.scale(), area.h * canvas.scale());
        if w < 1.0 || h < 1.0 {
            return true;
        }
        let shrink = (MAX_EDGE as f32 / w.max(h)).min(1.0);
        let viewport = Viewport {
            width: (w * shrink).round().max(1.0) as u32,
            height: (h * shrink).round().max(1.0) as u32,
        };
        if self.surfaces.open.get(&file).is_none_or(|surface| surface.source != source) {
            let surface = self.start_surface(file, source, viewport);
            self.surfaces.open.insert(file, surface);
        }
        let Some(surface) = self.surfaces.open.get_mut(&file) else { return true };
        surface.area = area;
        if surface.viewport != viewport && surface.send(Event::Resize(viewport)) {
            surface.viewport = viewport;
        }
        if let Some(session) = &surface.session {
            session.set_theme(theme_snapshot());
        }
        canvas.fill(area, c().bg);
        let note = |canvas: &mut Canvas<'_>, color: Color, text: &str| {
            let wide = canvas.text_width(UI_SIZE, text).min(area.w - 32.0);
            let x = area.x + (area.w - wide) / 2.0;
            canvas.text_fit(x, area.y + area.h / 2.0 - 9.0, wide + 1.0, UI_SIZE, color, text);
        };
        match (&surface.error, &surface.image) {
            (Some(error), _) => note(canvas, c().error_text, error),
            (None, Some(image)) => {
                canvas.image(area, image, ImageStyle { fit: Fit::Fill, ..ImageStyle::default() });
            }
            (None, None) => note(canvas, c().text_muted, tr("Opening the preview…")),
        }
        self.hits.push(area, Hit::Surface(pane));
        true
    }

    fn start_surface(&mut self, file: FileId, source: u64, viewport: Viewport) -> Surface {
        self.surfaces.next += 1;
        let generation = self.surfaces.next;
        let session = self.session_for(file, generation, viewport);
        let (session, error) = match session {
            Ok(session) => (Some(session), None),
            Err(error) => (None, Some(error)),
        };
        Surface {
            generation,
            source,
            session,
            viewport,
            area: Rect::new(0.0, 0.0, 0.0, 0.0),
            image: None,
            status: None,
            text: None,
            error,
        }
    }

    fn session_for(&self, file: FileId, generation: u64, viewport: Viewport) -> Result<Session, String> {
        let unavailable = || tr("The extension that previews this file is not available").to_owned();
        let document = self.workspace.core.documents.get(&file).ok_or_else(unavailable)?;
        let services = self.language.services.as_ref().ok_or_else(unavailable)?;
        let renderer: Renderer = services
            .preview_renderer(document.meta.language_hint(), document.preview.as_ref())
            .ok_or_else(unavailable)??
            .1;
        let cached = document.disk_bytes.clone();
        let local = document.meta.local_path().map(Path::to_path_buf);
        let disk = document.disk_state.clone();
        // A local file is read by the extension itself; only a file that exists
        // in memory alone is written out for it.
        let input = move || match (cached, local) {
            (Some(bytes), _) => Input::provided(&bytes),
            (None, Some(path)) => Input::local(&path, disk.size, disk.modified_time),
            (None, None) => Err(tr("Nothing to preview").into()),
        };
        let replies = self.surfaces.replies.clone();
        let application = services.application();
        let publish = move |reply| {
            let replies = replies.clone();
            application.post(move || replies.lock().unwrap().push((generation, reply)));
        };
        // The window reads the clipboard itself, so a view cannot take it unasked.
        Session::start(renderer, input, viewport, publish, String::new, None, theme_snapshot())
    }

    /// Takes what the preview processes sent; returns whether anything came.
    pub(super) fn serve_surfaces(&mut self) -> bool {
        let replies = std::mem::take(&mut *self.surfaces.replies.lock().unwrap());
        let came = !replies.is_empty();
        for (generation, reply) in replies {
            let Some(surface) = self.surfaces.open.values_mut().find(|s| s.generation == generation) else {
                continue;
            };
            match reply {
                Ok(reply) => {
                    if let Some(frame) = reply.frame {
                        let pixels = frame.bgra;
                        surface.image = Some(Image::rgba(
                            frame.viewport.width,
                            frame.viewport.height,
                            move || {
                                let mut rgba = pixels.to_vec();
                                rgba.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                                rgba
                            },
                        ));
                    }
                    if let Some(status) = reply.status {
                        surface.status = (!status.items.is_empty()).then_some(status);
                    }
                    if let Some(update) = reply.text_input {
                        surface.text = match update {
                            TextInputUpdate::Active(target) => Some(target.id),
                            TextInputUpdate::Inactive => None,
                        };
                    }
                    self.copied = reply.copy.or(self.copied.take());
                }
                Err(error) => {
                    surface.status = None;
                    surface.text = None;
                    surface.error = Some(error);
                }
            }
        }
        // A preview ends with its document.
        let documents = &self.workspace.core.documents;
        self.surfaces.open.retain(|file, surface| {
            documents
                .get(file)
                .is_some_and(|d| d.preview.is_some() && d.incarnation == surface.source)
        });
        came
    }

    /// Stops the previews of an extension that is gone, or of all of them.
    pub(super) fn retire_surfaces(&mut self, owner: Option<&str>) {
        let documents = &self.workspace.core.documents;
        self.surfaces.open.retain(|file, _| {
            let previewed = documents.get(file).and_then(|d| d.preview.as_ref());
            !previewed.is_none_or(|preview| owner.is_none_or(|owner| preview.id == owner))
        });
    }

    fn focused_surface(&self) -> Option<&Surface> {
        let file = self.surfaces.focused?;
        // Only while it is what the active pane shows.
        if self.covered() || self.workspace.active_document() != Some(file) {
            return None;
        }
        self.surfaces.open.get(&file)
    }

    pub(super) fn surface_pointer(&mut self, pane: PaneId, x: f32, y: f32, button: Button) {
        self.workspace.activate_pane(pane);
        let Some(file) = self.workspace.active_document() else { return };
        self.surfaces.focused = Some(file);
        self.surfaces.pressed = Some(file);
        let button = match button {
            Button::Primary => "primary",
            Button::Middle => "middle",
            _ => "secondary",
        };
        if let Some(surface) = self.surfaces.open.get(&file) {
            let (x, y) = surface.point(x, y);
            surface.send(Event::Pointer { x, y, button: Some(button), phase: "down", held: Held::default() });
        }
    }

    /// The pointer moved over a preview, or after a press on one.
    pub(super) fn surface_moved(&mut self, x: f32, y: f32, release: bool) -> bool {
        let pressed = if release { self.surfaces.pressed.take() } else { self.surfaces.pressed };
        let over = match self.hits.at(x, y) {
            Some(Hit::Surface(pane)) => self
                .workspace
                .pane(pane)
                .and_then(|pane| pane.active())
                .and_then(|view| self.workspace.view_document(view)),
            _ => None,
        };
        let target = if release { pressed } else { pressed.or(over) };
        let Some(surface) = target.and_then(|file| self.surfaces.open.get(&file)) else { return false };
        let (x, y) = surface.point(x, y);
        let phase = if release { "up" } else { "move" };
        surface.send(Event::Pointer { x, y, button: None, phase, held: Held::default() });
        pressed.is_some()
    }

    pub(super) fn surface_wheel(&mut self, pane: PaneId, across: f32, down: f32) -> bool {
        let file = self
            .workspace
            .pane(pane)
            .and_then(|pane| pane.active())
            .and_then(|view| self.workspace.view_document(view));
        let Some(surface) = file.and_then(|file| self.surfaces.open.get(&file)) else { return false };
        let step = ROW_H * 3.0;
        surface.send(Event::Wheel { x: across * step, y: down * step, ctrl: false, meta: false });
        false
    }

    /// Whether the preview took the key.
    pub(super) fn surface_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(surface) = self.focused_surface() else { return false };
        // A plain character arrives as text.
        if matches!(key, Key::Char(_)) && !mods.command() {
            return false;
        }
        let Some(key) = key_name(key) else { return false };
        surface.send(Event::Key { key, ctrl: mods.ctrl, shift: mods.shift, alt: mods.alt, meta: mods.meta })
    }

    pub(super) fn surface_typed(&mut self, c: char) -> bool {
        let Some(surface) = self.focused_surface() else { return false };
        match &surface.text {
            Some(id) => surface.send(Event::Text { id: id.clone(), edit: TextEdit::Commit(c.to_string()) }),
            None => surface.send(Event::Key {
                key: c.to_string(),
                ctrl: false,
                shift: c.is_uppercase(),
                alt: false,
                meta: false,
            }),
        }
    }

    pub(super) fn surface_paste(&mut self, text: &str) -> bool {
        let Some(surface) = self.focused_surface() else { return false };
        surface.text.is_some() && surface.send(Event::Paste(text.to_owned()))
    }

    /// The preview is asked to copy what it has selected.
    pub(super) fn surface_copy(&mut self) -> bool {
        self.focused_surface().is_some_and(|surface| {
            surface.send(Event::Key { key: "c".into(), ctrl: true, shift: false, alt: false, meta: false })
        })
    }

    /// The items a preview adds to the status bar, ending at `right`.
    pub(super) fn draw_surface_status(&mut self, canvas: &mut Canvas<'_>, bar: Rect, right: f32) -> f32 {
        let Some(file) = self.workspace.active_document() else { return right };
        let Some(status) = self.surfaces.open.get(&file).and_then(|s| s.status.as_ref()) else {
            return right;
        };
        let mut edge = right;
        for (index, item) in status.items.iter().enumerate().rev() {
            let text = item.text.as_deref().or(item.label.as_deref()).unwrap_or_default();
            let wide = item.width.unwrap_or_else(|| canvas.text_width(12.0, text) + 12.0);
            edge -= wide;
            let r = Rect::new(edge, bar.y, wide, bar.h);
            let button = item.kind == StatusKind::Button;
            // The button's own words, unless they have to be cut short.
            let fits = button && canvas.text_width(12.0, text) <= r.w - 11.0;
            if button {
                let style = loog_ui::forms::ButtonStyle { ink: Some(c().text_muted), ..super::controls::quiet() };
                super::controls::styled_face(canvas, &mut self.controls.ui, r, if fits { text } else { "" }, style);
            }
            if !fits {
                canvas.text_fit(r.x + 6.0, text_top(r, 12.0), r.w - 11.0, 12.0, c().text_muted, text);
            }
            if button {
                self.hits.push(r, Hit::SurfaceStatus(index));
            }
            edge -= status.gap;
        }
        edge - 8.0
    }

    pub(super) fn surface_status_click(&mut self, index: usize) {
        let surface = self.workspace.active_document().and_then(|file| self.surfaces.open.get(&file));
        let Some(surface) = surface else { return };
        if let Some(item) = surface.status.as_ref().and_then(|status| status.items.get(index)) {
            surface.send(Event::UiClick(item.id.clone()));
        }
    }

    /// Changes the active file between its preview and its text.
    pub(super) fn toggle_source(&mut self) {
        let Some(file) = self.workspace.active_document() else { return };
        let Some(document) = self.workspace.core.documents.get(&file) else { return };
        let Some(path) = document.meta.local_path().map(Path::to_path_buf) else { return };
        let prepared = if document.preview.is_some() {
            crate::app::documents::read(&path).map_err(|error| error.to_string())
        } else {
            let owner = self.language.services.as_ref().and_then(|services| {
                services.preview_renderer(&path, None).and_then(Result::ok).map(|found| found.0)
            });
            match owner {
                Some(owner) => prepared(&path, owner),
                None => return,
            }
        };
        match prepared {
            Ok(prepared) => {
                if !self.workspace.core.switch_document_form(file, &path, prepared) {
                    self.tell(Severity::Warning, tr("There are unsaved changes, or this file cannot be opened another way"));
                }
                self.surfaces.open.remove(&file);
                self.surfaces.focused = None;
            }
            Err(error) => self.tell(Severity::Error, error),
        }
    }
}

#[cfg(test)]
impl Surfaces {
    pub(super) fn drawn(&self, file: FileId) -> bool {
        self.open.get(&file).is_some_and(|surface| surface.image.is_some())
    }

    pub(super) fn error(&self, file: FileId) -> Option<&str> {
        self.open.get(&file)?.error.as_deref()
    }
}
