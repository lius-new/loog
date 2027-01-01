//! What the next commit takes: whole files and chosen change blocks.
//!
//! The choice lives only in the interface. Nothing is staged when a box is
//! ticked; the commit button adds and commits exactly these targets.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::diff_document::ChangeBlock;

/// The blocks of `whole` (HEAD against the working tree) that are wholly
/// staged: those no change of `unstaged` (index against the working tree)
/// touches. Both number the working tree's lines.
pub fn staged_blocks(whole: &[ChangeBlock], unstaged: &[ChangeBlock]) -> BTreeSet<ChangeBlock> {
    // Doubled, so that lines removed sit between the two lines around them.
    let reach = |block: &ChangeBlock| match block.new_lines {
        0 => (2 * block.new_start + 1, 2 * block.new_start + 1),
        lines => (2 * block.new_start, 2 * (block.new_start + lines - 1)),
    };
    whole
        .iter()
        .filter(|block| {
            let (from, to) = reach(block);
            !unstaged.iter().map(reach).any(|(start, end)| start <= to && from <= end)
        })
        .copied()
        .collect()
}

/// How a changed file takes part in the next commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitChoice {
    Excluded,
    /// The whole file, as it is on disk.
    Included,
    /// Only these change blocks of the file, against HEAD.
    Blocks(BTreeSet<ChangeBlock>),
}

/// Each changed line of `block` as a block of its own: the lines removed
/// first, then the lines added, as a diff lists them.
pub fn lines_of(block: &ChangeBlock) -> impl Iterator<Item = ChangeBlock> + use<> {
    let block = *block;
    let removed = (0..block.old_lines).map(move |at| ChangeBlock {
        old_start: block.old_start + at,
        old_lines: 1,
        new_start: block.new_start,
        new_lines: 0,
    });
    let added = (0..block.new_lines).map(move |at| ChangeBlock {
        old_start: block.old_start,
        old_lines: 0,
        new_start: block.new_start + at,
        new_lines: 1,
    });
    removed.chain(added)
}

/// The look of a file's checkbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Unchecked,
    Checked,
    Partial,
}

impl CommitChoice {
    /// Tracked changes are taken by default and new files are not.
    pub fn default_for(untracked: bool) -> Self {
        if untracked {
            Self::Excluded
        } else {
            Self::Included
        }
    }

    pub fn check_state(&self) -> CheckState {
        match self {
            Self::Excluded => CheckState::Unchecked,
            Self::Included => CheckState::Checked,
            Self::Blocks(blocks) if blocks.is_empty() => CheckState::Unchecked,
            Self::Blocks(_) => CheckState::Partial,
        }
    }
}

/// What the index already holds of the changed files, by their path in the
/// repository.
pub type Staged = BTreeMap<PathBuf, CommitChoice>;

#[derive(Clone, Debug, Default)]
pub struct CommitSelection {
    choices: HashMap<PathBuf, CommitChoice>,
    /// Set while anything is staged: a file not chosen by hand is then taken
    /// as far as it is staged.
    staged: Option<Arc<Staged>>,
}

impl CommitSelection {
    /// Follows what is staged; `None` when nothing is.
    pub fn mirror(&mut self, staged: Option<Arc<Staged>>) {
        self.staged = staged;
    }

    pub fn mirrors_index(&self) -> bool {
        self.staged.is_some()
    }

    fn default_of(&self, path: &Path, untracked: bool) -> CommitChoice {
        match &self.staged {
            Some(staged) => staged.get(path).cloned().unwrap_or(CommitChoice::Excluded),
            None => CommitChoice::default_for(untracked),
        }
    }

    pub fn choice(&self, path: &Path, untracked: bool) -> CommitChoice {
        self.choices
            .get(path)
            .cloned()
            .unwrap_or_else(|| self.default_of(path, untracked))
    }

    fn set(&mut self, path: PathBuf, choice: CommitChoice, untracked: bool) {
        if choice == self.default_of(&path, untracked) {
            self.choices.remove(&path);
        } else {
            self.choices.insert(path, choice);
        }
    }

    /// Ticking a file takes all of it; unticking drops it, partial or not.
    pub fn toggle_file(&mut self, path: PathBuf, untracked: bool) {
        let next = match self.choice(&path, untracked) {
            CommitChoice::Included => CommitChoice::Excluded,
            _ => CommitChoice::Included,
        };
        self.set(path, next, untracked);
    }

