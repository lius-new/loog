//! Per-file headings, their stats and block buttons, and the file body.
use super::*;
use crate::features::localization::{tr, tr_with};

/// Stage, unstage or discard buttons at the right of each change block's
/// first row. `starts` lists those rows in block order.
pub(super) fn block_buttons(
    rect: UiRect,
    document: &DiffDocument,
    starts: &[usize],
    scroll_y: f32,
    _state: &Binding,
    git_commands: &GitBinding,
) -> Element {
    // Staging is gone: a box beside Discard chooses the block for the next commit.
    let actions: &[(BlockAction, &str)] = match document.target {
        DiffTarget::HeadToIndex => &[],
        _ => &[(BlockAction::Discard, tr("Discard"))],
    };
    let chooses = document.target == DiffTarget::HeadToWorktree;
    let selection = git_commands.get().ui.commit_selection;
    let mut layer = clip(rect, 0.0, 0.0);
    for (&row, &block) in starts.iter().zip(&document.blocks) {
        let top = rect.top + row as f32 * row_h() - scroll_y;
        if top + row_h() < rect.top || top > rect.bottom {
            continue;
        }
        let mut right = rect.right - SCROLLBAR_SIZE - 6.0;
        for &(action, label) in actions.iter().rev() {
            let width = super::super::tabs::measure(label, theme::SMALL, 400) + 14.0;
            let button = UiRect::new(right - width, top + 2.0, right, top + row_h() - 2.0);
            right = button.left - 4.0;
            let click_commands = git_commands.clone();
            let root = document.repository_root.clone();
            let path = document.path.clone();
            let target = document.target;
            let mut style = theme::mono(theme::c().text_soft, theme::SMALL);
            style.align = TextAlign::Center;
            layer = layer.child(
                theme::bordered(button, theme::c().surface, theme::c().border, 3.0, 1.0)
                    .key(format!("diff-block-{row}-{label}"))
                    .event_policy(EventPolicy::INTERACTIVE)
                    .cursor(CursorIcon::Pointer)
                    .on_click(move |cx: &mut lgui::core::UiEventContext| {
                        if action == BlockAction::Discard {
                            click_commands.dispatch(GitCommand::RequestDiscardBlock {
                                root: root.clone(),
                                path: path.clone(),
                                block,
                            });
                        } else {
                            click_commands.dispatch(GitCommand::ApplyBlock {
                                root: root.clone(),
                                path: path.clone(),
                                target,
                                block,
                                action,
                            });
                        }
                        cx.stop_propagation();
                    })
                    .child(text(button, label, style)),
            );
        }
        if chooses {
            let path = document.path.clone();
            let blocks = document.blocks.clone();
            let taken = selection.takes_block(&path, false, &block);
            let choose_commands = git_commands.clone();
            layer = layer.child(block_check(
                UiRect::new(
                    right - (row_h() - 4.0),
                    top + 2.0,
                    right,
                    top + row_h() - 2.0,
                ),
                format!("diff-block-{}-{row}-choose", document.path.display()),
                taken,
                move || {
                    let (path, blocks) = (path.clone(), blocks.clone());
                    choose_commands.update(move |app| {
                        app.ui
                            .commit_selection
                            .toggle_block(path, false, block, &blocks)
                    });
                },
            ));
        }
    }
    layer
}

/// Height of a file heading in the all-files view, which stays pinned at the top
/// while its file's rows scroll beneath it.
pub(crate) fn file_heading_h() -> f32 {
    heading_rows() as f32 * row_h()
}

/// A file heading is a fixed-size control, so it spans however many rows come
/// closest to `HEADING_H` instead of growing with the font.
pub(crate) fn heading_rows() -> usize {
    ((HEADING_H / row_h()).round() as usize).max(1)
}

/// What each file section of the all-files view shares.
pub(super) struct Changes<'a> {
    pub(super) pane: PaneId,
    pub(super) rect: UiRect,
    pub(super) overview: &'a DiffDocument,
    pub(super) split: bool,
    pub(super) ratio: f32,
    pub(super) state: &'a Binding,
    pub(super) git_commands: &'a GitBinding,
    pub(super) editor_focus: &'a UiFocusHandle,
    pub(super) interaction: &'a SplitInteraction,
}

/// The +/- counts of a file heading, or why there are none.
pub(super) fn heading_stats(section: &crate::features::git::diff_document::DiffSection) -> String {
    let document = &section.document;
    if section.loading {
        "…".into()
    } else if document.binary {
        tr("Binary").into()
    } else {
        format!("+{}  −{}", document.additions(), document.deletions())
    }
}

