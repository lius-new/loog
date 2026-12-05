use super::*;

#[test]
fn layout_cache_reuses_geometry_across_scroll_and_resize_with_correct_hit_testing() {
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    clear_layout_cache();
    let text = "ab\t中e\u{301}😀";
    let a = layout_line_at_column(text, 30.0, 40.0, 800.0, 0).unwrap();
    let b = layout_line_at_column(text, -200.0, 180.0, 420.0, 4).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a.layout, &b.layout));
    for index in [0, 1, 2, 3, 4, 6, 7] {
        let x = caret_x(Some(&a), index).unwrap();
        let shifted = caret_x(Some(&b), index).unwrap();
        assert!((shifted - x + 230.0).abs() < 0.01);
        assert_eq!(hit_column(&a, x + 0.01, 45.0), index);
        assert_eq!(hit_column(&b, shifted + 0.01, 185.0), index);
    }
    let different_tabs = layout_line_at_column(text, 30.0, 40.0, 800.0, 1).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&a.layout, &different_tabs.layout));
    assert_eq!(layout_cache_stats().0, 1);
}

#[test]
fn font_weight_changes_refresh_layout_and_keep_carets_and_hits_aligned() {
    use lgui::text::{TextLayoutRequest, layout};
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _text = crate::ui::test_support::install_text_environment(&context);
    clear_layout_cache();
    let source = "ab\t中e\u{301}😀";
    let mut layouts = Vec::new();
    for weight in [400, 700, 900, 400] {
        let font = fonts::FontSettings {
            weight,
            ..fonts::FontSettings::EDITOR
        };
        fonts::set(&font, &fonts::FontSettings::TERMINAL);
        let metrics = fonts::editor();
        assert_eq!(metrics.style(theme::c().text).weight, i32::from(weight));
        assert_eq!(
            metrics.bold(theme::c().text).weight,
            i32::from(weight.max(700))
        );
        assert_eq!(fonts::terminal().style(theme::c().text).weight, 400);
        let bounds = UiRect::new(0.0, 0.0, 16_777_216.0, metrics.line_h);
        let mut digits = TextLayoutRequest::single_line(
            "0000000000000000",
            bounds,
            metrics.size,
            i32::from(weight),
        );
        digits.font_families = metrics.families;
        assert!((metrics.char_w - layout(&digits).unwrap().width / 16.0).abs() < 0.01);
        let (display, _, _) = expand_tabs(source, 0);
        let mut request =
            TextLayoutRequest::single_line(&display, bounds, metrics.size, i32::from(weight));
        request.font_families = metrics.families;
        let expected = layout(&request).unwrap();
        let measured = layout_line(source, 30.0, 40.0, 800.0).unwrap();
        assert!((measured.width - expected.width).abs() < 0.01);
        for index in [0, 1, 2, 3, 4, 6, 7] {
            let x = caret_x(Some(&measured), index).unwrap();
            assert_eq!(hit_column(&measured, x + 0.01, 45.0), index);
        }
        layouts.push(measured.layout);
    }
    assert!(!std::sync::Arc::ptr_eq(&layouts[0], &layouts[1]));
    assert!(!std::sync::Arc::ptr_eq(&layouts[1], &layouts[2]));
    assert!(std::sync::Arc::ptr_eq(&layouts[0], &layouts[3]));
    fonts::set(&fonts::FontSettings::EDITOR, &fonts::FontSettings::TERMINAL);
}

#[test]
fn layout_cache_evicts_individual_cold_entries_without_clearing_hot_geometry() {
    let context = lgui::application::ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    clear_layout_cache();
    let hot = layout_line("hot retained line", 0.0, 0.0, 800.0).unwrap();
    for i in 0..2100 {
        let text = format!("{i}:{}", "cold entry ".repeat(10));
        layout_line(&text, 0.0, 0.0, 800.0).unwrap();
        let reused = layout_line("hot retained line", 0.0, 0.0, 800.0).unwrap();
        assert!(std::sync::Arc::ptr_eq(&hot.layout, &reused.layout));
    }
    let (_, _, evictions, bytes, len) = layout_cache_stats();
    assert!(evictions > 0);
    assert!(bytes <= 8 * 1024 * 1024);
    assert!(len <= 2048);
}

