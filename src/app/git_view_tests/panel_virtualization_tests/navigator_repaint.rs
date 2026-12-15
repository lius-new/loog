use super::*;
use crate::ui::git::history_branches;
use crate::ui::test_support::TestSurface;
use lgui::application::{AppView, ApplicationContext};
use lgui::renderer::{FrameInfo, FrameReason};
use lgui::session::UiSession;
use lgui::window::WindowId;

fn docked_history(viewport: UiRect, dock: UiRect) -> AppView {
    let (id, mut snapshot, history) = drawer_fixture();
    let repository = Arc::make_mut(&mut snapshot.repositories)
        .get_mut(&id)
        .unwrap();
    repository.stashes = Arc::default();
    Arc::make_mut(&mut repository.tags)[0].name = "navigator-release".into();

    Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            history(&mut app);
            app.git.ui.history_collapsed.clear();
            app.git.ui.history_branches = Some((
                "loog".into(),
                ["main", "origin/legacy-branch", "origin/second-branch"]
                    .into_iter()
                    .map(|name| BranchInfo {
                        name: name.into(),
                        remote: name.starts_with("origin/"),
                        current: name == "main",
                        oid: "abc00000".into(),
                        upstream: None,
                        worktree_path: None,
                    })
                    .collect(),
            ));
            app
        }));
        let store = cx.state_with(|| snapshot.clone());
        let editor_focus = cx.focus_handle(UiId::new("navigator-test-editor"));
        panel(viewport, VisualStyle::filled(theme::c().bg)).child(local_space_component(
            dock,
            move |_, body| {
                crate::ui::git::workbench::render_content(
                    body,
                    crate::app::git_view::binding(&state, &store),
                    store.into(),
                    editor_focus,
                )
            },
        ))
    })
}

#[test]
fn switching_commits_navigator_clears_previous_rows_without_pointer_move() {
    let viewport = UiRect::new(0.0, 0.0, 1000.0, 432.0);
    let dock = UiRect::new(17.25, 179.75, 977.25, 421.75);
    let list = UiRect::new(
        dock.left + history_branches::RAIL_W,
        dock.top,
        dock.left + history_branches::WIDTH - 1.0,
        dock.bottom,
    );
    let view = docked_history(viewport, dock);
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let window = WindowId::new("git-navigator-repaint");
    lgui::assets::backend::with_render_resources(&context, lgui::RenderResources::new(), || {
        for factor in [1.0, 1.25] {
            let scale = UiScale::new(factor);
            let physical = scale.physical_rect(viewport);
            let list = scale.physical_rect(list);
            let mut session = UiSession::new();
            let mut incremental = TestSurface::new_opaque(16 << 20);
            let mut reference = TestSurface::new_opaque(16 << 20);
            let all = FrameInfo::new(physical, &[], scale, FrameReason::SceneChange, true);
            for (button, expected) in [
                (None, "legacy-branch"),
                (Some("Tags (1)"), "navigator-release"),
                (Some("Stashes (0)"), "No stashes."),
                (Some("Branches (1)"), "legacy-branch"),
            ] {
                if let Some(button) = button {
                    let pointer = PointerData::mouse(center(named(&session, button).unwrap()));
                    for event in [
                        InputEvent::PointerDown {
                            pointer,
                            button: PointerButton::Left,
                        },
                        InputEvent::PointerUp {
                            pointer,
                            button: PointerButton::Left,
                        },
                    ] {
                        let output = session.dispatch_input(event, &context, &window);
                        if let Some(dirty) = output.dirty_bounds {
                            session.invalidations_mut().invalidate_rect(dirty);
                        }
                    }
                }
                let commit = session.render_view(&view, viewport, scale);
                let labels = text_nodes(&session);
                for label in ["legacy-branch", "navigator-release", "No stashes."] {
                    assert_eq!(labels.iter().any(|node| node == label), label == expected);
                }
                let dirty: Vec<_> = commit
                    .damage
                    .dirty
                    .effective_rects()
                    .into_iter()
                    .filter_map(|rect| scale.physical_rect_outward(rect).intersect(physical))
                    .collect();
                let partial = FrameInfo::new(
                    physical,
                    &dirty,
                    scale,
                    FrameReason::SceneChange,
                    commit.damage.dirty.is_full(),
                );
                incremental
                    .draw(&commit.scene.project_to_physical(scale), &partial)
                    .unwrap();
                reference
                    .draw(&session.tree().scene().project_to_physical(scale), &all)
                    .unwrap();
                assert_list_pixels(&incremental, &reference, physical, list, factor, expected);
            }
        }
    });
}

fn assert_list_pixels(
    incremental: &TestSurface,
    reference: &TestSurface,
    physical: PhysicalRect,
    list: PhysicalRect,
    factor: f32,
    expected: &str,
) {
    for y in list.top..list.bottom {
        let start = ((y * physical.width() + list.left) * 4) as usize;
        let end = start + (list.width() * 4) as usize;
        let difference = incremental.pixels()[start..end]
            .iter()
            .zip(&reference.pixels()[start..end])
            .position(|(&actual, &expected)| actual.abs_diff(expected) > 1);
        assert!(
            difference.is_none(),
            "{expected}, scale {factor}, row {y}: stale list pixels at byte {difference:?}"
        );
    }
}
