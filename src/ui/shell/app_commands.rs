//! Commands for what the window otherwise offers to the pointer: files, the file
//! tree, source control, terminals, panels and the extensions page.

use super::pick::PickItem;
use super::git_panel::GitAct;
use super::terminal::TerminalAct;
use super::*;
use loog_editor_core::commands::{self as core, Command as Editing};
use loog_editor_core::text::Selection;
use crate::domain::notification_center::Severity;
use crate::features::git::ChangeGroup;
use crate::features::git::ConflictSide;
use crate::features::keys::actions::Action as A;
use crate::features::language_service::reply;
use crate::features::localization::tr;
use crate::features::providers::Feature;
use crate::ui::extensions_binding::Action as Extension;
use crate::ui::palette::{self, Choice, Item, Palette};

impl Shell {
    /// Whether the command was one of these.
    pub(super) fn app_command(&mut self, action: Action) -> bool {
        match action {
            A::Copy => self.run(Command::Copy(false)),
            A::Cut => self.run(Command::Copy(true)),
            A::Paste => self.run(Command::Paste),
            A::OpenSourceControl => self.open_source_control(),
            A::ShowExtensions => self.open_extensions(),
            A::ReloadExtensions => {
                if let Some(services) = &self.language.services {
                    services.reload_extensions();
                }
                self.serve();
            }
            A::MarkdownOpenSource if self.reading() => self.open_source(),
            A::MarkdownOpenSource => {}
            A::MarkdownPreviewToSide => self.preview_to_side(),
            A::GitCommit => self.commit(),

            A::OpenFolder => self.run(Command::OpenFolder),
            A::OpenFile => self.run(Command::OpenFiles),
            A::NewFile => self.run(Command::NewFile),
            A::AddFolder => self.run(Command::AddFolder),
            A::RemoveFolder => match self.tree_target() {
                Some(path) if self.explorer.roots().contains(&path) => {
                    self.run(Command::RemoveFolder(path))
                }
                _ => self.tell(
                    Severity::Info,
                    tr("Select a workspace folder in the file tree first"),
                ),
            },
            A::OpenRecent => self.list_recent(),
            A::QuickOpen => self.open_quick(),
            A::Quit => self.run(Command::Quit),
            A::SaveAs => self.run(Command::SaveAs),
            A::SaveAll => self.save_every(),
            A::ReplaceInFiles => {
                self.open_search();
                self.search.replace_open = true;
                self.focus = Focus::SearchReplace;
            }
            A::ReopenClosedItem => self.reopen_closed(),
            A::CloseAllItems => self.close_all(self.workspace.active_pane()),
            A::CloseAllPanesItems => {
                for pane in self.workspace.core.pane_ids() {
                    // One question at a time.
                    if self.dialog.is_none() {
                        self.close_all(pane);
                    }
                }
            }
            A::FocusFirstPane => self.focus_pane(0),
            A::FocusSecondPane => self.focus_pane(1),
            A::FocusThirdPane => self.focus_pane(2),
            A::SelectLine => self.select_line(),
            A::SelectAllOccurrences => {
                self.edit(|editor| {
                    let mut count = 0;
                    loop {
                        crate::app::multicursor::select_next(editor);
                        let now = editor.selections().len();
                        // The first step only takes the word under the caret.
                        if now == count {
                            break;
                        }
                        count = now;
                    }
                });
            }
            A::InsertLineBelow => self.insert_line(false),
            A::InsertLineAbove => self.insert_line(true),
            A::IndentLines => self.indent_lines(),
            A::OutdentLines => self.run(Command::Do(A::Backtab)),

            A::GoToLine => self.prompt_name(files::Naming::Line),

            A::ExplorerNewFile => self.name_in_folder(files::Naming::File),
            A::ExplorerNewFolder => self.name_in_folder(files::Naming::Folder),
            A::ExplorerCut => self.with_target(|path| Command::Clip(path, true)),
            A::ExplorerCopy => self.with_target(|path| Command::Clip(path, false)),
            A::ExplorerPaste => {
                if let Some(folder) = self.tree_folder() {
                    self.run(Command::PasteInto(folder));
                }
            }
            A::ExplorerRename => {
                self.with_target(|path| Command::Name(files::Naming::Rename(path)))
            }
            A::ExplorerDelete => self.with_target(Command::Delete),
            A::ExplorerCopyPath => {
                self.with_target(|path| Command::CopyText(path.display().to_string()))
            }
            A::ExplorerCopyRelativePath => {
                if let Some(path) = self.tree_target() {
                    let inside = self
                        .explorer
                        .roots()
                        .iter()
                        .find_map(|root| path.strip_prefix(root).ok());
                    let text = inside.unwrap_or(&path).display().to_string();
                    self.run(Command::CopyText(text));
                }
            }
            A::ExplorerReveal => self.with_target(Command::Reveal),
            A::ExplorerOpenTerminal => {
                if let Some(folder) = self.tree_folder() {
                    self.run(Command::TerminalAt(folder));
                }
            }
            A::ExplorerRefresh => self.run(Command::RefreshTree),
            A::ExplorerRevealActive => {
                if let Some(path) = self.workspace.active_path().map(Path::to_path_buf) {
                    self.run(Command::RevealInTree(path));
                    self.focus = Focus::Tree;
                }
            }

            A::GitFetch => self.git_sync(Sync::Fetch),
            A::GitPull => self.git_sync(Sync::Pull),
            A::GitPush => self.git_sync(Sync::Push),
            A::GitSwitchBranch => self.open_hub(),
            A::GitSwitchRepository => self.open_repositories(),
            A::GitStash => self.git_act(GitAct::StashAll),
            A::GitUndoCommit => self.git_act(GitAct::Undo),
            A::GitToggleAmend => self.git_act(GitAct::ToggleAmend),
            A::GitToggleAll => self.tick_all(),
            A::GitToggleBlame => self.blame_column = !self.blame_column,
            A::GitToggleFile
            | A::GitDiscard
            | A::GitOpenChanges
            | A::GitAcceptCurrent
            | A::GitAcceptIncoming
            | A::GitMarkResolved => self.on_change(action),

            A::DiffNextChange => self.step_change(self.workspace.active_pane(), true),
            A::DiffPreviousChange => self.step_change(self.workspace.active_pane(), false),
            A::DiffToggleLayout => self.set_diff_layout(!self.git.split),

            A::TerminalNew => self.new_terminal(),
            A::TerminalSplit | A::TerminalClose | A::TerminalRename | A::TerminalClear => {
                let Some(id) = self.terminals.model.active_id() else {
                    self.tell(Severity::Info, tr("No terminal is open"));
                    return true;
                };
                self.run_terminal(match action {
                    A::TerminalSplit => TerminalAct::Split(id),
                    A::TerminalClose => TerminalAct::Close(id),
                    A::TerminalRename => TerminalAct::Rename(id),
                    _ => TerminalAct::Clear(id),
                });
            }
            A::TerminalNext => self.step_terminal(1),
            A::TerminalPrevious => self.step_terminal(-1),
            A::TerminalMaximize => self.terminals.maximized = !self.terminals.maximized,
            A::TerminalStop => {
                self.terminal_write(&[3]);
            }

            A::OutputClear => self.dock_click(dock::DockHit::ClearOutput),
            A::OutlineExpandAll => self.press_outline(outline::OutlineHit::ExpandAll),
            A::OutlineCollapseAll => self.press_outline(outline::OutlineHit::CollapseAll),
            A::OutlineSort => self.press_outline(outline::OutlineHit::Sort),

            A::SelectIndentation => self.status_menu(StatusPart::Indent),
            A::SelectEncoding => self.status_menu(StatusPart::Encoding),
            A::SelectLineEnding => self.status_menu(StatusPart::LineEnding),
            A::SelectLanguage => self.status_menu(StatusPart::Language),

            A::ExtensionToggle | A::ExtensionInstall | A::ExtensionUninstall => {
                self.on_extension(action)
            }
            _ => return false,
        }
        true
    }

