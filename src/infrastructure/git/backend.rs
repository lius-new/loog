use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::command::{
    CancellationToken, GitCommand, GitCommandRunner, GitOutput, OutputSink, nul_pathspec,
};
use super::discovery::{self, DiscoveredRepository};
use super::remote;
use super::repo_fs;
use super::runtime::GitRuntime;
use crate::features::git::diff::{DiffLine, FileDiff, UnifiedDiff, parse_unified};
use crate::features::git::diff_document::ChangeBlock;
use crate::features::git::error::{GitError, GitErrorKind, GitResult};
use crate::features::git::parser::{parse_branches, parse_log, parse_numstat, parse_porcelain_v2};
use crate::features::git::types::*;

mod commits;
mod diffs;
mod operations;
mod refs;
mod remotes;

pub trait GitBackend: Send + Sync {
    fn git_runtime(&self) -> &GitRuntime;
    fn discover(&self, roots: &[PathBuf]) -> GitResult<Vec<DiscoveredRepository>>;
    fn status(
        &self,
        repository: &DiscoveredRepository,
        id: RepositoryId,
        generation: u64,
    ) -> GitResult<RepositorySnapshot>;
    fn status_fast(
        &self,
        repository: &DiscoveredRepository,
        id: RepositoryId,
        generation: u64,
    ) -> GitResult<RepositorySnapshot>;
    fn clone_repository(
        &self,
        url: &str,
        target: &Path,
        cancellation: &CancellationToken,
        on_output: Option<OutputSink>,
    ) -> GitResult<()>;
}

#[derive(Clone, Debug)]
pub struct CliGitBackend {
    runner: GitCommandRunner,
    /// Whether diffs read to be looked at leave changes of spacing out. Those
    /// that patches are cut from never do.
    ignore_space: bool,
    /// Commits run no hooks.
    skip_hooks: bool,
}

impl CliGitBackend {
    pub fn skipping_hooks(&self, on: bool) -> Self {
        Self { skip_hooks: on, ..self.clone() }
    }

    pub(super) fn ignoring_space(&self, on: bool) -> Self {
        Self { ignore_space: on, ..self.clone() }
    }

    pub fn new(runtime: GitRuntime) -> Self {
        Self {
            runner: GitCommandRunner::new(runtime),
            ignore_space: false,
            skip_hooks: false,
        }
    }

    pub fn runner(&self) -> &GitCommandRunner {
        &self.runner
    }

    pub fn with_runner(runner: GitCommandRunner) -> Self {
        Self { runner, ignore_space: false, skip_hooks: false }
    }