    /// Flip one block of `path`, whose blocks are `all`. Taking every block
    /// takes the whole file, and none leaves it out.
    pub fn toggle_block(
        &mut self,
        path: PathBuf,
        untracked: bool,
        block: ChangeBlock,
        all: &[ChangeBlock],
    ) {
        let mut chosen: BTreeSet<ChangeBlock> = match self.choice(&path, untracked) {
            CommitChoice::Excluded => BTreeSet::new(),
            CommitChoice::Included => all.iter().copied().collect(),
            CommitChoice::Blocks(blocks) => blocks,
        };
        // Taken in part counts as not taken, and a press takes the rest.
        let whole = chosen.remove(&block);
        for line in lines_of(&block) {
            chosen.remove(&line);
        }
        if !whole {
            chosen.insert(block);
        }
        self.set_blocks(path, untracked, chosen, all);
    }

    /// Takes or leaves one changed line of `block`.
    pub fn set_line(
        &mut self,
        path: PathBuf,
        untracked: bool,
        block: ChangeBlock,
        line: ChangeBlock,
        take: bool,
        all: &[ChangeBlock],
    ) {
        let mut chosen: BTreeSet<ChangeBlock> = match self.choice(&path, untracked) {
            CommitChoice::Excluded => BTreeSet::new(),
            CommitChoice::Included => all.iter().copied().collect(),
            CommitChoice::Blocks(blocks) => blocks,
        };
        // A block held whole is held line by line while it is changed.
        if chosen.remove(&block) {
            chosen.extend(lines_of(&block));
        }
        if take {
            chosen.insert(line);
        } else {
            chosen.remove(&line);
        }
        if lines_of(&block).all(|line| chosen.contains(&line)) {
            for line in lines_of(&block) {
                chosen.remove(&line);
            }
            chosen.insert(block);
        }
        self.set_blocks(path, untracked, chosen, all);
    }

    fn set_blocks(&mut self, path: PathBuf, untracked: bool, chosen: BTreeSet<ChangeBlock>, all: &[ChangeBlock]) {
        let next = if chosen.is_empty() {
            CommitChoice::Excluded
        } else if all.iter().all(|block| chosen.contains(block)) {
            CommitChoice::Included
        } else {
            CommitChoice::Blocks(chosen)
        };
        self.set(path, next, untracked);
    }

    /// How much of `block` is taken.
    pub fn block_state(&self, path: &Path, untracked: bool, block: &ChangeBlock) -> CheckState {
        match self.choice(path, untracked) {
            CommitChoice::Excluded => CheckState::Unchecked,
            CommitChoice::Included => CheckState::Checked,
            CommitChoice::Blocks(blocks) if blocks.contains(block) => CheckState::Checked,
            CommitChoice::Blocks(blocks) if lines_of(block).any(|line| blocks.contains(&line)) => CheckState::Partial,
            CommitChoice::Blocks(_) => CheckState::Unchecked,
        }
    }

    /// Whether `line` of `block` is taken.
    pub fn takes_line(&self, path: &Path, untracked: bool, block: &ChangeBlock, line: &ChangeBlock) -> bool {
        match self.choice(path, untracked) {
            CommitChoice::Excluded => false,
            CommitChoice::Included => true,
            CommitChoice::Blocks(blocks) => blocks.contains(block) || blocks.contains(line),
        }
    }

    /// Whether `block` of `path` is taken.
    pub fn takes_block(&self, path: &Path, untracked: bool, block: &ChangeBlock) -> bool {
        match self.choice(path, untracked) {
            CommitChoice::Excluded => false,
            CommitChoice::Included => true,
            CommitChoice::Blocks(blocks) => blocks.contains(block),
        }
    }

    /// Take every one of `files` (path, untracked), or none of them.
    pub fn set_all<'a>(&mut self, files: impl Iterator<Item = (&'a Path, bool)>, included: bool) {
        for (path, untracked) in files {
            let choice = if included {
                CommitChoice::Included
            } else {
                CommitChoice::Excluded
            };
            self.set(path.to_path_buf(), choice, untracked);
        }
    }

    pub fn clear(&mut self) {
        self.choices.clear();
    }

    /// What a commit takes out of `files` (path, untracked).
    pub fn targets<'a>(&self, files: impl Iterator<Item = (&'a Path, bool)>) -> CommitTargets {
        let mut targets = CommitTargets::default();
        for (path, untracked) in files {
            match self.choice(path, untracked) {
                CommitChoice::Excluded => {}
                CommitChoice::Included => targets.whole.push(path.to_path_buf()),
                CommitChoice::Blocks(blocks) if blocks.is_empty() => {}
                CommitChoice::Blocks(blocks) => targets
                    .blocks
                    .push((path.to_path_buf(), blocks.into_iter().collect())),
            }
        }
        targets
    }
}