/// The heading of one file: chevron, path, line counts and the open buttons.
pub(super) fn file_heading(
    ctx: &Changes<'_>,
    item: &crate::features::git::diff_document::SectionLayout,
    section: &crate::features::git::diff_document::DiffSection,
    top: f32,
) -> Element {
    let Changes {
        pane, rect, state, ..
    } = *ctx;
    let document = &section.document;
    let collapsed = item.body_rows == 0;
    let header = UiRect::new(rect.left, top, rect.right, top + file_heading_h());
    let toggle_state = state.clone();
    let request = section.request();
    let toggle_request = request.clone();
    let compact = rect.width() < 360.0;
    let (changes_w, file_w) = if compact { (66.0, 44.0) } else { (100.0, 76.0) };
    let file_rect = UiRect::new(
        rect.right - SCROLLBAR_SIZE - file_w - 8.0,
        top + (file_heading_h() - 22.0) / 2.0,
        rect.right - SCROLLBAR_SIZE - 8.0,
        top + (file_heading_h() + 22.0) / 2.0,
    );
    let action_rect = UiRect::new(
        file_rect.left - BUTTON_GAP - changes_w,
        top + (file_heading_h() - 22.0) / 2.0,
        file_rect.left - BUTTON_GAP,
        top + (file_heading_h() + 22.0) / 2.0,
    );
    let stats_right = action_rect.left - 10.0;
    let stats_w = if rect.width() < 460.0 { 0.0 } else { 96.0 };
    let label_rect = UiRect::new(
        rect.left + 32.0,
        top,
        (stats_right - stats_w).max(rect.left + 32.0),
        header.bottom,
    );
    let path = super::super::tabs::ellipsize(
        &super::super::display_path(&document.path),
        (label_rect.width() - 6.0).max(0.0),
        theme::UI_SIZE,
        400,
    );
    let mut file_header = panel(header, VisualStyle::filled(theme::c().sidebar))
        .key(format!("changes-header-{}", item.index))
        .event_policy(EventPolicy::INTERACTIVE)
        .semantics(Semantics::new(SemanticRole::Button).name(format!(
            "{} {}",
            if collapsed {
                tr("Expand")
            } else {
                tr("Collapse")
            },
            document.path.display()
        )))
        .cursor(CursorIcon::Pointer)
        .on_click(move || {
            toggle_state.run(Command::Toggle(pane, toggle_request.clone()));
        })
        .child(panel(
            UiRect::new(
                header.left,
                header.bottom - 1.0,
                header.right,
                header.bottom,
            ),
            VisualStyle::filled(theme::c().border),
        ))
        .child(text(
            label_rect,
            path,
            theme::mono(theme::c().text, theme::UI_SIZE),
        ));
    file_header = file_header.child(precompiled(
        UiElement::icon(
            UiId::owned(format!("changes-chevron-{}", item.index)),
            theme::icon_rect(UiRect::new(
                rect.left + 8.0,
                top + (file_heading_h() - 16.0) / 2.0,
                rect.left + 24.0,
                top + (file_heading_h() + 16.0) / 2.0,
            )),
            if collapsed {
                "chevron-right"
            } else {
                "chevron-down"
            },
        )
        .icon_style(IconStyle::new(theme::c().text_dim)),
    ));
    if stats_w > 0.0 {
        file_header = file_header.child(text(
            UiRect::new(stats_right - stats_w, top, stats_right, header.bottom),
            heading_stats(section),
            theme::mono_right(theme::c().text_dim, theme::SMALL),
        ));
    }
    heading_buttons(file_header, ctx, section, (action_rect, file_rect), compact)
}

/// "Open Changes" and "Open File" at the right of a file heading.
pub(super) fn heading_buttons(
    mut file_header: Element,
    ctx: &Changes<'_>,
    section: &crate::features::git::diff_document::DiffSection,
    (action_rect, file_rect): (UiRect, UiRect),
    compact: bool,
) -> Element {
    let Changes {
        rect,
        overview,
        git_commands,
        editor_focus,
        ..
    } = *ctx;
    let document = &section.document;
    let request = section.request();
    let open_commands = git_commands.clone();
    let focus = editor_focus.clone();
    let file_commands = git_commands.clone();
    let file_focus = editor_focus.clone();
    let file_path = request.repository_root.join(&request.path);
    let untracked = section.group == crate::features::git::ChangeGroup::Untracked;
    let revision = overview.revision.clone();
    file_header = file_header.child(
        toolbar_button(
            action_rect,
            if rect.width() < 360.0 {
                tr("Changes")
            } else {
                tr("Open Changes")
            },
            false,
        )
        .semantics(
            Semantics::new(SemanticRole::Button)
                .name(tr_with(
                    "Open Changes for {path}",
                    &[("path", &document.path.display().to_string())],
                )),
        )
        .on_click(move |cx: &mut lgui::core::UiEventContext| {
            cx.stop_propagation();
            match &revision {
                Some(revision) => {
                    open_commands.dispatch(GitCommand::OpenCommitDiff {
                        root: request.repository_root.clone(),
                        oid: revision.clone(),
                        path: request.path.clone(),
                    });
                }
                None => {
                    open_commands.dispatch(GitCommand::OpenDiff {
                        request: request.clone(),
                        untracked,
                    });
                }
            }
            focus.focus();
        }),
    );
    file_header = file_header.child(
        toolbar_button(
            file_rect,
            if compact { tr("File") } else { tr("Open File") },
            false,
        )
        .semantics(
            Semantics::new(SemanticRole::Button).name(tr_with(
                "Open File {path}",
                &[("path", &document.path.display().to_string())],
            )),
        )
            .on_click(move |cx: &mut lgui::core::UiEventContext| {
                cx.stop_propagation();
                if file_commands.dispatch(GitCommand::OpenFile {
                    path: file_path.clone(),
                }) {
                    file_focus.focus();
                }
            }),
    );
    file_header
}

