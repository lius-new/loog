//! Making, renaming and removing what the file list shows.

use super::controls::{theme};
use crate::features::localization::{tr, tr_with};
use super::super::kit::Field;
use super::*;
use crate::features::explorer::ports::FileOpsPort;
use crate::features::explorer::ExplorerTargetKind;
use crate::infrastructure::explorer_filesystem::ExplorerFilesystem;
use loog_render::{Key, Modifiers};

/// What the name being typed is for.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Naming {
    File(PathBuf),
    Folder(PathBuf),
    Rename(PathBuf),
    /// A new name for the symbol now called this.
    Symbol(String),
    /// A file association, typed as a pattern and a language.
    Association,
    /// The address of a repository to clone.
    Clone,
}

pub(crate) struct Prompt {
    pub(crate) field: Field,
    pub(crate) naming: Naming,
    /// What is wrong with what was typed.
    pub(crate) error: Option<String>,
}

impl Shell {
    pub(super) fn tree_menu(&mut self, x: f32, y: f32, row: Option<usize>) {
        let Some(root) = self.explorer.root().map(Path::to_path_buf) else { return };
        let row = row.and_then(|row| self.explorer.rows.get(row));
        let folder = match row {
            Some(row) if row.is_dir => row.path.clone(),
            Some(row) => row.path.parent().map_or(root, Path::to_path_buf),
            None => root,
        };
        let mut rows = vec![
            (tr("New File…").to_owned(), Command::Name(Naming::File(folder.clone()))),
            (tr("New Folder…").to_owned(), Command::Name(Naming::Folder(folder.clone()))),
        ];
        if let Some(row) = row {
            self.explorer.selected = Some(row.path.clone());
            rows.push((tr("Rename…").into(), Command::Name(Naming::Rename(row.path.clone()))));
            rows.push((tr("Move to Recycle Bin").into(), Command::Delete(row.path.clone())));
            rows.push((tr("Copy").into(), Command::Clip(row.path.clone(), false)));
            rows.push((tr("Cut").into(), Command::Clip(row.path.clone(), true)));
            rows.push((tr("Reveal in File Explorer").into(), Command::Reveal(row.path.clone())));
        }
        if self.clipped.is_some() {
            rows.push((tr("Paste").into(), Command::PasteInto(folder)));
        }
        rows.push((tr("Refresh").into(), Command::RefreshTree));
        self.popup = Some(Popup { x, y, rows, selected: None });
    }

    pub(super) fn prompt_name(&mut self, naming: Naming) {
        let mut field = Field::default();
        let current = match &naming {
            Naming::Rename(path) => Some(file_name(path)),
            Naming::Symbol(name) => Some(name.clone()),
            _ => None,
        };
        if let Some(current) = current {
            field.set(&current);
            field.edit.select_all();
        }
        self.popup = None;
        self.prompt = Some(Prompt { field, naming, error: None });
    }

    pub(super) fn prompt_key(&mut self, key: Key, mods: Modifiers) -> bool {
        let Some(prompt) = &mut self.prompt else { return false };
        match key {
            Key::Enter => self.accept_name(),
            Key::Escape => self.prompt = None,
            _ => return prompt.field.key(key, mods),
        }
        true
    }

    fn accept_name(&mut self) {
        let Some(prompt) = &self.prompt else { return };
        let name = prompt.field.text().trim().to_owned();
        if prompt.naming == Naming::Clone {
            self.accept_clone_url(&name);
            return;
        }
        if name.is_empty() {
            return;
        }
        let naming = prompt.naming.clone();
        if naming == Naming::Association {
            if self.add_association(&name) {
                self.prompt = None;
            }
            return;
        }
        if let Naming::Symbol(old) = &naming {
            let unchanged = *old == name;
            self.prompt = None;
            if !unchanged {
                self.rename_symbol(name);
            }
            return;
        }
        let target = match &naming {
            Naming::File(folder) | Naming::Folder(folder) => folder.join(&name),
            Naming::Rename(path) => path.with_file_name(&name),
            Naming::Symbol(_) | Naming::Association | Naming::Clone => return,
        };
        let unchanged = matches!(&naming, Naming::Rename(path) if *path == target);
        // A rename that only changes the case of a letter finds itself.
        let taken = target.exists()
            && !matches!(&naming, Naming::Rename(path)
                if path.to_string_lossy().eq_ignore_ascii_case(&target.to_string_lossy()));
        if unchanged {
            self.prompt = None;
            return;
        }
        if taken {
            self.message = Some(tr_with("{name} already exists", &[("name", &name)]));
            return;
        }
        let files = ExplorerFilesystem;
        let done = match &naming {
            Naming::File(_) => files.create_file(&target),
            Naming::Folder(_) => files.create_folder(&target),
            Naming::Rename(path) => files.rename(path, &target),
            Naming::Symbol(_) | Naming::Association | Naming::Clone => return,
        };
        self.prompt = None;
        if let Err(error) = done {
            self.message = Some(error.to_string());
            return;
        }
        if let Naming::Rename(path) = &naming {
            if target.is_dir() {
                self.workspace.move_open_paths_under(path, &target);
            } else {
                self.workspace.move_open_path(path, target.clone());
            }
        }
        self.explorer.refresh();
        self.explorer.selected = Some(target.clone());
        if matches!(naming, Naming::File(_)) {
            self.open_path(target, OpenMode::Permanent);
        }
    }

