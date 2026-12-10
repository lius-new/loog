use super::*;

#[test]
fn folding_gutter_hover_reveals_right_column_and_preserves_numbers_actions_and_git() {
    use crate::ui::editor_binding::Binding;
    use lgui::{
        application::{AppView, ApplicationContext},
        core::{InputEvent, Point, PointerData, UiScale},
        session::UiSession,
    };
    use std::sync::Arc;
    let application = ApplicationContext::empty(Default::default());
    let _text = crate::ui::test_support::install_text_environment(&application);
    let rect = UiRect::new(0.0, 0.0, 640.0, 180.0);
    let source = "first {\n  hidden\n}\nnext {\n  tail\n}\n";
    for (size, expected_left) in [(12, 60.0), (18, 83.0), (24, 106.0)] {
        let font = fonts::FontSettings {
            size,
            ..fonts::FontSettings::EDITOR
        };
        fonts::set(&font, &fonts::FontSettings::TERMINAL);
        for factor in [1.0, 1.25, 2.0] {
            let font = font.clone();
            let scale = UiScale::new(factor);
            let exposed = Arc::new(Mutex::new(None::<AppContext>));
            let output = exposed.clone();
            let view: AppView = Arc::new(move |cx| {
                let mut initial = document(source);
                initial.editor.focused = true;
                initial.preferences.values_mut().editor_font = font.clone();
                initial.preferences.values_mut().smooth_caret = false;
                let document = initial.workspace.active_document().unwrap();
                let doc = &initial.workspace.documents[&document];
                let stamp = doc.stamp(document);
                let ranges = [
                    0..doc.buffer.line_start(3),
                    doc.buffer.line_start(3)..doc.buffer.line_start(6),
                ];
                crate::app::folding::publish_syntax(&mut initial, stamp, Some(Arc::from(ranges)));
                let state = AppContext::detached(cx.state(initial));
                *output.lock().unwrap() = Some(state.clone());
                let git = cx.state(GitStoreSnapshot::default());
                let base =
                    crate::app::editor_view::binding(state.clone(), git, PaneId::new(1), rect);
                let binding = Binding::new(
                    move || {
                        let mut s = crate::app::editor_view::snapshot(
                            state.get(),
                            GitStoreSnapshot::default(),
                            PaneId::new(1),
                            rect,
                        );
                        s.lightbulb = Some(0);
                        s.has_repository = true;
                        s.line_changes.insert(1, LineChange::Modified);
                        s.editor_gutter_hover = Some((PaneId::new(1), 1));
                        s
                    },
                    move |event| base.send(event),
                    |_| None,
                );
                let id = UiId::new("fold-margin-test");
                let focus = cx.focus_handle(id.clone());
                crate::ui::editor::view::render(PaneId::new(1), rect, binding, id, focus)
            });
            let mut session = UiSession::new();
            session.render_view(&view, rect, scale);
            let bounds = |session: &UiSession, name| {
                session
                    .tree()
                    .nodes()
                    .iter()
                    .find(|n| n.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
                    .unwrap()
                    .layout_rect
            };
            let arrow_visible = |session: &UiSession, name| {
                let control = session
                    .tree()
                    .nodes()
                    .iter()
                    .find(|n| n.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
                    .unwrap();
                session.tree().nodes().iter().any(|node| {
                    node.parent.as_ref() == Some(&control.id)
                        && node.icon_key.is_some()
                        && node.icon_style.alpha > 0
                })
            };
            assert!(!arrow_visible(&session, "Fold code at line 1"));
            assert!(!arrow_visible(&session, "Fold code at line 4"));
            let fold = bounds(&session, "Fold code at line 1");
            let bulb = bounds(&session, "Code actions (Ctrl+.)");
            let git = bounds(&session, "Show change");
            assert!(bulb.right <= git.left && git.right <= fold.left);
            assert_eq!(fold.right - fold.left, 10.0);
            let check_source = |session: &UiSession| {
                let painted = session
                    .tree()
                    .nodes()
                    .iter()
                    .find(|n| n.text.as_deref() == Some("first {"))
                    .unwrap();
                assert_eq!(
                    painted.layout_rect.left, expected_left,
                    "only the narrow column is added at size {size}, scale {factor}"
                );
                let number = session
                    .tree()
                    .nodes()
                    .iter()
                    .find(|n| n.text.as_deref() == Some("1"))
                    .unwrap();
                assert_eq!(
                    number.layout_rect.right,
                    expected_left - 24.0,
                    "original line-number position is unchanged"
                );
                assert_eq!(fold.left - number.layout_rect.right, 7.0);
                assert_eq!(painted.layout_rect.left - fold.right, 7.0);
            };
            check_source(&session);
            let send = |session: &mut UiSession, input| {
                session.dispatch_input(
                    input,
                    &application,
                    &lgui::window::WindowId::new("fold-margin"),
                );
                session.render_view(&view, rect, scale);
            };
            let click = |session: &mut UiSession, x, y| {
                let pointer = PointerData::mouse(Point::new(x, y));
                send(session, InputEvent::PointerMove(pointer));
                send(
                    session,
                    InputEvent::PointerDown {
                        pointer,
                        button: PointerButton::Left,
                    },
                );
                send(
                    session,
                    InputEvent::PointerUp {
                        pointer,
                        button: PointerButton::Left,
                    },
                );
            };
            let blank = Point::new((fold.left + fold.right) / 2.0, fonts::editor().line_h + 2.0);
            for (point, cursor) in [
                (Point::new(1.0, blank.y), CursorIcon::Default),
                (
                    Point::new(expected_left - 25.0, blank.y),
                    CursorIcon::Default,
                ),
                (blank, CursorIcon::Default),
                (
                    Point::new(
                        (bulb.left + bulb.right) / 2.0,
                        (bulb.top + bulb.bottom) / 2.0,
                    ),
                    CursorIcon::Pointer,
                ),
                (
                    Point::new((git.left + git.right) / 2.0, (git.top + git.bottom) / 2.0),
                    CursorIcon::Pointer,
                ),
            ] {
                send(
                    &mut session,
                    InputEvent::PointerMove(PointerData::mouse(point)),
                );
                assert!(
                    arrow_visible(&session, "Fold code at line 1"),
                    "gutter point {point:?}"
                );
                assert!(
                    arrow_visible(&session, "Fold code at line 4"),
                    "gutter point {point:?}"
                );
                assert_eq!(
                    session
                        .tree()
                        .cursor_at(point)
                        .unwrap_or(CursorIcon::Default),
                    cursor,
                    "gutter point {point:?}, font={size}, scale={factor}"
                );
            }
            send(
                &mut session,
                InputEvent::PointerLeave(PointerData::mouse(blank)),
            );
            assert!(!arrow_visible(&session, "Fold code at line 1"));
            assert!(!arrow_visible(&session, "Fold code at line 4"));
            send(
                &mut session,
                InputEvent::PointerMove(PointerData::mouse(blank)),
            );
            assert!(arrow_visible(&session, "Fold code at line 1"));
            assert!(arrow_visible(&session, "Fold code at line 4"));
            assert_eq!(
                session
                    .tree()
                    .cursor_at(blank)
                    .unwrap_or(CursorIcon::Default),
                CursorIcon::Default
            );
            click(&mut session, blank.x, blank.y);
            assert_eq!(
                exposed
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .get()
                    .workspace
                    .active_editor()
                    .unwrap()
                    .cursor(),
                0,
                "blank column click must not move the caret"
            );
            click(
                &mut session,
                (fold.left + fold.right) / 2.0,
                (fold.top + fold.bottom) / 2.0,
            );
            assert_eq!(
                session.tree().cursor_at(Point::new(
                    (fold.left + fold.right) / 2.0,
                    (fold.top + fold.bottom) / 2.0
                )),
                Some(CursorIcon::Pointer)
            );
            assert!(arrow_visible(&session, "Fold code at line 4"));
            assert!(arrow_visible(&session, "Unfold code at line 1"));
            let state = exposed.lock().unwrap().clone().unwrap();
            assert!(
                crate::app::editing::active_projection(&state.get(), rect).folded(),
                "Git hover and lightbulb must not intercept folding"
            );
            check_source(&session);
            click(&mut session, expected_left + 0.5, 4.0);
            assert!(
                !arrow_visible(&session, "Unfold code at line 1"),
                "moving from the gutter into source hides every arrow"
            );
            assert!(!arrow_visible(&session, "Fold code at line 4"));
            assert_eq!(
                state.get().workspace.active_editor().unwrap().cursor(),
                0,
                "first character hit matches its painted position"
            );
            let fold = bounds(&session, "Unfold code at line 1");
            click(
                &mut session,
                (fold.left + fold.right) / 2.0,
                (fold.top + fold.bottom) / 2.0,
            );
            assert!(!crate::app::editing::active_projection(&state.get(), rect).folded());
            assert!(arrow_visible(&session, "Fold code at line 1"));
            check_source(&session);
            if size == 12
                && factor == 1.0
                && let Some(path) = std::env::var_os("LOOG_FOLD_PREVIEW")
            {
                application
                    .resources()
                    .provide(lgui::icons::IconRegistration(Arc::new(
                        crate::app::svg_icons(),
                    )));
                let mut surface = crate::ui::test_support::TestSurface::new(4 * 1024 * 1024);
                let frame = lgui::renderer::FrameInfo::new(
                    lgui::core::PhysicalRect::new(0, 0, 640, 180),
                    &[],
                    scale,
                    lgui::renderer::FrameReason::SceneChange,
                    true,
                );
                lgui::assets::backend::with_render_resources(
                    &application,
                    lgui::RenderResources::new(),
                    || surface.draw(&session.tree().scene().project_to_physical(scale), &frame),
                )
                .unwrap();
                let mut pixels = surface.pixels().to_vec();
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                image::save_buffer(path, &pixels, 640, 180, image::ColorType::Rgba8).unwrap();
            }
        }
    }
    fonts::set(&fonts::FontSettings::EDITOR, &fonts::FontSettings::TERMINAL);
}

#[test]
fn indent_guides_mark_each_level_start_and_run_through_blank_lines() {
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Arc;

    // Lines 2 to 9 sit inside the first block; the blank line 8 borrows the
    // smaller indentation of its neighbours.
    let code = "for (a) {\n  let v = 1;\n  for (b) {\n    v = (v & 1)\n      ? 1\n      : 2;\n  }\n\n  done[v] = v;\n}\n";
    let rect = UiRect::new(0.0, 0.0, 420.0, 230.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state(document(code)));
        let git = cx.state(GitStoreSnapshot::default());
        let id = UiId::new("indent-guides-test");
        let focus = cx.focus_handle(id.clone());
        render(PaneId::new(1), rect, state, git, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);

    let mut rows: std::collections::BTreeMap<i32, Vec<f32>> = Default::default();
    for node in session.tree().nodes().iter().filter(|node| {
        node.semantics
            .as_ref()
            .is_some_and(|s| s.name.as_deref() == Some("Indent guide"))
    }) {
        let rect = node.layout_rect;
        assert_eq!(
            rect.left,
            rect.left.round(),
            "a guide lies on a whole pixel"
        );
        assert_eq!(rect.width(), 1.0);
        rows.entry(rect.top.round() as i32)
            .or_default()
            .push(rect.left);
    }
    let rows: Vec<Vec<f32>> = rows
        .into_values()
        .map(|mut lefts| {
            lefts.sort_by(f32::total_cmp);
            lefts
        })
        .collect();
    // One guide per level start, none where the line's own text begins.
    let counts: Vec<usize> = rows.iter().map(Vec::len).collect();
    assert_eq!(counts, [1, 1, 2, 3, 3, 1, 1, 1]);
    // Every line's first guide is at the same column, blank line included.
    let first: Vec<f32> = rows.iter().map(|lefts| lefts[0]).collect();
    assert!(first.windows(2).all(|pair| pair[0] == pair[1]));
}

#[test]
fn the_guide_of_the_cursors_block_is_brighter_than_the_others() {
    const CODE: &str = "for (a) {\n  let v = 1;\n  for (b) {\n    v = (v & 1)\n      ? 1\n      : 2;\n  }\n\n  done[v] = v;\n}\n";
    let active = Some(theme::c().text_ghost);
    let rest = Some(theme::c().border);

    // On a line that opens a block, the guide inside that block is active, but
    // not the inner block's guides.
    let on_opener = indent_guide_fills(CODE, 0);
    assert_eq!(
        on_opener,
        [
            vec![active],
            vec![active],
            vec![active, rest],
            vec![active, rest, rest],
            vec![active, rest, rest],
            vec![active],
            vec![active],
            vec![active],
        ]
    );

    // Inside the innermost block, only that block's guide, along its own lines.
    let inside = indent_guide_fills(CODE, 59);
    assert_eq!(
        inside,
        [
            vec![rest],
            vec![rest],
            vec![rest, rest],
            vec![rest, rest, active],
            vec![rest, rest, active],
            vec![rest],
            vec![rest],
            vec![rest],
        ]
    );
}

#[test]
fn the_active_block_strip_stays_visible_over_the_scrollbar_thumb() {
    use crate::ui::test_support::TestSurface;
    use lgui::application::AppView;
    use lgui::core::{PhysicalRect, Point, UiScale};
    use lgui::prelude::Color;
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;
    use std::sync::Arc;

    // The cursor is on line 1, which opens a block over lines 2 to 9.
    let code = format!(
        "for (a) {{\n  let v = 1;\n  for (b) {{\n    v = (v & 1)\n      ? 1\n      : 2;\n  }}\n\n  done[v] = v;\n}}\n{}",
        "next();\n".repeat(60)
    );
    let rect = UiRect::new(0.0, 0.0, 420.0, 230.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = document(&code);
            app.editor.editor_hovered = Some(PaneId::new(1));
            app
        }));
        let git = cx.state(GitStoreSnapshot::default());
        let id = UiId::new("active-block-ruler-test");
        let focus = cx.focus_handle(id.clone());
        render(PaneId::new(1), rect, state, git, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let strips: Vec<UiRect> = session
        .tree()
        .nodes()
        .iter()
        .filter(|node| node.style.fill == Some(Color(0x8399b3)))
        .map(|node| node.layout_rect)
        .collect();
    assert_eq!(strips.len(), 1, "one strip for the active block");
    let strip = strips[0];
    let thumb_node = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.style.fill == Some(theme::c().text_dim)
                && node.style.radius == 0.0
                && node.layout_rect.right == rect.right
        })
        .expect("a visible scrollbar thumb");
    let thumb = thumb_node.layout_rect;
    assert_eq!(strip.width(), 2.0);
    assert_eq!(strip.right, thumb.right);
    let overlap_top = strip.top.max(thumb.top);
    let overlap_bottom = strip.bottom.min(thumb.bottom);
    assert!(overlap_top < overlap_bottom);
    let point = Point::new(strip.right - 1.0, (overlap_top + overlap_bottom) / 2.0);
    assert_eq!(session.tree().hit_test(point).unwrap().id, thumb_node.id);

    let scale = UiScale::ONE;
    let bounds = PhysicalRect::new(0, 0, rect.width() as i32, rect.height() as i32);
    let frame = FrameInfo::new(bounds, &[], scale, FrameReason::SceneChange, true);
    let mut surface = TestSurface::new_opaque(1024 * 1024);
    surface
        .draw(&session.tree().scene().project_to_physical(scale), &frame)
        .unwrap();
    let pixel = (point.y as usize * bounds.width() as usize + point.x as usize) * 4;
    assert_eq!(&surface.pixels()[pixel..pixel + 3], &[0xb3, 0x99, 0x83]);
    // The ruler maps rows onto the track in proportion, so whatever the scale,
    // a strip that starts after one line and spans eight is eight times as tall
    // as the distance from the top of the ruler to its start.
    let (top, height) = (strip.top - rect.top, strip.height());
    assert!(top > 0.0);
    assert!(
        (height / top - 8.0).abs() < 0.3,
        "starts at line 2 and spans eight lines: top {top}, height {height}"
    );
}
