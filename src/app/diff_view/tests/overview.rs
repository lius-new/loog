//! The changes overview: collapsing, virtualization and the overview marks.

use super::*;

#[test]
fn changes_view_collapses_files_and_virtualizes_inline_and_split_sections() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerButton, PointerData, UiScale};
    use lgui::session::UiSession;
    use std::sync::{Arc, Mutex};
    let mut original_chrome: Option<Vec<String>> = None;
    for split in [false, true] {
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, 900.0, 600.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.git.ui.split_diff = split;
                app.workspace.open_diff(sample_overview(0));
                app
            }));
            *output.lock().unwrap() = Some(state.clone());
            let store = cx.state_with(GitStoreSnapshot::default);
            let id = cx.use_stable_id();
            let focus = cx.focus_handle(id);
            render(
                state.get().workspace.active_pane(),
                viewport,
                state,
                store,
                focus,
            )
        });
        let context = ApplicationContext::empty(Default::default());
        let _text = crate::ui::test_support::install_text_environment(&context);
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let state = exposed.lock().unwrap().clone().unwrap();
        assert!(
            !session.tree().nodes().iter().any(|node| {
                node.layout_rect.left == viewport.right - SCROLLBAR_SIZE + 1.0
                    && node.layout_rect.width() == 4.0
                    && matches!(node.style.fill, Some(color) if color == theme::c().diff.add_mark
                    || color == theme::c().diff.del_mark)
            }),
            "All Changes must not show overview marks"
        );
        let texts = || {
            session
                .tree()
                .nodes()
                .iter()
                .filter_map(|node| node.text.as_deref())
                .collect::<Vec<_>>()
        };
        // Both modes must share the same toolbar sizes and file headings.
        // Only the Inline/Split button's selected appearance may differ, and
        // split adds the linked-change toggle at the right end, which moves
        // the right-aligned buttons sideways, so toolbar x positions are left out.
        let mut chrome = session
            .tree()
            .nodes()
            .iter()
            .filter(|node| node.layout_rect.bottom <= TOOLBAR_H && node.text.is_some())
            .map(|node| {
                let rect = node.layout_rect;
                format!(
                    "{} {} {} {:?}",
                    rect.width(),
                    rect.top,
                    rect.bottom,
                    node.text
                )
            })
            .collect::<Vec<_>>();
        for expected in ["src/app.rs", "src/ui/git_panel.rs", "notes/review.md"] {
            assert!(texts().contains(&expected), "Missing {expected}");
            let heading = format!("Collapse {expected}");
            let headers = session
                .tree()
                .nodes()
                .iter()
                .filter(|node| {
                    node.semantics.as_ref().and_then(|s| s.name.as_deref())
                        == Some(heading.as_str())
                })
                .collect::<Vec<_>>();
            assert_eq!(
                headers.len(),
                1,
                "each file must retain one shared heading, split={split}"
            );
            assert_eq!(
                (headers[0].layout_rect.left, headers[0].layout_rect.right),
                (viewport.left, viewport.right)
            );
            assert_eq!(headers[0].style.fill, Some(theme::c().sidebar));
            let header = headers[0].layout_rect;
            chrome.extend(session.tree().nodes().iter().filter_map(|node| {
                let rect = node.layout_rect;
                (rect.top >= header.top && rect.bottom <= header.bottom).then(|| {
                    // Inline has separate added/deleted rows, so later files
                    // naturally start lower. Compare within each heading.
                    let local = UiRect::new(
                        rect.left,
                        rect.top - header.top,
                        rect.right,
                        rect.bottom - header.top,
                    );
                    format!(
                        "{:?} {:?} {:?} {:?}",
                        local, node.style, node.text, node.semantics
                    )
                })
            }));
            for label in [
                format!("Open Changes for {expected}"),
                format!("Open File {expected}"),
            ] {
                assert!(
                    session.tree().nodes().iter().any(|node| node
                        .semantics
                        .as_ref()
                        .and_then(|s| s.name.as_deref())
                        == Some(label.as_str())),
                    "existing file action {label} must remain available, split={split}"
                );
            }
        }
        if let Some(original) = &original_chrome {
            assert_eq!(chrome.len(), original.len(), "existing chrome node count");
            for (index, (current, original)) in chrome.iter().zip(original).enumerate() {
                assert_eq!(
                    current, original,
                    "Split must preserve toolbar/file heading node {index}"
                );
            }
        } else {
            original_chrome = Some(chrome);
        }
        let preview = std::env::var_os(if split {
            "LOOG_SPLIT_CHANGES_PREVIEW"
        } else {
            "LOOG_CHANGES_PREVIEW"
        });
        if let Some(path) = preview {
            use lgui::core::PhysicalRect;
            use lgui::icons::IconRegistration;
            use lgui::renderer::{FrameInfo, FrameReason};
            context
                .resources()
                .provide(IconRegistration(Arc::new(crate::app::svg_icons())));
            let scale = UiScale::new(2.0);
            let mut surface = crate::ui::test_support::TestSurface::new(12 * 1024 * 1024);
            let frame = FrameInfo::new(
                PhysicalRect::new(0, 0, 1800, 1200),
                &[],
                scale,
                FrameReason::SceneChange,
                true,
            );
            lgui::assets::backend::with_render_resources(
                &context,
                lgui::RenderResources::new(),
                || {
                    surface
                        .draw(&session.tree().scene().project_to_physical(scale), &frame)
                        .unwrap();
                },
            );
            let mut pixels = surface.pixels().to_vec();
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            image::save_buffer(path, &pixels, 1800, 1200, image::ColorType::Rgba8).unwrap();
        }
        let header = session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.semantics.as_ref().and_then(|s| s.name.as_deref())
                    == Some("Collapse src/app.rs")
            })
            .unwrap()
            .layout_rect;
        let point = Point::new(header.left + 48.0, (header.top + header.bottom) / 2.0);
        for input in [
            InputEvent::PointerDown {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
        ] {
            let events = session.handle_input(input);
            session.dispatch_output(
                events,
                &context,
                &lgui::window::WindowId::new("changes-view-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        }
        let app = state.get();
        let collapsed = app.workspace.collapsed_diffs(app.workspace.active_pane());
        assert_eq!(collapsed.len(), 1);
        assert_eq!(
            collapsed.iter().next().unwrap().target,
            DiffTarget::HeadToIndex
        );
        state.update(|app| {
            app.workspace.open_diff(sample_overview(1000));
            app.workspace.set_active_scroll(0.0, 100_000.0);
        });
        session.render_view(&view, viewport, UiScale::ONE);
        let texts = session
            .tree()
            .nodes()
            .iter()
            .filter_map(|node| node.text.as_deref())
            .collect::<Vec<_>>();
        assert!(texts.contains(&"generated/file-0999.txt"));
        assert!(!texts.contains(&"src/app.rs"));
        assert!(
            session.tree().nodes().len() < 600,
            "Offscreen files must not create UI nodes"
        );
        // The heading of a file whose first rows scrolled off stays at the
        // top, and is pushed out as the file's last row leaves.
        state.update(|app| {
            app.workspace.open_diff(sample_overview(1000));
        });
        let (layout, name) = {
            let app = state.get();
            let collapsed = app.workspace.collapsed_diffs(app.workspace.active_pane());
            let document = app.workspace.active_diff().unwrap();
            let layout =
                document.changes_layout(split, &collapsed, crate::ui::diff_editor::heading_rows());
            let item = layout
                .sections
                .iter()
                .find(|item| item.body_rows > 0)
                .expect("an expanded file");
            (
                (item.index, item.top, item.body_top, item.body_rows),
                document.sections.as_ref().unwrap()[item.index]
                    .document
                    .path
                    .clone(),
            )
        };
        let (_, top, body_top, body_rows) = layout;
        let label = format!("Collapse {}", name.display());
        let heading_top = |session: &UiSession| {
            session
                .tree()
                .nodes()
                .iter()
                .find(|node| {
                    node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(label.as_str())
                })
                .map(|node| node.layout_rect.top)
        };
        let heading_h = crate::ui::diff_editor::file_heading_h();
        for (scroll, expected) in [
            ((top + 1) as f32 * row_h(), TOOLBAR_H),
            (
                (body_top + body_rows) as f32 * row_h() - heading_h / 2.0,
                TOOLBAR_H - heading_h / 2.0,
            ),
        ] {
            state.update(|app| app.workspace.set_active_scroll(0.0, scroll));
            session.render_view(&view, viewport, UiScale::ONE);
            assert_eq!(
                heading_top(&session),
                Some(expected),
                "pinned heading at scroll {scroll}, split={split}"
            );
        }
    }
}

#[test]
fn inline_overview_draws_added_and_deleted_display_rows_without_scrolling() {
    use crate::features::git::diff::parse_unified;
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Arc;

    // Source line 10 appears at display row 1 after the hunk header.
    let document = DiffDocument::from_unified(
        "repo".into(),
        "a.txt".into(),
        DiffTarget::IndexToWorktree,
        parse_unified(
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -10,3 +12,3 @@\n-old\n-older\n+new\n+newer\n same\n",
        )
        .unwrap(),
    );
    let viewport = UiRect::new(0.0, 0.0, 600.0, 300.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.git.ui.split_diff = false;
            app.workspace.open_diff(document.clone());
            app
        }));
        let store = cx.state_with(GitStoreSnapshot::default);
        let id = cx.use_stable_id();
        render(
            state.get().workspace.active_pane(),
            viewport,
            state,
            store,
            cx.focus_handle(id),
        )
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let marks = session
        .tree()
        .nodes()
        .iter()
        .filter(|node| {
            node.layout_rect.left == viewport.right - SCROLLBAR_SIZE + 1.0
                && node.layout_rect.width() == 4.0
                && node.style.fill.is_some()
        })
        .map(|node| (node.layout_rect, node.style.fill.unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(
        marks,
        [
            (
                UiRect::new(589.0, TOOLBAR_H + row_h(), 593.0, TOOLBAR_H + 3.0 * row_h()),
                theme::c().diff.del_mark,
            ),
            (
                UiRect::new(
                    589.0,
                    TOOLBAR_H + 3.0 * row_h(),
                    593.0,
                    TOOLBAR_H + 5.0 * row_h()
                ),
                theme::c().diff.add_mark,
            ),
        ]
    );
}

#[test]
fn side_by_side_overview_marks_changed_rows_beside_both_scrollbars() {
    use crate::features::git::diff::parse_unified;
    use crate::ui::diff_split::Columns;
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Arc;

    // The hunk heading is shared row 0; the two replaced lines are rows 1 and 2.
    let document = DiffDocument::from_unified(
        "repo".into(),
        "a.txt".into(),
        DiffTarget::IndexToWorktree,
        parse_unified(
            "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -10,3 +12,3 @@\n-old\n-older\n+new\n+newer\n same\n",
        )
        .unwrap(),
    );
    let viewport = UiRect::new(0.0, 0.0, 600.0, 300.0);
    let ratio = AppState::new().editor.diff_split.ratio;
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.git.ui.split_diff = true;
            app.workspace.open_diff(document.clone());
            app
        }));
        let store = cx.state_with(GitStoreSnapshot::default);
        let id = cx.use_stable_id();
        render(
            state.get().workspace.active_pane(),
            viewport,
            state,
            store,
            cx.focus_handle(id),
        )
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let body = UiRect::new(0.0, TOOLBAR_H, viewport.right, viewport.bottom);
    let lanes = [
        Columns::new(body, ratio).old.right - SCROLLBAR_SIZE + 1.0,
        viewport.right - SCROLLBAR_SIZE + 1.0,
    ];
    let mut marks = session
        .tree()
        .nodes()
        .iter()
        .filter(|node| {
            lanes.contains(&node.layout_rect.left)
                && node.layout_rect.width() == 4.0
                && node.style.fill.is_some()
        })
        .map(|node| (node.layout_rect, node.style.fill.unwrap()))
        .collect::<Vec<_>>();
    marks.sort_by(|a, b| a.0.left.total_cmp(&b.0.left));
    let (top, bottom) = (TOOLBAR_H + row_h(), TOOLBAR_H + 3.0 * row_h());
    let color = theme::c().diff.mod_mark;
    assert_eq!(
        marks,
        [
            (UiRect::new(lanes[0], top, lanes[0] + 4.0, bottom), color),
            (UiRect::new(lanes[1], top, lanes[1] + 4.0, bottom), color),
        ]
    );
}

