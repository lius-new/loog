use super::*;
use crate::features::extensions::motion::{Animation, Ease, Motion, Prop, Track};
use crate::features::extensions::ui::Properties;
use std::sync::Mutex;
mod containers_icons;
mod controls;
mod input_relative;
mod labels;
mod list;
mod motion;
mod overlay;
mod style;
#[test]
fn the_window_overlay_layer_does_not_mask_the_resize_cursors_under_it() {
    use lgui::application::AppView;
    use lgui::prelude::VisualStyle;
    use lgui::session::UiSession;
    let viewport = UiRect::new(0.0, 0.0, 800.0, 600.0);
    let handle = UiRect::new(492.0, 0.0, 500.0, 600.0);
    let view: AppView = Arc::new(move |_| {
        // A drawer's resize strip, then the layer the application puts over everything.
        panel(viewport, VisualStyle::default())
            .child(crate::ui::components::resize_handle::render(
                "drawer",
                handle,
                UiRect::new(499.0, 0.0, 500.0, 600.0),
                CursorIcon::ResizeHorizontal,
                false,
            ))
            .child(overlays(viewport))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    assert_eq!(
        session.tree().cursor_at(Point::new(496.0, 300.0)),
        Some(CursorIcon::ResizeHorizontal)
    );
}

fn node(kind: Kind) -> Arc<Node> {
    Arc::new(Node {
        attachment: Attachment::Legacy,
        origin: Origin {
            owner: "example.widgets".into(),
            session: 1,
            generation: 1,
            node: 1,
            id: "status".into(),
        },
        properties: Properties {
            id: "status".into(),
            kind,
            text: Some("Ready".into()),
            icon: None,
            foreground: Some(0xffffff),
            background: Some(0x123abc),
            width: Some(120.0),
            height: Some(28.0),
            padding: 0.0,
            gap: 0.0,
            visible: true,
            label: Some("Extension status".into()),
            cursor: None,
            style: Default::default(),
            control: None,
            list: Default::default(),
        },
        motion: Default::default(),
        children: vec![],
    })
}
fn input(
    session: &mut lgui::session::UiSession,
    context: &lgui::application::ApplicationContext,
    event: InputEvent,
) {
    let output = session.handle_input(event);
    session.dispatch_output(
        output,
        context,
        &lgui::window::WindowId::new("extension-widget-test"),
    );
}
fn pointer(
    session: &mut lgui::session::UiSession,
    context: &lgui::application::ApplicationContext,
    point: Point,
) {
    let pointer = PointerData::mouse(point);
    input(
        session,
        context,
        InputEvent::PointerDown {
            pointer,
            button: PointerButton::Left,
        },
    );
    input(
        session,
        context,
        InputEvent::PointerUp {
            pointer,
            button: PointerButton::Left,
        },
    );
}
/// An icon beside a text, with what the extension asked for the icon.
fn moving_row(motion: Motion) -> Arc<Node> {
    let child = |id: &str, node: u64, kind, motion| {
        let mut value = (*self::tests::node(kind)).clone();
        value.origin.node = node;
        value.origin.id = id.into();
        value.properties.id = id.into();
        value.properties.width = Some(14.0);
        value.properties.height = Some(14.0);
        value.properties.text = None;
        value.motion = motion;
        Arc::new(value)
    };
    // As a status block is built: the icon sits in a row of its own beside the rest.
    let mut mark = (*child("mark", 4, Kind::Row, Motion::default())).clone();
    mark.properties.width = None;
    mark.children = vec![child("icon", 2, Kind::Icon, motion)];
    let mut row = (*node(Kind::Row)).clone();
    row.properties.width = None;
    row.properties.text = None;
    row.children = vec![
        Arc::new(mark),
        child("after", 3, Kind::Block, Motion::default()),
    ];
    Arc::new(row)
}
fn spin_motion(revision: u64, animate: bool) -> Motion {
    Motion {
        revision,
        animation: animate.then(|| {
            (
                revision,
                Arc::new(Animation {
                    tracks: vec![Track {
                        prop: Prop::Rotation,
                        keys: vec![(0.0, 0.0), (1.0, 360.0)],
                        ease: Ease::Linear,
                    }],
                    duration_ms: 1000,
                    delay_ms: 0,
                    iterations: None,
                    alternate: false,
                    hold: false,
                }),
            )
        }),
        ..Default::default()
    }
}
