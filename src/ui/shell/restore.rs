//! What the window looked like is kept in the session file and put back at the
//! next start: the folder, the panes and their tabs, and the terminals.

use super::*;
use crate::domain::identity::{FileId, PaneId, ViewId};
use crate::domain::workspace_session::{self as layout, EditorLayout, SavedView};
use crate::features::terminal::model::{ProvidedTerminal, TerminalModel};
use crate::features::terminal::ShellKind;
use crate::ui::recents;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub(crate) struct Store {
    file: PathBuf,
    /// A layout this version cannot read is left in the file as it is.
    keeps_layout: bool,
    /// What was last written, to write only when something changes.
    written: u64,
}

fn field<T: serde::de::DeserializeOwned + Default>(session: &Value, name: &str) -> T {
    session.get(name).cloned().and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default()
}

impl Shell {
    /// Keeps the session in `file` from now on, first putting back what it
    /// holds. With `only` a folder was named at the start: what was open in
    /// another one is not brought back.
    pub(crate) fn keep_session(&mut self, file: PathBuf, only: Option<&Path>) {
        let session: Value =
            crate::infrastructure::session_filesystem::read_json(&file).unwrap_or(Value::Null);
        let saved: Option<EditorLayout> = field(&session, "editor_layout");
        let keeps_layout = saved.is_none() && session.get("editor_layout").is_some_and(|v| !v.is_null());
        let folders: Vec<PathBuf> = field(&session, "open_folders");
        let mut folders = folders.into_iter().map(recents::plain).filter(|path| path.is_dir());
        let folder = folders.next();
        let elsewhere = only.is_some_and(|path| path.is_dir() && Some(path) != folder.as_deref());
        if !elsewhere {
            if let Some(folder) = folder {
                self.open_path(folder, OpenMode::Permanent);
            }
            for folder in folders {
                self.explorer.add(folder);
            }
            if let Some(saved) = saved {
                self.restore_editors(saved);
            }
            self.restore_terminals(&session);
        }
        self.store = Some(Store { file, keeps_layout, written: 0 });
    }

    fn restore_editors(&mut self, saved: EditorLayout) {
        if saved.validate().is_err() {
            return;
        }
        let mut contents = Vec::new();
        let shape = layout::restored_shape(saved.root, &mut contents);
        let panes = self.workspace.restore_layout(shape);
        let mut restored: Vec<Vec<Option<ViewId>>> = Vec::new();
        let mut associations = Vec::new();
        for (&pane, (items, active)) in panes.iter().zip(contents) {
            self.workspace.activate_pane(pane);
            let mut views = vec![None; items.len()];
            let (mut first, mut chosen) = (None, None);
            for (index, saved) in items.into_iter().enumerate() {
                let Some(view) = self.restore_tab(pane, &saved) else { continue };
                views[index] = Some(view);
                if let Some(reference) = saved.association() {
                    associations.push((view, reference));
                }
                first.get_or_insert(view);
                if active == Some(index) {
                    chosen = Some(view);
                }
            }
            if let Some(view) = chosen.or(first) {
                self.workspace.activate(pane, view);
            }
            restored.push(views);
        }
        for (view, reference) in associations {
            let source = restored.get(reference.pane).and_then(|pane| pane.get(reference.item)).copied().flatten();
            if let (Some(source), Some(value)) = (source, self.workspace.views.get_mut(&view)) {
                value.associated_source = Some(source);
            }
        }
        // Panes nothing could be put back into are not kept.
        for &pane in &panes {
            if self.workspace.pane(pane).is_some_and(|pane| pane.is_empty()) {
                self.workspace.close_pane(pane);
            }
        }
        let focus = panes
            .get(saved.active_pane)
            .copied()
            .filter(|pane| self.workspace.pane(*pane).is_some())
            .unwrap_or_else(|| self.workspace.pane_ids()[0]);
        self.workspace.activate_pane(focus);
    }