#[test]
fn multi_megabyte_single_line_windows_and_clicks_are_bounded() {
    let buffer = TextBuffer::new("a".repeat(8 * 1024 * 1024));
    let rect = UiRect::new(0.0, 0.0, 800.0, 400.0);
    let left = 80.0;
    let metrics = scroll_metrics(rect, left, &buffer);
    let char_w = fonts::editor().char_w;
    for column in [0, 1000, 1_000_000, 8 * 1024 * 1024 - 100] {
        let sx = column as f32 * char_w;
        let window = line_window(&buffer, 0, sx, 720.0);
        assert!(
            window.len() < 256,
            "only viewport text is submitted for shaping"
        );
        assert!(window.contains(&column));
        let offset = cursor_offset_from_point(
            &buffer,
            rect,
            left,
            metrics,
            sx,
            0.0,
            left + char_w * 4.0,
            10.0,
        );
        assert_eq!(offset, column + 4);
    }
    assert_eq!(
        buffer.len(),
        8 * 1024 * 1024,
        "windowing must preserve all file contents"
    );
}

#[test]
fn long_unicode_windows_remain_on_grapheme_boundaries_near_the_end() {
    let buffer = TextBuffer::new("中e\u{301}👩‍💻\t😀".repeat(100_000));
    let columns = buffer.line_display_width(0);
    for column in [0, columns / 2, columns - 20] {
        let window = line_window(&buffer, 0, column as f32 * fonts::editor().char_w, 700.0);
        assert!(window.len() < 4096);
        assert!(buffer.is_grapheme_boundary(window.start));
        assert!(buffer.is_grapheme_boundary(window.end));
    }
}

#[test]
fn viewport_windows_bound_medium_and_long_lines_without_a_byte_threshold() {
    let width = 720.0;
    let char_w = fonts::editor().char_w;
    for len in [512, 3245, 4095, 4096, 4097, 100_000] {
        let buffer = TextBuffer::new("x".repeat(len));
        for column in [0, len / 2, len - 30] {
            let scroll = column as f32 * char_w;
            let range = line_window(&buffer, 0, scroll, width);
            assert!(range.len() <= (width / char_w).ceil() as usize + 192);
            assert!(range.contains(&column));
        }
        assert_eq!(buffer.len(), len);
    }
}

