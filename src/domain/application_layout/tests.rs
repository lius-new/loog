use crate::domain::application_layout::*;
const V: Visibility = Visibility {
    git: true,
    files: true,
    terminal: true,
};
fn setup() -> (ApplicationLayout, Rect) {
    let rect = Rect::new(0.0, 30.0, 1200.0, 800.0);
    let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
    layout.sync(&[(10, 10), (11, 11)], Some(10));
    (layout, rect)
}
#[test]
fn swapping_regions_preserves_identities_hidden_masks_and_terminal_ownership() {
    let (mut layout, rect) = setup();
    layout.set_region_visible(1, false);
    let before = layout.clone();
    let original = layout.overview(rect);
    assert!(!layout.swap_regions(1, 1));
    assert!(!layout.swap_regions(1, 999));
    assert!(!layout.swap_regions(1, 5));
    assert_eq!(layout, before);
    assert!(layout.swap_regions(1, 4));
    assert_eq!(layout.sizes, before.sizes);
    assert_eq!(
        layout.default_terminal_region(),
        before.default_terminal_region()
    );
    assert_eq!(layout.terminal_region(10), before.terminal_region(10));
    assert_eq!(layout.terminal_view(4), before.terminal_view(4));
    assert!(!layout.region_visible(1, V));
    let swapped = layout.overview(rect);
    assert_eq!(
        layout.content_rect(&swapped, &Content::Editor),
        original
            .regions
            .iter()
            .find(|(id, _, _)| *id == 4)
            .map(|(_, _, rect)| *rect)
    );
    assert!(layout.swap_regions(1, 4));
    assert_eq!(layout.root, before.root);
    assert_eq!(layout.sizes, before.sizes);
}

#[test]
fn the_drawers_keep_their_width_while_the_window_is_resized() {
    let rect = Rect::new(0.0, 30.0, 1200.0, 800.0);
    let mut layout = ApplicationLayout::initial(rect, 300.0, 240.0, 240.0);
    layout.attach(10);
    let widths = |layout: &ApplicationLayout, rect: Rect| {
        let snapshot = layout.snapshot(rect, V);
        let width = |content: &Content| layout.content_rect(&snapshot, content).unwrap().width();
        (
            width(&Content::Files),
            width(&Content::Editor),
            width(&Content::Git),
        )
    };
    assert_eq!(widths(&layout, rect), (240.0, 660.0, 300.0));
    // Wide enough for the editor to keep its floor: the drawers do not move.
    for width in [1100.0, 1600.0, 1020.0, 1200.0] {
        let resized = Rect::new(0.0, 30.0, width, 800.0);
        layout.hold_drawer_widths(resized, V);
        let (files, editor, git) = widths(&layout, resized);
        assert!((files - 240.0).abs() < 0.01, "files at {width}: {files}");
        assert!((git - 300.0).abs() < 0.01, "git at {width}: {git}");
        assert!((editor - (width - 540.0)).abs() < 0.01, "editor at {width}");
    }
    // Narrower, the editor keeps its floor and the drawers narrow together ...
    let narrow = Rect::new(0.0, 30.0, 800.0, 800.0);
    layout.hold_drawer_widths(narrow, V);
    let (files, editor, git) = widths(&layout, narrow);
    assert!((editor - EDITOR_FLOOR).abs() < 0.01, "editor: {editor}");
    assert!((files / git - 240.0 / 300.0).abs() < 0.001, "{files} {git}");
    // ... and give the width back when the window grows again.
    layout.hold_drawer_widths(rect, V);
    assert_eq!(widths(&layout, rect), (240.0, 660.0, 300.0));
    // The same layout again changes nothing, so a frame does not dirty the state.
    assert!(!layout.hold_drawer_widths(rect, V));
    // Dragging a divider chooses the width the drawer keeps from then on.
    let divider = layout
        .snapshot(rect, V)
        .dividers
        .into_iter()
        .find(|divider| divider.split == 5 && divider.before == 0)
        .unwrap();
    assert!(layout.resize(&divider, 300.0, V));
    let wider = Rect::new(0.0, 30.0, 1500.0, 800.0);
    layout.hold_drawer_widths(wider, V);
    assert!((widths(&layout, wider).0 - 300.0).abs() < 0.01);
    // With the other drawer hidden, the one that shows keeps its width too.
    let hidden = Visibility { git: false, ..V };
    for window in [1000.0, 1400.0] {
        let resized = Rect::new(0.0, 30.0, window, 800.0);
        layout.hold_drawer_widths(resized, hidden);
        let snapshot = layout.snapshot(resized, hidden);
        assert_eq!(layout.content_rect(&snapshot, &Content::Git), None);
        let files = layout.content_rect(&snapshot, &Content::Files).unwrap();
        assert!((files.width() - 300.0).abs() < 0.01, "at {window}");
    }
}

