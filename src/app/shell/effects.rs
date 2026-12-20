//! The shell's effects: services, watchers, timers and focus.

use super::*;

pub(super) fn install_startup(cx: &mut RenderCx<'_, '_>, core: &Core) {
    let state = core.state.clone();
    let application_context = core.application_context.clone();
    let application = core.application.clone();
    let cache_hooks = application_context.memory().cache_hooks();
    #[cfg(feature = "editor-bench")]
    if let Some(bench) = application_context.try_resource::<super::super::editor_bench::Bench>() {
        let (state, context) = (state.clone(), application_context.clone());
        cx.use_effect((), move || {
            bench.start(state, context);
            || {}
        });
    }
    #[cfg(debug_assertions)]
    {
        let (bench_state, bench_application) = (state.clone(), application.as_ref().clone());
        cx.use_effect((), move || {
            crate::app::bench::start(bench_state, bench_application);
            || {}
        });
    }
    cx.use_effect((), move || {
        cache_hooks.set_observer(Some(std::sync::Arc::new(
            crate::infrastructure::render_cache_policy::RenderCachePolicy,
        )));
        || {}
    });
    // Output channels are written from any thread. One frame request is held
    // back at a time, so a burst of lines costs one repaint, not one each.
    let log_application = application.as_ref().clone();
    cx.use_effect((), move || {
        let pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        crate::features::output::hub().on_change(move || {
            if pending.swap(true, std::sync::atomic::Ordering::AcqRel) {
                return;
            }
            let (pending, frame) = (pending.clone(), log_application.clone());
            log_application.post(move || {
                pending.store(false, std::sync::atomic::Ordering::Release);
                frame.request_frame();
            });
        });
        crate::features::output::app_log(crate::features::output::Level::Info, "Loog started");
        || {}
    });
    crate::features::problems::set_counts(crate::app::log_panel::counts(&state));
}

pub(super) fn install_services(cx: &mut RenderCx<'_, '_>, core: &Core) {
    let runtime = core.runtime.clone();
    let state = core.state.clone();
    let application_context = core.application_context.clone();
    let application = core.application.clone();
    let loading_state = state.clone();
    let loading_application = application.as_ref().clone();
    let loading_runtime = runtime.clone();
    let loading_clipboard = application_context.clipboard();
    cx.use_effect((), move || {
        if let Some(directory) =
            crate::infrastructure::language_packs::user_resource_directory("trust")
        {
            loading_runtime.trust().attach(directory.join("roots.json"));
            // `Loog.exe --trust <folder>` answers the trust question for those folders.
            for path in crate::infrastructure::launch::trusted_paths() {
                if let Ok(root) = std::fs::canonicalize(&path)
                    && root.is_dir()
                {
                    let _ = loading_runtime.trust().trust(&root);
                }
            }
        }
        loading_runtime
            .install_language_services(crate::app::language_services::LanguageServices::new());
        loading_runtime.install_markdown(crate::app::markdown_service::MarkdownService::new(
            loading_state.clone(),
            loading_application.clone(),
            loading_clipboard,
        ));
        loading_runtime.install_images(crate::app::image_service::ImageService::new(
            loading_state.clone(),
            loading_application.clone(),
        ));
        loading_runtime.install_highlighter(crate::app::syntax::Highlighter::new(
            loading_state.clone(),
            loading_application.clone(),
        ));
        // The first frame can precede service installation. Schedule another
        // projection so every visible pane can request its initial windows.
        loading_state
            .update(|app| app.editor.syntax_revision = app.editor.syntax_revision.wrapping_add(1));
        crate::app::extensions::start(&loading_state, &loading_application, &loading_runtime);
        let restore = crate::app::workspace_restore::SessionRestore::new(
            loading_state.clone(),
            loading_application.clone(),
        );
        // Startup builds catalogs and the first retained scene, leaving allocator
        // scratch blocks behind. Release only those unused blocks off the UI thread.
        #[cfg(windows)]
        let startup_heap = crate::app::ui_timer::background_after(
            loading_application.clone(),
            Duration::from_millis(500),
            |_| {
                crate::infrastructure::heap_memory::release_startup_scratch();
                None::<()>
            },
            |_| {},
        );
        let loader =
            crate::app::file_loading::FileLoader::new(loading_state.clone(), loading_application);
        loading_runtime.install_file_loader(loader);
        move || {
            #[cfg(windows)]
            drop(startup_heap);
            restore.shutdown();
            loading_runtime.clear_file_loader();
            loading_runtime.clear_extensions();
            loading_runtime.clear_markdown();
            loading_runtime.clear_images();
            loading_runtime.clear_highlighter();
            loading_runtime.clear_language_services();
        }
    });
}

pub(super) fn start_programs(cx: &mut RenderCx<'_, '_>, core: &Core) {
    let runtime = core.runtime.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let terminal_tab_snapshot = core.terminal_tab_snapshot.clone();
    let application = core.application.clone();
    let program_tabs = terminal_tabs.clone();
    let program_application = application.as_ref().clone();
    cx.use_effect(
        terminal_tab_snapshot
            .tabs()
            .iter()
            .map(|tab| tab.id)
            .collect::<Vec<_>>(),
        move || terminal_effects::start_programs(program_tabs, program_application),
    );
    let dispatch_runtime = runtime.clone();
    let dispatch_handle = application.as_ref().clone();
    cx.use_effect((), move || {
        dispatch_runtime.set_application(dispatch_handle);
        move || dispatch_runtime.clear_application()
    });
}

