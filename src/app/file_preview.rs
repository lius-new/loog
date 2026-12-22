//! Editor tab lifecycle for file preview sessions. The plugin owns its surface.
use super::{context::AppContext, state::AppState, workspace::PreparedTextFile};
use crate::domain::extension_ui::{CursorStyle, TextEdit, TextInputTarget, TextInputUpdate};
use crate::domain::preview::{
    Event, Frame, Held, MAX_EDGE, Owner, Reply, Status, StatusKind, ThemeSnapshot, Viewport,
};
use crate::domain::workspace::OpenDocument;
use crate::domain::{
    document::DiskState,
    identity::{FileId, ViewId},
    pane_layout::PaneId,
};
use crate::features::extensions::ui::{
    Attachment, Kind, Node, Origin, Payload, Properties, Relation,
};
use crate::infrastructure::extensions::preview;
use crate::ui::extension_widgets::text_input::{TextInputBinding, TextInputSession};
use lgui::core::{UiFocusHandle, UiId};
use lgui::prelude::{Element, UiRect, group};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

type Renderer = (Owner, preview::Renderer);
type Source = (u64, u64);

pub(super) fn theme_snapshot(id: crate::ui::theme::ThemeId) -> ThemeSnapshot {
    use crate::features::extensions::ui::Role;
    use crate::ui::extension_widgets::role_rgb;
    // One mapping serves preview workers and extension trees, so a role means one color.
    let palette = &id.theme().palette;
    let role = |role| role_rgb(palette, role);
    ThemeSnapshot {
        background: role(Role::Background),
        panel: role(Role::Panel),
        surface: role(Role::Surface),
        foreground: role(Role::Foreground),
        muted_foreground: role(Role::MutedForeground),
        border: role(Role::Border),
        hover: role(Role::Hover),
        selection: role(Role::Selection),
        selection_foreground: role(Role::SelectionForeground),
        accent: role(Role::Accent),
        accent_hover: role(Role::AccentHover),
        on_accent: role(Role::OnAccent),
        scrollbar: role(Role::Scrollbar),
        warning: role(Role::Warning),
        error: role(Role::Error),
    }
}

pub(super) fn renderer(state: &AppContext, path: &Path) -> Option<Result<Renderer, String>> {
    state.services()?.extensions()?.file_preview(path, None)
}

pub(super) fn prepare_local(path: &Path, owner: Owner) -> Result<PreparedTextFile, String> {
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("The preview requires a regular file.".into());
    }
    let disk = DiskState {
        modified_time: metadata.modified().ok(),
        size: metadata.len(),
        ..DiskState::from_contents("")
    };
    Ok(
        PreparedTextFile::with_disk_state(path.to_path_buf(), String::new(), disk)
            .with_preview(None, owner),
    )
}

#[derive(Clone)]
pub(crate) struct View {
    generation: u64,
    revision: u64,
    source: Source,
    frame: Option<Frame>,
    status: Option<Arc<Status>>,
    text_input: Option<TextInputTarget>,
    cursor: CursorStyle,
    text_input_session: TextInputSession,
    /// Where the view says it is, for a link back to the same place.
    location: Option<String>,
    error: Option<String>,
}
pub(crate) type Views = HashMap<ViewId, View>;

/// The two forms an open file can have when an extension previews it: its text in the
/// editor, or the extension's own surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Text,
    Preview,
}

/// What the "Open as" option of an open file offers.
pub(crate) struct Choice {
    pub file: FileId,
    pub path: PathBuf,
    pub to: Form,
    /// `Open as Text`, or `Open as Table` with the name the extension gives its preview.
    pub title: String,
}

/// The other form this view's file can be opened in, if it has one. A file in its preview
/// can always be shown as text; a file in its text is offered the preview only while an
/// extension that is installed and enabled previews it, so the option comes and goes with
/// the extension.
pub(crate) fn choice(state: &AppContext, view: ViewId) -> Option<Choice> {
    let app = state.get();
    let file = app.workspace.view_document(view)?;
    let doc = app.workspace.documents.get(&file)?;
    if doc.open_error.is_some() || doc.loading.is_some() || doc.image.is_some() {
        return None;
    }
    let path = doc.meta.local_path()?.to_path_buf();
    if doc.preview.is_some() {
        return Some(Choice {
            file,
            path,
            to: Form::Text,
            title: "Open as Text".into(),
        });
    }
    let label = state.services()?.extensions()?.preview_label(&path)?;
    Some(Choice {
        file,
        path,
        to: Form::Preview,
        title: format!("Open as {}", label.as_deref().unwrap_or("Preview")),
    })
}

