//! Editor tab lifecycle for file preview sessions. The plugin owns its surface.
use super::{context::AppContext, state::AppState, workspace::PreparedTextFile};
use crate::domain::preview::{Event, Frame, MAX_EDGE, Owner, Viewport};
use crate::domain::workspace::OpenDocument;
use crate::domain::{document::DiskState, identity::ViewId, pane_layout::PaneId};
use crate::infrastructure::extensions::{preview, tasks::Spec};
use lgui::core::{UiFocusHandle, UiId};
use lgui::prelude::{Element, UiRect, group};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

type Renderer = (Owner, Spec);
type Source = (u64, u64);

pub(super) fn renderer(state: &AppContext, path: &Path) -> Option<Result<Renderer, String>> {
    state.services()?.extensions()?.file_preview(path, None)
}

pub(super) fn prepare_local(path: &Path, owner: Owner) -> Result<PreparedTextFile, String> {
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > preview::INPUT_LIMIT {
        return Err("The preview requires a regular file of at most 64 MiB.".into());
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

fn read_local(path: &Path, expected: &DiskState) -> Result<Arc<Vec<u8>>, String> {
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let before = file.metadata().map_err(|error| error.to_string())?;
    if !before.is_file() || before.len() > preview::INPUT_LIMIT {
        return Err("The preview requires a regular file of at most 64 MiB.".into());
    }
    let changed = || "The file changed while opening. Open it again to preview it.".to_owned();
    if before.len() != expected.size || before.modified().ok() != expected.modified_time {
        return Err(changed());
    }
    let mut bytes = Vec::new();
    file.take(preview::INPUT_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    let after = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if before.len() != bytes.len() as u64
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
    {
        return Err(changed());
    }
    Ok(Arc::new(bytes))
}

#[derive(Clone)]
pub(crate) struct View {
    generation: u64,
    revision: u64,
    source: Source,
    frame: Option<Frame>,
    error: Option<String>,
}
pub(crate) type Views = HashMap<ViewId, View>;

#[derive(Default)]
pub(crate) struct Sessions {
    next: AtomicU64,
    running: Mutex<HashMap<ViewId, Running>>,
}
struct Running {
    source: Source,
    requested: Viewport,
    session: Option<preview::Session>,
}

impl Sessions {
    pub(super) fn shutdown(&self) {
        self.running.lock().unwrap().clear();
    }

    fn show(&self, state: &AppContext, view: ViewId, doc: &OpenDocument, viewport: Viewport) {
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
        let result = result.and_then(|(_, spec)| {
            let cached = doc.disk_bytes.clone();
            let local = doc.meta.local_path().map(Path::to_path_buf);
            let disk = doc.disk_state.clone();
            let input = move || match (cached, local) {
                (Some(bytes), _) => Ok(bytes),
                (None, Some(path)) => read_local(&path, &disk),
                (None, None) => Err("The preview source is missing.".into()),
            };
            preview::Session::start(spec, input, viewport, move |result| {
                let state = ready.clone();
                application.post(move || publish(&state, view, generation, source, result));
            })
        });
        let (session, error) = match result {
            Ok(session) => (Some(session), None),
            Err(error) => (None, Some(error)),
        };
        state.model().try_update(|app| {
            app.editor.previews.insert(
                view,
                View {
                    generation,
                    source,
                    revision: 0,
                    frame: None,
                    error,
                },
            );
            true
        });
        running.insert(
            view,
            Running {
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
        runtime
            .previews
            .running
            .lock()
            .unwrap()
            .retain(|view, entry| still_open(*view, entry.source));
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
    runtime.previews.show(&state, view, doc, viewport);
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
    crate::ui::file_preview::render(
        rect,
        id,
        focus,
        viewport,
        &key,
        revision,
        publication.and_then(|current| current.frame.as_ref()),
        Arc::new(move |event| {
            if let Some(runtime) = state.services() {
                if matches!(event, Event::Pointer { phase: "down", .. }) {
                    state.try_update(|app| {
                        if app.workspace.active_pane() == pane {
                            return false;
                        }
                        app.workspace.activate_pane(pane);
                        true
                    });
                }
                runtime.previews.send(view, event)
            } else {
                false
            }
        }),
    )
}

fn publish(
    state: &AppContext,
    view: ViewId,
    generation: u64,
    source: Source,
    result: Result<Frame, String>,
) {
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
            Ok(frame) => {
                current.revision = current.revision.wrapping_add(1);
                current.frame = Some(frame);
            }
            Err(error) => current.error = Some(error),
        }
        true
    });
}
