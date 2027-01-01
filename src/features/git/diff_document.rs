//! Read-only, line-oriented documents shown by the diff editor.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::diff::{DiffHunk, DiffLine, UnifiedDiff};
use super::diff_rows::{DiffRows, RowsBuilder, SplitRows, Stats};
use super::{ChangeGroup, DiffContent, DiffRequest, DiffTarget, LineChange};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffRowKind {
    Context,
    Addition,
    Deletion,
    Hunk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// One line of a diff. The text is shared with the side-by-side rows built from it, so a
/// large diff holds each line once.
pub struct DiffRow {
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: std::sync::Arc<str>,
    pub kind: DiffRowKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitDiffRow {
    pub old_line: Option<usize>,
    pub old_text: Option<std::sync::Arc<str>>,
    pub new_line: Option<usize>,
    pub new_text: Option<std::sync::Arc<str>>,
    pub hunk: Option<String>,
    pub changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffDocument {
    pub repository_root: PathBuf,
    pub path: PathBuf,
    pub target: DiffTarget,
    pub rows: DiffRows,
    pub binary: bool,
    /// The commit of a `DiffTarget::Commit` diff.
    pub revision: Option<String>,
    /// Change blocks that can be staged, unstaged or discarded on their own,
    /// in display order; empty when the diff offers no such actions.
    pub blocks: Vec<ChangeBlock>,
    /// Present only for the repository-wide Changes tab and a commit's
    /// all-files tab.
    pub sections: Option<Vec<DiffSection>>,
    /// Identity of a progressive overview read. Completed documents have none.
    pub loading: Option<u64>,
    metrics: DiffMetrics,
}

/// Diff row height at the default 12px code size.
const MIN_ROW_HEIGHT: f32 = 20.0;

pub fn row_height_for(font_size: f32) -> f32 {
    (font_size * MIN_ROW_HEIGHT / 12.0)
        .round()
        .max(MIN_ROW_HEIGHT)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSection {
    pub document: Arc<DiffDocument>,
    pub group: ChangeGroup,
    pub error: Option<String>,
    pub loading: bool,
}

impl DiffSection {
    pub fn request(&self) -> DiffRequest {
        self.document.request()
    }
}

pub struct SectionLayout {
    pub index: usize,
    pub top: usize,
    pub body_top: usize,
    pub body_rows: usize,
}

pub struct ChangesLayout {
    pub sections: Vec<SectionLayout>,
    pub row_count: usize,
    /// Rows each file heading occupies; the view picks it from the row height.
    pub heading_rows: usize,
    pub starts: Arc<Vec<usize>>,
}

/// One file's diff turned into rows, ready to become a document. Built as soon as the file is
/// read, so the line-by-line parse is never kept for many files at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedDiff {
    rows: DiffRows,
    stats: Stats,
    binary: bool,
    /// Whether single changes of it can be applied back as patches.
    plain: bool,
}

/// The rows of the first file of `diff`.
pub fn prepare<P>(diff: UnifiedDiff<P>) -> PreparedDiff {
    let mut builder = RowsBuilder::new();
    let (mut binary, mut encoded) = (false, false);
    if let Some(file) = diff.files.into_iter().next() {
        encoded = file.encoded;
        binary = file.binary;
        if let Some(change) = file.format_change {
            builder.push(DiffRowKind::Hunk, &change, None, None);
        }
        for (hunk_index, hunk) in file.hunks.into_iter().enumerate() {
            push_hunk_rows(&mut builder, hunk_index, hunk);
        }
    }
    let (rows, stats) = builder.finish();
    PreparedDiff {
        rows,
        stats,
        binary,
        plain: !binary && !encoded,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DiffMetrics {
    split_projection: super::split_layout::Projection,
    additions: usize,
    deletions: usize,
    longest_inline: usize,
    longest_split: usize,
    inline_starts: Arc<Vec<usize>>,
    split_starts: Arc<Vec<usize>>,
    /// Runs in inline display-row coordinates, including deleted rows and hunk headers.
    inline_marks: Arc<Vec<(usize, usize, LineChange)>>,
    /// Runs in shared split-row coordinates, the range both scrollbars of the side-by-side view
    /// move through: a row with text on both sides is modified, on one side added or deleted.
    split_marks: Arc<Vec<(usize, usize, LineChange)>>,
}

impl DiffMetrics {
    /// What the rows learned while they were written, kept as the document's answers.
    fn new(rows: &DiffRows, stats: Stats) -> Self {
        Self {
            split_projection: super::split_layout::Projection::new(rows.clone(), stats.changes),
            additions: stats.additions,
            deletions: stats.deletions,
            longest_inline: stats.longest_inline,
            longest_split: stats.longest_split,
            inline_starts: stats.inline_starts.into(),
            split_starts: stats.split_starts.into(),
            inline_marks: stats.inline_marks.into(),
            split_marks: stats.split_marks.into(),
        }
    }
}

impl DiffDocument {
    pub fn split_projection(&self) -> &super::split_layout::Projection {
        &self.metrics.split_projection
    }

    pub fn from_content(request: DiffRequest, content: DiffContent) -> Self {
        match content {
            DiffContent::Unified(diff) => {
                Self::from_unified(request.repository_root, request.path, request.target, diff)
            }
            DiffContent::Prepared(prepared) => Self::from_prepared(
                request.repository_root,
                request.path,
                request.target,
                prepared,
            ),
            DiffContent::Untracked(contents) => Self::added(
                request.repository_root,
                request.path,
                request.target,
                &contents,
            ),
            DiffContent::Changes(files) => {
                let sections = files
                    .into_iter()
                    .map(|file| {
                        let request = DiffRequest {
                            repository_root: request.repository_root.clone(),
                            path: file.path,
                            target: file.target,
                        };
                        let (content, error) = match file.content {
                            Ok(content) => (content, None),
                            Err(error) => (
                                DiffContent::Unified(UnifiedDiff::default()),
                                Some(error.user_message()),
                            ),
                        };
                        let document = Self::from_content(request, content);
                        DiffSection {
                            document: Arc::new(document),
                            group: file.group,
                            error,
                            loading: false,
                        }
                    })
                    .collect();
                let mut document = Self::from_unified(
                    request.repository_root,
                    PathBuf::new(),
                    request.target,
                    UnifiedDiff::default(),
                );
                document.sections = Some(sections);
                document
            }
        }
    }

    /// Every file of commit `revision`, one collapsible section each.
    pub fn commit_changes(
        repository_root: PathBuf,
        revision: String,
        content: DiffContent,
    ) -> Self {
        let mut document = Self::from_content(
            DiffRequest {
                repository_root,
                path: PathBuf::new(),
                target: DiffTarget::Commit,
            },
            content,
        );
        for section in document.sections.iter_mut().flatten() {
            Arc::make_mut(&mut section.document).revision = Some(revision.clone());
        }
        document.revision = Some(revision);
        document
    }

    pub fn request(&self) -> DiffRequest {
        DiffRequest {
            repository_root: self.repository_root.clone(),
            path: self.path.clone(),
            target: self.target,
        }
    }

    pub fn changes_layout(
        &self,
        split: bool,
        collapsed: &BTreeSet<DiffRequest>,
        heading_rows: usize,
    ) -> ChangesLayout {
        let mut layout = ChangesLayout {
            sections: Vec::new(),
            row_count: 0,
            heading_rows,
            starts: Arc::default(),
        };
        let mut starts = Vec::new();
        for (index, section) in self.sections.iter().flatten().enumerate() {
            let top = layout.row_count;
            layout.row_count += heading_rows;
            let body_top = layout.row_count;
            let body_rows = if collapsed.contains(&section.request()) {
                0
            } else {
                let rows = if split {
                    section.document.split_rows().len()
                } else {
                    section.document.rows.len()
                };
                starts.extend(
                    section
                        .document
                        .change_starts(split)
                        .iter()
                        .map(|row| body_top + row),
                );
                rows.max(1)
            };
            layout.row_count += body_rows;
            layout.sections.push(SectionLayout {
                index,
                top,
                body_top,
                body_rows,
            });
        }
        layout.starts = starts.into();
        layout
    }

    pub fn from_unified(
        repository_root: PathBuf,
        path: PathBuf,
        target: DiffTarget,
        diff: UnifiedDiff,
    ) -> Self {
        Self::from_payload(repository_root, path, target, diff)
    }

    fn from_payload<P>(
        repository_root: PathBuf,
        path: PathBuf,
        target: DiffTarget,
        diff: UnifiedDiff<P>,
    ) -> Self {
        Self::from_prepared(repository_root, path, target, prepare(diff))
    }

    fn from_prepared(
        repository_root: PathBuf,
        path: PathBuf,
        target: DiffTarget,
        prepared: PreparedDiff,
    ) -> Self {
        // Only the index and worktree can take a single change back, and the
        // commit chooses blocks of the change against HEAD.
        let stageable = prepared.plain
            && matches!(
                target,
                DiffTarget::HeadToIndex | DiffTarget::IndexToWorktree | DiffTarget::HeadToWorktree
            );
        Self::assemble(
            repository_root,
            path,
            target,
            prepared.binary,
            prepared.rows,
            prepared.stats,
            stageable,
        )
    }

    fn assemble(
        repository_root: PathBuf,
        path: PathBuf,
        target: DiffTarget,
        binary: bool,
        rows: DiffRows,
        mut stats: Stats,
        stageable: bool,
    ) -> Self {
        let blocks = if stageable {
            std::mem::take(&mut stats.blocks)
        } else {
            Vec::new()
        };
        let metrics = DiffMetrics::new(&rows, stats);
        Self {
            repository_root,
            path,
            target,
            rows,
            binary,
            revision: None,
            blocks,
            sections: None,
            loading: None,
            metrics,
        }
    }

    /// The rows of the side-by-side view.
    pub fn split_rows(&self) -> SplitRows<'_> {
        self.rows.split()
    }

    /// The diff of `path` in commit `revision`.
    pub fn commit(
        repository_root: PathBuf,
        path: PathBuf,
        revision: String,
        diff: UnifiedDiff,
    ) -> Self {
        Self {
            revision: Some(revision),
            ..Self::from_unified(repository_root, path, DiffTarget::Commit, diff)
        }
    }

    /// Whether `other` shows the same file, side and commit.
    pub fn same_view(&self, other: &Self) -> bool {
        self.matches(&other.repository_root, &other.path, other.target)
            && self.revision == other.revision
    }

    pub fn added(
        repository_root: PathBuf,
        path: PathBuf,
        target: DiffTarget,
        contents: &str,
    ) -> Self {
        let mut builder = RowsBuilder::new();
        for (index, text) in contents.lines().enumerate() {
            builder.push(DiffRowKind::Addition, text, None, Some(index + 1));
        }
        let (rows, stats) = builder.finish();
        Self::assemble(repository_root, path, target, false, rows, stats, false)
    }

    /// The file this document compares: a provided resource for a repository in an
    /// environment, else the local file.
    pub fn resource(&self) -> loog_workspace_api::ResourceRef {
        let path = self.repository_root.join(&self.path);
        match super::location::resolve(&path) {
            Some((environment, provider_path)) => {
                loog_workspace_api::ResourceRef::provided(environment, provider_path)
                    .unwrap_or_else(|_| loog_workspace_api::ResourceRef::local(path))
            }
            None => loog_workspace_api::ResourceRef::local(path),
        }
    }

    pub fn path_label(&self) -> String {
        self.path.display().to_string()
    }

    pub fn title(&self) -> String {
        if self.sections.is_some() {
            let repository = self
                .repository_root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            return match &self.revision {
                Some(revision) if revision.contains("..") => range_title(revision),
                Some(revision) => format!("Commit {} ({repository})", short_oid(revision)),
                None => format!("Changes ({repository})"),
            };
        }
        let name = self
            .path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned());
        match &self.revision {
            // A comparison is named whole; a commit by its short hash.
            Some(revision) if revision.contains("..") => format!("{name} ({})", range_title(revision)),
            Some(revision) => format!("{name} ({})", short_oid(revision)),
            None => format!("{name} ({})", self.source_label()),
        }
    }

    pub fn source_label(&self) -> &'static str {
        match self.target {
            DiffTarget::Changes => "All Changes",
            DiffTarget::HeadToIndex => "Index",
            DiffTarget::IndexToWorktree | DiffTarget::HeadToWorktree => "Working Tree",
            DiffTarget::Commit => "Commit",
        }
    }

    pub fn matches(&self, repository_root: &Path, path: &Path, target: DiffTarget) -> bool {
        self.repository_root == repository_root && self.path == path && self.target == target
    }

    pub fn additions(&self) -> usize {
        if let Some(sections) = &self.sections {
            return sections
                .iter()
                .map(|section| section.document.additions())
                .sum();
        }
        self.metrics.additions
    }

    pub fn deletions(&self) -> usize {
        if let Some(sections) = &self.sections {
            return sections
                .iter()
                .map(|section| section.document.deletions())
                .sum();
        }
        self.metrics.deletions
    }

    pub fn changed_file_count(&self) -> usize {
        self.sections
            .as_ref()
            .map(|sections| {
                sections
                    .iter()
                    .map(|section| section.document.path.as_path())
                    .collect::<BTreeSet<_>>()
                    .len()
            })
            .unwrap_or(1)
    }

    pub fn change_starts(&self, split: bool) -> Arc<Vec<usize>> {
        if split {
            self.metrics.split_starts.clone()
        } else {
            self.metrics.inline_starts.clone()
        }
    }

    pub fn inline_change_marks(&self) -> &[(usize, usize, LineChange)] {
        &self.metrics.inline_marks
    }

    pub fn split_change_marks(&self) -> &[(usize, usize, LineChange)] {
        &self.metrics.split_marks
    }

    pub fn longest_line(&self, split: bool) -> usize {
        if let Some(sections) = &self.sections {
            return sections
                .iter()
                .map(|section| section.document.longest_line(split))
                .max()
                .unwrap_or_default();
        }
        if split {
            self.metrics.longest_split
        } else {
            self.metrics.longest_inline
        }
    }
}

/// A run of changed lines, numbered as a zero-context hunk header numbers
/// it: an empty side starts at the line before the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChangeBlock {
    pub old_start: usize,
    pub old_lines: usize,
    pub new_start: usize,
    pub new_lines: usize,
}

/// The abbreviated commit id shown in titles.
pub fn short_oid(oid: &str) -> &str {
    &oid[..oid.len().min(8)]
}

/// A comparison such as `a..b` with its object names shortened; an end left
/// out is the working tree.
/// The name of a comparison's tab: its two ends, or the newer alone when
/// only what it brings is shown.
fn range_title(range: &str) -> String {
    let dots = if range.contains("...") { "..." } else { ".." };
    let (from, to) = range.split_once(dots).unwrap_or((range, ""));
    let name = |end: &str| match end {
        "" => "Working Tree".to_owned(),
        oid if oid.len() >= 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()) => short_oid(oid).to_owned(),
        name => name.to_owned(),
    };
    match dots {
        "..." => format!("Only in {}", name(to)),
        _ => format!("{} vs {}", name(from), name(to)),
    }
}