/// Opens the view's file in its other form, in the same tab.
pub(crate) fn toggle_source(state: &AppContext, view: ViewId) {
    let Some(choice) = choice(state, view) else {
        return;
    };
    let loader = state.services().and_then(|runtime| runtime.file_loader());
    state.update(|app| {
        // Its text would be thrown away, so it has to be saved first.
        if choice.to == Form::Preview
            && app
                .workspace
                .documents
                .get(&choice.file)
                .is_some_and(|doc| doc.is_dirty())
        {
            app.show_toast("Save the file before opening it in its preview.");
            return;
        }
        super::file_loading::queue_switch(
            app,
            choice.file,
            choice.path,
            choice.to,
            loader.as_ref(),
        );
    });
}

/// What the `Open as` item of a file in the file tree says, and the form it opens, if the
/// file has one. A file shown as its preview, or one an extension would preview, can be
/// opened as text; a file open as text can be opened as its preview. It exists only while an
/// extension that is installed and enabled previews the file's suffix, or the file is shown
/// as a preview now.
pub(crate) fn tree_choice(state: &AppContext, path: &Path) -> Option<(Form, String)> {
    let app = state.get();
    let doc = app
        .workspace
        .file_id_for_path(path)
        .and_then(|file| app.workspace.documents.get(&file))
        .filter(|doc| doc.open_error.is_none());
    let label = state
        .services()
        .and_then(|runtime| runtime.extensions())
        .and_then(|host| host.preview_label(path));
    tree_form(
        doc.map(|doc| doc.preview.is_some()),
        label.as_ref().map(|label| label.as_deref()),
    )
}

/// The decision of `tree_choice`: whether the file is open (and as its preview), and whether an
/// enabled extension previews it (and what it calls its preview).
fn tree_form(open_as_preview: Option<bool>, label: Option<Option<&str>>) -> Option<(Form, String)> {
    match open_as_preview {
        Some(true) => Some((Form::Text, "Open as Text".into())),
        Some(false) => label.map(|label| {
            (
                Form::Preview,
                format!("Open as {}", label.unwrap_or("Preview")),
            )
        }),
        // Not open: it would open as its preview, so the other form is its text.
        None => label.map(|_| (Form::Text, "Open as Text".into())),
    }
}
/// Opens a file from the file tree in its other form: a file that is open is shown and its
/// document switched, one that is not open is opened as text.
pub(crate) fn open_other_form(state: &AppContext, path: PathBuf) {
    let Some((to, _)) = tree_choice(state, &path) else {
        return;
    };
    let loader = state.services().and_then(|runtime| runtime.file_loader());
    state.update(|app| {
        let open = app
            .workspace
            .file_id_for_path(&path)
            .filter(|file| app.workspace.open_error(*file).is_none());
        match (open, to) {
            (Some(file), to) => {
                if to == Form::Preview
                    && app
                        .workspace
                        .documents
                        .get(&file)
                        .is_some_and(|doc| doc.is_dirty())
                {
                    app.show_toast("Save the file before opening it in its preview.");
                    return;
                }
                super::explorer::open_tree_file(app, path.clone(), 2, loader.as_ref());
                super::file_loading::queue_switch(app, file, path, to, loader.as_ref());
            }
            (None, Form::Text) => {
                super::file_loading::request_as_text(app, path, loader.as_ref());
            }
            // A file that is not open would open as its preview.
            (None, Form::Preview) => {}
        }
    });
}

