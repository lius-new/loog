//! Tab selection, activity, widths and scrolling.

use super::*;

#[test]
fn ordinary_and_split_tab_selection_stays_visible_across_themes() {
    use lgui::core::UiScale;
    struct RestoreTheme(theme::ThemeId);
    impl Drop for RestoreTheme {
        fn drop(&mut self) {
            theme::set(self.0);
        }
    }
    fn luminance(color: lgui::prelude::Color) -> f64 {
        let channel = |shift: u32| {
            let value = f64::from((color.0 >> shift) & 255_u32) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }
    let _restore = RestoreTheme(theme::current());
    let (mut session, view, state, tabs, viewport) = strip_harness(1400.0, 3);
    let mut sibling = None;
    tabs.update(|tabs| sibling = tabs.split(1));
    let sibling = sibling.unwrap();
    let contrast = |a: lgui::prelude::Color, b: lgui::prelude::Color| {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    for id in theme::ThemeId::all() {
        theme::set(id);
        let palette = theme::c();
        // The selected tab's block is the strong fill and the others' the faint
        // one, in every theme and whether or not the terminal has focus.
        for focused in [true, false] {
            state.update(|app| app.terminal.ui.terminal_focused = focused);
            for (selected, others) in [(3, vec![1, sibling, 2]), (sibling, vec![1, 3, 2])] {
                tabs.update(|tabs| tabs.select(selected));
                session.render_view(&view, viewport, UiScale::ONE);
                let block = |tab: u64| {
                    session
                        .tree()
                        .node(&UiId::owned(format!("terminal-tab-background-{tab}")))
                        .map(|node| node.style.fill)
                };
                assert_eq!(
                    block(selected),
                    Some(Some(palette.active_tab)),
                    "{} selected tab {selected}, focused {focused}",
                    id.id()
                );
                for other in others {
                    assert_eq!(
                        block(other),
                        Some(Some(palette.active_line)),
                        "{} unselected tab {other} has the faint block",
                        id.id()
                    );
                }
                assert!(
                    session
                        .tree()
                        .node(&UiId::new("terminal-tab-group-1"))
                        .is_none(),
                    "no background joins a split group"
                );
            }
        }
        assert!(
            contrast(palette.active_tab, palette.sidebar) >= 1.1,
            "{} the selected block is indistinguishable from the strip",
            id.id()
        );
        let link = session
            .tree()
            .node(&UiId::new("terminal-tab-link-1"))
            .expect("split members are joined by a line")
            .style
            .fill
            .unwrap();
        assert!(
            contrast(link, palette.sidebar) >= 1.5,
            "{} the split line blends into the strip",
            id.id()
        );
    }
}

#[test]
fn command_activity_controls_the_spinner_independently_of_process_names() {
    use lgui::core::UiScale;
    let (mut session, view, _state, tabs, viewport) = strip_harness(1400.0, 1);
    let controller = tabs.get().active().unwrap().controller.test_controller();
    tabs.update(|tabs| tabs.update_programs(&[(1, Some("persistent-wrapper".into()))]));
    session.render_view(&view, viewport, UiScale::ONE);
    let spinner = UiId::new("terminal-spin-1-track");
    assert!(session.tree().node(&spinner).is_none());
    controller.test_receive_output(b"\x1b]133;C\x07");
    assert_eq!(
        controller.command_activity(),
        crate::features::terminal::activity::CommandActivity::Running
    );
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(session.tree().node(&spinner).is_some());
    controller.test_receive_output(b"\x1b]133;D;0\x07\x1b]133;A\x07");
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(session.tree().node(&spinner).is_none());
}

#[test]
fn tab_widths_follow_the_name_and_never_selection_hover_or_programs() {
    use lgui::core::{InputEvent, PointerData, UiScale};
    use std::time::Duration;
    let (mut session, view, state, tabs, viewport) = strip_harness(1400.0, 4);
    let ids = [1_u64, 2, 3, 4];
    let baseline = tab_rects(&session, &ids);
    // Tabs follow one another in order, a gap apart at least. How wide each
    // one is depends on the platform's font, so only the floor is fixed.
    assert!(
        baseline
            .windows(2)
            .all(|w| w[1].left - w[0].left >= 100.0 + TAB_STRIP_GAP - 0.01)
    );
    let render = |session: &mut lgui::session::UiSession| {
        session.render_view(&view, viewport, UiScale::ONE);
    };

    // Selecting another tab moves nothing.
    tabs.update(|tabs| tabs.select(3));
    render(&mut session);
    assert_eq!(tab_rects(&session, &ids), baseline);
    // Neither does a program starting or exiting in one of them.
    tabs.update(|tabs| tabs.update_programs(&[(2, Some("cargo watch -x run".into()))]));
    render(&mut session);
    assert_eq!(tab_rects(&session, &ids), baseline);
    // A longer name does widen its own tab, up to the maximum, and only that.
    let long = "a long session name that cannot fit in its tab";
    tabs.update(|tabs| tabs.set_title(3, Some(long)));
    render(&mut session);
    let named = tab_rects(&session, &ids);
    assert!(named[2].width() > baseline[2].width());
    assert_eq!(named[0], baseline[0]);
    assert_eq!(named[1], baseline[1]);

    // The long name is cut in the tab for the active and inactive alike, and is
    // shown in full only while the pointer rests on the tab.
    let full = tabs.get().tabs()[2].label();
    let nodes_with_full = |session: &lgui::session::UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .filter(|n| n.text.as_deref() == Some(full.as_str()))
            .count()
    };
    assert_eq!(nodes_with_full(&session), 0);
    let target = named[2];
    let over = Point::new(
        (target.left + target.right) / 2.0,
        (target.top + target.bottom) / 2.0,
    );
    session.handle_input(InputEvent::PointerMove(PointerData::mouse(over)));
    render(&mut session);
    assert_eq!(nodes_with_full(&session), 0);
    std::thread::sleep(Duration::from_millis(510));
    assert!(session.advance(510.0).animation_changed);
    render(&mut session);
    assert_eq!(nodes_with_full(&session), 1);
    assert!(
        session
            .tree()
            .node(&UiId::new("terminal-tab-tip-3"))
            .is_some()
    );
    // Hovering moved nothing either.
    assert_eq!(tab_rects(&session, &ids), named);
    let neighbor = named[1];
    session.handle_input(InputEvent::PointerMove(PointerData::mouse(Point::new(
        (neighbor.left + neighbor.right) / 2.0,
        over.y,
    ))));
    render(&mut session);
    assert_eq!(nodes_with_full(&session), 0);
    assert!(
        session
            .tree()
            .node(&UiId::new("terminal-tab-tip-2"))
            .is_none()
    );
    session.handle_input(InputEvent::PointerMove(PointerData::mouse(Point::new(
        600.0, 150.0,
    ))));
    render(&mut session);
    assert!(!session.advance(510.0).animation_changed);
    let _ = state;
}

#[test]
fn tabs_scroll_with_a_list_of_every_terminal_when_they_cannot_shrink_further() {
    use crate::ui::terminal::state::TerminalTabMenuKind;
    use lgui::application::ApplicationContext;
    use lgui::core::{InputEvent, PointerData, UiScale};
    let context = ApplicationContext::empty(Default::default());
    // Four short names fit at the minimum width: no scrolling and no list.
    let (session, _, _, _, _) = strip_harness(1400.0, 4);
    let rects = tab_rects(&session, &[1, 2, 3, 4]);
    assert!(
        rects
            .windows(2)
            .all(|w| w[1].left - w[0].left >= 100.0 + TAB_STRIP_GAP - 0.01)
    );
    assert!(
        named_try(&session, "All terminals").is_none(),
        "no list while everything fits"
    );

    // Twelve tabs cannot squeeze to the floor: the strip scrolls at 100px each,
    // a gap apart, and shows a list.
    let (mut session, view, state, tabs, viewport) = strip_harness(1200.0, 12);
    let rects = tab_rects(&session, &[1, 2, 3, 4, 5, 6]);
    assert!(
        rects
            .windows(2)
            .all(|w| (w[1].left - w[0].left - (100.0 + TAB_STRIP_GAP)).abs() < 0.01)
    );
    let list = named_point(&session, "All terminals");
    let click = |session: &mut lgui::session::UiSession, point: Point| {
        for event in [
            InputEvent::PointerDown {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
            InputEvent::PointerUp {
                pointer: PointerData::mouse(point),
                button: PointerButton::Left,
            },
        ] {
            let events = session.handle_input(event);
            session.dispatch_output(
                events,
                &context,
                &lgui::window::WindowId::new("terminal-list-test"),
            );
            session.render_view(&view, viewport, UiScale::ONE);
        }
    };
    click(&mut session, list);
    let menu = state.get().terminal.ui.terminal_tab_context_menu.unwrap();
    assert_eq!(menu.kind, TerminalTabMenuKind::Sessions);
    // Picking a terminal from the list selects it and closes the list.
    let last = tabs.get().tabs().last().unwrap().id;
    let row = session
        .tree()
        .node(&UiId::owned(format!("terminal-session-row-{last}")))
        .expect("a row for every terminal")
        .hit_rect;
    click(
        &mut session,
        Point::new((row.left + row.right) / 2.0, (row.top + row.bottom) / 2.0),
    );
    assert_eq!(tabs.get().active_id(), Some(last));
    assert!(state.get().terminal.ui.terminal_tab_context_menu.is_none());
    // The reveal runs as an effect after that frame, so the next frame shows it.
    session.runtime().run_effects();
    session.render_view(&view, viewport, lgui::core::UiScale::ONE);
    // Selecting it scrolled the strip so the tab is in view.
    let strip_right = list.x - 4.0;
    let shown = tab_rects(&session, &[last])[0];
    assert!(
        shown.left >= 0.0 && shown.left < strip_right,
        "{shown:?} vs {strip_right}"
    );
}
