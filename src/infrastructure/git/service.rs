use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::backend::{CliGitBackend, GitBackend};
use super::command::CancellationToken;
use crate::features::git::commit_selection::{staged_blocks, CommitChoice, Staged};
use crate::features::git::conflict::ConflictRegion;
use crate::features::git::diff_document::ChangeBlock;
use crate::features::git::error::{GitError, GitResult};
use crate::features::git::snapshot::{GitStoreSnapshot, binary_content, repository_id};
use crate::features::git::types::*;

#[derive(Debug)]
pub struct GitService {
    backend: CliGitBackend,
    generation: AtomicU64,
    ignore_space: AtomicBool,
    write_locks: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

impl GitService {
    /// The backend that diffs shown to the user are read with.
    pub fn reader(&self) -> CliGitBackend {
        self.backend.ignoring_space(self.ignore_space.load(Ordering::Relaxed))
    }

    pub fn set_ignore_space(&self, on: bool) {
        self.ignore_space.store(on, Ordering::Relaxed);
    }

    pub fn new(backend: CliGitBackend) -> Self {
        Self {
            ignore_space: AtomicBool::new(false),
            backend,
            generation: AtomicU64::new(0),
            write_locks: Mutex::new(HashMap::new()),
        }
    }

    pub fn backend(&self) -> &CliGitBackend {
        &self.backend
    }

    pub fn refresh(
        &self,
        roots: &[PathBuf],
        active_path: Option<&Path>,
    ) -> GitResult<GitStoreSnapshot> {
        self.refresh_with_mode(roots, active_path, RefreshMode::Detailed)
    }

    pub(super) fn refresh_fast(
        &self,
        roots: &[PathBuf],
        active_path: Option<&Path>,
    ) -> GitResult<GitStoreSnapshot> {
        self.refresh_with_mode(roots, active_path, RefreshMode::Fast)
    }

    fn refresh_with_mode(
        &self,
        roots: &[PathBuf],
        active_path: Option<&Path>,
        mode: RefreshMode,
    ) -> GitResult<GitStoreSnapshot> {
        let generation = self.next_generation();
        let _ = super::remote::take_problem();
        let discovered = match mode {
            RefreshMode::Fast => super::discovery::discover_fast(self.backend.runner(), roots)?,
            RefreshMode::Detailed => self.backend.discover(roots)?,
        };
        let mut repositories = BTreeMap::new();
        for repository in discovered {
            let id = repository_id(&repository.worktree_root);
            let status = match mode {
                RefreshMode::Fast => self.backend.status_fast(&repository, id, generation),
                RefreshMode::Detailed => self.backend.status(&repository, id, generation),
            };
            let snapshot = match status {
                Ok(snapshot) => snapshot,
                // An environment repository that cannot be read leaves the others be.
                Err(error) if super::remote::is_remote(&repository.worktree_root) => {
                    super::remote::report_problem(error);
                    continue;
                }
                Err(error) => return Err(error),
            };
            repositories.insert(id, snapshot);
        }
        let conflicts = match mode {
            RefreshMode::Detailed => repositories
                .values()
                .flat_map(|repository| self.unmerged_conflicts(repository))
                .collect(),
            RefreshMode::Fast => BTreeMap::new(),
        };
        let mut snapshot = self.empty_snapshot(generation);
        snapshot.repositories = repositories.into();
        // Why an environment repository was left out, shown when nothing else is.
        snapshot.last_error = super::remote::take_problem();
        snapshot.conflicts = Arc::new(conflicts);
        snapshot.choose_active_for_path(active_path);
        Ok(snapshot)
    }

    pub(super) fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// A scan's snapshot before anything it found is put into it.
    pub(super) fn empty_snapshot(&self, generation: u64) -> GitStoreSnapshot {
        let runtime = self.backend.git_runtime();
        GitStoreSnapshot {
            runtime_label: Some(format!(
                "{:?} Git {}.{}.{}",
                runtime.source, runtime.version.major, runtime.version.minor, runtime.version.patch
            )),
            generation,
            initializing: false,
            ..GitStoreSnapshot::default()
        }
    }

