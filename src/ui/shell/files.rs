//! Making, renaming and removing what the file list shows.

use crate::domain::notification_center::Severity;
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
    /// The address of a repository to clone.
    Clone,
    /// A branch made from the current commit.
    Branch,
    /// A branch made from this revision.
    BranchAt(String),
    /// Another name for this branch.
    RenameBranch(String),
    /// A remote to add: its name first, then its address.
    AddRemote,
    AddRemoteUrl(String),
    /// Another address, or another name, for this remote.
    RemoteUrl(String),
    RemoteName(String),
    /// A tag on this commit, or on the current one.
    Tag(Option<String>),
    /// The text of an extension's setting.
    Setting(Box<crate::features::extensions::settings::Shown>),
    /// The line of the file to go to.
    Line,
}

impl Naming {
    /// Whether the name is one Git is given.
    fn is_of_git(&self) -> bool {
        matches!(
            self,
            Naming::Branch
                | Naming::Tag(_)
                | Naming::BranchAt(_)
                | Naming::RenameBranch(_)
                | Naming::AddRemote
                | Naming::AddRemoteUrl(_)
                | Naming::RemoteUrl(_)
                | Naming::RemoteName(_)
        )
    }
}

#[derive(Clone)]
pub(crate) struct Prompt {
    pub(crate) field: Field,
    pub(crate) naming: Naming,
    /// What is wrong with what was typed.
    pub(crate) error: Option<String>,
}

impl Shell {
    pub(super) fn prompt_name(&mut self, naming: Naming) {
        let mut field = Field::default();
        let current = match &naming {
            Naming::Rename(path) => Some(file_name(path)),
            Naming::RenameBranch(name) | Naming::RemoteName(name) => Some(name.clone()),
            Naming::Setting(shown) => shown.value.as_str().map(str::to_owned),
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
        // An empty text is a value like any other.
        if let Naming::Setting(shown) = &prompt.naming {
            let shown = shown.clone();
            self.prompt = None;
            self.change_extension_setting(&shown, Some(serde_json::Value::String(name)));
            return;
        }
        if name.is_empty() {
            return;
        }
        if prompt.naming == Naming::Line {
            self.prompt = None;
            self.go_to_line(&name);
            return;
        }
        let naming = prompt.naming.clone();
        if naming.is_of_git() {
            self.accept_ref_name(naming, name);
            return;
        }
        let target = match &naming {
            Naming::File(folder) | Naming::Folder(folder) => folder.join(&name),
            Naming::Rename(path) => path.with_file_name(&name),
            _ => return,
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
            self.tell(Severity::Warning, tr_with("{name} already exists", &[("name", &name)]));
            return;
        }
        let files = ExplorerFilesystem;
        let done = match &naming {
            Naming::File(_) => files.create_file(&target),
            Naming::Folder(_) => files.create_folder(&target),
            Naming::Rename(path) => files.rename(path, &target),
            _ => return,
        };
        self.prompt = None;
        if let Err(error) = done {
            self.report_failure("explorer", "Explorer", "Could not change the file", error.to_string(), None);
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
            self.tell(Severity::Warning, tr("A folder cannot be moved into itself"));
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
            self.report_failure("explorer", "Explorer", "Could not change the file", error.to_string(), None);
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
            parts: Vec::new(),
            link: None,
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
            Err(error) => self.report_failure("explorer", "Explorer", "Could not change the file", error, None),
        }
    }

    pub(super) fn reveal(&mut self, path: &Path) {
        let kind = if path.is_dir() {
            ExplorerTargetKind::Directory
        } else {
            ExplorerTargetKind::File
        };
        if let Err(error) = ExplorerFilesystem.reveal(path, kind) {
            self.tell(Severity::Error, error.to_string());
        }
    }

    pub(super) fn draw_prompt(&mut self, canvas: &mut Canvas<'_>) {
        let open = self.prompt.is_some();
        if open {
            self.prompt_leaving = self.prompt.clone();
        }
        let Some(prompt) = self.prompt_leaving.clone() else { return };
        let width = 480.0_f32.min(self.window.0 - 32.0);
        let tall = if prompt.error.is_some() { 92.0 } else { 72.0 };
        let area = Rect::new((self.window.0 - width) * 0.5, TITLE_H + 8.0, width, tall);
        let there = self.draw_modal(canvas, "prompt", area, false, open, |shell, canvas| {
        shell.hits.push(area, Hit::Palette);
        let title = match &prompt.naming {
            Naming::File(_) => tr("Name of the new file"),
            Naming::Folder(_) => tr("Name of the new folder"),
            Naming::Rename(_) => tr("New name"),
            Naming::Clone => tr("Clone Repository..."),
            Naming::Branch | Naming::BranchAt(_) => tr("Name of the new branch"),
            Naming::RenameBranch(_) | Naming::RemoteName(_) => tr("New name"),
            Naming::AddRemote => tr("Name of the new remote"),
            Naming::AddRemoteUrl(_) => tr("Address of the remote"),
            Naming::RemoteUrl(_) => tr("New address"),
            Naming::Tag(_) => tr("Name of the new tag"),
            Naming::Setting(shown) => shown.decl.title.as_deref().unwrap_or(&shown.decl.key),
            Naming::Line => tr("Go to line, or line:column"),
        };
        canvas.text(area.x + 12.0, area.y + 10.0, 12.0, c().text_dim, title);
        let field = Rect::new(area.x + 8.0, area.y + 32.0, width - 16.0, 30.0);
        let hint = match &prompt.naming {
            Naming::Clone | Naming::AddRemoteUrl(_) | Naming::RemoteUrl(_) => "https://…",
            Naming::AddRemote => "origin",
            _ => "",
        };
        prompt.field.draw(canvas, &mut shell.controls.ui, field, hint);
        if let Some(error) = &prompt.error {
            canvas.text_fit(area.x + 12.0, area.y + 68.0, width - 24.0, 12.0, c().error, error);
        }
        });
        if !there {
            self.prompt_leaving = None;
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