/// An extension went away: the files it was previewing are shown as text again, so no tab
/// is left on a surface nothing draws. A file whose extension is still there is left alone.
fn revert_orphans(state: &AppContext, app: &mut AppState, owner: &str) {
    let Some(runtime) = state.services() else {
        return;
    };
    let Some(host) = runtime.extensions() else {
        return;
    };
    let orphans: Vec<_> = app
        .workspace
        .documents
        .iter()
        .filter_map(|(file, doc)| {
            let preview = doc.preview.as_ref().filter(|preview| preview.id == owner)?;
            let path = doc.meta.local_path()?;
            // `None` means no installed and enabled extension offers this file's preview.
            host.file_preview(path, Some(preview))
                .is_none()
                .then(|| (*file, path.to_path_buf()))
        })
        .collect();
    let loader = runtime.file_loader();
    for (file, path) in orphans {
        super::file_loading::queue_switch(app, file, path, Form::Text, loader.as_ref());
    }
}

/// A press inside a preview. Until it is released the preview keeps receiving the pointer,
/// wherever it goes, so a drag that leaves the preview or the window goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Press {
    view: ViewId,
    rect: UiRect,
    viewport: Viewport,
}

impl Press {
    /// A position in the preview's own framebuffer pixels; outside the preview it is
    /// negative or larger than the viewport.
    fn local(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.rect.left) * self.viewport.width as f32 / self.rect.width(),
            (y - self.rect.top) * self.viewport.height as f32 / self.rect.height(),
        )
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.rect.left && x < self.rect.right && y >= self.rect.top && y < self.rect.bottom
    }
}

/// The pointer moved or a button was released somewhere in the window. The preview's own
/// handlers see what happens over it; this carries on after the pointer has left it.
pub(super) fn follow_press(state: &AppContext, x: f32, y: f32, release: bool) {
    let Some(press) = state.get().editor.preview_press else {
        return;
    };
    if release {
        state.try_update(|app| app.editor.preview_press.take().is_some());
    }
    if press.contains(x, y) {
        return;
    }
    let held = held(&state.get());
    let (x, y) = press.local(x, y);
    if let Some(runtime) = state.services() {
        runtime.previews.send(
            press.view,
            Event::Pointer {
                x,
                y,
                button: None,
                phase: if release { "up" } else { "move" },
                held,
            },
        );
    }
}

fn held(app: &AppState) -> Held {
    let modifiers = app.editor.modifiers;
    Held {
        shift: modifiers.shift(),
        ctrl: modifiers.ctrl(),
        alt: modifiers.alt(),
        meta: modifiers.meta(),
    }
}

#[derive(Default)]
pub(crate) struct Sessions {
    next: AtomicU64,
    running: Mutex<HashMap<ViewId, Running>>,
}
struct Running {
    generation: u64,
    source: Source,
    requested: Viewport,
    session: Option<preview::Session>,
}

/// Shows a view that has no frame yet, or only the reason it will not get one.
fn register_view(
    state: &AppContext,
    view: ViewId,
    generation: u64,
    source: Source,
    error: Option<String>,
) {
    state.try_update(|app| {
        app.editor.previews.insert(
            view,
            View {
                generation,
                source,
                revision: 0,
                frame: None,
                status: None,
                text_input: None,
                cursor: CursorStyle::default(),
                text_input_session: TextInputSession::default(),
                location: None,
                error,
            },
        );
        true
    });
}

impl Sessions {
    pub(super) fn shutdown(&self) {
        self.running.lock().unwrap().clear();
    }

    pub(super) fn set_theme(&self, theme: ThemeSnapshot) {
        let running = self.running.lock().unwrap();
        for session in running.values().filter_map(|view| view.session.as_ref()) {
            session.set_theme(theme);
        }
    }