#[test]
fn showing_a_drawer_does_not_change_the_width_of_the_one_already_shown() {
    // Too narrow for both drawers and the editor floor.
    let rect = Rect::new(0.0, 30.0, 1000.0, 800.0);
    let mut layout = ApplicationLayout::initial(rect, 288.0, 288.0, 240.0);
    layout.attach(10);
    let files_only = Visibility { git: false, ..V };
    let width = |layout: &ApplicationLayout, visible, content: &Content| {
        let snapshot = layout.snapshot(rect, visible);
        layout.content_rect(&snapshot, content).unwrap().width()
    };
    layout.hold_drawer_widths(rect, files_only);
    assert!((width(&layout, files_only, &Content::Files) - 288.0).abs() < 0.01);
    // The changes drawer opens: it comes in at its width and the editor gives way.
    layout.hold_drawer_widths(rect, V);
    assert!((width(&layout, V, &Content::Files) - 288.0).abs() < 0.01);
    assert!((width(&layout, V, &Content::Git) - 288.0).abs() < 0.01);
    // And closes again.
    layout.hold_drawer_widths(rect, files_only);
    assert!((width(&layout, files_only, &Content::Files) - 288.0).abs() < 0.01);
    // A resize of the window is what makes the drawers share the shortage.
    layout.hold_drawer_widths(rect, V);
    let resized = Rect::new(0.0, 30.0, 1001.0, 800.0);
    layout.hold_drawer_widths(resized, V);
    let snapshot = layout.snapshot(resized, V);
    let editor = layout.content_rect(&snapshot, &Content::Editor).unwrap();
    assert!((editor.width() - EDITOR_FLOOR).abs() < 0.01);
}

#[test]
fn default_dock_stays_between_full_height_drawers_as_visibility_changes() {
    for width in [1200.0, 500.0] {
        let rect = Rect::new(20.0, 30.0, 20.0 + width, 800.0);
        let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
        layout.attach(10);
        for git in [false, true] {
            for files in [false, true] {
                for terminal in [false, true] {
                    let snapshot = layout.snapshot(
                        rect,
                        Visibility {
                            git,
                            files,
                            terminal,
                        },
                    );
                    let editor = layout.content_rect(&snapshot, &Content::Editor).unwrap();
                    let dock = snapshot.regions.iter().find(|(id, _, _)| *id == 4);
                    if terminal {
                        let dock = dock.unwrap().2;
                        assert_eq!(dock.left, editor.left);
                        assert_eq!(dock.right, editor.right);
                        assert_eq!(dock.top, editor.bottom);
                        assert_eq!(dock.bottom, rect.bottom);
                    } else {
                        assert!(dock.is_none());
                        assert_eq!(editor.bottom, rect.bottom);
                    }
                    for (content, shown) in [(Content::Git, git), (Content::Files, files)] {
                        let drawer = layout.content_rect(&snapshot, &content);
                        assert_eq!(drawer.is_some(), shown);
                        if let Some(drawer) = drawer {
                            assert_eq!(drawer.top, rect.top);
                            assert_eq!(drawer.bottom, rect.bottom);
                            if content == Content::Files {
                                assert_eq!(drawer.right, editor.left);
                            } else {
                                assert_eq!(drawer.left, editor.right);
                            }
                        }
                    }
                    if !files {
                        assert_eq!(editor.left, rect.left);
                    }
                    if !git {
                        assert_eq!(editor.right, rect.right);
                    }
                }
            }
        }
    }
}