/// The files and blocks a commit takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitTargets {
    pub whole: Vec<PathBuf>,
    pub blocks: Vec<(PathBuf, Vec<ChangeBlock>)>,
}

impl CommitTargets {
    pub fn is_empty(&self) -> bool {
        self.whole.is_empty() && self.blocks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(start: usize) -> ChangeBlock {
        ChangeBlock {
            old_start: start,
            old_lines: 1,
            new_start: start,
            new_lines: 1,
        }
    }

    #[test]
    fn staged_state_is_the_default_until_a_file_is_chosen_by_hand() {
        let removed = ChangeBlock { old_start: 9, old_lines: 1, new_start: 8, new_lines: 0 };
        let whole = [block(2), block(5), removed];
        assert_eq!(staged_blocks(&whole, &[block(5)]), [block(2), removed].into_iter().collect());
        assert_eq!(staged_blocks(&whole, &[removed]), [block(2), block(5)].into_iter().collect());

        let mut selection = CommitSelection::default();
        selection.mirror(Some(Arc::new(Staged::from([("a".into(), CommitChoice::Included)]))));
        assert_eq!(selection.choice(Path::new("a"), false), CommitChoice::Included);
        assert_eq!(selection.choice(Path::new("b"), false), CommitChoice::Excluded);
        selection.toggle_file("b".into(), false);
        selection.mirror(None);
        assert_eq!(selection.choice(Path::new("b"), false), CommitChoice::Included);
    }

    #[test]
    fn tracked_files_default_in_and_new_files_default_out() {
        let selection = CommitSelection::default();
        assert_eq!(
            selection.choice(Path::new("a"), false),
            CommitChoice::Included
        );
        assert_eq!(
            selection.choice(Path::new("b"), true),
            CommitChoice::Excluded
        );
    }

    #[test]
    fn toggling_a_file_flips_it_and_a_partial_file_becomes_whole() {
        let mut selection = CommitSelection::default();
        selection.toggle_file("a".into(), false);
        assert_eq!(
            selection.choice(Path::new("a"), false),
            CommitChoice::Excluded
        );
        selection.toggle_file("a".into(), false);
        assert_eq!(
            selection.choice(Path::new("a"), false),
            CommitChoice::Included
        );
        let all = [block(1), block(5)];
        selection.toggle_block("a".into(), false, all[0], &all);
        assert_eq!(
            selection.choice(Path::new("a"), false).check_state(),
            CheckState::Partial
        );
        selection.toggle_file("a".into(), false);
        assert_eq!(
            selection.choice(Path::new("a"), false),
            CommitChoice::Included
        );
    }

    #[test]
    fn blocks_collapse_to_the_whole_file_or_nothing() {
        let mut selection = CommitSelection::default();
        let all = [block(1), block(5)];
        selection.toggle_block("a".into(), false, all[0], &all);
        assert!(!selection.takes_block(Path::new("a"), false, &all[0]));
        assert!(selection.takes_block(Path::new("a"), false, &all[1]));
        selection.toggle_block("a".into(), false, all[1], &all);
        assert_eq!(
            selection.choice(Path::new("a"), false),
            CommitChoice::Excluded
        );
        selection.toggle_block("a".into(), false, all[0], &all);
        selection.toggle_block("a".into(), false, all[1], &all);
        assert_eq!(
            selection.choice(Path::new("a"), false),
            CommitChoice::Included
        );
    }

    #[test]
    fn targets_list_whole_files_and_chosen_blocks() {
        let mut selection = CommitSelection::default();
        let all = [block(1), block(5)];
        selection.toggle_block("b".into(), false, all[0], &all);
        selection.toggle_file("c".into(), true);
        let files = [
            (Path::new("a"), false),
            (Path::new("b"), false),
            (Path::new("c"), true),
            (Path::new("d"), true),
        ];
        let targets = selection.targets(files.into_iter());
        assert_eq!(targets.whole, [PathBuf::from("a"), PathBuf::from("c")]);
        assert_eq!(targets.blocks, [(PathBuf::from("b"), vec![all[1]])]);
    }
}