    pub fn show(&self, repository: &Path, revision: &str) -> GitResult<String> {
        validate_ref(revision)?;
        self.runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["show", "--no-ext-diff", "--format=fuller", "--", revision])
                    .read_only(),
            )?
            .stdout_text()
    }

    pub fn stash_list(&self, repository: &Path) -> GitResult<Vec<StashInfo>> {
        let output = self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["stash", "list", "--format=%gd%x1f%H%x1f%gs%x00"])
                .read_only(),
        )?;
        output
            .stdout
            .split(|byte| *byte == 0)
            // Each record ends `\0\n`, leaving a newline after the last one.
            .filter(|record| !record.trim_ascii().is_empty())
            .map(|record| {
                let text = String::from_utf8_lossy(record);
                let fields = text.trim().split('\x1f').collect::<Vec<_>>();
                if fields.len() != 3 {
                    return Err(GitError::new(
                        GitErrorKind::InvalidOutput,
                        "Invalid stash output.",
                    ));
                }
                let index = fields[0]
                    .strip_prefix("stash@{")
                    .and_then(|value| value.strip_suffix('}'))
                    .and_then(|value| value.parse().ok())
                    .unwrap_or_default();
                Ok(StashInfo {
                    index,
                    oid: fields[1].to_owned(),
                    message: fields[2].to_owned(),
                })
            })
            .collect()
    }

    pub fn stash_push(
        &self,
        repository: &Path,
        message: Option<&str>,
        include_untracked: bool,
        keep_index: bool,
    ) -> GitResult<String> {
        let mut args = vec![OsString::from("stash"), OsString::from("push")];
        if include_untracked {
            args.push("--include-untracked".into());
        }
        if keep_index {
            args.push("--keep-index".into());
        }
        if let Some(message) = message {
            args.extend([OsString::from("--message"), message.into()]);
        }
        self.runner
            .run(GitCommand::new().cwd(repository).args(args))?
            .stdout_text()
    }

    /// Apply (or pop) a stash, restoring its staged changes as staged. When
    /// they no longer apply to the index, Git asks to retry without
    /// `--index`, which brings everything back unstaged.
    pub fn stash_apply(&self, repository: &Path, index: usize, pop: bool) -> GitResult<()> {
        let reference = format!("stash@{{{index}}}");
        let run = |restore_index: bool| {
            let mut args = vec!["stash", if pop { "pop" } else { "apply" }];
            if restore_index {
                args.push("--index");
            }
            args.push(&reference);
            self.runner
                .run(GitCommand::new().cwd(repository).args(args))
                .map(|_| ())
        };
        match run(true) {
            Err(error)
                if error
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.contains("without --index")) =>
            {
                run(false)
            }
            result => result,
        }
        .map_err(|error| self.stash_conflict(repository, error))
    }

    /// Git reports the conflicts of a stash that does not apply cleanly on stdout and says
    /// only "Index was not unstashed." on stderr, so the failure reads as an unknown one.
    /// Unmerged files left in the working tree show it was a conflict; the stash is kept.
    fn stash_conflict(&self, repository: &Path, error: GitError) -> GitError {
        let files = self
            .conflict_stages(repository)
            .map_or(0, |stages| stages.len());
        if files == 0 {
            return error;
        }
        GitError::new(
            GitErrorKind::Conflict,
            format!(
                "The stash conflicts with your changes in {files} file{}. Resolve the conflicts in Source Control; the stash is kept.",
                if files == 1 { "" } else { "s" }
            ),
        )
    }

    /// Pop the newest stash onto the working tree without restoring its
    /// index, so it also applies on a branch other than the one it came from.
    pub fn stash_pop(&self, repository: &Path) -> GitResult<()> {
        self.runner
            .run(GitCommand::new().cwd(repository).args(["stash", "pop"]))?;
        Ok(())
    }

    pub fn stash_drop(&self, repository: &Path, index: usize) -> GitResult<()> {
        let reference = format!("stash@{{{index}}}");
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["stash", "drop", &reference]),
        )?;
        Ok(())
    }

    pub fn worktrees(&self, repository: &Path) -> GitResult<Vec<WorktreeInfo>> {
        // `-z` is Git 2.36. A repository in an environment may have an older Git, so it is
        // asked for lines there; a name with a newline in it is then not told apart.
        let mut args = vec!["worktree", "list", "--porcelain"];
        if !remote::is_remote(repository) {
            args.push("-z");
        }
        let output = self
            .runner
            .run(GitCommand::new().cwd(repository).args(args).read_only())?;
        parse_worktrees(repository, &output.stdout)
    }

    pub fn add_worktree(
        &self,
        repository: &Path,
        path: &Path,
        branch: Option<&str>,
        create_branch: bool,
    ) -> GitResult<()> {
        let mut args = vec![OsString::from("worktree"), OsString::from("add")];
        if create_branch {
            let branch = branch
                .ok_or_else(|| GitError::new(GitErrorKind::Other, "A branch name is required."))?;
            validate_ref(branch)?;
            args.extend([OsString::from("-b"), branch.into()]);
        }
        args.push("--".into());
        args.push(comparable_path(path).as_os_str().to_owned());
        if let Some(branch) = branch.filter(|_| !create_branch) {
            validate_ref(branch)?;
            args.push(branch.into());
        }
        self.runner
            .run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    pub fn remove_worktree(&self, repository: &Path, path: &Path, force: bool) -> GitResult<()> {
        let mut args = vec![OsString::from("worktree"), OsString::from("remove")];
        if force {
            args.push("--force".into());
        }
        args.push("--".into());
        args.push(comparable_path(path).as_os_str().to_owned());
        self.runner
            .run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    /// Explicitly name and track the remote branch, independent of the
    /// repository's checkout.defaultRemote and branch.autoSetupMerge settings.
    pub fn add_tracking_worktree(
        &self,
        repository: &Path,
        path: &Path,
        remote: &str,
    ) -> GitResult<()> {
        validate_ref(remote)?;
        let name = remote
            .split_once('/')
            .map(|(_, name)| name)
            .ok_or_else(|| GitError::new(GitErrorKind::Other, "A remote branch is required."))?;
        validate_ref(name)?;
        self.runner.run(GitCommand::new().cwd(repository).args([
            OsString::from("worktree"),
            "add".into(),
            "--track".into(),
            "-b".into(),
            name.into(),
            "--".into(),
            comparable_path(path).as_os_str().to_owned(),
            remote.into(),
        ]))?;
        Ok(())
    }

    fn pathspec_command(
        &self,
        repository: &Path,
        prefix: &[&str],
        paths: &[PathBuf],
    ) -> GitResult<()> {
        if paths.is_empty() {
            return Ok(());
        }
        if self.git_runtime().capabilities.pathspec_from_file {
            let mut args = prefix.iter().map(OsString::from).collect::<Vec<_>>();
            args.extend([
                OsString::from("--pathspec-from-file=-"),
                OsString::from("--pathspec-file-nul"),
            ]);
            self.runner.run(
                GitCommand::new()
                    .cwd(repository)
                    .args(args)
                    .stdin(nul_pathspec(paths)),
            )?;
        } else {
            let mut args = prefix.iter().map(OsString::from).collect::<Vec<_>>();
            args.push("--".into());
            args.extend(paths.iter().map(|path| path.as_os_str().to_owned()));
            self.runner
                .run(GitCommand::new().cwd(repository).args(args))?;
        }
        Ok(())
    }
}

impl GitBackend for CliGitBackend {
    fn git_runtime(&self) -> &GitRuntime {
        self.runner.git_runtime()
    }

    fn discover(&self, roots: &[PathBuf]) -> GitResult<Vec<DiscoveredRepository>> {
        discovery::discover(&self.runner, roots)
    }

    fn status(
        &self,
        repository: &DiscoveredRepository,
        id: RepositoryId,
        generation: u64,
    ) -> GitResult<RepositorySnapshot> {
        // Like VS Code and Zed, list every untracked file rather than one entry
        // per untracked directory, so each file can be opened, staged or
        // discarded on its own. Ignored directories still stay collapsed.
        self.status_with_untracked(repository, id, generation, "all", None)
    }

    fn status_fast(
        &self,
        repository: &DiscoveredRepository,
        id: RepositoryId,
        generation: u64,
    ) -> GitResult<RepositorySnapshot> {
        // The first paint should not wait for an untracked-file traversal.
        // A detailed refresh follows immediately on the same worker.
        self.status_with_untracked(repository, id, generation, "no", None)
    }

    fn clone_repository(
        &self,
        url: &str,
        target: &Path,
        cancellation: &CancellationToken,
        on_output: Option<OutputSink>,
    ) -> GitResult<()> {
        if url.trim().is_empty() {
            return Err(GitError::new(
                GitErrorKind::Other,
                "Repository URL is empty.",
            ));
        }
        // A destination in an environment is cloned from its folder, by name, there.
        let (folder, destination) = match (
            remote::is_remote(target),
            target.parent(),
            target.file_name(),
        ) {
            (true, Some(parent), Some(name)) => (Some(parent.to_path_buf()), name.to_owned()),
            _ => (None, target.as_os_str().to_owned()),
        };
        let mut command = GitCommand::new()
            .args([
                OsString::from("clone"),
                OsString::from("--progress"),
                OsString::from("--"),
                OsString::from(url),
                destination,
            ])
            .allow_prompt()
            .timeout(Duration::from_secs(60 * 60));
        if let Some(folder) = folder {
            command = command.cwd(folder);
        }
        self.runner.run_observed(command, cancellation, on_output)?;
        Ok(())
    }
}

impl CliGitBackend {
    /// The status of a repository, taking the tags, worktrees and stashes of
    /// `keep` where it is given: they only change with Git's own directory.
    pub(super) fn status_keeping(
        &self,
        repository: &DiscoveredRepository,
        id: RepositoryId,
        generation: u64,
        keep: Option<&RepositorySnapshot>,
    ) -> GitResult<RepositorySnapshot> {
        self.status_with_untracked(repository, id, generation, "all", keep)
    }

    /// What `HEAD` holds of `path`, converted as a checkout would.
    pub(super) fn head_content(&self, repository: &Path, path: &Path) -> GitResult<Vec<u8>> {
        let object = format!("HEAD:{}", path.to_string_lossy().replace('\\', "/"));
        let command = GitCommand::new()
            .cwd(repository)
            .args(["cat-file", "--filters", &object])
            .read_only();
        Ok(self.runner.run(command)?.stdout)
    }

    fn status_with_untracked(
        &self,
        repository: &DiscoveredRepository,
        id: RepositoryId,
        generation: u64,
        untracked: &str,
        keep: Option<&RepositorySnapshot>,
    ) -> GitResult<RepositorySnapshot> {
        let mut args = vec![
            OsString::from("status"),
            OsString::from("--porcelain=v2"),
            OsString::from("--branch"),
            OsString::from("-z"),
            OsString::from(format!("--untracked-files={untracked}")),
        ];
        // `matching` lists an ignored directory once without walking it, which
        // keeps `target/` or `node_modules/` cheap. Git rejects it with `no`.
        if untracked != "no" {
            args.push(OsString::from("--ignored=matching"));
        }
        let status = GitCommand::new()
            .cwd(&repository.worktree_root)
            .args(args)
            .read_only();
        let root = &repository.worktree_root;
        // Keep the fast first paint process-free beyond status itself. The
        // detailed refresh enriches visible rows with real line statistics.
        let full = untracked != "no";
        let refs = full && keep.is_none();
        // None of these depends on another, so they run side by side.
        let (output, stats, tags, worktrees) = std::thread::scope(|scope| {
            let stats = full.then(|| scope.spawn(|| self.diff_stats(root)));
            let tags = refs.then(|| scope.spawn(|| self.tags(root)));
            let worktrees = refs.then(|| scope.spawn(|| self.worktrees(root)));
            (
                self.runner.run(status),
                stats.map(|read| read.join().expect("line stats")),
                tags.map(|read| read.join().expect("tags")),
                worktrees.map(|read| read.join().expect("worktrees")),
            )
        });
        let mut parsed = parse_porcelain_v2(&output?.stdout)?;
        for (path, stat) in stats.and_then(Result::ok).unwrap_or_default() {
            if let Some(file) = parsed.files.get_mut(&path) {
                file.stat = Some(stat);
            }
        }
        let repository_state = repository_state(repository, &parsed.head);
        let operation_step = (repository_state == RepositoryState::RebaseInProgress)
            .then(|| rebase_step(&repository.git_dir))
            .flatten();
        let features = repository_features(repository);
        Ok(RepositorySnapshot {
            id,
            worktree_root: repository.worktree_root.clone(),
            git_dir: repository.git_dir.clone(),
            common_dir: repository.common_dir.clone(),
            head: parsed.head,
            upstream: parsed.upstream,
            ahead: parsed.ahead,
            behind: parsed.behind,
            files: parsed.files.into(),
            ignored: parsed.ignored.into(),
            repository_state,
            operation_step,
            head_oid: parsed.head_oid,
            stashes: match keep {
                Some(kept) => kept.stashes.clone(),
                None => read_stashes(&repository.common_dir).into(),
            },
            tags: match keep {
                Some(kept) => kept.tags.clone(),
                None => tags.transpose()?.unwrap_or_default().into(),
            },
            worktrees: match keep {
                Some(kept) => kept.worktrees.clone(),
                None => worktrees.transpose()?.unwrap_or_default().into(),
            },
            features,
            generation,
        })
    }

    fn diff_stats(&self, repository: &Path) -> GitResult<std::collections::BTreeMap<PathBuf, DiffStat>> {
        let args = ["diff", "--numstat", "-z", "--no-ext-diff", "HEAD", "--"].map(OsString::from).to_vec();
        let output = self
            .runner
            .run(GitCommand::new().cwd(repository).args(args).read_only())?;
        parse_numstat(&output.stdout)
    }
}

/// The rebase step being applied and the total, from the rebase state
/// directory: `rebase-merge` for the default backend, `rebase-apply` for
/// the apply backend.
fn rebase_step(git_dir: &Path) -> Option<(u32, u32)> {
    let read =
        |path: PathBuf| -> Option<u32> { repo_fs::read_to_string(&path)?.trim().parse().ok() };
    [
        ("rebase-merge", "msgnum", "end"),
        ("rebase-apply", "next", "last"),
    ]
    .into_iter()
    .find_map(|(dir, step, total)| {
        let dir = git_dir.join(dir);
        Some((read(dir.join(step))?, read(dir.join(total))?))
    })
}

/// Stashes, newest first, read from the stash reflog without starting Git.
/// Each line is `<old> <new> <ident> <time> <zone>\t<message>`.
fn read_stashes(common_dir: &Path) -> Vec<StashInfo> {
    let Some(log) = repo_fs::read_to_string(&common_dir.join("logs").join("refs").join("stash"))
    else {
        return Vec::new();
    };
    let mut stashes = log
        .lines()
        .filter_map(|line| {
            let (header, message) = line.split_once('\t')?;
            let oid = header.split(' ').nth(1)?;
            Some((oid.to_owned(), message.to_owned()))
        })
        .collect::<Vec<_>>();
    stashes.reverse();
    stashes
        .into_iter()
        .enumerate()
        .map(|(index, (oid, message))| StashInfo {
            index,
            oid,
            message,
        })
        .collect()
}

fn repository_state(repository: &DiscoveredRepository, head: &HeadState) -> RepositoryState {
    let git = repo_fs::Names::of(&repository.git_dir);
    let common = repo_fs::Names::of(&repository.common_dir);
    if git.has("MERGE_HEAD") {
        RepositoryState::MergeInProgress
    } else if git.has("rebase-merge") || git.has("rebase-apply") {
        RepositoryState::RebaseInProgress
    } else if git.has("CHERRY_PICK_HEAD") {
        RepositoryState::CherryPickInProgress
    } else if git.has("REVERT_HEAD") {
        RepositoryState::RevertInProgress
    } else if common.has("BISECT_LOG") {
        RepositoryState::Bisecting
    } else {
        match head {
            HeadState::Detached(_) => RepositoryState::DetachedHead,
            HeadState::Unborn(_) => RepositoryState::UnbornBranch,
            HeadState::Branch(_) => RepositoryState::Normal,
        }
    }
}

/// A revision with `..` names a comparison rather than one commit: `a..b`,
/// `a...b` from where the two parted, `a..` for `a` against the working
/// tree, and `..a` for the working tree against `a`.
pub fn is_comparison(revision: &str) -> bool {
    revision.contains("..")
}

/// The command that prints what `revision` changed.
fn changes_of(revision: &str, options: &[&str]) -> Vec<OsString> {
    let mut args: Vec<OsString> = if is_comparison(revision) {
        vec!["diff".into(), "--no-ext-diff".into()]
    } else {
        // `--diff-merges=first-parent` is Git 2.31; this spelling is understood by all.
        ["show", "--format=", "--no-ext-diff", "-m", "--first-parent"].map(OsString::from).to_vec()
    };
    args.extend(options.iter().map(OsString::from));
    let to_worktree = revision.strip_suffix("..").filter(|from| !from.ends_with('.'));
    let from_worktree = revision.strip_prefix("..").filter(|to| !to.starts_with('.'));
    // Git compares only a commit with the working tree; the other way round
    // is that, reversed.
    args.extend(from_worktree.map(|_| OsString::from("-R")));
    let named = to_worktree.or(from_worktree).unwrap_or(revision);
    args.push(named.into());
    args.push("--".into());
    args
}

fn validate_ref(value: &str) -> GitResult<()> {
    if value.is_empty()
        || value.starts_with('-')
        || value.contains(['\0', '\n', '\r'])
        || value == ".."
    {
        Err(GitError::new(GitErrorKind::Other, "Invalid Git reference."))
    } else {
        Ok(())
    }
}

fn parse_worktrees(repository: &Path, input: &[u8]) -> GitResult<Vec<WorktreeInfo>> {
    let mut values = Vec::new();
    let mut current = None::<WorktreeInfo>;
    // Records end at a NUL with `-z`, else at a line end.
    let separator = if input.contains(&0) { 0 } else { b'\n' };
    for record in input
        .split(|byte| *byte == separator)
        .filter(|record| !record.is_empty())
    {
        let text = String::from_utf8_lossy(record);
        let text = text.trim_end_matches('\r');
        if let Some(path) = text.strip_prefix("worktree ") {
            if let Some(previous) = current.take() {
                values.push(previous);
            }
            current = Some(WorktreeInfo {
                path: repo_fs::spell(repository, path),
                oid: String::new(),
                branch: None,
                bare: false,
                detached: false,
                locked: None,
            });
        } else if let Some(current) = current.as_mut() {
            if let Some(value) = text.strip_prefix("HEAD ") {
                current.oid = value.to_owned();
            } else if let Some(value) = text.strip_prefix("branch ") {
                current.branch = Some(value.trim_start_matches("refs/heads/").to_owned());
            } else if text == "bare" {
                current.bare = true;
            } else if text == "detached" {
                current.detached = true;
            } else if let Some(value) = text.strip_prefix("locked") {
                current.locked = Some(value.trim().to_owned());
            }
        }
    }
    if let Some(current) = current {
        values.push(current);
    }
    Ok(values)
}

fn repository_features(repository: &DiscoveredRepository) -> RepositoryFeatures {
    let attributes = repo_fs::read_to_string(&repository.worktree_root.join(".gitattributes"))
        .unwrap_or_default();
    RepositoryFeatures {
        submodules: repo_fs::is_file(&repository.worktree_root.join(".gitmodules")),
        lfs: attributes.lines().any(|line| line.contains("filter=lfs")),
        sparse_checkout: repo_fs::Names::of(&repository.common_dir.join("info"))
            .has("sparse-checkout"),
        shallow: repo_fs::Names::of(&repository.common_dir).has("shallow"),
    }
}

fn parse_conflict_stages(input: &[u8]) -> GitResult<Vec<ConflictStages>> {
    let mut values = BTreeMap::<PathBuf, ConflictStages>::new();
    for record in input
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let Some(tab) = record.iter().position(|byte| *byte == b'\t') else {
            return Err(GitError::new(
                GitErrorKind::InvalidOutput,
                "Invalid conflict stage output.",
            ));
        };
        let header = String::from_utf8_lossy(&record[..tab]);
        let mut fields = header.split_whitespace();
        let _mode = fields.next();
        let oid = fields.next().ok_or_else(|| {
            GitError::new(GitErrorKind::InvalidOutput, "Missing conflict object id.")
        })?;
        let stage: u8 = fields
            .next()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| GitError::new(GitErrorKind::InvalidOutput, "Missing conflict stage."))?;
        let path = path_from_git_bytes(&record[tab + 1..]);
        let value = values
            .entry(path.clone())
            .or_insert_with(|| ConflictStages {
                path,
                ..ConflictStages::default()
            });
        match stage {
            1 => value.base = Some(oid.to_owned()),
            2 => value.ours = Some(oid.to_owned()),
            3 => value.theirs = Some(oid.to_owned()),
            _ => {}
        }
    }
    Ok(values.into_values().collect())
}