    /// What a command on the file tree works on: the row chosen there, or else
    /// the file in front.
    fn tree_target(&self) -> Option<PathBuf> {
        let chosen = self
            .explorer
            .selected
            .clone()
            .filter(|_| self.focus == Focus::Tree);
        chosen
            .or_else(|| self.workspace.active_path().map(Path::to_path_buf))
            .or_else(|| self.explorer.selected.clone())
    }

    fn tree_folder(&self) -> Option<PathBuf> {
        let path = self
            .tree_target()
            .or_else(|| self.explorer.root().map(Path::to_path_buf))?;
        if path.is_dir() {
            Some(path)
        } else {
            path.parent().map(Path::to_path_buf)
        }
    }

    fn with_target(&mut self, command: impl FnOnce(PathBuf) -> Command) {
        match self.tree_target() {
            Some(path) => self.run(command(path)),
            None => self.tell(Severity::Info, tr("Select a file or folder first")),
        }
    }

    fn name_in_folder(&mut self, naming: fn(PathBuf) -> files::Naming) {
        match self.tree_folder() {
            Some(folder) => self.prompt_name(naming(folder)),
            None => self.tell(Severity::Info, tr("Open a folder or a file first")),
        }
    }

    fn save_every(&mut self) {
        let dirty: Vec<FileId> = self
            .workspace
            .core
            .documents
            .iter()
            .filter(|(id, document)| document.is_dirty() && !self.workspace.is_untitled(**id))
            .map(|(id, _)| *id)
            .collect();
        for id in dirty {
            self.save_document(id);
        }
    }

