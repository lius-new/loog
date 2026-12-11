//! The commit-changes list: the files one commit touched, with their folders.

use super::*;

/// Folder collapse key of the commit changes list, apart from the repository's own.
pub(super) const COMMIT_CHANGES: u8 = 9;

/// The button that flips the changes list between a flat list and folders.
pub(super) fn group_toggle(toggle: UiRect, grouped: bool, state: &Binding) -> Element {
    let state = state.clone();
    panel(toggle, VisualStyle::default().radius(4.0))
        .key("git-group-by-folder")
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name(if grouped {
            crate::features::localization::tr("View as List")
        } else {
            crate::features::localization::tr("Group by Folder")
        }))
        .on_click(move || state.update(|app| app.ui.tree_view = !app.ui.tree_view))
        .child(crate::ui::drawer::drawer_icon(
            "git-group-icon",
            if grouped { "list-flat" } else { "list-tree" },
            theme::icon_rect(toggle),
            theme::c().text_muted,
        ))
}

/// What the commit's file list draws, in viewport or content coordinates as
/// each part needs.
#[derive(Default)]
pub(super) struct CommitListOut {
    pub(super) content: Vec<Element>,
    pub(super) sticky: Vec<Element>,
    pub(super) hover_targets: Vec<(UiRect, GitHover)>,
}

/// Everything the rows of a commit's file list read.
pub(super) struct CommitListCx<'a> {
    pub(super) rect: UiRect,
    pub(super) list: UiRect,
    pub(super) scroll: f32,
    pub(super) rows_top: f32,
    pub(super) rows: &'a [OwnedChangeRow],
    pub(super) kinds: std::collections::HashMap<PathBuf, ChangeKind>,
    pub(super) view: &'a crate::ui::git::commands::CommitChangesView,
    pub(super) app: &'a GitPanelState,
    pub(super) state: &'a Binding,
    pub(super) store: &'a Snapshot,
}

