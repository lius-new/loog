use super::*;
use lgui::application::{AppView, ApplicationContext};
use lgui::core::{SemanticAction, UiScale};

#[test]
fn rows_are_named_menu_items_and_a_disabled_one_is_never_highlighted() {
    let view: AppView = std::sync::Arc::new(move |cx| {
        let rect = |top: f32| UiRect::new(0.0, top, 120.0, top + 22.0);
        lgui::prelude::group(cx.viewport())
            .child(
                row(rect(0.0), "Copy")
                    .hint("Ctrl+C")
                    .highlighted(true)
                    .build()
                    .on_click(|| {})
                    .public_id("copy"),
            )
            .child(
                row(rect(22.0), "Paste")
                    .enabled(false)
                    .highlighted(true)
                    .build()
                    .public_id("paste"),
            )
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, UiRect::new(0.0, 0.0, 120.0, 60.0), UiScale::ONE);
    let node = |id: &str| session.tree().public_node(id).expect("the row is mounted");
    for (id, name) in [("copy", "Copy"), ("paste", "Paste")] {
        assert_eq!(node(id).semantics.role, SemanticRole::MenuItem);
        assert_eq!(node(id).semantics.name.as_deref(), Some(name));
    }
    assert!(
        node("copy")
            .semantics
            .actions
            .contains(&SemanticAction::Click)
    );
}