    /// Closes a tab, remembering its file so it can be opened again.
    pub(super) fn close_item(&mut self, pane: PaneId, view: ViewId) {
        let path = self
            .workspace
            .view_document(view)
            .and_then(|id| self.workspace.core.documents.get(&id))
            .and_then(|document| document.meta.local_path().map(Path::to_path_buf));
        self.workspace.close_item(pane, view);
        if let Some(path) = path {
            self.closed.push(path);
        }
    }

    fn reopen_closed(&mut self) {
        while let Some(path) = self.closed.pop() {
            let open = self.workspace.core.documents.values().any(|d| d.meta.local_path() == Some(path.as_path()));
            if !open && path.is_file() {
                self.open_path(path, OpenMode::Permanent);
                return;
            }
        }
        self.tell(Severity::Info, tr("No closed tab to reopen"));
    }

    fn close_all(&mut self, pane: PaneId) {
        let views = self.workspace.core.pane(pane).map(|p| p.items().to_vec()).unwrap_or_default();
        if !views.is_empty() {
            self.run(Command::CloseTabs(pane, views));
        }
    }

    fn focus_pane(&mut self, index: usize) {
        if let Some(pane) = self.workspace.core.pane_ids().get(index).copied() {
            self.workspace.core.activate_pane(pane);
            self.focus = Focus::Text;
        }
    }

    fn select_line(&mut self) {
        self.edit(|editor| {
            let range = editor.selection().unwrap_or(editor.cursor()..editor.cursor());
            let start = editor.line_start(editor.line_of(range.start));
            let text = editor.buffer().text();
            let end = text[range.end..].find('\n').map_or(text.len(), |at| range.end + at + 1);
            editor.set_selection(Selection::spanning(start, end));
        });
    }

    fn insert_line(&mut self, above: bool) {
        self.edit(|editor| {
            let line = editor.line_of(editor.cursor());
            if above && line == 0 {
                editor.set_selection(Selection::caret(0));
                core::apply(editor, Editing::Enter);
                editor.set_selection(Selection::caret(0));
                return;
            }
            let at = editor.line_end(if above { line - 1 } else { line });
            editor.set_selection(Selection::caret(at));
            core::apply(editor, Editing::Enter);
        });
    }

    fn indent_lines(&mut self) {
        self.edit(|editor| {
            if editor.selection().is_some() || editor.has_secondary() {
                core::apply(editor, Editing::Indent(false));
                return;
            }
            let cursor = editor.cursor();
            let line = editor.line_of(cursor);
            let (start, end) = (editor.line_start(line), editor.line_end(line));
            if start == end {
                core::apply(editor, Editing::Indent(false));
                return;
            }
            let length = editor.buffer().text().len();
            editor.set_selection(Selection::spanning(start, end));
            core::apply(editor, Editing::Indent(false));
            let added = editor.buffer().text().len() - length;
            editor.set_selection(Selection::caret(cursor + added));
        });
    }

    fn list_recent(&mut self) {
        let items: Vec<Item> = self
            .recents
            .list
            .entries()
            .iter()
            .map(|entry| Item {
                category: String::new(),
                title: entry.label.clone(),
                detail: String::new(),
                shortcut: String::new(),
                choice: Choice::Recent(entry.id()),
            })
            .collect();
        if items.is_empty() {
            self.tell(Severity::Info, tr("Nothing was opened before"));
        } else {
            self.palette = Some(Palette::new(items, tr("Open Recent")));
        }
    }

    pub(super) fn open_quick(&mut self) {
        match self.explorer.root() {
            Some(root) => {
                self.palette = Some(Palette::new(palette::files(root), tr("Type a file name")))
            }
            None => self.tell(Severity::Info, tr("Open a folder or a file first")),
        }
    }

    /// The entry of the file a source control command is about: the one picked in
    /// the list, or else the file in front.
    fn current_change(&self) -> Option<usize> {
        let root = self.git.repository()?.worktree_root.clone();
        let picked = self.git.picked.iter().next().cloned();
        let front = self.workspace.active_path().map(Path::to_path_buf);
        let same = |a: &Path, b: &Path| {
            a == b
                || a.canonicalize()
                    .ok()
                    .zip(b.canonicalize().ok())
                    .is_some_and(|(a, b)| a == b)
        };
        self.git.entries.iter().position(|entry| {
            let path = &entry.request.path;
            match (&front, &picked) {
                (Some(front), _) if self.focus != Focus::Commit => same(&root.join(path), front),
                (_, Some(picked)) => path == picked,
                (Some(front), None) => same(&root.join(path), front),
                (None, None) => false,
            }
        })
    }

