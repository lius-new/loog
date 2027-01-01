//! Moving between commits, trying a merge before making it, and what an
//! operation needs to be taken back.

use super::*;
use crate::features::git::types::{HeadPosition, RebaseAction, RebaseStep, ResetMode};

impl CliGitBackend {
    fn git_write(&self, repository: &Path, args: &[&str]) -> GitResult<()> {
        self.runner.run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    fn git_read(&self, repository: &Path, args: &[&str]) -> GitResult<String> {
        let output = self.runner.run(GitCommand::new().cwd(repository).args(args).read_only())?;
        Ok(output.stdout_text()?.trim().to_owned())
    }

    /// The commit `revision` names.
    pub fn commit_of(&self, repository: &Path, revision: &str) -> GitResult<String> {
        validate_ref(revision)?;
        self.git_read(repository, &["rev-parse", "--verify", "--end-of-options", &format!("{revision}^{{commit}}")])
    }

    /// The object a ref points at, which for an annotated tag is the tag.
    pub fn object_of(&self, repository: &Path, name: &str) -> GitResult<String> {
        validate_ref(name)?;
        self.git_read(repository, &["rev-parse", "--verify", "--end-of-options", name])
    }

    pub fn head_position(&self, repository: &Path) -> GitResult<HeadPosition> {
        let branch = self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["symbolic-ref", "-q", "--short", "HEAD"])
                .read_only()
                .accept_exit_code(1),
        )?;
        let branch = Some(branch.stdout_text()?.trim().to_owned()).filter(|name| !name.is_empty());
        Ok(HeadPosition { branch, commit: self.commit_of(repository, "HEAD")? })
    }

    /// A commit holding the uncommitted edits to tracked files, made without
    /// touching them. `None` when there are none.
    pub fn stash_snapshot(&self, repository: &Path) -> GitResult<Option<String>> {
        let made = self.git_read(repository, &["stash", "create"])?;
        Ok(Some(made).filter(|oid| !oid.is_empty()))
    }

    /// Puts the edits of a stash commit back, staged as they were.
    pub fn apply_snapshot(&self, repository: &Path, oid: &str) -> GitResult<()> {
        validate_ref(oid)?;
        self.git_write(repository, &["stash", "apply", "--index", "-q", oid])
    }

    /// Lists a stash again that was dropped.
    pub fn stash_store(&self, repository: &Path, oid: &str, message: &str) -> GitResult<()> {
        validate_ref(oid)?;
        self.git_write(repository, &["stash", "store", "-m", message, oid])
    }

    pub fn reset(&self, repository: &Path, revision: &str, mode: ResetMode) -> GitResult<()> {
        validate_ref(revision)?;
        self.git_write(repository, &["reset", mode.flag(), revision, "--"])
    }

    /// Checks out a commit with no branch.
    pub fn detach(&self, repository: &Path, revision: &str) -> GitResult<()> {
        validate_ref(revision)?;
        self.git_write(repository, &["switch", "--detach", revision])
    }

    pub fn branch_at(&self, repository: &Path, name: &str, commit: &str) -> GitResult<()> {
        validate_ref(name)?;
        validate_ref(commit)?;
        self.git_write(repository, &["branch", "--", name, commit])
    }

    pub fn point_tag_at(&self, repository: &Path, name: &str, object: &str) -> GitResult<()> {
        self.validate_tag_name(repository, name)?;
        validate_ref(object)?;
        self.git_write(repository, &["update-ref", &format!("refs/tags/{name}"), object])
    }

    /// Merges with the options asked for. With `autostash`, uncommitted edits
    /// are set aside first and put back afterwards.
    pub fn merge_with(
        &self,
        repository: &Path,
        revision: &str,
        no_ff: bool,
        squash: bool,
        autostash: bool,
    ) -> GitResult<()> {
        validate_ref(revision)?;
        let mut args = vec!["merge", "--no-edit"];
        args.extend(no_ff.then_some("--no-ff"));
        args.extend(squash.then_some("--squash"));
        args.extend(autostash.then_some("--autostash"));
        args.extend(["--", revision]);
        self.git_write(repository, &args)
    }

    pub fn rebase_onto(&self, repository: &Path, revision: &str, autostash: bool) -> GitResult<()> {
        validate_ref(revision)?;
        let mut args = vec!["rebase"];
        args.extend(autostash.then_some("--autostash"));
        args.extend(["--", revision]);
        self.git_write(repository, &args)
    }

    /// The files a merge of `theirs` into `ours` would leave in conflict,
    /// found without touching the repository. `base` is given when the merge
    /// is not from where the two parted, as a cherry-pick's is not. `None`
    /// when this Git cannot try it.
    pub fn trial_merge(
        &self,
        repository: &Path,
        base: Option<&str>,
        ours: &str,
        theirs: &str,
    ) -> GitResult<Option<Vec<PathBuf>>> {
        validate_ref(ours)?;
        validate_ref(theirs)?;
        let mut args = vec!["merge-tree".to_owned(), "--write-tree".into(), "--name-only".into(), "--no-messages".into()];
        if let Some(base) = base {
            validate_ref(base)?;
            args.push(format!("--merge-base={base}"));
        }
        args.extend([ours.to_owned(), theirs.to_owned()]);
        let output = self.runner.run(GitCommand::new().cwd(repository).args(args).read_only().accept_exit_code(1));
        let Ok(output) = output else { return Ok(None) };
        // The tree it made, then one line for each file in conflict.
        let text = output.stdout_text()?;
        Ok(Some(text.lines().skip(1).take_while(|line| !line.is_empty()).map(PathBuf::from).collect()))
    }

    /// Stashes these paths alone, new files among them.
    pub fn stash_paths(&self, repository: &Path, message: Option<&str>, paths: &[PathBuf]) -> GitResult<()> {
        let mut args = vec![OsString::from("stash"), "push".into(), "--include-untracked".into()];
        if let Some(message) = message {
            args.extend(["--message".into(), message.into()]);
        }
        args.push("--".into());
        args.extend(paths.iter().map(|path| path.as_os_str().to_owned()));
        self.runner.run(GitCommand::new().cwd(repository).args(args))?;
        Ok(())
    }

    /// The commit under `from` and the commits from `from` to `HEAD` with
    /// their messages, oldest first. Refuses a run that holds a merge.
    pub fn straight_run(&self, repository: &Path, from: &str) -> GitResult<(Option<String>, Vec<(String, String)>)> {
        let refuse = |why: &str| GitError::new(GitErrorKind::Unsupported, why);
        let from = self.commit_of(repository, from)?;
        if !self.is_ancestor(repository, &from, "HEAD") {
            return Err(refuse("This commit is not part of the branch checked out."));
        }
        let command = GitCommand::new()
            .cwd(repository)
            .args(["log", "--first-parent", "--format=%H%x00%P%x00%B%x00", "HEAD"])
            .read_only();
        let output = self.runner.run(command)?.stdout_text()?;
        let mut fields = output.split('\0');
        let mut run = Vec::new();
        while let (Some(oid), Some(parents), Some(message)) = (fields.next(), fields.next(), fields.next()) {
            let oid = oid.trim().to_owned();
            let mut parents = parents.split_whitespace();
            let base = parents.next().map(str::to_owned);
            if parents.next().is_some() {
                return Err(refuse("The commits since this one hold a merge, which cannot be rebased here."));
            }
            let reached = oid == from;
            run.push((oid, message.trim_end().to_owned()));
            if reached {
                run.reverse();
                return Ok((base, run));
            }
        }
        Err(refuse("This commit is not on the branch's own line of history."))
    }

    /// `git rebase -i` onto `base` (the root when `None`), carrying out
    /// `steps`. Uncommitted changes are set aside and brought back.
    pub fn rebase_interactive(&self, repository: &Path, base: Option<&str>, steps: &[RebaseStep]) -> GitResult<()> {
        if super::super::remote::locate(repository).is_some() {
            return Err(GitError::new(
                GitErrorKind::Unsupported,
                "Interactive rebase is not available in this environment.",
            ));
        }
        let failed = |error: std::io::Error| GitError::new(GitErrorKind::Io, error.to_string());
        // In the Git directory, and kept: a rebase stopped by a conflict reads
        // the messages when it goes on.
        let folder = self.private_index(repository)?.with_file_name("loog-rebase");
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).map_err(failed)?;
        // Git hands these to its shell, which takes forward slashes.
        let quoted = |path: &Path| format!("'{}'", path.display().to_string().replace('\\', "/").replace('\'', "'\\''"));
        let mut todo = String::new();
        for (at, step) in steps.iter().enumerate() {
            let verb = match step.action {
                RebaseAction::Pick | RebaseAction::Reword => "pick",
                RebaseAction::Squash => "squash",
                RebaseAction::Fixup => "fixup",
                RebaseAction::Drop => "drop",
            };
            todo.push_str(&format!("{verb} {}\n", step.oid));
            if step.action == RebaseAction::Reword {
                let message = folder.join(format!("message-{at}"));
                std::fs::write(&message, &step.message).map_err(failed)?;
                todo.push_str(&format!("exec git commit --amend --allow-empty --file={}\n", quoted(&message)));
            }
        }
        let list = folder.join("todo");
        std::fs::write(&list, todo).map_err(failed)?;
        let mut args = vec!["rebase", "--interactive", "--autostash", "--no-autosquash"];
        args.push(base.unwrap_or("--root"));
        let command = GitCommand::new()
            .cwd(repository)
            .args(args)
            .env("GIT_SEQUENCE_EDITOR", format!("cp {}", quoted(&list)));
        self.runner.run(command)?;
        Ok(())
    }

    /// Whether `commit` is already part of `of`.
    pub fn is_ancestor(&self, repository: &Path, commit: &str, of: &str) -> bool {
        let args = ["merge-base", "--is-ancestor", commit, of];
        let output = self.runner.run(GitCommand::new().cwd(repository).args(args).read_only().accept_exit_code(1));
        output.is_ok_and(|output| output.code == Some(0))
    }

    /// Pulls with the uncommitted edits set aside, and puts them back.
    pub fn pull_aside(&self, repository: &Path) -> GitResult<()> {
        self.runner.run(
            GitCommand::new()
                .cwd(repository)
                .args(["pull", "--progress", "--autostash"])
                .allow_prompt()
                .timeout(std::time::Duration::from_secs(60 * 30)),
        )?;
        Ok(())
    }

    /// The commits of `range`, newest first, as abbreviated hash and subject.
    pub fn commits_in(&self, repository: &Path, range: &str) -> GitResult<Vec<(String, String)>> {
        validate_ref(range)?;
        let text = self.git_read(repository, &["log", "--format=%h%x09%s", "--end-of-options", range, "--"])?;
        Ok(text
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .map(|(hash, subject)| (hash.to_owned(), subject.to_owned()))
            .collect())
    }
}
