//! Terminal rendering: runs, selections, rules and seams.

use super::*;

#[test]
fn only_runs_that_miss_the_grid_are_drawn_cell_by_cell() {
    use lgui::text::{TextLayoutRequest, layout};
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _text = crate::ui::test_support::install_text_environment(&context);
    let prompt = r"PS D:\Documents\cprojects>";
    let columns = prompt.chars().count() as u16;
    let drifts = |family: &str| {
        let font = fonts::FontSettings {
            family: family.into(),
            ..fonts::FontSettings::TERMINAL
        };
        fonts::set(&fonts::FontSettings::EDITOR, &font);
        let metrics = fonts::terminal();
        let mut request = TextLayoutRequest::single_line(
            prompt,
            UiRect::new(0.0, 0.0, 100_000.0, metrics.line_h),
            metrics.size,
            metrics.weight,
        );
        request.font_families = metrics.families;
        let width = layout(&request).unwrap().width;
        run_drifts_from_grid(width, columns, metrics.char_w)
    };
    assert!(!drifts("Cascadia Mono"));
    assert!(!drifts("Consolas"));
    // Agency FB is a narrow proportional face; skip where it is missing.
    if crate::ui::font_catalog::is_installed("Agency FB") {
        assert!(drifts("Agency FB"));
    }
    fonts::set(&fonts::FontSettings::EDITOR, &fonts::FontSettings::TERMINAL);
}

#[test]
fn runs_split_into_grid_cells_with_wide_characters_spanning_two_columns() {
    let run = |columns, text: &str| TerminalRun {
        start_col: 3,
        columns,
        text: text.to_owned(),
        style: Default::default(),
    };
    assert_eq!(
        run_cells(&run(4, "a e\u{301}b")),
        vec![(0, 1, "a"), (1, 1, " "), (2, 1, "e\u{301}"), (3, 1, "b")]
    );
    assert_eq!(run_cells(&run(2, "中")), vec![(0, 2, "中")]);
    assert_eq!(run_cells(&run(1, "x")), vec![(0, 1, "x")]);
    assert!(run_cells(&run(0, "")).is_empty());
}

#[test]
fn selection_drag_scrolls_only_outside_the_screen_and_speeds_up_with_distance() {
    let content = UiRect::new(10.0, 100.0, 400.0, 300.0);
    let line = terminal_line_h();
    assert_eq!(selection_scroll_rows(content, 100.0), 0);
    assert_eq!(selection_scroll_rows(content, 300.0), 0);
    assert_eq!(selection_scroll_rows(content, 99.0), 1);
    assert_eq!(selection_scroll_rows(content, 301.0), -1);
    assert_eq!(selection_scroll_rows(content, 100.0 - line * 3.0), 3);
    assert_eq!(selection_scroll_rows(content, 300.0 + line * 3.0), -3);
    assert_eq!(selection_scroll_rows(content, -10_000.0), 8);
}

