//! The overlay scrollbars.

use super::*;

pub(crate) fn vertical_scrollbar(
    pane: PaneId,
    rect: UiRect,
    metrics: ScrollMetrics,
    scroll: f32,
    has_horizontal: bool,
    state: Binding,
) -> Element {
    let corner = if has_horizontal { SCROLLBAR_SIZE } else { 0.0 };
    let track = UiRect::new(
        rect.right - SCROLLBAR_SIZE,
        rect.top,
        rect.right,
        rect.bottom - corner,
    );
    let geometry = thumb_geometry(
        track.top,
        track.height(),
        metrics.viewport_h,
        metrics.content_h,
        scroll,
    );
    let travel = track.height() - geometry.length;

    let st_track_down = state.clone();
    let st_track_move = state.clone();
    let st_track_up = state.clone();
    let track_hit = scrollbar_track(track)
        .key(format!("editor-vertical-scrollbar-track-{}", pane.get()))
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down(move |_cx, pointer| {
            let offset = geometry.length / 2.0;
            let thumb_start = (pointer.point.y - track.top - offset).clamp(0.0, travel);
            let next = scroll_from_thumb(thumb_start, travel, metrics.max_y);
            st_track_down.send(Event::ScrollbarDown {
                vertical: true,
                offset,
                position: Some(next),
            });
        })
        .on_pointer_drag(move |_cx, pointer| {
            st_track_move.send(Event::ScrollbarDrag {
                vertical: true,
                pointer: pointer.point.y,
                start: track.top,
                travel,
                max: metrics.max_y,
            });
        })
        .on_pointer_up(move |_cx, _pointer| {
            st_track_up.send(Event::ScrollbarUp { vertical: true });
        });
    #[cfg(feature = "editor-bench")]
    let track_hit = track_hit.public_id(format!("editor-vertical-scrollbar-track-{}", pane.get()));

    let thumb_rect = UiRect::new(
        track.left,
        geometry.start,
        track.right,
        geometry.start + geometry.length,
    );
    let st_thumb_down = state.clone();
    let st_thumb_move = state.clone();
    let st_thumb_up = state;
    let thumb = scrollbar_thumb(thumb_rect)
        .key(format!("editor-vertical-scrollbar-thumb-{}", pane.get()))
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down(move |_cx, pointer| {
            st_thumb_down.send(Event::ScrollbarDown {
                vertical: true,
                offset: pointer.point.y - geometry.start,
                position: None,
            });
        })
        .on_pointer_drag(move |_cx, pointer| {
            st_thumb_move.send(Event::ScrollbarDrag {
                vertical: true,
                pointer: pointer.point.y,
                start: track.top,
                travel,
                max: metrics.max_y,
            });
        })
        .on_pointer_up(move |_cx, _pointer| {
            st_thumb_up.send(Event::ScrollbarUp { vertical: true });
        });
    #[cfg(feature = "editor-bench")]
    let thumb = thumb.public_id(format!("editor-vertical-scrollbar-thumb-{}", pane.get()));

    group(track)
        .key(format!("editor-vertical-scrollbar-{}", pane.get()))
        .child(track_hit)
        .child(thumb)
}

/// The square where both scrollbars meet. It keeps the arrow cursor over the
/// content that runs beneath it and swallows clicks there.
pub(crate) fn scrollbar_corner(pane: PaneId, rect: UiRect) -> Element {
    scrollbar_track(UiRect::new(
        rect.right - SCROLLBAR_SIZE,
        rect.bottom - SCROLLBAR_SIZE,
        rect.right,
        rect.bottom,
    ))
    .key(format!("editor-scrollbar-corner-{}", pane.get()))
    .event_policy(EventPolicy::INTERACTIVE)
}

pub(crate) fn horizontal_scrollbar(
    pane: PaneId,
    rect: UiRect,
    code_left: f32,
    metrics: ScrollMetrics,
    scroll: f32,
    has_vertical: bool,
    state: Binding,
) -> Element {
    let corner = if has_vertical { SCROLLBAR_SIZE } else { 0.0 };
    let track = UiRect::new(
        code_left,
        rect.bottom - SCROLLBAR_SIZE,
        rect.right - corner,
        rect.bottom,
    );
    let geometry = thumb_geometry(
        track.left,
        track.width(),
        metrics.viewport_w,
        metrics.content_w,
        scroll,
    );
    let travel = track.width() - geometry.length;

    let st_track_down = state.clone();
    let st_track_move = state.clone();
    let st_track_up = state.clone();
    let track_hit = scrollbar_track(track)
        .key(format!("editor-horizontal-scrollbar-track-{}", pane.get()))
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down(move |_cx, pointer| {
            let offset = geometry.length / 2.0;
            let thumb_start = (pointer.point.x - track.left - offset).clamp(0.0, travel);
            let next = scroll_from_thumb(thumb_start, travel, metrics.max_x);
            st_track_down.send(Event::ScrollbarDown {
                vertical: false,
                offset,
                position: Some(next),
            });
        })
        .on_pointer_drag(move |_cx, pointer| {
            st_track_move.send(Event::ScrollbarDrag {
                vertical: false,
                pointer: pointer.point.x,
                start: track.left,
                travel,
                max: metrics.max_x,
            });
        })
        .on_pointer_up(move |_cx, _pointer| {
            st_track_up.send(Event::ScrollbarUp { vertical: false });
        });

    let thumb_rect = UiRect::new(
        geometry.start,
        track.top,
        geometry.start + geometry.length,
        track.bottom,
    );
    let st_thumb_down = state.clone();
    let st_thumb_move = state.clone();
    let st_thumb_up = state;
    let thumb = scrollbar_thumb(thumb_rect)
        .key(format!("editor-horizontal-scrollbar-thumb-{}", pane.get()))
        .event_policy(EventPolicy::INTERACTIVE)
        .on_pointer_down(move |_cx, pointer| {
            st_thumb_down.send(Event::ScrollbarDown {
                vertical: false,
                offset: pointer.point.x - geometry.start,
                position: None,
            });
        })
        .on_pointer_drag(move |_cx, pointer| {
            st_thumb_move.send(Event::ScrollbarDrag {
                vertical: false,
                pointer: pointer.point.x,
                start: track.left,
                travel,
                max: metrics.max_x,
            });
        })
        .on_pointer_up(move |_cx, _pointer| {
            st_thumb_up.send(Event::ScrollbarUp { vertical: false });
        });

    group(track)
        .key(format!("editor-horizontal-scrollbar-{}", pane.get()))
        .child(track_hit)
        .child(thumb)
}