    /// Copies or moves what was taken from the list into `folder`, never over
    /// something that is there.
    pub(super) fn paste_into(&mut self, folder: PathBuf) {
        let Some((source, cut)) = self.clipped.clone() else { return };
        let target = free_name(&folder, &source);
        if folder.starts_with(&source) {
            self.message = Some(tr("A folder cannot be moved into itself").into());
            return;
        }
        let done = if cut {
            if source.parent() == Some(folder.as_path()) {
                return;
            }
            ExplorerFilesystem.rename(&source, &target)
        } else {
            copy_tree(&source, &target)
        };
        if let Err(error) = done {
            self.message = Some(error.to_string());
        } else if cut {
            self.clipped = None;
            if target.is_dir() {
                self.workspace.move_open_paths_under(&source, &target);
            } else {
                self.workspace.move_open_path(&source, target.clone());
            }
        }
        self.explorer.refresh();
        self.explorer.selected = Some(target);
    }

    pub(super) fn ask_delete(&mut self, path: PathBuf) {
        let name = file_name(&path);
        let unsaved = self
            .workspace
            .core
            .documents
            .values()
            .any(|d| d.is_dirty() && d.meta.local_path().is_some_and(|p| p.starts_with(&path)));
        self.popup = None;
        self.dialog = Some(Dialog {
            title: tr_with("Move {name} to the Recycle Bin?", &[("name", &name)]),
            message: if unsaved {
                tr("Unsaved changes in it will be lost.").into()
            } else {
                tr("It can be restored from the Recycle Bin.").into()
            },
            buttons: vec![(tr("Cancel"), Command::Dismiss), (tr("Move to Recycle Bin"), Command::ConfirmDelete(path))],
            selected: 0,
        });
    }

    pub(super) fn delete(&mut self, path: &Path) {
        match ExplorerFilesystem.move_to_trash(path) {
            // The shell let the user back out.
            Ok(false) => {}
            Ok(true) => {
                self.workspace.close_paths_under(path);
                self.explorer.refresh();
            }
            Err(error) => self.message = Some(error),
        }
    }

    pub(super) fn reveal(&mut self, path: &Path) {
        let kind = if path.is_dir() {
            ExplorerTargetKind::Directory
        } else {
            ExplorerTargetKind::File
        };
        if let Err(error) = ExplorerFilesystem.reveal(path, kind) {
            self.message = Some(error.to_string());
        }
    }

    pub(super) fn draw_prompt(&mut self, canvas: &mut Canvas<'_>) {
        let Some(prompt) = &self.prompt else { return };
        self.hits.push(Rect::new(0.0, 0.0, self.window.0, self.window.1), Hit::Backdrop);
        let width = 480.0_f32.min(self.window.0 - 32.0);
        let tall = if prompt.error.is_some() { 92.0 } else { 72.0 };
        let area = Rect::new((self.window.0 - width) * 0.5, TITLE_H + 8.0, width, tall);
        loog_ui::kit::framed(canvas, &theme(), area, 8.0, c().surface);
        self.hits.push(area, Hit::Palette);
        let title = match &prompt.naming {
            Naming::File(_) => tr("Name of the new file"),
            Naming::Folder(_) => tr("Name of the new folder"),
            Naming::Rename(_) => tr("New name"),
            Naming::Symbol(_) => tr("Rename this symbol to"),
            Naming::Association => tr("A path pattern and a language, such as *.conf ini"),
            Naming::Clone => tr("Clone Repository..."),
        };
        canvas.text(area.x + 12.0, area.y + 10.0, 12.0, c().text_dim, title);
        let field = Rect::new(area.x + 8.0, area.y + 32.0, width - 16.0, 30.0);
        let hint = if prompt.naming == Naming::Clone { "https://…" } else { "" };
        prompt.field.draw(canvas, field, hint);
        if let Some(error) = &prompt.error {
            canvas.text_fit(area.x + 12.0, area.y + 68.0, width - 24.0, 12.0, c().error, error);
        }
    }
}

/// `source`'s name in `folder`, or that name numbered if it is taken.
fn free_name(folder: &Path, source: &Path) -> PathBuf {
    let plain = folder.join(source.file_name().unwrap_or_default());
    if !plain.exists() {
        return plain;
    }
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let end = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..)
        .map(|n| folder.join(format!("{stem} {n}{end}")))
        .find(|path| !path.exists())
        .expect("some number is free")
}

fn copy_tree(source: &Path, target: &Path) -> std::io::Result<()> {
    // A link is left alone rather than followed out of the folder.
    let kind = std::fs::symlink_metadata(source)?.file_type();
    if kind.is_symlink() {
        return Ok(());
    }
    if !kind.is_dir() {
        return std::fs::copy(source, target).map(drop);
    }
    std::fs::create_dir(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        copy_tree(&entry.path(), &target.join(entry.file_name()))?;
    }
    Ok(())
}
