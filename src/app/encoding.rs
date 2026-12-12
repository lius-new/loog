//! Status bar encoding selection updates the editor and never writes to disk.
use crate::app::context::AppContext;
use crate::domain::{encoding::TextFormat, identity::FileId};
use std::path::Path;
#[derive(Clone)]
pub struct Picker {
    pub document: FileId,
    pub suggested: Option<TextFormat>,
    pub formats: Vec<TextFormat>,
    pub selected: usize,
    /// The first row shown.
    pub scroll: usize,
    /// How many rows the menu shows, as the view last drew it.
    pub rows: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Picker {
    fn rows(&self) -> usize {
        self.rows
            .load(std::sync::atomic::Ordering::Relaxed)
            .clamp(1, self.formats.len().max(1))
    }

    /// An arrow key: one row on, stopping at the ends, and the list follows it.
    fn step(&mut self, down: bool) {
        self.selected = if down {
            (self.selected + 1).min(self.formats.len().saturating_sub(1))
        } else {
            self.selected.saturating_sub(1)
        };
        self.scroll = crate::ui::action_menu::scrolled_to(
            self.scroll,
            self.selected,
            self.rows(),
            self.formats.len(),
        );
    }

    /// The wheel: the list moves, the selection stays.
    fn scroll_by(&mut self, rows: isize) {
        let last = self.formats.len().saturating_sub(self.rows());
        self.scroll = self.scroll.saturating_add_signed(rows).min(last);
    }
}
pub fn open(state: &AppContext) {
    state.update(|app| {
        if let Some(id) = app.workspace.active_document()
            && let Some(doc) = app.workspace.documents.get(&id).filter(|d| d.is_text())
        {
            let options = doc
                .meta
                .provider_root
                .as_ref()
                .map_or_else(
                    || app.settings_at(doc.meta.local_path()),
                    |root| super::resource_project::settings(app, root),
                )
                .encoding;
            let bytes = doc
                .encoding_bytes
                .clone()
                .or_else(|| doc.disk_bytes.clone())
                .or_else(|| {
                    crate::features::encoding::encode(&doc.saved_text, doc.saved_format)
                        .ok()
                        .map(std::sync::Arc::new)
                });
            let suggested = bytes
                .as_ref()
                .and_then(|bytes| crate::features::encoding::suggest(bytes, &options));
            let mut formats = TextFormat::choices();
            if let Some(index) =
                suggested.and_then(|format| formats.iter().position(|f| *f == format))
            {
                let format = formats.remove(index);
                formats.insert(0, format);
            }
            let selected = formats.iter().position(|f| *f == doc.format()).unwrap_or(0);
            // The view clamps this to what fits once it knows; until then the whole list.
            let rows = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(formats.len()));
            app.chrome.encoding = Some(Picker {
                document: id,
                suggested,
                scroll: selected.saturating_sub(3),
                formats,
                selected,
                rows,
            });
        }
    });
}
pub fn select(state: &AppContext, format: TextFormat) {
    state.update(|app| {
        let Some(picker) = app.chrome.encoding.as_ref() else {
            return;
        };
        let id = picker.document;
        match app.workspace.set_encoding(id, format) {
            Ok(changed) => {
                if changed {
                    app.workspace.promote_active_preview();
                }
                app.chrome.encoding = None;
            }
            Err(error) => app.show_error(error),
        }
    });
}
/// Choose the row the keys are on.
fn accept(state: &AppContext) {
    let app = state.get();
    if let Some(format) = app
        .chrome
        .encoding
        .as_ref()
        .and_then(|picker| picker.formats.get(picker.selected).copied())
    {
        select(state, format);
    }
}
pub fn key(state: &AppContext, event: &lgui::core::KeyboardEvent) -> bool {
    use lgui::core::{LogicalKey, NamedKey as Key};
    let LogicalKey::Named(key) = &event.key else {
        return false;
    };
    match key {
        Key::Escape => {
            state.update(|app| app.chrome.encoding = None);
            true
        }
        Key::ArrowDown | Key::ArrowUp => {
            state.update(|app| {
                if let Some(p) = app.chrome.encoding.as_mut() {
                    p.step(*key == Key::ArrowDown);
                }
            });
            true
        }
        Key::Enter => {
            accept(state);
            true
        }
        _ => false,
    }
}