/// The line numbers the next row of a hunk has on each side.
struct Numbering {
    old: usize,
    new: usize,
}

/// Appends a hunk's `@@` header row (omitted for a first hunk that starts at the top) and starts
/// numbering its lines.
fn push_hunk_header(builder: &mut RowsBuilder, hunk_index: usize, hunk: &DiffHunk) -> Numbering {
    if hunk_index > 0 || hunk.old_start > 1 || hunk.new_start > 1 {
        let header = format!(
            "@@ -{},{} +{},{} @@{}",
            hunk.old_start,
            hunk.old_lines,
            hunk.new_start,
            hunk.new_lines,
            if hunk.header.is_empty() {
                String::new()
            } else {
                format!(" {}", hunk.header)
            }
        );
        builder.push(DiffRowKind::Hunk, &header, None, None);
    }
    Numbering {
        old: hunk.old_start,
        new: hunk.new_start,
    }
}

/// Appends a row for `line`, numbered on each side.
fn push_hunk_line(builder: &mut RowsBuilder, numbering: &mut Numbering, line: DiffLine) {
    match line {
        DiffLine::Context(text) => {
            builder.push(
                DiffRowKind::Context,
                &text,
                line_number(numbering.old),
                line_number(numbering.new),
            );
            numbering.old += 1;
            numbering.new += 1;
        }
        DiffLine::Addition(text) => {
            builder.push(
                DiffRowKind::Addition,
                &text,
                None,
                line_number(numbering.new),
            );
            numbering.new += 1;
        }
        DiffLine::Deletion(text) => {
            builder.push(
                DiffRowKind::Deletion,
                &text,
                line_number(numbering.old),
                None,
            );
            numbering.old += 1;
        }
        DiffLine::NoNewline => {}
    }
}