/// The rows of one expanded file, or `None` while none of them is in view.
pub(super) fn file_body(
    ctx: &Changes<'_>,
    item: &crate::features::git::diff_document::SectionLayout,
    section: &crate::features::git::diff_document::DiffSection,
    scroll_x: f32,
    scroll_y: f32,
) -> Option<Element> {
    let Changes {
        rect,
        split,
        ratio,
        state,
        git_commands,
        interaction,
        ..
    } = *ctx;
    let document = &section.document;
    let body_top = rect.top + item.body_top as f32 * row_h() - scroll_y;
    let body_bottom = body_top + item.body_rows as f32 * row_h();
    let visible = UiRect::new(
        rect.left,
        body_top.max(rect.top),
        rect.right,
        body_bottom.min(rect.bottom),
    );
    if visible.bottom <= visible.top {
        return None;
    }
    let local_y = visible.top - body_top;
    let mut file_body =
        panel(visible, VisualStyle::default()).key(format!("changes-body-{}", item.index));
    if document.rows.is_empty() {
        let message = section.error.clone().unwrap_or_else(|| {
            if section.loading {
                tr("Loading changes…").into()
            } else if document.binary {
                tr("Binary file changed.").into()
            } else if section.group == crate::features::git::ChangeGroup::Conflicts {
                tr("Matches the current version. Mark it as resolved to finish.").into()
            } else {
                tr("No textual changes.").into()
            }
        });
        file_body = file_body.child(text(
            UiRect::new(rect.left + 32.0, body_top, rect.right - 12.0, body_bottom),
            message,
            theme::mono(theme::c().text_dim, theme::SMALL),
        ));
    } else {
        file_body = file_body.child(if split {
            super::super::diff_split::render(
                visible,
                document,
                crate::ui::diff_split::SplitScroll {
                    scroll_x,
                    scroll_y: local_y,
                    ratio,
                },
                git_commands,
                interaction,
                item.body_top,
            )
        } else {
            render_inline(visible, &document.rows, scroll_x, local_y)
        });
        if !split && !document.blocks.is_empty() {
            file_body = file_body.child(block_buttons(
                visible,
                document,
                &document.change_starts(false),
                local_y,
                state,
                git_commands,
            ));
        }
    }
    Some(file_body)
}

/// Build only visible file sections; the existing inline/split renderers
/// further limit each visible section to the rows inside the viewport.
/// What the Changes view acts through: the state and git bindings, the editor focus and the split interaction.
pub(super) struct ChangesHost<'a> {
    pub state: &'a Binding,
    pub git_commands: &'a GitBinding,
    pub editor_focus: UiFocusHandle,
    pub interaction: &'a SplitInteraction,
}

pub(super) fn render_changes(
    pane: PaneId,
    rect: UiRect,
    overview: &DiffDocument,
    layout: &ChangesLayout,
    split: bool,
    scroll: crate::ui::diff_split::SplitScroll,
    host: ChangesHost<'_>,
) -> Element {
    let crate::ui::diff_split::SplitScroll {
        scroll_x,
        scroll_y,
        ratio,
    } = scroll;
    let ChangesHost {
        state,
        git_commands,
        editor_focus,
        interaction,
    } = host;
    let sections = overview.sections.as_ref().unwrap();
    let ctx = Changes {
        pane,
        rect,
        overview,
        split,
        ratio,
        state,
        git_commands,
        editor_focus: &editor_focus,
        interaction,
    };
    let mut body = clip(rect, 0.0, 0.0);
    // The heading of the file under the top edge, drawn last so it covers rows.
    let mut pinned = None;
    let first = layout
        .sections
        .partition_point(|item| (item.body_top + item.body_rows) as f32 * row_h() < scroll_y);
    for item in layout.sections.iter().skip(first) {
        let top = rect.top + item.top as f32 * row_h() - scroll_y;
        if top - row_h() > rect.bottom {
            break;
        }
        let section = &sections[item.index];
        let body_end = rect.top + (item.body_top + item.body_rows) as f32 * row_h() - scroll_y;
        // A file whose heading has scrolled off keeps it at the top edge until
        // its last row passes, when the next file's heading pushes it out.
        let is_pinned = item.body_rows > 0 && top < rect.top && body_end > rect.top;
        let top = if is_pinned {
            rect.top.min(body_end - file_heading_h())
        } else {
            top
        };
        let collapsed = item.body_rows == 0;
        let file_header = file_heading(&ctx, item, section, top);
        if is_pinned {
            pinned = Some(file_header);
        } else {
            body = body.child(file_header);
        }
        if collapsed {
            continue;
        }
        let Some(file_body) = file_body(&ctx, item, section, scroll_x, scroll_y) else {
            continue;
        };
        body = body.child(file_body);
    }
    if let Some(pinned) = pinned {
        body = body.child(pinned);
    }
    body
}