    fn show(
        &self,
        state: &AppContext,
        view: ViewId,
        doc: &OpenDocument,
        viewport: Viewport,
        theme: ThemeSnapshot,
    ) {
        let source = identity(doc);
        let mut running = self.running.lock().unwrap();
        if let Some(current) = running
            .get_mut(&view)
            .filter(|current| current.source == source)
        {
            if current.requested != viewport
                && current
                    .session
                    .as_ref()
                    .is_some_and(|session| session.send(Event::Resize(viewport)))
            {
                current.requested = viewport;
            }
            return;
        }
        // Updating the application state runs the preview cleanup, which takes this lock.
        drop(running);
        let Some(runtime) = state.services() else {
            return;
        };
        let Some(application) = runtime.application() else {
            return;
        };
        let generation = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let result = runtime
            .extensions()
            .and_then(|host| host.file_preview(doc.meta.language_hint(), doc.preview.as_ref()))
            .ok_or_else(|| "The file preview extension is unavailable.".to_owned())
            .and_then(|spec| spec);
        let ready = state.clone();
        // The place a link named, taken once, by the session it was meant for.
        let mut wanted = None;
        if let Some(path) = doc.meta.local_path() {
            state.try_update(|app| {
                wanted = app.editor.deeplinks.take_target(path);
                wanted.is_some()
            });
        }
        let result = result.and_then(|(_, spec)| {
            // A view that did not declare links is never told of one.
            let wanted = wanted.filter(|_| spec.deeplinks);
            let cached = doc.disk_bytes.clone();
            let local = doc.meta.local_path().map(Path::to_path_buf);
            let disk = doc.disk_state.clone();
            // A local file is read by the extension itself; only a provider's file, which exists
            // in memory alone, is written out for it.
            let input = move || match (cached, local) {
                (Some(bytes), _) => preview::Input::provided(&bytes),
                (None, Some(path)) => preview::Input::local(&path, disk.size, disk.modified_time),
                (None, None) => Err("The preview source is missing.".into()),
            };
            preview::Session::start(
                spec,
                input,
                viewport,
                move |result| {
                    let state = ready.clone();
                    application.post(move || publish(&state, view, generation, source, result));
                },
                // A view that asks for the clipboard gets its text; none, or none readable, is empty.
                || {
                    lgui::services::clipboard::read_text()
                        .ok()
                        .flatten()
                        .unwrap_or_default()
                },
                wanted,
                theme,
            )
        });
        let (session, error) = match result {
            Ok(session) => (Some(session), None),
            Err(error) => (None, Some(error)),
        };
        register_view(state, view, generation, source, error);
        self.running.lock().unwrap().insert(
            view,
            Running {
                generation,
                source,
                requested: viewport,
                session,
            },
        );
    }

    fn send(&self, view: ViewId, event: Event) -> bool {
        self.running
            .lock()
            .unwrap()
            .get(&view)
            .and_then(|current| current.session.as_ref())
            .is_some_and(|session| session.send(event))
    }

    fn click(&self, view: ViewId, generation: u64, id: String) {
        if let Some(session) = self
            .running
            .lock()
            .unwrap()
            .get(&view)
            .filter(|session| session.generation == generation)
            .and_then(|current| current.session.as_ref())
        {
            session.send(Event::UiClick(id));
        }
    }
}

fn document(app: &AppState, view: ViewId) -> Option<&OpenDocument> {
    let doc = app
        .workspace
        .documents
        .get(&app.workspace.view_document(view)?)?;
    (doc.open_error.is_none() && doc.preview.is_some()).then_some(doc)
}
fn identity(doc: &OpenDocument) -> Source {
    (doc.incarnation, doc.disk_state.content_hash)
}

pub(super) fn cleanup(state: &AppContext, app: &mut AppState) {
    if app.editor.previews.is_empty() {
        return;
    }
    let workspace = &app.workspace;
    let still_open = |view, source| {
        workspace
            .view_document(view)
            .and_then(|id| workspace.documents.get(&id))
            .is_some_and(|doc| {
                doc.open_error.is_none() && doc.preview.is_some() && identity(doc) == source
            })
    };
    app.editor
        .previews
        .retain(|view, entry| still_open(*view, entry.source));
    if let Some(runtime) = state.services() {
        let mut running = runtime.previews.running.lock().unwrap();
        running.retain(|view, entry| still_open(*view, entry.source));
        // A tab can replace a surface without a focus event for the old node.
        let active = workspace.active();
        for (&view, entry) in &app.editor.previews {
            if Some(view) != active
                && let Some(target) = &entry.text_input
                && entry.text_input_session.reset()
                && let Some(session) = running
                    .get(&view)
                    .filter(|running| running.generation == entry.generation)
                    .and_then(|running| running.session.as_ref())
            {
                session.send(Event::Text {
                    id: target.id.clone(),
                    edit: TextEdit::Cancel,
                });
            }
        }
    }
}

