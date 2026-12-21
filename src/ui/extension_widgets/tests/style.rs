//! Layout, text and color roles an extension sets through `loog:ui/style`.

use super::*;
use crate::features::extensions::ui::{Alignment, Role, Spread, Style, Tint};

fn styled(id: &str, number: u64, kind: Kind, edit: impl FnOnce(&mut Properties)) -> Node {
    let mut value = (*node(kind)).clone();
    value.origin.node = number;
    value.origin.id = id.into();
    value.properties.id = id.into();
    value.properties.text = None;
    value.properties.background = None;
    edit(&mut value.properties);
    value
}

/// Renders `root` at the top left of a window and returns the session to measure.
fn laid_out(root: Node) -> lgui::session::UiSession {
    let root = Arc::new(root);
    let viewport = UiRect::new(0.0, 0.0, 400.0, 400.0);
    let view: lgui::application::AppView = Arc::new(move |_| {
        group(viewport)
            .layout(LayoutSpec::Flex(FlexLayout::default()))
            .child(render(root.clone(), Arc::new(|_, _| {})))
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    session
}

fn bounds(session: &lgui::session::UiSession, node: &Node) -> UiRect {
    session
        .tree()
        .public_node(&node.origin.public_id())
        .unwrap()
        .bounds
}

fn column(children: Vec<Node>) -> Node {
    let mut root = styled("root", 1, Kind::Column, |p| {
        p.width = Some(100.0);
        p.height = Some(200.0);
    });
    root.children = children.into_iter().map(Arc::new).collect();
    root
}

#[test]
fn a_node_that_grows_takes_the_free_space_of_its_parent() {
    let fixed = styled("fixed", 2, Kind::Block, |p| {
        p.width = Some(100.0);
        p.height = Some(20.0);
    });
    let grows = styled("grows", 3, Kind::Block, |p| {
        p.width = Some(100.0);
        p.height = None;
        p.style = Style {
            grow: Some(1.0),
            ..Default::default()
        };
    });
    let session = laid_out(column(vec![fixed.clone(), grows.clone()]));
    assert_eq!(bounds(&session, &fixed).height(), 20.0);
    let grown = bounds(&session, &grows);
    assert_eq!(grown.top, 20.0);
    assert_eq!(grown.height(), 180.0);
}

#[test]
fn a_container_places_its_children_by_justify_and_align() {
    let child = |id, number| {
        styled(id, number, Kind::Block, |p| {
            p.width = Some(20.0);
            p.height = Some(10.0);
        })
    };
    let (a, b) = (child("a", 2), child("b", 3));
    let mut row = styled("row", 1, Kind::Row, |p| {
        p.width = Some(100.0);
        p.height = Some(40.0);
        p.style = Style {
            justify: Some(Spread::End),
            align_items: Some(Alignment::End),
            ..Default::default()
        };
    });
    row.children = vec![Arc::new(a.clone()), Arc::new(b.clone())];
    let session = laid_out(row);
    // Packed at the end of the main axis, and at the bottom of the cross axis.
    assert_eq!(bounds(&session, &b).right, 100.0);
    assert_eq!(bounds(&session, &a).right, 80.0);
    assert_eq!(bounds(&session, &a).bottom, 40.0);
}

#[test]
fn a_color_role_is_resolved_against_the_displayed_theme_and_wins_over_rgb() {
    let themed = styled("themed", 1, Kind::Block, |p| {
        p.width = Some(40.0);
        p.height = Some(20.0);
        p.background = Some(0x123abc);
        p.style = Style {
            background: Some(Tint::Role(Role::Accent)),
            ..Default::default()
        };
    });
    let session = laid_out(themed.clone());
    let public = themed.origin.public_id();
    let native = session
        .tree()
        .nodes()
        .iter()
        .find(|node| node.public_id.as_deref() == Some(public.as_ref()))
        .unwrap();
    let accent = Color(role_rgb(crate::ui::theme::c(), Role::Accent));
    assert_eq!(native.style, VisualStyle::filled(accent));
}

#[test]
fn text_set_to_wrap_is_painted_wrapped_and_the_rest_is_not() {
    let text = |id, number, wrap| {
        styled(id, number, Kind::Text, |p| {
            p.width = Some(60.0);
            p.text = Some("alpha beta gamma delta epsilon zeta".into());
            p.style = Style {
                wrap_text: Some(wrap),
                ..Default::default()
            };
        })
    };
    let (one_line, wrapped) = (text("one", 2, false), text("many", 3, true));
    let mut root = styled("root", 1, Kind::Column, |p| {
        p.width = Some(60.0);
        p.height = Some(300.0);
    });
    root.children = vec![Arc::new(one_line.clone()), Arc::new(wrapped.clone())];
    let session = laid_out(root);
    // The test text environment has no shaper, so lines cannot be counted here; what the
    // extension asked for is checked on the nodes lgui lays out and paints.
    let wrap_of = |node: &Node| {
        let public = node.origin.public_id();
        session
            .tree()
            .nodes()
            .iter()
            .find(|native| native.public_id.as_deref() == Some(public.as_ref()))
            .and_then(|native| native.text_style)
            .map(|style| style.wrap)
    };
    assert_eq!(wrap_of(&one_line), Some(TextWrap::None));
    assert_eq!(wrap_of(&wrapped), Some(TextWrap::Words));
}
