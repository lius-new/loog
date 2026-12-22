//! Rows of the history list: commits, their files and the date columns.

use super::*;
use crate::ui::components::item;

/// Width of the history list's author and time columns.
pub(crate) const AUTHOR_W: f32 = 96.0;
pub(crate) const TIME_W: f32 = 72.0;
pub(super) const COLUMN_GAP: f32 = 12.0;

/// Where the author column starts, counted back from the row's right edge.
pub(crate) fn author_left(right: f32) -> f32 {
    right - 12.0 - TIME_W - COLUMN_GAP - AUTHOR_W
}

/// How long ago `timestamp` (Unix seconds) was, for the history's time column.
pub(crate) fn relative_time(timestamp: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    let seconds = (now - timestamp).max(0);
    let (value, unit) = match seconds {
        0..=59 => return "just now".to_owned(),
        60..=3599 => (seconds / 60, "min"),
        3600..=86_399 => (seconds / 3600, "h"),
        86_400..=2_591_999 => (seconds / 86_400, "d"),
        2_592_000..=31_535_999 => (seconds / 2_592_000, "mo"),
        _ => (seconds / 31_536_000, "y"),
    };
    format!("{value} {unit} ago")
}

/// What the three kinds of history row share.
pub(super) struct HistoryRowFrame<'a> {
    pub(super) rect: UiRect,
    /// Where the row's text starts, right of the graph lane.
    pub(super) content: UiRect,
    pub(super) background: VisualStyle,
    pub(super) hovered: bool,
    pub(super) columns: bool,
    pub(super) repository: &'a std::path::Path,
    pub(super) state: &'a Binding,
}

/// What a history row acts through: the repository, the state binding and the editor's focus.
pub(crate) struct HistoryHost<'a> {
    pub repository: &'a std::path::Path,
    pub state: &'a Binding,
    pub editor_focus: &'a UiFocusHandle,
}

pub(crate) fn history_row(
    rect: UiRect,
    row: &HistoryRow,
    hovered: bool,
    columns: bool,
    graph: crate::ui::git::history_graph::RenderedRow,
    host: HistoryHost<'_>,
) -> Element {
    let HistoryHost {
        repository,
        state,
        editor_focus,
    } = host;
    let content = UiRect::new(
        rect.left + graph.width + 6.0,
        rect.top,
        rect.right,
        rect.bottom,
    );
    let background = if hovered || matches!(row, HistoryRow::Commit(_, true)) {
        VisualStyle::filled(theme::c().surface)
    } else {
        VisualStyle::default()
    };
    let frame = HistoryRowFrame {
        rect,
        content,
        background,
        hovered,
        columns,
        repository,
        state,
    };
    match row {
        HistoryRow::Message(message) => history_message_row(&frame, message, graph),
        HistoryRow::Commit(commit, open) => history_commit_row(&frame, commit, *open, graph),
        HistoryRow::File { oid, kind, path } => {
            history_file_row(&frame, oid, *kind, path, graph, editor_focus)
        }
    }
}

pub(super) fn history_message_row(
    frame: &HistoryRowFrame,
    message: &str,
    graph: crate::ui::git::history_graph::RenderedRow,
) -> Element {
    let (rect, content) = (frame.rect, frame.content);
    panel(rect, VisualStyle::default())
        .child(graph.element)
        .child(text(
            UiRect::new(content.left, rect.top, rect.right - 12.0, rect.bottom),
            message.to_owned(),
            theme::mono(theme::c().text_ghost, theme::SMALL),
        ))
}