    /// The conflicts of a repository's unmerged files, from one diff.
    pub(super) fn unmerged_conflicts(
        &self,
        repository: &RepositorySnapshot,
    ) -> BTreeMap<PathBuf, Arc<[ConflictRegion]>> {
        let unmerged: Vec<PathBuf> = repository
            .files
            .iter()
            .filter(|(_, file)| file.conflict.is_some())
            .map(|(path, _)| path.clone())
            .collect();
        if unmerged.is_empty() {
            return BTreeMap::new();
        }
        self.backend
            .conflict_regions(&repository.worktree_root, &unmerged)
            .unwrap_or_default()
            .into_iter()
            .map(|(path, regions)| (repository.worktree_root.join(path), Arc::from(regions)))
            .collect()
    }

    /// How far each changed file of a repository is staged; `None` when
    /// nothing is.
    pub(super) fn staged(&self, repository: &RepositorySnapshot) -> Option<Arc<Staged>> {
        let held = |kind: ChangeKind| !matches!(kind, ChangeKind::Unmodified | ChangeKind::Untracked);
        let indexed = |file: &&FileState<PathBuf>| file.conflict.is_none() && held(file.index);
        if !repository.files.values().any(|file| indexed(&file)) {
            return None;
        }
        let blocks = |target, path: &Path| {
            let raw = self.backend.zero_context_diff(&repository.worktree_root, target, path).ok()?;
            let diff = crate::features::git::diff::split_raw_diff(&raw).ok()?;
            let numbered = diff.hunks.iter().map(|hunk| ChangeBlock {
                old_start: hunk.old_start,
                old_lines: hunk.old_lines,
                new_start: hunk.new_start,
                new_lines: hunk.new_lines,
            });
            Some(numbered.collect::<Vec<_>>())
        };
        let staged = repository
            .files
            .iter()
            .filter(|(_, file)| indexed(file))
            .map(|(path, file)| {
                // A new file, and one staged as it stands, is taken whole.
                let part = held(file.worktree) && file.index == ChangeKind::Modified;
                let choice = part
                    .then(|| {
                        let whole = blocks(DiffTarget::HeadToWorktree, path)?;
                        let unstaged = blocks(DiffTarget::IndexToWorktree, path)?;
                        let taken = staged_blocks(&whole, &unstaged);
                        Some(match taken.len() {
                            0 => CommitChoice::Excluded,
                            n if n == whole.len() => CommitChoice::Included,
                            _ => CommitChoice::Blocks(taken),
                        })
                    })
                    .flatten()
                    .unwrap_or(CommitChoice::Included);
                (path.clone(), choice)
            })
            .collect();
        Some(Arc::new(staged))
    }

    /// The text `HEAD` holds of `relative`, as it would be checked out and read
    /// the way the file at `path` is. `None` where there is none to compare
    /// with: a new, untracked or binary file.
    pub(super) fn base_of(&self, root: &Path, relative: &Path, path: &Path) -> Option<Arc<str>> {
        let bytes = self.backend.head_content(root, relative).ok()?;
        let limit = crate::infrastructure::document_filesystem::MAX_EDITABLE_FILE_BYTES as usize;
        let options = crate::infrastructure::document_filesystem::options(path);
        let decoded = crate::features::encoding::decode(&bytes, None, &options, limit).ok()?;
        Some(decoded.text.into())
    }

    pub fn write<T>(
        &self,
        repository: &Path,
        operation: impl FnOnce(&CliGitBackend) -> GitResult<T>,
    ) -> GitResult<T> {
        let lock = {
            let mut locks = self
                .write_locks
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            Arc::clone(
                locks
                    .entry(repository.to_path_buf())
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            )
        };
        let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
        operation(&self.backend)
    }

