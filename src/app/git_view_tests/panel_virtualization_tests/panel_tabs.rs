use super::*;

#[test]
fn the_git_panel_switches_between_history_stashes_worktrees_and_tags() {
    use lgui::application::ApplicationContext;
    use lgui::session::UiSession;
    let viewport = UiRect::new(0.0, 0.0, 800.0, 600.0);
    let panel = UiRect::new(0.0, 300.0, 800.0, 600.0);
    let (_, snapshot, history) = drawer_fixture();
    let exposed = Arc::new(std::sync::Mutex::new(None));
    let view = render_view(
        viewport,
        Some(panel),
        snapshot,
        history,
        |app| app.git.ui.set_panel(true),
        exposed.clone(),
    );
    let context = ApplicationContext::empty(Default::default());
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, _) = exposed.lock().unwrap().clone().unwrap();
    // History is the default tab; opening the panel expands only that section.
    assert_eq!(state.get().git.ui.panel_tab, HISTORY);
    assert!(!state.get().git.ui.collapsed_sections.contains(&HISTORY));
    assert!(state.get().git.ui.collapsed_sections.contains(&TAGS));
    assert!(
        text_nodes(&session)
            .iter()
            .any(|line| line.contains("Improve editor behavior 0"))
    );
    save_drawer_preview(&session, &context, viewport, "git-panel-commits");
    state.update(|app| {
        let oid = "abc00000";
        app.git.model.toggle_commit(oid.into());
        app.git.model.set_commit_files(
            oid,
            Ok(vec![
                (ChangeKind::Added, "src/added.rs".into()),
                (ChangeKind::Modified, "src/modified.rs".into()),
                (ChangeKind::Deleted, "src/deleted.rs".into()),
            ]),
        );
        app.git.model.cache_commit_detail(
            oid.into(),
            Ok(CommitDetails {
                author: "Ada".into(),
                author_email: "ada@example.com".into(),
                date: "2026-10-26".into(),
                message: "Update source files".into(),
                files_changed: 3,
                insertions: 12,
                deletions: 4,
            }),
        );
    });
    session.render_view(&view, viewport, UiScale::ONE);
    let summary_top = named(&session, "Copy commit hash").unwrap().top;
    for (name, color, deleted) in [
        ("added.rs", theme::c().git.added_text, false),
        ("modified.rs", theme::c().git.modified, false),
        ("deleted.rs", theme::c().git.deleted, true),
    ] {
        let nodes = session.tree().nodes();
        let label = nodes
            .iter()
            .find(|node| node.text.as_deref() == Some(name))
            .unwrap();
        assert_eq!(label.text_style.unwrap().color, color);
        assert!(
            label.layout_rect.bottom < summary_top,
            "changes precede the summary"
        );
        assert_eq!(
            nodes.iter().any(|node| node.style.fill == Some(color)
                && node.layout_rect.left == label.layout_rect.left
                && node.layout_rect.height() == 1.0
                && node.layout_rect.top > label.layout_rect.top
                && node.layout_rect.bottom < label.layout_rect.bottom),
            deleted,
        );
    }
    save_drawer_preview(&session, &context, viewport, "git-history-change-labels");
    // Hidden thumbs stay mounted with zero opacity. Use the geometry to identify
    // visible thumbs in the summary and changed-file regions.
    let has_thumb = |session: &UiSession, region: ScrollRegion| {
        session.tree().nodes().iter().any(|node| {
            let rect = node.layout_rect;
            node.style.fill == Some(theme::c().text_dim)
                && node.style.fill_alpha > 0
                && rect.width() == 8.0
                && rect.left > 700.0
                && match region {
                    ScrollRegion::CommitSummary => rect.top >= summary_top,
                    _ => rect.bottom < summary_top,
                }
        })
    };
    assert!(!has_thumb(&session, ScrollRegion::CommitSummary));
    let send = |session: &mut UiSession, input| {
        session.dispatch_input(
            input,
            &context,
            &lgui::window::WindowId::new("history-summary-scroll-test"),
        );
        session.render_view(&view, viewport, UiScale::ONE);
    };
    let summary_point = Point::new(700.0, summary_top + 8.0);
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(summary_point)),
    );
    assert_eq!(
        state.get().git.ui.scroll_hover,
        Some(ScrollRegion::CommitSummary)
    );
    assert!(has_thumb(&session, ScrollRegion::CommitSummary));
    send(
        &mut session,
        InputEvent::Wheel {
            point: summary_point,
            delta: WheelDelta::pixels(0.0, -10000.0),
        },
    );
    let summary_scroll = state.get().git.ui.history_summary_scroll;
    assert!(summary_scroll > 0.0);
    assert_eq!(state.get().git.ui.history_files_scroll, 0.0);
    save_drawer_preview(&session, &context, viewport, "git-history-summary-scrolled");
    state.update(|app| {
        app.git.model.set_commit_files(
            "abc00000",
            Ok((0..30)
                .map(|index| (ChangeKind::Modified, format!("src/file-{index}.rs").into()))
                .collect()),
        )
    });
    session.render_view(&view, viewport, UiScale::ONE);
    let files_point = Point::new(700.0, panel.top + 80.0);
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(files_point)),
    );
    assert!(!has_thumb(&session, ScrollRegion::CommitSummary));
    assert!(has_thumb(&session, ScrollRegion::CommitFiles));
    // A changed-file row follows the pointer through one hover key, written on the
    // move itself, and the highlight drops when the pointer leaves the list.
    assert!(
        state
            .get()
            .git
            .ui
            .control_hover
            .as_deref()
            .is_some_and(|key| key.starts_with("git-history-detail-abc00000-src/file-")),
        "{:?}",
        state.get().git.ui.control_hover
    );
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(summary_point)),
    );
    assert_eq!(state.get().git.ui.control_hover, None);
    send(
        &mut session,
        InputEvent::PointerMove(PointerData::mouse(files_point)),
    );
    send(
        &mut session,
        InputEvent::Wheel {
            point: files_point,
            delta: WheelDelta::pixels(0.0, -60.0),
        },
    );
    assert!(state.get().git.ui.history_files_scroll > 0.0);
    assert_eq!(state.get().git.ui.history_summary_scroll, summary_scroll);
    assert_eq!(state.get().git.ui.details_scroll, 0.0);
    crate::app::git::toggle_commit(&state, "loog".into(), "abc00001".into());
    assert_eq!(state.get().git.ui.history_summary_scroll, 0.0);
    assert_eq!(state.get().git.ui.history_files_scroll, 0.0);
    for (tab, expected) in [
        ("Stashes", "WIP: search panel"),
        ("Tags", "v1.0.0"),
        ("Worktrees", "loog-search"),
    ] {
        let target = named(&session, tab).unwrap_or_else(|| panic!("Missing tab {tab}"));
        click(&mut session, &view, viewport, center(target));
        assert!(
            text_nodes(&session)
                .iter()
                .any(|line| line.contains(expected)),
            "{tab} lists {expected}: {:?}",
            text_nodes(&session)
        );
        assert!(
            target.top >= panel.top
                && target.bottom <= panel.top + crate::ui::git::workbench::HEADER_H
        );
    }
    assert_eq!(state.get().git.ui.panel_tab, WORKTREES);
    assert!(!state.get().git.ui.collapsed_sections.contains(&WORKTREES));
    assert!(state.get().git.ui.collapsed_sections.contains(&HISTORY));
    save_drawer_preview(&session, &context, viewport, "git-panel-worktrees");
    // Collapse the content while leaving every tab available.
    let hide = named(&session, "Collapse Git panel").unwrap();
    click(&mut session, &view, viewport, center(hide));
    assert!(!state.get().git.ui.panel_open);
    for section in [HISTORY, STASHES, WORKTREES, TAGS] {
        assert!(state.get().git.ui.collapsed_sections.contains(&section));
    }
    for tab in ["History", "Stashes", "Worktrees", "Tags"] {
        assert!(named(&session, tab).is_some());
    }
    assert!(named(&session, "Expand Git panel").is_some());
}

