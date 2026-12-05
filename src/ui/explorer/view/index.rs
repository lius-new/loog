//! The flattened tree index and the per-render tree context.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct StickyDirectory {
    pub(super) key: String,
    pub(super) name: String,
    pub(super) depth: usize,
    pub(super) source_y: f32,
    pub(super) is_expanded: bool,
    pub(super) entry: Entry,
}

/// One row for sticky-header lookups. `dir` is the directory the row belongs
/// to (the directory itself for a directory row), as an index into
/// [`TreeIndex::dirs`].
#[derive(Clone, Copy, Debug)]
pub(super) struct TreeRowMeta {
    pub(super) y: f32,
    pub(super) depth: usize,
    pub(super) dir: u32,
}

/// A directory recorded while building the tree, linked to its parent so an
/// ancestry is walked rather than copied for every row.
#[derive(Clone, Debug)]
pub(super) struct DirMeta {
    pub(super) directory: StickyDirectory,
    pub(super) parent: Option<u32>,
}

/// Rows and directories seen by one tree pass, as flat vectors.
#[derive(Clone, Debug, Default)]
pub(super) struct TreeIndex {
    pub(super) rows: Vec<TreeRowMeta>,
    pub(super) dirs: Vec<DirMeta>,
}

impl TreeIndex {
    pub(super) fn push_dir(&mut self, directory: StickyDirectory, parent: Option<u32>) -> u32 {
        self.dirs.push(DirMeta { directory, parent });
        (self.dirs.len() - 1) as u32
    }

    /// Directories from the root down to `dir`.
    pub(super) fn chain(&self, dir: u32) -> Vec<u32> {
        let mut chain = vec![dir];
        let mut current = dir;
        while let Some(parent) = self.dirs[current as usize].parent {
            chain.push(parent);
            current = parent;
        }
        chain.reverse();
        chain
    }

    /// Whether `dir` is `ancestor` or inside it.
    pub(super) fn within(&self, ancestor: u32, mut dir: u32) -> bool {
        loop {
            if dir == ancestor {
                return true;
            }
            match self.dirs[dir as usize].parent {
                Some(parent) => dir = parent,
                None => return false,
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct StickyRow {
    pub(super) directory: StickyDirectory,
    pub(super) top: f32,
}

/// Everything one tree pass needs besides the row position.
pub(super) struct TreeContext<'a> {
    pub(super) panel: &'a ExplorerPanelState,
    pub(super) state: &'a Access,
    pub(super) frame: &'a Frame<'a>,
    pub(super) commands: &'a Commands,
    pub(super) input: &'a EditInput,
    pub(super) rect: UiRect,
    pub(super) scroll: (f32, f32),
    pub(super) content_right: f32,
    pub(super) tips: &'a std::cell::RefCell<Vec<PathTip>>,
    /// The directory whose guide is the active row's, found once per frame.
    pub(super) active_guide: Option<&'a Path>,
    /// Content-space `y` range whose rows get UI nodes; rows outside it only
    /// advance the layout cursor.
    pub(super) visible: (f32, f32),
}
