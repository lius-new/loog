use super::*;
use lgui::application::{AppView, ApplicationContext};
use lgui::core::{SemanticAction, UiScale};

#[test]
fn every_shape_is_a_named_button_and_a_disabled_one_takes_no_click() {
    let kinds = [
        Kind::Primary,
        Kind::Destructive,
        Kind::Secondary,
        Kind::SecondaryDestructive,
        Kind::Compact,
    ];
    let row = |n: usize| UiRect::new(0.0, n as f32 * 40.0, 82.0, n as f32 * 40.0 + 30.0);
    let view: AppView = std::sync::Arc::new(move |cx| {
        let labelled = kinds.iter().enumerate().map(|(n, kind)| {
            text(row(n), format!("button {n}"), *kind)
                .enabled(n != 0)
                .on_click(|_| {})
                .public_id(format!("button-{n}"))
        });
        let square = icon("test-icon", row(5), "close", "button 5")
            .on_click(|_| {})
            .public_id("button-5");
        let drawn = face(
            row(6),
            "button 6",
            VisualStyle::default(),
            VisualStyle::default(),
            [],
            |_| {},
        )
        .public_id("button-6");
        let faded = [true, false].into_iter().enumerate().map(|(n, enabled)| {
            let rect = row(7 + n);
            let button = fading(
                format!("test-fading-{n}"),
                format!("button {}", 7 + n),
                enabled,
                move |id, _| UiElement::panel(id, rect, VisualStyle::default()),
            );
            let button = if enabled {
                button.on_click(|| {})
            } else {
                button
            };
            button.public_id(format!("button-{}", 7 + n))
        });
        lgui::prelude::group(cx.viewport()).children(labelled.chain([square, drawn]).chain(faded))
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, UiRect::new(0.0, 0.0, 100.0, 380.0), UiScale::ONE);
    for n in 0..9 {
        let node = session
            .tree()
            .public_node(&format!("button-{n}"))
            .expect("the button is mounted");
        let semantics = &node.semantics;
        assert_eq!(semantics.role, SemanticRole::Button);
        assert_eq!(semantics.name, Some(format!("button {n}")));
        let off = n == 0 || n == 8;
        assert_eq!(semantics.state.disabled, off);
        let clickable = semantics.actions.contains(&SemanticAction::Click);
        assert_eq!(clickable, !off, "button {n}");
    }
}