/// Extensions can be stopped independently of the file tabs they opened.
pub(crate) fn retire_owner(state: &AppContext, app: &mut AppState, owner: Option<&str>) {
    let Some(runtime) = state.services() else {
        return;
    };
    let workspace = &app.workspace;
    let matches = |view| {
        workspace
            .view_document(view)
            .and_then(|id| workspace.documents.get(&id))
            .and_then(|doc| doc.preview.as_ref())
            .is_some_and(|preview| owner.is_none_or(|id| preview.id == id))
    };
    runtime
        .previews
        .running
        .lock()
        .unwrap()
        .retain(|view, _| !matches(*view));
    app.editor.previews.retain(|view, _| !matches(*view));
    if let Some(owner) = owner {
        revert_orphans(state, app, owner);
    }
}

pub(super) fn render(
    pane: PaneId,
    rect: UiRect,
    state: AppContext,
    id: UiId,
    focus: UiFocusHandle,
) -> Element {
    let app = state.get();
    let Some(view) = app.workspace.pane(pane).and_then(|pane| pane.active()) else {
        return group(rect);
    };
    let Some(doc) = document(&app, view) else {
        return group(rect);
    };
    let Some(runtime) = state.services() else {
        return group(rect);
    };
    let w = rect.width() * crate::ui::device_scale::observed();
    let h = rect.height() * crate::ui::device_scale::observed();
    if w < 1.0 || h < 1.0 {
        return group(rect);
    }
    let scale = (MAX_EDGE as f32 / w.max(h)).min(1.0);
    let viewport = Viewport {
        width: (w * scale).round().max(1.0) as u32,
        height: (h * scale).round().max(1.0) as u32,
    };
    let theme = theme_snapshot(crate::app::palette::display_theme(&app));
    runtime.previews.show(&state, view, doc, viewport, theme);
    let publication = app
        .editor
        .previews
        .get(&view)
        .filter(|current| current.source == identity(doc));
    if let Some(error) = publication.and_then(|current| current.error.as_deref()) {
        return crate::ui::file_error::render(rect, error, id);
    }
    let revision = publication.map_or(0, |current| current.revision);
    let key = format!(
        "file-preview-{}-{}",
        view.get(),
        publication.map_or(0, |current| current.generation)
    );
    let text_input = publication.and_then(|current| bind_text_input(&state, view, rect, current));
    crate::ui::file_preview::render(
        rect,
        id,
        focus,
        viewport,
        crate::ui::file_preview::Pixels {
            key: &key,
            revision,
            frame: publication.and_then(|current| current.frame.as_ref()),
        },
        crate::ui::file_preview::Pointing {
            text_input,
            cursor: publication.map_or(CursorStyle::default(), |current| current.cursor),
        },
        Arc::new(move |mut event| {
            if let Some(runtime) = state.services() {
                if let Event::Pointer {
                    phase,
                    button,
                    held,
                    ..
                } = &mut event
                {
                    *held = self::held(&state.get());
                    if *phase == "down" {
                        let primary = *button == Some("primary");
                        state.try_update(|app| {
                            if primary {
                                app.editor.preview_press = Some(Press {
                                    view,
                                    rect,
                                    viewport,
                                });
                            }
                            if app.workspace.active_pane() == pane {
                                return primary;
                            }
                            app.workspace.activate_pane(pane);
                            true
                        });
                    }
                }
                runtime.previews.send(view, event)
            } else {
                false
            }
        }),
    )
}