/// Appends one hunk's rows: its `@@` header (omitted for a first hunk that
/// starts at the top) and a row per line, numbered on each side.
fn push_hunk_rows(builder: &mut RowsBuilder, hunk_index: usize, hunk: DiffHunk) {
    let mut numbering = push_hunk_header(builder, hunk_index, &hunk);
    for line in hunk.lines {
        push_hunk_line(builder, &mut numbering, line);
    }
}

/// One file read from a streamed diff.
pub struct StreamedFile {
    pub old_path: Option<PathBuf>,
    pub new_path: Option<PathBuf>,
    pub diff: PreparedDiff,
    /// Text that needs no object-aware reading: not binary, no byte-order mark, no bytes that
    /// are not text.
    pub plain: bool,
}

/// Turns a unified diff, as it arrives, into one `StreamedFile` per file. Only the file being
/// read has its rows in progress; the lines themselves are never kept.
pub struct DiffStreamReader {
    parser: super::diff::DiffParser<PathBuf>,
    open: Option<OpenFile>,
    files: Vec<StreamedFile>,
}

struct OpenFile {
    builder: RowsBuilder,
    old_path: Option<PathBuf>,
    new_path: Option<PathBuf>,
    binary: bool,
    unusual: bool,
    hunks: usize,
    numbering: Option<Numbering>,
}

