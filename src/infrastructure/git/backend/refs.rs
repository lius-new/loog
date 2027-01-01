//! Branches, tags and switching.

use super::*;

impl CliGitBackend {
    pub fn branches(&self, repository: &Path) -> GitResult<Vec<BranchInfo>> {
        let output = self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args([
                    "for-each-ref",
                    "--sort=-committerdate",
                    "--format=%(refname)%00%(refname:short)%00%(HEAD)%00%(objectname)%00%(upstream:short)%00%(worktreepath)%00%(committerdate:unix)%00%(upstream:track,nobracket)%00",
                    "refs/heads",
                    "refs/remotes",
                ])
                .read_only(),
        )?;
        let mut branches = parse_branches(&output.stdout)?;
        for branch in &mut branches {
            if let Some(path) = &mut branch.worktree_path {
                *path = repo_fs::spell(repository, &path.to_string_lossy());
            }
        }
        Ok(branches)
    }

    /// The local branches whose tips HEAD already holds.
    pub fn merged_branches(&self, repository: &Path) -> GitResult<Vec<String>> {
        let text = self
            .runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["for-each-ref", "--merged=HEAD", "--format=%(refname:short)", "refs/heads"])
                    .read_only(),
            )?
            .stdout_text()?;
        Ok(text.lines().map(str::to_owned).collect())
    }

    pub fn tags(&self, repository: &Path) -> GitResult<Vec<TagInfo>> {
        let text = self
            .runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args([
                        "for-each-ref",
                        "--sort=-creatordate",
                        "--format=%(refname:strip=2)%00%(objecttype)%00%(objectname)%00%(*objecttype)%00%(*objectname)",
                        "refs/tags/",
                    ])
                    .read_only(),
            )?
            .stdout_text()?;
        text.lines()
            .map(|line| {
                let fields = line.split('\0').collect::<Vec<_>>();
                if fields.len() != 5 {
                    return Err(GitError::new(
                        GitErrorKind::InvalidOutput,
                        "Invalid tag output.",
                    ));
                }
                let commit = if fields[1] == "commit" {
                    Some(fields[2].to_owned())
                } else if fields[3] == "commit" {
                    Some(fields[4].to_owned())
                } else {
                    None
                };
                Ok(TagInfo {
                    name: fields[0].to_owned(),
                    commit,
                })
            })
            .collect()
    }

    pub fn tag_details(&self, repository: &Path, name: &str) -> GitResult<TagDetails> {
        validate_ref(name)?;
        let reference = format!("refs/tags/{name}");
        let output = self.runner.run(GitCommand::new().cwd(repository).args([
            "for-each-ref", "--count=1",
            "--format=%(refname)%00%(objecttype)%00%(objectname)%00%(*objecttype)%00%(*objectname)%00%(taggername)%00%(taggeremail:trim)%00%(taggerdate:format-local:%Y-%m-%d %H:%M)%00%(contents)",
            &reference,
        ]).read_only())?.stdout_text()?;
        let fields = output.splitn(9, '\0').collect::<Vec<_>>();
        if fields.len() != 9 || fields[0] != reference {
            return Err(GitError::new(
                GitErrorKind::Other,
                "The tag is no longer available.",
            ));
        }
        let annotated = fields[1] == "tag";
        let (target_kind, target) = if annotated {
            (fields[3], fields[4])
        } else {
            (fields[1], fields[2])
        };
        let commit = if target_kind == "commit" {
            Some(self.commit_details(repository, target)?)
        } else {
            None
        };
        Ok(TagDetails {
            target: target.to_owned(),
            target_kind: target_kind.to_owned(),
            annotation: annotated.then(|| TagAnnotation {
                tagger: fields[5].to_owned(),
                email: fields[6].to_owned(),
                date: fields[7].to_owned(),
                message: fields[8].trim_end().to_owned(),
            }),
            commit,
        })
    }

    pub(super) fn validate_tag_name(&self, repository: &Path, name: &str) -> GitResult<()> {
        validate_ref(name)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["check-ref-format", &format!("refs/tags/{name}")])
                .read_only(),
        )?;
        Ok(())
    }

    pub fn switch(&self, repository: &Path, branch: &str) -> GitResult<()> {
        validate_ref(branch)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["switch", "--", branch]),
        )?;
        Ok(())
    }

    /// Back to what was checked out before this.
    pub fn switch_previous(&self, repository: &Path) -> GitResult<()> {
        self.runner.run(GitCommand::new().cwd(repository).args(["switch", "-"]))?;
        Ok(())
    }

    /// Create a local branch tracking `remote` (e.g. `origin/feature`) and
    /// switch to it. Git derives the local name from the remote's refspec.
    pub fn switch_tracking(&self, repository: &Path, remote: &str) -> GitResult<()> {
        validate_ref(remote)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["switch", "--track", "--", remote]),
        )?;
        Ok(())
    }

    pub fn create_branch(
        &self,
        repository: &Path,
        branch: &str,
        start: Option<&str>,
    ) -> GitResult<()> {
        validate_ref(branch)?;
        if let Some(start) = start {
            validate_ref(start)?;
        }
        let mut args = vec![
            OsString::from("switch"),
            OsString::from("-c"),
            branch.into(),
        ];
        if let Some(start) = start {
            args.push(start.into());
        }
        self.runner
            .run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    pub fn delete_branch(&self, repository: &Path, branch: &str, force: bool) -> GitResult<()> {
        validate_ref(branch)?;
        self.runner.run(GitCommand::new().cwd(repository).args([
            "branch",
            if force { "-D" } else { "-d" },
            "--",
            branch,
        ]))?;
        Ok(())
    }

    pub fn rename_branch(&self, repository: &Path, old: &str, new: &str) -> GitResult<()> {
        validate_ref(old)?;
        validate_ref(new)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["branch", "--move", "--", old, new]),
        )?;
        Ok(())
    }

    pub fn create_tag(&self, repository: &Path, tag: &str, target: Option<&str>) -> GitResult<()> {
        self.validate_tag_name(repository, tag)?;
        let mut args = vec![
            OsString::from("tag"),
            OsString::from("--no-sign"),
            OsString::from("--"),
            tag.into(),
        ];
        if let Some(target) = target {
            validate_ref(target)?;
            args.push(target.into());
        }
        self.runner
            .run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    pub fn delete_tag(&self, repository: &Path, tag: &str) -> GitResult<()> {
        self.validate_tag_name(repository, tag)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["tag", "--delete", "--", tag]),
        )?;
        Ok(())
    }

    pub fn history(
        &self,
        repository: &Path,
        revision: Option<&str>,
        path: Option<&Path>,
        skip: usize,
        limit: usize,
    ) -> GitResult<Vec<CommitSummary>> {
        self.history_matching(repository, revision.as_slice(), path, false, None, skip, limit)
    }

    /// [`Self::history`] of all of `revisions`, or of HEAD with none; of every
    /// branch with `all`, and with `containing` only the commits that add or
    /// remove that text.
    #[allow(clippy::too_many_arguments)]
    pub fn history_matching(
        &self,
        repository: &Path,
        revisions: &[&str],
        path: Option<&Path>,
        all: bool,
        containing: Option<&str>,
        skip: usize,
        limit: usize,
    ) -> GitResult<Vec<CommitSummary>> {
        let mut args = vec![
            OsString::from("log"),
            OsString::from("--date-order"),
            OsString::from(format!("--skip={skip}")),
            OsString::from(format!("--max-count={}", limit.clamp(1, 500))),
            OsString::from("--decorate=full"),
            OsString::from("--format=%x1e%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%D"),
        ];
        if let Some(text) = containing {
            args.push(format!("-S{text}").into());
        }
        if all {
            // Stashes are listed on their own, not as commits of a branch.
            args.extend(["--exclude=refs/stash".into(), "--all".into()]);
        }
        for revision in revisions {
            validate_ref(revision)?;
            args.push(revision.into());
        }
        if let Some(path) = path {
            args.push("--follow".into());
            args.push("--".into());
            args.push(path.as_os_str().to_owned());
        }
        let text = self
            .runner
            .run(GitCommand::new().cwd(repository).args(args).read_only())?
            .stdout_text()?;
        parse_log(&text)
    }
}