    fn on_change(&mut self, action: Action) {
        // Away from the list, the file in front says which repository is meant.
        if self.focus != Focus::Commit
            && let Some(root) = self.workspace.active_path().and_then(|path| self.git.root_of(path))
        {
            self.choose_repository(&root);
        }
        let Some(at) = self.current_change() else {
            self.tell(Severity::Info, tr("The current file has no changes"));
            return;
        };
        let entry = &self.git.entries[at];
        let (path, conflicted) = (
            entry.request.path.clone(),
            entry.group == ChangeGroup::Conflicts,
        );
        match action {
            A::GitToggleFile => self.tick_change(at),
            A::GitDiscard => self.git_act(GitAct::Discard(vec![path])),
            A::GitOpenChanges => self.git_act(GitAct::Diff(path)),
            _ if !conflicted => self.tell(Severity::Info, tr("The current file has no conflicts")),
            A::GitAcceptCurrent => self.git_act(GitAct::Resolve(path, ConflictSide::Ours)),
            A::GitAcceptIncoming => self.git_act(GitAct::Resolve(path, ConflictSide::Theirs)),
            _ => self.git_act(GitAct::MarkResolved(path)),
        }
    }

    fn step_terminal(&mut self, by: isize) {
        let ids: Vec<u64> = self
            .terminals
            .model
            .tabs()
            .iter()
            .map(|tab| tab.id())
            .collect();
        let Some(active) = self.terminals.model.active_id() else {
            return;
        };
        let Some(at) = ids.iter().position(|id| *id == active) else {
            return;
        };
        let next = (at as isize + by).rem_euclid(ids.len() as isize) as usize;
        self.run_terminal(TerminalAct::Show(ids[next]));
    }

    fn on_extension(&mut self, action: Action) {
        use extensions_page::ExtensionHit;
        let page = &self.pages.extensions;
        let chosen = page.selected.as_ref().and_then(|id| page.entry(id));
        let Some(enabled) =
            chosen.map(|entry| entry.installed.as_ref().is_some_and(|it| it.enabled))
        else {
            self.open_extensions();
            self.tell(
                Severity::Info,
                tr("Choose an extension on the Extensions page first"),
            );
            return;
        };
        let act = match action {
            A::ExtensionToggle if enabled => Extension::Disable,
            A::ExtensionToggle => Extension::Enable,
            A::ExtensionInstall => Extension::Install,
            _ => Extension::Uninstall,
        };
        self.extensions_click(ExtensionHit::Act(act));
    }

    /// Searches the symbols of the workspace for `query`.
    pub(super) fn find_workspace_symbols(&mut self, query: &str) {
        let pane = self.workspace.active_pane();
        let offset = self
            .workspace
            .editor(pane)
            .map_or(0, |editor| editor.cursor());
        let extra = serde_json::json!({ "query": query });
        match self.question_with(Feature::WorkspaceSymbol, pane, offset, |spec| {
            spec.extra(extra)
        }) {
            Some(question) => self.language.symbol_query = Some(question),
            None => self.tell(Severity::Info, tr("No language service for this file")),
        }
    }

    pub(super) fn poll_workspace_symbols(&mut self) -> bool {
        let Some(question) = &self.language.symbol_query else {
            return false;
        };
        let progress = question.handle.poll();
        if !progress.finished {
            return false;
        }
        self.language.symbol_query = None;
        let mut items = Vec::new();
        for part in progress.usable(Feature::WorkspaceSymbol) {
            for symbol in part.value.as_array().into_iter().flatten() {
                let Some(name) = symbol.get("name").and_then(|name| name.as_str()) else {
                    continue;
                };
                let Some(location) = symbol.get("location") else {
                    continue;
                };
                let found = reply::locations(location, part.encoding).into_iter().next();
                let Some((path, span)) =
                    found.and_then(|l| Some((l.resource.local_path()?.to_path_buf(), l.span)))
                else {
                    continue;
                };
                items.push(PickItem {
                    label: name.to_owned(),
                    detail: format!("{}:{}", file_name(&path), span.start.line + 1),
                    badge: "",
                    faint: false,
                    under: None,
                    choice: Some(Choice::Location(path, span)),
                });
            }
        }
        self.found_workspace_symbols(items);
        true
    }
}
