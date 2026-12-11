//! The Changes list: groups, rows, hover tracking and the local-section renderer.

use super::*;
use crate::features::localization::tr;

/// What the Changes header needs beyond a plain section header.
pub(super) struct ChangesInfo {
    /// How much of what the list shows the next commit takes.
    pub(super) check: CheckState,
    /// Every file the box stands for, with whether it is new to Git.
    pub(super) files: Vec<(PathBuf, bool)>,
    pub(super) grouped: bool,
}

pub fn render(
    rect: UiRect,
    state: Binding,
    store: Snapshot,
    editor_focus: UiFocusHandle,
    commit_focus: UiFocusHandle,
    commit_id: UiId,
) -> Element {
    render_local(rect, state, store, editor_focus, commit_focus, commit_id)
}

/// The panel body when no repository is active: why there is none.
pub(super) fn unavailable_message(
    rect: UiRect,
    git: &crate::features::git::GitStoreSnapshot,
) -> Element {
    let message = if git.initializing {
        tr("Detecting Git and scanning repositories…").to_owned()
    } else {
        git.last_error.as_ref().map_or(
            tr("Open a Git repository to use Source Control.").to_owned(),
            |error| error.user_message(),
        )
    };
    text(
        UiRect::new(
            rect.left + 14.0,
            rect.top + 18.0,
            rect.right - 14.0,
            rect.top + 58.0,
        ),
        message,
        theme::sans(theme::c().text_dim, theme::UI_SIZE),
    )
    .into()
}

/// Every change as one list: conflicts first, then the rest by path. A file
/// with both staged and unstaged changes shows once, as unstaged.
pub(super) struct ChangeGroups {
    pub(super) kinds: std::collections::HashMap<PathBuf, u8>,
    pub(super) files: Vec<PathBuf>,
    /// Shift-click ranges stay inside one kind of change.
    pub(super) orders: std::collections::HashMap<u8, std::sync::Arc<Vec<PathBuf>>>,
}

impl ChangeGroups {
    pub(super) fn new(sections: Option<&[Vec<PathBuf>; 4]>) -> Self {
        let mut kinds: std::collections::HashMap<PathBuf, u8> = std::collections::HashMap::new();
        let mut files: Vec<PathBuf> = Vec::new();
        if let Some(sections) = sections {
            for filter in [CONFLICTS, UNSTAGED, UNTRACKED, STAGED] {
                for path in &sections[filter as usize] {
                    if !kinds.contains_key(path) {
                        kinds.insert(path.clone(), filter);
                        files.push(path.clone());
                    }
                }
            }
        }
        files.sort_by(|a, b| (kinds[a] != CONFLICTS, a).cmp(&(kinds[b] != CONFLICTS, b)));
        let orders = [CONFLICTS, STAGED, UNSTAGED, UNTRACKED]
            .into_iter()
            .map(|section| {
                let paths = files
                    .iter()
                    .filter(|path| kinds[*path] == section)
                    .cloned()
                    .collect::<Vec<_>>();
                (section, std::sync::Arc::new(paths))
            })
            .collect();
        Self {
            kinds,
            files,
            orders,
        }
    }

    /// How much of the list the next commit takes, and the files it can take.
    pub(super) fn commit_info(&self, app: &GitPanelState) -> ChangesInfo {
        let chosen = self
            .files
            .iter()
            .filter(|path| self.kinds[*path] != CONFLICTS)
            .map(|path| (path.clone(), self.kinds[path] == UNTRACKED))
            .collect::<Vec<_>>();
        let taken = chosen
            .iter()
            .filter(|(path, untracked)| {
                app.ui.commit_selection.choice(path, *untracked) == CommitChoice::Included
            })
            .count();
        let check = if chosen.is_empty() || taken == 0 {
            CheckState::Unchecked
        } else if taken == chosen.len() {
            CheckState::Checked
        } else {
            CheckState::Partial
        };
        ChangesInfo {
            check,
            files: chosen,
            grouped: app.ui.tree_view,
        }
    }
}

/// What the Changes list draws: rows that scroll, rows pinned over them, and
/// the rows the pointer can hover.
#[derive(Default)]
pub(super) struct ChangeListOut {
    pub(super) content: Vec<Element>,
    pub(super) sticky: Vec<Element>,
    /// In content coordinates (before scrolling).
    pub(super) hover_targets: Vec<(UiRect, GitHover)>,
}

