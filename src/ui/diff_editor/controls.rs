//! The diff toolbar: link, collapse, layout switch and labels.
use super::*;
use crate::features::localization::tr;

/// The linked-changes checkbox of the side-by-side toolbar.
pub(super) fn link_toggle(
    toggle_rect: UiRect,
    change_highlight: bool,
    pane: PaneId,
    state: Binding,
) -> Element {
    let toggle_state = state.clone();
    let mut semantics = Semantics::new(SemanticRole::CheckBox).name("Highlight linked changes");
    semantics.state.checked = Some(change_highlight);
    let (style, icon, color) = if change_highlight {
        (
            VisualStyle::filled(theme::c().active_line),
            "diff-link",
            theme::c().accent,
        )
    } else {
        (
            VisualStyle::default(),
            "diff-link-off",
            theme::c().text_muted,
        )
    };
    panel(toggle_rect, style.radius(3.0))
        .key("diff-change-highlight")
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(semantics)
        .on_click(move || {
            toggle_state.run(Command::ToggleChangeHighlight);
        })
        .child(crate::ui::drawer::drawer_icon(
            UiId::owned(format!("diff-change-highlight-icon-{}", pane.get())),
            icon,
            UiRect::new(
                toggle_rect.left + 5.0,
                toggle_rect.top + 4.0,
                toggle_rect.right - 5.0,
                toggle_rect.bottom - 4.0,
            ),
            color,
        ))
}

/// Collapses or expands every file of the all-files view.
pub(super) fn collapse_toggle(
    collapse_rect: UiRect,
    all_collapsed: bool,
    pane: PaneId,
    state: Binding,
) -> Element {
    let collapse_state = state.clone();
    let (label, icon) = if all_collapsed {
        (tr("Expand All Files"), "expand-all")
    } else {
        (tr("Collapse All Files"), "search-collapse")
    };
    panel(collapse_rect, VisualStyle::default().radius(3.0))
        .key("diff-collapse-all")
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .semantics(Semantics::new(SemanticRole::Button).name(label))
        .on_click(move || {
            collapse_state.run(Command::ToggleAll(pane));
        })
        .child(crate::ui::drawer::drawer_icon(
            "diff-collapse-all-icon",
            icon,
            UiRect::new(
                collapse_rect.left + 5.0,
                collapse_rect.top + 4.0,
                collapse_rect.right - 5.0,
                collapse_rect.bottom - 4.0,
            ),
            theme::c().text_dim,
        ))
}

/// What the toolbar says besides its buttons.
pub(super) struct ToolbarText {
    pub(super) changes: usize,
    pub(super) current_change: Option<usize>,
    pub(super) loading: bool,
    pub(super) additions: usize,
    pub(super) deletions: usize,
    pub(super) compact: bool,
    pub(super) path: String,
}

/// Change position, line counts and the path, laid out leftwards from `right`.
pub(super) fn toolbar_text(
    mut bar: Element,
    rect: UiRect,
    mut right: f32,
    info: &ToolbarText,
) -> Element {
    let ToolbarText {
        changes,
        current_change,
        loading,
        additions,
        deletions,
        compact,
        path,
    } = info;
    let (loading, compact) = (*loading, *compact);
    let (additions, deletions) = (*additions, *deletions);
    let path = path.clone();
    let position = (*current_change).map_or_else(
        || format!("0/{}", changes),
        |current| format!("{current}/{}", changes),
    );
    let position_w = 42.0;
    let position_rect = UiRect::new(right - position_w, rect.top, right, rect.bottom);
    right -= position_w + BUTTON_GAP;
    bar = bar.child(text(
        position_rect,
        position,
        theme::mono_right(theme::c().text_faint, theme::SMALL),
    ));

    let stats = if loading {
        "…".into()
    } else {
        format!("+{additions}  −{deletions}")
    };
    let stats_w = if compact { 62.0 } else { 82.0 };
    let stats_rect = UiRect::new(right - stats_w, rect.top, right, rect.bottom);
    right -= stats_w + 8.0;
    bar = bar.child(text(
        stats_rect,
        stats,
        theme::mono_right(theme::c().text_dim, theme::SMALL),
    ));

    let path_rect = UiRect::new(
        rect.left + 12.0,
        rect.top,
        right.max(rect.left + 12.0),
        rect.bottom,
    );
    bar.child(clip(path_rect, 0.0, 0.0).child(text(
        UiRect::new(
            path_rect.left,
            path_rect.top,
            path_rect.left + path.chars().count() as f32 * theme::UI_CHAR_W + 12.0,
            path_rect.bottom,
        ),
        path,
        theme::mono(theme::c().text_soft, theme::UI_SIZE),
    )))
}