#[test]
fn visibility_overview_retains_locations_while_workspace_reflows_and_restores() {
    let (mut layout, rect) = setup();
    assert!(layout.split_beside(11, 1));
    let before = layout.snapshot(rect, V);
    let sizes = layout.sizes.clone();
    let terminal = layout.terminal_region(11).unwrap();
    assert!(layout.set_region_visible(terminal, false));
    assert!(!layout.terminal_visible(11, V));
    assert_eq!(layout.overview(rect), before);
    let hidden = layout.snapshot(rect, V);
    assert!(hidden.regions.iter().all(|(id, _, _)| *id != terminal));
    assert!(
        hidden
            .regions
            .iter()
            .find(|(id, _, _)| *id == 1)
            .unwrap()
            .2
            .width()
            > before
                .regions
                .iter()
                .find(|(id, _, _)| *id == 1)
                .unwrap()
                .2
                .width()
    );
    assert!(layout.set_region_visible(terminal, true));
    assert_eq!(layout.snapshot(rect, V), before);
    assert_eq!(layout.sizes, sizes);
    for (id, _) in layout.leaves() {
        layout.set_region_visible(id, false);
    }
    assert!(layout.snapshot(rect, V).regions.is_empty());
    assert_eq!(layout.overview(rect), before);
    assert!(!layout.set_region_visible(9999, false));
    for (id, _) in layout.leaves() {
        layout.set_region_visible(id, true);
    }
    assert_eq!(layout.snapshot(rect, V), before);
}
fn region(layout: &ApplicationLayout, rect: Rect, id: u64) -> Rect {
    layout
        .snapshot(rect, V)
        .regions
        .into_iter()
        .find(|r| r.0 == id)
        .unwrap()
        .2
}
#[test]
fn maximizing_the_terminal_squeezes_the_editor_and_toggling_restores_the_split() {
    let (mut layout, rect) = setup();
    let terminal = layout.terminal_region(10).unwrap();
    let before = region(&layout, rect, terminal);
    let editor_before = region(&layout, rect, 1);
    let git_before = region(&layout, rect, 2);
    let files_before = region(&layout, rect, 3);
    assert!(!layout.is_maximized(terminal));

    assert!(layout.toggle_maximize(terminal));
    assert!(layout.is_maximized(terminal));
    let maximized = region(&layout, rect, terminal);
    let editor = region(&layout, rect, 1);
    assert!(maximized.height() > before.height());
    // The editor keeps its 120px minimum and the drawers keep their widths.
    assert_eq!(editor.height(), 120.0);
    assert_eq!(editor.left, editor_before.left);
    assert_eq!(editor.right, editor_before.right);
    assert_eq!(maximized.left, editor.left);
    assert_eq!(maximized.right, editor.right);
    assert_eq!(region(&layout, rect, 2), git_before);
    assert_eq!(region(&layout, rect, 3), files_before);
    assert!((maximized.top - editor.bottom).abs() < 0.01);
    assert!((maximized.bottom - rect.bottom).abs() < 0.01);

    assert!(layout.toggle_maximize(terminal));
    assert!(!layout.is_maximized(terminal));
    assert_eq!(region(&layout, rect, terminal), before);
    assert_eq!(region(&layout, rect, 1), editor_before);
}

#[test]
fn splitting_places_a_session_beside_its_region_with_a_draggable_divider() {
    let (mut layout, rect) = setup();
    let terminal = layout.terminal_region(10).unwrap();
    let before = region(&layout, rect, terminal);
    // Session 11 shares the default strip with 10; split it off to the right.
    assert_eq!(layout.terminal_region(11), Some(terminal));
    assert!(layout.split_beside(11, terminal));
    let moved = layout.terminal_region(11).unwrap();
    assert_ne!(moved, terminal);
    assert_eq!(layout.terminal_region(10), Some(terminal));
    let (left, right) = (
        region(&layout, rect, terminal),
        region(&layout, rect, moved),
    );
    assert!((left.width() + right.width() - before.width()).abs() < 1.0);
    assert!((left.width() - right.width()).abs() < 1.0);
    assert!((left.right - right.left).abs() < 1.0);
    // Their shared boundary is a divider the user can drag.
    let divider = layout
        .snapshot(rect, V)
        .dividers
        .into_iter()
        .find(|d| d.axis == Axis::Horizontal && (d.position - left.right).abs() < 2.0)
        .expect("a divider between the two terminals");
    assert!(layout.resize(&divider, divider.position + 100.0, V));
    assert!(region(&layout, rect, terminal).width() > left.width());
}