pub(super) fn notifications(
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
) -> crate::infrastructure::ui_dispatch::LatestNotification<crate::app::git_poll::GitScanNotification>
{
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let application = core.application.clone();
    let notification_state = state.clone();
    let notification_store = git_store.clone();
    let notification_application = application.as_ref().clone();

    cx.state_with(move || {
        crate::infrastructure::ui_dispatch::LatestNotification::new(
            notification_application,
            move |notification: crate::app::git_poll::GitScanNotification| {
                crate::app::git_poll::deliver(
                    &notification_state,
                    &notification_store,
                    notification,
                );
            },
        )
    })
    .get()
}

pub(super) fn launch_channel(cx: &mut RenderCx<'_, '_>, core: &Core, focus: &Focuses) {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    let application_context = core.application_context.clone();
    let application = core.application.clone();
    let editor_focus = focus.editor_focus.clone();
    // What later launches ("Open with Loog", a `loog://` link) ask for is applied here, and
    // so is what this launch asked for beyond plain paths, now that the window is ready.
    let forwarded_state = state.clone();
    let forwarded_application = application.as_ref().clone();
    let forwarded_focus = editor_focus.clone();
    let forwarded_git = git_store.clone();
    // Links the system hands to the running application (macOS), which the launch
    // channel never carries.
    let incoming_urls = application_context.incoming_urls();
    cx.use_effect((), move || {
        let startup_state = forwarded_state.clone();
        let startup_git = forwarded_git.clone();
        let notifier_git = forwarded_git.clone();
        crate::infrastructure::single_instance::set_notifier(Some(Arc::new(move || {
            let state = forwarded_state.clone();
            let git = notifier_git.clone();
            let focus = forwarded_focus.clone();
            // Delivered from the pipe thread; the window state belongs to the UI thread.
            forwarded_application.post(move || {
                let batches = crate::infrastructure::single_instance::take_batches();
                if batches.is_empty() {
                    return;
                }
                for batch in batches {
                    crate::app::deeplink::apply(&state, &git, batch);
                }
                crate::infrastructure::single_instance::activate_window();
                focus.focus();
            });
        })));
        crate::app::deeplink::apply_pending(&startup_state, &startup_git);
        if let Some(urls) = &incoming_urls {
            urls.set_handler(Some(Arc::new(|url| {
                crate::infrastructure::single_instance::deliver(
                    crate::infrastructure::launch::batch_from_url(&url),
                );
            })));
        }
        move || {
            if let Some(urls) = &incoming_urls {
                urls.set_handler(None);
            }
            crate::infrastructure::single_instance::set_notifier(None)
        }
    });
}

pub(super) fn window_focus_events(cx: &mut RenderCx<'_, '_>, core: &Core) {
    let state = core.state.clone();
    let layout_map_store = core.layout_map_store.clone();
    let layout_visibility_drag = core.layout_visibility_drag.clone();
    let git_poll_control = core.git_poll_control.clone();
    let application = core.application.clone();
    let window_focus_state = state.clone();
    let window_focus_git_poll = git_poll_control.clone();
    let window_focus_application = application.as_ref().clone();
    let window_focus_map = layout_map_store.clone();
    let window_focus_layout_drag = layout_visibility_drag.clone();
    cx.use_event_once::<WindowFocusChanged>(move |event| {
        if event.window_id.as_str() == "loog" {
            window_geometry::handle_focus_change(event.focused);
            if event.focused {
                // The window that owns the launch channel may have closed.
                crate::infrastructure::single_instance::claim_if_free();
            }
            // A background window does not poll; regaining focus rescans.
            window_focus_git_poll.set_paused(!event.focused);
            if let Some(images) = window_focus_state
                .services()
                .and_then(|runtime| runtime.images())
            {
                images.set_paused(!event.focused);
            }
            if !event.focused {
                window_focus_map.cancel();
                window_focus_layout_drag.cancel();
                window_focus_state.try_update(|app| {
                    // A key sequence does not survive leaving the window.
                    let had_pending = !app.keymap.pending().is_empty();
                    app.keymap.clear();
                    app.editor.modifiers = lgui::core::KeyModifiers::default();
                    let split_drag = app.editor.diff_split.drag.take().is_some()
                        | app.terminal.ui.terminal_split_drag.take().is_some()
                        | app.layout.application_sash_drag.take().is_some();
                    let terminal_scrollbar =
                        app.terminal.ui.terminal_scrollbar_drag.take().is_some()
                            | app.terminal.ui.hovered_terminal.take().is_some();
                    app.editor.images.drag = None;
                    crate::app::editor::finish_scrollbar_drag(app)
                        | crate::app::tabs::cancel_pointer_interaction(app)
                        | had_pending
                        | split_drag
                        | terminal_scrollbar
                });
            } else {
                crate::app::file_watcher::refresh_async(
                    window_focus_state.clone(),
                    window_focus_application.clone(),
                );
            }
        }
    });
}

pub(super) fn pointer_leave_events(cx: &mut RenderCx<'_, '_>, core: &Core) {
    let state = core.state.clone();
    let layout_visibility_drag = core.layout_visibility_drag.clone();
    // The pointer leaving through the window edge sends no further moves, so
    // every pointer-driven overlay (scrollbars, hover rows) is dropped here.
    let pointer_leave_state = state.clone();
    let pointer_leave_layout_drag = layout_visibility_drag.clone();
    cx.use_event_once::<WindowPointerLeft>(move |event| {
        if event.window_id.as_str() == "loog" {
            pointer_leave_layout_drag.cancel();
            pointer_leave_state.try_update(|app| {
                let mut changed = std::mem::take(&mut app.explorer.ui.hovered);
                changed |= std::mem::take(&mut app.git.ui.hovered);
                changed |= app.git.ui.scroll_hover.take().is_some();
                changed |= app.git.ui.hover.take().is_some();
                changed |= app.editor.editor_hovered.take().is_some();
                changed |= crate::app::language_ui::hover::leave(app, None);
                if !app.editor.language.hover.pressing {
                    changed |= app.editor.editor_diagnostic_hover.take().is_some();
                }
                changed |= app.layout.visibility_popup.take().is_some();
                changed |= std::mem::take(&mut app.log_panel.hovered);
                changed |= std::mem::take(&mut app.chrome.notification_ui.line_hovered);
                changed |= app.terminal.ui.hovered_terminal.take().is_some();
                let outline = &mut app.editor.language.outline;
                changed |= std::mem::take(&mut outline.pointer_inside);
                changed |= outline.hovered.take().is_some();
                changed
            });
        }
    });
}

