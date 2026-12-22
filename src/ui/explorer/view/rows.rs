//! One directory or file row: hover, fill, guides, label and badges.
use super::*;
use crate::ui::components::item;

/// Hover tracking shared by directory and file rows.
pub(super) fn track_hover(
    hover: &RowHover,
    key: &str,
) -> impl Fn(&mut lgui::core::UiEventContext, lgui::core::PointerData) + Send + Sync + 'static {
    let hover = hover.clone();
    let key = key.to_string();
    move |_cx, _pointer| hover.set(Some(key.clone()))
}

/// Keeps a row's fill following the hover without re-rendering. ixed is a fill that wins over
/// the hover, such as the selection.
pub(super) fn follow_hover(
    row: Element,
    hover: &RowHover,
    key: &str,
    fixed: Option<Color>,
) -> Element {
    let key = key.to_string();
    row.bind(hover, move |hovered, node| {
        node.style = row_fill(fixed, hovered.as_deref() == Some(key.as_str()));
    })
}

/// Color of an indent guide: a brighter tone for the active row's guide, a
/// dimmer one for the others, which show only while the pointer is over the
/// drawer.
pub(super) fn guide_color(active: bool) -> Color {
    if active {
        theme::c().text_ghost
    } else {
        theme::c().border
    }
}

pub(super) fn row_fill(fixed: Option<Color>, hovered: bool) -> VisualStyle {
    match fixed {
        Some(color) => VisualStyle::filled(color),
        None if hovered => VisualStyle::filled(theme::c().surface),
        None => VisualStyle::default(),
    }
}

/// Fill of a pinned row: opaque, so rows scrolling beneath stay hidden, and
/// the hover tone while the pointer is over it.
fn sticky_fill(hovered: bool) -> VisualStyle {
    VisualStyle::filled(if hovered {
        theme::c().surface
    } else {
        theme::c().sidebar
    })
}

/// A directory node row: left-click toggles expansion; right-click opens the
/// context menu for this directory.
/// A directory row's fixed fill (when selected) and its style.
pub(super) fn dir_row_paint(
    tree: &TreeContext<'_>,
    entry: &Entry,
    sticky: bool,
    hovered: bool,
) -> (Option<Color>, VisualStyle) {
    // A selected directory is filled like a selected file. Sticky rows keep the
    // sidebar fill that hides the rows scrolling beneath them.
    let fixed = (!sticky)
        .then(|| entry.selected(tree.panel, tree.frame))
        .filter(|selected| *selected)
        .map(|_| theme::c().active_line);
    let style = if sticky {
        sticky_fill(hovered)
    } else {
        row_fill(fixed, hovered)
    };
    (fixed, style)
}

/// Where a directory row sits: its indent, top and horizontal shift.
pub(super) struct RowPlace {
    pub indent: f32,
    pub y: f32,
    pub content_offset_x: f32,
}

