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
}

impl Explorer {
    pub(crate) fn root(&self) -> Option<&Path> {
        self.roots.first().map(PathBuf::as_path)
    }

    /// Shows `folder` instead of what was open.
    pub(crate) fn open(&mut self, folder: PathBuf) {
        self.cache.clear();
        self.cache.load(&ExplorerFilesystem, &folder);
        self.cache.expand(key(&folder));
        self.roots = vec![folder];
        self.selected = None;
        self.scroll = 0.0;
        self.rebuild();
    }

    pub(crate) fn toggle(&mut self, path: &Path) {
        let name = key(path);
        if self.cache.is_expanded(&name) {
            self.cache.collapse(&name);
        } else {
            self.cache.load(&ExplorerFilesystem, path);
            self.cache.expand(name);
        }
        self.rebuild();
    }

    /// Reads the open folders again.
    pub(crate) fn refresh(&mut self) {
        if self.cache.refresh_all(&ExplorerFilesystem, &self.roots) {
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        for root in &self.roots {
            self.list(root, 0, &mut rows);
        }
        self.rows = rows;
    }

    fn list(&self, directory: &Path, depth: usize, rows: &mut Vec<Row>) {
        let name = key(directory);
        let Some(listing) = self.cache.listing(&name) else { return };
        for entry in listing.iter() {
            let path = directory.join(entry.name);
            let expanded = entry.is_dir && self.cache.is_expanded(&key(&path));
            rows.push(Row {
                name: entry.name.to_owned(),
                depth,
                is_dir: entry.is_dir,
                expanded,
                path: path.clone(),
            });
            if expanded {
                self.list(&path, depth + 1, rows);
            }
        }
    }
}
