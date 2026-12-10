//! File drawer chrome: the icon helper used across drawer views and the
//! pieces shared by its collapsible sections (a title bar that folds the
//! section and a rule above it that moves the split).

use std::sync::Arc;

use lgui::core::{
    CursorIcon, EventPolicy, IconStyle, PointerButton, SemanticRole, Semantics, UiElement, UiId,
    precompiled,
};
use lgui::prelude::{Element, UiRect, VisualStyle, panel, text};
use lgui::text::TextVerticalAlign;

use crate::ui::theme;

/// A collapsible section under the file tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawerSection {
    Search,
    Outline,
}

/// Height of a section's bar, which is all that shows while it is collapsed.
pub const SECTION_H: f32 = theme::TABS_H;

/// `id` must be unique in the frame: elements sharing one replace each
/// other, so repeated rows need ids such as `UiId::owned(format!(..))`.
pub fn drawer_icon(
    id: impl Into<UiId>,
    key: &'static str,
    rect: UiRect,
    color: lgui::prelude::Color,
) -> Element {
    precompiled(UiElement::icon(id.into(), rect, key).icon_style(IconStyle::new(color)))
}

pub(crate) fn section_chevron(
    id: impl Into<UiId>,
    slot: UiRect,
    open: bool,
    color: lgui::prelude::Color,
) -> Element {
    // The labels sit above the row center, and the down glyph sits lower in its icon box.
    let (key, y_offset) = if open {
        ("chevron-down", -1.5)
    } else {
        ("chevron-right", -1.0)
    };
    drawer_icon(
        id,
        key,
        theme::icon_rect(slot).translate(0.0, y_offset),
        color,
    )
}