    pub fn clone_repository(
        &self,
        url: &str,
        target: &Path,
        cancellation: &CancellationToken,
        on_output: Option<super::command::OutputSink>,
    ) -> GitResult<()> {
        self.backend
            .clone_repository(url, target, cancellation, on_output)
    }

    pub(crate) fn refresh_diff(
        &self,
        request: &DiffRequest,
        snapshot: &GitStoreSnapshot,
    ) -> GitResult<DiffContent> {
        if request.target == DiffTarget::Changes {
            let repository = snapshot
                .repositories
                .values()
                .find(|repo| repo.worktree_root == request.repository_root);
            return match repository {
                Some(repository) => Ok(self.changes(repository)),
                None => {
                    let current =
                        self.refresh(std::slice::from_ref(&request.repository_root), None)?;
                    let repository = current
                        .repository_for_path(&request.repository_root)
                        .ok_or_else(|| {
                            GitError::new(
                                crate::features::git::error::GitErrorKind::Other,
                                "Repository is no longer available.",
                            )
                        })?;
                    Ok(self.changes(repository))
                }
            };
        }
        let diff = self.reader().parsed_full_diff(
            &request.repository_root,
            request.target,
            std::slice::from_ref(&request.path),
        )?;
        if diff.files.is_empty() && request.target != DiffTarget::HeadToIndex {
            let untracked = if let Some(repository) = snapshot
                .repositories
                .values()
                .find(|repository| repository.worktree_root == request.repository_root)
            {
                // Normal status can collapse an entire untracked directory.
                repository.files.iter().any(|(path, file)| {
                    request.path.starts_with(path) && file.worktree == ChangeKind::Untracked
                })
            } else {
                // Removing a workspace folder keeps its open tabs. Its diff
                // still needs to distinguish untracked content from an empty diff.
                !self
                    .backend
                    .runner()
                    .run(
                        super::command::GitCommand::new()
                            .cwd(&request.repository_root)
                            .args(["ls-files", "--others", "--exclude-standard", "-z", "--"])
                            .args([request.path.as_os_str()])
                            .read_only(),
                    )?
                    .stdout
                    .is_empty()
            };
            if untracked {
                return read_untracked(&request.repository_root.join(&request.path));
            }
        }
        Ok(prepared(diff))
    }

    /// Read tracked changes in two batches with normal diff context. Full-file
    /// context is reserved for the explicitly opened single-file view.
    pub fn changes(&self, repository: &RepositorySnapshot) -> DiffContent {
        let root = &repository.worktree_root;
        let entries = repository.change_entries();
        let mut files = Vec::new();
        for (group, target) in [
            (ChangeGroup::Conflicts, DiffTarget::HeadToWorktree),
            (ChangeGroup::Unstaged, DiffTarget::HeadToWorktree),
            (ChangeGroup::Untracked, DiffTarget::IndexToWorktree),
        ] {
            let paths: Vec<_> = entries
                .iter()
                .filter(|entry| entry.group == group)
                .map(|entry| entry.request.path.clone())
                .collect();
            if paths.is_empty() {
                continue;
            }
            let mut batch = if matches!(group, ChangeGroup::Staged | ChangeGroup::Unstaged) {
                Some(self.worktree_batch(root, target))
            } else {
                None
            };
            for path in paths {
                let content = match group {
                    ChangeGroup::Untracked => read_untracked(&root.join(&path)),
                    // The index holds no single side of an unmerged path.
                    ChangeGroup::Conflicts => self
                        .reader()
                        .parsed_diff(root, target, std::slice::from_ref(&path))
                        .map(prepared),
                    _ => match batch.as_mut().unwrap() {
                        Ok(batch) => match batch.remove(&path) {
                            Some(file) => Ok(DiffContent::Prepared(file)),
                            // Renames without hunks and binary patches may have no
                            // ---/+++ paths. Query these individually.
                            None => self
                                .reader()
                                .parsed_diff(root, target, std::slice::from_ref(&path))
                                .map(prepared),
                        },
                        Err(error) => Err(error.clone()),
                    },
                };
                files.push(ChangeDiff {
                    path,
                    target,
                    group,
                    content,
                });
            }
        }
        DiffContent::Changes(files)
    }