pub(super) fn close_events(cx: &mut RenderCx<'_, '_>, core: &Core) {
    let state = core.state.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let window_manager = core.window_manager.clone();
    let close_state = state.clone();
    let close_terminals = terminal_tabs.clone();
    cx.use_event_once::<window_geometry::AppCloseRequested>(move |_| {
        let app = close_state.get();
        if app.editor.saving.closing {
            return;
        }
        let pending_saves = app.editor.saving.pending > 0;
        terminal_effects::save(
            &close_terminals,
            app.default_terminal_open(),
            app.terminal_chrome.terminal_h,
        );
        let workspace = app.workspace;
        let dirty_targets = workspace
            .dirty_file_ids()
            .into_iter()
            .flat_map(|id| workspace.tabs_of(id))
            .collect::<Vec<_>>();
        if dirty_targets.is_empty() && !pending_saves {
            if crate::app::workspace_commands::save_editor_session(&close_state) {
                window_manager.close("loog");
            }
        } else {
            close_state.update(move |app| {
                app.editor.close_request = Some(CloseRequest {
                    targets: dirty_targets,
                    continuation: CloseContinuation::ExitApplication,
                });
                app.editor.tabs.tab_context_menu = None;
                app.terminal.ui.terminal_tab_context_menu = None;
                app.git.ui.clone_visible = false;
                app.git.ui.branch_picker = None;
                app.git.ui.stash_switch = None;
                app.git.ui.confirm = None;
                app.git.ui.menu = None;
                app.editor.menu = None;
            });
            if pending_saves && close_state.get().workspace.dirty_file_ids().is_empty() {
                let windows = window_manager.clone();
                crate::app::workspace_commands::save_close_request(
                    &close_state,
                    move |state, next| {
                        crate::app::close_dialog::finish(state, next, &windows, None);
                    },
                );
            }
        }
    });
    cx.use_effect((), || {
        window_geometry::remember_native_window();
        || {}
    });
}

pub(super) fn sync_layout(core: &Core, content_area: UiRect) {
    let state = core.state.clone();
    let terminal_tab_snapshot = core.terminal_tab_snapshot.clone();
    let active_terminal_id = core.active_terminal_id;
    let session_groups = terminal_tab_snapshot
        .tabs()
        .iter()
        .map(|t| (t.id, t.group_id))
        .collect::<Vec<_>>();
    state.try_update(|app| {
        let visible = crate::app::layout_map::visibility(app);
        let before = app.layout.application_layout.clone();
        let layout = app.layout.application_layout.get_or_insert_with(|| {
            ApplicationLayout::initial(
                content_area.into(),
                app.source_control.width,
                app.drawer.width,
                app.terminal_chrome.terminal_h,
            )
        });
        layout.sync(&session_groups, active_terminal_id);
        let changed = before.as_ref() != Some(layout);
        // Holding the drawer widths follows the window size and is read below, in this
        // same pass. Reporting it as a change would mark the application dirty and run
        // every component a second time for each step of a window resize.
        layout.hold_drawer_widths(content_area.into(), visible);
        changed
    });
}

pub(super) fn observe_environment(cx: &mut RenderCx<'_, '_>, core: &Core, s: &AppState) {
    let state = core.state.clone();
    crate::features::output::hub().observe(matches!(
        s.log_panel_visible(),
        Some(crate::ui::terminal::state::PanelTab::Output)
    ));
    let environment_git_state = state.clone();
    cx.use_effect((), move || {
        crate::app::environment_git::install(environment_git_state)
    });
}

pub(super) fn track_documents(cx: &mut RenderCx<'_, '_>, core: &Core, s: &AppState) {
    let runtime = core.runtime.clone();
    let state = core.state.clone();
    let editing_key = s
        .workspace
        .documents
        .iter()
        .filter(|(_, d)| d.is_text())
        .map(|(&id, d)| {
            (
                id,
                d.incarnation,
                crate::app::editing::effective(s, id),
                d.buffer.options().clone(),
                d.buffer.chosen_line_ending(),
            )
        })
        .collect::<Vec<_>>();
    let editing_state = state.clone();
    cx.use_effect(editing_key, move || {
        editing_state.try_update(crate::app::editing::configure_all);
        || {}
    });
    if let Some(markdown) = runtime.markdown() {
        markdown.sync(s);
    }
    if let Some(images) = runtime.images() {
        images.sync(s);
    }
    let syntax_runtime = runtime.clone();
    let syntax_open = s.workspace.ordered_documents();
    cx.use_effect(syntax_open.clone(), move || {
        if let Some(highlighter) = syntax_runtime.highlighter() {
            highlighter.worker.retain(syntax_open);
        }
        || {}
    });
}