fn bind_text_input(
    state: &AppContext,
    view: ViewId,
    rect: UiRect,
    current: &View,
) -> Option<TextInputBinding> {
    let target = current.text_input.as_ref()?;
    let viewport = current.frame.as_ref()?.viewport;
    let scale_x = rect.width() / viewport.width as f32;
    let scale_y = rect.height() / viewport.height as f32;
    let caret = target.caret;
    let x = rect.left + caret.x * scale_x;
    let y = rect.top + caret.y * scale_y;
    let caret = UiRect::new(x, y, x + scale_x, y + caret.height * scale_y);
    let state = state.clone();
    let generation = current.generation;
    let id = target.id.clone();
    Some(TextInputBinding::new(
        target,
        caret,
        current.text_input_session.clone(),
        Arc::new(move |edit| {
            let app = state.get();
            let active = app.workspace.active() == Some(view);
            let current = app.editor.previews.get(&view).is_some_and(|current| {
                current.generation == generation
                    && current.error.is_none()
                    && document(&app, view).map(identity) == Some(current.source)
                    && current
                        .text_input
                        .as_ref()
                        .is_some_and(|target| target.id == id)
            });
            if !current || (!active && !matches!(edit, TextEdit::Cancel)) {
                return false;
            }
            state.services().is_some_and(|runtime| {
                runtime.previews.send(
                    view,
                    Event::Text {
                        id: id.clone(),
                        edit,
                    },
                )
            })
        }),
    ))
}

fn publish(
    state: &AppContext,
    view: ViewId,
    generation: u64,
    source: Source,
    result: Result<Reply, String>,
) {
    let mut copy = None;
    let mut copy_link = false;
    state.try_update(|app| {
        if document(app, view).map(identity) != Some(source) {
            return false;
        }
        let Some(current) = app
            .editor
            .previews
            .get_mut(&view)
            .filter(|current| current.generation == generation && current.source == source)
        else {
            return false;
        };
        match result {
            Ok(reply) => {
                if let Some(text) = reply.copy {
                    copy = Some(text);
                }
                if let Some(location) = reply.location {
                    current.location = Some(location).filter(|location| !location.is_empty());
                }
                if reply.copy_link {
                    copy_link = true;
                }
                if let Some(frame) = reply.frame {
                    current.revision = current.revision.wrapping_add(1);
                    current.frame = Some(frame);
                }
                if let Some(status) = reply.status {
                    current.status = (!status.items.is_empty()).then(|| Arc::new(status));
                }
                if let Some(cursor) = reply.cursor {
                    current.cursor = cursor;
                }
                if let Some(update) = reply.text_input {
                    let target = match update {
                        TextInputUpdate::Active(target) => Some(target),
                        TextInputUpdate::Inactive => None,
                    };
                    if current.text_input.as_ref().map(|target| &target.id)
                        != target.as_ref().map(|target| &target.id)
                    {
                        current.text_input_session.reset();
                    }
                    current.text_input = target;
                }
            }
            Err(error) => {
                current.status = None;
                current.text_input = None;
                current.text_input_session.reset();
                current.error = Some(error);
            }
        }
        true
    });
    // Text a preview asked to copy goes to the system clipboard. A failure is not
    // reported: the preview has no way to take it back.
    if let Some(text) = copy {
        let _ = lgui::services::clipboard::write_text(&text);
    }
    if copy_link {
        copy_loog_link(state, view);
    }
}

/// The link that opens this view's file in its preview, at the place the view reported.
pub(crate) fn link(app: &AppState, view: ViewId) -> Option<String> {
    let doc = document(app, view)?;
    let path = doc.meta.local_path()?;
    let location = app
        .editor
        .previews
        .get(&view)
        .and_then(|current| current.location.clone());
    Some(crate::features::deeplink::open_url(
        path,
        &crate::features::deeplink::OpenTarget {
            view: Some(crate::features::deeplink::View::Preview),
            target: location,
            ..crate::features::deeplink::OpenTarget::native(path)
        },
    ))
}

fn copy_loog_link(state: &AppContext, view: ViewId) {
    let Some(link) = link(&state.get(), view) else {
        return;
    };
    super::deeplink::copy_link(state, &link);
}

/// A link named a place in a file that is already shown as its preview: tell the running
/// view, if it declared links. Returns whether a running view was told.
pub(crate) fn navigate(state: &AppContext, path: &Path, target: &str) -> bool {
    let Some(runtime) = state.services() else {
        return false;
    };
    let app = state.get();
    let Some(file) = app.workspace.file_id_for_path(path) else {
        return false;
    };
    let Some(owner) = app
        .workspace
        .documents
        .get(&file)
        .and_then(|doc| doc.preview.clone())
    else {
        return false;
    };
    let declared = runtime
        .extensions()
        .and_then(|host| host.file_preview(path, Some(&owner)))
        .and_then(Result::ok)
        .is_some_and(|(_, renderer)| renderer.deeplinks);
    if !declared {
        return false;
    }
    let views: Vec<ViewId> = app
        .editor
        .previews
        .keys()
        .copied()
        .filter(|view| app.workspace.view_document(*view) == Some(file))
        .collect();
    let mut told = false;
    for view in views {
        told |= runtime
            .previews
            .send(view, Event::Navigate(target.to_owned()));
    }
    told
}

