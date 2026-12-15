//! Opaque separators aligned to the display's physical pixel grid.

use lgui::core::{PhysicalRect, Point, UiElement, UiScale};
use lgui::prelude::{Color, Element, UiRect, VisualStyle};

use crate::ui::theme;

/// Where the line lies in the rect it is given.
#[derive(Clone, Copy)]
enum Edge {
    Top,
    Bottom,
    /// Centered between the top and bottom of the rect.
    Middle,
    Left,
    Right,
    /// Centered between the left and right of the rect.
    Center,
}

/// A rule along the bottom edge of `rect`.
pub fn bottom(rect: UiRect) -> Element {
    line(rect, Edge::Bottom, scaled_border)
}

/// A rule along the top edge of `rect`; only `rect`'s top, left and right are read.
pub fn top(rect: UiRect) -> Element {
    line(rect, Edge::Top, scaled_border)
}

/// A rule across the middle of `rect`, such as between the groups of a menu.
pub fn middle(rect: UiRect) -> Element {
    line(rect, Edge::Middle, scaled_border)
}

/// A rule down the left edge of `rect`.
pub fn left(rect: UiRect) -> Element {
    line(rect, Edge::Left, scaled_border)
}

/// A rule down the right edge of `rect`.
pub fn right(rect: UiRect) -> Element {
    line(rect, Edge::Right, scaled_border)
}

/// A rule down the middle of `rect`.
pub fn center(rect: UiRect) -> Element {
    line(rect, Edge::Center, scaled_border)
}

pub fn bottom_pixel(rect: UiRect, color: Color) -> Element {
    line(rect, Edge::Bottom, move |_| (1, color))
}

pub fn top_pixel(rect: UiRect, color: Color) -> Element {
    line(rect, Edge::Top, move |_| (1, color))
}

#[derive(Clone, Copy)]
pub enum VerticalPlacement {
    Scrolled(f32, f32),
    /// Restore a guide over a row whose fill touches partial pixels at its edges.
    Overlay(f32, f32),
}

pub fn vertical_pixel(
    start: Point,
    bottom: f32,
    viewport: UiRect,
    placement: VerticalPlacement,
    color: Color,
) -> Element {
    Element::new(move |cx| {
        match vertical_pixel_rect(start, bottom, viewport, placement, cx.context.scale()) {
            Some(rect) => UiElement::panel(cx.id, rect, VisualStyle::filled(color)),
            None => UiElement::group(cx.id, UiRect::default()),
        }
    })
}

/// Snap a guide after scroll, using only whole pixels inside the viewport.
pub fn vertical_pixel_rect(
    start: Point,
    bottom: f32,
    viewport: UiRect,
    placement: VerticalPlacement,
    scale: UiScale,
) -> Option<UiRect> {
    let (scroll_x, scroll_y) = match placement {
        VerticalPlacement::Scrolled(x, y) | VerticalPlacement::Overlay(x, y) => (x, y),
    };
    if start.x < viewport.left + scroll_x || start.x >= viewport.right + scroll_x {
        return None;
    }
    let clip = scale.physical_ui_rect(viewport);
    let left = clip.left.ceil() as i32;
    let right = clip.right.floor() as i32;
    let top = start.y - scroll_y;
    let bottom = bottom - scroll_y;
    let (top, bottom) = match placement {
        VerticalPlacement::Scrolled(..) => {
            (scale.physical_value(top), scale.physical_value(bottom))
        }
        VerticalPlacement::Overlay(..) => (
            (top * scale.factor()).floor() as i32,
            (bottom * scale.factor()).ceil() as i32,
        ),
    };
    let top = top.max(clip.top.ceil() as i32);
    let bottom = bottom.min(clip.bottom.floor() as i32);
    if left >= right || top >= bottom {
        return None;
    }
    let x = scale
        .physical_value(start.x - scroll_x)
        .clamp(left, right - 1);
    // The scrolling clip will translate the element back to the snapped position.
    Some(
        scale
            .logical_rect(PhysicalRect::new(x, top, x + 1, bottom))
            .translate(scroll_x, scroll_y),
    )
}

