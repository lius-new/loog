//! Windowed lists an extension makes through `loog:ui/rows`.

use super::*;
use crate::features::extensions::ui::{Listing, Windowed};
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
    };
    value.children = rows;
    Arc::new(value)
}

fn laid_out(root: Arc<Node>, events: Arc<Mutex<Vec<Payload>>>) -> lgui::session::UiSession {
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
    session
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
    assert_eq!(
        top(&c),
        70.0,
        "the third child lies below the 60 px view"
    );
}