fn active_status(app: &AppState) -> Option<(ViewId, u64, &Status)> {
    let view = app.workspace.active()?;
    let current = app.editor.previews.get(&view)?;
    if current.error.is_some() || document(app, view).map(identity) != Some(current.source) {
        return None;
    }
    Some((view, current.generation, current.status.as_deref()?))
}

/// Project the active preview's owned nodes into the ordinary native UI layer.
pub(super) fn status_layer(rect: UiRect, app: &AppState, state: AppContext) -> Option<Element> {
    let (view, generation, status) = active_status(app)?;
    let origin = |id: Arc<str>, node| Origin {
        owner: "preview:status".into(),
        session: view.get(),
        generation,
        node,
        id,
    };
    let props = |id, kind| Properties {
        id,
        kind,
        text: None,
        icon: None,
        foreground: None,
        background: None,
        width: None,
        height: Some(crate::ui::theme::STATUS_H),
        padding: 0.0,
        gap: 0.0,
        visible: true,
        label: None,
        cursor: None,
        style: Default::default(),
        control: None,
        list: Default::default(),
    };
    let root = Arc::new(Node {
        origin: origin("@root".into(), 0),
        attachment: Attachment::Relative {
            target: "statusbar.right".into(),
            relation: Relation::Append,
            order: 0,
        },
        properties: Properties {
            gap: status.gap,
            ..props("@root".into(), Kind::Row)
        },
        motion: Default::default(),
        children: status
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let kind = match item.kind {
                    StatusKind::Text => Kind::Text,
                    StatusKind::Button => Kind::Button,
                    StatusKind::Icon => Kind::Icon,
                };
                Arc::new(Node {
                    origin: origin(item.id.as_str().into(), index as u64 + 1),
                    attachment: Attachment::Detached,
                    properties: Properties {
                        text: item.text.clone(),
                        icon: item.icon.as_deref().map(Into::into),
                        width: item.width,
                        label: item.label.clone(),
                        foreground: (kind != Kind::Button)
                            .then(|| crate::ui::theme::c().text_muted.0),
                        ..props(item.id.as_str().into(), kind)
                    },
                    motion: Default::default(),
                    children: Vec::new(),
                })
            })
            .collect(),
    });
    let send = Arc::new(move |origin: Origin, event| {
        if event != Payload::Click {
            return;
        }
        let app = state.get();
        let Some((active, current_generation, status)) = active_status(&app) else {
            return;
        };
        if active == view
            && current_generation == generation
            && status
                .items
                .iter()
                .any(|item| item.kind == StatusKind::Button && item.id == origin.id.as_ref())
            && let Some(runtime) = state.services()
        {
            runtime
                .previews
                .click(view, generation, origin.id.to_string());
        }
    });
    Some(crate::ui::extension_widgets::layer(rect, vec![root], send).key("preview-ui-layer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_maps_the_pointer_into_the_preview_even_outside_it() {
        // A preview of 200 x 100 points drawn at 400 x 200 pixels, starting at (50, 30).
        let press = Press {
            view: ViewId::new(1),
            rect: UiRect::new(50.0, 30.0, 250.0, 130.0),
            viewport: Viewport {
                width: 400,
                height: 200,
            },
        };
        assert_eq!(press.local(150.0, 80.0), (200.0, 100.0));
        assert_eq!(press.local(40.0, 30.0), (-20.0, 0.0), "left of the preview");
        assert_eq!(press.local(250.0, 200.0), (400.0, 340.0), "below it");
        assert!(press.contains(50.0, 30.0) && !press.contains(250.0, 80.0));
        assert!(!press.contains(49.9, 80.0) && !press.contains(100.0, 130.0));
    }
}

