//! Overlay targets and runtime-colored buttons.

use super::*;

#[test]
fn overlay_target_centers_plugin_content_and_routes_clicks_without_a_window() {
    let mut widget = (*node(Kind::Button)).clone();
    widget.attachment = Attachment::Relative {
        target: "window.overlays".into(),
        relation: Relation::Append,
        order: 0,
    };
    let public = widget.origin.public_id();
    let widget = Arc::new(widget);
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    let view: lgui::application::AppView = Arc::new(move |cx| {
        let viewport = cx.viewport();
        let seen = seen.clone();
        group(viewport).child(overlays(viewport)).child(layer(
            viewport,
            vec![widget.clone()],
            Arc::new(move |origin, payload| seen.lock().unwrap().push((origin, payload))),
        ))
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    for (width, height) in [(800.0, 600.0), (600.0, 360.0)] {
        session.render_view(&view, UiRect::new(0.0, 0.0, width, height), UiScale::ONE);
        let bounds = session.tree().public_node(&public).unwrap().bounds;
        assert!((bounds.left + bounds.width() / 2.0 - width / 2.0).abs() < 1.0);
        assert!((bounds.top + bounds.height() / 2.0 - height / 2.0).abs() < 1.0);
        pointer(
            &mut session,
            &context,
            Point::new(width / 2.0, height / 2.0),
        );
    }
    assert_eq!(events.lock().unwrap().len(), 2);
}
#[test]
fn a_runtime_colored_button_has_a_public_identity_and_routes_native_clicks() {
    let node = node(Kind::Button);
    let public = node.origin.public_id();
    let seen = Arc::new(Mutex::new(vec![]));
    let events = seen.clone();
    let view: lgui::application::AppView = Arc::new(move |_| {
        let events = events.clone();
        group(UiRect::new(0.0, 0.0, 600.0, 28.0))
            .layout(LayoutSpec::Flex(FlexLayout::default()))
            .child(render(
                node.clone(),
                Arc::new(move |origin, payload| events.lock().unwrap().push((origin, payload))),
            ))
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, UiRect::new(0.0, 0.0, 600.0, 28.0), UiScale::ONE);
    let bounds = session.tree().public_node(&public).unwrap().bounds;
    assert_eq!(bounds.width(), 120.0);
    let native = session
        .tree()
        .nodes()
        .iter()
        .find(|node| node.public_id.as_deref() == Some(public.as_ref()))
        .unwrap();
    assert_eq!(native.style, VisualStyle::filled(Color(0x123abc)));
    pointer(&mut session, &context, Point::new(60.0, 14.0));
    let events = seen.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].1, Payload::Click);
    assert_eq!(events[0].0.public_id(), public);
}
