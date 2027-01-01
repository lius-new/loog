use super::*;
use crate::infrastructure::git::runtime::GitRuntimeManager;

fn temporary_repository_root() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    loop {
        let root = std::env::temp_dir().join(format!(
            "loog-git-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // Exclusive creation also handles directories left by an older process
        // that happened to have the same PID. Wall-clock resolution is irrelevant.
        match std::fs::create_dir(&root) {
            Ok(()) => return root,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("create Git fixture directory {}: {error}", root.display()),
        }
    }
}

pub(crate) fn repository() -> Option<(PathBuf, CliGitBackend)> {
    let runtime = GitRuntimeManager::default().resolve().ok()?;
    Some(repository_with_runtime(runtime))
}

pub(crate) fn required_repository() -> (PathBuf, CliGitBackend) {
    let runtime = GitRuntimeManager::default()
        .resolve()
        .expect("resolve Git runtime for required repository fixture");
    repository_with_runtime(runtime)
}

fn repository_with_runtime(runtime: GitRuntime) -> (PathBuf, CliGitBackend) {
    let root = temporary_repository_root();
    let backend = CliGitBackend::new(runtime);
    // These synthetic fixtures assert exact LF bytes after checkout.
    // Pin their local policy independently of system/user defaults.
    let commands: &[&[&str]] = &[
        &["init", "-b", "main"],
        &["config", "--local", "core.autocrlf", "false"],
        &["config", "--local", "core.eol", "lf"],
        &["config", "--local", "user.name", "Loog Test"],
        &["config", "--local", "user.email", "loog@example.invalid"],
    ];
    for args in commands {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(args.iter().copied()))
            .unwrap_or_else(|error| {
                panic!(
                    "Git fixture setup failed: executable={} cwd={} args={args:?}; {error:?}",
                    backend.runner().git_runtime().executable.display(),
                    root.display()
                )
            });
    }
    (root, backend)
}

#[test]
fn temporary_repository_directories_are_exclusive_under_parallel_creation() {
    let threads: Vec<_> = (0..32)
        .map(|_| std::thread::spawn(temporary_repository_root))
        .collect();
    let roots: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let unique: std::collections::HashSet<_> = roots.iter().collect();
    assert_eq!(unique.len(), roots.len());
    for root in roots {
        assert!(root.is_dir());
        std::fs::remove_dir(root).unwrap();
    }
}

#[test]
fn real_repository_status_stage_commit_history_diff_and_blame() {
    let Some((root, backend)) = repository() else {
        return;
    };
    std::fs::write(root.join("tracked.txt"), "one\n").unwrap();
    backend
        .stage(&root, &[PathBuf::from("tracked.txt")])
        .unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    std::fs::write(root.join("tracked.txt"), "one\ntwo\n").unwrap();
    std::fs::write(root.join("untracked.txt"), "new\n").unwrap();
    std::fs::write(root.join(".gitignore"), "build/\n").unwrap();
    std::fs::create_dir_all(root.join("build/out")).unwrap();
    std::fs::write(root.join("build/out/app"), "bin\n").unwrap();
    std::fs::create_dir_all(root.join("drafts/nested")).unwrap();
    std::fs::write(root.join("drafts/nested/page.html"), "draft\n").unwrap();

    let discovered = backend.discover(std::slice::from_ref(&root)).unwrap();
    let status = backend.status(&discovered[0], RepositoryId(1), 7).unwrap();
    assert_eq!(status.head, HeadState::Branch("main".into()));
    assert_eq!(
        status.files[&PathBuf::from("tracked.txt")].worktree,
        ChangeKind::Modified
    );
    assert_eq!(
        status.files[&PathBuf::from("untracked.txt")].worktree,
        ChangeKind::Untracked
    );
    assert_eq!(
        status.files[&PathBuf::from("drafts/nested/page.html")].worktree,
        ChangeKind::Untracked
    );
    assert!(!status.files.contains_key(&PathBuf::from("drafts")));
    assert!(status.ignored.contains(&PathBuf::from("build")));
    assert!(!status.files.contains_key(&PathBuf::from("build")));
    assert!(
        backend
            .diff(&root, DiffTarget::IndexToWorktree, &[])
            .unwrap()
            .contains("+two")
    );
    for args in [
        &["branch", "feature/ui"][..],
        &["tag", "v1.0"][..],
        &["update-ref", "refs/remotes/upstream/main", "HEAD"][..],
    ] {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(args.iter().copied()))
            .unwrap();
    }
    let history = backend.history(&root, None, None, 0, 20).unwrap();
    assert_eq!(history[0].subject, "initial");
    for reference in [
        "HEAD -> refs/heads/main",
        "refs/heads/feature/ui",
        "refs/remotes/upstream/main",
        "tag: refs/tags/v1.0",
    ] {
        assert!(
            history[0]
                .decorations
                .iter()
                .any(|value| value == reference)
        );
    }
    assert!(
        backend
            .branches(&root)
            .unwrap()
            .iter()
            .any(|branch| branch.current && branch.name == "main")
    );
    assert_eq!(
        backend.blame(&root, Path::new("tracked.txt")).unwrap()[0].author,
        "Loog Test"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn git_reports_the_conflicts_and_leftover_markers_of_every_unmerged_file() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let git = |args: &[&str]| {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(args))
    };
    let commit = |name: &str, contents: &str, message: &str| {
        std::fs::write(root.join(name), contents).unwrap();
        backend.stage(&root, &[PathBuf::from(name)]).unwrap();
        backend.commit(&root, message, false, false).unwrap();
    };
    commit("a.txt", "a\n", "base a");
    commit("b.txt", "b\n", "base b");
    backend.create_branch(&root, "topic", None).unwrap();
    commit("a.txt", "topic\n", "topic a");
    commit("b.txt", "topic\n", "topic b");
    backend.switch(&root, "main").unwrap();
    commit("a.txt", "main\n", "main a");
    commit("b.txt", "main\n", "main b");
    backend.switch(&root, "topic").unwrap();
    assert!(git(&["rebase", "main"]).is_err());

    let both = [PathBuf::from("a.txt"), PathBuf::from("b.txt")];
    let regions = backend.conflict_regions(&root, &both).unwrap();
    assert_eq!(regions.len(), 1, "only a.txt is unmerged: {regions:?}");
    assert_eq!(regions[&PathBuf::from("a.txt")].len(), 1);
    let left = backend
        .leftover_conflict_markers(&root, &[PathBuf::from("a.txt")])
        .unwrap();
    assert_eq!(left[&PathBuf::from("a.txt")], 3);

    // Taking one side by hand removes the markers; Git still lists the
    // file as unmerged until it is staged.
    std::fs::write(root.join("a.txt"), "main\n").unwrap();
    assert!(
        backend
            .leftover_conflict_markers(&root, &[PathBuf::from("a.txt")])
            .unwrap()
            .is_empty()
    );
    assert!(backend.conflict_regions(&root, &both).unwrap().is_empty());
}

