use super::*;
use lgui::ApplicationHandle;

#[test]
fn follow_pins_to_the_bottom_and_manual_scroll_is_clamped() {
    // 100 rows of 18px in a 200px view.
    let (at, max) = scroll_extent(100, 200.0, 0.0, true);
    assert_eq!(at, max);
    assert_eq!(max, 100.0 * ROW_H + PAD_Y * 2.0 - 200.0);
    assert_eq!(scroll_extent(100, 200.0, 99_999.0, false).0, max);
    assert_eq!(scroll_extent(100, 200.0, -5.0, false).0, 0.0);
}

#[test]
fn a_short_list_never_scrolls() {
    assert_eq!(scroll_extent(3, 200.0, 40.0, true), (0.0, 0.0));
    assert_eq!(scroll_extent(3, 200.0, 40.0, false), (0.0, 0.0));
}

#[test]
fn the_shown_channel_falls_back_to_the_first() {
    let info = |id: &str| ChannelInfo {
        id: ChannelId::new(id),
        title: id.into(),
        group: output::Group::Extension,
        unread_error: false,
        len: 0,
    };
    let channels = [info("a"), info("b")];
    let mut panel = LogPanel::default();
    assert_eq!(panel.shown(&channels), Some(ChannelId::new("a")));
    panel.channel = Some(ChannelId::new("b"));
    assert_eq!(panel.shown(&channels), Some(ChannelId::new("b")));
    panel.channel = Some(ChannelId::new("gone"));
    assert_eq!(panel.shown(&channels), Some(ChannelId::new("a")));
    assert_eq!(panel.shown(&[]), None);
}

#[test]
fn collapsed_files_hide_their_items() {
    let file = |name: &str| FileProblems {
        path: name.into(),
        items: vec![problems::Problem {
            severity: Severity::Error,
            message: "m".into(),
            source: None,
            code: None,
            line: 1,
            column: 1,
            offset: 0,
            span: None,
        }],
    };
    let groups = [file("a.rs"), file("b.rs")];
    assert_eq!(rows(&groups, &BTreeSet::new()).len(), 4);
    let collapsed = BTreeSet::from([PathBuf::from("a.rs")]);
    assert_eq!(rows(&groups, &collapsed).len(), 3);
}

/// Renders the panel for `tab` in a `width`×`height` dock and returns the
/// node names it produced, so layout or paint panics show up at odd sizes.
fn render_names(tab: PanelTab, width: f32, height: f32, open_find: bool) -> Vec<String> {
    render_session(tab, width, height, open_find, true)
        .tree()
        .nodes()
        .iter()
        .filter_map(|n| n.semantics.as_ref().and_then(|s| s.name.clone()))
        .collect()
}

fn render_session(
    tab: PanelTab,
    width: f32,
    height: f32,
    open_find: bool,
    menu: bool,
) -> lgui::session::UiSession {
    use crate::app::state::AppState;
    use crate::app::terminal_binding::TerminalTabs;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::UiScale;
    use lgui::session::UiSession;

    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let viewport = UiRect::new(0.0, 0.0, width, height + 40.0);
    let dock = UiRect::new(0.0, 40.0, width, height + 40.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.terminal_chrome.show_terminal = true;
            app.terminal.ui.panel_tab = tab;
            app.log_panel.find_open = open_find;
            app.log_panel.menu = menu.then_some(Menu::Channels((20.0, 60.0)));
            app
        }));
        let tabs =
            crate::app::terminal_binding::test_store(cx, Some(state.clone()), TerminalTabs::new);
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id);
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id);
        let overlay = menu_overlay(viewport, &state, width < FULL_TOOLS_W);
        let mut root = lgui::prelude::group(viewport).child(render(
            dock,
            tab,
            state,
            crate::app::terminal_view::DockHost {
                terminal_tabs: tabs,
                editor_focus,
                terminal_focus: focus,
                application: Arc::new(ApplicationHandle::new(|task| task(), || {})),
            },
            None,
            height,
            UiRect::new(0.0, 0.0, width, 40.0),
        ));
        if let Some(overlay) = overlay {
            root = root.child(overlay);
        }
        root
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::new(1.0));
    session
}