#[test]
fn a_lone_session_cannot_be_split_from_its_own_region_and_unknown_ones_are_ignored() {
    let mut layout =
        ApplicationLayout::initial(Rect::new(0.0, 30.0, 1200.0, 800.0), 220.0, 220.0, 240.0);
    layout.sync(&[(10, 10)], Some(10));
    let terminal = layout.terminal_region(10).unwrap();
    assert!(!layout.split_beside(10, terminal));
    assert!(!layout.split_beside(99, terminal));
    assert!(!layout.split_beside(10, 999));
}

#[test]
fn dragging_a_divider_ends_the_maximized_state_and_unknown_regions_are_ignored() {
    let (mut layout, rect) = setup();
    let terminal = layout.terminal_region(10).unwrap();
    assert!(!layout.toggle_maximize(999));
    assert!(layout.toggle_maximize(terminal));
    let divider = layout
        .snapshot(rect, V)
        .dividers
        .into_iter()
        .find(|d| d.axis == Axis::Vertical)
        .unwrap();
    // The editor already sits at its minimum, so the divider can only move down.
    assert!(layout.resize(&divider, divider.position + 60.0, V));
    assert!(!layout.is_maximized(terminal));
    // With nothing maximized the next toggle maximizes again.
    assert!(layout.toggle_maximize(terminal));
    assert!(layout.is_maximized(terminal));
}