pub(super) fn apply_display(core: &Core, arr: &Arrangement, s: &AppState) {
    let layout_map_store = core.layout_map_store.clone();
    let content_area = arr.r.content_area;
    let session_ids = arr.r.session_ids.clone();
    layout_map::refresh(s, &layout_map_store, content_area, session_ids.clone());
    let display_theme = crate::app::palette::display_theme(s);
    theme::set(display_theme);
    crate::ui::fonts::set(
        &s.preferences.values().editor_font,
        &s.preferences.values().terminal_font,
    );
}

pub(super) fn git_history(cx: &mut RenderCx<'_, '_>, core: &Core, s: &AppState) {
    let state = core.state.clone();
    let git_store = core.git_store.clone();
    // Keep the history of the active repository's HEAD while it is shown.
    let history_key = crate::app::git_poll::history_key(s, &git_store.get());
    let history_file = crate::app::git_poll::history_file(s, &git_store.get());
    let history_state = state.clone();
    // A moved HEAD also moves the branch list the history can be scoped to.
    let branch_key = (
        history_key.clone(),
        history_file.clone(),
        git_store
            .get()
            .active()
            .and_then(|repository| repository.head_oid.clone()),
    );
    cx.use_effect(branch_key, move || {
        if let Some((root, head)) = history_key {
            crate::app::git::load_history_branches(&history_state, root.clone());
            crate::app::git::load_history_of(&history_state, root, head, history_file);
        }
        || {}
    });
}

pub(super) fn watch_files(cx: &mut RenderCx<'_, '_>, core: &Core, s: &AppState) {
    let state = core.state.clone();
    let application = core.application.clone();
    let git_roots = s.explorer.model.roots().to_vec();
    let file_watch_state = state.clone();
    let file_watch_roots = git_roots.clone();
    let file_watch_application = application.as_ref().clone();
    cx.use_effect(file_watch_roots.clone(), move || {
        let handle = if file_watch_roots.is_empty() {
            None
        } else {
            let batch_state = file_watch_state.clone();
            let error_roots = file_watch_roots.clone();
            let error_state = file_watch_state.clone();
            let error_application = file_watch_application.clone();
            match crate::app::file_watcher::start_async_scoped(file_watch_roots, move |batch, lease| {
                let prepared = crate::app::file_watcher::prepare_batch(&batch_state.get(), &batch);
                let state = batch_state.clone();
                crate::app::file_watcher::notify_prepared_scoped(state, file_watch_application.clone(), prepared, lease);
            }, move |error, lease| {
                let state = error_state.clone();
                let roots = error_roots.clone();
                error_application.post(move || {
                    if lease.cancelled() {return;}
                    state.try_update(|app| {
                        if app.explorer.model.roots() != roots { return false }
                        app.show_error(format!("File watching is unavailable; Explorer will refresh when Loog regains focus: {error}"));
                        true
                    });
                });
            }) {
                Ok(handle) => Some(handle),
                Err(error) => {
                    file_watch_state.update(move |app| {
                        app.show_error(format!(
                            "File watching is unavailable; Explorer will refresh when Loog regains focus: {error}"
                        ));
                    });
                    None
                }
            }
        };
        move || drop(handle)
    });
}

pub(super) fn poll_git(
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    s: &AppState,
    scan_notifications: crate::infrastructure::ui_dispatch::LatestNotification<
        crate::app::git_poll::GitScanNotification,
    >,
) {
    let git_poll_control = core.git_poll_control.clone();
    let git_scan_roots = crate::app::git_poll::scan_roots(s);
    let git_target = crate::app::git_poll::poll_target(s);
    // Switching tabs only retargets line decorations; the poller keeps running.
    let git_poll = git_poll_control.clone();
    let poll_target = git_poll.clone();
    cx.use_effect(git_target.clone(), move || {
        poll_target.set_target(git_target);
        || {}
    });
    cx.use_effect(git_scan_roots.clone(), move || {
        let handle = crate::app::git_poll::start(git_scan_roots, git_poll, move |notification| {
            scan_notifications.send(notification)
        });
        move || drop(handle)
    });
}

pub(super) fn persist(cx: &mut RenderCx<'_, '_>, core: &Core, s: &AppState) {
    let state = core.state.clone();
    let editor_layout = crate::app::workspace_commands::saved_app_editor_layout(s);
    // The first run only sees what was just restored from disk; writing it back would start
    // the writer threads for nothing. Later changes are persisted as before.
    let layout_restored = cx
        .state_with(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)))
        .get();
    cx.use_effect(editor_layout.clone(), move || {
        if !layout_restored.swap(false, std::sync::atomic::Ordering::AcqRel) {
            workspace_persistence::queue_editor_layout(editor_layout);
        }
        || {}
    });
    let resource_roots = s.explorer.resources.bookmarks.clone();
    let roots_restored = cx
        .state_with(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)))
        .get();
    cx.use_effect(resource_roots.clone(), move || {
        if !roots_restored.swap(false, std::sync::atomic::Ordering::AcqRel) {
            workspace_persistence::queue_resource_roots(resource_roots);
        }
        || {}
    });
    let recent_settings = s.settings_ui.recent.clone();
    let recent_restored = cx
        .state_with(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)))
        .get();
    cx.use_effect(recent_settings.clone(), move || {
        if !recent_restored.swap(false, std::sync::atomic::Ordering::AcqRel) {
            workspace_persistence::queue_recent_settings(
                recent_settings
                    .iter()
                    .map(|key| (*key).to_owned())
                    .collect(),
            );
        }
        || {}
    });
    let document_state = state.clone();
    let active_view = (s.workspace.active_pane(), s.workspace.active());
    cx.use_effect(active_view, move || {
        document_state.update(|app| {
            app.editor.drag = None;
            app.editor.menu = None;
            // Leaving a view ends its Vim insert and returns it to Normal mode.
            crate::app::editor_vim::sync_view(app);
        });
        crate::app::resources::reconnect_active(&document_state);
    });
    // The tree follows the active editor; the file's folders open and its row
    // scrolls into sight, but the drawer and focus stay as they are.
    let reveal_state = state.clone();
    let reveal_key = (
        active_view,
        s.workspace.active_path().map(std::path::Path::to_path_buf),
        s.preferences.values().explorer_auto_reveal,
    );
    cx.use_effect(reveal_key, move || {
        reveal_state.update(crate::app::explorer::auto_reveal_active);
        || {}
    });
}

