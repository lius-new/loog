//! Operations on commits: the commit menu, the small window that says what a
//! merge, rebase, reset or cherry-pick will do before it does it, what to try
//! when a pull or push is turned down, and offering to undo.

use std::path::PathBuf;

use super::files::Naming;
use super::git_panel::GitAct;
use super::menus::{context_menu, MenuItem};
use super::*;
use crate::domain::action::ActionRef;
use crate::features::git::commit_selection::CommitChoice;
use crate::domain::notification_center::{Raise, Severity};
use crate::features::git::error::{GitError, GitErrorKind};
use crate::features::git::types::{PullMode, ResetMode, Undo};
use crate::features::git::{ChangeGroup, DiffRequest, DiffTarget, HeadState};
use crate::features::localization::{tr, tr_with};
use crate::features::output::{ChannelId, Group, Level};
use crate::infrastructure::git;
use crate::ui::git::moving_head;

/// How many commits a preview lists before it is asked for the rest.
const LISTED: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewKind {
    Merge,
    Rebase,
    Reset,
    CherryPick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewOption {
    NoFastForward,
    Squash,
    /// Uncommitted edits are stashed before and restored after.
    SetAside,
    Mode(ResetMode),
    ListAll,
}

/// What an operation would do, as far as it can be told without doing it.
#[derive(Clone, Debug)]
pub(crate) struct Preview {
    kind: PreviewKind,
    /// The branch or commit the operation takes.
    source: String,
    /// The subject of that commit.
    subject: String,
    /// The commits that come in, are replayed, or leave the branch.
    commits: Vec<(String, String)>,
    files: Vec<PathBuf>,
    /// The files that have uncommitted edits and would be rewritten.
    overlap: Vec<String>,
    /// `None` when this Git cannot try the merge.
    conflicts: Option<Vec<PathBuf>>,
    /// There are uncommitted edits the operation needs out of its way.
    aside: bool,
    no_ff: bool,
    squash: bool,
    keep: bool,
    mode: ResetMode,
    all: bool,
    /// Its changes are being looked at; the diff leads back to it.
    viewing: bool,
}

impl Preview {
    /// What the operation compares: what it would bring in.
    fn range(&self) -> String {
        match self.kind {
            PreviewKind::Merge | PreviewKind::Rebase => format!("HEAD...{}", self.source),
            PreviewKind::Reset => format!("{}..HEAD", self.source),
            PreviewKind::CherryPick => self.source.clone(),
        }
    }
}

impl Shell {
    /// The branch checked out, or "HEAD".
    fn head_name(&self) -> String {
        match self.git.repository().map(|r| &r.head) {
            Some(HeadState::Branch(name) | HeadState::Unborn(name)) => name.clone(),
            _ => "HEAD".into(),
        }
    }

    pub(super) fn log_commit_menu(&mut self, x: f32, y: f32, oid: String) {
        let Some(repository) = self.git.repository() else { return };
        let root = repository.worktree_root.clone();
        let head = repository.head_oid.clone();
        // A link names a folder of this machine, which a remote repository has none of.
        let link = crate::features::git::location::decode(&root)
            .is_none()
            .then(|| crate::features::deeplink::commit_url(&root, &oid));
        let merged = git::service().is_ok_and(|service| service.backend().is_ancestor(&root, &oid, "HEAD"));
        let tip = head.as_deref() == Some(oid.as_str());
        let reset = tr_with("Reset {branch} to Here…", &[("branch", &self.head_name())]);
        let act = |act: GitAct| Command::Git(self.in_shown(act));
        let mut rows = vec![
            MenuItem::new(tr("Open Commit Changes"), act(GitAct::CommitChanges(oid.clone()))),
            MenuItem::new(tr("Compare with Working Tree"), act(GitAct::Compare(format!("{oid}..")))),
            MenuItem::new(tr("Check Out This Commit"), act(GitAct::Checkout(oid.clone()))).enabled(!tip).ruled(),
            MenuItem::new(tr("New Branch from Here…"), Command::Name(Naming::BranchAt(oid.clone()))),
            MenuItem::new(tr("Tag This Commit…"), Command::Name(Naming::Tag(Some(oid.clone())))),
            MenuItem::new(tr("Cherry-Pick…"), act(GitAct::Preview(PreviewKind::CherryPick, oid.clone()))).enabled(!merged).ruled(),
            MenuItem::new(tr("Revert Commit"), act(GitAct::Revert(oid.clone()))).enabled(merged),
            MenuItem::new(&reset, act(GitAct::Preview(PreviewKind::Reset, oid.clone()))).enabled(merged && !tip),
            MenuItem::new(tr("Interactive Rebase from Here…"), act(GitAct::OpenTodo(oid.clone()))),
            MenuItem::new(tr("Copy Hash"), Command::CopyText(oid.clone())).ruled(),
        ];
        if let Some(link) = link {
            rows.push(MenuItem::new(tr("Copy Commit Link"), Command::CopyText(link)));
        }
        self.popup = Some(context_menu(x, y, rows));
    }

    /// The operations on commits, previews and undo.
    pub(super) fn commit_act(&mut self, act: GitAct) {
        let waker = self.waker.clone();
        match act {
            GitAct::Preview(kind, source) => self.open_preview(kind, source),
            GitAct::PreviewOption(option) => {
                let Some(preview) = &mut self.preview_op else { return };
                match option {
                    PreviewOption::NoFastForward => preview.no_ff = !preview.no_ff,
                    PreviewOption::Squash => preview.squash = !preview.squash,
                    PreviewOption::SetAside => preview.keep = !preview.keep,
                    PreviewOption::Mode(mode) => preview.mode = mode,
                    PreviewOption::ListAll => preview.all = true,
                }
                self.show_preview();
            }
            GitAct::Perform => self.perform_preview(),
            GitAct::PreviewBack => self.show_preview(),
            GitAct::Compare(range) => {
                self.preview_op = None;
                self.open_comparison(range);
            }
            // Looking at what a preview would change leaves a way back to it.
            GitAct::PreviewChanges => {
                let Some(preview) = &mut self.preview_op else { return };
                preview.viewing = true;
                let range = preview.range();
                self.dialog = None;
                self.open_comparison(range);
            }
            GitAct::PickSide(range, newer, x, y) => self.side_menu(&range, newer, x, y),
            GitAct::ShowCommit(revision) => {
                let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
                match git::service().and_then(|service| service.backend().commit_of(&root, &revision)) {
                    Ok(oid) => self.history.pick(root, oid, waker),
                    Err(error) => self.tell(Severity::Error, error.user_message()),
                }
            }
            GitAct::StashTicked => self.stash_ticked(),
            GitAct::Checkout(oid) => {
                if !self.unsaved_in_repository("Save or revert the open editor changes before switching branches") {
                    let done = tr_with("Checked out {commit}", &[("commit", &short(&oid))]);
                    self.git.run_undoable(waker, done, move |git, root| {
                        git.detach(root, &oid)?;
                        Ok(Some(Undo::Switch { created: None }))
                    });
                }
            }
            GitAct::UndoOperation(id) => {
                if !self.unsaved_in_repository("Save or revert the open editor changes before undoing")
                    && self.git.undo(waker, id)
                {
                    self.notices.center.withdraw("app", UNDO_KEY);
                }
            }
            GitAct::PullAside => {
                self.dialog = None;
                self.git.syncing = Some(Sync::Pull);
                if !self.git.run(waker, tr("Pulled").into(), |git, root| git.pull_aside(root)) {
                    self.git.syncing = None;
                }
            }
            GitAct::PullThenPush => {
                self.dialog = None;
                self.git.syncing = Some(Sync::Push);
                if !self.git.run(waker, tr("Pulled and pushed").into(), |git, root| {
                    git.pull(root, PullMode::Rebase)?;
                    git.push(root, None, false)
                }) {
                    self.git.syncing = None;
                }
            }
            _ => {}
        }
    }

    /// Opens what differs between the two ends of `range`.
    fn open_comparison(&mut self, range: String) {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        let request = DiffRequest { repository_root: root, path: PathBuf::new(), target: DiffTarget::Commit };
        self.open_diff(request, Some(range), None, None);
    }

    /// Stashes the ticked files, named by the commit message if there is one.
    fn stash_ticked(&mut self) {
        if self.unsaved_in_repository("Save or revert the open editor changes before stashing") {
            return;
        }
        let paths: Vec<PathBuf> = self
            .git
            .entries
            .iter()
            .filter(|entry| self.git.choice(entry) != CommitChoice::Excluded)
            .map(|entry| entry.request.path.clone())
            .collect();
        if paths.is_empty() {
            return self.tell(Severity::Warning, tr("Tick the files to stash first"));
        }
        let message = Some(self.git.message.text().trim().to_owned()).filter(|text| !text.is_empty());
        let done = tr_with("Stashed {count} files", &[("count", &paths.len().to_string())]);
        self.git.run(self.waker.clone(), done, move |git, root| git.stash_paths(root, message.as_deref(), &paths));
    }

    fn open_preview(&mut self, kind: PreviewKind, source: String) {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return };
        let read = || -> Result<Preview, GitError> {
            let service = git::service()?;
            let git = service.backend();
            let subject = git.commits_in(&root, &format!("{source}^!")).ok().and_then(|c| c.into_iter().next());
            let commits = match kind {
                PreviewKind::Merge => git.commits_in(&root, &format!("HEAD..{source}"))?,
                PreviewKind::Rebase => git.commits_in(&root, &format!("{source}..HEAD"))?,
                PreviewKind::Reset => git.commits_in(&root, &format!("{source}..HEAD"))?,
                PreviewKind::CherryPick => subject.clone().into_iter().collect(),
            };
            let (files, conflicts) = match kind {
                PreviewKind::Reset => (Vec::new(), None),
                PreviewKind::Merge | PreviewKind::Rebase => (
                    git.commit_files(&root, &format!("HEAD...{source}"))?,
                    git.trial_merge(&root, None, "HEAD", &source)?,
                ),
                PreviewKind::CherryPick => (
                    git.commit_files(&root, &source)?,
                    git.trial_merge(&root, Some(&format!("{source}^")), "HEAD", &source)?,
                ),
            };
            Ok(Preview {
                kind,
                subject: subject.map(|(_, subject)| subject).unwrap_or_default(),
                source: source.clone(),
                commits,
                files: files.into_iter().map(|(_, path)| path).collect(),
                overlap: Vec::new(),
                conflicts,
                aside: false,
                no_ff: false,
                squash: false,
                keep: true,
                mode: ResetMode::Mixed,
                all: false,
                viewing: false,
            })
        };
        match read() {
            Ok(mut preview) => {
                let edited: Vec<&PathBuf> = self
                    .git
                    .entries
                    .iter()
                    .filter(|entry| entry.group != ChangeGroup::Untracked)
                    .map(|entry| &entry.request.path)
                    .collect();
                preview.overlap = preview
                    .files
                    .iter()
                    .filter(|file| edited.contains(file))
                    .map(|file| file.display().to_string())
                    .collect();
                // A rebase needs a clean tree; the others only mind the files
                // they rewrite.
                preview.aside = match kind {
                    PreviewKind::Rebase => !edited.is_empty(),
                    PreviewKind::Reset => false,
                    _ => !preview.overlap.is_empty(),
                };
                self.preview_op = Some(preview);
                self.show_preview();
            }
            Err(error) => self.tell(Severity::Error, error.user_message()),
        }
    }

    /// The words that lead back to the preview whose changes `revision` are,
    /// while they are being looked at.
    pub(super) fn way_back(&self, revision: &str) -> Option<String> {
        let preview = self.preview_op.as_ref().filter(|p| p.viewing && p.range() == revision)?;
        Some(
            match preview.kind {
                PreviewKind::Merge => tr("Back to Merge"),
                PreviewKind::Rebase => tr("Back to Rebase"),
                PreviewKind::Reset => tr("Back to Reset"),
                PreviewKind::CherryPick => tr("Back to Cherry-Pick"),
            }
            .into(),
        )
    }

    /// Puts the preview into a dialog, as its options now stand.
    fn show_preview(&mut self) {
        let Some(open) = &mut self.preview_op else { return };
        open.viewing = false;
        let preview = open.clone();
        let here = self.head_name();
        let name = &preview.source;
        let label = match preview.kind {
            PreviewKind::Merge => (tr("Merge"), tr_with("Merge {source} into {here}", &[("source", name), ("here", &here)])),
            PreviewKind::Rebase => (tr("Rebase"), tr_with("Rebase {here} onto {source}", &[("source", name), ("here", &here)])),
            PreviewKind::Reset => (tr("Reset"), tr_with("Reset {here} to {source}", &[("source", &short(name)), ("here", &here)])),
            PreviewKind::CherryPick => (tr("Cherry-Pick"), tr_with("Cherry-pick {source} onto {here}", &[("source", &short(name)), ("here", &here)])),
        };
        let (label, title) = label;
        let mut parts = Vec::new();
        match preview.kind {
            PreviewKind::Reset => parts.push(match preview.mode {
                ResetMode::Hard => DialogPart::Verdict {
                    good: false,
                    head: tr("Changes are thrown away.").into(),
                    more: tr("Undo brings them back.").into(),
                },
                _ => DialogPart::Verdict { good: true, head: tr("No changes are lost.").into(), more: String::new() },
            }),
            _ => parts.push(match &preview.conflicts {
                Some(files) if files.is_empty() => DialogPart::Verdict {
                    good: true,
                    head: tr("No conflicts.").into(),
                    more: tr("A trial merge went through.").into(),
                },
                Some(files) => {
                    let first = files[0].display().to_string();
                    let head = match files.len() - 1 {
                        0 => tr_with("{file} will conflict.", &[("file", &first)]),
                        rest => tr_with("{file} and {count} more will conflict.", &[("file", &first), ("count", &rest.to_string())]),
                    };
                    DialogPart::Verdict { good: false, head, more: tr("Resolve it, or back out.").into() }
                }
                None => DialogPart::Note(tr("This Git cannot try the merge, so conflicts are not known.").into()),
            }),
        }
        let count = preview.commits.len();
        if count == 0 {
            let none = if preview.kind == PreviewKind::Merge { tr("Already up to date") } else { tr("No commits move") };
            parts.push(DialogPart::Note(none.into()));
        } else {
            let heading = match preview.kind {
                PreviewKind::Reset => counted(count, tr("1 commit leaves {here}"), tr("{count} commits leave {here}")),
                PreviewKind::Rebase => counted(count, tr("1 commit of yours is replayed"), tr("{count} commits of yours are replayed")),
                _ => counted(count, tr("1 commit comes in"), tr("{count} commits come in")),
            }
            .replace("{here}", &here);
            let shown = if preview.all { count } else { count.min(LISTED) };
            let more = (count > shown).then(|| {
                let words = tr_with("and {count} more", &[("count", &(count - shown).to_string())]);
                (words, Command::Git(self.in_shown(GitAct::PreviewOption(PreviewOption::ListAll))))
            });
            parts.push(DialogPart::List { heading, rows: preview.commits[..shown].to_vec(), more });
        }
        if !preview.files.is_empty() {
            parts.push(DialogPart::Note(counted(preview.files.len(), tr("1 file changes"), tr("{count} files change"))));
            if !preview.overlap.is_empty() {
                let files = preview.overlap.join(", ");
                let words = tr_with("You have uncommitted edits in {files}", &[("files", &files)]);
                parts.push(DialogPart::Warning(words));
            }
        }
        let option = |label: &str, why: &str, on: bool, radio: bool, option: PreviewOption| DialogPart::Choice {
            label: label.into(),
            why: why.into(),
            on,
            radio,
            command: Command::Git(self.in_shown(GitAct::PreviewOption(option))),
        };
        if preview.kind == PreviewKind::Reset {
            for (mode, why) in [
                (ResetMode::Soft, tr("keep the changes staged")),
                (ResetMode::Mixed, tr("keep them in the working tree")),
                (ResetMode::Hard, tr("drop them, and uncommitted edits to tracked files")),
            ] {
                parts.push(option(mode.flag(), why, preview.mode == mode, true, PreviewOption::Mode(mode)));
            }
        }
        if preview.kind == PreviewKind::Merge {
            parts.push(option("--no-ff", tr("always make a merge commit"), preview.no_ff, false, PreviewOption::NoFastForward));
            parts.push(option("--squash", tr("gather everything, to commit as one"), preview.squash, false, PreviewOption::Squash));
        }
        if preview.aside {
            parts.push(option(tr("Set my changes aside"), tr("stash before, restore after"), preview.keep, false, PreviewOption::SetAside));
        }
        let label = match preview.kind {
            PreviewKind::Reset => match preview.mode {
                ResetMode::Soft => tr("Reset --soft"),
                ResetMode::Hard => tr("Reset --hard"),
                _ => tr("Reset --mixed"),
            },
            _ => label,
        };
        // Refused by Git as things stand, so not offered.
        let blocked = (preview.aside && !preview.keep) || (preview.kind == PreviewKind::Merge && count == 0);
        let mut buttons = vec![(tr("Cancel"), Command::Dismiss)];
        if !blocked {
            buttons.push((label, Command::Git(self.in_shown(GitAct::Perform))));
        }
        let view = Command::Git(self.in_shown(GitAct::PreviewChanges));
        let selected = buttons.len() - 1;
        self.dialog = Some(Dialog {
            title,
            message: preview.subject.clone(),
            parts,
            link: (count > 0).then(|| (tr("View Changes"), view)),
            buttons,
            selected,
        });
    }

    fn perform_preview(&mut self) {
        let Some(preview) = self.preview_op.take() else { return };
        self.dialog = None;
        if self.unsaved_in_repository("Save or revert the open editor changes first") {
            return;
        }
        let waker = self.waker.clone();
        let Preview { kind, source, no_ff, squash, mode, aside, keep, .. } = preview;
        let stash = aside && keep;
        let here = self.head_name();
        let done = match kind {
            PreviewKind::Merge if squash => tr_with("Gathered {source}; commit to finish", &[("source", &source)]),
            PreviewKind::Merge => tr_with("Merged {source} into {here}", &[("source", &source), ("here", &here)]),
            PreviewKind::Rebase => tr_with("Rebased {here} onto {source}", &[("source", &source), ("here", &here)]),
            PreviewKind::Reset => tr_with("Reset {here} to {source}", &[("source", &short(&source)), ("here", &here)]),
            PreviewKind::CherryPick => tr_with("Cherry-picked {source}", &[("source", &short(&source))]),
        };
        self.git.run_undoable(waker, done, move |git, root| match kind {
            PreviewKind::Merge => moving_head(git, root, ResetMode::Keep, None, || git.merge_with(root, &source, no_ff, squash, stash)),
            PreviewKind::Rebase => moving_head(git, root, ResetMode::Keep, None, || git.rebase_onto(root, &source, stash)),
            PreviewKind::Reset => {
                let edits = (mode == ResetMode::Hard).then(|| git.stash_snapshot(root)).transpose()?.flatten();
                moving_head(git, root, mode, edits, || git.reset(root, &source, mode))
            }
            PreviewKind::CherryPick => moving_head(git, root, ResetMode::Keep, None, || {
                if stash {
                    git.stash_push(root, Some("before cherry-pick"), false, false)?;
                }
                git.cherry_pick(root, &source)?;
                if stash {
                    git.stash_pop(root)?;
                }
                Ok(())
            }),
        });
    }

    /// A pull or push that was turned down for a reason with a way round it
    /// says so on the notification line, with the ways to take; returns
    /// whether it did.
    pub(super) fn offer_way_round(&mut self, sync: Sync, error: &GitError) -> bool {
        let Some(root) = self.git.repository().map(|r| r.worktree_root.clone()) else { return false };
        let detail = error.detail.as_deref().unwrap_or_default().to_ascii_lowercase();
        let diverged = detail.contains("divergent") || detail.contains("not possible to fast-forward");
        let edited = self.git.entries.iter().filter(|e| e.group != ChangeGroup::Untracked).count();
        let (title, message, ways): (&str, String, Vec<(&'static str, &str)>) = match sync {
            Sync::Pull if error.kind == GitErrorKind::DirtyWorktree => (
                tr("Pull is blocked by your changes"),
                counted(edited, tr("1 file has uncommitted changes."), tr("{count} files have uncommitted changes.")),
                vec![(tr("Stash, Pull and Restore"), "aside")],
            ),
            Sync::Pull if diverged => (
                tr("Both sides have new commits"),
                tr("A merge joins them; a rebase replays yours on top.").into(),
                vec![(tr("Merge"), "merge"), (tr("Rebase"), "rebase")],
            ),
            Sync::Push if error.kind == GitErrorKind::NonFastForward => (
                tr("The remote has commits you do not"),
                tr("Bring them in first, or replace the remote branch.").into(),
                vec![(tr("Pull, then Push"), "pull-push"), (tr("Force with Lease…"), "force")],
            ),
            _ => return false,
        };
        let mut raise = Raise::new("app", "Git", Severity::Warning, title);
        raise.key = Some(WAY_KEY.into());
        raise.summary = message;
        raise.actions = ways
            .into_iter()
            .map(|(label, way)| {
                // The repository it was turned down in, whatever is shown later.
                let args = format!("way {way}\n{}", root.display());
                ActionRef::new("git::WayRound", label).with_args(args.into_bytes())
            })
            .collect();
        raise.actions.push(ActionRef::new("output::Show", tr("Show Command")).with_args(b"app:git".to_vec()));
        self.raise_notice(raise, Vec::new(), None);
        true
    }

    /// Writes what ran to the Output panel, and offers to undo what just did.
    pub(super) fn report_operations(&mut self) {
        let ran = std::mem::take(&mut self.git.ran);
        if !ran.is_empty() {
            let hub = crate::features::output::hub();
            let channel = ChannelId::new("app:git");
            hub.declare(&channel, "Git", Group::Application);
            for line in ran {
                hub.append(&channel, Level::Info, &format!("$ {line}"));
            }
        }
        let Some(id) = self.git.offer.take() else { return };
        let Some(title) = self.git.operations.iter().find(|one| one.id == id).map(|one| one.title.clone()) else { return };
        let mut raise = Raise::new("app", "Git", Severity::Info, title);
        raise.key = Some(UNDO_KEY.into());
        raise.actions = vec![ActionRef::new("git::Undo", tr("Undo")).with_args(format!("undo {id}").into_bytes())];
        self.raise_notice(raise, Vec::new(), None);
    }
}

/// The key of the one notification that offers to undo.
const UNDO_KEY: &str = "git-undo";
/// The key of the one notification that offers a way round a refusal.
pub(super) const WAY_KEY: &str = "git-way";

/// The words for one of something, or for `count` of them.
fn counted(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => one.to_owned(),
        _ => many.replace("{count}", &count.to_string()),
    }
}

/// A hash cut to what is read; a name is left whole.
fn short(revision: &str) -> String {
    let hash = revision.len() >= 40 && revision.bytes().all(|b| b.is_ascii_hexdigit());
    revision.chars().take(if hash { 8 } else { usize::MAX }).collect()
}
