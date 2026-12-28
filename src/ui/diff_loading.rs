//! Reading a diff off the UI thread. The file that was asked for is shown as
//! soon as it has been read; the others of an overview follow, so a large set
//! of changes does not hold the first one back.

use std::path::PathBuf;
use std::sync::Arc;

use crate::features::git::diff_document::{DiffDocument, DiffSection};
use crate::features::git::{ChangeEntry, ChangeGroup, DiffRequest, DiffTarget, GitResult, GitStoreSnapshot};
use crate::infrastructure::git::{self, GitService};

/// One read of a diff for the tabs that show it.
pub(crate) struct DiffLoad {
    pub(crate) request: DiffRequest,
    /// The commit, for a commit's diff.
    pub(crate) revision: Option<String>,
    /// Tells this read from an older one of the same tab.
    pub(crate) sequence: u64,
    /// The file to show first, in an overview.
    pub(crate) first: Option<DiffRequest>,
    /// The files of the overview, when they are already known.
    pub(crate) entries: Vec<ChangeEntry>,
}

/// How much of the diff a document holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The listing, with the first file read.
    Preview,
    /// One file of a listing that is still being read.
    File,
    Whole,
}

/// What a read has come to so far.
pub(crate) struct ReadDiff {
    pub(crate) sequence: u64,
    pub(crate) part: Part,
    pub(crate) document: Result<Arc<DiffDocument>, String>,
}

/// Runs on the reading thread; `publish` is called once with the first file,
/// when there is one to show alone, and once with everything.
pub(crate) fn read(load: DiffLoad, snapshot: GitStoreSnapshot, publish: impl Fn(ReadDiff)) {
    let answer = |part, document| ReadDiff {
        sequence: load.sequence,
        part,
        document,
    };
    let service = match git::service() {
        Ok(service) => service,
        Err(error) => return publish(answer(Part::Whole, Err(error.user_message()))),
    };
    if let Some(first) = &load.first {
        publish(answer(Part::Preview, Ok(preview(&service, &load, first))));
    }
    let whole = match &load.revision {
        Some(oid) => service
            .commit_changes(&load.request.repository_root, oid)
            .map(|content| DiffDocument::commit_changes(load.request.repository_root.clone(), oid.clone(), content)),
        None => service
            .refresh_diff(&load.request, &snapshot)
            .map(|content| DiffDocument::from_content(load.request.clone(), content)),
    };
    publish(answer(Part::Whole, whole.map(Arc::new).map_err(|error| error.user_message())));
}

/// The whole listing, with only the first file read.
fn preview(service: &GitService, load: &DiffLoad, first: &DiffRequest) -> Arc<DiffDocument> {
    let untracked = load.entries.iter().any(|e| e.request == *first && e.group == ChangeGroup::Untracked);
    let (ready, error) = match read_file(service, first, load.revision.as_deref(), untracked) {
        Ok(document) => (document, None),
        // A file that cannot be read must not keep the others from opening.
        Err(error) => (empty(first, load.revision.clone()), Some(error.user_message())),
    };
    let mut sections: Vec<DiffSection> = load
        .entries
        .iter()
        .map(|entry| {
            let shown = entry.request == *first;
            DiffSection {
                document: if shown { ready.clone() } else { empty(&entry.request, load.revision.clone()) },
                group: entry.group,
                error: error.clone().filter(|_| shown),
                loading: !shown,
            }
        })
        .collect();
    // A file that the listing does not have yet is shown with it.
    if !sections.iter().any(|section| section.request() == *first) {
        let group = if load.revision.is_some() { ChangeGroup::Commit } else { ChangeGroup::Unstaged };
        sections.push(DiffSection { document: ready, group, error, loading: false });
    }
    let whole = DiffRequest { path: PathBuf::new(), ..load.request.clone() };
    let mut document = (*empty(&whole, load.revision.clone())).clone();
    document.sections = Some(sections);
    document.loading = Some(load.sequence);
    Arc::new(document)
}