pub(super) fn drawer_effects(
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) {
    let state = core.state.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let application_context = core.application_context.clone();
    let application = core.application.clone();
    let search_query_focus = focus.search_query_focus.clone();
    let search_results_focus = focus.search_results_focus.clone();
    let display_theme = arr.m.display_theme;
    let settings = arr.m.settings.clone();
    terminal_effects::install_save(cx, &terminal_tabs, s);
    let search_key = crate::app::search::key(s);
    let search_state = state.clone();
    let search_application = application.as_ref().clone();
    cx.use_effect(search_key.clone(), move || {
        crate::app::search::start(search_state, search_application, search_key)
    });
    let search_visible = s.drawer.visible && s.drawer.search_open;
    let query_focus = search_query_focus.clone();
    cx.use_effect((search_visible, s.search.focus_request), move || {
        if search_visible {
            query_focus.focus();
        }
        || {}
    });
    let result_focus = search_results_focus.clone();
    let focus_requested = s.search.results_focus_request;
    cx.use_effect((search_visible, focus_requested), move || {
        if search_visible && focus_requested > 0 {
            result_focus.focus();
        }
        || {}
    });
    let text_windows = application_context.windows();
    let text_rendering = theme::text_rendering(display_theme);
    cx.use_effect(text_rendering, move || {
        text_windows.set_text_rendering("loog", text_rendering);
        || {}
    });
    let preview_theme = crate::app::file_preview::theme_snapshot(display_theme);
    let preview_runtime = core.runtime.clone();
    cx.use_effect(preview_theme, move || {
        preview_runtime.previews.set_theme(preview_theme);
        || {}
    });
    let scale_windows = application_context.windows();
    cx.use_effect(settings.ui_scale, move || {
        scale_windows.set_scale_preference(window_geometry::scale_preference(settings.ui_scale));
        || {}
    });
    let chosen_theme = settings.theme;
    cx.use_effect(chosen_theme, move || {
        crate::app::theme_cache::remember(chosen_theme);
        || {}
    });
    let persistence_state = state.clone();
    cx.use_effect(settings.clone(), move || {
        if let Err(error) = settings_persistence::save(&settings) {
            persistence_state
                .update(|app| app.show_error(format!("Could not save user settings: {error}")));
        }
        || {}
    });
}

pub(super) fn navigator_effect(cx: &mut RenderCx<'_, '_>, core: &Core, arr: &Arrangement) {
    let state = core.state.clone();
    let navigator = arr.r.navigator;
    let navigator_state = state.clone();
    cx.use_effect(navigator, move || {
        if navigator {
            navigator_state.update(|app| {
                if app.git.ui.panel_tab != crate::ui::git::panel::HISTORY {
                    let open = app.git.ui.panel_open;
                    app.git.ui.select_panel_tab(crate::ui::git::panel::HISTORY);
                    app.git.ui.set_panel(open);
                }
            });
        }
        || {}
    });
}

pub(super) fn external_drop(
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
) {
    let state = core.state.clone();
    let application = core.application.clone();
    let w = core.w;
    let editor_focus = focus.editor_focus.clone();
    let pane_rects = arr.p.pane_rects.clone();
    let external_drop_state = state.clone();
    let external_drop_focus = editor_focus.clone();
    let external_drop_application = application.as_ref().clone();
    let external_drop_panes = pane_rects.clone();
    cx.use_effect(pane_rects.clone(), move || {
        crate::infrastructure::file_drop::install(w, move |paths, (x, y)| {
            let Some(pane) = external_drop_panes
                .iter()
                .find(|(_, rect)| rect.contains(lgui::core::Point::new(x, y)))
                .map(|(pane, _)| *pane)
            else {
                return;
            };
            let state = external_drop_state.clone();
            let focus = external_drop_focus.clone();
            // Defer until the native window callback has returned.
            external_drop_application.post(move || {
                let loader = state.services().and_then(|runtime| runtime.file_loader());
                let mut opened = false;
                state.try_update(|app| {
                    if app.editor.close_request.is_some()
                        || app.editor.overwrite.is_some()
                        || app.git.ui.confirm.is_some()
                        || app.git.ui.clone_visible
                        || app.git.ui.stash_switch.is_some()
                    {
                        return false;
                    }
                    let paths = paths.into_iter().filter(|path| !path.is_dir()).collect();
                    opened =
                        crate::app::file_loading::request_files(app, pane, paths, loader.as_ref());
                    opened
                });
                if opened {
                    focus.focus();
                }
            });
        })
    });
}

