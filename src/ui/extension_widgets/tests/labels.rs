//! Compact buttons and automatic text sizing.

use super::*;

#[test]
fn compact_button_paints_the_whole_centered_label_at_fractional_scales() {
    use crate::ui::test_support::TestSurface;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::assets::RenderResources;
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;

    let rect = UiRect::new(0.0, 0.0, 200.0, 24.0);
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    for label in ["85%", "100%", "400%"] {
        let mut button = (*node(Kind::Button)).clone();
        button.properties.text = Some(label.into());
        button.properties.width = Some(40.0);
        button.properties.height = Some(24.0);
        button.properties.padding = 0.0;
        button.properties.background = None;
        button.properties.foreground = Some(0xffffffff);
        let button = Arc::new(button);
        let id = button.origin.public_id();
        let actual: AppView =
            Arc::new(move |_| group(rect).child(render(button.clone(), Arc::new(|_, _| {}))));
        let reference: AppView = Arc::new(move |_| {
            group(rect).child(text(
                UiRect::new(-60.0, 0.0, 100.0, 24.0),
                label,
                theme::mono(Color::WHITE, theme::SMALL).centered(),
            ))
        });
        for factor in [1.0, 1.25, 1.5, 2.0] {
            let scale = UiScale::new(factor);
            let bounds = PhysicalRect::new(0, 0, (200.0 * factor) as i32, (24.0 * factor) as i32);
            let damage = [bounds];
            let frame = FrameInfo::new(bounds, &damage, scale, FrameReason::SceneChange, true);
            let mut actual_session = UiSession::new();
            let picture = actual_session.render_view(&actual, rect, scale);
            assert_eq!(
                actual_session
                    .tree()
                    .public_node(&id)
                    .unwrap()
                    .bounds
                    .width(),
                40.0
            );
            let mut expected_session = UiSession::new();
            let expected = expected_session.render_view(&reference, rect, scale);
            let mut actual_pixels = TestSurface::new_opaque(1 << 20);
            let mut expected_pixels = TestSurface::new_opaque(1 << 20);
            lgui::assets::backend::with_render_resources(&context, RenderResources::new(), || {
                actual_pixels
                    .draw(&picture.scene.project_to_physical(scale), &frame)
                    .unwrap();
                expected_pixels
                    .draw(&expected.scene.project_to_physical(scale), &frame)
                    .unwrap();
            });
            assert!(
                expected_pixels
                    .pixels()
                    .chunks_exact(4)
                    .any(|pixel| pixel[0] != 0)
            );
            assert!(
                actual_pixels.pixels() == expected_pixels.pixels(),
                "{label} at scale {factor} differs from the full centered label"
            );
        }
    }
}