#[test]
fn terminal_backgrounds_and_selections_have_no_row_seams_at_fractional_scales() {
    use crate::features::terminal::TerminalCellStyle;
    use crate::infrastructure::terminal::session::TerminalController;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::UiScale;
    use lgui::prelude::{Color, panel};
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;

    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let _metrics = fonts::override_terminal(fonts::Metrics {
        char_w: 7.2,
        line_h: 19.0,
        ..fonts::terminal()
    });
    for factor in [0.75_f32, 0.8, 1.0, 1.25, 1.5, 2.0] {
        let scale = UiScale::new(factor);
        for fraction in [0.0, 0.25, 0.5, 0.75] {
            for selected in [false, true] {
                let viewport = UiRect::new(0.0, 0.0, 128.0, 128.0);
                let left = (8.0 + fraction) / factor;
                let top = (8.0 + fraction) / factor;
                let content = UiRect::new(
                    left,
                    top,
                    left + 12.0 * terminal_cell_width(),
                    top + 4.0 * terminal_line_h(),
                );
                let background = Color(0x262b36);
                let expected = if selected {
                    theme::c().selection
                } else {
                    background
                };
                let mut snapshot = TerminalController::new().snapshot();
                snapshot.cursor_visible = false;
                snapshot.rows = 4;
                snapshot.cols = 12;
                snapshot.lines = (0..4)
                    .map(|_| {
                        (0..3)
                            .map(|part| TerminalRun {
                                start_col: part * 4,
                                columns: 4,
                                text: String::new(),
                                style: TerminalCellStyle {
                                    background: (!selected).then_some(background.0),
                                    ..Default::default()
                                },
                            })
                            .collect()
                    })
                    .collect();
                snapshot.selection = if selected {
                    (0..4).map(|row| (row, 0, 12)).collect()
                } else {
                    vec![]
                };
                let view: AppView = Arc::new(move |_| {
                    panel(viewport, VisualStyle::filled(theme::c().bg))
                        .child(render_screen(content, &snapshot, false, true))
                });
                let mut session = UiSession::new();
                session.render_view(&view, viewport, scale);
                let physical = scale.physical_rect(viewport);
                let dirty = [physical];
                let mut surface = crate::ui::test_support::TestSurface::new(1024 * 1024);
                for full in [true, false] {
                    let frame =
                        FrameInfo::new(physical, &dirty, scale, FrameReason::SceneChange, full);
                    lgui::assets::backend::with_render_resources(
                        &context,
                        lgui::RenderResources::new(),
                        || surface.draw(&session.tree().scene().project_to_physical(scale), &frame),
                    )
                    .unwrap();
                    for y in scale.physical_value(content.top) + 2
                        ..scale.physical_value(content.bottom) - 2
                    {
                        for x in scale.physical_value(content.left) + 2
                            ..scale.physical_value(content.right) - 2
                        {
                            let offset = (y as usize * physical.width() as usize + x as usize) * 4;
                            assert_eq!(
                                &surface.pixels()[offset..offset + 4],
                                &[
                                    expected.0 as u8,
                                    (expected.0 >> 8) as u8,
                                    (expected.0 >> 16) as u8,
                                    255
                                ],
                                "scale={factor}, fraction={fraction}, selected={selected}, full={full}, pixel=({x},{y})"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn terminal_header_rule_and_underline_are_crisp_at_fractional_scales() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{PhysicalRect, UiScale};
    use lgui::prelude::{Color, panel};
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;

    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    for factor in [0.75_f32, 1.0, 1.25, 1.5, 2.0] {
        let scale = UiScale::new(factor);
        for fraction in [0.0, 0.25, 0.5, 0.75] {
            for width in [400.0, 640.0] {
                let top = (80.0 + fraction) / factor;
                let viewport = UiRect::new(0.0, 0.0, width / factor, top + 180.0);
                let terminal = UiRect::new(0.0, top, viewport.right, viewport.bottom);
                let view: AppView = Arc::new(move |cx| {
                    let state = AppContext::detached(cx.state_with(AppState::new));
                    let tabs = crate::app::terminal_binding::test_store(
                        cx,
                        Some(state.clone()),
                        TerminalTabs::new,
                    );
                    let controller = tabs.get().active().unwrap().controller.clone();
                    let id = cx.use_stable_id();
                    let focus = cx.focus_handle(id.clone());
                    let editor_id = cx.use_stable_id();
                    let editor_focus = cx.focus_handle(editor_id);
                    panel(viewport, VisualStyle::filled(theme::c().bg)).child(render(
                        terminal,
                        state,
                        Seat {
                            editor_focus,
                            terminal_focus: focus,
                            terminal_id: id,
                            terminal_tabs: tabs,
                            application: Arc::new(ApplicationHandle::new(|task| task(), || {})),
                            cursor_blink_visible: true,
                        },
                        controller,
                        viewport.height(),
                    ))
                });
                let mut session = UiSession::new();
                session.render_view(&view, viewport, scale);
                let physical = scale.physical_rect(viewport);
                let bottom = scale.physical_value(top + theme::TABS_H);
                let border_width = scale.physical_length(1.0);
                let dirty = [PhysicalRect::new(0, bottom - 6, physical.right, bottom + 6)];
                let mut surface = crate::ui::test_support::TestSurface::new(4 * 1024 * 1024);
                for full in [true, false] {
                    let frame =
                        FrameInfo::new(physical, &dirty, scale, FrameReason::SceneChange, full);
                    lgui::assets::backend::with_render_resources(
                        &context,
                        lgui::RenderResources::new(),
                        || surface.draw(&session.tree().scene().project_to_physical(scale), &frame),
                    )
                    .unwrap();
                    let check = |x: usize, y: i32, color: Color| {
                        let offset = (y as usize * physical.width() as usize + x) * 4;
                        let expected = [
                            color.0 as u8,
                            (color.0 >> 8) as u8,
                            (color.0 >> 16) as u8,
                            255,
                        ];
                        assert_eq!(
                            &surface.pixels()[offset..offset + 4],
                            &expected,
                            "scale={factor}, fraction={fraction}, width={width}, full={full}, x={x}, y={y}"
                        );
                    };
                    for y in bottom - border_width..bottom {
                        check(physical.width() as usize - 4, y, theme::c().border);
                    }
                }
                // Decorations must not intercept selecting/dragging the tab at its bottom.
                let select = session
                    .tree()
                    .node(&UiId::new("terminal-tab-select-1"))
                    .unwrap()
                    .hit_rect;
                let point = Point::new(
                    select.left + 4.0, // inside the clipped strip, even when it is narrow
                    top + theme::TABS_H - 0.25 / factor,
                );
                let hit = session.tree().hit_test(point).unwrap();
                assert!(hit.id.as_str().starts_with("terminal-tab-select-"));
                let above = Point::new(point.x, point.y - 6.0 / factor);
                assert_eq!(
                    session.tree().cursor_at(point),
                    session.tree().cursor_at(above)
                );
            }
        }
    }
}
#[test]
fn split_tab_rules_render_without_seams_across_themes_and_scales() {
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::UiScale;
    use lgui::prelude::panel;
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;
    let previous = theme::current();
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    for theme_id in theme::ThemeId::all() {
        theme::set(theme_id);
        for factor in [0.75_f32, 1.0, 1.25, 1.5, 2.0] {
            let scale = UiScale::new(factor);
            for fraction in [0.25, 0.75] {
                let viewport = UiRect::new(0.0, 0.0, 400.0, 64.0);
                let left = (16.0 + fraction) / factor;
                let header = UiRect::new(left, 2.0, left + 360.0, 2.0 + theme::TABS_H);
                let view: AppView = Arc::new(move |cx| {
                    let state = AppContext::detached(cx.state_with(|| {
                        let mut app = AppState::new();
                        app.terminal.ui.terminal_focused = true;
                        app
                    }));
                    let tabs =
                        crate::app::terminal_binding::test_store(cx, Some(state.clone()), || {
                            let mut tabs = TerminalTabs::new();
                            let second = tabs.split(1).unwrap();
                            tabs.split(second);
                            tabs
                        });
                    let snapshot = tabs.get();
                    let id = cx.use_stable_id();
                    let focus = cx.focus_handle(id);
                    let editor_id = cx.use_stable_id();
                    let editor_focus = cx.focus_handle(editor_id);
                    panel(viewport, VisualStyle::filled(theme::c().sidebar)).child(
                        render_terminal_tabs(
                            header,
                            &snapshot.tabs(),
                            snapshot.active_id().unwrap(),
                            TabsHost {
                                tabs,
                                state,
                                map: crate::app::layout_map::MapStore::default(),
                                terminal_focus: focus,
                                editor_focus,
                                application: Arc::new(ApplicationHandle::new(|task| task(), || {})),
                            },
                        ),
                    )
                });
                let mut session = UiSession::new();
                session.render_view(&view, viewport, scale);
                let physical = scale.physical_rect(viewport);
                let dirty = [physical];
                let frame = FrameInfo::new(physical, &dirty, scale, FrameReason::SceneChange, true);
                let mut surface = crate::ui::test_support::TestSurface::new(4 * 1024 * 1024);
                lgui::assets::backend::with_render_resources(
                    &context,
                    lgui::RenderResources::new(),
                    || surface.draw(&session.tree().scene().project_to_physical(scale), &frame),
                )
                .unwrap();
                // The line that joins split members is one solid row of pixels: not
                // blended with its neighbours at any scale, and with the strip's own
                // background just above and below it.
                let bgra = |color: lgui::prelude::Color| {
                    [
                        color.0 as u8,
                        (color.0 >> 8) as u8,
                        (color.0 >> 16) as u8,
                        255,
                    ]
                };
                let pixel = |x: i32, y: i32| {
                    let offset = (y as usize * physical.width() as usize + x as usize) * 4;
                    surface.pixels()[offset..offset + 4].to_vec()
                };
                for member in [1, 2] {
                    let link = session
                        .tree()
                        .node(&UiId::owned(format!("terminal-tab-link-{member}")))
                        .unwrap();
                    let x = scale
                        .physical_value((link.layout_rect.left + link.layout_rect.right) / 2.0);
                    let top = scale.physical_value(link.layout_rect.top);
                    let rows = scale.physical_length(1.0).max(1);
                    for row in 0..rows {
                        assert_eq!(
                            pixel(x, top + row),
                            bgra(theme::c().text_faint),
                            "{} line, scale={factor}, fraction={fraction}, member={member}, row={row}",
                            theme_id.id()
                        );
                    }
                    for y in [top - 1, top + rows] {
                        assert_eq!(
                            pixel(x, y),
                            bgra(theme::c().sidebar),
                            "{} beside the line, scale={factor}, fraction={fraction}, member={member}, y={y}",
                            theme_id.id()
                        );
                    }
                }
            }
        }
    }
    theme::set(previous);
}
