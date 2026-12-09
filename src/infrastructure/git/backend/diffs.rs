//! Diff reading and zero-context patches.

use super::*;

impl CliGitBackend {
    pub fn diff(
        &self,
        repository: &Path,
        target: DiffTarget,
        paths: &[PathBuf],
    ) -> GitResult<String> {
        self.diff_with_context(repository, target, paths, None)
    }

    /// Produce a whole-file diff suitable for a document-style diff editor.
    /// A very large context keeps unchanged lines in the same parsed hunk
    /// without requiring separate `git show` calls for the index and HEAD.
    pub fn full_diff(
        &self,
        repository: &Path,
        target: DiffTarget,
        paths: &[PathBuf],
    ) -> GitResult<String> {
        self.diff_with_context(repository, target, paths, Some(1_000_000))
    }

    pub(super) fn diff_with_context(
        &self,
        repository: &Path,
        target: DiffTarget,
        paths: &[PathBuf],
        context: Option<usize>,
    ) -> GitResult<String> {
        self.runner
            .run(Self::diff_command(repository, target, paths, context)?)?
            .stdout_text()
    }

    fn diff_command(
        repository: &Path,
        target: DiffTarget,
        paths: &[PathBuf],
        context: Option<usize>,
    ) -> GitResult<GitCommand> {
        let mut args = vec![OsString::from("diff"), OsString::from("--no-ext-diff")];
        if let Some(context) = context {
            args.push(OsString::from(format!("--unified={context}")));
        }
        match target {
            DiffTarget::HeadToIndex => args.push("--cached".into()),
            DiffTarget::IndexToWorktree => {}
            DiffTarget::HeadToWorktree => args.push("HEAD".into()),
            DiffTarget::Commit | DiffTarget::Changes => {
                return Err(GitError::new(
                    GitErrorKind::Unsupported,
                    "This comparison requires a commit or a repository change list.",
                ));
            }
        }
        args.push("--".into());
        args.extend(paths.iter().map(|path| path.as_os_str().to_owned()));
        Ok(GitCommand::new().cwd(repository).args(args).read_only())
    }

    /// The files of a diff, read as the output arrives. `None` when some file is binary or
    /// needs an object-aware read, which the whole-text route decides.
    pub fn streamed_diff(
        &self,
        repository: &Path,
        target: DiffTarget,
        paths: &[PathBuf],
        context: Option<usize>,
    ) -> GitResult<Option<Vec<crate::features::git::diff_document::StreamedFile>>> {
        let files = self.stream(Self::diff_command(repository, target, paths, context)?)?;
        Ok(files.iter().all(|file| file.plain).then_some(files))
    }

    /// The text files of `commit`'s diff against its first parent, read as the output arrives.
    /// Files that need an object-aware read are marked, not plain.
    pub fn streamed_commit_diff(
        &self,
        repository: &Path,
        commit: &str,
    ) -> GitResult<Vec<crate::features::git::diff_document::StreamedFile>> {
        validate_ref(commit)?;
        self.stream(
            GitCommand::new()
                .cwd(repository)
                .args(["show", "--format=", "--no-ext-diff", "-m", "--first-parent"])
                .arg(commit)
                .arg("--")
                .read_only(),
        )
    }

    fn stream(
        &self,
        command: GitCommand,
    ) -> GitResult<Vec<crate::features::git::diff_document::StreamedFile>> {
        let mut reader = crate::features::git::diff_document::DiffStreamReader::new();
        self.runner.run_streaming(
            command,
            &super::super::command::CancellationToken::default(),
            &mut |bytes| reader.feed(bytes),
        )?;
        reader.finish()
    }

    /// The conflicts of each of the unmerged `paths`, read from one combined
    /// diff, keyed by path relative to `repository`.
    pub fn conflict_regions(
        &self,
        repository: &Path,
        paths: &[PathBuf],
    ) -> GitResult<BTreeMap<PathBuf, Vec<crate::features::git::conflict::ConflictRegion>>> {
        Ok(crate::features::git::conflict::regions_by_file(
            &self.diff_with_context(repository, DiffTarget::IndexToWorktree, paths, Some(0))?,
        ))
    }

