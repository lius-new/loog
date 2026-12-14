//! Staging, unstaging, discarding and committing.

use super::*;

impl CliGitBackend {
    pub fn stage(&self, repository: &Path, paths: &[PathBuf]) -> GitResult<()> {
        self.pathspec_command(repository, &["add"], paths)?;
        Ok(())
    }

    pub fn unstage(&self, repository: &Path, paths: &[PathBuf]) -> GitResult<()> {
        if self.git_runtime().capabilities.restore {
            self.pathspec_command(repository, &["restore", "--staged"], paths)?;
        } else {
            self.pathspec_command(repository, &["reset", "HEAD"], paths)?;
        }
        Ok(())
    }

    /// Delete untracked files and folders. There is no trash behind this, so it is for
    /// repositories where the system trash is out of reach.
    pub fn clean_untracked(&self, repository: &Path, paths: &[PathBuf]) -> GitResult<()> {
        // `git clean` has no pathspec file, so the paths go on the command line, in
        // batches that keep it short.
        for batch in paths.chunks(100) {
            let mut args: Vec<OsString> = ["clean", "-f", "-d", "--"]
                .into_iter()
                .map(OsString::from)
                .collect();
            args.extend(batch.iter().map(|path| path.as_os_str().to_owned()));
            self.runner
                .run(GitCommand::new().cwd(repository).args(args))?;
        }
        Ok(())
    }

    pub fn restore_worktree(&self, repository: &Path, paths: &[PathBuf]) -> GitResult<()> {
        if !self.git_runtime().capabilities.restore {
            return Err(GitError::new(
                GitErrorKind::Unsupported,
                "This Git runtime does not support safe restore.",
            ));
        }
        self.pathspec_command(repository, &["restore"], paths)?;
        Ok(())
    }