/// Everything the rows of the Changes list read.
pub(super) struct ChangeListCx<'a> {
    pub(super) rect: UiRect,
    pub(super) content_rect: UiRect,
    pub(super) scroll: f32,
    pub(super) state: &'a Binding,
    pub(super) store: &'a Snapshot,
    pub(super) app: &'a GitPanelState,
    pub(super) frame: &'a crate::ui::git::commands::Frame,
    pub(super) repository: &'a RepositorySnapshot,
    pub(super) groups: &'a ChangeGroups,
    pub(super) editor_focus: &'a UiFocusHandle,
}

impl ChangeListCx<'_> {
    pub(super) fn folder_actions(&self, files: &[PathBuf]) -> u8 {
        folder_actions_section(files.iter().map(|path| self.groups.kinds[path]))
    }

    /// Folders scrolled past the top stay pinned there, parents last so they
    /// sit above a child sliding under them.
    pub(super) fn pin_folders(
        &self,
        rows: &[OwnedChangeRow],
        rows_top: f32,
        out: &mut ChangeListOut,
    ) {
        // Pinned rows are outside the scrolling clip, in viewport coordinates.
        let pinned_guides =
            TreeGuides::new(self.content_rect, 0.0, self.rect.left + 14.0, TREE_INDENT);
        for (index, top) in sticky_folders(rows, rows_top, self.content_rect.top, self.scroll) {
            let OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } = &rows[index]
            else {
                continue;
            };
            let row_rect = UiRect::new(
                self.rect.left,
                top,
                self.content_rect.right,
                top + CHANGE_ROW_H,
            );
            let actions = self.folder_actions(files);
            out.sticky.insert(
                0,
                pinned_guides.pinned(
                    panel(row_rect, VisualStyle::filled(theme::c().sidebar)).child(folder_row(
                        row_rect,
                        FolderSpec {
                            filter: CHANGES,
                            actions,
                            path,
                            label,
                            depth: *depth,
                            expanded: *expanded,
                            files: files.clone(),
                            hovered: false,
                            sticky: true,
                        },
                        self.state,
                        self.store,
                    )),
                    row_rect,
                    *depth,
                ),
            );
        }
    }

    pub(super) fn draw_row(&self, row: &OwnedChangeRow, row_rect: UiRect, out: &mut ChangeListOut) {
        match row {
            OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } => {
                let hover = GitHover::Folder(CHANGES, path.clone());
                let hovered = self.app.ui.hover.as_ref() == Some(&hover);
                out.hover_targets.push((row_rect, hover));
                out.content.push(folder_row(
                    row_rect,
                    FolderSpec {
                        filter: CHANGES,
                        actions: self.folder_actions(files),
                        path,
                        label,
                        depth: *depth,
                        expanded: *expanded,
                        files: files.clone(),
                        hovered,
                        sticky: false,
                    },
                    self.state,
                    self.store,
                ));
            }
            OwnedChangeRow::File { path, depth } => {
                let section = self.groups.kinds[path];
                let hover = GitHover::File(section, path.clone());
                let hovered = self.app.ui.hover.as_ref() == Some(&hover);
                out.hover_targets.push((row_rect, hover));
                // Every change shows against HEAD; a new file has nothing there.
                let target = match section {
                    UNTRACKED => DiffTarget::IndexToWorktree,
                    _ => DiffTarget::HeadToWorktree,
                };
                let active = [
                    self.frame.active_diff.as_ref(),
                    self.frame.active_diff_focus.as_ref(),
                ]
                .into_iter()
                .flatten()
                .any(|focus| {
                    focus.repository_root == self.repository.worktree_root
                        && focus.path == *path
                        && focus.target == target
                });
                out.content.push(file_row(
                    row_rect,
                    FileSpec {
                        path: path.clone(),
                        depth: *depth,
                        file_state: self.repository.files.get(path).cloned().unwrap_or_default(),
                        section,
                        target,
                        active,
                        hovered,
                        selected: self.app.ui.selection.contains(&(section, path.clone())),
                        check: self
                            .app
                            .ui
                            .commit_selection
                            .choice(path, section == UNTRACKED)
                            .check_state(),
                        order: self.groups.orders[&section].clone(),
                        repository_root: self.repository.worktree_root.clone(),
                    },
                    self.state.clone(),
                    self.store.clone(),
                    self.editor_focus.clone(),
                ));
            }
        }
    }

    /// The pinned header and, unless collapsed, the rows from `rows_top`.
    pub(super) fn draw_section(
        &self,
        rows: &[OwnedChangeRow],
        header_rect: UiRect,
        rows_top: f32,
        out: &mut ChangeListOut,
    ) -> Element {
        let collapsed = self.app.ui.collapsed_sections.contains(&CHANGES);
        let info = self.groups.commit_info(self.app);
        if !collapsed {
            self.draw_rows(rows, rows_top, out);
        }
        changes_header(header_rect, collapsed, info, self.state.clone())
    }

    /// Lays out the visible rows of the section from `rows_top`.
    pub(super) fn draw_rows(
        &self,
        rows: &[OwnedChangeRow],
        rows_top: f32,
        out: &mut ChangeListOut,
    ) {
        let visible = visible_rows_with_height(
            rows_top,
            self.content_rect.top + self.scroll,
            self.content_rect.bottom + self.scroll,
            rows.len(),
            CHANGE_ROW_H,
        );
        if self.app.ui.tree_view {
            self.pin_folders(rows, rows_top, out);
        }
        for index in visible.clone() {
            let row_y = rows_top + index as f32 * CHANGE_ROW_H;
            let row_rect = UiRect::new(
                self.rect.left,
                row_y,
                self.content_rect.right,
                row_y + CHANGE_ROW_H,
            );
            self.draw_row(&rows[index], row_rect, out);
        }
        if self.app.ui.tree_view {
            let guides = TreeGuides::new(
                self.content_rect,
                self.scroll,
                self.rect.left + 14.0,
                TREE_INDENT,
            );
            guides.append(
                &mut out.content,
                visible
                    .clone()
                    .map(|index| (rows_top + index as f32 * CHANGE_ROW_H, rows[index].depth())),
                rows_top + visible.end as f32 * CHANGE_ROW_H,
            );
        }
    }
}