#[test]
fn outer_moves_beyond_drawers_and_preview_is_pure() {
    for dir in [
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ] {
        let (mut layout, rect) = setup();
        let before = layout.clone();
        let plan = layout
            .plan(10, &Placement::Outer(dir), rect, V, vec![10, 11])
            .unwrap();
        assert_eq!(layout, before);
        let r = region(&plan.layout, rect, plan.destination);
        match dir {
            Direction::Left => assert_eq!(r.left, rect.left),
            Direction::Right => assert_eq!(r.right, rect.right),
            Direction::Up => assert_eq!(r.top, rect.top),
            Direction::Down => assert!((r.bottom - rect.bottom).abs() < 0.01),
        }
        let expected = plan.layout.clone();
        assert!(layout.commit(plan, rect, V, &[10, 11]));
        assert_eq!(layout, expected);
    }
}
#[test]
fn narrow_drawer_split_fits_by_redistributing_surplus() {
    let (layout, rect) = setup();
    let plan = layout
        .plan(
            10,
            &Placement::Side(3, Direction::Right),
            rect,
            V,
            vec![10, 11],
        )
        .unwrap();
    assert!(region(&plan.layout, rect, plan.destination).width() >= 199.99);
    assert!(region(&plan.layout, rect, 3).width() >= 99.99);
    assert!(
        layout
            .plan(
                10,
                &Placement::Outer(Direction::Right),
                Rect::new(0.0, 0.0, 450.0, 300.0),
                V,
                vec![10, 11]
            )
            .is_none()
    );
}
#[test]
fn moving_beside_another_terminal_keeps_both_items_and_stable_ids() {
    let (layout, rect) = setup();
    let plan = layout
        .plan(
            10,
            &Placement::Side(1, Direction::Right),
            rect,
            V,
            vec![10, 11],
        )
        .unwrap();
    let destination = plan.destination;
    let layout = plan.layout;
    assert!(
        layout
            .plan(
                10,
                &Placement::Side(destination, Direction::Down),
                rect,
                V,
                vec![10, 11]
            )
            .is_none()
    );
    let other = layout.terminal_region(11).unwrap();
    let plan = layout
        .plan(
            10,
            &Placement::Side(other, Direction::Right),
            rect,
            V,
            vec![10, 11],
        )
        .unwrap();
    assert_eq!(plan.layout.terminal_region(10), Some(destination));
    assert_eq!(plan.layout.terminal_region(11), Some(other));
    assert_eq!(
        plan.layout.terminal_view(destination),
        Some((vec![10], Some(10)))
    );
    assert_eq!(plan.layout.terminal_view(other), Some((vec![11], Some(11))));
    let first = region(&plan.layout, rect, other);
    let second = region(&plan.layout, rect, destination);
    assert!((first.right - second.left).abs() < 0.01);
    assert!(
        plan.layout
            .content_rect(&plan.layout.snapshot(rect, V), &Content::Editor)
            .unwrap()
            .width()
            >= 199.99
    );
}
#[test]
fn divider_insertion_resize_and_hidden_regions_keep_topology() {
    let (layout, rect) = setup();
    let divider = layout
        .snapshot(rect, V)
        .dividers
        .into_iter()
        .find(|d| d.split == 5)
        .unwrap();
    let plan = layout
        .plan(
            10,
            &Placement::Between {
                split: divider.split,
                before: divider.before,
                after: divider.after,
            },
            rect,
            V,
            vec![10, 11],
        )
        .unwrap();
    let r = region(&plan.layout, rect, plan.destination);
    assert!(r.left >= region(&plan.layout, rect, 3).right - 0.01);
    assert!(r.right <= region(&plan.layout, rect, 1).left + 0.01);
    let mut layout = plan.layout;
    let topology = layout.root.clone();
    let d = layout
        .snapshot(rect, V)
        .dividers
        .into_iter()
        .find(|d| d.axis == Axis::Horizontal)
        .unwrap();
    layout.resize(&d, d.position + 40.0, V);
    assert_eq!(layout.root, topology);
    let v = Visibility {
        git: false,
        files: false,
        terminal: false,
    };
    let snapshot = layout.snapshot(rect, v);
    assert_eq!(snapshot.regions.len(), 2);
    assert!(
        snapshot
            .regions
            .iter()
            .any(|(_, c, _)| matches!(c, Content::Terminal { tabs, .. } if tabs == &[10]))
    );
    assert!(
        !snapshot
            .regions
            .iter()
            .any(|(_, c, _)| matches!(c, Content::Terminal { tabs, .. } if tabs.contains(&11)))
    );
    assert_eq!(layout.root, topology);
}
#[test]
fn detached_sessions_keep_visibility_when_the_default_region_is_hidden() {
    let (mut layout, rect) = setup();
    let plan = layout
        .plan(
            10,
            &Placement::Outer(Direction::Left),
            rect,
            V,
            vec![10, 11],
        )
        .unwrap();
    assert!(layout.commit(plan, rect, V, &[10, 11]));
    let hidden = Visibility {
        terminal: false,
        ..V
    };
    assert!(layout.terminal_visible(10, hidden));
    assert!(!layout.terminal_visible(11, hidden));
    let topology = layout.root.clone();
    let snapshot = layout.snapshot(rect, hidden);
    assert!(
        snapshot
            .regions
            .iter()
            .any(|(_, c, _)| matches!(c, Content::Terminal { tabs, .. } if tabs.contains(&10)))
    );
    assert!(
        !snapshot
            .regions
            .iter()
            .any(|(_, c, _)| matches!(c, Content::Terminal { tabs, .. } if tabs.contains(&11)))
    );
    assert_eq!(layout.root, topology);
}

#[test]
fn moving_the_last_default_session_does_not_move_the_default_ownership() {
    let rect = Rect::new(0.0, 0.0, 1600.0, 900.0);
    let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
    layout.sync(&[(10, 10)], Some(10));
    let source = layout.terminal_region(10).unwrap();
    let plan = layout
        .plan(10, &Placement::Outer(Direction::Left), rect, V, vec![10])
        .unwrap();
    assert!(layout.commit(plan, rect, V, &[10]));
    assert_eq!(layout.terminal_region(10), Some(source));
    assert_eq!(layout.default_terminal_active(), None);
    let hidden = Visibility {
        terminal: false,
        ..V
    };
    assert!(layout.terminal_visible(10, hidden));
    let recreated = layout.attach(11);
    assert_ne!(recreated, source);
    assert_eq!(layout.default_terminal_active(), Some(11));
    assert!(layout.terminal_visible(10, hidden));
    assert!(!layout.terminal_visible(11, hidden));
}