impl DiffStreamReader {
    pub fn new() -> Self {
        Self {
            parser: super::diff::DiffParser::new(),
            open: None,
            files: Vec::new(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> super::GitResult<()> {
        let Self {
            parser,
            open,
            files,
        } = self;
        parser.feed(bytes, &mut |event| apply(open, files, event))
    }

    pub fn finish(mut self) -> super::GitResult<Vec<StreamedFile>> {
        let Self {
            parser,
            open,
            files,
        } = &mut self;
        parser.finish(&mut |event| apply(open, files, event))?;
        close(open, files);
        Ok(self.files)
    }
}

fn close(open: &mut Option<OpenFile>, files: &mut Vec<StreamedFile>) {
    let Some(file) = open.take() else {
        return;
    };
    let (rows, stats) = file.builder.finish();
    files.push(StreamedFile {
        old_path: file.old_path,
        new_path: file.new_path,
        plain: !file.binary && !file.unusual,
        diff: PreparedDiff {
            rows,
            stats,
            binary: file.binary,
            plain: !file.binary,
        },
    });
}

fn apply(
    open: &mut Option<OpenFile>,
    files: &mut Vec<StreamedFile>,
    event: super::diff::DiffEvent<PathBuf>,
) {
    use super::diff::DiffEvent;
    if matches!(event, DiffEvent::File) {
        close(open, files);
        *open = Some(OpenFile {
            builder: RowsBuilder::new(),
            old_path: None,
            new_path: None,
            binary: false,
            unusual: false,
            hunks: 0,
            numbering: None,
        });
        return;
    }
    let Some(file) = open else {
        return;
    };
    match event {
        DiffEvent::File => {}
        DiffEvent::OldPath(path) => file.old_path = path,
        DiffEvent::NewPath(path) => file.new_path = path,
        DiffEvent::Binary => file.binary = true,
        DiffEvent::Hunk(hunk) => {
            file.numbering = Some(push_hunk_header(&mut file.builder, file.hunks, &hunk));
            file.hunks += 1;
        }
        DiffEvent::Line(line) => {
            if let DiffLine::Context(text) | DiffLine::Addition(text) | DiffLine::Deletion(text) =
                &line
                && (text.contains('\u{feff}') || text.contains('\u{fffd}'))
            {
                file.unusual = true;
            }
            if let Some(numbering) = &mut file.numbering {
                push_hunk_line(&mut file.builder, numbering, line);
            }
        }
    }
}

fn line_number(value: usize) -> Option<usize> {
    (value > 0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::git::diff::parse_unified;

    #[test]
    fn a_diff_in_an_environment_repository_names_the_provided_file() {
        use loog_workspace_api::{EnvironmentKey, ResourceRef};
        let environment = EnvironmentKey::new("fixture", "diff-resource").unwrap();
        let root = super::super::location::path_for(&environment, "/srv/app");
        let document = DiffDocument::added(
            root,
            PathBuf::from("src/a.rs"),
            DiffTarget::IndexToWorktree,
            "x",
        );
        assert_eq!(
            document.resource(),
            ResourceRef::provided(environment, "/srv/app/src/a.rs").unwrap()
        );
        let local = DiffDocument::added(
            PathBuf::from("repo"),
            PathBuf::from("a.rs"),
            DiffTarget::IndexToWorktree,
            "x",
        );
        assert!(local.resource().local_path().is_some());
    }

    #[test]
    fn change_blocks_are_numbered_like_zero_context_hunks() {
        // Replace line 2, insert after line 4, delete line 6.
        let diff = parse_unified(
            "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,6 +1,6 @@\n 1\n-2\n+two\n 3\n 4\n+4b\n 5\n-6\n",
        )
        .unwrap();
        let document =
            DiffDocument::from_unified("r".into(), "f".into(), DiffTarget::IndexToWorktree, diff);
        let block = |old_start, old_lines, new_start, new_lines| ChangeBlock {
            old_start,
            old_lines,
            new_start,
            new_lines,
        };
        assert_eq!(
            document.blocks,
            [block(2, 1, 2, 1), block(4, 0, 5, 1), block(6, 1, 6, 0)]
        );
        assert_eq!(document.change_starts(false).len(), document.blocks.len());
        assert_eq!(document.change_starts(true).len(), document.blocks.len());
        // Commits and new files offer no block actions.
        let added = DiffDocument::added("r".into(), "f".into(), DiffTarget::IndexToWorktree, "x\n");
        assert!(added.blocks.is_empty());
    }

    #[test]
    fn the_side_by_side_ruler_marks_modified_added_and_deleted_rows_in_shared_rows() {
        // Replace line 2, insert after line 4, delete line 6, and add two lines in a row.
        let diff = parse_unified(
            "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,6 +1,8 @@\n 1\n-2\n+two\n 3\n 4\n+4b\n 5\n-6\n+7\n+8\n",
        )
        .unwrap();
        let document =
            DiffDocument::from_unified("r".into(), "f".into(), DiffTarget::IndexToWorktree, diff);
        let marks = document.split_change_marks();
        let kinds = marks.iter().map(|mark| mark.2).collect::<Vec<_>>();
        assert_eq!(
            kinds,
            [
                LineChange::Modified,
                LineChange::Added,
                LineChange::Modified,
                LineChange::Added
            ]
        );
        // Every mark covers rows that change, and together they cover all of them.
        for &(first, lines, _) in marks {
            assert!(
                (first..first + lines).all(|row| document.split_rows().get(row).unwrap().changed)
            );
        }
        let marked: usize = marks.iter().map(|mark| mark.1).sum();
        assert_eq!(
            marked,
            document
                .split_rows()
                .iter()
                .filter(|row| row.changed)
                .count()
        );
        // A file that is only added is one run of added rows.
        let added = DiffDocument::added(
            "r".into(),
            "f".into(),
            DiffTarget::IndexToWorktree,
            "a\nb\nc\n",
        );
        assert_eq!(added.split_change_marks(), [(0, 3, LineChange::Added)]);
    }

    #[test]
    fn diff_widths_use_tab_stops_and_unicode_display_columns() {
        let diff = parse_unified(
            "diff --git a/a.vue b/a.vue\n--- a/a.vue\n+++ b/a.vue\n@@ -1,1 +1,1 @@\n-\t\t<div>\n+a\t中\tb\n",
        )
        .unwrap();
        let document = DiffDocument::from_unified(
            "repo".into(),
            "a.vue".into(),
            DiffTarget::IndexToWorktree,
            diff,
        );
        assert_eq!(document.longest_line(false), 13);
        assert_eq!(document.longest_line(true), 13);
        assert_eq!(document.rows.get(0).unwrap().text.as_ref(), "\t\t<div>");
        assert_eq!(
            document.split_rows().get(0).unwrap().new_text.as_deref(),
            Some("a\t中\tb")
        );

        let added = DiffDocument::added(
            "repo".into(),
            "a.vue".into(),
            DiffTarget::HeadToWorktree,
            "a\t中\tb\r\ne\u{301}\t👩‍💻\tx\r\n",
        );
        assert_eq!(added.longest_line(false), 9);
        assert_eq!(added.longest_line(true), 9);
        assert_eq!(added.rows.get(0).unwrap().text.as_ref(), "a\t中\tb");
    }

    #[test]
    fn split_width_excludes_hunk_headings() {
        let document = DiffDocument::from_unified(
            "repo".into(), "a.txt".into(), DiffTarget::IndexToWorktree,
            parse_unified("diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -10,1 +10,1 @@ region\n-x\n+y\n").unwrap(),
        );
        assert_eq!(document.longest_line(false), 24);
        assert_eq!(document.longest_line(true), 1);
    }

    #[test]
    fn converts_a_unified_diff_to_numbered_editor_rows() {
        let diff = parse_unified(
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,3 @@\n same\n-old\n+new\n+more\n",
        )
        .unwrap();
        let document = DiffDocument::from_unified(
            PathBuf::from("repo"),
            PathBuf::from("a.txt"),
            DiffTarget::IndexToWorktree,
            diff,
        );

        assert_eq!(document.rows.len(), 4);
        assert_eq!(document.rows.get(0).unwrap().old_line, Some(1));
        assert_eq!(document.rows.get(0).unwrap().new_line, Some(1));
        assert_eq!(document.rows.get(1).unwrap().kind, DiffRowKind::Deletion);
        assert_eq!(document.rows.get(1).unwrap().new_line, None);
        assert_eq!(document.rows.get(2).unwrap().kind, DiffRowKind::Addition);
        assert_eq!(document.rows.get(2).unwrap().new_line, Some(2));
        assert_eq!(document.split_rows().len(), 3);
        assert_eq!(
            document.split_rows().get(1).unwrap().old_text.as_deref(),
            Some("old")
        );
        assert_eq!(
            document.split_rows().get(1).unwrap().new_text.as_deref(),
            Some("new")
        );
        assert_eq!(document.split_rows().get(2).unwrap().old_text, None);
        assert_eq!(
            document.split_rows().get(2).unwrap().new_text.as_deref(),
            Some("more")
        );
        assert_eq!(document.change_starts(false).as_slice(), &[1]);
        assert_eq!(document.change_starts(true).as_slice(), &[1]);
        assert_eq!(document.title(), "a.txt (Working Tree)");
    }
}

#[cfg(test)]
mod streaming_tests {
    use super::*;
    use crate::features::git::diff::parse_unified;

    const PATCH: &str = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,4 @@ fn\n same\r\n-old\n+new\n+中文\n\\ No newline at end of file\n@@ -20,1 +21,1 @@\n-x\n+y\ndiff --git a/b.bin b/b.bin\nBinary files a/b.bin and b/b.bin differ\ndiff --git a/c.txt b/c.txt\nnew file mode 100644\n--- /dev/null\n+++ b/c.txt\n@@ -0,0 +1,2 @@\n+\u{feff}one\n+two";

    fn streamed(chunk: usize) -> Vec<StreamedFile> {
        let mut reader = DiffStreamReader::new();
        for piece in PATCH.as_bytes().chunks(chunk) {
            reader.feed(piece).unwrap();
        }
        reader.finish().unwrap()
    }

    #[test]
    fn a_streamed_diff_is_the_same_whatever_the_chunks() {
        let whole = parse_unified(PATCH).unwrap();
        for chunk in [1, 2, 3, 7, 64, PATCH.len()] {
            let files = streamed(chunk);
            assert_eq!(files.len(), whole.files.len(), "chunk {chunk}");
            for (streamed, parsed) in files.into_iter().zip(whole.files.clone()) {
                assert_eq!(streamed.old_path, parsed.old_path);
                assert_eq!(streamed.new_path, parsed.new_path);
                let expected = prepare(UnifiedDiff {
                    files: vec![parsed],
                });
                assert_eq!(streamed.diff, expected, "chunk {chunk}");
            }
        }
    }

    #[test]
    fn binary_files_and_byte_order_marks_are_not_plain() {
        let plain: Vec<bool> = streamed(16).iter().map(|file| file.plain).collect();
        assert_eq!(plain, [true, false, false]);
    }
}