pub(crate) fn prepare(path: &Path) -> Result<crate::app::workspace::PreparedTextFile, String> {
    if crate::domain::media::is_raster(path) {
        let (image, disk) = crate::infrastructure::image_filesystem::load(path)
            .map_err(|e| format!("Could not open {}: {e}", path.display()))?;
        return Ok(crate::app::workspace::PreparedTextFile::image(
            path.to_path_buf(),
            image,
            disk,
        ));
    }
    if crate::infrastructure::document_filesystem::opens_in_place(path) {
        // Over the load limit a file in another encoding is decoded to a temporary UTF-8 copy;
        // under it, one that is not UTF-8 is read whole below, which gives it every feature.
        let opened = if crate::infrastructure::document_filesystem::exceeds_load_limit(path) {
            crate::infrastructure::document_filesystem::open_large(path)
        } else {
            crate::infrastructure::document_filesystem::open_file_backed(path)
        };
        match opened {
            Ok((file, state)) => {
                return Ok(crate::app::workspace::PreparedTextFile::file_backed(
                    path.to_path_buf(),
                    loog_editor_core::text::TextBuffer::from_source(std::sync::Arc::new(file)),
                    state,
                ));
            }
            // Not UTF-8, or binary. A file that fits is read whole, which can decode it.
            Err(error)
                if error.kind() == std::io::ErrorKind::InvalidData
                    && !crate::infrastructure::document_filesystem::exceeds_load_limit(path) => {}
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                return Err(format!(
                    "Could not open {}: it is binary, or not valid text in the encoding found from its start ({error}).",
                    path.display()
                ));
            }
            Err(error) => return Err(format!("Could not open {}: {error}", path.display())),
        }
    }
    let (decoded, state) = crate::infrastructure::document_filesystem::read_encoded(
        path,
        None,
        crate::infrastructure::document_filesystem::MAX_EDITABLE_FILE_BYTES,
    )
    .map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    Ok(
        crate::app::workspace::PreparedTextFile::with_encoding(path.to_path_buf(), decoded, state)
            .with_file_options(crate::infrastructure::editorconfig::load(path)),
    )
}

pub fn binding(state: &AppContext) -> crate::ui::chrome::encoding_binding::Binding {
    use crate::ui::chrome::encoding_binding::{Binding, Command, Frame};
    let reader = state.clone();
    let writer = state.clone();
    Binding::new(
        move || {
            let app = reader.get();
            let picker = app.chrome.encoding.as_ref()?;
            Some(Frame {
                selected: picker.selected,
                scroll: picker.scroll,
                rows: picker.rows.clone(),
                suggested: picker.suggested,
                current: app
                    .workspace
                    .documents
                    .get(&picker.document)
                    .map(|d| d.format()),
                formats: picker.formats.clone(),
            })
        },
        move |command| match command {
            Command::Close => writer.update(|a| a.chrome.encoding = None),
            Command::Select(f) => select(&writer, f),
            Command::Move(down) => writer.update(|a| {
                if let Some(p) = a.chrome.encoding.as_mut() {
                    p.step(down);
                }
            }),
            Command::Scroll(rows) => writer.update(|a| {
                if let Some(p) = a.chrome.encoding.as_mut() {
                    p.scroll_by(rows);
                }
            }),
            Command::Accept => accept(&writer),
            Command::Hover(index) => {
                writer.try_update(|app| {
                    let Some(picker) = app.chrome.encoding.as_mut() else {
                        return false;
                    };
                    if picker.selected == index {
                        return false;
                    }
                    picker.selected = index;
                    true
                });
            }
        },
    )
}

#[cfg(test)]
mod picker_tests {
    use super::*;

    fn picker(len: usize, rows: usize) -> Picker {
        Picker {
            document: crate::domain::identity::FileId::new(1),
            suggested: None,
            formats: TextFormat::choices()
                .into_iter()
                .cycle()
                .take(len)
                .collect(),
            selected: 0,
            scroll: 0,
            rows: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(rows)),
        }
    }

    #[test]
    fn the_arrow_keys_stop_at_the_ends_and_the_list_follows_them() {
        let mut p = picker(30, 10);
        p.step(false);
        assert_eq!((p.selected, p.scroll), (0, 0));
        for _ in 0..12 {
            p.step(true);
        }
        assert_eq!((p.selected, p.scroll), (12, 3), "the row stays in view");
        for _ in 0..5 {
            p.step(false);
        }
        assert_eq!(
            (p.selected, p.scroll),
            (7, 3),
            "no jump while it is in view"
        );
        for _ in 0..40 {
            p.step(true);
        }
        assert_eq!((p.selected, p.scroll), (29, 20));
    }

    #[test]
    fn the_wheel_moves_the_list_and_not_the_selection_and_stops_at_the_ends() {
        let mut p = picker(30, 10);
        p.scroll_by(-3);
        assert_eq!(p.scroll, 0);
        p.scroll_by(8);
        assert_eq!((p.selected, p.scroll), (0, 8));
        p.scroll_by(100);
        assert_eq!(p.scroll, 20);
    }
}
