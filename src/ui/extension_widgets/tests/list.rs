//! Windowed lists an extension makes through `loog:ui/rows`.

use super::*;
use crate::features::extensions::ui::{Listing, PointerKey, PointerPhase, Surface, Windowed};
use std::sync::Mutex;

fn row(id: &str, number: u64, index: u32) -> Arc<Node> {
    let mut value = (*node(Kind::Block)).clone();
    value.origin.node = number;
    value.origin.id = id.into();
    value.properties.id = id.into();
    value.properties.text = None;
    value.properties.background = None;
    value.properties.width = Some(80.0);
    value.properties.height = Some(18.0);
    value.properties.list = Listing {
        windowed: None,
        row: Some(index),
        scroll: None,
        canvas: None,
    };
    Arc::new(value)
}

fn list(selected: Option<u32>, rows: Vec<Arc<Node>>) -> Arc<Node> {
    let mut value = (*node(Kind::Column)).clone();
    value.origin.node = 1;
    value.origin.id = "list".into();
    value.properties.id = "list".into();
    value.properties.text = None;
    value.properties.background = None;
    value.properties.width = Some(100.0);
    value.properties.height = Some(100.0);
    value.properties.list = Listing {
        windowed: Some(Windowed {
            count: 10_000,
            row_height: 20.0,
            selected,
        }),
        row: None,
        scroll: None,
        canvas: None,
    };
    value.children = rows;
    Arc::new(value)
}

fn laid_out_in(
    root: Arc<Node>,
    events: Arc<Mutex<Vec<Payload>>>,
) -> (
    lgui::session::UiSession,
    lgui::application::ApplicationContext,
) {
    let viewport = UiRect::new(0.0, 0.0, 400.0, 400.0);
    let sink: Sink = Arc::new(move |_, payload| events.lock().unwrap().push(payload));
    let view: lgui::application::AppView = Arc::new(move |_| {
        group(viewport)
            .layout(LayoutSpec::Flex(FlexLayout::default()))
            .child(render(root.clone(), sink.clone()))
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    session.runtime().run_effects();
    (session, context)
}

#[test]
fn only_the_visible_rows_are_drawn_each_at_its_slot_and_the_range_is_reported() {
    let rows = vec![
        row("r0", 2, 0),
        row("r2", 3, 2),
        row("far", 4, 5_000),
        Arc::new({
            let mut loose = (*row("loose", 5, 0)).clone();
            loose.properties.list.row = None;
            loose
        }),
    ];
    let events = Arc::new(Mutex::new(Vec::new()));
    let session = laid_out(list(None, rows.clone()), events.clone());
    let at = |id: &Arc<Node>| {
        session
            .tree()
            .public_node(&id.origin.public_id())
            .map(|node| node.bounds)
    };
    assert_eq!(at(&rows[0]).unwrap().top, 0.0);
    assert_eq!(at(&rows[1]).unwrap().top, 40.0, "row 2 sits two rows down");
    assert!(
        at(&rows[2]).is_none(),
        "a row outside the window is not drawn"
    );
    assert!(
        at(&rows[3]).is_none(),
        "a child that is no row is not drawn"
    );
    // 100 px of 20 px rows is five rows, and one more of overscan.
    assert!(
        events.lock().unwrap().contains(&Payload::Range(0, 6)),
        "got {:?}",
        events.lock().unwrap()
    );
}

#[test]
fn a_scroll_area_lays_its_children_out_down_its_content_taller_than_its_view() {
    let item = |id: &str, number: u64| {
        let mut value = (*row(id, number, 0)).clone();
        value.properties.list.row = None;
        value.properties.height = Some(30.0);
        Arc::new(value)
    };
    let (a, b, c) = (item("a", 2), item("b", 3), item("c", 4));
    let mut area = (*list(None, vec![a.clone(), b.clone(), c.clone()])).clone();
    area.properties.list = Listing {
        windowed: None,
        row: None,
        scroll: Some(100.0),
        canvas: None,
    };
    area.properties.gap = 5.0;
    area.properties.height = Some(60.0);
    let session = laid_out(Arc::new(area), Arc::default());
    let top = |node: &Arc<Node>| {
        session
            .tree()
            .public_node(&node.origin.public_id())
            .unwrap()
            .bounds
            .top
    };
    assert_eq!(top(&a), 0.0);
    assert_eq!(top(&b), 35.0);
    assert_eq!(top(&c), 70.0, "the third child lies below the 60 px view");
}

fn laid_out(root: Arc<Node>, events: Arc<Mutex<Vec<Payload>>>) -> lgui::session::UiSession {
    laid_out_in(root, events).0
}

#[test]
fn a_click_selects_a_row_and_a_click_on_the_selected_row_activates_it() {
    for (selected, expected) in [
        (None, Payload::Selected(1)),
        (Some(1), Payload::Activated(1)),
    ] {
        let events = Arc::new(Mutex::new(Vec::new()));
        let (mut session, context) =
            laid_out_in(list(selected, vec![row("r1", 2, 1)]), events.clone());
        pointer(&mut session, &context, Point::new(10.0, 30.0));
        assert!(
            events.lock().unwrap().contains(&expected),
            "{expected:?} expected, got {:?}",
            events.lock().unwrap()
        );
    }
}

#[test]
fn a_canvas_reports_the_pointer_in_pixels_of_its_surface() {
    let mut canvas = (*list(None, vec![])).clone();
    canvas.properties.list = Listing {
        canvas: Some(Surface {
            width: 200,
            height: 200,
            revision: 1,
            bgra: Some(vec![0u8; 200 * 200 * 4].into()),
        }),
        ..Default::default()
    };
    let events = Arc::new(Mutex::new(Vec::new()));
    let (mut session, context) = laid_out_in(Arc::new(canvas), events.clone());
    pointer(&mut session, &context, Point::new(10.0, 25.0));
    let seen = events.lock().unwrap().clone();
    // The node is 100 x 100 and the surface 200 x 200, so every pixel of the node is two.
    assert!(
        seen.contains(&Payload::Pointer {
            x: 20.0,
            y: 50.0,
            phase: PointerPhase::Down,
            button: Some(PointerKey::Primary),
        }),
        "got {seen:?}"
    );
    assert!(seen.iter().any(|event| matches!(
        event,
        Payload::Pointer {
            phase: PointerPhase::Up,
            ..
        }
    )));
}