/// The bar of a collapsible section: a chevron and title that fold it, and an
/// optional figure after the title. `reserved` is the width kept free on the
/// right for the section's own buttons, which the caller adds as children; they
/// sit beside the fold target, so pressing one never folds the section.
/// `key` names the section's elements, as in `"{key}-section"`.
pub fn section_bar(
    rect: UiRect,
    key: &'static str,
    title: &'static str,
    open: bool,
    figure: Option<String>,
    reserved: f32,
    toggle: Arc<dyn Fn() + Send + Sync>,
) -> Element {
    let target = UiRect::new(rect.left, rect.top, rect.right - reserved, rect.bottom);
    let title_left = rect.left + 25.0;
    let title_style =
        theme::sans(theme::c().text_muted, 11.0).vertical_align(TextVerticalAlign::XCenter);
    let mut target_element = panel(target, VisualStyle::default())
        .key(format!("{key}-section"))
        .semantics({
            let mut semantics = Semantics::new(SemanticRole::Button).name(title);
            semantics.state.expanded = Some(open);
            semantics
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Pointer)
        .on_click(move || toggle())
        .child(section_chevron(
            UiId::owned(format!("{key}-section-chevron")),
            UiRect::new(rect.left + 9.0, rect.top, rect.left + 21.0, rect.bottom),
            open,
            theme::c().text_dim,
        ))
        .child(text(
            UiRect::new(
                title_left,
                rect.top,
                (target.right - 4.0).max(title_left),
                rect.bottom,
            ),
            title,
            title_style,
        ));
    if let Some(figure) = figure {
        let title_width = crate::ui::components::text::SingleLineText::new(
            title,
            UiRect::new(0.0, 0.0, 1000.0, rect.height()),
            title_style,
        )
        .width();
        let left = title_left + title_width + 6.0;
        if left + 8.0 < target.right {
            target_element = target_element.child(text(
                UiRect::new(left, rect.top, target.right - 4.0, rect.bottom),
                figure,
                theme::sans(theme::c().text_ghost, 10.0),
            ));
        }
    }
    panel(rect, VisualStyle::filled(theme::c().sidebar)).child(target_element)
}

/// What the divider above an open section reports while it is dragged.
#[derive(Clone)]
pub struct DividerEvents {
    pub start: Arc<dyn Fn() + Send + Sync>,
    /// The pointer's vertical position.
    pub drag: Arc<dyn Fn(f32) + Send + Sync>,
    pub end: Arc<dyn Fn() + Send + Sync>,
}

/// The rule along the top of `rect`. While the section is open it can be
/// dragged to move the split; a collapsed section only draws the rule.
pub fn section_divider(
    key: &'static str,
    rect: UiRect,
    active: bool,
    events: Option<DividerEvents>,
) -> Element {
    let line = UiRect::new(rect.left, rect.top, rect.right, rect.top + 1.0);
    let Some(events) = events else {
        return panel(line, VisualStyle::filled(theme::c().border));
    };
    let (start, drag, end) = (events.start, events.drag, events.end);
    crate::ui::components::resize_handle::render(
        format!("{key}-split-handle"),
        UiRect::new(rect.left, rect.top - 3.0, rect.right, rect.top + 4.0),
        line,
        CursorIcon::ResizeVertical,
        active,
    )
    .on_pointer_down_with_button(move |_cx, _p, button| {
        if button == PointerButton::Left {
            start();
        }
    })
    .on_pointer_drag(move |_cx, p| drag(p.point.y))
    .on_pointer_up(move |_cx, _p| end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lgui::application::ApplicationContext;
    use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[cfg(windows)]
    #[test]
    fn section_chevrons_align_with_painted_titles_at_windows_display_scales() {
        use crate::ui::test_support::{TestSurface, install_text_environment};
        use lgui::core::PhysicalRect;
        use lgui::renderer::{FrameInfo, FrameReason};

        let context = ApplicationContext::empty(Default::default());
        let _fonts = install_text_environment(&context);
        context
            .resources()
            .provide(lgui::icons::IconRegistration(Arc::new(
                lgui::icons::SvgIconRegistry::new()
                    .with_icon("chevron-down", icondata::VsChevronDown)
                    .with_icon("chevron-right", icondata::VsChevronRight),
            )));
        let mut misaligned = Vec::new();
        for title in ["Search", "Outline", "Changes"] {
            let is_changes = title == "Changes";
            let row_height = if is_changes { 26.0 } else { SECTION_H };
            let viewport = UiRect::new(0.0, 0.0, 120.0, row_height);
            for open in [false, true] {
                let view: lgui::application::AppView = Arc::new(move |_| {
                    if is_changes {
                        let palette = theme::c();
                        return panel(viewport, VisualStyle::filled(palette.sidebar))
                            .child(section_chevron(
                                "changes-test",
                                UiRect::new(6.0, 0.0, 18.0, row_height),
                                open,
                                palette.text_ghost,
                            ))
                            .child(text(
                                UiRect::new(24.0, 0.0, viewport.right, row_height),
                                title,
                                theme::sans(palette.text_soft, 12.0)
                                    .vertical_align(TextVerticalAlign::XCenter),
                            ));
                    }
                    section_bar(
                        viewport,
                        "alignment",
                        title,
                        open,
                        None,
                        0.0,
                        Arc::new(|| {}),
                    )
                });
                for factor in [1.0, 1.25, 1.5, 2.0] {
                    let scale = UiScale::new(factor);
                    let width = (viewport.width() * factor).round() as usize;
                    let height = (viewport.height() * factor).round() as usize;
                    let mut session = UiSession::new();
                    session.render_view(&view, viewport, scale);
                    let frame = FrameInfo::new(
                        PhysicalRect::new(0, 0, width as i32, height as i32),
                        &[],
                        scale,
                        FrameReason::SceneChange,
                        true,
                    );
                    let mut surface = TestSurface::new(1024 * 1024);
                    lgui::assets::backend::with_render_resources(
                        &context,
                        lgui::RenderResources::new(),
                        || surface.draw(&session.tree().scene().project_to_physical(scale), &frame),
                    )
                    .unwrap();
                    let ink_center = |columns: std::ops::Range<usize>| {
                        let pixels = surface.pixels();
                        let mut rows = (0..height).filter(|&y| {
                            let row = &pixels[y * width * 4..(y + 1) * width * 4];
                            columns.clone().any(|x| {
                                row[x * 4..x * 4 + 3]
                                    .iter()
                                    .zip(&row[..3])
                                    .any(|(&ink, &background)| ink.abs_diff(background) > 12)
                            })
                        });
                        let first = rows.next().expect("visible ink");
                        (first + rows.next_back().unwrap_or(first)) as f32 / 2.0
                    };
                    let split = (24.0 * factor).round() as usize;
                    let arrow = ink_center(1..split);
                    // Measure the letter bodies before the descending `g` in Changes.
                    let label_right = if is_changes {
                        (48.0 * factor).round() as usize
                    } else {
                        width
                    };
                    let label = ink_center(split..label_right);
                    if (arrow - label).abs() > factor.max(1.0) {
                        misaligned.push(format!(
                            "{title}, open={open}, scale={factor}: arrow={arrow}, label={label}"
                        ));
                    }
                }
            }
        }
        assert!(misaligned.is_empty(), "{}", misaligned.join("\n"));
    }

    #[test]
    fn clicking_the_title_folds_but_clicking_a_button_beside_it_does_not() {
        let viewport = UiRect::new(0.0, 0.0, 300.0, 100.0);
        let folds = Arc::new(AtomicUsize::new(0));
        let counter = folds.clone();
        let view: lgui::application::AppView = Arc::new(move |_| {
            let counter = counter.clone();
            section_bar(
                UiRect::new(0.0, 0.0, 300.0, SECTION_H),
                "test",
                "Test",
                true,
                Some("12".to_owned()),
                40.0,
                Arc::new(move || {
                    counter.fetch_add(1, Ordering::SeqCst);
                }),
            )
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let context = ApplicationContext::empty(Default::default());
        let mut click = |x: f32| {
            for input in [
                InputEvent::PointerDown {
                    pointer: PointerData::mouse(Point::new(x, 14.0)),
                    button: PointerButton::Left,
                },
                InputEvent::PointerUp {
                    pointer: PointerData::mouse(Point::new(x, 14.0)),
                    button: PointerButton::Left,
                },
            ] {
                session.dispatch_input(
                    input,
                    &context,
                    &lgui::window::WindowId::new("drawer-test"),
                );
            }
        };
        click(120.0);
        assert_eq!(folds.load(Ordering::SeqCst), 1);
        click(290.0);
        assert_eq!(
            folds.load(Ordering::SeqCst),
            1,
            "the reserved strip is free"
        );
    }
}