#[cfg(test)]
mod switch_tests {
    use super::*;
    use crate::app::state::{AppState, MainSurface};
    use crate::app::workspace::{OpenMode, PreparedTextFile};
    use crate::domain::document::DiskState;
    use crate::domain::preview::Owner;

    fn owner() -> Owner {
        Owner {
            id: "example.table".into(),
            digest: "digest".into(),
        }
    }

    fn previewed(path: &Path) -> PreparedTextFile {
        PreparedTextFile::with_disk_state(
            path.to_path_buf(),
            String::new(),
            DiskState::from_contents(""),
        )
        .with_preview(None, owner())
    }

    #[test]
    fn a_file_changes_between_its_preview_and_its_text_in_the_same_tab() {
        let path = PathBuf::from("table.csv");
        let mut app = AppState::new();
        let file = app
            .workspace
            .open_prepared_text(previewed(&path), OpenMode::Permanent);
        let view = app.workspace.active().unwrap();
        assert_eq!(app.main_surface(), MainSurface::FilePreview);

        // To its text: the tab, the pane and the view stay, the surface becomes the editor.
        let text = PreparedTextFile::new(path.clone(), "a,b\n1,2\n".into());
        assert!(app.workspace.switch_document_form(file, &path, text));
        assert_eq!(app.main_surface(), MainSurface::Editor);
        assert_eq!(app.workspace.active(), Some(view));
        assert_eq!(app.workspace.active_items().len(), 1);
        assert_eq!(app.workspace.view_document(view), Some(file));
        assert_eq!(app.workspace.documents[&file].buffer.text(), "a,b\n1,2\n");
        assert!(app.workspace.documents[&file].preview.is_none());

        // The same form is not a switch, and neither is another file.
        let same = PreparedTextFile::new(path.clone(), "other".into());
        assert!(!app.workspace.switch_document_form(file, &path, same));
        let elsewhere = PathBuf::from("other.csv");
        assert!(
            !app.workspace
                .switch_document_form(file, &path, previewed(&elsewhere))
        );
        assert_eq!(app.main_surface(), MainSurface::Editor);

        // Text with changes nobody saved is never replaced by a preview of the file on disk.
        let mut editor = app.workspace.document_editor_mut(file).unwrap();
        editor.select_all();
        loog_editor_core::normal::insert(&mut editor, "edited");
        assert!(
            !app.workspace
                .switch_document_form(file, &path, previewed(&path))
        );
        assert_eq!(app.main_surface(), MainSurface::Editor);
        assert_eq!(app.workspace.documents[&file].buffer.text(), "edited");
    }

    #[test]
    fn a_clean_text_goes_back_to_its_preview_with_a_new_incarnation() {
        let path = PathBuf::from("table.csv");
        let mut app = AppState::new();
        let file = app
            .workspace
            .open_prepared_text(previewed(&path), OpenMode::Permanent);
        let first = app.workspace.documents[&file].incarnation;
        let text = PreparedTextFile::new(path.clone(), "a\n".into());
        assert!(app.workspace.switch_document_form(file, &path, text));
        assert!(
            app.workspace
                .switch_document_form(file, &path, previewed(&path))
        );
        assert_eq!(app.main_surface(), MainSurface::FilePreview);
        assert_ne!(
            app.workspace.documents[&file].incarnation, first,
            "a preview session of the first form is not taken for this one"
        );
    }

    #[test]
    fn the_tree_offers_the_other_form_only_where_there_is_one() {
        let table = Some(Some("Table"));
        // Shown as its preview: always text. The extension need not be asked.
        assert_eq!(
            tree_form(Some(true), None),
            Some((Form::Text, "Open as Text".into()))
        );
        // Open as text: its preview, named by the extension, and only while one is enabled.
        assert_eq!(
            tree_form(Some(false), table),
            Some((Form::Preview, "Open as Table".into()))
        );
        assert_eq!(
            tree_form(Some(false), Some(None)),
            Some((Form::Preview, "Open as Preview".into()))
        );
        assert_eq!(tree_form(Some(false), None), None);
        // Not open: it would open as its preview, so the text is the other form.
        assert_eq!(
            tree_form(None, table),
            Some((Form::Text, "Open as Text".into()))
        );
        assert_eq!(tree_form(None, None), None);
    }
}