#[test]
fn the_dock_switcher_keeps_its_hand_cursor_over_every_panel() {
    for tab in [PanelTab::Output, PanelTab::Problems] {
        let session = render_session(tab, 900.0, 260.0, false, false);
        for id in [
            "bottom-panel-terminal",
            "bottom-panel-commits",
            "bottom-panel-output",
            "bottom-panel-problems",
        ] {
            let rect = session.tree().node(&UiId::new(id)).unwrap().layout_rect;
            let centre = lgui::core::Point::new(
                (rect.left + rect.right) / 2.0,
                (rect.top + rect.bottom) / 2.0,
            );
            assert_eq!(
                session.tree().cursor_at(centre),
                Some(CursorIcon::Pointer),
                "{id} on {tab:?}"
            );
        }
    }
}

#[test]
fn both_panels_render_at_wide_and_narrow_sizes() {
    output::app_log(Level::Error, "render smoke");
    for (width, height) in [
        (900.0, 260.0),
        (520.0, 200.0),
        (300.0, 120.0),
        (900.0, 30.0),
    ] {
        for tab in [PanelTab::Output, PanelTab::Problems] {
            let names = render_names(tab, width, height, false);
            assert!(
                names.iter().any(|n| n == tab.label()),
                "{tab:?} {width}x{height}: {names:?}"
            );
        }
    }
}

#[test]
fn output_header_keeps_every_tool_when_roomy_and_folds_some_when_narrow() {
    let roomy = render_names(PanelTab::Output, 900.0, 260.0, false);
    for tool in [
        "Lowest level shown",
        "Clear this channel",
        "Filter lines",
        "More actions",
    ] {
        assert!(roomy.iter().any(|n| n == tool), "missing {tool}: {roomy:?}");
    }
    let narrow = render_names(PanelTab::Output, 520.0, 260.0, false);
    assert!(narrow.iter().any(|n| n == "Filter lines"));
    assert!(narrow.iter().any(|n| n == "More actions"));
    assert!(!narrow.iter().any(|n| n == "Clear this channel"));
}

#[test]
fn problems_shows_its_three_severities_as_icons_at_the_right_end() {
    for width in [900.0, 400.0] {
        let names = render_names(PanelTab::Problems, width, 260.0, false);
        for severity in ["Errors:", "Warnings:", "Information:"] {
            assert!(
                names.iter().any(|n| n.starts_with(severity)),
                "{severity} at {width}: {names:?}"
            );
        }
        assert!(names.iter().any(|n| n == "Only the active file"));
    }
}