#[test]
fn returning_to_the_default_tab_group_restores_its_visibility_scope() {
    let (mut layout, rect) = setup();
    let plan = layout
        .plan(
            10,
            &Placement::Outer(Direction::Left),
            rect,
            V,
            vec![10, 11],
        )
        .unwrap();
    assert!(layout.commit(plan, rect, V, &[10, 11]));
    let default = layout.terminal_region(11).unwrap();
    let before = layout.clone();
    let plan = layout
        .plan(10, &Placement::Tabs(default), rect, V, vec![10, 11])
        .unwrap();
    assert_eq!(
        layout, before,
        "preview must preserve ownership until release"
    );
    assert!(layout.commit(plan, rect, V, &[10, 11]));
    assert_eq!(
        layout.terminal_view(default),
        Some((vec![11, 10], Some(10)))
    );
    assert_eq!(layout.default_terminal_active(), Some(10));
    let hidden = Visibility {
        terminal: false,
        ..V
    };
    assert!(!layout.terminal_visible(10, hidden));
    assert!(!layout.terminal_visible(11, hidden));
}
#[test]
fn stale_model_viewport_visibility_or_closed_session_cannot_commit() {
    let (mut layout, rect) = setup();
    let plan = layout
        .plan(
            10,
            &Placement::Outer(Direction::Left),
            rect,
            V,
            vec![10, 11],
        )
        .unwrap();
    assert!(!layout.commit(plan.clone(), rect, V, &[11]));
    assert!(!layout.commit(
        plan.clone(),
        Rect::new(0.0, 0.0, 1300.0, 800.0),
        V,
        &[10, 11]
    ));
    assert!(!layout.commit(
        plan.clone(),
        rect,
        Visibility { files: false, ..V },
        &[10, 11]
    ));
    layout.sync(&[(11, 11)], Some(11));
    assert!(!layout.commit(plan, rect, V, &[10, 11]));
}

#[test]
fn resizing_after_window_shrink_keeps_the_other_boundary_fixed() {
    let (mut layout, _) = setup();
    let small = Rect::new(0.0, 0.0, 500.0, 600.0);
    let before = layout.snapshot(small, V);
    let git = region(&layout, small, 2);
    let sash = before
        .dividers
        .iter()
        .find(|d| d.split == 5 && d.before == 0)
        .unwrap();
    assert!(layout.resize(sash, sash.position + 20.0, V));
    assert!((region(&layout, small, 2).left - git.left).abs() < 0.01);
    assert!((region(&layout, small, 3).right - (sash.position + 20.0)).abs() < 0.01);
}

#[test]
fn new_sessions_share_one_tab_strip_independently_of_legacy_groups() {
    let rect = Rect::new(0.0, 0.0, 1600.0, 800.0);
    let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
    layout.sync(&[(1, 1), (2, 1), (3, 3)], Some(1));
    let snapshot = layout.snapshot(rect, V);
    let items = snapshot
        .regions
        .iter()
        .filter(|(_, c, _)| matches!(c, Content::Terminal { .. }))
        .collect::<Vec<_>>();
    assert_eq!(items.len(), 1);
    assert_eq!(layout.terminal_view(4), Some((vec![1, 2, 3], Some(1))));
    layout.sync(&[(1, 1), (2, 1), (3, 3)], Some(3));
    assert_eq!(region(&layout, rect, 4), items[0].2);
    assert_eq!(layout.terminal_view(4), Some((vec![1, 2, 3], Some(3))));
    layout.sync(&[(1, 1), (3, 3)], Some(3));
    assert_eq!(layout.terminal_region(2), None);
    assert_eq!(layout.terminal_region(1), Some(4));
    assert_eq!(layout.terminal_region(3), Some(4));
    assert_eq!(layout.terminal_view(4), Some((vec![1, 3], Some(3))));
}

