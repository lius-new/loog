//! Motion: frames, repaints and clocks of moving nodes.

use super::*;

#[test]
fn a_node_the_extension_moves_turns_on_the_hosts_frames_and_keeps_its_place() {
    let rect = UiRect::new(0.0, 0.0, 600.0, 28.0);
    let build = |row: Arc<Mutex<Arc<Node>>>| -> lgui::application::AppView {
        Arc::new(move |_| {
            group(rect)
                .layout(LayoutSpec::Flex(FlexLayout::default()))
                .child(render(row.lock().unwrap().clone(), Arc::new(|_, _| {})))
        })
    };
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let icon = moving_row(Motion::default()).children[0].children[0]
        .origin
        .public_id();
    let after = moving_row(Motion::default()).children[1].origin.public_id();

    // Where the nodes are with no motion asked for.
    let still = Arc::new(Mutex::new(moving_row(Motion::default())));
    let still_view = build(still);
    let mut plain = lgui::session::UiSession::new();
    plain.render_view(&still_view, rect, UiScale::ONE);
    let place = |session: &lgui::session::UiSession| {
        (
            session.tree().public_node(&icon).unwrap().bounds,
            session.tree().public_node(&after).unwrap().bounds,
        )
    };
    let resting = place(&plain);

    let row = Arc::new(Mutex::new(moving_row(spin_motion(1, true))));
    let view = build(row.clone());
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    assert_eq!(place(&session), resting, "moving it does not move anything");
    let turned = |session: &lgui::session::UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.public_id.as_deref() == Some(icon.as_ref()))
            .and_then(|node| node.compositing_layer)
            .expect("a moving node is a composited layer")
            .transform
            .rotation_degrees_f32()
    };
    assert_eq!(session.runtime().frame_interval_ms(), Some(16));
    session.advance(16.0);
    session.advance(234.0);
    session.render_view(&view, rect, UiScale::ONE);
    let angle = turned(&session);
    assert!(
        (angle - 90.0).abs() < 8.0,
        "a quarter of a turn in 250 ms: {angle}"
    );
    assert_eq!(place(&session), resting, "nor does turning");

    // A change beside it, or in the row around it, does not restart the turn.
    let mut busy_on_the_side = (*moving_row(spin_motion(1, true))).clone();
    busy_on_the_side.properties.background = Some(0x445566);
    let mut sibling = (*busy_on_the_side.children[1]).clone();
    sibling.properties.width = Some(30.0);
    busy_on_the_side.children[1] = Arc::new(sibling);
    *row.lock().unwrap() = Arc::new(busy_on_the_side);
    session.render_view(&view, rect, UiScale::ONE);
    assert_eq!(turned(&session), angle, "the layer was kept, not rebuilt");
    session.advance(250.0);
    session.render_view(&view, rect, UiScale::ONE);
    assert!(turned(&session) > angle + 45.0, "and it kept turning");

    // Stopping it returns the node to rest and ends the frames.
    *row.lock().unwrap() = moving_row(spin_motion(2, false));
    session.render_view(&view, rect, UiScale::ONE);
    session.advance(16.0);
    session.render_view(&view, rect, UiScale::ONE);
    assert_eq!(turned(&session), 0.0);
    assert!(session.runtime().frame_interval_ms().is_none());
}
/// What a window shows when it repaints only what changed is what a full repaint shows.
#[test]
fn repainting_only_what_changed_shows_what_a_full_repaint_shows() {
    use crate::ui::test_support::TestSurface;
    use lgui::assets::RenderResources;
    use lgui::core::PhysicalRect;
    use lgui::renderer::{FrameInfo, FrameReason};
    let (width, height) = (60_u32, 28_u32);
    let rect = UiRect::new(0.0, 0.0, width as f32, height as f32);
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            lgui::icons::SvgIconRegistry::new().with_icon("sync", icondata::VsSync),
        )));
    let mut row = (*moving_row(spin_motion(1, true))).clone();
    let mut mark = (*row.children[0]).clone();
    mark.properties.background = Some(0xffffff);
    mark.properties.padding = 5.0;
    mark.properties.height = Some(24.0);
    let mut icon = (*mark.children[0]).clone();
    icon.properties.icon = Some("sync".into());
    icon.properties.foreground = Some(0x818cf8);
    icon.properties.background = None;
    mark.children = vec![Arc::new(icon)];
    row.children = vec![Arc::new(mark)];
    let row = Arc::new(row);
    let view: lgui::application::AppView = Arc::new(move |_| {
        // Fractional offsets, as in a bar where text before it has a fractional width.
        group(rect)
            .layout(LayoutSpec::Flex(FlexLayout {
                padding: EdgeInsets {
                    left: 3.7,
                    top: 0.35,
                    right: 0.0,
                    bottom: 0.0,
                },
                ..Default::default()
            }))
            .child(render(row.clone(), Arc::new(|_, _| {})))
    });
    let mut session = lgui::session::UiSession::new();
    let first = session.render_view(&view, rect, UiScale::ONE);
    let mut surface = TestSurface::new_opaque(64 << 20);
    let mut full = TestSurface::new_opaque(64 << 20);
    let viewport = PhysicalRect::new(0, 0, width as i32, height as i32);
    let mut counts = Vec::new();
    let mut damage = vec![viewport];
    let mut committed_scene = first.scene;
    let mut shown = Vec::new();
    for index in 0..130_u32 {
        if index > 0 {
            let output = session.advance(16.0);
            let commit = session.render_view(&view, rect, UiScale::ONE);
            // What a window would be told to repaint this frame.
            let mut rects: Vec<UiRect> = commit.damage.dirty.rects().to_vec();
            if let Some(bounds) = output.dirty_bounds {
                rects.push(bounds);
            }
            damage = if commit.damage.dirty.is_full() {
                vec![viewport]
            } else {
                rects
                    .iter()
                    .map(|r| {
                        PhysicalRect::new(
                            r.left.floor() as i32,
                            r.top.floor() as i32,
                            r.right.ceil() as i32,
                            r.bottom.ceil() as i32,
                        )
                    })
                    .collect()
            };
            committed_scene = commit.scene;
        }
        let scene = &committed_scene;
        let reference = session.tree().scene();
        let frame = FrameInfo::new(
            viewport,
            &damage,
            UiScale::ONE,
            FrameReason::SceneChange,
            index == 0,
        );
        lgui::assets::backend::with_render_resources(&context, RenderResources::new(), || {
            surface.draw(scene, &frame).expect("draw")
        });
        let whole = [viewport];
        let everything = FrameInfo::new(
            viewport,
            &whole,
            UiScale::ONE,
            FrameReason::SceneChange,
            true,
        );
        lgui::assets::backend::with_render_resources(&context, RenderResources::new(), || {
            full.draw(&reference, &everything).expect("draw")
        });
        let pixels = surface.pixels().to_vec();
        // Pixels that differ from a full repaint are what a window would show wrongly.
        let ink = pixels
            .iter()
            .zip(full.pixels())
            .filter(|(a, b)| a != b)
            .count();
        counts.push(ink);
        // How much of the white mark (24 by 24) is covered by the icon.
        let covered = (0..24_u32)
            .flat_map(|y| (0..24_u32).map(move |x| (x, y)))
            .filter(|(x, y)| {
                let at = ((y * width + x) * 4) as usize;
                !(pixels[at] > 240 && pixels[at + 1] > 240 && pixels[at + 2] > 240)
            })
            .count();
        shown.push(covered);
    }
    assert!(
        counts.iter().all(|count| *count == 0),
        "bytes differing from a full repaint, per frame: {counts:?}"
    );
    let (least, most) = (shown.iter().min().unwrap(), shown.iter().max().unwrap());
    assert!(
        *least * 10 >= *most * 6,
        "the icon is not whole in every frame; pixels per frame: {shown:?}"
    );
}
/// A status block changes around its icon all the time; the turn must not start over.
#[test]
fn a_turning_node_keeps_its_clock_when_what_is_around_it_changes() {
    let rect = UiRect::new(0.0, 0.0, 600.0, 28.0);
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let icon = moving_row(Motion::default()).children[0].children[0]
        .origin
        .public_id();
    for (name, change) in [
        ("identical rebuild", 0),
        ("root background", 1),
        ("sibling width", 2),
        ("icon foreground", 3),
        ("the row around the icon", 4),
    ] {
        let row = Arc::new(Mutex::new(moving_row(spin_motion(1, true))));
        let shared = row.clone();
        let view: lgui::application::AppView = Arc::new(move |_| {
            group(rect)
                .layout(LayoutSpec::Flex(FlexLayout::default()))
                .child(render(shared.lock().unwrap().clone(), Arc::new(|_, _| {})))
        });
        let mut session = lgui::session::UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        session.advance(16.0);
        session.advance(234.0);
        session.render_view(&view, rect, UiScale::ONE);
        let angle = |session: &lgui::session::UiSession| {
            session
                .tree()
                .nodes()
                .iter()
                .find(|node| node.public_id.as_deref() == Some(icon.as_ref()))
                .and_then(|node| node.compositing_layer)
                .map(|layer| layer.transform.rotation_degrees_f32())
        };
        let before = angle(&session);
        let mut next = (*moving_row(spin_motion(1, true))).clone();
        match change {
            1 => next.properties.background = Some(0x445566),
            2 => {
                let mut sibling = (*next.children[1]).clone();
                sibling.properties.width = Some(30.0);
                next.children[1] = Arc::new(sibling);
            }
            3 => {
                let mut mark = (*next.children[0]).clone();
                let mut child = (*mark.children[0]).clone();
                child.properties.foreground = Some(0x111111);
                mark.children[0] = Arc::new(child);
                next.children[0] = Arc::new(mark);
            }
            4 => {
                let mut mark = (*next.children[0]).clone();
                mark.properties.background = Some(0xffffff);
                next.children[0] = Arc::new(mark);
            }
            _ => {}
        }
        *row.lock().unwrap() = Arc::new(next);
        session.render_view(&view, rect, UiScale::ONE);
        assert_eq!(angle(&session), before, "{name}: the turn started over");
        assert_eq!(before, Some(90.0), "{name}");
    }
}