/// Renders the Problems header and returns, for the toggle called `name`, its
/// rectangle and the vertical extent of the pixels its count painted.
fn painted_digits(name: &str) -> (UiRect, (u32, u32), (u32, u32)) {
    use crate::app::state::AppState;
    use crate::app::terminal_binding::TerminalTabs;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{PhysicalRect, UiScale};
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let viewport = UiRect::new(0.0, 0.0, 600.0, 140.0);
    let dock = UiRect::new(0.0, 40.0, 600.0, 140.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.terminal_chrome.show_terminal = true;
            app.terminal.ui.panel_tab = PanelTab::Problems;
            app
        }));
        let tabs =
            crate::app::terminal_binding::test_store(cx, Some(state.clone()), TerminalTabs::new);
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id);
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id);
        lgui::prelude::group(viewport).child(render(
            dock,
            PanelTab::Problems,
            state,
            crate::app::terminal_view::DockHost {
                terminal_tabs: tabs,
                editor_focus,
                terminal_focus: focus,
                application: Arc::new(ApplicationHandle::new(|task| task(), || {})),
            },
            None,
            100.0,
            UiRect::new(0.0, 0.0, 600.0, 40.0),
        ))
    });
    let mut session = UiSession::new();
    let scale = UiScale::ONE;
    session.render_view(&view, viewport, scale);
    let toggle = session
        .tree()
        .nodes()
        .iter()
        .find(|n| n.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name))
        .unwrap_or_else(|| panic!("missing {name}"))
        .layout_rect;
    let physical = scale.physical_rect(viewport);
    let mut surface = crate::ui::test_support::TestSurface::new(4 * 1024 * 1024);
    let dirty = [PhysicalRect::new(0, 0, physical.right, physical.bottom)];
    let frame = FrameInfo::new(physical, &dirty, scale, FrameReason::SceneChange, true);
    lgui::assets::backend::with_render_resources(&context, lgui::RenderResources::new(), || {
        surface.draw(&session.tree().scene().project_to_physical(scale), &frame)
    })
    .unwrap();
    let width = physical.width() as usize;
    let pixel = |x: u32, y: u32| {
        let at = (y as usize * width + x as usize) * 4;
        [
            surface.pixels()[at],
            surface.pixels()[at + 1],
            surface.pixels()[at + 2],
        ]
    };
    // The count sits right of the 16px icon slot that starts 6px in; anything that
    // differs from the header's fill there is the digits.
    let (left, right) = ((toggle.left + 6.0 + 16.0 + 3.0) as u32, toggle.right as u32);
    let fill = pixel(left, toggle.top as u32 + 1);
    let mut rows = Vec::new();
    for y in toggle.top as u32..toggle.bottom as u32 {
        if (left..right).any(|x| pixel(x, y) != fill) {
            rows.push(y);
        }
    }
    let digits = (*rows.first().unwrap_or(&0), *rows.last().unwrap_or(&0));
    let mut columns = Vec::new();
    for x in left..right {
        if (toggle.top as u32..toggle.bottom as u32).any(|y| pixel(x, y) != fill) {
            columns.push(x);
        }
    }
    let ink = (
        *columns.first().unwrap_or(&0),
        *columns.last().unwrap_or(&0),
    );
    (toggle, digits, ink)
}

#[test]
fn the_count_is_painted_on_the_togglers_middle_line() {
    for name in ["Errors: 0", "Warnings: 0", "Information: 0"] {
        let (toggle, (top, bottom), _) = painted_digits(name);
        let middle = (toggle.top + toggle.bottom) / 2.0;
        let painted = (top + bottom + 1) as f32 / 2.0;
        // Fonts differ by platform, so the counts are held to the nearest pixel.
        assert!(
            (painted - middle).abs() <= 1.0,
            "{name}: digits span rows {top}..={bottom}, centre {painted}; toggle {toggle:?}, middle {middle}"
        );
    }
}

#[test]
fn digits_are_placed_by_their_own_height_on_the_middle_line() {
    use lgui::application::ApplicationContext;
    use lgui::text::{self as shaping, TextLayoutRequest};
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let style = theme::mono(theme::c().text, theme::SMALL);
    assert_eq!(
        style.height,
        theme::SMALL,
        "the style's height is the font size"
    );
    let rect = UiRect::new(10.0, 0.0, 60.0, 22.0);
    let moved = digits_centered(rect, "12", style);
    let baseline = shaping::layout(&TextLayoutRequest::for_style("12", moved, &style))
        .and_then(|layout| layout.lines().first().map(|line| line.baseline))
        .expect("the text lays out");
    let expected = 11.0 + theme::SMALL * 0.72 / 2.0 + DIGIT_BASELINE_BIAS;
    assert!(
        (baseline - expected).abs() < 0.01,
        "{baseline} vs {expected}"
    );
    // Only vertical movement: the digits keep their column.
    assert_eq!((moved.left, moved.right), (rect.left, rect.right));
}