#[test]
fn real_layout_keeps_scrolled_carets_hits_ime_and_selection_in_agreement() {
    use lgui::{
        application::{AppView, ApplicationContext},
        core::UiScale,
        session::UiSession,
    };
    use std::sync::Arc;
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    fonts::set(&fonts::FontSettings::EDITOR, &fonts::FontSettings::TERMINAL);
    for source in [
        "const item={value:123};function get(a){return a.value;}".repeat(65),
        "中e\u{301}👩‍💻\tabc123 ".repeat(180),
    ] {
        let mut app = document(&source);
        let document = app.workspace.active_document().unwrap();
        if source.starts_with("const ") {
            app.workspace
                .documents
                .get_mut(&document)
                .unwrap()
                .meta
                .lang = crate::domain::language::builtin("javascript");
        }
        let asynchronous = app.workspace.documents[&document]
            .meta
            .lang
            .grammar()
            .is_some();
        app.editor.focused = true;
        let rect = UiRect::new(0.0, 0.0, 800.0, 400.0);
        let left = fonts::editor().gutter_w() + theme::CODE_PAD;
        let char_w = fonts::editor().char_w;
        let buffer = app.workspace.active_editor().unwrap();
        let start = buffer.offset_at_display_column(0, 1000);
        let end = buffer.offset_at_display_column(0, 1020);
        app.workspace
            .active_editor_mut()
            .unwrap()
            .select_range(start..end);
        app.workspace.set_active_scroll(970.0 * char_w, 0.0);
        let initial = Arc::new(Mutex::new(Some(app)));
        let exposed = Arc::new(Mutex::new(None));
        let output = exposed.clone();
        let runtime = Arc::new(crate::app::runtime::AppRuntime::default());
        let view_runtime = runtime.clone();
        let tasks = crate::app::test_support::UiTasks::default();
        let application = tasks.application();
        let view: AppView = Arc::new(move |cx| {
            let state =
                AppContext::detached(cx.state_with(|| initial.lock().unwrap().take().unwrap()))
                    .with_runtime(&view_runtime);
            if view_runtime.markdown().is_none() {
                view_runtime.install_markdown(crate::app::markdown_service::MarkdownService::new(
                    state.clone(),
                    application.clone(),
                    Arc::new(TestClipboard::default()),
                ));
            }
            if view_runtime.highlighter().is_none() {
                view_runtime.install_highlighter(crate::app::syntax::Highlighter::new(
                    state.clone(),
                    application.clone(),
                ));
            }
            let git = cx.state_with(GitStoreSnapshot::default);
            *output.lock().unwrap() = Some(state.clone());
            let id = UiId::new("bounded-editor-test");
            let focus = cx.focus_handle(id.clone());
            render(PaneId::new(1), rect, state, git, id, focus)
        });
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        let state: AppContext = exposed.lock().unwrap().clone().unwrap();
        let before_ime = session
            .tree()
            .node(&UiId::new("bounded-editor-test"))
            .unwrap()
            .ime_cursor_rect;
        let before_selection = session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.style == lgui::prelude::VisualStyle::filled(theme::c().accent).alpha(55)
            })
            .unwrap()
            .layout_rect;
        if asynchronous {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while tasks.pending_ids().is_empty() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            tasks.run_all();
            assert!(state.get().editor.syntax_revision > 0);
        } else {
            assert!(tasks.pending_ids().is_empty());
            assert_eq!(state.get().editor.syntax_revision, 0);
        }
        session.render_view(&view, rect, UiScale::ONE);
        assert_eq!(
            session
                .tree()
                .node(&UiId::new("bounded-editor-test"))
                .unwrap()
                .ime_cursor_rect,
            before_ime
        );
        assert_eq!(
            session
                .tree()
                .nodes()
                .iter()
                .find(|node| node.style
                    == lgui::prelude::VisualStyle::filled(theme::c().accent).alpha(55))
                .unwrap()
                .layout_rect,
            before_selection
        );
        let app = state.get();
        let buffer = app.workspace.active_editor().unwrap();
        let sx = app.workspace.active_scroll().0;
        let metrics = scroll_metrics(rect, left, &buffer);
        let range = line_window(&buffer, 0, sx, metrics.viewport_w);
        let initial_column = buffer.display_column(range.start);
        let origin = left + initial_column as f32 * char_w;
        let layout = layout_line_at_column(
            &buffer.text()[range.clone()],
            origin,
            0.0,
            left + metrics.content_w,
            initial_column,
        )
        .unwrap();
        for offset in [start, end] {
            let chars = buffer.text()[range.start..offset].chars().count();
            let x = caret_x(Some(&layout), chars).unwrap();
            let hit = cursor_offset_from_point(
                &buffer,
                rect,
                left,
                metrics,
                sx,
                0.0,
                x - sx + 0.05,
                fonts::editor().line_h / 2.0,
            );
            assert_eq!(hit, offset);
        }
        let cursor = buffer.cursor();
        let x = caret_x(
            Some(&layout),
            buffer.text()[range.start..cursor].chars().count(),
        )
        .unwrap();
        let ime = session
            .tree()
            .node(&UiId::new("bounded-editor-test"))
            .unwrap()
            .ime_cursor_rect
            .unwrap();
        assert!((ime.left - (x - sx)).abs() < 0.01);
        let selection = session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.style == lgui::prelude::VisualStyle::filled(theme::c().accent).alpha(55)
            })
            .unwrap();
        let expected_left = caret_x(
            Some(&layout),
            buffer.text()[range.start..start].chars().count(),
        )
        .unwrap();
        let expected_right = caret_x(
            Some(&layout),
            buffer.text()[range.start..end].chars().count(),
        )
        .unwrap();
        assert!((selection.layout_rect.width() - (expected_right - expected_left)).abs() < 0.01);
        assert_eq!(buffer.selected_text(), Some(&source[start..end]));
        drop(app);
        state.update(|app| {
            let mut editor = app.workspace.active_editor_mut().unwrap();
            let end = editor.len();
            editor.select_range(0..end);
        });
        session.render_view(&view, rect, UiScale::ONE);
        let selection = session
            .tree()
            .nodes()
            .iter()
            .find(|node| {
                node.style == lgui::prelude::VisualStyle::filled(theme::c().accent).alpha(55)
            })
            .unwrap();
        assert!(
            selection.layout_rect.width() >= metrics.viewport_w,
            "a selection spanning both crop edges must cover the entire visible row"
        );
        assert_eq!(
            state
                .get()
                .workspace
                .active_editor()
                .unwrap()
                .selected_text(),
            Some(source.as_str())
        );
    }
}

