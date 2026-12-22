use super::*;
use lgui::application::{AppView, ApplicationContext};
use lgui::core::{SemanticAction, UiScale};

#[test]
fn every_box_is_a_named_checkbox_and_a_disabled_one_takes_no_click() {
    let row = |n: usize| UiRect::new(0.0, n as f32 * 30.0, 80.0, n as f32 * 30.0 + 22.0);
    let cases = [
        (Check::Off, true),
        (Check::On, true),
        (Check::Partial, true),
        (Check::On, false),
    ];
    let view: AppView = std::sync::Arc::new(move |cx| {
        lgui::prelude::group(cx.viewport()).children(cases.iter().enumerate().map(
            |(n, &(state, enabled))| {
                checkbox(format!("test-box-{n}"), row(n), format!("box {n}"), state)
                    .enabled(enabled)
                    .on_toggle(|_| {})
                    .public_id(format!("box-{n}"))
            },
        ))
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, UiRect::new(0.0, 0.0, 100.0, 120.0), UiScale::ONE);
    for (n, &(state, enabled)) in cases.iter().enumerate() {
        let node = session
            .tree()
            .public_node(&format!("box-{n}"))
            .expect("the checkbox is mounted");
        let semantics = &node.semantics;
        assert_eq!(semantics.role, SemanticRole::CheckBox);
        assert_eq!(semantics.name, Some(format!("box {n}")));
        assert_eq!(semantics.state.checked, Some(state == Check::On));
        assert_eq!(semantics.state.disabled, !enabled);
        if enabled {
            assert!(
                semantics.actions.contains(&SemanticAction::Click),
                "box {n}"
            );
        }
    }
}