/// A commit's click toggles its files; a right press opens its menu.
pub(super) fn history_commit_row(
    frame: &HistoryRowFrame,
    commit: &CommitSummary,
    open: bool,
    graph: crate::ui::git::history_graph::RenderedRow,
) -> Element {
    let HistoryRowFrame {
        rect,
        content,
        hovered,
        columns,
        ..
    } = *frame;
    let toggle_state = frame.state.clone();
    let root = frame.repository.to_path_buf();
    let oid = commit.oid.clone();
    let menu_state = frame.state.clone();
    let menu_root = frame.repository.to_path_buf();
    let menu_oid = commit.oid.clone();
    let author_left = author_left(rect.right);
    // Badges keep their right edge; the columns take the row's end.
    let badge_area = if columns {
        UiRect::new(
            content.left,
            rect.top,
            author_left - COLUMN_GAP + 12.0,
            rect.bottom,
        )
    } else {
        content
    };
    let (badges, subject_right) =
        crate::ui::git::history_badges::render(badge_area, &commit.oid, &commit.decorations);
    let subject = crate::ui::tabs::ellipsize(
        &commit.subject,
        (subject_right - content.left).max(0.0),
        theme::SMALL,
        400,
    );
    let mut row = panel(rect, frame.background)
        .key(format!("git-commit-{}", commit.oid))
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics({
            let mut semantics = Semantics::new(SemanticRole::Button).name(commit.subject.clone());
            semantics.state.expanded = Some(open);
            semantics
        })
        .cursor(CursorIcon::Pointer)
        .on_click(move || {
            // A right-click that opened this row's menu is not a click.
            let mut menu_open = false;
            toggle_state.try_update(|app| {
                menu_open = app.ui.menu.is_some();
                false
            });
            if !menu_open {
                toggle_state.dispatch(Command::ToggleCommit {
                    root: root.clone(),
                    oid: oid.clone(),
                });
            }
        })
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Right {
                let target = GitMenuTarget::HistoryCommit {
                    repository: menu_root.clone(),
                    oid: menu_oid.clone(),
                };
                let at = cx.window_point(pointer.point);
                menu_state.update(move |app| {
                    app.ui.menu = Some(GitMenu {
                        pos: (at.x, at.y),
                        target,
                        hover: None,
                    });
                });
            }
        })
        .child(graph.element)
        .child(commit_subject_label(
            rect,
            content.left,
            subject_right,
            subject,
            hovered,
        ));
    for badge in badges {
        row = row.child(badge);
    }
    if columns {
        row = history_commit_columns(row, rect, author_left, commit);
    }
    row
}

/// A commit's subject, clipped where the badges begin.
pub(super) fn commit_subject_label(
    rect: UiRect,
    left: f32,
    right: f32,
    subject: String,
    hovered: bool,
) -> Element {
    clip(UiRect::new(left, rect.top, right, rect.bottom), 0.0, 0.0).child(text(
        UiRect::new(left, rect.top, rect.left + 2000.0, rect.bottom),
        subject,
        theme::mono(
            if hovered {
                theme::c().text
            } else {
                theme::c().text_dim
            },
            theme::SMALL,
        ),
    ))
}

/// The author and time columns at the end of a commit row.
pub(super) fn history_commit_columns(
    row: Element,
    rect: UiRect,
    author_left: f32,
    commit: &CommitSummary,
) -> Element {
    row.child(
        clip(
            UiRect::new(author_left, rect.top, author_left + AUTHOR_W, rect.bottom),
            0.0,
            0.0,
        )
        .child(text(
            UiRect::new(author_left, rect.top, author_left + AUTHOR_W, rect.bottom),
            crate::ui::tabs::ellipsize(&commit.author, AUTHOR_W, theme::SMALL, 400),
            theme::mono(theme::c().text_muted, theme::SMALL),
        )),
    )
    .child(text(
        UiRect::new(
            rect.right - 12.0 - TIME_W,
            rect.top,
            rect.right - 12.0,
            rect.bottom,
        ),
        relative_time(commit.timestamp),
        theme::mono_right(theme::c().text_ghost, theme::SMALL),
    ))
}

/// A file of an expanded commit: a click opens that commit's changes at it.
pub(super) fn history_file_row(
    frame: &HistoryRowFrame,
    oid: &str,
    kind: ChangeKind,
    path: &Path,
    graph: crate::ui::git::history_graph::RenderedRow,
    editor_focus: &UiFocusHandle,
) -> Element {
    let (rect, content) = (frame.rect, frame.content);
    let open_state = frame.state.clone();
    let open_focus = editor_focus.clone();
    let root = frame.repository.to_path_buf();
    let open_oid = oid.to_owned();
    let open_path = path.to_path_buf();
    let color = match kind {
        ChangeKind::Added | ChangeKind::Copied => theme::c().git.added,
        ChangeKind::Deleted => theme::c().git.deleted,
        _ => theme::c().git.modified,
    };
    panel(rect, frame.background)
        .key(format!("git-commit-{oid}-{}", path.display()))
        .child(graph.element)
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(item::semantics(
            item::Kind::List,
            path.display().to_string(),
            false,
        ))
        .on_click(move || {
            open_state.dispatch(Command::OpenCommitChanges {
                root: root.clone(),
                oid: open_oid.clone(),
                focus: Some(open_path.clone()),
            });
            open_focus.focus();
        })
        .child(text(
            UiRect::new(
                content.left + 12.0,
                rect.top,
                content.left + 24.0,
                rect.bottom,
            ),
            kind.indicator(),
            theme::mono_bold(color, theme::SMALL),
        ))
        .child(path_label(
            UiRect::new(
                content.left + 26.0,
                rect.top,
                rect.right - 12.0,
                rect.bottom,
            ),
            path,
            true,
            frame.hovered,
        ))
}