fn parse_blame(input: &str) -> GitResult<Vec<BlameLine>> {
    let mut result = Vec::new();
    let mut lines = input.lines().peekable();
    while let Some(header) = lines.next() {
        let mut fields = header.split_whitespace();
        let Some(oid) = fields.next() else { continue };
        if oid.len() < 4 || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let original_line = fields
            .next()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let final_line = fields
            .next()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let count = fields
            .next()
            .and_then(|value| value.parse().ok())
            .unwrap_or(1);
        let mut author = String::new();
        let mut author_time = 0;
        let mut summary = String::new();
        for line in lines.by_ref() {
            if line.starts_with('\t') {
                break;
            }
            if let Some(value) = line.strip_prefix("author ") {
                author = value.to_owned();
            } else if let Some(value) = line.strip_prefix("author-time ") {
                author_time = value.parse().unwrap_or_default();
            } else if let Some(value) = line.strip_prefix("summary ") {
                summary = value.to_owned();
            }
        }
        for offset in 0..count {
            result.push(BlameLine {
                oid: oid.to_owned(),
                original_line: original_line + offset,
                final_line: final_line + offset,
                author: author.clone(),
                author_time,
                summary: summary.clone(),
            });
        }
    }
    Ok(result)
}

#[cfg(unix)]
fn path_from_git_bytes(value: &[u8]) -> PathBuf {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(OsString::from_vec(value.to_vec()))
}

#[cfg(not(unix))]
fn path_from_git_bytes(value: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(value).into_owned())
}

/// Removes a file when dropped, so a private index never outlives its commit.
struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
pub(crate) mod tests;
