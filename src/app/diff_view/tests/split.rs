//! Side-by-side diffs: numbers, curves, controls and change focus.

use super::*;

#[test]
fn split_diff_keeps_numbers_central_and_updates_curves_while_scrolling() {
    use crate::features::git::diff::parse_unified;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, PointerData, UiPathCommand, UiScale};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};
    let mut patch = "diff --git a/.env.example b/.env.example\n--- a/.env.example\n+++ b/.env.example\n@@ -1,52 +1,55 @@\n".to_owned();
    for line in [
        "# msites — CMS configuration",
        "# Copy this file to .env.local before starting.",
        "",
        "# R2 object storage",
        "MSITES_CMS_R2_ACCOUNT_ID=",
        "MSITES_CMS_R2_ACCESS_KEY_ID=",
        "MSITES_CMS_R2_SECRET_ACCESS_KEY=",
        "MSITES_CMS_R2_BUCKET=msites",
        "",
        "# Public images",
    ] {
        patch.push_str(&format!(" {line}\n"));
    }
    patch.push_str("-# Optional HTTPS public image domain.\n-# Leave empty to serve private R2 objects through the API.\n+# Required HTTPS public image domain.\n+# Pages use this origin plus the actual object path.\n+# The API does not proxy images.\n+# Image requests go directly to the public origin.\n MSITES_CMS_R2_PUBLIC_URL=\n \n # Uploads\n MSITES_CMS_UPLOAD_MAX_SIZE=10485760\n+# Accepted image formats\n+MSITES_CMS_IMAGE_FORMATS=jpeg,png,webp\n+\n # Image delivery\n-# Proxy image requests through the CMS API.\n-MSITES_CMS_IMAGE_PROXY=true\n \n # Cache policy\n-MSITES_CMS_ASSET_CACHE_TTL=3600\n+MSITES_CMS_ASSET_CACHE_TTL=86400\n");
    for index in 0..30 {
        patch.push_str(&format!(" MSITES_CMS_OPTION_{index:02}=default\n"));
    }
    let document = DiffDocument::from_unified(
        "repo".into(),
        ".env.example".into(),
        DiffTarget::IndexToWorktree,
        parse_unified(&patch).unwrap(),
    );
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 1100.0, 440.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.git.ui.split_diff = true;
            app.workspace.open_diff(document.clone());
            app
        }));
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        render(
            state.get().workspace.active_pane(),
            viewport,
            state,
            cx.state_with(GitStoreSnapshot::default),
            cx.focus_handle(id),
        )
    });
    let context = ApplicationContext::empty(Default::default());
    let _text = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let columns = crate::ui::diff_split::Columns::new(viewport, 0.5);
    let numbers = session
        .tree()
        .nodes()
        .iter()
        .filter(|node| node.text.as_deref() == Some("1"))
        .collect::<Vec<_>>();
    assert_eq!(numbers.len(), 2);
    assert!(
        numbers
            .iter()
            .all(|node| node.layout_rect.left >= columns.gutter.left
                && node.layout_rect.right <= columns.gutter.right)
    );
    for label in ["Split", "Inline", "Open File"] {
        assert!(
            session
                .tree()
                .nodes()
                .iter()
                .any(|node| node.text.as_deref() == Some(label)),
            "existing control {label} must remain available"
        );
    }
    let stage = session
        .tree()
        .nodes()
        .iter()
        .find(|node| {
            node.semantics
                .as_ref()
                .and_then(|semantics| semantics.name.as_deref())
                == Some("Revert change")
        })
        .expect("the working diff has a revert button");
    let button = stage.layout_rect;
    let point = lgui::core::Point::new(
        (button.left + button.right) / 2.0,
        (button.top + button.bottom) / 2.0,
    );
    assert_eq!(session.tree().hit_test(point).unwrap().id, stage.id);
    let pointer = PointerData::mouse(point);
    let hover = session.handle_input(InputEvent::PointerMove(pointer));
    assert!(
        hover.animation_changed,
        "a Git button schedules the change preview"
    );
    assert!(
        hover.dirty_bounds.is_some_and(|bounds| {
            bounds.left == viewport.left && bounds.right == viewport.right
        }),
        "hover invalidates both code columns"
    );
    let _ = session.handle_input(InputEvent::PointerLeave(pointer));
    let slope = |session: &UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .find_map(|node| {
                let commands = node.path.as_ref()?.commands();
                if let [
                    UiPathCommand::MoveTo(start),
                    UiPathCommand::CubicTo { to, .. },
                    ..,
                ] = commands
                {
                    Some(to.y - start.y)
                } else {
                    None
                }
            })
            .expect("a curved change connector")
    };
    let before = slope(&session);
    let state = exposed.lock().unwrap().clone().unwrap();
    state.update(|app| app.workspace.set_active_scroll(0.0, 8.0 * row_h()));
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(
        (slope(&session) - before).abs() > 1.0,
        "the connector must change shape, not just translate"
    );
    if let Some(output) = std::env::var_os("LOOG_SPLIT_PREVIEW") {
        use lgui::core::PhysicalRect;
        use lgui::renderer::{FrameInfo, FrameReason};
        let scale = UiScale::new(1.5);
        let frame = FrameInfo::new(
            PhysicalRect::new(0, 0, 1650, 660),
            &[],
            scale,
            FrameReason::SceneChange,
            true,
        );
        let mut surface = crate::ui::test_support::TestSurface::new(12 * 1024 * 1024);
        lgui::assets::backend::with_render_resources(
            &context,
            lgui::RenderResources::new(),
            || {
                surface
                    .draw(&session.tree().scene().project_to_physical(scale), &frame)
                    .unwrap()
            },
        );
        let mut pixels = surface.pixels().to_vec();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        image::save_buffer(output, &pixels, 1650, 660, image::ColorType::Rgba8).unwrap();
    }
}