    /// Every file `commit` changed, read in one batch with normal diff
    /// context, in `git show --name-status` order.
    pub fn commit_changes(&self, root: &Path, commit: &str) -> GitResult<DiffContent> {
        let paths = self.backend.commit_files(root, commit)?;
        // Text files come from one streamed read; the others are read one by one below.
        let mut batch: BTreeMap<_, _> = self
            .reader()
            .streamed_commit_diff(root, commit)?
            .into_iter()
            .filter(|file| file.plain)
            .filter_map(|file| {
                let path = file.new_path.or(file.old_path)?;
                Some((path, file.diff))
            })
            .collect();
        let files = paths
            .into_iter()
            .map(|(_, path)| {
                let content = match batch.remove(&path) {
                    Some(file) => Ok(DiffContent::Prepared(file)),
                    // Renames without hunks and binary patches may have no
                    // ---/+++ paths. Query these individually.
                    None => self
                        .reader()
                        .commit_diff(root, commit, std::slice::from_ref(&path), None)
                        .map(prepared),
                };
                ChangeDiff {
                    path,
                    target: DiffTarget::Commit,
                    group: ChangeGroup::Commit,
                    content,
                }
            })
            .collect();
        Ok(DiffContent::Changes(files))
    }
}

pub(crate) fn read_untracked(path: &Path) -> GitResult<DiffContent> {
    use crate::features::git::error::GitErrorKind;
    let limit = crate::infrastructure::document_filesystem::MAX_EDITABLE_FILE_BYTES as usize;
    let bytes = match super::repo_fs::read(path, limit) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return Err(GitError::new(
                GitErrorKind::Io,
                "The file no longer exists.",
            ));
        }
        // Too large to show is shown as binary, as it always was.
        Err(error) if error.kind == GitErrorKind::Unsupported => return Ok(binary_content()),
        Err(error) => return Err(error),
    };
    Ok(
        match crate::features::encoding::decode(
            &bytes,
            None,
            &crate::infrastructure::document_filesystem::options(path),
            crate::infrastructure::document_filesystem::MAX_EDITABLE_FILE_BYTES as usize,
        ) {
            Ok(decoded) => DiffContent::Untracked(decoded.text),
            Err(_) => binary_content(),
        },
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefreshMode {
    Fast,
    Detailed,
}

/// A parsed file as the rows a document keeps, so a batch does not hold every file's lines.
fn prepared(diff: crate::features::git::diff::UnifiedDiff) -> DiffContent {
    DiffContent::Prepared(crate::features::git::diff_document::prepare(diff))
}

impl GitService {
    /// The text files of a worktree diff keyed by path, from one streamed read. Binary files and
    /// ones that need an object-aware read send the whole batch through the whole-text route.
    fn worktree_batch(
        &self,
        root: &Path,
        target: DiffTarget,
    ) -> GitResult<BTreeMap<PathBuf, crate::features::git::diff_document::PreparedDiff>> {
        if let Some(files) = self.reader().streamed_diff(root, target, &[], None)? {
            return Ok(files
                .into_iter()
                .filter_map(|file| Some((file.new_path.or(file.old_path)?, file.diff)))
                .collect());
        }
        Ok(self
            .reader()
            .parsed_diff(root, target, &[])?
            .files
            .into_iter()
            .filter_map(|file| {
                let path = file.new_path.clone().or_else(|| file.old_path.clone())?;
                let diff = crate::features::git::diff::UnifiedDiff { files: vec![file] };
                Some((path, crate::features::git::diff_document::prepare(diff)))
            })
            .collect())
    }
}