fn scaled_border(scale: UiScale) -> (i32, Color) {
    (scale.physical_length(1.0), theme::c().border)
}

fn line(rect: UiRect, edge: Edge, style: impl Fn(UiScale) -> (i32, Color) + 'static) -> Element {
    Element::new(move |cx| {
        let scale = cx.context.scale();
        crate::ui::device_scale::observe(scale.factor());
        let (width, color) = style(scale);
        let at = |logical| scale.physical_value(logical);
        let (left, top, right, bottom) =
            (at(rect.left), at(rect.top), at(rect.right), at(rect.bottom));
        let physical = match edge {
            Edge::Top => PhysicalRect::new(left, top, right, top + width),
            Edge::Bottom => PhysicalRect::new(left, bottom - width, right, bottom),
            Edge::Middle => {
                let y = at((rect.top + rect.bottom) / 2.0) - width / 2;
                PhysicalRect::new(left, y, right, y + width)
            }
            Edge::Left => PhysicalRect::new(left, top, left + width, bottom),
            Edge::Right => PhysicalRect::new(right - width, top, right, bottom),
            Edge::Center => {
                let x = at((rect.left + rect.right) / 2.0) - width / 2;
                PhysicalRect::new(x, top, x + width, bottom)
            }
        };
        UiElement::panel(
            cx.id,
            scale.logical_rect(physical),
            VisualStyle::filled(color),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lgui::application::AppView;
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;
    use std::sync::Arc;

    type Rule = fn(UiRect) -> Element;

    /// The alpha of every pixel the rule covers along the viewport's middle column, or middle
    /// row when `along_x`.
    fn coverage(rule: Rule, rect: UiRect, factor: f32, along_x: bool) -> Vec<u8> {
        use crate::ui::test_support::TestSurface;

        let viewport = UiRect::new(0.0, 0.0, 128.0, 128.0);
        let scale = UiScale::new(factor);
        let size = (128.0 * factor).round() as usize;
        let view: AppView = Arc::new(move |_| rule(rect));
        let mut session = UiSession::new();
        session.render_view(&view, viewport, scale);
        let frame = FrameInfo::new(
            PhysicalRect::new(0, 0, size as i32, size as i32),
            &[],
            scale,
            FrameReason::SceneChange,
            true,
        );
        let mut surface = TestSurface::new(1024 * 1024);
        surface
            .draw(&session.tree().scene().project_to_physical(scale), &frame)
            .unwrap();
        let sample = (64.0 * factor).round() as usize;
        (0..size)
            .map(|offset| {
                let (x, y) = if along_x {
                    (offset, sample)
                } else {
                    (sample, offset)
                };
                surface.pixels()[(y * size + x) * 4 + 3]
            })
            .filter(|alpha| *alpha > 0)
            .collect()
    }

    #[test]
    fn rules_are_crisp_at_fractional_positions_and_display_scales() {
        for factor in [1.0_f32, 1.25, 1.5, 2.0] {
            for at in [50.0, 50.25, 50.5, 50.75] {
                let horizontal = UiRect::new(8.0, at, 120.0, at + 9.0);
                let vertical = UiRect::new(at, 8.0, at + 9.0, 120.0);
                let cases: [(&str, Rule, UiRect, bool); 6] = [
                    ("top", top, horizontal, false),
                    ("bottom", bottom, horizontal, false),
                    ("middle", middle, horizontal, false),
                    ("left", left, vertical, true),
                    ("right", right, vertical, true),
                    ("center", center, vertical, true),
                ];
                for (name, rule, rect, along_x) in cases {
                    let alphas = coverage(rule, rect, factor, along_x);
                    assert_eq!(
                        alphas.len(),
                        factor.round() as usize,
                        "{name} scale={factor} at={at} alpha={alphas:?}"
                    );
                    assert!(
                        alphas.iter().all(|alpha| *alpha == 255),
                        "{name} scale={factor} at={at} alpha={alphas:?}"
                    );
                }
            }
        }
    }
}
