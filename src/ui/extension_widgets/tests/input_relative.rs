//! IME, text inputs and relative widgets.

use super::*;

#[test]
fn a_plugin_drawn_control_receives_ime_without_a_native_text_widget() {
    use crate::domain::extension_ui::{Caret, TextEdit, TextInputTarget};
    use crate::ui::extension_widgets::text_input::{TextInputBinding, TextInputSession};

    let edit_id = UiId::new("drawn-text");
    let other_id = UiId::new("other-control");
    let caret = UiRect::new(32.0, 6.0, 33.0, 22.0);
    let events = Arc::new(Mutex::new(Vec::new()));
    let keys = Arc::new(Mutex::new(Vec::new()));
    let received = events.clone();
    let raw = keys.clone();
    let text_input = TextInputSession::default();
    let view: lgui::application::AppView = Arc::new(move |_| {
        let edit_id = edit_id.clone();
        let other_id = other_id.clone();
        let received = received.clone();
        let raw = raw.clone();
        let binding = TextInputBinding::new(
            &TextInputTarget {
                id: "drawn".into(),
                label: Some("Editable drawing".into()),
                caret: Caret {
                    x: 32.0,
                    y: 6.0,
                    height: 16.0,
                },
            },
            caret,
            text_input.clone(),
            Arc::new(move |edit| {
                received.lock().unwrap().push(edit);
                true
            }),
        );
        let description = binding.clone();
        let routed = binding.clone();
        let field = Element::new(move |_| {
            description.describe(UiElement::panel(
                edit_id,
                UiRect::new(0.0, 0.0, 150.0, 30.0),
                VisualStyle::default(),
            ))
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .on_key_down(move |cx, key| {
            if !routed.handles_key(cx, key) {
                raw.lock().unwrap().push(key.key.clone());
            }
        });
        group(UiRect::new(0.0, 0.0, 250.0, 30.0))
            .child(binding.bind(field))
            .child(
                Element::new(move |_| {
                    UiElement::button(
                        other_id,
                        UiRect::new(160.0, 0.0, 250.0, 30.0),
                        VisualStyle::default(),
                    )
                })
                .event_policy(EventPolicy::INTERACTIVE),
            )
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, UiRect::new(0.0, 0.0, 250.0, 30.0), UiScale::ONE);
    assert_eq!(
        session
            .tree()
            .node(&UiId::new("drawn-text"))
            .unwrap()
            .ime_cursor_rect,
        Some(caret)
    );
    let key = |key| {
        InputEvent::Keyboard(KeyboardEvent {
            state: KeyState::Down,
            key,
            code: PhysicalKey::default(),
            location: KeyLocation::Standard,
            modifiers: KeyModifiers::empty(),
            repeat: false,
            is_composing: false,
        })
    };
    let focus = |id| InputEvent::Semantic(SemanticInput::Focus(UiId::new(id)));
    input(&mut session, &context, focus("drawn-text"));
    assert_eq!(
        session.runtime().interaction_state().focused,
        Some(UiId::new("drawn-text"))
    );
    for event in [
        InputEvent::Ime(ImeEvent::Preedit {
            text: "zhong".into(),
            cursor: Some(5..5),
        }),
        key(LogicalKey::Named(NamedKey::Enter)),
        InputEvent::Ime(ImeEvent::Commit("中文".into())),
        key(LogicalKey::Character("é".into())),
        InputEvent::TextInput("é".into()),
        key(LogicalKey::Named(NamedKey::Enter)),
        InputEvent::Ime(ImeEvent::Preedit {
            text: "wen".into(),
            cursor: None,
        }),
    ] {
        input(&mut session, &context, event);
    }
    input(&mut session, &context, focus("other-control"));
    input(
        &mut session,
        &context,
        InputEvent::Ime(ImeEvent::Commit("ignored".into())),
    );
    assert_eq!(*keys.lock().unwrap(), [LogicalKey::Named(NamedKey::Enter)]);
    assert_eq!(
        *events.lock().unwrap(),
        [
            TextEdit::Preedit {
                text: "zhong".into(),
                cursor: Some(5..5)
            },
            TextEdit::Commit("中文".into()),
            TextEdit::Commit("é".into()),
            TextEdit::Preedit {
                text: "wen".into(),
                cursor: None
            },
            TextEdit::Cancel,
        ]
    );
}

#[test]
fn a_relative_text_input_keeps_focus_and_utf8_state_when_moved() {
    let mut initial = (*node(Kind::TextInput)).clone();
    initial.attachment = Attachment::Relative {
        target: "input.start".into(),
        relation: Relation::Before,
        order: 0,
    };
    let node = Arc::new(Mutex::new(Arc::new(initial)));
    let read = node.clone();
    let seen = Arc::new(Mutex::new(vec![]));
    let events = seen.clone();
    let view: lgui::application::AppView = Arc::new(move |_| {
        let events = events.clone();
        let rect = UiRect::new(0.0, 0.0, 600.0, 28.0);
        group(rect)
            .child(
                group(rect)
                    .layout(LayoutSpec::Flex(FlexLayout::default()))
                    .child(group(UiRect::new(0.0, 0.0, 100.0, 28.0)).public_id("input.start"))
                    .child(group(UiRect::new(0.0, 0.0, 100.0, 28.0)).public_id("input.end")),
            )
            .child(layer(
                rect,
                vec![read.lock().unwrap().clone()],
                Arc::new(move |_, payload| events.lock().unwrap().push(payload)),
            ))
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    let viewport = UiRect::new(0.0, 0.0, 600.0, 28.0);
    session.render_view(&view, viewport, UiScale::ONE);
    pointer(&mut session, &context, Point::new(100.0, 14.0));
    input(&mut session, &context, InputEvent::TextInput("中😀".into()));
    session.render_view(&view, viewport, UiScale::ONE);
    Arc::make_mut(&mut node.lock().unwrap()).attachment = Attachment::Relative {
        target: "input.end".into(),
        relation: Relation::After,
        order: 0,
    };
    session.render_view(&view, viewport, UiScale::ONE);
    input(&mut session, &context, InputEvent::TextInput("续".into()));
    session.render_view(&view, viewport, UiScale::ONE);
    let seen = seen.lock().unwrap();
    let text = seen
        .iter()
        .rev()
        .find_map(|event| {
            if let Payload::Input(text) = event {
                Some(text)
            } else {
                None
            }
        })
        .unwrap();
    assert!(text.contains("中😀"));
    assert!(
        text.contains("续"),
        "moving the input lost its focus or state"
    );
    let range = seen
        .iter()
        .rev()
        .find_map(|event| {
            if let Payload::Selection(range) = event {
                Some(range)
            } else {
                None
            }
        })
        .unwrap();
    assert!(
        range.end <= text.len()
            && text.is_char_boundary(range.start)
            && text.is_char_boundary(range.end)
    );
}

#[test]
fn relative_widgets_move_between_arbitrary_native_nodes_without_losing_identity() {
    let mut widget = (*node(Kind::Button)).clone();
    widget.attachment = Attachment::Relative {
        target: "demo.anchor".into(),
        relation: Relation::Before,
        order: 10,
    };
    let public = widget.origin.public_id();
    let widgets = Arc::new(Mutex::new(vec![Arc::new(widget)]));
    let reader = widgets.clone();
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    let viewport = UiRect::new(0.0, 0.0, 800.0, 28.0);
    let view: lgui::application::AppView = Arc::new(move |_| {
        let seen = seen.clone();
        group(viewport)
            .child(
                group(viewport)
                    .layout(LayoutSpec::Flex(FlexLayout {
                        justify: Justify::End,
                        ..Default::default()
                    }))
                    .child(
                        text(
                            UiRect::new(0.0, 0.0, 100.0, 28.0),
                            "Anchor",
                            theme::mono(theme::c().text, 12.0),
                        )
                        .public_id("demo.anchor"),
                    )
                    .child(
                        text(
                            UiRect::new(0.0, 0.0, 100.0, 28.0),
                            "End",
                            theme::mono(theme::c().text, 12.0),
                        )
                        .public_id("demo.end"),
                    ),
            )
            .child(layer(
                viewport,
                reader.lock().unwrap().clone(),
                Arc::new(move |origin, payload| seen.lock().unwrap().push((origin, payload))),
            ))
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let original = session
        .tree()
        .nodes()
        .iter()
        .find(|node| node.public_id.as_deref() == Some(public.as_ref()))
        .unwrap()
        .id
        .clone();
    let bounds = session.tree().public_node(&public).unwrap().bounds;
    let anchor = session.tree().public_node("demo.anchor").unwrap().bounds;
    assert_eq!(bounds.right, anchor.left);
    pointer(
        &mut session,
        &context,
        Point::new((bounds.left + bounds.right) / 2.0, 14.0),
    );
    assert_eq!(events.lock().unwrap().len(), 1);
    Arc::make_mut(&mut widgets.lock().unwrap()[0]).attachment = Attachment::Relative {
        target: "demo.end".into(),
        relation: Relation::After,
        order: 0,
    };
    session.render_view(&view, viewport, UiScale::ONE);
    let moved = session
        .tree()
        .nodes()
        .iter()
        .find(|node| node.public_id.as_deref() == Some(public.as_ref()))
        .unwrap();
    assert_eq!(moved.id, original);
    let bounds = session.tree().public_node(&public).unwrap().bounds;
    assert_eq!(
        bounds.left,
        session.tree().public_node("demo.end").unwrap().bounds.right
    );
    pointer(
        &mut session,
        &context,
        Point::new((bounds.left + bounds.right) / 2.0, 14.0),
    );
    assert_eq!(events.lock().unwrap().len(), 2);
    widgets.lock().unwrap().clear();
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(session.tree().public_node(&public).is_none());
}

#[test]
fn relative_widgets_wait_for_targets_and_rebind_after_native_reconstruction() {
    let mut widget = (*node(Kind::Button)).clone();
    widget.attachment = Attachment::Relative {
        target: "demo.optional".into(),
        relation: Relation::Before,
        order: 0,
    };
    let widget = Arc::new(widget);
    let public = widget.origin.public_id();
    let visible = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let visibility = visible.clone();
    let viewport = UiRect::new(0.0, 0.0, 600.0, 28.0);
    let view: lgui::application::AppView = Arc::new(move |_| {
        let mut native = group(viewport).layout(LayoutSpec::Flex(FlexLayout::default()));
        if visibility.load(std::sync::atomic::Ordering::Relaxed) {
            native =
                native.child(group(UiRect::new(0.0, 0.0, 100.0, 28.0)).public_id("demo.optional"));
        }
        group(viewport).child(native).child(layer(
            viewport,
            vec![widget.clone()],
            Arc::new(|_, _| {}),
        ))
    });
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = lgui::session::UiSession::new();
    let mut original = None;
    for show in [false, true, false, true] {
        visible.store(show, std::sync::atomic::Ordering::Relaxed);
        session.render_view(&view, viewport, UiScale::ONE);
        let native = session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.public_id.as_deref() == Some(public.as_ref()))
            .unwrap();
        if let Some(original) = &original {
            assert_eq!(&native.id, original);
        } else {
            original = Some(native.id.clone());
        }
        if show {
            assert_eq!(
                session.tree().public_node(&public).unwrap().bounds.right,
                session
                    .tree()
                    .public_node("demo.optional")
                    .unwrap()
                    .bounds
                    .left
            );
        } else {
            let parent = session
                .tree()
                .node(native.parent.as_ref().unwrap())
                .unwrap();
            assert_eq!(parent.visibility, Visibility::Collapsed);
            assert_ne!(
                session
                    .tree()
                    .hit_test(Point::new(60.0, 14.0))
                    .map(|hit| hit.id),
                Some(native.id.clone())
            );
        }
    }
}