/// The Split and Inline buttons.
pub(super) fn layout_switch(
    mut bar: Element,
    right: &mut f32,
    button_top: f32,
    compact: bool,
    split: bool,
    pane: PaneId,
    state: &Binding,
) -> Element {
    let split_rect = take_button_rect(right, button_top, if compact { 28.0 } else { 42.0 });
    let split_state = state.clone();
    bar = bar.child(
        toolbar_button(
            split_rect,
            if compact { tr("S") } else { tr("Split") },
            split,
        )
        .on_click(move || {
            split_state.run(Command::Layout(pane, true));
        }),
    );

    let inline_rect = take_button_rect(right, button_top, if compact { 28.0 } else { 46.0 });
    let inline_state = state.clone();
    bar = bar.child(
        toolbar_button(
            inline_rect,
            if compact { tr("I") } else { tr("Inline") },
            !split,
        )
        .on_click(move || {
            inline_state.run(Command::Layout(pane, false));
        }),
    );

    bar
}

/// What the diff toolbar shows: the file, its counts and the state of its switches.
pub(super) struct ToolbarInfo {
    pub path: String,
    pub additions: usize,
    pub deletions: usize,
    pub loading: bool,
    pub split: bool,
    pub change_highlight: bool,
    pub starts: std::sync::Arc<Vec<usize>>,
    pub current_change: Option<usize>,
    pub absolute_path: Option<ResourceRef>,
    pub all_collapsed: Option<bool>,
}

pub(super) fn toolbar(
    pane: PaneId,
    rect: UiRect,
    state: Binding,
    editor_focus: UiFocusHandle,
    info: ToolbarInfo,
) -> Element {
    let ToolbarInfo {
        path,
        additions,
        deletions,
        loading,
        split,
        change_highlight,
        starts,
        current_change,
        absolute_path,
        all_collapsed,
    } = info;
    let mut bar = panel(rect, VisualStyle::filled(theme::c().sidebar));
    bar = bar.child(panel(
        UiRect::new(rect.left, rect.bottom - 1.0, rect.right, rect.bottom),
        VisualStyle::filled(theme::c().border),
    ));

    let compact = rect.width() < 560.0;
    let button_top = rect.top + (rect.height() - BUTTON_H) / 2.0;
    let mut right = rect.right - 8.0;

    if split {
        let toggle_rect = take_button_rect(&mut right, button_top, 24.0);
        bar = bar.child(link_toggle(
            toggle_rect,
            change_highlight,
            pane,
            state.clone(),
        ));
    }

    if let Some(absolute_path) = absolute_path {
        let open_rect = take_button_rect(&mut right, button_top, if compact { 42.0 } else { 68.0 });
        let open_state = state.clone();
        bar = bar.child(
            toolbar_button(
                open_rect,
                if compact { tr("Open") } else { tr("Open File") },
                false,
            )
            .on_click(move || {
                if open_state.run(Command::OpenResource(absolute_path.clone())) {
                    editor_focus.focus();
                }
            }),
        );
    }

    if let Some(all_collapsed) = all_collapsed {
        let collapse_rect = take_button_rect(&mut right, button_top, 24.0);
        bar = bar.child(collapse_toggle(
            collapse_rect,
            all_collapsed,
            pane,
            state.clone(),
        ));
    }

    bar = layout_switch(bar, &mut right, button_top, compact, split, pane, &state);

    let next_rect = take_button_rect(&mut right, button_top, 24.0);
    let next_state = state.clone();
    let next_starts = starts.clone();
    bar = bar.child(toolbar_button(next_rect, "↓", false).on_click(move || {
        next_state.run(Command::Navigate(pane, next_starts.clone(), true));
    }));

    let prev_rect = take_button_rect(&mut right, button_top, 24.0);
    let prev_state = state;
    let previous_starts = starts.clone();
    bar = bar.child(toolbar_button(prev_rect, "↑", false).on_click(move || {
        prev_state.run(Command::Navigate(pane, previous_starts.clone(), false));
    }));

    toolbar_text(
        bar,
        rect,
        right,
        &ToolbarText {
            changes: starts.len(),
            current_change,
            loading,
            additions,
            deletions,
            compact,
            path,
        },
    )
}