    fn restore_tab(&mut self, pane: PaneId, saved: &SavedView) -> Option<ViewId> {
        let resource = saved.resource();
        let existing: Option<FileId> = self.workspace.file_id_for_resource(&resource);
        let document = match (existing, saved) {
            (Some(document), _) => document,
            (None, SavedView::Text { path, .. }) => {
                if !path.is_file() {
                    return None;
                }
                documents::open(&mut self.workspace, path.clone(), OpenMode::Permanent)
            }
            (None, SavedView::Resource { resource, root, name, encoding, .. }) => {
                let prepared = crate::domain::workspace::PreparedTextFile::offline(
                    resource.clone(),
                    name.clone(),
                    encoding.clone(),
                )
                .with_provider_root(root.clone());
                self.workspace.open_prepared_text(prepared, OpenMode::Permanent)
            }
        };
        // Opening made a tab of its own; the one put back takes its place.
        let temporary = existing.is_none().then(|| self.workspace.active()).flatten();
        if let Some(encoding) = saved.encoding() {
            if let Some(open) = self.workspace.documents.get_mut(&document) {
                open.recovery = Some(encoding.clone());
                if open.open_error.is_none() || encoding.unsaved_text.is_some() {
                    crate::domain::workspace::restore_encoding(open);
                }
            }
        }
        let view = self.workspace.restore_view(pane, document, saved);
        if let SavedView::Text { folds, .. } = saved {
            self.restore_folds(view, folds);
        }
        if let Some(temporary) = temporary {
            self.workspace.close_item(pane, temporary);
        }
        Some(view)
    }

    fn restore_terminals(&mut self, session: &Value) {
        let height: Option<f32> = field(session, "terminal_height");
        if let Some(height) = height {
            self.terminals.height = height;
        }
        let shells: Vec<ShellKind> = field(session, "terminal_tabs");
        if shells.is_empty() {
            return;
        }
        let groups: Vec<usize> = field(session, "terminal_groups");
        let active: Option<usize> = field(session, "active_terminal");
        let mut model = TerminalModel::restored_with_groups(shells, active, &groups);
        model.restore_widths(&field::<Vec<f32>>(session, "terminal_widths"));
        model.restore_purposes(&field::<Vec<Option<String>>>(session, "terminal_purposes"));
        model.restore_titles(&field::<Vec<Option<String>>>(session, "terminal_titles"));
        model.restore_directories(&field::<Vec<Option<PathBuf>>>(session, "terminal_directories"));
        model.restore_resources(&field::<Vec<Option<ProvidedTerminal>>>(session, "terminal_resources"));
        self.terminals.restore(model, field(session, "show_terminal"));
    }

    /// Writes the session if the folder, a tab or a terminal has come or gone.
    pub(super) fn note_session(&mut self) {
        let Some(store) = &self.store else { return };
        let mut hasher = DefaultHasher::new();
        self.explorer.roots().hash(&mut hasher);
        for pane in self.workspace.pane_ids() {
            if let Some(state) = self.workspace.pane(pane) {
                format!("{pane:?} {:?} {:?}", state.items(), state.active()).hash(&mut hasher);
            }
        }
        let terminals = &self.terminals.model;
        format!("{:?} {:?}", terminals.shells(), terminals.active_index()).hash(&mut hasher);
        format!(
            "{:?} {:?} {:?} {:?}",
            terminals.saved_groups(),
            terminals.titles(),
            terminals.purposes(),
            terminals.directories()
        )
        .hash(&mut hasher);
        // Written once a drag of a split ends, not along the way.
        if self.drag.is_none() {
            format!("{:?}", terminals.widths()).hash(&mut hasher);
        }
        self.terminals.open.hash(&mut hasher);
        let now = hasher.finish();
        if now != store.written {
            self.save_session();
            if let Some(store) = &mut self.store {
                store.written = now;
            }
        }
    }

    pub(super) fn save_session(&mut self) {
        let Some(store) = &self.store else { return };
        let folds = |view| self.saved_folds(view);
        let editors = layout::capture_with_folds(&self.workspace.core, None, &folds);
        let model = &self.terminals.model;
        let mut fields = serde_json::Map::new();
        let mut put = |name: &str, value: serde_json::Result<Value>| {
            if let Ok(value) = value {
                fields.insert(name.to_owned(), value);
            }
        };
        let folders = self.explorer.roots();
        put("open_folders", serde_json::to_value(folders));
        if !store.keeps_layout {
            put("editor_layout", serde_json::to_value(editors));
        }
        put("terminal_tabs", serde_json::to_value(model.shells()));
        put("terminal_groups", serde_json::to_value(model.saved_groups()));
        put("terminal_widths", serde_json::to_value(model.widths()));
        put("terminal_purposes", serde_json::to_value(model.purposes()));
        put("terminal_titles", serde_json::to_value(model.titles()));
        put("terminal_directories", serde_json::to_value(model.directories()));
        put("terminal_resources", serde_json::to_value(model.resources()));
        put("active_terminal", serde_json::to_value(model.active_index()));
        put("show_terminal", serde_json::to_value(self.terminals.open));
        put("terminal_height", serde_json::to_value(self.terminals.height));
        recents::write_fields(&store.file, fields, &[]);
    }
}