    pub fn apply_index_patch(
        &self,
        repository: &Path,
        patch: &[u8],
        reverse: bool,
        expected_index_tree: Option<&str>,
    ) -> GitResult<()> {
        if let Some(expected) = expected_index_tree {
            let current = self.index_tree(repository)?;
            if current.trim() != expected.trim() {
                return Err(GitError::new(
                    GitErrorKind::Conflict,
                    "The index changed after this diff was generated. Refresh and try again.",
                ));
            }
        }
        let mut args = vec!["apply", "--cached", "--recount", "--whitespace=nowarn"];
        if reverse {
            args.push("--reverse");
        }
        args.push("-");
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(args)
                .stdin(patch.to_vec()),
        )?;
        Ok(())
    }

    pub fn apply_worktree_patch(
        &self,
        repository: &Path,
        patch: &[u8],
        reverse: bool,
    ) -> GitResult<()> {
        let mut args = vec!["apply", "--recount", "--whitespace=nowarn"];
        if reverse {
            args.push("--reverse");
        }
        args.push("-");
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(args)
                .stdin(patch.to_vec()),
        )?;
        Ok(())
    }

    pub fn index_tree(&self, repository: &Path) -> GitResult<String> {
        self.runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["write-tree"])
                    .read_only(),
            )?
            .stdout_text()
            .map(|value| value.trim().to_owned())
    }

    pub fn commit(
        &self,
        repository: impl Into<loog_workspace_api::ResourceRef>,
        message: &str,
        amend: bool,
        signoff: bool,
    ) -> GitResult<String> {
        // Amending with no new message keeps the commit's own.
        let keep_message = amend && message.trim().is_empty();
        let mut args = vec![
            "commit",
            if keep_message {
                "--no-edit"
            } else {
                "--file=-"
            },
        ];
        if amend {
            args.push("--amend");
        }
        if signoff {
            args.push("--signoff");
        }
        let mut command = GitCommand::new().cwd(repository).args(args);
        if !keep_message {
            command = command.stdin(message.as_bytes().to_vec());
        }
        self.runner.run(command)?.stdout_text()
    }

    /// Commit exactly `whole` files and the chosen `blocks` of other files,
    /// whatever else is staged. The commit is cut from a private copy of the
    /// index, so anything staged elsewhere stays staged, and afterwards the real
    /// index is brought up to the new commit for the committed paths only.
    pub fn commit_selection(
        &self,
        repository: &Path,
        whole: &[PathBuf],
        blocks: &[(PathBuf, Vec<ChangeBlock>)],
        message: &str,
        amend: bool,
        signoff: bool,
    ) -> GitResult<String> {
        // COMPAT(environment-index-file): a repository in a provider environment
        // runs Git elsewhere, where a private index path set here does not
        // reach. It keeps the older commit of the whole index, with the chosen
        // whole files added first and no block choices. Retained for as long
        // as environment executors cannot pass an environment; no removal
        // version is scheduled.
        if remote::locate(repository).is_some() {
            if !blocks.is_empty() {
                return Err(GitError::new(
                    GitErrorKind::Unsupported,
                    "Committing part of a file is not available in this environment.",
                ));
            }
            self.stage(repository, whole)?;
            return self.commit(repository, message, amend, signoff);
        }
        let index = self.private_index(repository)?;
        let _cleanup = RemoveOnDrop(index.clone());
        let git = |args: Vec<OsString>, stdin: Vec<u8>| -> GitResult<GitOutput> {
            self.runner.run(
                GitCommand::new()
                    .cwd(repository)
                    .args(args)
                    .stdin(stdin)
                    .env("GIT_INDEX_FILE", index.as_os_str()),
            )
        };
        git(
            if self.has_head(repository)? {
                vec!["read-tree".into(), "HEAD".into()]
            } else {
                vec!["read-tree".into(), "--empty".into()]
            },
            Vec::new(),
        )?;
        // In batches, so a long list stays within the command line limit.
        for batch in whole.chunks(200) {
            let mut args: Vec<OsString> = vec!["add".into(), "-A".into(), "--".into()];
            args.extend(batch.iter().map(|path| path.as_os_str().to_owned()));
            git(args, Vec::new())?;
        }
        for (path, chosen) in blocks {
            for patch in self.block_patches(repository, path, chosen)? {
                git(
                    [
                        "apply",
                        "--cached",
                        "--unidiff-zero",
                        "--whitespace=nowarn",
                        "-",
                    ]
                    .map(OsString::from)
                    .to_vec(),
                    patch.into_bytes(),
                )?;
            }
        }
        // Amending with no new message keeps the commit's own.
        let keep_message = amend && message.trim().is_empty();
        let mut args: Vec<OsString> = vec![
            "commit".into(),
            if keep_message {
                "--no-edit"
            } else {
                "--file=-"
            }
            .into(),
        ];
        if amend {
            args.push("--amend".into());
        }
        if signoff {
            args.push("--signoff".into());
        }
        let output = git(
            args,
            if keep_message {
                Vec::new()
            } else {
                message.as_bytes().to_vec()
            },
        )?
        .stdout_text()?;
        // The real index still holds the old entries of the committed paths.
        let committed: Vec<PathBuf> = (whole.iter())
            .chain(blocks.iter().map(|(path, _)| path))
            .cloned()
            .collect();
        let _ = self.pathspec_command(repository, &["reset", "-q"], &committed);
        Ok(output)
    }

    /// Whether `HEAD` names a commit (false in a repository with no commits).
    pub(super) fn has_head(&self, repository: &Path) -> GitResult<bool> {
        Ok(self
            .runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["rev-parse", "--verify", "-q", "HEAD"])
                    .read_only()
                    .accept_exit_code(1),
            )?
            .code
            == Some(0))
    }

    /// The patches of the `chosen` blocks of `path`, bottom first: each is
    /// numbered against HEAD, so applying the lower ones first keeps the
    /// numbers of the upper ones true.
    pub(super) fn block_patches(
        &self,
        repository: &Path,
        path: &Path,
        chosen: &[ChangeBlock],
    ) -> GitResult<Vec<String>> {
        let raw = self.zero_context_diff(repository, DiffTarget::HeadToWorktree, path)?;
        let diff = crate::features::git::diff::split_raw_diff(&raw)?;
        let mut patches = Vec::new();
        for block in chosen {
            let hunk = diff
                .hunks
                .iter()
                .find(|hunk| {
                    (
                        hunk.old_start,
                        hunk.old_lines,
                        hunk.new_start,
                        hunk.new_lines,
                    ) == (
                        block.old_start,
                        block.old_lines,
                        block.new_start,
                        block.new_lines,
                    )
                })
                .ok_or_else(|| {
                    GitError::new(
                        GitErrorKind::Conflict,
                        "A selected change moved since it was chosen. Select it again.",
                    )
                })?;
            let patch = diff.patch(hunk).ok_or_else(|| {
                GitError::new(
                    GitErrorKind::Unsupported,
                    "New, deleted and renamed files are committed as a whole.",
                )
            })?;
            patches.push((hunk.old_start, patch));
        }
        patches.sort_by_key(|(start, _)| std::cmp::Reverse(*start));
        Ok(patches.into_iter().map(|(_, patch)| patch).collect())
    }

    /// Where the private index of a commit goes: inside the Git directory.
    pub(super) fn private_index(&self, repository: &Path) -> GitResult<PathBuf> {
        let output = self
            .runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["rev-parse", "--git-path", "loog-commit-index"])
                    .read_only(),
            )?
            .stdout_text()?;
        let path = PathBuf::from(output.trim());
        let path = if path.is_relative() {
            without_verbatim_prefix(repository).join(path)
        } else {
            path
        };
        let _ = std::fs::remove_file(&path);
        Ok(path)
    }

    /// Undo the last commit, keeping its changes staged. Returns the undone
    /// commit's message.
    pub fn undo_commit(&self, repository: &Path) -> GitResult<String> {
        let message = self
            .runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["log", "-1", "--format=%B"])
                    .read_only(),
            )?
            .stdout_text()?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["reset", "--soft", "HEAD^"]),
        )?;
        Ok(message.trim_end().to_owned())
    }

    /// `commit`'s author, local date, full message and change counts
    /// against its first parent.
    pub fn commit_details(&self, repository: &Path, commit: &str) -> GitResult<CommitDetails> {
        validate_ref(commit)?;
        let text = self
            .runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args([
                        "show",
                        "--no-ext-diff",
                        "--shortstat",
                        "-m",
                        "--first-parent",
                        "--date=format-local:%Y-%m-%d %H:%M",
                        "--format=%an%x00%ae%x00%ad%x00%B%x00",
                        commit,
                        "--",
                    ])
                    .read_only(),
            )?
            .stdout_text()?;
        let mut fields = text.splitn(5, '\0');
        let mut field = || fields.next().unwrap_or_default().to_owned();
        let mut details = CommitDetails {
            author: field(),
            author_email: field(),
            date: field(),
            message: field().trim_end().to_owned(),
            ..Default::default()
        };
        details.set_shortstat(&field());
        Ok(details)
    }
}

/// Git for Windows rejects `\\?\` verbatim paths in `GIT_INDEX_FILE` ("Unable
/// to create ... .lock: Invalid argument"), but canonicalized repository roots
/// carry that prefix. Drop it when the rest is a plain drive path; UNC shares
/// (`\\?\UNC\...`) stay untouched.
fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.as_os_str().to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") && rest.as_bytes().get(1) == Some(&b':') => {
            PathBuf::from(rest)
        }
        _ => path.to_path_buf(),
    }
}

#[cfg(test)]
mod verbatim_prefix_tests {
    use super::without_verbatim_prefix;
    use std::path::{Path, PathBuf};

    #[test]
    fn drive_paths_lose_the_verbatim_prefix_and_other_paths_stay() {
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\C:\work\repo")),
            PathBuf::from(r"C:\work\repo")
        );
        for unchanged in [
            r"C:\work\repo",
            r"\\?\UNC\server\share\repo",
            "/home/me/repo",
        ] {
            assert_eq!(
                without_verbatim_prefix(Path::new(unchanged)),
                PathBuf::from(unchanged)
            );
        }
    }
}
