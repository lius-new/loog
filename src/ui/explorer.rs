//! The folders of the window as a list of rows.

use crate::features::explorer::tree::{key, TreeCache};
use crate::infrastructure::explorer_filesystem::ExplorerFilesystem;
use std::path::{Path, PathBuf};

pub(crate) struct Row {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) depth: usize,
    pub(crate) is_dir: bool,
    pub(crate) expanded: bool,
}

#[derive(Default)]
pub(crate) struct Explorer {
    roots: Vec<PathBuf>,
    cache: TreeCache,
    pub(crate) rows: Vec<Row>,
    pub(crate) selected: Option<PathBuf>,
    pub(crate) scroll: f32,
    /// The folder that is opening or closing, and whether it is closing. What
    /// is in a closing folder stays listed until it has gone from view.
    turning: Option<(PathBuf, bool)>,
}

impl Explorer {
    pub(crate) fn root(&self) -> Option<&Path> {
        self.roots.first().map(PathBuf::as_path)
    }

    pub(crate) fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// The folder of the window `path` is in; the innermost of nested ones.
    pub(crate) fn root_of(&self, path: &Path) -> Option<&Path> {
        self.roots.iter().filter(|root| path.starts_with(root)).max_by_key(|root| root.as_os_str().len()).map(PathBuf::as_path)
    }

    /// Shows `folder` beside what is open; false if it already was.
    pub(crate) fn add(&mut self, folder: PathBuf) -> bool {
        if self.roots.contains(&folder) {
            return false;
        }
        // With one folder its contents are listed without it; with more each
        // is a row, and starts open.
        for root in self.roots.iter().chain([&folder]) {
            self.cache.load(&ExplorerFilesystem, root);
            self.cache.expand(key(root));
        }
        self.roots.push(folder);
        self.turning = None;
        self.rebuild();
        true
    }

    pub(crate) fn remove(&mut self, folder: &Path) {
        self.roots.retain(|root| root != folder);
        if self.selected.as_ref().is_some_and(|path| path.starts_with(folder)) {
            self.selected = None;
        }
        self.scroll = 0.0;
        self.turning = None;
        self.rebuild();
    }

    /// Shows `folder` instead of what was open.
    pub(crate) fn open(&mut self, folder: PathBuf) {
        self.cache.clear();
        self.cache.load(&ExplorerFilesystem, &folder);
        self.cache.expand(key(&folder));
        self.roots = vec![folder];
        self.selected = None;
        self.scroll = 0.0;
        self.turning = None;
        self.rebuild();
    }

    pub(crate) fn toggle(&mut self, path: &Path) {
        let name = key(path);
        let closing = self.cache.is_expanded(&name);
        self.turning = Some((path.to_path_buf(), closing));
        if closing {
            self.cache.collapse(&name);
        } else {
            self.cache.load(&ExplorerFilesystem, path);
            self.cache.expand(name);
        }
        self.rebuild();
    }

    /// Opens the folders `path` is in and chooses it.
    pub(crate) fn reveal(&mut self, path: &Path) {
        let Some(root) = self.root_of(path).map(Path::to_path_buf) else { return };
        if self.roots.len() > 1 {
            self.cache.expand(key(&root));
        }
        let folders: Vec<&Path> = path.ancestors().skip(1).take_while(|folder| *folder != root && folder.starts_with(&root)).collect();
        for folder in folders.into_iter().rev() {
            self.cache.load(&ExplorerFilesystem, folder);
            self.cache.expand(key(folder));
        }
        self.turning = None;
        self.selected = Some(path.to_path_buf());
        self.rebuild();
    }

    /// The rows inside the folder that is opening or closing, as the first and
    /// how many, with the folder and whether it closes.
    pub(crate) fn turning(&self) -> Option<(usize, usize, &Path, bool)> {
        let (path, closing) = self.turning.as_ref()?;
        let at = self.rows.iter().position(|row| row.path == *path)?;
        let depth = self.rows[at].depth;
        let inside = self.rows[at + 1..].iter().take_while(|row| row.depth > depth).count();
        Some((at + 1, inside, path, *closing))
    }

    /// The folder has finished opening or closing.
    pub(crate) fn settle(&mut self) {
        if self.turning.take().is_some_and(|(_, closing)| closing) {
            self.rebuild();
        }
    }

    /// Reads the open folders again.
    pub(crate) fn refresh(&mut self) {
        if self.cache.refresh_all(&ExplorerFilesystem, &self.roots) {
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        match self.roots.as_slice() {
            [root] => self.list(root, 0, &mut rows),
            roots => {
                for root in roots {
                    let expanded = self.cache.is_expanded(&key(root));
                    rows.push(Row {
                        name: root.file_name().map_or_else(|| root.display().to_string(), |name| name.to_string_lossy().into_owned()),
                        path: root.clone(),
                        depth: 0,
                        is_dir: true,
                        expanded,
                    });
                    if expanded || self.turning.as_ref().is_some_and(|(turning, _)| turning == root) {
                        self.list(root, 1, &mut rows);
                    }
                }
            }
        }
        self.rows = rows;
    }

    fn list(&self, directory: &Path, depth: usize, rows: &mut Vec<Row>) {
        let name = key(directory);
        let Some(listing) = self.cache.listing(&name) else { return };
        for entry in listing.iter() {
            let path = directory.join(entry.name);
            let expanded = entry.is_dir && self.cache.is_expanded(&key(&path));
            let leaving = self.turning.as_ref().is_some_and(|(turning, closing)| *closing && *turning == path);
            rows.push(Row {
                name: entry.name.to_owned(),
                depth,
                is_dir: entry.is_dir,
                expanded,
                path: path.clone(),
            });
            if expanded || leaving {
                self.list(&path, depth + 1, rows);
            }
        }
    }
}