impl CommitListCx<'_> {
    pub(super) fn draw_rows(&self, out: &mut CommitListOut) {
        let visible = visible_rows_with_height(
            self.rows_top,
            self.list.top + self.scroll,
            self.list.bottom + self.scroll,
            self.rows.len(),
            CHANGE_ROW_H,
        );
        for index in visible.clone() {
            let row_y = self.rows_top + index as f32 * CHANGE_ROW_H;
            let row_rect =
                UiRect::new(self.rect.left, row_y, self.rect.right, row_y + CHANGE_ROW_H);
            self.draw_row(&self.rows[index], row_rect, out);
        }
        if self.app.ui.tree_view {
            TreeGuides::new(self.list, self.scroll, self.rect.left + 14.0, TREE_INDENT).append(
                &mut out.content,
                visible.clone().map(|index| {
                    (
                        self.rows_top + index as f32 * CHANGE_ROW_H,
                        self.rows[index].depth(),
                    )
                }),
                self.rows_top + visible.end as f32 * CHANGE_ROW_H,
            );
            self.pin_folders(out);
        }
    }

    pub(super) fn draw_row(&self, row: &OwnedChangeRow, row_rect: UiRect, out: &mut CommitListOut) {
        let hover = match row {
            OwnedChangeRow::Folder { path, .. } => GitHover::Folder(COMMIT_CHANGES, path.clone()),
            OwnedChangeRow::File { path, .. } => {
                GitHover::CommitFile(self.view.revision.clone(), path.clone())
            }
        };
        let hovered = self.app.ui.hover.as_ref() == Some(&hover);
        out.hover_targets.push((
            UiRect::new(
                row_rect.left,
                row_rect.top - self.scroll,
                row_rect.right,
                row_rect.bottom - self.scroll,
            ),
            hover,
        ));
        out.content.push(match row {
            OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } => folder_row(
                row_rect,
                FolderSpec {
                    filter: COMMIT_CHANGES,
                    actions: STAGED,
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
            ),
            OwnedChangeRow::File { path, depth } => commit_file_row(
                row_rect,
                path.clone(),
                *depth,
                self.kinds
                    .get(path)
                    .copied()
                    .unwrap_or(ChangeKind::Modified),
                hovered,
                self.view,
                self.state,
            ),
        });
    }

    /// Folders scrolled past the top stay pinned there.
    pub(super) fn pin_folders(&self, out: &mut CommitListOut) {
        // Pinned rows are outside the scrolling clip, in viewport coordinates.
        let pinned_guides = TreeGuides::new(self.list, 0.0, self.rect.left + 14.0, TREE_INDENT);
        let mut pinned = 0;
        for (index, top) in sticky_folders(self.rows, self.rows_top, self.list.top, self.scroll) {
            let OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } = &self.rows[index]
            else {
                continue;
            };
            let row_rect = UiRect::new(self.rect.left, top, self.rect.right, top + CHANGE_ROW_H);
            let hover = GitHover::Folder(COMMIT_CHANGES, path.clone());
            let hovered = self.app.ui.hover.as_ref() == Some(&hover);
            // Match the pinned layers below: parents paint last, above their children.
            out.hover_targets
                .insert(out.hover_targets.len() - pinned, (row_rect, hover));
            pinned += 1;
            out.sticky.insert(
                0,
                pinned_guides.pinned(
                    panel(row_rect, VisualStyle::filled(theme::c().sidebar)).child(folder_row(
                        row_rect,
                        FolderSpec {
                            filter: COMMIT_CHANGES,
                            actions: STAGED,
                            path,
                            label,
                            depth: *depth,
                            expanded: *expanded,
                            files: files.clone(),
                            hovered,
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
}

/// The commit, its subject once known, and the repository when it is not the
/// one the panel otherwise follows.
pub(super) fn commit_changes_title(
    app: &GitPanelState,
    git: &crate::features::git::GitStoreSnapshot,
    view: &crate::ui::git::commands::CommitChangesView,
) -> String {
    let mut title = crate::features::git::diff_document::short_oid(&view.revision).to_owned();
    if let Some(Ok(details)) = app.model.commit_detail(&view.revision)
        && let Some(subject) = details.message.lines().next()
    {
        title.push_str("  ");
        title.push_str(subject);
    }
    if git
        .active()
        .is_some_and(|repository| repository.worktree_root != view.root)
        && let Some(name) = view.root.file_name()
    {
        title.push_str("  ·  ");
        title.push_str(&name.to_string_lossy());
    }
    title
}

/// The title strip of the commit's file list, with its group toggle.
pub(super) fn commit_changes_header(
    header_rect: UiRect,
    title: String,
    grouped: bool,
    state: &Binding,
) -> [Element; 2] {
    let c = theme::c();
    let toggle = UiRect::new(
        header_rect.right - 30.0,
        header_rect.top + 1.0,
        header_rect.right - 6.0,
        header_rect.bottom - 1.0,
    );
    let strip = panel(header_rect, VisualStyle::filled(c.sidebar))
        .key("git-commit-changes-header")
        .semantics(Semantics::new(SemanticRole::Group).name("Commit changes"))
        .child(
            clip(
                UiRect::new(
                    header_rect.left + 12.0,
                    header_rect.top,
                    toggle.left - 6.0,
                    header_rect.bottom,
                ),
                0.0,
                0.0,
            )
            .child(text(
                UiRect::new(
                    header_rect.left + 12.0,
                    header_rect.top,
                    header_rect.left + 4000.0,
                    header_rect.bottom,
                ),
                title,
                theme::sans(c.text_soft, 12.0),
            )),
        );
    [strip, group_toggle(toggle, grouped, state)]
}

/// Hover follows the pointer over the rows, last drawn first.
pub(super) fn track_commit_hover(
    root: Element,
    state: Binding,
    list: UiRect,
    hover_targets: Vec<(UiRect, GitHover)>,
) -> Element {
    let clear_state = state.clone();
    let root = root.on_event_capture(UiEventKind::PointerMove, move |_cx, payload| {
        let UiEventPayload::PointerMove { pointer } = payload else {
            return;
        };
        let inside = list.contains(pointer.point);
        let region = inside.then_some(ScrollRegion::CommitChanges);
        let next = if inside {
            hover_targets
                .iter()
                .rev()
                .find(|(rect, _)| rect.contains(pointer.point))
                .map(|(_, hover)| hover.clone())
        } else {
            None
        };
        state.try_update(|app| {
            let changed = app.ui.hover != next || app.ui.scroll_hover != region;
            if app.ui.hover != next {
                app.ui.clear_hover_cards();
            }
            app.ui.hover = next;
            app.ui.scroll_hover = region;
            changed
        });
    });
    // Row buttons stop the moves they handle, so this clears only between them.
    crate::ui::git::hover::clear_on_move(root, &clear_state)
}

/// The left panel while a commit's diff is on screen: that commit's files, to
/// browse only. There are no checkboxes, commit box or discard here; a click
/// scrolls the diff to the file.
pub(super) fn render_commit_changes(
    rect: UiRect,
    state: Binding,
    store: Snapshot,
    view: crate::ui::git::commands::CommitChangesView,
    resizing: bool,
) -> Element {
    let app = state.get();
    let git = store.get();
    let header_rect = UiRect::new(
        rect.left,
        (rect.top + HEADER_TOP_PAD).min(rect.bottom),
        rect.right,
        (rect.top + HEADER_TOP_PAD + SECTION_H).min(rect.bottom),
    );
    let list = UiRect::new(rect.left, header_rect.bottom, rect.right, rect.bottom);
    let files = view
        .files
        .iter()
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    let rows = section_rows(&files, &app, COMMIT_CHANGES);
    let rows_top = list.top + LIST_TOP_PAD;
    let content_bottom = rows_top + rows.len() as f32 * CHANGE_ROW_H + 10.0;
    let max_scroll = (content_bottom - list.bottom).max(0.0);
    let scroll = app.ui.commit_view_scroll.clamp(0.0, max_scroll);
    let cx = CommitListCx {
        rect,
        list,
        scroll,
        rows_top,
        rows: &rows,
        kinds: view
            .files
            .iter()
            .map(|(path, kind)| (path.clone(), *kind))
            .collect(),
        view: &view,
        app: &app,
        state: &state,
        store: &store,
    };
    let mut out = CommitListOut::default();
    cx.draw_rows(&mut out);
    let CommitListOut {
        content,
        sticky,
        hover_targets,
    } = out;
    let mut root = track_commit_hover(
        panel(rect, VisualStyle::filled(theme::c().sidebar)),
        state.clone(),
        list,
        hover_targets,
    )
    .child(scroll_region(
        list,
        content,
        content_bottom,
        scroll,
        max_scroll,
        state.clone(),
        ScrollRegion::CommitChanges,
    ));
    for element in sticky {
        root = root.child(element);
    }
    let title = commit_changes_title(&app, &git, &view);
    for element in commit_changes_header(header_rect, title, app.ui.tree_view, &state) {
        root = root.child(element);
    }
    root.child(git_resize_handle(rect, state, resizing))
}

// A file of the commit shown in the left panel.
pub(super) fn commit_file_row(
    rect: UiRect,
    path: PathBuf,
    depth: usize,
    kind: ChangeKind,
    hovered: bool,
    view: &crate::ui::git::commands::CommitChangesView,
    state: &Binding,
) -> Element {
    let indent = depth as f32 * TREE_INDENT;
    let key = format!("commit-file-{}", path.display());
    let click_state = state.clone();
    let (pane, root) = (view.pane, view.root.clone());
    let click_path = path.clone();
    Element::new(move |cx| {
        let style = if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        };
        UiElement::panel(cx.id, rect, style).children(cx.children)
    })
    .key(key.clone())
    .event_policy(EventPolicy::INTERACTIVE)
    .cursor(CursorIcon::Pointer)
    .semantics(Semantics::new(SemanticRole::Button).name(format!("Show {}", path.display())))
    .on_click(move || {
        click_state.dispatch(Command::FocusCommitFile {
            pane,
            root: root.clone(),
            path: click_path.clone(),
        });
    })
    .child(crate::ui::drawer::drawer_icon(
        UiId::owned(format!("{key}-file-icon")),
        crate::ui::file_icons::icon_for_file(
            &path.file_name().unwrap_or_default().to_string_lossy(),
        ),
        UiRect::new(
            rect.left + 10.0 + indent,
            rect.top + (rect.height() - 16.0) / 2.0,
            rect.left + 26.0 + indent,
            rect.top + (rect.height() + 16.0) / 2.0,
        ),
        theme::c().text_muted,
    ))
    .child(change_path_label(
        UiRect::new(
            rect.left + 32.0 + indent,
            rect.top,
            rect.right - 30.0,
            rect.bottom,
        ),
        &path,
        depth == 0,
        kind,
    ))
    .child(text(
        UiRect::new(rect.right - 26.0, rect.top, rect.right - 8.0, rect.bottom),
        kind.indicator(),
        theme::mono(change_color(kind), 10.0),
    ))
}

/// The rows of a list of changed files, as owned values the renderer can keep.
pub(super) fn owned_change_rows(
    files: &[PathBuf],
    grouped: bool,
    collapsed: &dyn Fn(&Path) -> bool,
) -> Vec<OwnedChangeRow> {
    change_rows(files, grouped, collapsed)
        .into_iter()
        .map(|row| match row {
            ChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            } => OwnedChangeRow::Folder {
                path,
                label,
                depth,
                expanded,
                files,
            },
            ChangeRow::File { path, depth } => OwnedChangeRow::File {
                path: path.clone(),
                depth,
            },
        })
        .collect()
}