#[test]
fn dock_tabs_show_their_names_until_the_width_runs_out() {
    let named = |width: f32| {
        render_session(PanelTab::Output, width, 260.0, false, false)
            .tree()
            .nodes()
            .iter()
            .any(|n| n.text.as_deref() == Some("Problems"))
    };
    // A tab shows its name or its icon, never both: count the icons in the
    // strip of tabs at the left of the header.
    let icons_in_strip = |width: f32| {
        render_session(PanelTab::Output, width, 260.0, false, false)
            .tree()
            .nodes()
            .iter()
            .filter(|n| format!("{:?}", n.kind) == "Icon" && n.layout_rect.right < 200.0)
            .count()
    };
    assert_eq!(icons_in_strip(1400.0), 0, "names alone when they fit");
    assert_eq!(icons_in_strip(700.0), 4, "icons alone when they do not");
    assert!(named(1400.0), "names when there is plenty of room");
    assert!(
        named(1000.0),
        "names while they still leave the session tabs room"
    );
    assert!(!named(700.0), "icons once they would not");
    // Once the names fit, a wider header never takes them away again.
    let fits: Vec<bool> = (300..1400).step_by(10).map(|w| named(w as f32)).collect();
    assert!(fits.windows(2).all(|pair| !pair[0] || pair[1]));
}

#[test]
fn the_filter_box_appears_only_while_open() {
    let closed = render_names(PanelTab::Output, 900.0, 260.0, false);
    assert!(!closed.iter().any(|n| n == "Filter output lines"));
    let open = render_names(PanelTab::Output, 900.0, 260.0, true);
    assert!(open.iter().any(|n| n == "Filter output lines"), "{open:?}");
}

#[test]
fn paths_lose_the_windows_prefix_and_are_relative_to_the_open_folder() {
    let roots = vec![PathBuf::from(r"D:\Documents\cprojects\loog")];
    assert_eq!(
        readable_path(
            &roots,
            std::path::Path::new(r"\\?\D:\Documents\cprojects\loog\src\main.rs")
        ),
        "src/main.rs"
    );
    // A verbatim root matches a plain path too.
    let verbatim = vec![PathBuf::from(r"\\?\D:\Documents\cprojects\loog")];
    assert_eq!(
        readable_path(
            &verbatim,
            std::path::Path::new(r"D:\Documents\cprojects\loog\a.rs")
        ),
        "a.rs"
    );
    // Outside every folder: the whole path, cleaned.
    assert_eq!(
        readable_path(&roots, std::path::Path::new(r"\\?\E:\other\b.rs")),
        "E:/other/b.rs"
    );
    // A sibling folder with the same prefix is not inside the root.
    assert_eq!(
        readable_path(
            &roots,
            std::path::Path::new(r"D:\Documents\cprojects\loog2\c.rs")
        ),
        "D:/Documents/cprojects/loog2/c.rs"
    );
}

/// Renders the Output panel on `channel` in a 600x300 dock below a 40px editor
/// strip, with the window-level hover tracker, and hands back what drives it.
fn scroll_fixture(
    channel: &'static str,
) -> (
    lgui::application::AppView,
    std::sync::Arc<std::sync::Mutex<Option<AppContext>>>,
) {
    use crate::app::state::AppState;
    use crate::app::terminal_binding::TerminalTabs;
    use lgui::application::AppView;
    let exposed = Arc::new(std::sync::Mutex::new(None));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 600.0, 340.0);
    let dock = UiRect::new(0.0, 40.0, 600.0, 340.0);
    let body = UiRect::new(0.0, 40.0 + theme::TABS_H, 600.0, 340.0);
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            app.terminal_chrome.show_terminal = true;
            app.terminal.ui.panel_tab = PanelTab::Output;
            app.log_panel.channel = Some(ChannelId::new(channel));
            app.log_panel.min_level = Some(Level::Trace);
            app
        }));
        *output.lock().unwrap() = Some(state.clone());
        let tabs =
            crate::app::terminal_binding::test_store(cx, Some(state.clone()), TerminalTabs::new);
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id);
        let editor_id = cx.use_stable_id();
        let editor_focus = cx.focus_handle(editor_id);
        let root = lgui::prelude::group(viewport).child(render(
            dock,
            PanelTab::Output,
            state.clone(),
            crate::app::terminal_view::DockHost {
                terminal_tabs: tabs,
                editor_focus,
                terminal_focus: focus,
                application: Arc::new(ApplicationHandle::new(|task| task(), || {})),
            },
            None,
            300.0,
            UiRect::new(0.0, 0.0, 600.0, 40.0),
        ));
        track_hover(root, &state, Some(body))
    });
    (view, exposed)
}