#[test]
fn an_unresolved_conflict_that_matches_head_says_so_instead_of_no_changes() {
    use crate::features::git::diff::parse_unified;
    use crate::features::git::{ChangeDiff, ChangeGroup, DiffContent, DiffRequest};
    let empty = |target| {
        DiffDocument::from_unified(
            "repo".into(),
            "a.txt".into(),
            target,
            parse_unified("").unwrap(),
        )
    };
    let conflict = texts_of(empty(DiffTarget::HeadToWorktree));
    assert!(
        conflict
            .iter()
            .any(|text| text.starts_with("Matches the current version, still unresolved")),
        "{conflict:?}"
    );
    // An ordinary empty diff keeps its message.
    let ordinary = texts_of(empty(DiffTarget::IndexToWorktree));
    assert!(
        ordinary
            .iter()
            .any(|text| text.starts_with("No textual changes"))
    );

    // The same in the repository-wide Changes tab.
    let section = |group, target| {
        DiffDocument::from_content(
            DiffRequest {
                repository_root: "repo".into(),
                path: PathBuf::new(),
                target: DiffTarget::Changes,
            },
            DiffContent::Changes(vec![ChangeDiff {
                path: "a.txt".into(),
                target,
                group,
                content: Ok(DiffContent::Unified(parse_unified("").unwrap())),
            }]),
        )
    };
    let changes = texts_of(section(ChangeGroup::Conflicts, DiffTarget::HeadToWorktree));
    assert!(
        changes.contains(&"Matches the current version. Mark it as resolved to finish.".to_owned()),
        "{changes:?}"
    );
    let unstaged = texts_of(section(ChangeGroup::Unstaged, DiffTarget::IndexToWorktree));
    assert!(unstaged.contains(&"No textual changes.".to_owned()));
}