/// Reads one file ahead of the rest of a listing that is still coming.
pub(crate) fn read_next(load: DiffLoad, publish: impl Fn(ReadDiff)) {
    let Some(first) = &load.first else { return };
    let untracked = load.entries.iter().any(|e| e.request == *first && e.group == ChangeGroup::Untracked);
    let document = git::service()
        .and_then(|service| read_file(&service, first, load.revision.as_deref(), untracked))
        .map_err(|error| error.user_message());
    publish(ReadDiff { sequence: load.sequence, part: Part::File, document });
}

fn empty(request: &DiffRequest, revision: Option<String>) -> Arc<DiffDocument> {
    let mut document = DiffDocument::from_unified(
        request.repository_root.clone(),
        request.path.clone(),
        request.target,
        Default::default(),
    );
    document.revision = revision;
    Arc::new(document)
}

fn read_file(
    service: &GitService,
    request: &DiffRequest,
    revision: Option<&str>,
    untracked: bool,
) -> GitResult<Arc<DiffDocument>> {
    let paths = std::slice::from_ref(&request.path);
    let diff = match revision {
        Some(oid) => service.backend().commit_file_diff(&request.repository_root, oid, &request.path)?,
        None => service.backend().parsed_diff(&request.repository_root, request.target, paths)?,
    };
    let mut document = if untracked && diff.files.is_empty() {
        let content = git::service::read_untracked(&request.repository_root.join(&request.path))?;
        DiffDocument::from_content(request.clone(), content)
    } else {
        DiffDocument::from_unified(request.repository_root.clone(), request.path.clone(), request.target, diff)
    };
    document.revision = revision.map(str::to_owned);
    Ok(Arc::new(document))
}

/// The target of the file `path` as an overview lists it.
pub(crate) fn first_of(entries: &[ChangeEntry], root: &std::path::Path, path: &std::path::Path, commit: bool) -> Option<DiffRequest> {
    entries.iter().find(|entry| entry.request.path == path).map(|entry| entry.request.clone()).or_else(|| {
        commit.then(|| DiffRequest { repository_root: root.to_path_buf(), path: path.to_path_buf(), target: DiffTarget::Commit })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_picked_file_is_shown_before_the_rest_of_the_changes() {
        let root = std::env::temp_dir().join(format!("loog-diff-loading-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let run = |args: &[&str]| {
            let ran = std::process::Command::new("git").arg("-C").arg(&root).args(args).output().unwrap();
            assert!(ran.status.success(), "{args:?}");
        };
        run(&["init", "-q"]);
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        std::fs::write(root.join("b.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&["-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-qm", "first"]);
        std::fs::write(root.join("a.txt"), "two\n").unwrap();
        std::fs::write(root.join("b.txt"), [0, 1, 2]).unwrap();

        let entry = |path: &str| ChangeEntry {
            request: DiffRequest { repository_root: root.clone(), path: path.into(), target: DiffTarget::IndexToWorktree },
            group: ChangeGroup::Unstaged,
        };
        let load = DiffLoad {
            request: DiffRequest { repository_root: root.clone(), path: PathBuf::new(), target: DiffTarget::Changes },
            revision: None,
            sequence: 1,
            first: Some(entry("b.txt").request),
            entries: vec![entry("a.txt"), entry("b.txt")],
        };
        let answers = RefCell::new(Vec::new());
        read(load, GitStoreSnapshot::default(), |read| answers.borrow_mut().push(read));
        let answers = answers.into_inner();
        assert!(answers.len() == 2 && answers[0].part == Part::Preview && answers[1].part == Part::Whole);
        let shown = answers[0].document.as_ref().unwrap();
        let files = shown.sections.as_ref().unwrap();
        assert!(files[0].loading && !files[1].loading);
        assert!(files[1].document.binary, "a file that is not text is shown as binary");
        let _ = std::fs::remove_dir_all(&root);
    }
}