#[test]
#[ignore = "manual large-file rendering performance baseline"]
fn large_file_interaction_baseline() {
    use lgui::{application::AppView, core::UiScale, session::UiSession};
    use std::sync::Arc;
    let rect = UiRect::new(0.0, 0.0, 1000.0, 600.0);
    for (name, contents) in [
        ("8 MiB single line", "a".repeat(8 * 1024 * 1024)),
        ("Unicode single line", "中文e\u{301}😀\t".repeat(500_000)),
        (
            "many short lines",
            "{\"record\": \"中文\", \"value\": 12345}\n".repeat(500_000),
        ),
    ] {
        let prepare = std::time::Instant::now();
        let mut app = document(&contents);
        app.editor.focused = true;
        let prepare = prepare.elapsed();
        let exposed = Arc::new(Mutex::new(None));
        let output = exposed.clone();
        let initial = Arc::new(Mutex::new(Some(app)));
        let view: AppView = Arc::new(move |cx| {
            let state =
                AppContext::detached(cx.state_with(|| initial.lock().unwrap().take().unwrap()));
            let git = cx.state(GitStoreSnapshot::default());
            *output.lock().unwrap() = Some(state.clone());
            let id = UiId::new("large-file-benchmark");
            let focus = cx.focus_handle(id.clone());
            render(PaneId::new(1), rect, state, git, id, focus)
        });
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        let state: AppContext = exposed.lock().unwrap().clone().unwrap();
        let start = std::time::Instant::now();
        for i in 0..100 {
            state.update(|app| {
                let buffer = app.workspace.active_editor().unwrap();
                let left = rect.left + fonts::editor().gutter_w() + theme::CODE_PAD;
                let metrics = scroll_metrics(rect, left, &buffer);
                let sx = metrics.max_x * (i as f32 / 100.0);
                let offset = cursor_offset_from_point(
                    &buffer,
                    rect,
                    left,
                    metrics,
                    sx,
                    0.0,
                    left + 20.0,
                    10.0,
                );
                app.workspace
                    .active_editor_mut()
                    .unwrap()
                    .set_cursor(offset);
                app.workspace.set_active_scroll(sx, 0.0);
            });
            session.render_view(&view, rect, UiScale::ONE);
        }
        eprintln!(
            "{name}: {:.2} MiB, prepare {:?}, 100 viewport renders and clicks {:?}",
            contents.len() as f64 / (1024.0 * 1024.0),
            prepare,
            start.elapsed()
        );
        let edits = std::time::Instant::now();
        for _ in 0..20 {
            state.update(|app| {
                let mut editor = app.workspace.active_editor_mut().unwrap();
                let end = editor.len();
                editor.set_cursor(end);
                editor
                    .replace_selection("x", loog_editor_core::text::EditKind::Other)
                    .unwrap();
            });
            session.render_view(&view, rect, UiScale::ONE);
        }
        eprintln!(
            "{name}: 20 end-of-file edits and renders {:?}",
            edits.elapsed()
        );
        state.update(|app| {
            assert!(app.workspace.is_view_dirty(app.workspace.active().unwrap()));
            for _ in 0..20 {
                assert!(app.workspace.active_editor_mut().unwrap().undo().is_some());
            }
            assert!(!app.workspace.is_view_dirty(app.workspace.active().unwrap()));
        });
        assert_eq!(
            state.get().workspace.active_editor().unwrap().text(),
            contents
        );
    }
}

#[test]
fn overview_marks_join_adjacent_lines_of_the_same_change() {
    let changes = BTreeMap::from([
        (1, LineChange::Added),
        (2, LineChange::Added),
        (3, LineChange::Modified),
        (5, LineChange::Modified),
        (6, LineChange::Modified),
        (10, LineChange::Deleted),
        // A deletion after the last line marks the end of the file.
        (11, LineChange::Deleted),
    ]);
    let runs = change_marks(&changes, 10)
        .iter()
        .map(|mark| (mark.first, mark.lines, mark.change))
        .collect::<Vec<_>>();
    assert_eq!(
        runs,
        [
            (0, 2, LineChange::Added),
            (2, 1, LineChange::Modified),
            (4, 2, LineChange::Modified),
            (9, 1, LineChange::Deleted),
        ]
    );
}