pub(super) fn dir_row(
    tree: &TreeContext<'_>,
    entry: &Entry,
    place: RowPlace,
    is_expanded: bool,
    sticky: bool,
    hovered: bool,
    label_color: Color,
) -> Element {
    let RowPlace {
        indent,
        y,
        content_offset_x,
    } = place;
    let key = &entry.key;
    let name = &entry.name;
    let rect = tree.rect;
    let content_right = tree.content_right;
    let row_right = if sticky { rect.right } else { content_right };
    let row_rect = UiRect::new(rect.left, y, row_right, y + ROW_H);
    let indent = indent + content_offset_x;
    let text_right = if sticky {
        rect.right - DIRECTORY_RIGHT_PAD
    } else {
        content_right - DIRECTORY_RIGHT_PAD
    };
    let icon = if is_expanded {
        crate::ui::file_icons::CHEVRON_DOWN_ICON
    } else {
        crate::ui::file_icons::CHEVRON_RIGHT_ICON
    };
    let layer = if sticky { "sticky" } else { "content" };
    let fid = UiId::owned(format!("tree-{layer}-{key}"));
    let (fixed, style) = dir_row_paint(tree, entry, sticky, hovered);

    let row_id = UiId::owned(format!("tree-row-{layer}-{key}"));
    record_path_tip(
        tree,
        entry,
        row_id.clone(),
        row_rect,
        indent + TREE_LABEL_OFFSET,
        sticky,
    );
    let tree_item = item::Kind::Tree {
        expanded: Some(is_expanded),
    };
    let selected = entry.selected(tree.panel, tree.frame);
    let mut row =
        Element::new(move |cx| UiElement::panel(row_id, row_rect, style).children(cx.children))
            .event_policy(EventPolicy::INTERACTIVE)
            .semantics(item::semantics(tree_item, name.to_string(), selected));
    if sticky {
        let pinned_key = key.to_string();
        row = row.bind(tree.frame.hover, move |hovered, node| {
            node.style = sticky_fill(hovered.as_deref() == Some(pinned_key.as_str()));
        });
    } else {
        row = follow_hover(row, tree.frame.hover, key, fixed);
    }
    row = row.on_pointer_move(track_hover(tree.frame.hover, key));

    let commands = tree.commands.clone();
    let click_entry = entry.clone();
    let row = row
        .on_pointer_down_with_button(move |cx, pointer, button| {
            if let Some(command) = click_entry.press((pointer.point.x, pointer.point.y), button) {
                if button == PointerButton::Left
                    && let Some(path) = click_entry.local_path()
                {
                    commands.dispatch(Command::SelectDirectory(path.clone()));
                }
                commands.dispatch(command);
            }
            cx.stop_propagation();
        })
        .child(precompiled(
            UiElement::icon(
                fid,
                UiRect::new(
                    indent,
                    y + 2.0,
                    indent + TREE_ICON_SIZE,
                    y + 2.0 + TREE_ICON_SIZE,
                ),
                icon,
            )
            .icon_style(IconStyle::new(theme::c().text_muted)),
        ))
        .child(tree_label(
            UiRect::new(indent + TREE_LABEL_OFFSET, y + 2.0, text_right, y + 18.0),
            name,
            label_color,
        ));
    let row = match entry.badge.as_deref() {
        Some(badge) => {
            let left = indent + TREE_LABEL_OFFSET + tree_label_width(name) + BADGE_GAP;
            row.child(badge_chip(left, y, text_right, badge))
        }
        None => row,
    };
    if sticky {
        // Sticky rows are outside the scrolling tree's clip. Keep their names
        // and icons inside the drawer when horizontal scrolling moves them left.
        clip(row_rect, 0.0, 0.0).child(row)
    } else {
        row
    }
}