#[test]
fn real_conflict_regions_come_from_git_and_end_with_the_markers_it_wrote() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let git = |args: &[&str]| {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(args))
    };
    let commit = |contents: &str, message: &str| {
        std::fs::write(root.join("f.txt"), contents).unwrap();
        backend.stage(&root, &[PathBuf::from("f.txt")]).unwrap();
        backend.commit(&root, message, false, false).unwrap();
    };
    let regions = || {
        let diff = backend
            .zero_context_diff(&root, DiffTarget::IndexToWorktree, Path::new("f.txt"))
            .unwrap();
        crate::features::git::conflict::parse_regions(&diff)
    };
    commit(
        "1
a
2
b
3
",
        "base",
    );
    backend.create_branch(&root, "topic", None).unwrap();
    commit(
        "1
X
2
X2
3
",
        "topic",
    );
    backend.switch(&root, "main").unwrap();
    commit(
        "1
Y
2
Y2
3
",
        "main",
    );
    backend.switch(&root, "topic").unwrap();
    assert!(git(&["rebase", "main"]).is_err());

    let text = std::fs::read_to_string(root.join("f.txt")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let found = regions();
    assert_eq!(found.len(), 1, "{text}");
    let region = &found[0];
    assert!(lines[region.start - 1].starts_with("<<<<<<<"), "{text}");
    assert!(lines[region.separator - 1].starts_with("======="), "{text}");
    assert!(lines[region.end - 1].starts_with(">>>>>>>"), "{text}");
    assert_eq!(lines[region.current.start - 1], "Y");
    assert_eq!(lines[region.incoming.start - 1], "X");

    // Deleting the markers does not resolve it for Git, but nothing is
    // left to show as a conflict.
    std::fs::write(
        root.join("f.txt"),
        "1
Y
2
X2
3
",
    )
    .unwrap();
    assert!(regions().is_empty());
}

