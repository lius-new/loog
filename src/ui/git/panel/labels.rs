//! Text wrapping and the path labels of change rows.

use super::*;

/// Break `text` into lines no wider than `width`: at spaces where possible,
/// otherwise between characters, as CJK text needs.
pub(crate) fn wrap_text(text: &str, width: f32) -> Vec<String> {
    wrap_text_sized(text, width, theme::UI_SIZE)
}

/// `wrap_text` for text drawn in the monospace font at `size`.
pub(crate) fn wrap_text_sized(text: &str, width: f32, size: f32) -> Vec<String> {
    let fits = |line: &str| crate::ui::tabs::measure(line, size, 400) <= width;
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_inclusive(' ') {
            if fits(format!("{line}{word}").trim_end()) {
                line.push_str(word);
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line).trim_end().to_owned());
            }
            for ch in word.chars() {
                line.push(ch);
                if !fits(&line) && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::take(&mut line));
                    line.push(ch);
                }
            }
        }
        lines.push(line.trim_end().to_owned());
    }
    lines
}

/// The folder name shown for a repository.
pub(crate) fn repository_name(root: &std::path::Path) -> String {
    root.file_name().map_or_else(
        || crate::ui::display_path(root),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `path`'s file name, then its folder dimmed when `show_folder`, clipped
/// to `viewport`. The name leads so a deep path still shows which file it
/// is; a long folder is cut at the right.
pub(crate) fn path_label(
    viewport: UiRect,
    path: &std::path::Path,
    show_folder: bool,
    emphasized: bool,
) -> Element {
    let name_style = theme::sans(
        if emphasized {
            theme::c().text
        } else {
            theme::c().text_soft
        },
        12.0,
    );
    styled_path_label(viewport, path, show_folder, name_style, false)
}

/// Shared change styling for the drawer and the selected history entry's files.
pub(crate) fn change_color(kind: ChangeKind) -> lgui::prelude::Color {
    match kind {
        ChangeKind::Added | ChangeKind::Untracked | ChangeKind::Copied => theme::c().git.added_text,
        ChangeKind::Deleted => theme::c().git.deleted,
        ChangeKind::Unmerged => theme::c().error_text,
        ChangeKind::Unmodified => theme::c().text_soft,
        ChangeKind::Modified | ChangeKind::Renamed | ChangeKind::TypeChanged => {
            theme::c().git.modified
        }
    }
}

pub(crate) fn change_path_label(
    viewport: UiRect,
    path: &std::path::Path,
    show_folder: bool,
    kind: ChangeKind,
) -> Element {
    styled_path_label(
        viewport,
        path,
        show_folder,
        theme::sans(change_color(kind), 12.0),
        kind == ChangeKind::Deleted,
    )
}

pub(super) fn styled_path_label(
    viewport: UiRect,
    path: &std::path::Path,
    show_folder: bool,
    name_style: lgui::core::TextStyle,
    deleted: bool,
) -> Element {
    let (name, folder) = split_path(path);
    let folder_style = theme::sans(theme::c().text_ghost, 10.0);
    // Lay each text out at its natural width and let the viewport clip it.
    // Narrower rects make the text engine wrap at path separators instead.
    let name_w = crate::ui::components::text::SingleLineText::new(
        &name,
        UiRect::new(0.0, 0.0, 10000.0, viewport.height()),
        name_style,
    )
    .width()
        + TEXT_PAD;
    let mut label = clip(viewport, 0.0, 0.0).child(text(
        UiRect::new(
            viewport.left,
            viewport.top,
            viewport.left + name_w,
            viewport.bottom,
        ),
        name,
        name_style,
    ));
    if deleted {
        // Match the measured filename, excluding layout padding and folder text.
        // The surrounding clip also trims the strike in narrow drawers.
        let y = (viewport.top + viewport.height() / 2.0).floor();
        label = label.child(panel(
            UiRect::new(
                viewport.left,
                y,
                viewport.left + (name_w - TEXT_PAD).max(0.0),
                y + 1.0,
            ),
            VisualStyle::filled(name_style.color),
        ));
    }
    if let Some(folder) = folder.filter(|_| show_folder) {
        let left = viewport.left + name_w + 4.0;
        let folder_w = crate::ui::components::text::SingleLineText::new(
            &folder,
            UiRect::new(0.0, 0.0, 10000.0, viewport.height()),
            folder_style,
        )
        .width()
            + TEXT_PAD;
        label = label.child(text(
            UiRect::new(left, viewport.top, left + folder_w, viewport.bottom),
            folder,
            folder_style,
        ));
    }
    label
}

/// Extra width past a measured text so its last glyph is never clipped.
pub(crate) const TEXT_PAD: f32 = 6.0;

/// `path` as its file name and its folder, `None` at the repository root.
pub(crate) fn split_path(path: &std::path::Path) -> (String, Option<String>) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let folder = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.display().to_string());
    (name, folder)
}

/// A row of the history section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HistoryRow {
    /// A commit, and whether it is expanded.
    Commit(CommitSummary, bool),
    /// A file changed by the expanded commit `oid`.
    File {
        oid: String,
        kind: ChangeKind,
        path: PathBuf,
    },
    /// Loading, empty or failure text.
    Message(String),
}