#[test]
fn the_scrollbar_overlays_fades_with_the_pointer_and_drags_beyond_the_list() {
    use lgui::application::ApplicationContext;
    use lgui::core::{InputEvent, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    let long = ChannelId::new("scroll-test-long");
    let short = ChannelId::new("scroll-test-short");
    for n in 0..300 {
        output::hub().append(&long, Level::Info, &format!("line {n}"));
    }
    output::hub().append(&short, Level::Info, "only");

    let (view, exposed) = scroll_fixture("scroll-test-long");
    let viewport = UiRect::new(0.0, 0.0, 600.0, 340.0);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let context = ApplicationContext::empty(Default::default());
    let send = |session: &mut UiSession, input| {
        session.dispatch_input(
            input,
            &context,
            &lgui::window::WindowId::new("log-scrollbar-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
    };
    // The thumb is the filled node 8px wide, inset 2px from the right edge.
    let thumb = |session: &UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                let rect = node.layout_rect;
                node.style.fill.is_some()
                    && (rect.right - 598.0).abs() < 0.01
                    && (rect.width() - 8.0).abs() < 0.01
            })
            .map(|node| node.layout_rect)
    };
    let body_top = 40.0 + theme::TABS_H;

    // Following the newest line puts the thumb at the bottom of a track that
    // lies along the right edge and takes no room from the text.
    let at_bottom = thumb(&session).expect("a long list has a scrollbar");
    assert!(at_bottom.right <= 600.0 && at_bottom.right > 600.0 - 12.0);
    assert!(at_bottom.bottom > 330.0, "{at_bottom:?}");
    assert!(!state.get().log_panel.hovered);

    // The scrollbar is only drawn while the pointer is over the list or holds the thumb.
    let alpha = |session: &UiSession| {
        session
            .tree()
            .nodes()
            .iter()
            .find(|node| node.layout_rect == thumb(session).unwrap())
            .map(|node| node.style.fill_alpha)
    };
    assert_eq!(
        alpha(&session),
        Some(0),
        "hidden until the pointer is over the list"
    );
    let inside = PointerData::mouse(Point::new(300.0, body_top + 40.0));
    send(&mut session, InputEvent::PointerMove(inside));
    assert!(state.get().log_panel.hovered);
    assert!(
        alpha(&session).is_some_and(|alpha| alpha > 0),
        "shown over the list"
    );
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(Point::new(300.0, 10.0))),
    );
    assert!(!state.get().log_panel.hovered, "leaving the list fades it");
    assert_eq!(alpha(&session), Some(0), "and hides it again");

    // Taking hold of the thumb and dragging above the list scrolls to the top
    // and stops following; the drag survives the pointer leaving the list.
    let grab = PointerData::mouse(Point::new(
        (at_bottom.left + at_bottom.right) * 0.5,
        at_bottom.top + 4.0,
    ));
    // The pointer is over the list before it presses, as with a real mouse.
    send(&mut session, InputEvent::PointerMove(grab));
    assert!(
        state.get().log_panel.hovered,
        "pointer over the thumb at {grab:?}"
    );
    assert!(alpha(&session).is_some_and(|a| a > 0), "thumb shown");
    send(
        &mut session,
        InputEvent::PointerDown {
            pointer: grab,
            button: PointerButton::Left,
        },
    );
    assert!(state.get().log_panel.scrollbar_drag.is_some());
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(Point::new(300.0, 0.0))),
    );
    let panel = state.get().log_panel;
    assert_eq!(panel.scroll, 0.0);
    assert!(!panel.follow);
    assert!(thumb(&session).unwrap().top < at_bottom.top);
    send(
        &mut session,
        InputEvent::PointerUp {
            pointer: grab,
            button: PointerButton::Left,
        },
    );
    assert!(state.get().log_panel.scrollbar_drag.is_none());

    // Pressing the empty track jumps there, thumb under the pointer, and
    // reaching the bottom follows the newest line again.
    let press = PointerData::mouse(Point::new(599.0, 335.0));
    send(
        &mut session,
        InputEvent::PointerDown {
            pointer: press,
            button: PointerButton::Left,
        },
    );
    assert!(state.get().log_panel.follow);
    send(
        &mut session,
        InputEvent::PointerUp {
            pointer: press,
            button: PointerButton::Left,
        },
    );

    // A list that fits has no scrollbar.
    state.update(|app| app.log_panel.channel = Some(short.clone()));
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(thumb(&session).is_none());
}

