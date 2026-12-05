//! Shared containers, progress repaints and status icons.

use super::*;

#[test]
fn a_shared_region_reuses_one_native_container_across_contexts_and_owners() {
    use crate::features::extensions::ui::{FlatNode, Model};
    let rect = UiRect::new(0.0, 0.0, 600.0, 28.0);
    let candidate = |context: &str, priority| {
        let value = node(Kind::Text);
        FlatNode {
            node: 1,
            parent: None,
            properties: value.properties.clone(),
            motion: Default::default(),
            attachment: Attachment::Shared {
                key: "example.shared".into(),
                contexts: Some(vec![context.into()]),
                priority,
                placement: Box::new(Attachment::Relative {
                    target: "native.anchor".into(),
                    relation: Relation::Before,
                    order: 10,
                }),
            },
        }
    };
    let mut model = Model::default();
    model.begin_session(1);
    model.replace(1, "first".into(), 1, vec![candidate("file-a", 2)]);
    model.replace(1, "second".into(), 1, vec![candidate("file-a", 1)]);
    model.replace(1, "third".into(), 1, vec![candidate("file-b", 99)]);
    let model = Arc::new(Mutex::new(model));
    let read = model.clone();
    let context = Arc::new(Mutex::new(String::from("file-a")));
    let active = context.clone();
    let view: lgui::application::AppView = Arc::new(move |_| {
        group(rect)
            .child(
                group(rect)
                    .layout(LayoutSpec::Flex(FlexLayout::default()))
                    .child(group(UiRect::new(0.0, 0.0, 60.0, 28.0)).public_id("native.anchor")),
            )
            .child(layer(
                rect,
                read.lock()
                    .unwrap()
                    .roots_for(Some(&active.lock().unwrap())),
                Arc::new(|_, _| {}),
            ))
    });
    let app = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&app);
    let mut session = lgui::session::UiSession::new();
    let region = "shared-ui.14:example.shared";
    let container = |session: &lgui::session::UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .filter(|node| node.public_id.as_deref() == Some(region))
            .map(|node| node.id.clone())
            .collect::<Vec<_>>()
    };
    session.render_view(&view, rect, UiScale::ONE);
    let original = container(&session);
    assert_eq!(original.len(), 1);
    assert!(session.tree().public_node(region).unwrap().bounds.width() >= 120.0);
    model.lock().unwrap().remove(1, "first");
    session.render_view(&view, rect, UiScale::ONE);
    assert_eq!(
        container(&session),
        original,
        "removing the creator retains the shared native container"
    );
    *context.lock().unwrap() = "file-b".into();
    session.render_view(&view, rect, UiScale::ONE);
    assert_eq!(
        container(&session),
        original,
        "switching context changes private content, not the region"
    );
    *context.lock().unwrap() = "unrelated".into();
    session.render_view(&view, rect, UiScale::ONE);
    assert!(container(&session).is_empty());
}
#[test]
fn progress_and_pointer_repaints_preserve_the_loading_icon() {
    let rect = UiRect::new(0.0, 0.0, 600.0, 24.0);
    let mut initial = (*moving_row(spin_motion(1, true))).clone();
    let icon = initial.children[0].children[0].clone();
    let public = icon.origin.public_id();
    let mut body = (*initial.children[1]).clone();
    body.properties.kind = Kind::Text;
    body.properties.width = None;
    body.properties.height = Some(24.0);
    body.properties.text = Some("Starting".into());
    initial.children = vec![icon, Arc::new(body)];
    initial.properties.height = Some(24.0);
    initial.attachment = Attachment::Relative {
        target: "statusbar.cursor-position".into(),
        relation: Relation::Before,
        order: 100,
    };
    let shared = Arc::new(Mutex::new(Arc::new(initial)));
    let read = shared.clone();
    let view: lgui::application::AppView = Arc::new(move |_| {
        group(rect)
            .child(
                group(rect)
                    .layout(LayoutSpec::Flex(FlexLayout {
                        justify: Justify::End,
                        ..Default::default()
                    }))
                    .child(
                        group(UiRect::new(0.0, 0.0, 60.0, 24.0))
                            .public_id("statusbar.cursor-position"),
                    ),
            )
            .child(layer(
                rect,
                vec![read.lock().unwrap().clone()],
                Arc::new(|_, _| {}),
            ))
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let angle = |session: &lgui::session::UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.public_id.as_deref() == Some(public.as_ref()))
            .unwrap()
            .compositing_layer
            .unwrap()
            .transform
            .rotation_degrees_f32()
    };
    for index in 1..60 {
        session.advance(16.0);
        let before = angle(&session);
        let mut next = (**shared.lock().unwrap()).clone();
        let mut body = (*next.children[1]).clone();
        body.properties.text = Some(format!("Indexing {} files: {}%", index * 127, index));
        next.children[1] = Arc::new(body);
        *shared.lock().unwrap() = Arc::new(next);
        session.render_view(&view, rect, UiScale::ONE);
        assert_eq!(angle(&session), before, "progress {index} reset the spin");
        let bounds = session.tree().public_node(&public).unwrap().bounds;
        for point in [
            Point::new(bounds.left + 7.0, bounds.top + 7.0),
            Point::new(1.0, 1.0),
        ] {
            input(
                &mut session,
                &context,
                InputEvent::PointerMove(PointerData::mouse(point)),
            );
            session.render_view(&view, rect, UiScale::ONE);
            assert_eq!(angle(&session), before, "pointer {index} reset the spin");
        }
    }
}
#[test]
fn inline_paths_remain_visible_while_rotating_without_a_registered_icon() {
    use crate::ui::test_support::TestSurface;
    use lgui::assets::RenderResources;
    use lgui::renderer::{FrameInfo, FrameReason};
    let rect = UiRect::new(0.0, 0.0, 60.0, 24.0);
    let context = lgui::application::ApplicationContext::empty(Default::default());
    for factor in [1.0, 1.25, 1.5, 2.0] {
        let mut icon = (*node(Kind::Icon)).clone();
        icon.properties.width = Some(14.0);
        icon.properties.height = Some(14.0);
        icon.properties.background = None;
        icon.properties.foreground = Some(0x818cf8);
        icon.properties.icon = Some("svg-path:20x20:M10 2A8 8 0 0 0 2 10H4A6 6 0 0 1 10 4Z".into());
        icon.motion = spin_motion(1, true);
        let public = icon.origin.public_id();
        let icon = Arc::new(icon);
        let view: lgui::application::AppView = Arc::new(move |_| {
            group(rect)
                .layout(LayoutSpec::Flex(FlexLayout {
                    padding: EdgeInsets::all(5.0),
                    ..Default::default()
                }))
                .child(render(icon.clone(), Arc::new(|_, _| {})))
        });
        let scale = UiScale::new(factor);
        let mut session = lgui::session::UiSession::new();
        let viewport = PhysicalRect::new(0, 0, (60.0 * factor) as i32, (24.0 * factor) as i32);
        let mut surface = TestSurface::new_opaque(4 << 20);
        let mut previous = Vec::new();
        let mut changed = false;
        for index in 0..60 {
            if index > 0 {
                session.advance(16.0);
            }
            let commit = session.render_view(&view, rect, scale);
            let bounds = session.tree().public_node(&public).unwrap().bounds;
            assert_eq!((bounds.width(), bounds.height()), (14.0, 14.0));
            let dirty = [viewport];
            let frame = FrameInfo::new(viewport, &dirty, scale, FrameReason::SceneChange, true);
            lgui::assets::backend::with_render_resources(&context, RenderResources::new(), || {
                surface
                    .draw(&commit.scene.project_to_physical(scale), &frame)
                    .unwrap();
            });
            let pixels = surface.pixels();
            let ink = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 30 || p[1] > 30 || p[2] > 30)
                .count();
            assert!(
                ink >= (4.0 * factor * factor) as usize,
                "scale {factor}, frame {index}: path vanished ({ink} pixels)"
            );
            if !previous.is_empty() && pixels != previous {
                changed = true;
            }
            previous = pixels.to_vec();
        }
        assert!(
            changed,
            "scale {factor}: rotation must change visible pixels"
        );
    }
}
#[test]
fn small_status_icons_are_centered_in_the_text_row_with_or_without_a_layer() {
    let viewport = UiRect::new(0.0, 0.0, 600.0, 28.0);
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    for revision in [0, 1] {
        let child = |id: &str, handle, kind, width, height, value: Option<&str>| {
            let mut child = (*node(kind)).clone();
            child.origin.id = id.into();
            child.origin.node = handle;
            child.properties.id = id.into();
            child.properties.width = width;
            child.properties.height = Some(height);
            child.properties.text = value.map(str::to_owned);
            child.properties.background = None;
            child
        };
        let mut icon = child("status-icon", 3, Kind::Icon, Some(14.0), 14.0, None);
        icon.properties.icon = Some("check".into());
        icon.motion.revision = revision;
        let icon_id = icon.origin.public_id();
        let mut row = (*node(Kind::Row)).clone();
        row.properties.width = None;
        row.properties.height = Some(24.0);
        row.properties.text = None;
        let row_id = row.origin.public_id();
        let label = child(
            "status-text",
            5,
            Kind::Text,
            None,
            24.0,
            Some("gopls Language Server"),
        );
        let label_id = label.origin.public_id();
        row.children = vec![
            Arc::new(child("leading", 2, Kind::Text, Some(10.0), 24.0, Some(""))),
            Arc::new(icon),
            Arc::new(child("gap", 4, Kind::Text, Some(6.0), 24.0, Some(""))),
            Arc::new(label),
            Arc::new(child("trailing", 6, Kind::Text, Some(10.0), 24.0, Some(""))),
        ];
        let row = Arc::new(row);
        let view: lgui::application::AppView = Arc::new(move |_| {
            group(viewport)
                .layout(LayoutSpec::Flex(FlexLayout::default()))
                .child(render(row.clone(), Arc::new(|_, _| {})))
        });
        for factor in [1.0, 1.25, 1.5, 2.0] {
            let mut session = lgui::session::UiSession::new();
            session.render_view(&view, viewport, UiScale::new(factor));
            let bounds = |id: &str| session.tree().public_node(id).unwrap().bounds;
            let row = bounds(&row_id);
            let icon = bounds(&icon_id);
            let label = bounds(&label_id);
            assert_eq!(icon.height(), 14.0, "icon size is retained");
            assert_eq!(icon.width(), 14.0);
            assert_eq!(
                icon.top + icon.height() / 2.0,
                row.top + row.height() / 2.0,
                "revision {revision}, scale {factor}: icon must be centered vertically"
            );
            assert_eq!(label.top, row.top);
            assert_eq!(icon.left - row.left, 10.0, "leading spacing is retained");
            assert_eq!(label.left - icon.right, 6.0, "text spacing is retained");
        }
    }
}
