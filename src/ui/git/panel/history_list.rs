//! History list rows: filtering, tags and tag menus.

use super::*;
use crate::features::localization::{tr, tr_with};

pub(crate) fn history_rows(
    history: Option<&GitHistory>,
    expanded: Option<&ExpandedCommit>,
) -> Vec<HistoryRow> {
    history_rows_matching(history, expanded, "", false)
}

/// Whether `commit` matches every word of `query` in its subject, author or hash.
pub(crate) fn commit_matches(commit: &CommitSummary, query: &str) -> bool {
    let haystack = format!(
        "{} {} {} {}",
        commit.subject, commit.author, commit.author_email, commit.oid
    )
    .to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

/// The list narrowed to `query`. A narrowed or file-scoped list is drawn without
/// lanes, since its commits are no longer neighbours in the graph (`plain`).
pub(crate) fn history_rows_matching(
    history: Option<&GitHistory>,
    expanded: Option<&ExpandedCommit>,
    query: &str,
    plain: bool,
) -> Vec<HistoryRow> {
    let commits = match history.map(|history| &history.commits) {
        None => return vec![HistoryRow::Message(tr("Loading commits…").into())],
        Some(Err(error)) => return vec![HistoryRow::Message(error.clone())],
        Some(Ok(commits)) if commits.is_empty() => {
            return vec![HistoryRow::Message(tr("No commits yet.").into())];
        }
        Some(Ok(commits)) => commits,
    };
    let query = query.trim();
    let mut rows = Vec::new();
    let matching = commits
        .iter()
        .filter(|commit| commit_matches(commit, query))
        .collect::<Vec<_>>();
    for (index, commit) in matching.iter().enumerate() {
        let open = expanded.filter(|expanded| expanded.oid == commit.oid);
        let mut shown = (*commit).clone();
        if plain {
            // Neighbours in the list are chained into one lane, as the real
            // parents are not necessarily listed.
            shown.parents = matching
                .get(index + 1)
                .map(|next| vec![next.oid.clone()])
                .unwrap_or_default();
        }
        rows.push(HistoryRow::Commit(shown, open.is_some()));
        let Some(open) = open else {
            continue;
        };
        match &open.files {
            None => rows.push(HistoryRow::Message(tr("Loading files…").into())),
            Some(Err(error)) => rows.push(HistoryRow::Message(error.clone())),
            Some(Ok(files)) => rows.extend(files.iter().map(|(kind, path)| HistoryRow::File {
                oid: commit.oid.clone(),
                kind: *kind,
                path: path.clone(),
            })),
        }
    }
    if rows.is_empty() {
        rows.push(HistoryRow::Message(tr("No commits match.").into()));
    }
    rows
}

/// Tag rows expose hover details and context actions.
pub(crate) fn tag_row(
    rect: UiRect,
    tag: &TagInfo,
    hovered: bool,
    repository: &std::path::Path,
    state: &Binding,
) -> Element {
    let label_rect = UiRect::new(rect.left + 30.0, rect.top, rect.right - 12.0, rect.bottom);
    let label =
        crate::ui::tabs::ellipsize(&tag.name, label_rect.width().max(0.0), theme::SMALL, 400);
    let row = panel(
        rect,
        if hovered {
            VisualStyle::filled(theme::c().surface)
        } else {
            VisualStyle::default()
        },
    )
    .key(format!("git-tag-{}", tag.name))
    .semantics(
        Semantics::new(SemanticRole::Label).name(tr_with("Tag: {name}", &[("name", &tag.name)])),
    )
    .child(crate::ui::drawer::drawer_icon(
        UiId::owned(format!("git-tag-icon-{}", tag.name)),
        "git-ref-tag",
        theme::icon_rect(UiRect::new(
            rect.left + 10.0,
            rect.top + 4.0,
            rect.left + 22.0,
            rect.bottom - 4.0,
        )),
        theme::syntax_color(HighlightId::TYPE),
    ))
    .child(clip(label_rect, 0.0, 0.0).child(text(
        label_rect,
        label,
        theme::mono(
            if hovered {
                theme::c().text
            } else {
                theme::c().text_dim
            },
            theme::SMALL,
        ),
    )));
    tag_context_menu(row, repository, tag.name.clone(), state)
}

pub(crate) fn tag_context_menu(
    element: Element,
    repository: &std::path::Path,
    name: String,
    state: &Binding,
) -> Element {
    let state = state.clone();
    let repository = repository.to_path_buf();
    element
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if button == PointerButton::Right {
                let at = cx.window_point(pointer.point);
                state.update(|app| {
                    app.ui.clear_hover_cards();
                    app.ui.menu = Some(GitMenu {
                        pos: (at.x, at.y),
                        target: GitMenuTarget::Tags {
                            repository: repository.clone(),
                            name: name.clone(),
                        },
                        hover: None,
                    });
                });
                cx.stop_propagation();
            }
        })
}