/// One hit test per move finds the hovered row, so rows need no hover state of
/// their own and the pointer never leaves a stale highlight.
pub(super) fn track_change_hover(
    root: Element,
    state: Binding,
    worktree_root: PathBuf,
    area: UiRect,
    scroll: f32,
    targets: Vec<(UiRect, GitHover)>,
) -> Element {
    let clear_state = state.clone();
    let root = root.on_event_capture(UiEventKind::PointerMove, move |cx, payload| {
        let UiEventPayload::PointerMove { pointer } = payload else {
            return;
        };
        let point = pointer.point;
        let target = area.contains(point).then(|| {
            targets.iter().find_map(|(rect, hover)| {
                let visible = UiRect::new(
                    rect.left,
                    rect.top - scroll,
                    rect.right,
                    rect.bottom - scroll,
                );
                visible.contains(point).then_some((visible, hover))
            })
        });
        let target = target.flatten();
        let next = target.as_ref().map(|(_, hover)| (*hover).clone());
        let region = area.contains(point).then_some(ScrollRegion::Changes);
        let mut entered = false;
        state.try_update(|app| {
            let changed = app.ui.hover != next;
            if changed {
                entered = true;
                app.ui.clear_hover_cards();
            }
            app.ui.hover = next;
            let region_changed = app.ui.scroll_hover != region;
            app.ui.scroll_hover = region;
            changed || region_changed
        });
        if entered && let Some((anchor, hover)) = target {
            // The card is drawn in the window, not in this panel's space.
            let anchor = cx.window_rect(anchor);
            match hover {
                GitHover::Commit(oid) => {
                    state.dispatch(Command::HoverCommit {
                        root: worktree_root.clone(),
                        oid: oid.clone(),
                        anchor,
                    });
                }
                GitHover::Tag(name) => {
                    state.dispatch(Command::HoverTag {
                        root: worktree_root.clone(),
                        name: name.clone(),
                        anchor,
                    });
                }
                _ => {}
            }
        }
    });
    // Row buttons stop the moves they handle, so this clears only between them.
    crate::ui::git::hover::clear_on_move(root, &clear_state)
}

