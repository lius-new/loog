//! The owned rows of a change section and the folder grouping that builds them.

use super::*;

/// A row of a change section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum OwnedChangeRow {
    Folder {
        path: PathBuf,
        label: String,
        depth: usize,
        expanded: bool,
        files: Vec<PathBuf>,
    },
    File {
        path: PathBuf,
        depth: usize,
    },
}

impl OwnedChangeRow {
    pub(super) fn depth(&self) -> usize {
        match self {
            Self::Folder { depth, .. } | Self::File { depth, .. } => *depth,
        }
    }
}

pub(crate) enum ChangeRow<'a> {
    /// A folder, with every section file below it. A chain of folders that
    /// each hold only one folder joins into one row, as in `src/ui/git`;
    /// `path` is the innermost folder.
    Folder {
        path: PathBuf,
        label: String,
        depth: usize,
        expanded: bool,
        files: Vec<PathBuf>,
    },
    /// A file, `depth` folders below the repository root.
    File { path: &'a PathBuf, depth: usize },
}

#[derive(Default)]
pub(super) struct ChangeDir<'a> {
    pub(super) dirs: std::collections::BTreeMap<String, ChangeDir<'a>>,
    pub(super) files: Vec<&'a PathBuf>,
    pub(super) all: Vec<PathBuf>,
}

impl<'a> ChangeDir<'a> {
    pub(super) fn insert(&mut self, folders: &[String], path: &'a PathBuf) {
        self.all.push(path.clone());
        match folders {
            [] => self.files.push(path),
            [first, rest @ ..] => self
                .dirs
                .entry(first.clone())
                .or_default()
                .insert(rest, path),
        }
    }

    pub(super) fn flatten(
        &self,
        prefix: &Path,
        depth: usize,
        collapsed: &dyn Fn(&Path) -> bool,
        rows: &mut Vec<ChangeRow<'a>>,
    ) {
        for (name, child) in &self.dirs {
            let (mut label, mut path, mut node) = (name.clone(), prefix.join(name), child);
            while node.files.is_empty() && node.dirs.len() == 1 {
                let (next, inner) = node.dirs.iter().next().expect("one folder");
                label = format!("{label}/{next}");
                path = path.join(next);
                node = inner;
            }
            let expanded = !collapsed(&path);
            rows.push(ChangeRow::Folder {
                path: path.clone(),
                label,
                depth,
                expanded,
                files: node.all.clone(),
            });
            if expanded {
                node.flatten(&path, depth + 1, collapsed, rows);
            }
        }
        rows.extend(
            self.files
                .iter()
                .map(|&path| ChangeRow::File { path, depth }),
        );
    }
}

/// `files` as rows: as given, or as a folder tree, folders before files,
/// without the rows of folders `collapsed` reports as folded shut.
pub(crate) fn change_rows<'a>(
    files: &'a [PathBuf],
    grouped: bool,
    collapsed: &dyn Fn(&Path) -> bool,
) -> Vec<ChangeRow<'a>> {
    if !grouped {
        return files
            .iter()
            .map(|path| ChangeRow::File { path, depth: 0 })
            .collect();
    }
    let mut root = ChangeDir::default();
    for path in files {
        let folders = path
            .parent()
            .map(|parent| {
                parent
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        root.insert(&folders, path);
    }
    let mut rows = Vec::new();
    // Start one level in, so the tree reads as the section header's children.
    root.flatten(Path::new(""), 1, collapsed, &mut rows);
    rows
}

/// A section's bulk actions for `paths`, as buttons.
pub(crate) fn group_buttons(
    filter: u8,
    paths: Vec<PathBuf>,
    key: &str,
    state: &Binding,
    store: &Snapshot,
) -> Vec<RowButton> {
    section_actions(filter)
        .iter()
        .map(|&action| {
            let action_state = state.clone();
            let action_store = store.clone();
            let paths = paths.clone();
            RowButton {
                key: format!("git-{key}-{filter}-{action:?}"),
                icon: action.icon(),
                name: action.section_name(filter),
                on_click: Box::new(move || {
                    action.run(&action_state, &action_store, filter, paths.clone());
                }),
            }
        })
        .collect()
}
