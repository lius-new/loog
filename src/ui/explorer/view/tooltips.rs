//! Full-path tooltips for truncated rows.
use super::*;

/// A visible row's path, kept outside the scrolling clip so the hint can
/// extend into the editor without being cropped by the drawer.
pub(super) struct PathTip {
    pub(super) row: UiId,
    pub(super) target: UiId,
    pub(super) rect: UiRect,
    pub(super) resource: loog_workspace_api::ResourceRef,
}

pub(super) fn record_path_tip(
    tree: &TreeContext<'_>,
    entry: &Entry,
    row: UiId,
    mut rect: UiRect,
    label_left: f32,
    sticky: bool,
) {
    let Some(resource) = &entry.resource else {
        return;
    };
    rect.left = label_left;
    if !sticky {
        rect.left -= tree.scroll.0;
        rect.top -= tree.scroll.1;
        rect.bottom -= tree.scroll.1;
    }
    if rect.bottom <= tree.rect.top || rect.top >= tree.rect.bottom {
        return;
    }
    // Moving a row by scrolling restarts the delay even if it stays under the pointer.
    let target = UiId::owned(format!(
        "path-tip-{}-{}-{}",
        row.as_str(),
        rect.top.to_bits(),
        rect.left.to_bits()
    ));
    tree.tips.borrow_mut().push(PathTip {
        row,
        target,
        rect,
        resource: resource.clone(),
    });
}

pub(super) fn path_tooltips(tips: Vec<PathTip>, allowed: bool) -> Element {
    Element::new(move |cx| {
        let hovered = allowed
            .then(|| {
                tips.iter().rev().find(|tip| {
                    let flags = cx.context.interaction_flags(&tip.row);
                    flags.hovered && !flags.pressed
                })
            })
            .flatten();
        let ready =
            crate::ui::components::tab_tooltip::ready(&cx, hovered.map(|tip| tip.target.clone()));
        let mut layer = UiElement::group(cx.id.clone(), UiRect::default());
        let Some(tip) = hovered.filter(|tip| Some(&tip.target) == ready.as_ref()) else {
            return layer;
        };
        let path = tip
            .resource
            .local_path()
            .map(crate::ui::display_path)
            .unwrap_or_else(|| tip.resource.display().to_string());
        let viewport = cx.context.viewport();
        let style = theme::mono(theme::c().text_soft, theme::SMALL)
            .wrap(lgui::core::TextWrap::Words)
            .vertical_align(lgui::text::TextVerticalAlign::Top);
        // Shape and paint the same complete string with the same wrapping style.
        // A single-line text node silently drops everything after its first break.
        // Keep the hint's right edge at this item's label, including its depth
        // and scroll offset. Wrap within the space to its left instead of
        // clamping an oversized hint to the same window edge for every row.
        let natural =
            crate::ui::tabs::measure_once(&path, theme::SMALL, 400) + TREE_TEXT_PAD + 18.0;
        // Flip to the right of the label when the left side cannot hold the hint.
        let opens_right = path_tip_opens_right(tip.rect, viewport, natural);
        let room = if opens_right {
            viewport.right - tip.rect.left - 8.0
        } else {
            tip.rect.left - viewport.left - 8.0
        };
        let max_width = room
            .clamp(80.0, 600.0)
            .min((viewport.width() - 16.0).max(20.0));
        let width = natural.min(max_width);
        let text_width = width - 18.0;
        let bounds = UiRect::new(0.0, 0.0, text_width, 10_000.0);
        let request = lgui::text::TextLayoutRequest::for_style(&path, bounds, &style);
        let text_height = lgui::text::layout(&request).map_or_else(
            || {
                (crate::ui::tabs::measure_once(&path, theme::SMALL, 400) / text_width)
                    .ceil()
                    .max(1.0)
                    * 16.0
            },
            |layout| layout.height.ceil(),
        );
        let rect = path_tip_rect(tip.rect, viewport, width, text_height + 8.0, opens_right);
        let (left, top) = (rect.left, rect.top);
        layer = layer.child(
            UiElement::panel(
                UiId::new("explorer-path-tooltip"),
                rect,
                VisualStyle::filled(theme::c().border).radius(4.0),
            )
            // Escape content clips and paint the complete hint above tree rows.
            .render_phase(lgui::core::RenderPhase::Popup)
            .overflow(lgui::core::Overflow::Clip)
            .child(UiElement::panel(
                cx.auto_id(),
                UiRect::new(left + 1.0, top + 1.0, rect.right - 1.0, rect.bottom - 1.0),
                VisualStyle::filled(theme::c().surface).radius(3.0),
            ))
            .child(UiElement::text(
                cx.auto_id(),
                UiRect::new(left + 9.0, top + 4.0, rect.right - 9.0, rect.bottom - 4.0),
                path,
                style,
            )),
        );
        layer
    })
    .key("explorer-path-tips")
}

/// Open to the left of the label unless that side cannot hold the whole hint
/// and the right side has more room.
pub(super) fn path_tip_opens_right(anchor: UiRect, viewport: UiRect, width: f32) -> bool {
    let left_room = (anchor.left - viewport.left - 8.0).max(0.0);
    let right_room = (viewport.right - anchor.left - 8.0).max(0.0);
    left_room < width && right_room > left_room
}

/// Extend toward the editor, with the right edge near the row's label. Prefer
/// the lower left; flip above the row when the lower space cannot hold the hint.
/// With `right`, the left edge sits at the label and the hint extends rightward.
pub(super) fn path_tip_rect(
    anchor: UiRect,
    viewport: UiRect,
    width: f32,
    height: f32,
    right: bool,
) -> UiRect {
    let wanted = if right {
        anchor.left
    } else {
        anchor.left - width
    };
    let left = wanted.clamp(
        viewport.left + 8.0,
        (viewport.right - width - 8.0).max(viewport.left + 8.0),
    );
    let top = if anchor.bottom + 4.0 + height <= viewport.bottom - 8.0 {
        anchor.bottom + 4.0
    } else {
        (anchor.top - height - 4.0).max(viewport.top + 8.0)
    };
    UiRect::new(left, top, left + width, top + height)
}