/// The Changes header stays put; only the rows below it scroll.
pub(super) fn header_and_rows(area: UiRect) -> (UiRect, UiRect) {
    let header = UiRect::new(
        area.left,
        (area.top + HEADER_TOP_PAD).min(area.bottom),
        area.right,
        (area.top + HEADER_TOP_PAD + SECTION_H).min(area.bottom),
    );
    (
        header,
        UiRect::new(area.left, header.bottom, area.right, area.bottom),
    )
}

pub(super) fn clean_message(rect: UiRect, content_rect: UiRect) -> Element {
    text(
        UiRect::new(
            rect.left + 16.0,
            content_rect.top + 8.0,
            rect.right - 12.0,
            content_rect.top + 34.0,
        ),
        tr("Working tree clean."),
        theme::sans(theme::c().text_ghost, 11.0),
    )
    .into()
}

/// The rows of a section's files, folded as the user left the folders.
pub(super) fn section_rows(files: &[PathBuf], app: &GitPanelState, key: u8) -> Vec<OwnedChangeRow> {
    owned_change_rows(files, app.ui.tree_view, &|path| {
        app.ui.change_collapsed.contains(&(key, path.to_path_buf()))
    })
}

pub(super) fn render_local(
    rect: UiRect,
    state: Binding,
    store: Snapshot,
    editor_focus: UiFocusHandle,
    commit_focus: UiFocusHandle,
    commit_id: UiId,
) -> Element {
    let app = state.get();
    let frame = state.frame();
    let resizing = frame.resizing;
    let git = store.get();
    let mut root = panel(rect, VisualStyle::filled(theme::c().sidebar));

    // A commit's diff on screen turns the panel into that commit's file list.
    if let Some(view) = frame.commit_changes.clone() {
        return render_commit_changes(rect, state, store, view, resizing);
    }
    let Some(repository) = git.active() else {
        return root
            .child(unavailable_message(rect, &git))
            .child(git_resize_handle(rect, state, resizing));
    };

    let groups = ChangeGroups::new(
        git.presentation
            .repositories
            .get(&repository.id)
            .map(|prepared| &prepared.sections),
    );
    let rows = section_rows(&groups.files, &app, CHANGES);
    let shown = !groups.files.is_empty();
    let collapsed = app.ui.collapsed_sections.contains(&CHANGES);
    let rows_height = if collapsed {
        0.0
    } else {
        rows.len() as f32 * CHANGE_ROW_H
    };
    let changes_height = LIST_TOP_PAD + if shown { rows_height + 10.0 } else { 0.0 };
    let (area_rect, prompt_rect) = drawer_regions(
        rect,
        changes_height,
        crate::features::git::operation::operation_text(repository.repository_state).is_some(),
        composer_progress(&app.ui),
    );
    let (header_rect, content_rect) = header_and_rows(area_rect);
    let max_scroll = (changes_height - content_rect.height()).max(0.0);
    let scroll = app.ui.scroll.clamp(0.0, max_scroll);
    let list = ChangeListCx {
        rect,
        content_rect,
        scroll,
        repository,
        app: &app,
        frame: &frame,
        state: &state,
        store: &store,
        groups: &groups,
        editor_focus: &editor_focus,
    };
    let mut out = ChangeListOut::default();
    let mut y = content_rect.top + LIST_TOP_PAD;
    let mut fixed_header = None;
    if shown {
        fixed_header = Some(list.draw_section(&rows, header_rect, y, &mut out));
        y += if collapsed { 0.0 } else { rows_height } + 10.0;
    } else {
        out.content.push(clean_message(rect, content_rect));
    }
    root = track_change_hover(
        root,
        state.clone(),
        repository.worktree_root.clone(),
        content_rect,
        scroll,
        out.hover_targets,
    );
    root = root.child(scroll_region(
        content_rect,
        out.content,
        y,
        scroll,
        max_scroll,
        state.clone(),
        ScrollRegion::Changes,
    ));
    // Pinned folders and the header sit above the rows that scroll beneath them.
    for element in out.sticky.into_iter().chain(fixed_header) {
        root = root.child(element);
    }
    root = root.child(crate::ui::git::drawer::composer(
        prompt_rect,
        state.clone(),
        store.clone(),
        commit_focus,
        commit_id,
    ));
    // Keep the header edge crisp and above scrolling rows and operation banners.
    root.child(git_resize_handle(rect, state, resizing))
}