#[test]
fn auto_text_slack_keeps_a_ten_pixel_gap_without_clipping_words() {
    use crate::ui::test_support::TestSurface;
    use lgui::assets::RenderResources;
    use lgui::renderer::{FrameInfo, FrameReason};
    let rect = UiRect::new(0.0, 0.0, 600.0, 28.0);
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    for words in ["Status: Ready", "Indexing a workspace", "状态：就绪 😀"] {
        let natural = crate::ui::tabs::measure(words, theme::SMALL, 400);
        let mut body = (*node(Kind::Text)).clone();
        body.origin.id = "body".into();
        body.origin.node = 2;
        body.properties.id = "body".into();
        body.properties.text = Some(words.into());
        body.properties.width = None;
        let public = body.origin.public_id();
        let mut after = (*node(Kind::Block)).clone();
        after.origin.id = "after".into();
        after.origin.node = 3;
        after.properties.id = "after".into();
        after.properties.text = None;
        after.properties.width = Some(24.0);
        after.properties.background = None;
        let next = after.origin.public_id();
        let mut row = (*node(Kind::Row)).clone();
        row.properties.text = None;
        row.properties.width = None;
        row.properties.background = None;
        row.properties.gap = 10.0;
        row.children = vec![Arc::new(body), Arc::new(after)];
        let row = Arc::new(row);
        let view: lgui::application::AppView = Arc::new(move |_| {
            group(rect)
                .layout(LayoutSpec::Flex(FlexLayout::default()))
                .child(render(row.clone(), Arc::new(|_, _| {})))
        });
        // Independent native reference: a measured, clipped slot with a wider
        // paragraph painting area, followed by the normal layout gap. Matching
        // the clip also matches subpixel coverage at fractional display scales.
        let reference: lgui::application::AppView = Arc::new(move |_| {
            group(rect)
                .layout(LayoutSpec::Flex(FlexLayout {
                    gap: 10.0,
                    ..Default::default()
                }))
                .child(
                    group(UiRect::new(0.0, 0.0, natural, 28.0))
                        .size_constraints(SizeConstraints::new(
                            Dimension::Points(natural),
                            Dimension::Points(28.0),
                        ))
                        .overflow(Overflow::Clip)
                        .child(text(
                            UiRect::new(0.0, 0.0, natural + crate::ui::tabs::TEXT_MARGIN, 28.0),
                            words,
                            theme::mono(Color::WHITE, theme::SMALL),
                        )),
                )
                .child(group(UiRect::new(0.0, 0.0, 24.0, 28.0)))
        });
        for factor in [1.0, 1.25, 1.5, 2.0] {
            let scale = UiScale::new(factor);
            let mut session = lgui::session::UiSession::new();
            let actual = session.render_view(&view, rect, scale);
            let bounds = session.tree().public_node(&public).unwrap().bounds;
            let after = session.tree().public_node(&next).unwrap().bounds;
            assert!(
                (bounds.width() - natural).abs() < 0.1,
                "{words}: paint slack widened layout"
            );
            assert!(
                (after.left - bounds.right - 10.0).abs() < 0.1,
                "{words}: incorrect gap"
            );
            let mut expected_session = lgui::session::UiSession::new();
            let expected = expected_session.render_view(&reference, rect, scale);
            let viewport = PhysicalRect::new(
                0,
                0,
                (600.0 * factor).ceil() as i32,
                (28.0 * factor).ceil() as i32,
            );
            let damage = [viewport];
            let frame = FrameInfo::new(viewport, &damage, scale, FrameReason::SceneChange, true);
            let mut actual_pixels = TestSurface::new_opaque(4 << 20);
            let mut expected_pixels = TestSurface::new_opaque(4 << 20);
            lgui::assets::backend::with_render_resources(&context, RenderResources::new(), || {
                actual_pixels
                    .draw(&actual.scene.project_to_physical(scale), &frame)
                    .unwrap();
                expected_pixels
                    .draw(&expected.scene.project_to_physical(scale), &frame)
                    .unwrap();
            });
            assert!(
                actual_pixels.pixels() == expected_pixels.pixels(),
                "{words}, scale {factor}: text differs from the complete native paragraph; actual text {:?}, reference text {:?}, first differing bytes {:?}",
                session
                    .tree()
                    .nodes()
                    .iter()
                    .filter(|node| node.text.is_some())
                    .map(|node| (node.text.as_deref(), node.layout_rect))
                    .collect::<Vec<_>>(),
                expected_session
                    .tree()
                    .nodes()
                    .iter()
                    .filter(|node| node.text.is_some())
                    .map(|node| (node.text.as_deref(), node.layout_rect))
                    .collect::<Vec<_>>(),
                actual_pixels
                    .pixels()
                    .iter()
                    .zip(expected_pixels.pixels())
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .take(12)
                    .map(|(index, (a, b))| (
                        index / 4 % viewport.width() as usize,
                        index / 4 / viewport.width() as usize,
                        *a,
                        *b
                    ))
                    .collect::<Vec<_>>()
            );
        }
    }
}