    /// The conflict-marker lines `git diff --check` still finds in `paths`,
    /// counted per file; a file that is clean is left out.
    pub fn leftover_conflict_markers(
        &self,
        repository: &Path,
        paths: &[PathBuf],
    ) -> GitResult<BTreeMap<PathBuf, usize>> {
        let mut args = vec![
            OsString::from("diff"),
            OsString::from("--no-ext-diff"),
            OsString::from("--check"),
            OsString::from("--"),
        ];
        args.extend(paths.iter().map(|path| path.as_os_str().to_owned()));
        let output = self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(args)
                .read_only()
                .accept_exit_code(2),
        )?;
        Ok(crate::features::git::conflict::leftover_markers(
            &output.stdout_text()?,
        ))
    }

    /// `path`'s diff with no context lines: one hunk per change block, as
    /// the source of single-change patches. Raw text keeps CRLF intact.
    pub fn zero_context_diff(
        &self,
        repository: &Path,
        target: DiffTarget,
        path: &Path,
    ) -> GitResult<String> {
        self.diff_with_context(repository, target, &[path.to_path_buf()], Some(0))
    }

    /// Apply a zero-context patch to the index, or to the worktree when
    /// `to_index` is false, in `reverse` to undo it.
    pub fn apply_zero_context_patch(
        &self,
        repository: &Path,
        patch: &str,
        to_index: bool,
        reverse: bool,
    ) -> GitResult<()> {
        let mut args = vec!["apply", "--unidiff-zero", "--whitespace=nowarn"];
        if to_index {
            args.push("--cached");
        }
        if reverse {
            args.push("--reverse");
        }
        args.push("-");
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(args)
                .stdin(patch.as_bytes().to_vec()),
        )?;
        Ok(())
    }

    /// The files `commit` changed against its first parent.
    pub fn commit_files(
        &self,
        repository: &Path,
        commit: &str,
    ) -> GitResult<Vec<(ChangeKind, PathBuf)>> {
        validate_ref(commit)?;
        let output = self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args([
                    "show",
                    "--format=",
                    "--name-status",
                    // `--diff-merges=first-parent` is Git 2.31; this spelling is understood by all.
                    "-m",
                    "--first-parent",
                    "-z",
                    commit,
                ])
                .read_only(),
        )?;
        // `<status>\0<path>\0`, or `<status>\0<old>\0<new>\0` for renames
        // and copies, which list the new path.
        let mut fields = output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|field| !field.is_empty());
        let mut files = Vec::new();
        while let Some(status) = fields.next() {
            let kind = ChangeKind::from_porcelain(status[0]);
            let mut path = fields.next();
            if matches!(kind, ChangeKind::Renamed | ChangeKind::Copied) {
                path = fields.next();
            }
            let Some(path) = path else {
                break;
            };
            files.push((kind, path_from_git_bytes(path)));
        }
        Ok(files)
    }

    /// `path`'s whole-file diff in `commit` against its first parent.
    pub fn commit_full_diff(
        &self,
        repository: &Path,
        commit: &str,
        path: &Path,
    ) -> GitResult<UnifiedDiff> {
        self.commit_diff(repository, commit, &[path.to_path_buf()], Some(1_000_000))
    }

    /// Read one overview body using the same plain-text path as a batch.
    /// Special encodings, binary files and header-only changes retain the
    /// object-aware comparison used by the full-file view.
    pub fn commit_file_diff(
        &self,
        repository: &Path,
        commit: &str,
        path: &Path,
    ) -> GitResult<UnifiedDiff> {
        validate_ref(commit)?;
        let paths = [path.to_path_buf()];
        if let Some(file) = self
            .commit_batch(repository, commit, None, &paths)?
            .remove(path)
        {
            return Ok(UnifiedDiff { files: vec![file] });
        }
        self.commit_diff(repository, commit, &paths, None)
    }

    /// `commit`'s diff against its first parent, limited to `paths` unless
    /// empty, with git's default context unless `context` is given.
    pub fn commit_diff(
        &self,
        repository: &Path,
        commit: &str,
        paths: &[PathBuf],
        context: Option<usize>,
    ) -> GitResult<UnifiedDiff> {
        validate_ref(commit)?;
        if paths.is_empty() {
            // One `git show` serves every file that needs no special decoding;
            // only binary, BOM-marked or non-UTF-8 files take the per-file
            // route, which costs several Git processes each.
            let mut batch = self.commit_batch(repository, commit, context, &[])?;
            let mut result = UnifiedDiff::default();
            for (_, path) in self.commit_files(repository, commit)? {
                if let Some(file) = batch.remove(&path) {
                    result.files.push(file);
                } else {
                    result.files.extend(
                        self.commit_diff(repository, commit, &[path], context)?
                            .files,
                    );
                }
            }
            return Ok(result);
        }
        if let Some(diff) = crate::infrastructure::git::encoded_diff::compare(
            &self.runner,
            repository,
            DiffTarget::Commit,
            paths,
            Some(commit),
            context,
        )? {
            return Ok(diff);
        }
        let mut args = vec![
            OsString::from("show"),
            OsString::from("--format="),
            OsString::from("--no-ext-diff"),
        ];
        if let Some(context) = context {
            args.push(OsString::from(format!("--unified={context}")));
        }
        args.extend([OsString::from("-m"), OsString::from("--first-parent")]);
        args.push(OsString::from(commit));
        args.push(OsString::from("--"));
        args.extend(paths.iter().map(|path| path.as_os_str().to_owned()));
        let text = self
            .runner
            .run(GitCommand::new().cwd(repository).args(args).read_only())?
            .stdout_text()?;
        parse_unified(&text)
    }

    /// The text diffs of `commit`'s requested files from a single `git show`,
    /// keyed by path. Files whose patch may need encoding-aware handling are
    /// left out so the caller can read them individually.
    pub(super) fn commit_batch(
        &self,
        repository: &Path,
        commit: &str,
        context: Option<usize>,
        paths: &[PathBuf],
    ) -> GitResult<std::collections::HashMap<PathBuf, FileDiff>> {
        let mut args = vec![
            OsString::from("show"),
            OsString::from("--format="),
            OsString::from("--no-ext-diff"),
        ];
        if let Some(context) = context {
            args.push(OsString::from(format!("--unified={context}")));
        }
        args.extend([OsString::from("-m"), OsString::from("--first-parent")]);
        args.push(OsString::from(commit));
        args.push(OsString::from("--"));
        args.extend(paths.iter().map(|path| path.as_os_str().to_owned()));
        let output = self
            .runner
            .run(GitCommand::new().cwd(repository).args(args).read_only())?;
        let text = String::from_utf8_lossy(&output.stdout);
        let plain = |file: &FileDiff| {
            !file.binary
                && file
                    .hunks
                    .iter()
                    .flat_map(|hunk| &hunk.lines)
                    .all(|line| match line {
                        DiffLine::Context(s) | DiffLine::Addition(s) | DiffLine::Deletion(s) => {
                            !s.contains('\u{feff}') && !s.contains('\u{fffd}')
                        }
                        DiffLine::NoNewline => true,
                    })
        };
        Ok(parse_unified(&text)?
            .files
            .into_iter()
            .filter(plain)
            .filter_map(|file| {
                let path = file.new_path.clone().or_else(|| file.old_path.clone())?;
                Some((path, file))
            })
            .collect())
    }

    pub fn parsed_diff(
        &self,
        repository: &Path,
        target: DiffTarget,
        paths: &[PathBuf],
    ) -> GitResult<UnifiedDiff> {
        self.parsed_bytes_diff(repository, target, paths, None)
    }

    pub(super) fn parsed_bytes_diff(
        &self,
        repository: &Path,
        target: DiffTarget,
        paths: &[PathBuf],
        context: Option<usize>,
    ) -> GitResult<UnifiedDiff> {
        let raw = self.diff_with_context(repository, target, paths, context);
        if let Ok(text) = &raw
            && !text.contains("Binary files ")
            && !text.contains("GIT binary patch")
            && !text.contains('\u{feff}')
        {
            return parse_unified(text);
        }
        if paths.len() == 1 {
            if let Some(diff) = crate::infrastructure::git::encoded_diff::compare(
                &self.runner,
                repository,
                target,
                paths,
                None,
                context,
            )? {
                return Ok(diff);
            }
            return parse_unified(&raw?);
        }
        if paths.is_empty() {
            let mut command = GitCommand::new()
                .cwd(repository)
                .args(["diff", "--name-only", "-z"]);
            if target == DiffTarget::HeadToIndex {
                command = command.args(["--cached"]);
            } else if target == DiffTarget::HeadToWorktree {
                command = command.args(["HEAD"]);
            }
            let output = self.runner.run(command.args(["--"]).read_only())?;
            let mut result = UnifiedDiff::default();
            for path in output.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()) {
                let path = path_from_git_bytes(path);
                let value = if let Some(diff) = crate::infrastructure::git::encoded_diff::compare(
                    &self.runner,
                    repository,
                    target,
                    std::slice::from_ref(&path),
                    None,
                    context,
                )? {
                    diff
                } else {
                    parse_unified(&self.diff_with_context(
                        repository,
                        target,
                        std::slice::from_ref(&path),
                        context,
                    )?)?
                };
                result.files.extend(value.files);
            }
            Ok(result)
        } else {
            parse_unified(&self.diff_with_context(repository, target, paths, context)?)
        }
    }

    pub fn parsed_full_diff(
        &self,
        repository: &Path,
        target: DiffTarget,
        paths: &[PathBuf],
    ) -> GitResult<UnifiedDiff> {
        self.parsed_bytes_diff(repository, target, paths, Some(1_000_000))
    }
}