#[test]
fn split_controls_snap_to_either_stationary_side_and_stay_there_while_scrolling() {
    use crate::features::git::{
        diff::parse_unified, diff_selection::DiffSide, split_layout::Layout,
    };
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    // Exercise replacements in both directions and zero-height insertion anchors.
    for (old, new, side, label) in [
        (2, 80, DiffSide::Old, "left"),
        (80, 2, DiffSide::New, "right"),
        (0, 80, DiffSide::Old, "left-empty"),
        (80, 0, DiffSide::New, "right-empty"),
    ] {
        let mut patch = format!(
            "diff --git a/a.css b/a.css\n--- a/a.css\n+++ b/a.css\n@@ -1,{} +1,{} @@\n",
            old + 120,
            new + 120
        );
        for i in 0..60 {
            patch.push_str(&format!(" before-{i:02}\n"));
        }
        for i in 0..old {
            patch.push_str(&format!("-old-{i:02}\n"));
        }
        for i in 0..new {
            patch.push_str(&format!("+new-{i:02}\n"));
        }
        for i in 0..60 {
            patch.push_str(&format!(" after-{i:02}\n"));
        }
        let document = DiffDocument::from_unified(
            "repo".into(),
            "a.css".into(),
            DiffTarget::HeadToWorktree,
            parse_unified(&patch).unwrap(),
        );
        let fixture = document.clone();
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, 900.0, 400.0);
        let body = UiRect::new(0.0, crate::ui::diff_editor::TOOLBAR_H, 900.0, 400.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.git.ui.split_diff = true;
                app.workspace.open_diff(document.clone());
                app
            }));
            *output.lock().unwrap() = Some(state.clone());
            let id = cx.use_stable_id();
            render(
                state.get().workspace.active_pane(),
                viewport,
                state,
                cx.state_with(GitStoreSnapshot::default),
                cx.focus_handle(id),
            )
        });
        let context = ApplicationContext::empty(Default::default());
        let _text = crate::ui::test_support::install_text_environment(&context);
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        let projection = fixture.split_projection();
        let change = projection.changes[0].clone();
        let layout = Layout::new(&fixture, None);
        let height = row_h();
        let viewport_rows = body.height() / height;
        let control = |session: &UiSession, name| {
            session
                .tree()
                .nodes()
                .iter()
                .find(|node| {
                    node.semantics
                        .as_ref()
                        .and_then(|semantics| semantics.name.as_deref())
                        == Some(name)
                })
                .expect("change control")
                .layout_rect
        };
        let mut stable: Option<f32> = None;
        let mut other_offset: Option<f32> = None;
        for delta in [4.0, 8.0, 16.0, 24.0] {
            let anchor = change.start as f32 + delta;
            let scroll = anchor - viewport_rows / 3.0;
            state.update(|app| app.workspace.set_active_scroll(0.0, scroll * height));
            session.render_view(&view, viewport, UiScale::ONE);
            let arrow = control(&session, "Revert change");
            let check = control(&session, "Include this change in the commit");
            let offset = layout.offset(side, scroll, viewport_rows);
            let expected = body.top
                + ((projection.position(side, change.start as f32)
                    + projection.position(side, change.end as f32))
                    / 2.0
                    - offset)
                    * height;
            let centre = (arrow.top + arrow.bottom) / 2.0;
            assert!(
                (centre - expected).abs() < 0.01,
                "{label}: snap to the stationary change centre, delta {delta}"
            );
            assert_eq!((arrow.top, arrow.bottom), (check.top, check.bottom));
            assert!(arrow.top >= body.top && arrow.bottom <= body.bottom);
            if let Some(previous) = stable {
                assert!(
                    (centre - previous).abs() < 0.01,
                    "{label}: scrolling must not pull controls away"
                );
            }
            stable = Some(centre);
            let other = if side == DiffSide::Old {
                DiffSide::New
            } else {
                DiffSide::Old
            };
            let offset = layout.offset(other, scroll, viewport_rows);
            if let Some(previous) = other_offset {
                assert!(offset > previous, "the opposite column really scrolls");
            }
            other_offset = Some(offset);
        }
        // Near either end of the plateau a button straddles a ribbon
        // edge, but its centre is still covered and must remain snapped.
        if old == 0 || new == 0 {
            let mut snapped_top: Option<f32> = None;
            for (delta, snaps) in [
                (24.0, true),
                (79.75, true),
                (24.0, true),
                (0.25, true),
                (24.0, true),
            ] {
                let scroll = change.start as f32 + delta - viewport_rows / 3.0;
                state.update(|app| app.workspace.set_active_scroll(0.0, scroll * height));
                session.render_view(&view, viewport, UiScale::ONE);
                let centres = [DiffSide::Old, DiffSide::New].map(|side| {
                    body.top
                        + ((projection.position(side, change.start as f32)
                            + projection.position(side, change.end as f32))
                            / 2.0
                            - layout.offset(side, scroll, viewport_rows))
                            * height
                });
                let expected = if snaps {
                    centres[if side == DiffSide::Old { 0 } else { 1 }]
                } else {
                    (centres[0] + centres[1]) / 2.0
                };
                let arrow = control(&session, "Revert change");
                let check = control(&session, "Include this change in the commit");
                assert!(
                    (arrow.top - (expected - 10.0).max(body.top)).abs() < 0.01,
                    "{label}: edge release/restore, delta {delta}"
                );
                assert_eq!((arrow.top, arrow.bottom), (check.top, check.bottom));
                if snaps {
                    if let Some(top) = snapped_top {
                        assert!(
                            (arrow.top - top).abs() < 0.01,
                            "restore the original snap position"
                        );
                    }
                    snapped_top = Some(arrow.top);
                }
            }
        }
        // Leaving the focus interval restores the existing ribbon-centre rule.
        for anchor in [change.start as f32 - 2.0, change.end as f32 + 2.0] {
            let scroll = anchor - viewport_rows / 3.0;
            state.update(|app| app.workspace.set_active_scroll(0.0, scroll * height));
            session.render_view(&view, viewport, UiScale::ONE);
            let centres = [DiffSide::Old, DiffSide::New].map(|side| {
                body.top
                    + ((projection.position(side, change.start as f32)
                        + projection.position(side, change.end as f32))
                        / 2.0
                        - layout.offset(side, scroll, viewport_rows))
                        * height
            });
            let original_top = ((centres[0] + centres[1]) / 2.0 - 10.0).max(body.top);
            assert!(
                (control(&session, "Revert change").top - original_top).abs() < 0.01,
                "{label}: preserve unfocused placement"
            );
        }
        if let Some(directory) = std::env::var_os("LOOG_SPLIT_SNAP_PREVIEW") {
            use lgui::renderer::{FrameInfo, FrameReason};
            let scroll = change.start as f32 + 16.0 - viewport_rows / 3.0;
            state.update(|app| app.workspace.set_active_scroll(0.0, scroll * height));
            session.render_view(&view, viewport, UiScale::ONE);
            context
                .resources()
                .provide(lgui::icons::IconRegistration(Arc::new(
                    crate::app::svg_icons(),
                )));
            let mut surface = crate::ui::test_support::TestSurface::new(4 * 1024 * 1024);
            let frame = FrameInfo::new(
                UiScale::ONE.physical_rect(viewport),
                &[],
                UiScale::ONE,
                FrameReason::SceneChange,
                true,
            );
            lgui::assets::backend::with_render_resources(
                &context,
                lgui::RenderResources::new(),
                || surface.draw(&session.tree().scene(), &frame),
            )
            .unwrap();
            let mut pixels = surface.pixels().to_vec();
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            image::save_buffer(
                PathBuf::from(directory).join(format!("split-snap-{label}.png")),
                &pixels,
                900,
                400,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

#[test]
fn insertion_and_deletion_controls_are_visible_before_the_first_scroll() {
    use crate::features::git::diff::parse_unified;
    use lgui::application::AppView;
    use lgui::core::{Point, UiScale};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    // A normal three-context-line hunk: the short side is clamped at
    // scroll zero while the shared anchor already lies in the insertion.
    for insertion in [true, false] {
        let (old, new) = if insertion { (6, 246) } else { (246, 6) };
        let changed = if insertion { "+added\n" } else { "-removed\n" };
        let patch = format!(
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1201,{old} +1201,{new} @@\n one\n two\n three\n{} four\n five\n six\n",
            changed.repeat(240)
        );
        let document = DiffDocument::from_unified(
            "repo".into(),
            "a.rs".into(),
            DiffTarget::HeadToWorktree,
            parse_unified(&patch).unwrap(),
        );
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, 900.0, 400.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.git.ui.split_diff = true;
                app.workspace.open_diff(document.clone());
                app
            }));
            *output.lock().unwrap() = Some(state.clone());
            let id = cx.use_stable_id();
            render(
                state.get().workspace.active_pane(),
                viewport,
                state,
                cx.state_with(GitStoreSnapshot::default),
                cx.focus_handle(id),
            )
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        let mut initial_top: Option<f32> = None;
        for scroll in [0.0, 0.25, 0.5, 1.0, 0.0] {
            state.update(|app| app.workspace.set_active_scroll(0.0, scroll * row_h()));
            session.render_view(&view, viewport, UiScale::ONE);
            for name in ["Revert change", "Include this change in the commit"] {
                let node = session
                    .tree()
                    .nodes()
                    .iter()
                    .find(|node| {
                        node.semantics
                            .as_ref()
                            .and_then(|semantics| semantics.name.as_deref())
                            == Some(name)
                    })
                    .unwrap();
                let bounds = node.hit_rect;
                assert!(
                    bounds.top >= crate::ui::diff_editor::TOOLBAR_H
                        && bounds.bottom <= viewport.bottom,
                    "the first visible change needs visible controls at scroll {scroll}, insertion={insertion}"
                );
                let point = Point::new(
                    (bounds.left + bounds.right) / 2.0,
                    (bounds.top + bounds.bottom) / 2.0,
                );
                assert_eq!(session.tree().hit_test(point).unwrap().id, node.id);
                if let Some(top) = initial_top {
                    assert!(
                        (bounds.top - top).abs() < 0.01,
                        "small scroll must not change visibility or placement"
                    );
                }
                initial_top = Some(bounds.top);
            }
        }
    }
}