pub(super) fn file_row(tree: &TreeContext<'_>, entry: &Entry, indent: f32, y: f32) -> Element {
    let name = &entry.name;
    let key = &entry.key;
    let content_right = tree.content_right;
    let row_rect = UiRect::new(tree.rect.left, y, content_right, y + ROW_H);
    let icon_id = UiId::owned(format!("tree-file-icon-{key}"));
    let icon = crate::ui::file_icons::icon_for_file(name);
    let decoration = entry.decoration(tree.frame);
    let label_color = tree_label_color(decoration, theme::c().text_muted);
    let fixed = entry
        .selected(tree.panel, tree.frame)
        .then(|| theme::c().active_line);
    let hovered = tree.frame.hover.get().as_deref() == Some(key.as_str());
    let row_style = row_fill(fixed, hovered);
    let commands = tree.commands.clone();
    let pressed = entry.clone();
    let released = entry.clone();
    let release_commands = tree.commands.clone();
    let row_id = UiId::owned(format!("tree-row-file-{key}"));
    record_path_tip(
        tree,
        entry,
        row_id.clone(),
        row_rect,
        indent + TREE_LABEL_OFFSET,
        false,
    );
    follow_hover(
        Element::new(move |cx| UiElement::panel(row_id, row_rect, row_style).children(cx.children)),
        tree.frame.hover,
        key,
        fixed,
    )
    .event_policy(EventPolicy::INTERACTIVE)
    .semantics(item::semantics(
        item::Kind::Tree { expanded: None },
        name.to_string(),
        entry.selected(tree.panel, tree.frame),
    ))
    .on_pointer_move(track_hover(tree.frame.hover, key))
    .on_pointer_down_with_button(move |cx, pointer, button| {
        if let Some(command) = pressed.press((pointer.point.x, pointer.point.y), button) {
            commands.dispatch(command);
        }
        cx.stop_propagation();
    })
    .on_pointer_up(move |_, pointer| {
        if let Some(command) = released.release((pointer.point.x, pointer.point.y)) {
            release_commands.dispatch(command);
        }
    })
    .child(precompiled(
        UiElement::icon(
            icon_id,
            UiRect::new(
                indent,
                y + 2.0,
                indent + TREE_ICON_SIZE,
                y + 2.0 + TREE_ICON_SIZE,
            ),
            icon,
        )
        .icon_style(IconStyle::new(theme::c().text_muted)),
    ))
    .child(tree_label(
        UiRect::new(
            indent + TREE_LABEL_OFFSET,
            y + 2.0,
            content_right - FILE_RIGHT_PAD,
            y + 18.0,
        ),
        name,
        label_color,
    ))
    .child(text(
        UiRect::new(
            content_right - STATUS_RIGHT_PAD - STATUS_WIDTH,
            y + 2.0,
            content_right - STATUS_RIGHT_PAD,
            y + 18.0,
        ),
        decoration.indicator,
        theme::mono(label_color, theme::SMALL),
    ))
}

/// Shape the entire name at its natural width, then crop only at the label's
/// viewport. A narrow layout rect would break at spaces or separators first.
pub(super) fn tree_label(viewport: UiRect, name: &str, color: Color) -> Element {
    let width = tree_label_width(name);
    let viewport = UiRect::new(
        viewport.left,
        viewport.top,
        viewport.right.max(viewport.left),
        viewport.bottom,
    );
    clip(viewport, 0.0, 0.0).child(text(
        UiRect::new(
            viewport.left,
            viewport.top,
            viewport.left + width,
            viewport.bottom,
        ),
        name.to_owned(),
        theme::mono(color, theme::UI_SIZE),
    ))
}

pub(super) fn tree_label_width(name: &str) -> f32 {
    crate::ui::tabs::measure(name, theme::UI_SIZE, 400) + TREE_TEXT_PAD
}

/// The badge's text and the width of its chip: the whole text when it fits, else cut short
/// with an ellipsis so one long machine name cannot take the row.
pub(super) fn badge_fit(badge: &str) -> (String, f32) {
    let width = |text: &str| crate::ui::tabs::measure(text, theme::SMALL, 400);
    let room = BADGE_MAX_W - 2.0 * BADGE_PAD_X;
    if width(badge) <= room {
        return (badge.to_owned(), width(badge) + 2.0 * BADGE_PAD_X);
    }
    let mut cut: String = badge.to_owned();
    while !cut.is_empty() && width(&format!("{cut}…")) > room {
        cut.pop();
    }
    (format!("{cut}…"), BADGE_MAX_W)
}

/// A small chip with the root's badge, after its name and never past `right`.
pub(super) fn badge_chip(left: f32, y: f32, right: f32, badge: &str) -> Element {
    let (label, width) = badge_fit(badge);
    let chip = UiRect::new(
        left,
        y + 3.0,
        (left + width).min(right.max(left)),
        y + ROW_H - 3.0,
    );
    let colors = theme::c();
    clip(chip, 0.0, 0.0).child(
        panel(
            UiRect::new(left, chip.top, left + width, chip.bottom),
            VisualStyle::filled(crate::ui::highlight_menu::mix(
                colors.surface,
                colors.accent,
                0.22,
            ))
            .radius(3.0),
        )
        .child(text(
            UiRect::new(left, chip.top, left + width, chip.bottom),
            label,
            crate::ui::highlight_menu::centered(colors.accent, theme::SMALL, 400),
        )),
    )
}