pub(super) fn tab_visibility(
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    arr: &Arrangement,
    s: &AppState,
) {
    let state = core.state.clone();
    let strips = arr.p.strips.clone();
    let tab_visibility_state = state.clone();
    let tab_visibility_items = strips
        .iter()
        .map(|(pane, strip)| {
            let tabs = s
                .workspace
                .pane(*pane)
                .map_or(&[][..], |pane| pane.items())
                .iter()
                .filter_map(|id| {
                    s.workspace.view_meta(*id).map(|meta| {
                        (
                            *id,
                            meta.name.clone(),
                            s.workspace.is_view_dirty(*id),
                            s.workspace.is_diff(*id),
                            s.workspace
                                .view_document(*id)
                                .is_some_and(|id| s.workspace.has_disk_conflict(id)),
                            s.workspace
                                .view_document(*id)
                                .is_some_and(|id| s.workspace.is_missing_on_disk(id)),
                        )
                    })
                })
                .collect::<Vec<_>>();
            let active = s.workspace.pane(*pane).and_then(|pane| pane.active());
            (*pane, tabs, active, strip.width())
        })
        .collect::<Vec<_>>();
    let tab_visibility_strips = strips.clone();
    cx.use_effect((tab_visibility_items, s.drawer.visible), move || {
        let snapshot = tab_visibility_state.get();
        let desired = tab_visibility_strips
            .iter()
            .map(|(pane, strip)| {
                (
                    *pane,
                    crate::app::tabs::active_visible_scroll(*strip, &snapshot, *pane),
                )
            })
            .collect::<Vec<_>>();
        tab_visibility_state.try_update(move |app| {
            let mut changed = false;
            for (pane, scroll) in desired {
                if (crate::app::tabs::tab_scroll_x(app, pane) - scroll).abs() > f32::EPSILON {
                    app.editor.tabs.tab_scroll.insert(pane, scroll);
                    changed = true;
                }
            }
            changed
        });
        || {}
    });
}

pub(super) fn drag_scroll(cx: &mut RenderCx<'_, '_>, core: &Core, arr: &Arrangement, s: &AppState) {
    let state = core.state.clone();
    let application = core.application.clone();
    let code_rect = arr.p.code_rect;
    let drag_state = state.clone();
    let drag_application = application.as_ref().clone();
    let dragging = s.editor.drag.is_some();
    cx.use_effect((dragging, s.workspace.active(), code_rect), move || {
        let (sender, receiver) = mpsc::channel();
        let worker = if dragging {
            thread::Builder::new()
                .name("loog-selection-scroll".into())
                .spawn(move || {
                    // Font metrics and other layout inputs are per-thread, so
                    // the tick has to run on the UI thread to agree with it.
                    let pending = Arc::new(AtomicBool::new(false));
                    while let Err(RecvTimeoutError::Timeout) =
                        receiver.recv_timeout(Duration::from_millis(30))
                    {
                        if pending.swap(true, Ordering::AcqRel) {
                            continue;
                        }
                        let (state, pending) = (drag_state.clone(), pending.clone());
                        drag_application.post(move || {
                            state.try_update(|app| {
                                crate::app::editor::drag_scroll_tick(app, code_rect)
                            });
                            pending.store(false, Ordering::Release);
                        });
                    }
                })
                .ok()
        } else {
            None
        };
        move || {
            let _ = sender.send(());
            if let Some(worker) = worker {
                let _ = worker.join();
            }
        }
    });
}

pub(super) fn selection_scroll(cx: &mut RenderCx<'_, '_>, core: &Core, s: &AppState) {
    let state = core.state.clone();
    let terminal_tabs = core.terminal_tabs.clone();
    let application = core.application.clone();
    let select_scroll_state = state.clone();
    let select_scroll_tabs = terminal_tabs.clone();
    let select_scroll_application = application.as_ref().clone();
    let selecting_terminal = s.terminal.ui.selection_drag.is_some();
    cx.use_effect(selecting_terminal, move || {
        let (sender, receiver) = mpsc::channel();
        let worker = if selecting_terminal {
            thread::Builder::new()
                .name("loog-terminal-selection-scroll".into())
                .spawn(move || {
                    let pending = Arc::new(AtomicBool::new(false));
                    while let Err(RecvTimeoutError::Timeout) =
                        receiver.recv_timeout(Duration::from_millis(40))
                    {
                        if pending.swap(true, Ordering::AcqRel) {
                            continue;
                        }
                        let (state, tabs, pending) = (
                            select_scroll_state.clone(),
                            select_scroll_tabs.clone(),
                            pending.clone(),
                        );
                        let application = select_scroll_application.clone();
                        select_scroll_application.post(move || {
                            if crate::app::terminal::selection_scroll_tick(&state, &tabs) {
                                application.request_frame();
                            }
                            pending.store(false, Ordering::Release);
                        });
                    }
                })
                .ok()
        } else {
            None
        };
        move || {
            let _ = sender.send(());
            if let Some(worker) = worker {
                let _ = worker.join();
            }
        }
    });
}

pub(super) fn terminal_starts(
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    arr: &Arrangement,
    s: &AppState,
) {
    let terminal_tab_snapshot = core.terminal_tab_snapshot.clone();
    let application = core.application.clone();
    let application_snapshot = arr.r.application_snapshot.clone();
    let default_terminal_region = arr.r.default_terminal_region;
    let application_layout = s.layout.application_layout.as_ref().unwrap();
    let terminal_cwd = {
        s.explorer
            .model
            .roots()
            .first()
            .cloned()
            .or_else(|| std::env::current_dir().ok())
    };

    let mut terminal_starts = terminal_effects::visible_starts(
        application_layout,
        &application_snapshot,
        &terminal_tab_snapshot,
        &terminal_cwd,
    );
    if s.dock_other_visible() {
        terminal_starts.retain(|(id, _, _, _)| {
            application_layout.terminal_region(*id) != default_terminal_region
        });
    }
    // While a sash is being dragged the terminal body changes size on every
    // pointer event. Each size change reflows the screen and resizes the
    // ConPTY synchronously, which makes the drag feel sticky, so the size is
    // left out of the key until the drag ends and the final size is applied once.
    let hold_terminal_size = s.drawer.resizing
        || s.source_control.resizing
        || s.terminal_chrome.resizing_terminal
        || s.layout.application_sash_drag.is_some()
        || s.terminal.ui.terminal_split_drag.is_some();
    // A minimized window renders at a tiny client size. Resizing the terminals
    // to it would push their output into scrollback (one row) and reflow lines
    // into a few columns, so start nothing until the window returns.
    if window_geometry::is_minimized() {
        terminal_starts.clear();
    }
    let terminal_start_key = terminal_starts
        .iter()
        .map(|(id, _, cwd, size)| (*id, cwd.clone(), (!hold_terminal_size).then_some(*size)))
        .collect::<Vec<_>>();
    let terminal_start_application = application.clone();
    cx.use_effect(terminal_start_key, move || {
        terminal_effects::start_visible(terminal_starts, terminal_cwd, terminal_start_application)
    });
}