#[test]
fn split_change_focus_follows_the_curve_and_reveals_the_other_side() {
    use crate::features::git::diff::parse_unified;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{
        CursorIcon, InputEvent, Point, PointerButton, PointerData, UiScale, dispatch_event_handlers,
    };
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};

    let patch = format!(
        "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -2,16 +2,32 @@\n start\n{} between\n still here\n-old value\n+new value\n{}",
        "+added\n".repeat(16),
        " context\n".repeat(12)
    );
    let document = DiffDocument::commit(
        "repo".into(),
        "a.txt".into(),
        "1234567".into(),
        parse_unified(&patch).unwrap(),
    );
    let exposed = Arc::new(Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let height = row_h();
    let viewport = UiRect::new(0.0, 0.0, 840.0, TOOLBAR_H + 8.0 * height);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.git.ui.split_diff = true;
            app.workspace.open_diff(document.clone());
            app
        }));
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        let store = cx.state_with(GitStoreSnapshot::default);
        let pane = state.get().workspace.active_pane();
        super::super::render(
            pane,
            viewport,
            state.clone(),
            crate::app::git_view::binding(&state, &store),
            id.clone(),
            cx.focus_handle(id),
            crate::app::editor_view::binding(state, store, pane, viewport),
        )
    });
    let context = ApplicationContext::empty(Default::default());
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let window = lgui::window::WindowId::new("diff-change-focus-test");
    let send = |session: &mut UiSession, input| {
        let events = session.handle_input(input);
        let hover_frame = events.animation_changed;
        session.dispatch_output(events, &context, &window);
        for event in session.apply_pending_updates().focus_events {
            for handler in session.tree().handler_events(&event) {
                dispatch_event_handlers(&handler, &context, &window);
            }
        }
        if hover_frame {
            let _ = session.advance(16.0);
        }
        session.render_view(&view, viewport, UiScale::ONE);
        hover_frame
    };
    let click = |session: &mut UiSession, point| {
        let pointer = PointerData::mouse(point);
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
    let shows = |session: &UiSession, label| {
        session
            .tree()
            .nodes()
            .iter()
            .any(|node| node.text.as_deref() == Some(label))
    };
    let ribbon_fills = |session: &UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .filter_map(|node| {
                let stroke = node.path_style.stroke?;
                assert_eq!(stroke.width, 1.0, "the ribbon outline stays thin");
                node.path_style.fill
            })
            .collect::<Vec<_>>()
    };
    let initial_fills = ribbon_fills(&session);
    let columns = crate::ui::diff_split::Columns::new(viewport, 0.5);
    let bridge_x = (columns.bridge.left + columns.bridge.right) / 2.0;
    let addition = Point::new(bridge_x, TOOLBAR_H + 6.0 * height);
    assert!(send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(addition)),
    ));
    assert_eq!(
        session.tree().cursor_at(addition),
        Some(CursorIcon::Pointer)
    );
    assert_ne!(ribbon_fills(&session), initial_fills);
    assert!(
        session.tree().nodes().iter().any(|node| {
            node.text.as_deref() == Some("3")
                && node.layout_rect.left == columns.numbers[1].left
                && node
                    .text_style
                    .as_ref()
                    .is_some_and(|style| style.color == theme::c().text_bright)
        }),
        "a highlighted line number uses the brighter text color"
    );
    assert!(
        session.tree().nodes().iter().any(|node| {
            node.style.fill == Some(theme::c().diff.add_mark)
                && (node.layout_rect.top - (TOOLBAR_H + 2.0 * height)).abs() < 1.0
                && node.layout_rect.left >= columns.numbers[0].left
                && node.layout_rect.right <= columns.numbers[0].right
        }),
        "a pure addition has a marker on the old side"
    );
    assert!(send(
        &mut session,
        InputEvent::PointerLeave(PointerData::mouse(addition)),
    ));
    assert_eq!(
        ribbon_fills(&session),
        initial_fills,
        "window leave clears the preview"
    );
    assert!(send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(addition)),
    ));
    click(&mut session, addition);
    assert_eq!(
        state.get().editor.diff_change_focus.as_ref().unwrap().block,
        0
    );
    click(&mut session, addition);
    assert!(state.get().editor.diff_change_focus.is_none());

    let blank = Point::new(bridge_x, TOOLBAR_H + height);
    assert!(send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(blank)),
    ));
    assert_ne!(session.tree().cursor_at(blank), Some(CursorIcon::Pointer));
    assert_eq!(ribbon_fills(&session), initial_fills);
    assert!(!shows(&session, "new value"));

    let number = columns.numbers[0];
    let old_line = Point::new((number.left + number.right) / 2.0, TOOLBAR_H + 4.5 * height);
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(old_line)),
    );
    click(&mut session, old_line);
    assert_eq!(
        state.get().editor.diff_change_focus.as_ref().unwrap().block,
        1
    );
    assert!(state.get().editor.diff_selection.is_none());
    assert!(
        shows(&session, "new value"),
        "the other side was scrolled into view"
    );
    let focused_fills = ribbon_fills(&session);
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(blank)),
    );
    assert_eq!(
        ribbon_fills(&session),
        focused_fills,
        "focus survives mouse movement"
    );
    assert!(
        state.get().editor.focused,
        "a change click focuses the diff editor"
    );
    click(&mut session, Point::new(100.0, TOOLBAR_H + height));
    assert!(state.get().editor.diff_change_focus.is_none());
    assert_ne!(ribbon_fills(&session), focused_fills);
}
