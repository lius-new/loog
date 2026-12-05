//! Remotes, sync, operations in progress and maintenance.

use super::*;

impl CliGitBackend {
    pub fn remotes(&self, repository: &Path) -> GitResult<Vec<RemoteInfo>> {
        let text = self
            .runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["remote", "-v"])
                    .read_only(),
            )?
            .stdout_text()?;
        let mut values = BTreeMap::<String, RemoteInfo>::new();
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            let (Some(name), Some(url), Some(kind)) = (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let remote = values.entry(name.to_owned()).or_insert_with(|| RemoteInfo {
                name: name.to_owned(),
                fetch_url: None,
                push_url: None,
            });
            match kind {
                "(fetch)" => remote.fetch_url = Some(url.to_owned()),
                "(push)" => remote.push_url = Some(url.to_owned()),
                _ => {}
            }
        }
        Ok(values.into_values().collect())
    }

    pub fn add_remote(&self, repository: &Path, name: &str, url: &str) -> GitResult<()> {
        validate_ref(name)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["remote", "add", "--", name, url]),
        )?;
        Ok(())
    }

    pub fn remove_remote(&self, repository: &Path, name: &str) -> GitResult<()> {
        validate_ref(name)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["remote", "remove", "--", name]),
        )?;
        Ok(())
    }

    pub fn fetch(&self, repository: &Path, remote: Option<&str>, prune: bool) -> GitResult<()> {
        let mut args = vec!["fetch", "--progress"];
        if prune {
            args.push("--prune");
        }
        if let Some(remote) = remote {
            validate_ref(remote)?;
            args.push(remote);
        }
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(args)
                .allow_prompt()
                .timeout(Duration::from_secs(60 * 30)),
        )?;
        Ok(())
    }

    pub fn pull(&self, repository: &Path, rebase: bool) -> GitResult<()> {
        let mut args = vec!["pull", "--progress"];
        if rebase {
            args.push("--rebase");
        }
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(args)
                .allow_prompt()
                .timeout(Duration::from_secs(60 * 30)),
        )?;
        Ok(())
    }

    pub fn push(
        &self,
        repository: &Path,
        set_upstream: Option<(&str, &str)>,
        force_with_lease: bool,
    ) -> GitResult<()> {
        let mut args = vec![OsString::from("push"), OsString::from("--progress")];
        if force_with_lease {
            args.push("--force-with-lease".into());
        }
        if let Some((remote, branch)) = set_upstream {
            validate_ref(remote)?;
            validate_ref(branch)?;
            args.extend([
                OsString::from("--set-upstream"),
                remote.into(),
                branch.into(),
            ]);
        }
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(args)
                .allow_prompt()
                .timeout(Duration::from_secs(60 * 30)),
        )?;
        Ok(())
    }

    pub fn push_tag(&self, repository: &Path, remote: &str, name: &str) -> GitResult<()> {
        self.validate_tag_name(repository, name)?;
        validate_ref(remote)?;
        if !self
            .remotes(repository)?
            .iter()
            .any(|entry| entry.name == remote)
        {
            return Err(GitError::new(
                GitErrorKind::Other,
                "The remote is no longer configured.",
            ));
        }
        let reference = format!("refs/tags/{name}");
        let refspec = format!("{reference}:{reference}");
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args([
                    "-c",
                    &format!("remote.{remote}.mirror=false"),
                    "push",
                    "--progress",
                    "--no-follow-tags",
                    "--",
                    remote,
                    &refspec,
                ])
                .allow_prompt()
                .timeout(Duration::from_secs(60 * 30)),
        )?;
        Ok(())
    }

    pub fn continue_operation(&self, repository: &Path, state: RepositoryState) -> GitResult<()> {
        let args = match state {
            RepositoryState::MergeInProgress => vec!["merge", "--continue"],
            RepositoryState::RebaseInProgress => vec!["rebase", "--continue"],
            RepositoryState::CherryPickInProgress => vec!["cherry-pick", "--continue"],
            RepositoryState::RevertInProgress => vec!["revert", "--continue"],
            _ => {
                return Err(GitError::new(
                    GitErrorKind::Unsupported,
                    "No Git operation is active.",
                ));
            }
        };
        self.runner
            .run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    pub fn abort_operation(&self, repository: &Path, state: RepositoryState) -> GitResult<()> {
        let args = match state {
            RepositoryState::MergeInProgress => vec!["merge", "--abort"],
            RepositoryState::RebaseInProgress => vec!["rebase", "--abort"],
            RepositoryState::CherryPickInProgress => vec!["cherry-pick", "--abort"],
            RepositoryState::RevertInProgress => vec!["revert", "--abort"],
            RepositoryState::Bisecting => vec!["bisect", "reset"],
            _ => {
                return Err(GitError::new(
                    GitErrorKind::Unsupported,
                    "No Git operation is active.",
                ));
            }
        };
        self.runner
            .run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    /// Resolve `path`'s conflict with one side's version, then stage it. A
    /// side that deleted the file resolves by deleting it.
    pub fn resolve_conflict(
        &self,
        repository: &Path,
        path: &Path,
        side: ConflictSide,
    ) -> GitResult<()> {
        let stages = self.conflict_stages(repository)?;
        let Some(stages) = stages.iter().find(|stages| stages.path == path) else {
            return Err(GitError::new(
                GitErrorKind::Other,
                "The file has no conflict to resolve.",
            ));
        };
        let (flag, present) = match side {
            ConflictSide::Ours => ("--ours", stages.ours.is_some()),
            ConflictSide::Theirs => ("--theirs", stages.theirs.is_some()),
        };
        if present {
            self.runner.run(
                GitCommand::new()
                    .cwd(repository)
                    .args([OsString::from("checkout"), flag.into(), "--".into()])
                    .arg(path.as_os_str()),
            )?;
            self.stage(repository, &[path.to_path_buf()])
        } else {
            self.runner.run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["rm", "--quiet", "--"])
                    .arg(path.as_os_str()),
            )?;
            Ok(())
        }
    }

    pub fn merge(&self, repository: &Path, revision: &str) -> GitResult<()> {
        validate_ref(revision)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["merge", "--", revision]),
        )?;
        Ok(())
    }

    pub fn rebase(&self, repository: &Path, revision: &str) -> GitResult<()> {
        validate_ref(revision)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["rebase", "--", revision]),
        )?;
        Ok(())
    }

    pub fn cherry_pick(&self, repository: &Path, revision: &str) -> GitResult<()> {
        validate_ref(revision)?;
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["cherry-pick", "--", revision]),
        )?;
        Ok(())
    }

    pub fn revert(&self, repository: &Path, revision: &str) -> GitResult<()> {
        validate_ref(revision)?;
        self.runner.run(GitCommand::new().cwd(repository).args([
            "revert",
            "--no-edit",
            "--",
            revision,
        ]))?;
        Ok(())
    }

    pub fn conflict_stages(&self, repository: &Path) -> GitResult<Vec<ConflictStages>> {
        let output = self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["ls-files", "--unmerged", "-z"])
                .read_only(),
        )?;
        parse_conflict_stages(&output.stdout)
    }

    pub fn read_blob(&self, repository: &Path, oid: &str) -> GitResult<Vec<u8>> {
        if oid.len() < 4 || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(GitError::new(GitErrorKind::Other, "Invalid Git object id."));
        }
        Ok(self
            .runner
            .run(
                GitCommand::new()
                    .cwd(repository)
                    .args(["cat-file", "blob", oid])
                    .read_only(),
            )?
            .stdout)
    }

    pub fn blame(&self, repository: &Path, path: &Path) -> GitResult<Vec<BlameLine>> {
        let output = self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args([
                    OsString::from("blame"),
                    OsString::from("--line-porcelain"),
                    OsString::from("--"),
                    path.as_os_str().to_owned(),
                ])
                .read_only(),
        )?;
        parse_blame(&String::from_utf8_lossy(&output.stdout))
    }

    pub fn submodule_update(&self, repository: &Path, recursive: bool) -> GitResult<()> {
        let mut args = vec!["submodule", "update", "--init"];
        if recursive {
            args.push("--recursive");
        }
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(args)
                .allow_prompt()
                .timeout(Duration::from_secs(60 * 30)),
        )?;
        Ok(())
    }

    pub fn lfs_pull(&self, repository: &Path) -> GitResult<()> {
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["lfs", "pull"])
                .allow_prompt()
                .timeout(Duration::from_secs(60 * 30)),
        )?;
        Ok(())
    }

    pub fn sparse_checkout_set(&self, repository: &Path, patterns: &[String]) -> GitResult<()> {
        if patterns.is_empty() {
            return Err(GitError::new(
                GitErrorKind::Other,
                "At least one sparse path is required.",
            ));
        }
        let mut args = vec![
            OsString::from("sparse-checkout"),
            OsString::from("set"),
            OsString::from("--"),
        ];
        args.extend(patterns.iter().map(OsString::from));
        self.runner
            .run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    pub fn sparse_checkout_disable(&self, repository: &Path) -> GitResult<()> {
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["sparse-checkout", "disable"]),
        )?;
        Ok(())
    }
}