pub(super) fn terminal_focus_effects(
    cx: &mut RenderCx<'_, '_>,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) {
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let clone_input_focus = focus.clone_input_focus.clone();
    let show_clone_dialog = arr.r.show_clone_dialog;
    let terminal_visible = arr.m.terminal_visible;
    let active_visible_terminal = arr.m.active_visible_terminal;
    let mounted_terminal_focus = terminal_focus.clone();
    terminal_tab_context_menu::restore_focus_on_dismiss(
        cx,
        s.terminal.ui.terminal_tab_context_menu.is_some()
            || s.terminal.ui.terminal_workspace_picker.is_some(),
        terminal_visible,
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    cx.use_effect(active_visible_terminal, move || {
        if terminal_visible {
            mounted_terminal_focus.focus();
        }
    });
    let mounted_clone_focus = clone_input_focus.clone();
    cx.use_effect(show_clone_dialog, move || {
        if show_clone_dialog {
            mounted_clone_focus.focus();
        }
    });
}

pub(super) fn hold_focuses(cx: &mut RenderCx<'_, '_>, focus: &Focuses, s: &AppState) {
    let editor_focus = focus.editor_focus.clone();
    let terminal_focus = focus.terminal_focus.clone();
    let branch_picker_input_focus = focus.branch_picker_input_focus.clone();
    let palette_input_focus = focus.palette_input_focus.clone();
    let stash_switch_focus = focus.stash_switch_focus.clone();
    let git_confirm_focus = focus.git_confirm_focus.clone();
    let highlight_menu_input_focus = focus.highlight_menu_input_focus.clone();
    let git_tag_input_focus = focus.git_tag_input_focus.clone();
    crate::ui::hold_focus(
        cx,
        s.git
            .ui
            .branch_picker
            .as_ref()
            .map(|picker| picker.restore_terminal),
        branch_picker_input_focus.clone(),
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    crate::ui::hold_focus(
        cx,
        s.palette.visible.then_some(s.palette.restore_terminal),
        palette_input_focus.clone(),
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    crate::ui::hold_focus(
        cx,
        s.highlight_menu
            .visible
            .then_some(s.highlight_menu.restore_terminal),
        highlight_menu_input_focus.clone(),
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    crate::ui::hold_focus(
        cx,
        s.git
            .ui
            .stash_switch
            .as_ref()
            .map(|request| request.restore_terminal),
        stash_switch_focus.clone(),
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    crate::ui::hold_focus(
        cx,
        s.git
            .ui
            .confirm
            .as_ref()
            .map(|confirm| confirm.restore_terminal),
        if s.git.ui.confirm.as_ref().is_some_and(|confirm| {
            matches!(
                confirm.action,
                git_confirm::GitConfirmAction::CreateTag { .. }
            )
        }) {
            git_tag_input_focus.clone()
        } else {
            git_confirm_focus.clone()
        },
        terminal_focus.clone(),
        editor_focus.clone(),
    );
}

pub(super) fn dialog_focuses(
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
) {
    let state = core.state.clone();
    let application = core.application.clone();
    let editor_focus = focus.editor_focus.clone();
    let explorer_create_input_focus = focus.explorer_create_input_focus.clone();
    let close_dialog_focus = focus.close_dialog_focus.clone();
    let overwrite_dialog_focus = focus.overwrite_dialog_focus.clone();
    let trust_dialog_focus = focus.trust_dialog_focus.clone();
    let link_dialog_focus = focus.link_dialog_focus.clone();
    let editing_explorer_entry = arr.r.editing_explorer_entry;
    // The close confirmation takes keyboard focus while open so Enter/Esc go
    // to the dialog rather than the editor; it hands focus back on resolve.
    let showing_close_request = s.editor.close_request.is_some();
    let mounted_close_focus = close_dialog_focus.clone();
    cx.use_effect(showing_close_request, move || {
        if showing_close_request {
            mounted_close_focus.focus();
        }
    });
    // So does the question whether a save may overwrite changes made on disk.
    let asking_to_overwrite = crate::app::overwrite_prompt::question(s);
    let mounted_overwrite_focus = overwrite_dialog_focus.clone();
    cx.use_effect(asking_to_overwrite, move || {
        if asking_to_overwrite.is_some() {
            mounted_overwrite_focus.focus();
        }
    });
    // The trust question takes keyboard focus the same way, again for each folder
    // it is asked about in turn.
    // A link for an extension asks the user, with the focus on Cancel, for each in turn.
    let link_prompt_key = s.editor.deeplinks.prompt_key();
    let mounted_link_focus = link_dialog_focus.clone();
    cx.use_effect(link_prompt_key, move || {
        if link_prompt_key.is_some() {
            mounted_link_focus.focus();
        }
    });
    let asking_about = crate::app::trust_prompt::question(s);
    let mounted_trust_focus = trust_dialog_focus.clone();
    cx.use_effect(asking_about.clone(), move || {
        if asking_about.is_some() {
            mounted_trust_focus.focus();
        }
    });
    let mounted_create_focus = explorer_create_input_focus.clone();
    let finished_create_focus = editor_focus.clone();
    let pending_tree_state = state.clone();
    let pending_tree_application = application.as_ref().clone();
    cx.use_effect(editing_explorer_entry, move || {
        if editing_explorer_entry {
            mounted_create_focus.focus();
        } else {
            if pending_tree_state.get().explorer.model.pending_refresh() {
                crate::app::file_watcher::refresh_async(
                    pending_tree_state.clone(),
                    pending_tree_application,
                );
            }
            finished_create_focus.focus();
        }
    });
}

pub(super) fn toast_timer(cx: &mut RenderCx<'_, '_>, core: &Core, s: &AppState) {
    let state = core.state.clone();
    // Each toast id gets its own timer; a newer toast restarts it, and
    // `dismiss_toast` ignores a timer that outlived its toast.
    let toast_timer = s.chrome.toast.as_ref().map(|toast| (toast.id, toast.kind));
    let toast_state = state.clone();
    cx.use_effect(toast_timer, move || {
        let (stop_sender, stop_receiver) = mpsc::channel::<()>();
        let worker = toast_timer.and_then(|(id, kind)| {
            thread::Builder::new()
                .name("loog-toast-timer".to_string())
                .spawn(move || {
                    if let Err(RecvTimeoutError::Timeout) =
                        stop_receiver.recv_timeout(kind.duration())
                    {
                        toast_state.try_update(|app| app.dismiss_toast(id));
                    }
                })
                .ok()
        });
        move || {
            let _ = stop_sender.send(());
            if let Some(worker) = worker {
                let _ = worker.join();
            }
        }
    });
}

pub(super) fn key_effects(cx: &mut RenderCx<'_, '_>, core: &Core, arr: &Arrangement, s: &AppState) {
    let state = core.state.clone();
    let terminal_cursor_blink = core.terminal_cursor_blink.clone();
    let terminal_visible = arr.m.terminal_visible;
    let active_visible_terminal = arr.m.active_visible_terminal;
    let key_env = arr.m.key_env.clone();
    // A key sequence waiting for its next keystroke times out after a pause;
    // each new keystroke bumps the sequence number and restarts the timer.
    let pending_timer = (!s.keymap.pending().is_empty()).then_some(s.keymap.generation());
    let pending_env = key_env.clone();
    cx.use_effect(pending_timer, move || {
        let stop = pending_timer.map(|seq| key_actions::start_pending_timer(pending_env, seq));
        move || {
            if let Some(stop) = stop {
                stop();
            }
        }
    });
    let keymap_state = state.clone();
    cx.use_effect((), move || {
        key_actions::reload_user_keymap(&keymap_state);
        let watcher = key_actions::watch_user_keymap(keymap_state);
        move || drop(watcher)
    });
    let vimrc_state = state.clone();
    cx.use_effect((), move || {
        crate::app::vimrc::reload(&vimrc_state);
        let watcher = crate::app::vimrc::watch(vimrc_state);
        move || drop(watcher)
    });
    let project_state = state.clone();
    cx.use_effect(s.explorer.model.roots().to_vec(), move || {
        project_state.update(|app| app.refresh_project_settings());
        || {}
    });
    let settings_state = state.clone();
    cx.use_effect((), move || {
        // The state already holds the file's values; this reports problems.
        key_actions::reload_user_settings(&settings_state);
        let watcher = key_actions::watch_user_settings(settings_state);
        move || drop(watcher)
    });
    // Restarts the daily checks when the setting changes.
    let check_for_updates = s.preferences.values().check_for_updates;
    let update_state = state.clone();
    cx.use_effect(check_for_updates, move || {
        crate::app::update::start(update_state, check_for_updates)
    });
    let blink_focused =
        s.terminal.ui.terminal_focused && s.preferences.values().terminal_cursor_blink;
    let blink_state = terminal_cursor_blink.clone();
    cx.use_effect(
        (terminal_visible, blink_focused, active_visible_terminal),
        move || terminal_effects::blink(blink_state, terminal_visible, blink_focused),
    );
}

/// Every effect that follows the frame's state, in the order they were first
/// written.
pub(super) fn install_effects(
    cx: &mut RenderCx<'_, '_>,
    core: &Core,
    focus: &Focuses,
    arr: &Arrangement,
    s: &AppState,
    scan_notifications: crate::infrastructure::ui_dispatch::LatestNotification<
        crate::app::git_poll::GitScanNotification,
    >,
) {
    observe_environment(cx, core, s);
    track_documents(cx, core, s);
    apply_display(core, arr, s);
    git_history(cx, core, s);
    watch_files(cx, core, s);
    poll_git(cx, core, s, scan_notifications);
    persist(cx, core, s);
    drawer_effects(cx, core, focus, arr, s);
    navigator_effect(cx, core, arr);
    external_drop(cx, core, focus, arr);
    tab_visibility(cx, core, arr, s);
    drag_scroll(cx, core, arr, s);
    selection_scroll(cx, core, s);
    terminal_starts(cx, core, arr, s);
    terminal_focus_effects(cx, focus, arr, s);
    hold_focuses(cx, focus, s);
    dialog_focuses(cx, core, focus, arr, s);
    toast_timer(cx, core, s);
    key_effects(cx, core, arr, s);
}