#[test]
fn real_repository_resolves_conflicts_and_continues_a_rebase() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let git = |args: &[&str]| {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(args))
    };
    let commit = |name: &str, contents: &str, message: &str| {
        std::fs::write(root.join(name), contents).unwrap();
        backend.stage(&root, &[PathBuf::from(name)]).unwrap();
        backend.commit(&root, message, false, false).unwrap();
    };
    let scan = |backend: &CliGitBackend| {
        let discovered = backend.discover(std::slice::from_ref(&root)).unwrap();
        backend.status(&discovered[0], RepositoryId(1), 1).unwrap()
    };
    commit("a.txt", "base\n", "base");
    commit("b.txt", "base\n", "base b");
    backend.create_branch(&root, "topic", None).unwrap();
    commit("a.txt", "topic\n", "topic a");
    commit("b.txt", "topic\n", "topic b");
    backend.switch(&root, "main").unwrap();
    commit("a.txt", "main\n", "main a");
    commit("b.txt", "main\n", "main b");
    backend.switch(&root, "topic").unwrap();

    // Both topic commits conflict; the rebase stops on the first.
    assert!(git(&["rebase", "main"]).is_err());
    let status = scan(&backend);
    assert_eq!(status.repository_state, RepositoryState::RebaseInProgress);
    assert_eq!(status.operation_step, Some((1, 2)));
    assert!(status.files[&PathBuf::from("a.txt")].conflict.is_some());

    // "Ours" is the branch being rebased onto.
    backend
        .resolve_conflict(&root, Path::new("a.txt"), ConflictSide::Ours)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "main\n"
    );
    // Continuing must not wait for an editor.
    assert!(
        backend
            .continue_operation(&root, RepositoryState::RebaseInProgress)
            .is_err()
    );
    assert_eq!(scan(&backend).operation_step, Some((2, 2)));
    backend
        .resolve_conflict(&root, Path::new("b.txt"), ConflictSide::Theirs)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("b.txt")).unwrap(),
        "topic\n"
    );
    backend
        .continue_operation(&root, RepositoryState::RebaseInProgress)
        .unwrap();
    let status = scan(&backend);
    assert_eq!(status.repository_state, RepositoryState::Normal);
    assert_eq!(status.operation_step, None);

    // The stash reflog read during scans matches `git stash list`.
    std::fs::write(root.join("a.txt"), "first\n").unwrap();
    backend
        .stash_push(&root, Some("first"), false, false)
        .unwrap();
    std::fs::write(root.join("a.txt"), "second\n").unwrap();
    backend
        .stash_push(&root, Some("second"), false, false)
        .unwrap();
    let scanned = scan(&backend).stashes;
    assert_eq!(*scanned, backend.stash_list(&root).unwrap());
    assert_eq!(scanned[0].message, "On topic: second");
    backend.stash_apply(&root, 1, true).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "first\n"
    );
    assert_eq!(scan(&backend).stashes.len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_stash_that_conflicts_is_reported_as_a_conflict_and_kept() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let git = |args: &[&str]| {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(args))
            .unwrap();
    };
    std::fs::write(root.join("a.txt"), "base\n").unwrap();
    git(&["add", "a.txt"]);
    git(&["commit", "-m", "base"]);
    std::fs::write(root.join("a.txt"), "stashed\n").unwrap();
    backend.stash_push(&root, None, false, false).unwrap();
    std::fs::write(root.join("a.txt"), "committed\n").unwrap();
    git(&["commit", "-am", "other"]);

    let error = backend.stash_apply(&root, 0, true).unwrap_err();

    // Git prints the conflict on stdout and only "Index was not unstashed." on stderr.
    assert_eq!(error.kind, GitErrorKind::Conflict);
    assert!(error.message.contains("1 file"), "{}", error.message);
    assert!(!error.user_message().contains("Index was not unstashed"));
    assert_eq!(backend.stash_list(&root).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn tag_snapshots_include_lightweight_annotated_and_packed_refs_outside_head() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let git = |args: &[&str]| {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(args))
            .unwrap()
            .stdout_text()
            .unwrap()
    };
    git(&["commit", "--allow-empty", "-m", "initial"]);
    let initial = git(&["rev-parse", "HEAD"]).trim().to_owned();
    git(&["config", "tag.gpgSign", "true"]);
    backend.create_tag(&root, "v1.0", Some(&initial)).unwrap();
    git(&["config", "tag.gpgSign", "false"]);
    assert!(backend.create_tag(&root, "v1.0", Some(&initial)).is_err());
    for invalid in [
        "",
        "-oops",
        "bad name",
        "releases/.hidden",
        "releases/old.lock/x",
    ] {
        assert!(backend.create_tag(&root, invalid, Some(&initial)).is_err());
    }
    git(&["branch", "v1.0"]);
    git(&["tag", "-a", "releases/v2.0", "-m", "Release two"]);
    git(&["switch", "--orphan", "other"]);
    git(&["commit", "--allow-empty", "-m", "other root"]);
    git(&["tag", "other-root"]);
    let other = git(&["rev-parse", "HEAD"]).trim().to_owned();
    git(&["switch", "main"]);
    // A tag can also point at a tree; it must be listed without a commit action.
    git(&["tag", "tree", "HEAD^{tree}"]);
    git(&["pack-refs", "--all"]);
    let discovered = backend.discover(std::slice::from_ref(&root)).unwrap();
    let scan = || backend.status(&discovered[0], RepositoryId(1), 1).unwrap();
    let before = scan();
    for (name, commit) in [
        ("v1.0", Some(&initial)),
        ("releases/v2.0", Some(&initial)),
        ("other-root", Some(&other)),
        ("tree", None),
    ] {
        let tag = before.tags.iter().find(|tag| tag.name == name).unwrap();
        assert_eq!(tag.commit.as_ref(), commit);
    }
    assert_eq!(before.tags.len(), 4);
    let lightweight = backend.tag_details(&root, "v1.0").unwrap();
    assert_eq!(lightweight.target, initial);
    assert!(lightweight.annotation.is_none());
    assert_eq!(lightweight.commit.unwrap().message, "initial");
    let annotated = backend.tag_details(&root, "releases/v2.0").unwrap();
    assert_eq!(annotated.target, initial);
    let annotation = annotated.annotation.unwrap();
    assert_eq!(annotation.tagger, "Loog Test");
    assert!(!annotation.date.is_empty());
    assert_eq!(annotation.message, "Release two");
    assert_eq!(
        backend
            .tag_details(&root, "other-root")
            .unwrap()
            .commit
            .unwrap()
            .message,
        "other root"
    );
    let tree = backend.tag_details(&root, "tree").unwrap();
    assert_eq!(tree.target_kind, "tree");
    assert!(tree.commit.is_none());
    assert!(
        backend.tag_details(&root, "releases").is_err(),
        "A tag prefix must not display another tag's metadata"
    );
    backend.delete_tag(&root, "v1.0").unwrap();
    assert!(backend.tag_details(&root, "v1.0").is_err());
    assert!(backend.delete_tag(&root, "missing").is_err());
    assert_eq!(git(&["rev-parse", "refs/heads/v1.0"]).trim(), initial);
    let after = scan();
    assert_eq!(after.tags.len(), 3);
    assert!(
        !before.same_state(&after),
        "Tag changes must refresh the drawer even with unchanged HEAD"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn pushing_a_tag_sends_only_that_ref_and_preserves_remote_conflicts() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let git = |args: &[&str]| {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(args))
            .unwrap()
            .stdout_text()
            .unwrap()
    };
    let remote = root.join("remote.git");
    git(&["init", "--bare", remote.to_str().unwrap()]);
    backend
        .add_remote(&root, "origin", remote.to_str().unwrap())
        .unwrap();
    git(&["commit", "--allow-empty", "-m", "initial"]);
    let initial = git(&["rev-parse", "HEAD"]).trim().to_owned();
    backend
        .create_tag(&root, "releases/v1", Some(&initial))
        .unwrap();
    git(&[
        "tag",
        "-a",
        "--no-sign",
        "-m",
        "Other release",
        "other/annotation",
    ]);
    git(&["branch", "releases/v1"]);
    git(&["config", "push.followTags", "true"]);
    git(&["config", "remote.origin.mirror", "true"]);
    git(&["config", "remote.origin.push", "+refs/heads/*:refs/heads/*"]);
    let remote_git = |args: &[&str]| {
        backend
            .runner()
            .run(GitCommand::new().cwd(&remote).args(args))
            .unwrap()
            .stdout_text()
            .unwrap()
    };
    backend.push_tag(&root, "origin", "releases/v1").unwrap();
    assert_eq!(
        remote_git(&["for-each-ref", "--format=%(refname)"])
            .lines()
            .collect::<Vec<_>>(),
        ["refs/tags/releases/v1"]
    );
    assert_eq!(
        remote_git(&["rev-parse", "refs/tags/releases/v1"]).trim(),
        initial
    );
    git(&["commit", "--allow-empty", "-m", "next"]);
    git(&["tag", "--force", "--no-sign", "releases/v1", "HEAD"]);
    assert!(backend.push_tag(&root, "origin", "releases/v1").is_err());
    assert_eq!(
        remote_git(&["rev-parse", "refs/tags/releases/v1"]).trim(),
        initial
    );
    backend
        .push_tag(&root, "origin", "other/annotation")
        .unwrap();
    assert_eq!(
        remote_git(&["rev-parse", "refs/tags/other/annotation"]),
        git(&["rev-parse", "refs/tags/other/annotation"])
    );
    assert_eq!(
        remote_git(&["cat-file", "-t", "refs/tags/other/annotation"]).trim(),
        "tag"
    );
    assert!(remote_git(&["for-each-ref", "refs/heads"]).is_empty());
    assert!(backend.push_tag(&root, "missing", "releases/v1").is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn history_pages_keep_their_snapshot_when_new_commits_arrive() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let commit = |index| {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args([
                "commit",
                "--allow-empty",
                "-m",
                &format!("Commit {index}"),
            ]))
            .unwrap();
    };
    for index in 0..56 {
        commit(index);
    }
    let head = backend.history(&root, None, None, 0, 1).unwrap()[0]
        .oid
        .clone();
    let mut first = backend.history(&root, Some(&head), None, 0, 51).unwrap();
    assert_eq!(first.len(), 51);
    first.truncate(50);
    commit(56);
    let second = backend.history(&root, Some(&head), None, 50, 51).unwrap();
    assert_eq!(second.len(), 6);
    first.extend(second);
    let expected = backend.history(&root, Some(&head), None, 0, 500).unwrap();
    // Ref badges follow live refs; the commit order stays anchored to head.
    assert_eq!(
        first.iter().map(|commit| &commit.oid).collect::<Vec<_>>(),
        expected
            .iter()
            .map(|commit| &commit.oid)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        first
            .iter()
            .map(|commit| &commit.oid)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        56
    );
    assert!(first.iter().all(|commit| commit.subject != "Commit 56"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn real_repository_amends_without_a_message_and_undoes_commits() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let subjects = |backend: &CliGitBackend| {
        backend
            .history(&root, None, None, 0, 10)
            .unwrap()
            .into_iter()
            .map(|commit| commit.subject)
            .collect::<Vec<_>>()
    };
    std::fs::write(root.join("a.txt"), "a\n").unwrap();
    backend.stage(&root, &[PathBuf::from("a.txt")]).unwrap();
    backend.commit(&root, "first", false, false).unwrap();
    std::fs::write(root.join("b.txt"), "b\n").unwrap();
    backend.stage(&root, &[PathBuf::from("b.txt")]).unwrap();
    backend
        .commit(&root, "second\n\nwith a body", false, false)
        .unwrap();

    // An empty amend message keeps the commit's own.
    std::fs::write(root.join("c.txt"), "c\n").unwrap();
    backend.stage(&root, &[PathBuf::from("c.txt")]).unwrap();
    backend.commit(&root, "", true, false).unwrap();
    assert_eq!(subjects(&backend), ["second", "first"]);

    // Undo returns the full message and keeps the changes staged.
    assert_eq!(backend.undo_commit(&root).unwrap(), "second\n\nwith a body");
    assert_eq!(subjects(&backend), ["first"]);
    let discovered = backend.discover(std::slice::from_ref(&root)).unwrap();
    let status = backend.status(&discovered[0], RepositoryId(1), 1).unwrap();
    assert_eq!(
        status.files[&PathBuf::from("b.txt")].index,
        ChangeKind::Added
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn real_repository_creates_switches_and_tracks_branches() {
    let Some((root, backend)) = repository() else {
        return;
    };
    std::fs::write(root.join("tracked.txt"), "one\n").unwrap();
    backend
        .stage(&root, &[PathBuf::from("tracked.txt")])
        .unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    // A remote-tracking ref without a reachable remote.
    backend
        .add_remote(&root, "origin", "https://example.invalid/loog.git")
        .unwrap();
    backend
        .runner()
        .run(GitCommand::new().cwd(&root).args([
            "update-ref",
            "refs/remotes/origin/feature/remote",
            "HEAD",
        ]))
        .unwrap();
    let current = |backend: &CliGitBackend| {
        backend
            .branches(&root)
            .unwrap()
            .into_iter()
            .find(|branch| branch.current)
            .map(|branch| branch.name)
    };

    backend.create_branch(&root, "topic", None).unwrap();
    assert_eq!(current(&backend).as_deref(), Some("topic"));
    backend.switch(&root, "main").unwrap();
    assert_eq!(current(&backend).as_deref(), Some("main"));
    backend
        .switch_tracking(&root, "origin/feature/remote")
        .unwrap();
    let branches = backend.branches(&root).unwrap();
    let tracking = branches
        .iter()
        .find(|branch| branch.current)
        .expect("a branch is checked out");
    assert_eq!(tracking.name, "feature/remote");
    assert_eq!(tracking.upstream.as_deref(), Some("origin/feature/remote"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn groups_conflict_index_stages_by_path() {
    let parsed = parse_conflict_stages(
        b"100644 aaaa 1\tfile.txt\x00100644 bbbb 2\tfile.txt\x00100644 cccc 3\tfile.txt\0",
    )
    .unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].base.as_deref(), Some("aaaa"));
    assert_eq!(parsed[0].ours.as_deref(), Some("bbbb"));
    assert_eq!(parsed[0].theirs.as_deref(), Some("cccc"));
}

#[test]
fn repository_changes_keep_both_sides_and_refresh_new_and_removed_files() {
    use crate::features::git::diff_document::DiffDocument;
    use crate::infrastructure::git::GitService;
    let Some((root, backend)) = repository() else {
        return;
    };
    std::fs::write(root.join("both.txt"), "original\n").unwrap();
    std::fs::write(root.join("binary.dat"), [0, 1, 2]).unwrap();
    std::fs::write(root.join("old.txt"), "rename only\n").unwrap();
    backend
        .stage(
            &root,
            &["both.txt".into(), "binary.dat".into(), "old.txt".into()],
        )
        .unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    std::fs::write(root.join("both.txt"), "staged\n").unwrap();
    backend.stage(&root, &["both.txt".into()]).unwrap();
    std::fs::write(root.join("both.txt"), "working\n").unwrap();
    std::fs::write(root.join("binary.dat"), [0, 3, 4]).unwrap();
    std::fs::rename(root.join("old.txt"), root.join("renamed.txt")).unwrap();
    backend
        .stage(&root, &["old.txt".into(), "renamed.txt".into()])
        .unwrap();
    std::fs::create_dir_all(root.join("drafts")).unwrap();
    std::fs::write(root.join("drafts/中文.txt"), "draft\n").unwrap();
    std::fs::write(root.join("untracked.bin"), [0, 9, 8]).unwrap();
    let service = GitService::new(backend);
    let snapshot = service.refresh(std::slice::from_ref(&root), None).unwrap();
    let repository = snapshot.active().unwrap();
    let request = DiffRequest {
        repository_root: repository.worktree_root.clone(),
        path: PathBuf::new(),
        target: DiffTarget::Changes,
    };
    let document = DiffDocument::from_content(
        request.clone(),
        service.refresh_diff(&request, &snapshot).unwrap(),
    );
    let sections = document.sections.as_ref().unwrap();
    assert!(
        sections
            .windows(2)
            .all(|pair| pair[0].group <= pair[1].group)
    );
    let file = |path: &str, group| {
        sections
            .iter()
            .find(|section| section.document.path == Path::new(path) && section.group == group)
            .unwrap()
    };
    // Every tracked change shows once, against HEAD.
    assert!(
        file("both.txt", ChangeGroup::Unstaged)
            .document
            .rows
            .iter()
            .any(|row| &*row.text == "working")
    );
    assert_eq!(
        file("drafts/中文.txt", ChangeGroup::Untracked)
            .document
            .additions(),
        1
    );
    assert!(file("binary.dat", ChangeGroup::Unstaged).document.binary);
    assert!(
        file("untracked.bin", ChangeGroup::Untracked)
            .document
            .binary
    );
    assert!(file("renamed.txt", ChangeGroup::Unstaged).error.is_none());
    std::fs::remove_file(root.join("drafts/中文.txt")).unwrap();
    std::fs::write(root.join("later.txt"), "added later\n").unwrap();
    let next = service.refresh(std::slice::from_ref(&root), None).unwrap();
    let refreshed = DiffDocument::from_content(
        request.clone(),
        service.refresh_diff(&request, &next).unwrap(),
    );
    let sections = refreshed.sections.unwrap();
    assert!(
        sections
            .iter()
            .any(|section| section.document.path == Path::new("later.txt"))
    );
    assert!(
        !sections
            .iter()
            .any(|section| section.document.path == Path::new("drafts/中文.txt"))
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_selected_commit_takes_chosen_files_and_blocks_and_leaves_other_staging() {
    use crate::features::git::diff_document::ChangeBlock;
    let Some((root, backend)) = repository() else {
        return;
    };
    let text = |edit: &[(usize, &str)]| {
        let mut lines = (1..=20).map(|n| format!("line {n}")).collect::<Vec<_>>();
        for (line, value) in edit {
            lines[line - 1] = (*value).to_owned();
        }
        lines.join("\n") + "\n"
    };
    std::fs::write(root.join("a.txt"), text(&[])).unwrap();
    std::fs::write(root.join("b.txt"), "b\n").unwrap();
    backend
        .stage(&root, &["a.txt".into(), "b.txt".into()])
        .unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    std::fs::write(root.join("a.txt"), text(&[(2, "TWO"), (18, "EIGHTEEN")])).unwrap();
    std::fs::write(root.join("b.txt"), "b changed\n").unwrap();
    std::fs::write(root.join("c.txt"), "new\n").unwrap();
    // Staged outside the selection: it must stay staged.
    backend.stage(&root, &["b.txt".into()]).unwrap();
    let raw = backend
        .zero_context_diff(&root, DiffTarget::HeadToWorktree, Path::new("a.txt"))
        .unwrap();
    let diff = crate::features::git::diff::split_raw_diff(&raw).unwrap();
    assert_eq!(diff.hunks.len(), 2);
    let first = &diff.hunks[0];
    let block = ChangeBlock {
        old_start: first.old_start,
        old_lines: first.old_lines,
        new_start: first.new_start,
        new_lines: first.new_lines,
    };
    backend
        .commit_selection(
            &root,
            &["c.txt".into()],
            &[("a.txt".into(), vec![block])],
            "partial",
            false,
            false,
        )
        .unwrap();
    let show = |spec: &str| {
        backend
            .runner()
            .run(
                GitCommand::new()
                    .cwd(&root)
                    .args(["show", spec])
                    .read_only(),
            )
            .unwrap()
            .stdout_text()
            .unwrap()
    };
    assert_eq!(show("HEAD:a.txt"), text(&[(2, "TWO")]));
    assert_eq!(show("HEAD:c.txt"), "new\n");
    assert_eq!(show("HEAD:b.txt"), "b\n");
    let names = |args: &[&str]| {
        backend
            .runner()
            .run(
                GitCommand::new()
                    .cwd(&root)
                    .args(args.iter().copied())
                    .read_only(),
            )
            .unwrap()
            .stdout_text()
            .unwrap()
    };
    assert_eq!(names(&["diff", "--cached", "--name-only"]).trim(), "b.txt");
    assert_eq!(names(&["diff", "--name-only"]).trim(), "a.txt");
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        text(&[(2, "TWO"), (18, "EIGHTEEN")])
    );
    assert!(!root.join(".git").join("loog-commit-index").exists());
}

#[test]
fn a_commit_works_through_a_canonicalized_repository_root() {
    // Canonicalizing gives `\\?\C:\...` on Windows, which is what the app opens.
    let Some((root, backend)) = repository() else {
        return;
    };
    let root = std::fs::canonicalize(&root).unwrap();
    std::fs::write(root.join("a.txt"), "a\n").unwrap();
    std::fs::write(root.join("b.txt"), "b\n").unwrap();
    backend
        .stage(&root, &["a.txt".into(), "b.txt".into()])
        .unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    std::fs::write(root.join("a.txt"), "a changed\n").unwrap();
    std::fs::write(root.join("c.txt"), "new\n").unwrap();
    backend
        .commit_selection(&root, &["c.txt".into()], &[], "selected", false, false)
        .unwrap();
    let shown = backend
        .runner()
        .run(
            GitCommand::new()
                .cwd(&root)
                .args(["show", "--name-only", "--format=%s", "HEAD"])
                .read_only(),
        )
        .unwrap()
        .stdout_text()
        .unwrap();
    let lines: Vec<_> = shown.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines, ["selected", "c.txt"]);
}

#[test]
fn commit_changes_list_every_file_of_the_commit() {
    use crate::features::git::diff_document::DiffDocument;
    use crate::infrastructure::git::GitService;
    let Some((root, backend)) = repository() else {
        return;
    };
    std::fs::write(root.join("kept.txt"), "one\n").unwrap();
    std::fs::write(root.join("gone.txt"), "bye\n").unwrap();
    std::fs::write(root.join("old.txt"), "rename only\n").unwrap();
    backend
        .stage(
            &root,
            &["kept.txt".into(), "gone.txt".into(), "old.txt".into()],
        )
        .unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    std::fs::write(root.join("kept.txt"), "two\n").unwrap();
    std::fs::remove_file(root.join("gone.txt")).unwrap();
    std::fs::rename(root.join("old.txt"), root.join("renamed.txt")).unwrap();
    std::fs::write(root.join("binary.dat"), [0, 1, 2]).unwrap();
    backend
        .stage(
            &root,
            &[
                "kept.txt".into(),
                "gone.txt".into(),
                "old.txt".into(),
                "renamed.txt".into(),
                "binary.dat".into(),
            ],
        )
        .unwrap();
    backend
        .commit(&root, "second\n\nwith a body", false, false)
        .unwrap();
    let head = backend.history(&root, None, None, 0, 1).unwrap()[0]
        .oid
        .clone();
    let details = backend.commit_details(&root, &head).unwrap();
    assert_eq!(details.message, "second\n\nwith a body");
    assert!(!details.author.is_empty() && !details.date.is_empty());
    assert_eq!(
        (details.files_changed, details.insertions, details.deletions),
        (4, 1, 2)
    );
    let service = GitService::new(backend);
    let content = service.commit_changes(&root, &head).unwrap();
    let document = DiffDocument::commit_changes(root.clone(), head.clone(), content);
    assert_eq!(document.target, DiffTarget::Commit);
    assert!(document.title().starts_with("Commit "));
    let sections = document.sections.as_ref().unwrap();
    let file = |path: &str| {
        sections
            .iter()
            .find(|section| section.document.path == Path::new(path))
            .unwrap()
    };
    assert_eq!(sections.len(), 4);
    assert!(
        sections
            .iter()
            .all(|section| section.group == ChangeGroup::Commit
                && section.error.is_none()
                && section.document.revision.as_deref() == Some(head.as_str())
                && section.document.blocks.is_empty())
    );
    assert!(
        file("kept.txt")
            .document
            .rows
            .iter()
            .any(|row| &*row.text == "two")
    );
    assert_eq!(file("gone.txt").document.deletions(), 1);
    assert!(file("binary.dat").document.binary);
    let preview = service
        .backend()
        .commit_file_diff(&root, &head, Path::new("kept.txt"))
        .unwrap();
    assert!(
        preview.files[0]
            .hunks
            .iter()
            .flat_map(|h| &h.lines)
            .any(|line| matches!(line, DiffLine::Addition(text) if text == "two"))
    );
    let binary = service
        .backend()
        .commit_file_diff(&root, &head, Path::new("binary.dat"))
        .unwrap();
    assert!(binary.files[0].binary);
    file("renamed.txt");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn polling_reloads_open_diffs_after_edits_stage_commit_and_deletion() {
    use crate::features::git::PollTarget;
    use crate::infrastructure::git::{GitService, PollControl};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let Some((root, backend)) = repository() else {
        return;
    };
    let tracked = PathBuf::from("tracked.txt");
    let untracked = PathBuf::from("new.txt");
    std::fs::write(root.join(&tracked), "one\n").unwrap();
    backend
        .stage(&root, std::slice::from_ref(&tracked))
        .unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    std::fs::write(root.join(&tracked), "one\ntwo\n").unwrap();
    std::fs::write(root.join(&untracked), "new\n").unwrap();
    let request = |path: &PathBuf, target| DiffRequest {
        repository_root: root.clone(),
        path: path.clone(),
        target,
    };
    let worktree = request(&tracked, DiffTarget::IndexToWorktree);
    let index = request(&tracked, DiffTarget::HeadToIndex);
    let added = request(&untracked, DiffTarget::IndexToWorktree);
    let control = PollControl::default();
    control.set_target(PollTarget {
        roots: vec![root.clone()],
        diffs: vec![worktree.clone(), index.clone(), added.clone()],
        open: Vec::new(),
    });
    let service = GitService::new(backend);
    let phase = AtomicUsize::new(0);
    let stopped = AtomicBool::new(false);
    let limit = std::time::Instant::now() + Duration::from_secs(60);
    let has_addition = |content: &GitResult<DiffContent>, text: &str| {
        let document = crate::features::git::diff_document::DiffDocument::from_content(
            worktree.clone(),
            content.as_ref().unwrap().clone(),
        );
        document.rows.iter().any(|row| {
            row.kind == crate::features::git::diff_document::DiffRowKind::Addition
                && row.text.as_ref() == text
        })
    };
    let empty = |content: &GitResult<DiffContent>| {
        content.as_ref().unwrap()
            == &DiffContent::Prepared(crate::features::git::diff_document::prepare(UnifiedDiff::<
                std::path::PathBuf,
            >::default(
            )))
    };
    let untracked_holds = |content: &GitResult<DiffContent>, text: &str| *content == Ok(DiffContent::Untracked(text.into()));
    // Each step waits for the scan that shows what the one before it did;
    // the watcher and the short interval may publish others in between.
    crate::infrastructure::git::poll::run(
        &service,
        &control,
        &stopped,
        Duration::from_millis(1),
        &|result| {
            let snapshot = result.unwrap();
            assert!(std::time::Instant::now() < limit, "stuck at step {phase:?}");
            if snapshot.diffs.is_empty() {
                return;
            } // Fast startup scan.
            match phase.load(Ordering::Acquire) {
                0 => {
                    assert!(has_addition(&snapshot.diffs[&worktree], "two"));
                    assert!(empty(&snapshot.diffs[&index]));
                    assert!(untracked_holds(&snapshot.diffs[&added], "new\n"));
                    // Same porcelain status and numstat; diff content must still change.
                    std::fs::write(root.join(&tracked), "one\nthree\n").unwrap();
                    std::fs::write(root.join(&untracked), "changed\n").unwrap();
                }
                1 if has_addition(&snapshot.diffs[&worktree], "three")
                    && untracked_holds(&snapshot.diffs[&added], "changed\n") =>
                {
                    service
                        .backend()
                        .stage(&root, std::slice::from_ref(&tracked))
                        .unwrap();
                    std::fs::remove_file(root.join(&untracked)).unwrap();
                }
                2 if empty(&snapshot.diffs[&worktree])
                    && empty(&snapshot.diffs[&added])
                    && has_addition(&snapshot.diffs[&index], "three") =>
                {
                    service
                        .backend()
                        .commit(&root, "update", false, false)
                        .unwrap();
                }
                3 if empty(&snapshot.diffs[&worktree]) && empty(&snapshot.diffs[&index]) => {
                    stopped.store(true, Ordering::Release);
                }
                _ => return,
            }
            phase.fetch_add(1, Ordering::AcqRel);
            control.request_refresh();
        },
    );
    assert_eq!(phase.load(Ordering::Acquire), 4);
    // Open diff tabs outlive removal of their workspace folder.
    std::fs::write(root.join(&untracked), "outside workspace\n").unwrap();
    let stopped = AtomicBool::new(false);
    control.set_target(PollTarget {
        roots: Vec::new(),
        diffs: vec![added.clone()],
        open: Vec::new(),
    });
    crate::infrastructure::git::poll::run(
        &service,
        &control,
        &stopped,
        Duration::from_millis(1),
        &|result| {
            let snapshot = result.unwrap();
            if snapshot.diffs.is_empty() {
                return;
            }
            assert!(snapshot.repositories.is_empty());
            assert!(untracked_holds(&snapshot.diffs[&added], "outside workspace\n"));
            stopped.store(true, Ordering::Release);
        },
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fast_and_detailed_discovery_agree_on_repository_paths() {
    let Some((root, backend)) = repository() else {
        return;
    };
    let roots = [root.clone()];
    let fast = discovery::discover_fast(backend.runner(), &roots).unwrap();
    let detailed = backend.discover(&roots).unwrap();
    assert_eq!(fast, detailed);
    assert_eq!(fast[0].worktree_root, std::fs::canonicalize(&root).unwrap());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn read_only_commands_time_out_by_default() {
    assert!(GitCommand::new().timeout.is_none());
    assert!(GitCommand::new().read_only().timeout.is_some());
    let explicit = Duration::from_secs(5);
    assert_eq!(
        GitCommand::new().timeout(explicit).read_only().timeout,
        Some(explicit)
    );
}

#[cfg(windows)]
#[test]
#[ignore = "peak memory probe"]
fn peak_probe_streamed_versus_whole_text_overview() {
    crate::infrastructure::diff_spool::install();
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    fn heap() -> usize {
        use windows_sys::Win32::System::Memory::{GetProcessHeaps, HEAP_SUMMARY, HeapSummary};
        let mut allocated = 0;
        unsafe {
            let mut heaps =
                vec![std::ptr::null_mut(); GetProcessHeaps(0, std::ptr::null_mut()) as usize];
            let count = GetProcessHeaps(heaps.len() as u32, heaps.as_mut_ptr()) as usize;
            for heap in heaps.into_iter().take(count) {
                let mut summary = HEAP_SUMMARY {
                    cb: std::mem::size_of::<HEAP_SUMMARY>() as u32,
                    ..Default::default()
                };
                if HeapSummary(heap, 0, &mut summary) != 0 {
                    allocated += summary.cbAllocated;
                }
            }
        }
        allocated
    }
    fn peak_of<T>(work: impl FnOnce() -> T) -> (T, usize, usize) {
        let base = heap();
        let peak = std::sync::Arc::new(AtomicUsize::new(base));
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let sampler = {
            let (peak, stop) = (peak.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    peak.fetch_max(heap(), Ordering::Relaxed);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            })
        };
        let value = work();
        let kept = heap().saturating_sub(base);
        stop.store(true, Ordering::Relaxed);
        sampler.join().unwrap();
        (
            value,
            peak.load(Ordering::Relaxed).saturating_sub(base),
            kept,
        )
    }
    let Some((root, backend)) = repository() else {
        return;
    };
    let body = |tag: &str, file: usize, lines: usize| {
        (0..lines)
            .map(|row| {
                format!(
                    "{tag}|file-{file:02}|row-{row:06}|{}\n",
                    "synthetic-data-".repeat(4)
                )
            })
            .collect::<String>()
    };
    let mut paths = Vec::new();
    for file in 0..24 {
        let name = format!("f{file:02}.txt");
        std::fs::write(root.join(&name), body("before", file, 36_000)).unwrap();
        paths.push(PathBuf::from(name));
    }
    backend.stage(&root, &paths).unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    for (file, name) in paths.iter().enumerate() {
        std::fs::write(root.join(name), body("after", file, 36_000)).unwrap();
    }
    let mib = |bytes: usize| bytes as f64 / 1048576.0;
    let (files, peak, kept) = peak_of(|| {
        backend
            .parsed_diff(&root, DiffTarget::HeadToWorktree, &[])
            .unwrap()
            .files
            .into_iter()
            .map(|file| {
                crate::features::git::diff_document::prepare(
                    crate::features::git::diff::UnifiedDiff { files: vec![file] },
                )
            })
            .collect::<Vec<_>>()
    });
    eprintln!(
        "whole text: peak {:.1} MiB, kept {:.1} MiB ({} files)",
        mib(peak),
        mib(kept),
        files.len()
    );
    drop(files);
    let (files, peak, kept) = peak_of(|| {
        backend
            .streamed_diff(&root, DiffTarget::HeadToWorktree, &[], None)
            .unwrap()
            .unwrap()
    });
    eprintln!(
        "streamed:   peak {:.1} MiB, kept {:.1} MiB ({} files)",
        mib(peak),
        mib(kept),
        files.len()
    );
}

#[test]
fn a_commit_takes_single_lines_of_a_block() {
    use crate::features::git::commit_selection::lines_of;
    use crate::features::git::diff_document::ChangeBlock;
    let Some((root, backend)) = repository() else {
        return;
    };
    // No line end at the end of the file, which the patch has to carry.
    std::fs::write(root.join("a.txt"), "one\ntwo\nthree").unwrap();
    backend.stage(&root, &["a.txt".into()]).unwrap();
    backend.commit(&root, "initial", false, false).unwrap();
    let show = || {
        backend
            .runner()
            .run(GitCommand::new().cwd(&root).args(["show", "HEAD:a.txt"]).read_only())
            .unwrap()
            .stdout_text()
            .unwrap()
    };
    let take = |message: &str, pick: &dyn Fn(&ChangeBlock) -> bool| {
        let raw = backend
            .zero_context_diff(&root, DiffTarget::HeadToWorktree, Path::new("a.txt"))
            .unwrap();
        let hunk = crate::features::git::diff::split_raw_diff(&raw).unwrap().hunks.remove(0);
        let block = ChangeBlock {
            old_start: hunk.old_start,
            old_lines: hunk.old_lines,
            new_start: hunk.new_start,
            new_lines: hunk.new_lines,
        };
        let lines: Vec<_> = lines_of(&block).filter(|line| pick(line)).collect();
        backend
            .commit_selection(&root, &[], &[("a.txt".into(), lines)], message, false, false)
            .unwrap();
    };
    std::fs::write(root.join("a.txt"), "one\nTWO\nTHREE\nfour").unwrap();
    // One added line alone, between what stays.
    take("add", &|line| line.new_lines == 1 && line.new_start == 2);
    assert_eq!(show(), "one\ntwo\nthree\nTWO\n");
    // One removal alone.
    std::fs::write(root.join("a.txt"), "one\nthree\nTWO\n").unwrap();
    backend.stage(&root, &["a.txt".into()]).unwrap();
    backend.commit(&root, "reorder", false, false).unwrap();
    std::fs::write(root.join("a.txt"), "ONE\nTWO\n").unwrap();
    take("drop", &|line| line.old_lines == 1 && line.old_start == 2);
    assert_eq!(show(), "one\nTWO\n");
}

#[test]
fn an_interactive_rebase_rewords_folds_drops_and_reorders() {
    use crate::features::git::types::{RebaseAction, RebaseStep};
    let Some((root, backend)) = repository() else {
        return;
    };
    let commit = |name: &str, message: &str| {
        std::fs::write(root.join(name), name).unwrap();
        backend.stage(&root, &[name.into()]).unwrap();
        backend.commit(&root, message, false, false).unwrap();
    };
    for (name, message) in [("a", "first"), ("b", "second"), ("c", "third\n\nwith a body"), ("d", "fourth"), ("e", "fifth")] {
        commit(name, message);
    }
    let (base, run) = backend.straight_run(&root, "HEAD~3").unwrap();
    assert!(base.is_some());
    assert_eq!(run.iter().map(|(_, message)| message.lines().next().unwrap()).collect::<Vec<_>>(), ["second", "third", "fourth", "fifth"]);
    let step = |at: usize, action: RebaseAction, message: &str| RebaseStep {
        oid: run[at].0.clone(),
        action,
        message: message.to_owned(),
    };
    // "third" first and renamed, "fifth" folded into it, "second" kept after, "fourth" gone.
    backend
        .rebase_interactive(
            &root,
            base.as_deref(),
            &[
                step(1, RebaseAction::Reword, "third, renamed\n\nwith a body"),
                step(3, RebaseAction::Squash, ""),
                step(0, RebaseAction::Pick, ""),
                step(2, RebaseAction::Drop, ""),
            ],
        )
        .unwrap();
    let messages = backend
        .runner()
        .run(GitCommand::new().cwd(&root).args(["log", "--format=%B"]).read_only())
        .unwrap()
        .stdout_text()
        .unwrap();
    let lines: Vec<&str> = messages.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines, ["second", "third, renamed", "with a body", "fifth", "first"]);
    assert!(root.join("e").exists() && !root.join("d").exists());
}
