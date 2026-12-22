//! Nodes an extension asks to be drawn as application controls.

use super::*;
use crate::features::extensions::ui::{CheckState, Control, ControlRole};
use lgui::application::{AppView, ApplicationContext};
use lgui::session::UiSession;

#[test]
fn a_control_is_announced_as_what_it_looks_like() {
    let cases = [
        (
            ControlRole::Checkbox(CheckState::On),
            SemanticRole::CheckBox,
        ),
        (ControlRole::Switch(true), SemanticRole::Switch),
        (ControlRole::Radio(false), SemanticRole::RadioButton),
        (ControlRole::Progress(0.5), SemanticRole::ProgressIndicator),
    ];
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let rect = UiRect::new(0.0, 0.0, 200.0, 24.0);
    for (role, expected) in cases {
        let mut widget = (*node(Kind::Block)).clone();
        widget.properties.label = Some("Wrap lines".into());
        widget.properties.control = Some(Control {
            role,
            enabled: true,
        });
        let widget = Arc::new(widget);
        let view: AppView =
            Arc::new(move |_| group(rect).child(render(widget.clone(), Arc::new(|_, _| {}))));
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        assert!(
            session.tree().nodes().iter().any(|node| {
                node.semantics.as_ref().is_some_and(|semantics| {
                    semantics.role == expected && semantics.name.as_deref() == Some("Wrap lines")
                })
            }),
            "{role:?}"
        );
    }
}