#[test]
fn a_process_channel_opens_at_everything_until_the_person_chooses() {
    let info = |id: &str, group| ChannelInfo {
        id: ChannelId::new(id),
        title: id.into(),
        group,
        unread_error: false,
        len: 0,
    };
    let channels = [
        info("ext", output::Group::Extension),
        info("proc", output::Group::Process),
    ];
    let mut panel = LogPanel::default();
    assert_eq!(
        panel.level(&channels, Some(&ChannelId::new("ext"))),
        Level::Info
    );
    assert_eq!(
        panel.level(&channels, Some(&ChannelId::new("proc"))),
        Level::Trace
    );
    assert_eq!(panel.level(&channels, None), Level::Info);
    panel.min_level = Some(Level::Warn);
    assert_eq!(
        panel.level(&channels, Some(&ChannelId::new("proc"))),
        Level::Warn
    );
}

#[test]
fn the_find_text_only_filters_while_the_box_is_open() {
    let mut panel = LogPanel::default();
    panel.find.set_text("boom");
    assert_eq!(panel.needle(), "");
    panel.find_open = true;
    assert_eq!(panel.needle(), "boom");
}

#[test]
fn a_right_press_on_a_problem_opens_its_menu_like_the_left_press_acts_on_it() {
    use crate::app::state::AppState;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{InputEvent, Point, PointerData, UiScale};
    use lgui::session::UiSession;
    let exposed = Arc::new(std::sync::Mutex::new(None::<AppContext>));
    let output = exposed.clone();
    let viewport = UiRect::new(0.0, 0.0, 600.0, 200.0);
    let groups = vec![FileProblems {
        path: PathBuf::from("a.rs"),
        items: vec![problems::Problem {
            severity: Severity::Error,
            message: "first\nsecond".into(),
            source: None,
            code: None,
            line: 3,
            column: 7,
            offset: 0,
            span: None,
        }],
    }];
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(AppState::new));
        *output.lock().unwrap() = Some(state.clone());
        let id = cx.use_stable_id();
        let focus = cx.focus_handle(id);
        let panel_state = state.get().log_panel;
        lgui::prelude::group(viewport).child(problems_body(
            viewport,
            viewport,
            &state,
            &focus,
            &panel_state,
            &groups,
        ))
    });
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let state = exposed.lock().unwrap().clone().unwrap();
    let context = ApplicationContext::empty(Default::default());
    // Row 0 is the file heading and row 1 the problem.
    let at = Point::new(100.0, PAD_Y + ROW_H * 1.5);
    let events = session.handle_input(InputEvent::PointerMove(PointerData::mouse(at)));
    session.dispatch_output(
        events,
        &context,
        &lgui::window::WindowId::new("problems-menu"),
    );
    session.render_view(&view, viewport, UiScale::ONE);
    let events = session.handle_input(InputEvent::PointerDown {
        pointer: PointerData::mouse(at),
        button: PointerButton::Right,
    });
    session.dispatch_output(
        events,
        &context,
        &lgui::window::WindowId::new("problems-menu"),
    );
    let panel = state.get().log_panel;
    assert_eq!(panel.menu, Some(Menu::Problem((at.x, at.y))));
    let copy = panel.problem_menu.expect("the menu knows its problem");
    assert_eq!(copy.message, "first\nsecond");
    assert_eq!(copy.located, "a.rs:3:7: first\nsecond");
}