#[test]
fn new_sessions_stay_in_default_strip_after_selecting_a_moved_terminal() {
    let (mut layout, rect) = setup();
    let plan = layout
        .plan(
            10,
            &Placement::Outer(Direction::Left),
            rect,
            V,
            vec![10, 11],
        )
        .unwrap();
    assert!(layout.commit(plan, rect, V, &[10, 11]));
    let moved = layout.terminal_region(10).unwrap();
    let moved_rect = region(&layout, rect, moved);
    let remaining = layout.terminal_region(11).unwrap();
    // Keyboard creation reconciles while the detached session is active.
    layout.sync(&[(10, 10), (11, 11), (12, 10)], Some(10));
    let new = layout.terminal_region(12).unwrap();
    assert_eq!(region(&layout, rect, moved), moved_rect);
    let dock = region(&layout, rect, remaining);
    let new_rect = region(&layout, rect, new);
    assert_eq!(new, remaining);
    assert_eq!(new_rect, dock);
    assert_eq!(
        layout.terminal_view(remaining),
        Some((vec![11, 12], Some(12)))
    );
}

#[test]
fn new_sessions_recreate_the_default_strip_when_all_previous_items_were_moved() {
    let rect = Rect::new(0.0, 0.0, 1600.0, 900.0);
    let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
    layout.sync(&[(10, 10)], Some(10));
    let moved = layout.terminal_region(10).unwrap();
    let plan = layout
        .plan(10, &Placement::Outer(Direction::Left), rect, V, vec![10])
        .unwrap();
    assert!(layout.commit(plan, rect, V, &[10]));
    let moved_rect = region(&layout, rect, moved);
    let git_rect = region(&layout, rect, 2);
    let files_rect = region(&layout, rect, 3);
    layout.sync(&[(10, 10), (11, 11)], Some(10));
    let new = layout.terminal_region(11).unwrap();
    let new_rect = region(&layout, rect, new);
    assert!((new_rect.bottom - rect.bottom).abs() < 0.01);
    let editor = region(&layout, rect, 1);
    assert_eq!(new_rect.left, editor.left);
    assert_eq!(new_rect.right, editor.right);
    assert_eq!(new_rect.top, editor.bottom);
    assert_eq!(region(&layout, rect, 2), git_rect);
    assert_eq!(region(&layout, rect, 3), files_rect);
    assert_eq!(region(&layout, rect, moved), moved_rect);
    assert_eq!(layout.terminal_region(10), Some(moved));
    layout.sync(&[(10, 10)], Some(10));
    layout.sync(&[(10, 10), (12, 12), (13, 13)], Some(10));
    let first = region(&layout, rect, layout.terminal_region(12).unwrap());
    let second = region(&layout, rect, layout.terminal_region(13).unwrap());
    assert_eq!(first.top, second.top);
    assert_eq!(first.bottom, second.bottom);
    assert_eq!(first, second);
    assert_eq!(first, new_rect);
    assert_eq!(region(&layout, rect, moved), moved_rect);
    assert_eq!(layout.terminal_region(10), Some(moved));
}

#[test]
fn a_single_tab_can_be_detached_beside_its_shared_source() {
    let rect = Rect::new(0.0, 0.0, 1600.0, 800.0);
    let mut layout = ApplicationLayout::initial(rect, 220.0, 220.0, 240.0);
    layout.sync(&[(1, 1), (2, 1)], Some(1));
    let plan = layout
        .plan(
            1,
            &Placement::Side(4, Direction::Right),
            rect,
            V,
            vec![1, 2],
        )
        .unwrap();
    assert_eq!(layout.terminal_view(4), Some((vec![1, 2], Some(1))));
    assert!(layout.commit(plan, rect, V, &[1, 2]));
    let first = region(&layout, rect, layout.terminal_region(1).unwrap());
    let second = region(&layout, rect, layout.terminal_region(2).unwrap());
    assert!((second.right - first.left).abs() < 0.01);
    assert_eq!(layout.terminal_region(2), Some(4));
    assert_ne!(layout.terminal_region(1), Some(4));
    assert_eq!(layout.terminal_view(4), Some((vec![2], Some(2))));
    layout.attach(3);
    assert_eq!(layout.terminal_view(4), Some((vec![2, 3], Some(3))));
    assert_eq!(
        region(&layout, rect, layout.terminal_region(1).unwrap()),
        first
    );
}