#[test]
fn a_wide_git_panel_keeps_only_the_log_tab_for_the_navigator() {
    use lgui::application::ApplicationContext;
    use lgui::session::UiSession;
    let viewport = UiRect::new(0.0, 0.0, 1200.0, 600.0);
    let panel = UiRect::new(0.0, 300.0, 1200.0, 600.0);
    let (_, snapshot, history) = drawer_fixture();
    let exposed = Arc::new(std::sync::Mutex::new(None));
    let view = render_view(
        viewport,
        Some(panel),
        snapshot,
        history,
        |app| app.git.ui.set_panel(true),
        exposed,
    );
    let context = ApplicationContext::empty(Default::default());
    context
        .resources()
        .provide(lgui::icons::IconRegistration(Arc::new(
            crate::app::svg_icons(),
        )));
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(named(&session, "History").is_some());
    for tab in ["Stashes", "Worktrees", "Tags"] {
        assert!(
            named(&session, tab).is_none(),
            "{tab} moved to the navigator"
        );
    }
}

#[test]
fn narrow_git_panel_tabs_scroll_without_covering_the_collapse_button() {
    use lgui::application::ApplicationContext;
    use lgui::session::UiSession;

    fn hit(session: &UiSession, name: &str) -> Option<UiRect> {
        let node =
            session.tree().nodes().iter().find(|node| {
                node.semantics.as_ref().and_then(|s| s.name.as_deref()) == Some(name)
            })?;
        let mut rect = session.tree().hit_for_id(&node.id)?.rect;
        let mut parent = node.parent.as_ref();
        while let Some(id) = parent {
            let ancestor = session.tree().node(id)?;
            if let Some(clip) = ancestor.clip_rect {
                let hit = session.tree().hit_for_id(id)?.rect;
                let clip = clip.translate(
                    hit.left - ancestor.hit_rect.left,
                    hit.top - ancestor.hit_rect.top,
                );
                rect = UiRect::new(
                    rect.left.max(clip.left),
                    rect.top.max(clip.top),
                    rect.right.min(clip.right),
                    rect.bottom.min(clip.bottom),
                );
            }
            parent = ancestor.parent.as_ref();
        }
        (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
    }

    for width in [200.0, 300.0, 800.0] {
        let viewport = UiRect::new(0.0, 0.0, 900.0, 600.0);
        let panel = UiRect::new(40.0, 300.0, 40.0 + width, 600.0);
        let (_, snapshot, history) = drawer_fixture();
        let exposed = Arc::new(std::sync::Mutex::new(None));
        let view = render_view(
            viewport,
            Some(panel),
            snapshot,
            history,
            |app| app.git.ui.set_panel(true),
            exposed.clone(),
        );
        let context = ApplicationContext::empty(Default::default());
        let _fonts = crate::ui::test_support::install_text_environment(&context);
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let (state, _) = exposed.lock().unwrap().clone().unwrap();
        let hide = hit(&session, "Collapse Git panel").unwrap();
        for tab in ["History", "Stashes", "Worktrees", "Tags"] {
            if let Some(rect) = hit(&session, tab) {
                assert!(
                    rect.left >= panel.left && rect.right <= hide.left,
                    "{tab} overlaps the collapse button in a {width}px panel: {rect:?}"
                );
            }
        }
        if width == 800.0 {
            assert!(hit(&session, "Next Git tabs").is_none());
        } else {
            // Both wheel axes scroll the header, never the list below it.
            let point = Point::new(panel.left + 60.0, panel.top + 15.0);
            for (delta, expected) in [
                (WheelDelta::pixels(-10_000.0, 0.0), "Tags"),
                (WheelDelta::pixels(0.0, 10_000.0), "History"),
            ] {
                session.dispatch_input(
                    InputEvent::Wheel { point, delta },
                    &context,
                    &lgui::window::WindowId::new("git-panel-test"),
                );
                session.render_view(&view, viewport, UiScale::ONE);
                assert!(
                    hit(&session, expected).is_some(),
                    "Wheel scroll must reveal {expected}"
                );
                assert_eq!(state.get().git.ui.details_scroll, 0.0);
            }
            for _ in 0..4 {
                if hit(&session, "Tags").is_some() {
                    break;
                }
                let next = hit(&session, "Next Git tabs").unwrap();
                click(&mut session, &view, viewport, center(next));
            }
        }
        let tags = hit(&session, "Tags").expect("Tags must be reachable");
        click(&mut session, &view, viewport, center(tags));
        assert_eq!(state.get().git.ui.panel_tab, TAGS);
        assert!(text_nodes(&session).iter().any(|line| line == "v1.0.0"));
        let hide_after_scroll = hit(&session, "Collapse Git panel").unwrap();
        assert_eq!(hide_after_scroll, hide);
        click(&mut session, &view, viewport, center(hide_after_scroll));
        assert!(!state.get().git.ui.panel_open);
    }
}

#[test]
fn the_git_panel_splits_the_editor_region_and_drags_to_resize() {
    use crate::ui::git::workbench::{HEADER_H, split};
    let region = UiRect::new(0.0, 32.0, 1000.0, 700.0);
    let (collapsed_editor, collapsed) = split(region, false, None);
    assert_eq!(collapsed.unwrap().height(), HEADER_H);
    assert_eq!(collapsed_editor.bottom, region.bottom - HEADER_H);
    let (editor, panel) = split(region, true, None);
    let panel = panel.unwrap();
    assert_eq!(editor.bottom, panel.top);
    assert_eq!(panel.bottom, region.bottom);
    assert_eq!(panel.height(), 340.0);
    let (_, tall) = split(region, true, Some(10_000.0));
    assert_eq!(tall.unwrap().top, region.top + 160.0);
    let (_, short) = split(region, true, Some(1.0));
    assert_eq!(short.unwrap().height(), 120.0);
    // If expanded content does not fit, its header still stays available.
    let small = UiRect::new(0.0, 0.0, 800.0, 250.0);
    let (editor, panel) = split(small, true, None);
    assert_eq!(panel.unwrap().height(), HEADER_H);
    assert_eq!(editor.height(), small.height() - HEADER_H);
    let tiny = UiRect::new(0.0, 0.0, 800.0, HEADER_H - 1.0);
    assert_eq!(split(tiny, true, None), (tiny, None));
}

#[test]
fn bottom_categories_host_history_and_preserve_terminal_sessions() {
    use crate::app::terminal_binding::TerminalTabs;
    use crate::app::terminal_runtime::TerminalDisplay;
    use crate::domain::application_layout::ApplicationLayout;
    use crate::ui::terminal::state::PanelTab;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::CursorIcon;
    use lgui::session::UiSession;
    let viewport = UiRect::new(0.0, 0.0, 1000.0, 700.0);
    let dock = UiRect::new(0.0, 300.0, 1000.0, 700.0);
    let editor_point = Point::new(80.0, dock.top - 24.0);
    let (_, snapshot, history) = drawer_fixture();
    let exposed = Arc::new(std::sync::Mutex::new(None));
    let output = exposed.clone();
    let application = Arc::new(lgui::ApplicationHandle::new(|task| task(), || {}));
    let view: AppView = Arc::new(move |cx| {
        let state = AppContext::detached(cx.state_with(|| {
            let mut app = AppState::new();
            history(&mut app);
            app.terminal_chrome.show_terminal = true;
            app.layout.application_layout = Some(ApplicationLayout::initial(
                viewport.into(),
                100.0,
                100.0,
                300.0,
            ));
            app.workspace
                .open_path("loog/main.rs".into(), "fn main() {}".into());
            app
        }));
        let tabs = crate::app::terminal_binding::test_store(cx, Some(state.clone()), || {
            let mut tabs = TerminalTabs::new();
            tabs.split(1);
            tabs
        });
        let current = tabs.get();
        state.try_update(|app| {
            let layout = app.layout.application_layout.as_mut().unwrap();
            let before = layout.version;
            current.sync_layout(layout);
            before != layout.version
        });
        let fixture = snapshot.clone();
        let store = cx.state_with(move || fixture);
        *output.lock().unwrap() = Some((state.clone(), tabs.clone(), store.clone()));
        let focus = cx.focus_handle(UiId::new("bottom-test-terminal"));
        let editor_focus = cx.focus_handle(UiId::new("bottom-test-editor"));
        let editor = Element::new(move |cx| {
            UiElement::panel(
                UiId::new("bottom-test-editor"),
                UiRect::new(0.0, 0.0, 1000.0, 300.0),
                VisualStyle::default(),
            )
            .children(cx.children)
        })
        .event_policy(EventPolicy::INTERACTIVE)
        .cursor(CursorIcon::Text);
        let mut root = lgui::prelude::group(viewport).child(editor);
        let app = state.get();
        if !app.default_terminal_open() {
            return root;
        }
        let region = app
            .layout
            .application_layout
            .as_ref()
            .unwrap()
            .default_terminal_region();
        root = root.child(if app.git_panel_visible() {
            crate::app::terminal_view::render_commits(
                dock,
                state,
                crate::app::terminal_view::DockHost {
                    terminal_tabs: tabs,
                    editor_focus,
                    terminal_focus: focus,
                    application: application.clone(),
                },
                store,
                region,
                600.0,
                cx.focus_handle(UiId::new(crate::ui::git::workbench::HISTORY_QUERY_ID)),
            )
        } else {
            crate::app::terminal_view::render_region(
                dock,
                state,
                crate::app::layout_map::MapStore::default(),
                crate::app::terminal_view::Seat {
                    editor_focus,
                    terminal_focus: focus,
                    terminal_id: UiId::new("bottom-test-terminal"),
                    terminal_tabs: tabs,
                    application: application.clone(),
                    cursor_blink_visible: true,
                },
                region.unwrap(),
            )
        });
        root
    });
    let context = ApplicationContext::empty(Default::default());
    let _fonts = crate::ui::test_support::install_text_environment(&context);
    let mut session = UiSession::new();
    session.render_view(&view, viewport, UiScale::ONE);
    let (state, tabs, store) = exposed.lock().unwrap().clone().unwrap();
    let handle = tabs.get().tabs()[0].controller.test_controller();
    let generation = handle.test_generation();
    handle.test_parser().process(b"preserved output\r\n");
    let terminal_button = session
        .tree()
        .hit_for_id(&UiId::new("bottom-panel-terminal"))
        .unwrap()
        .rect;
    let commits_button = named(&session, "Commits").unwrap();
    assert!(named(&session, "New terminal").is_some());
    assert_eq!(
        session.tree().cursor_at(editor_point),
        Some(CursorIcon::Text)
    );
    save_drawer_preview(&session, &context, viewport, "bottom-panel-terminal");
    click(&mut session, &view, viewport, center(commits_button));
    assert_eq!(state.get().terminal.ui.panel_tab, PanelTab::Commits);
    assert!(state.get().git_panel_visible());
    assert!(!state.get().terminal.ui.terminal_focused);
    assert_eq!(
        session
            .tree()
            .hit_for_id(&UiId::new("bottom-panel-terminal"))
            .unwrap()
            .rect,
        terminal_button
    );
    assert_eq!(
        session.tree().cursor_at(editor_point),
        Some(CursorIcon::Text)
    );
    assert_eq!(named(&session, "Commits"), Some(commits_button));
    for button in [terminal_button, commits_button] {
        assert_eq!(
            session.tree().cursor_at(center(button)),
            Some(lgui::core::CursorIcon::Pointer),
            "{button:?}"
        );
    }
    assert!(named(&session, "New terminal").is_none());
    assert!(
        named(&session, "History").is_none(),
        "no nested legacy header"
    );
    assert!(named(&session, "Search commits").is_some());
    assert!(named(&session, "Branch").is_some());
    save_drawer_preview(&session, &context, viewport, "bottom-panel-commits");
    assert!(
        text_nodes(&session)
            .iter()
            .any(|line| line.contains("Improve editor behavior"))
    );
    assert!(crate::app::git_poll::history_key(&state.get(), &store.get()).is_some());
    state.update(|app| {
        app.git.ui.details_scroll = 44.0;
    });
    handle.test_parser().process(b"background output\r\n");
    click(&mut session, &view, viewport, center(terminal_button));
    assert_eq!(state.get().terminal.ui.panel_tab, PanelTab::Terminal);
    assert!(crate::app::git_poll::history_key(&state.get(), &store.get()).is_none());
    assert!(named(&session, "New terminal").is_some());
    assert_eq!(tabs.get().saved_groups(), vec![0, 0]);
    assert_eq!(handle.test_generation(), generation);
    assert!(
        handle
            .test_parser()
            .screen()
            .contents()
            .contains("background output")
    );
    click(&mut session, &view, viewport, center(commits_button));
    assert_eq!(state.get().git.ui.details_scroll, 44.0);
    let collapse = center(named(&session, "Hide bottom panel").unwrap());
    click(&mut session, &view, viewport, collapse);
    assert!(!state.get().default_terminal_open());
    assert_eq!(tabs.get().tabs().len(), 2);
    crate::app::terminal::close(
        &state,
        &tabs,
        1,
        crate::features::terminal::actions::MenuAction::All,
        &Arc::new(lgui::ApplicationHandle::new(|task| task(), || {})),
    );
    crate::app::terminal::select_panel(&state, &tabs, PanelTab::Commits);
    session.render_view(&view, viewport, UiScale::ONE);
    assert!(tabs.get().is_empty());
    assert_eq!(
        session.tree().cursor_at(editor_point),
        Some(CursorIcon::Text)
    );
    assert_eq!(
        session
            .tree()
            .cursor_at(Point::new(editor_point.x, dock.top - 2.0)),
        Some(CursorIcon::ResizeVertical)
    );
    assert!(
        text_nodes(&session)
            .iter()
            .any(|line| line.contains("Improve editor behavior"))
    );
    let terminal = center(
        session
            .tree()
            .hit_for_id(&UiId::new("bottom-panel-terminal"))
            .unwrap()
            .rect,
    );
    click(&mut session, &view, viewport, terminal);
    assert_eq!(tabs.get().tabs().len(), 1);
    assert!(named(&session, "New terminal").is_some());
}

#[test]
fn history_header_expanded_bottom_rule_and_underline_are_crisp() {
    check_history_header_bottom(true);
}

#[test]
fn history_header_collapsed_does_not_double_the_next_regions_border() {
    check_history_header_bottom(false);
}
