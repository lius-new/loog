//! Application shell: composes legacy state and independently owned runtime.
//! Transaction boundaries remain in Workspace; feature migration follows R1.
use crate::ui::git::{
    branch_picker, clone as clone_repository, confirm as git_confirm, menu as git_menu,
    panel as git_panel, stash_switch,
};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use lgui::ApplicationHandle;
use lgui::core::{UiElement, UiEventKind, UiEventPayload, UiId};
use lgui::prelude::{
    Element, RenderCx, UiRect, VisualStyle, component, group, local_space_component,
};
use lgui::services::ServicesContextExt;
use lgui::window::{WindowFocusChanged, WindowPointerLeft};

use crate::app::key_actions::{self, KeyEnv, TerminalEnv};
use crate::app::state::{AppState, CloseContinuation, CloseRequest, MainSurface, TabDrop};
use crate::app::terminal_effects;
use crate::app::window as window_geometry;
use crate::app::workspace_session as workspace_persistence;
use crate::app::{layout_map, terminal_view as terminal};
use crate::domain::application_layout::{ApplicationLayout, Content};
use crate::features::git::GitStoreSnapshot;
use crate::infrastructure::settings_filesystem as settings_persistence;
use crate::ui::editor::view as editor_view;
use crate::ui::terminal::menu as terminal_tab_context_menu;
use crate::ui::theme;
use crate::ui::{tabs, toast};

pub fn app(cx: &mut RenderCx<'_, '_>) -> Element {
    // Pure caret composition frames keep the app's layout, text and hooks cached.
    component(cx.viewport(), |cx, _| {
        super::perf::stage("shell.render_app", || render_app(cx))
    })
}

fn render_app(cx: &mut RenderCx<'_, '_>) -> Element {
    lap("start");
    let runtime = cx
        .state_with(|| std::sync::Arc::new(super::runtime::AppRuntime::default()))
        .get();
    let state = crate::app::context::AppContext::detached(cx.state_with(AppState::restored))
        .with_runtime(&runtime);
    let git_store = cx.state_with(GitStoreSnapshot::default);
    // Never updated through `State`, so map changes never re-render the app.
    let terminal_drag_x = cx.signal(0.0_f32);
    let layout_map_store = cx
        .state_with(|| layout_map::MapStore::with_pointer_x(terminal_drag_x))
        .get();
    let layout_drag_pointer = cx.signal(lgui::core::Point::new(0.0, 0.0));
    let layout_visibility_drag = cx
        .state_with(|| super::layout_visibility::DragStore::new(layout_drag_pointer))
        .get();
    // The tree row under the pointer: a signal, so moving between rows re-renders nothing.
    let explorer_hover = cx.signal(None::<String>);
    let tab_drag_x = cx.signal(0.0_f32);
    let git_poll_control = runtime.git_poll_control();
    let terminal_tabs = cx.state_with(|| terminal_effects::restored(workspace_persistence::load()));
    let terminal_tabs = terminal_effects::bind(terminal_tabs, &runtime, &state);
    terminal_effects::install_owner(cx, &runtime, &state, &terminal_tabs);
    let terminal_cursor_blink = cx.state(true);
    let terminal_cursor_visible = terminal_cursor_blink.get();
    let terminal_tab_snapshot = terminal_tabs.get();
    let active_terminal_id = terminal_tab_snapshot.active_id();
    let terminal_controller = terminal_tab_snapshot
        .active()
        .map(|tab| tab.controller.clone());
    let application_context = cx.application();
    let application = application_context.resource::<ApplicationHandle>();
    let loading_state = state.clone();
    let loading_application = application.as_ref().clone();
    let loading_runtime = runtime.clone();
    let loading_clipboard = application_context.clipboard();
    let cache_hooks = application_context.memory().cache_hooks();
    #[cfg(debug_assertions)]
    {
        let (bench_state, bench_application) = (state.clone(), application.as_ref().clone());
        cx.use_effect((), move || {
            super::bench::start(bench_state, bench_application);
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
    crate::features::problems::set_counts(super::log_panel::counts(&state));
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
            .install_language_services(super::language_services::LanguageServices::new());
        loading_runtime.install_markdown(super::markdown_service::MarkdownService::new(
            loading_state.clone(),
            loading_application.clone(),
            loading_clipboard,
        ));
        loading_runtime.install_images(super::image_service::ImageService::new(
            loading_state.clone(),
            loading_application.clone(),
        ));
        loading_runtime.install_highlighter(super::syntax::Highlighter::new(
            loading_state.clone(),
            loading_application.clone(),
        ));
        // The first frame can precede service installation. Schedule another
        // projection so every visible pane can request its initial windows.
        loading_state
            .update(|app| app.editor.syntax_revision = app.editor.syntax_revision.wrapping_add(1));
        super::extensions::start(&loading_state, &loading_application, &loading_runtime);
        let restore = crate::app::workspace_restore::SessionRestore::new(
            loading_state.clone(),
            loading_application.clone(),
        );
        // Startup builds catalogs and the first retained scene, leaving allocator
        // scratch blocks behind. Release only those unused blocks off the UI thread.
        #[cfg(windows)]
        let startup_heap = super::ui_timer::background_after(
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
    let notification_state = state.clone();
    let notification_store = git_store.clone();
    let notification_application = application.as_ref().clone();
    let scan_notifications = cx
        .state_with(move || {
            crate::infrastructure::ui_dispatch::LatestNotification::new(
                notification_application,
                move |notification: super::git_poll::GitScanNotification| {
                    super::git_poll::deliver(
                        &notification_state,
                        &notification_store,
                        notification,
                    );
                },
            )
        })
        .get();
    let window_manager = application_context.windows();
    // Welcome, Workspace Home and the editor share one stable identity so
    // focus survives transitions between central surfaces.
    let main_surface_id = cx.use_stable_id();
    let editor_focus = cx.focus_handle(main_surface_id.clone());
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
                    super::deeplink::apply(&state, &git, batch);
                }
                crate::infrastructure::single_instance::activate_window();
                focus.focus();
            });
        })));
        super::deeplink::apply_pending(&startup_state, &startup_git);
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
    let terminal_id = cx.use_stable_id();
    let terminal_focus = cx.focus_handle(terminal_id.clone());
    let clone_input_id = cx.use_stable_id();
    let clone_input_focus = cx.focus_handle(clone_input_id.clone());
    let explorer_create_input_id = cx.use_stable_id();
    let explorer_create_input_focus = cx.focus_handle(explorer_create_input_id.clone());
    let commit_input_id = cx.use_stable_id();
    let commit_input_focus = cx.focus_handle(commit_input_id.clone());
    let branch_picker_input_id = cx.use_stable_id();
    let branch_picker_input_focus = cx.focus_handle(branch_picker_input_id.clone());
    let palette_input_id = cx.use_stable_id();
    let palette_input_focus = cx.focus_handle(palette_input_id.clone());
    let stash_switch_id = cx.use_stable_id();
    let stash_switch_focus = cx.focus_handle(stash_switch_id.clone());
    let git_confirm_id = cx.use_stable_id();
    let git_confirm_focus = cx.focus_handle(git_confirm_id.clone());
    let git_tag_input_focus = cx.focus_handle(UiId::new(git_confirm::TAG_INPUT_ID));
    let close_dialog_id = cx.use_stable_id();
    let close_dialog_focus = cx.focus_handle(close_dialog_id.clone());
    let trust_dialog_id = cx.use_stable_id();
    let trust_dialog_focus = cx.focus_handle(trust_dialog_id.clone());
    let link_dialog_id = cx.use_stable_id();
    let link_dialog_focus = cx.focus_handle(link_dialog_id.clone());
    let highlight_menu_input_id = cx.use_stable_id();
    let highlight_menu_input_focus = cx.focus_handle(highlight_menu_input_id.clone());
    let keymap_search_id = cx.use_stable_id();
    let keymap_search_focus = cx.focus_handle(keymap_search_id.clone());
    let extensions_search_id = cx.use_stable_id();
    let extensions_search_focus = cx.focus_handle(extensions_search_id.clone());
    let search_query_id = cx.use_stable_id();
    let search_query_focus = cx.focus_handle(search_query_id.clone());
    let search_include_id = cx.use_stable_id();
    let search_include_focus = cx.focus_handle(search_include_id.clone());
    let search_exclude_id = cx.use_stable_id();
    let search_exclude_focus = cx.focus_handle(search_exclude_id.clone());
    let search_results_id = cx.use_stable_id();
    let search_results_focus = cx.focus_handle(search_results_id.clone());
    let vp = cx.viewport();
    let w = vp.width();
    let h = vp.height();
    window_geometry::observe_viewport(w, h);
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
                    app.keymap.clear_pending();
                    app.editor.modifiers = lgui::core::KeyModifiers::default();
                    let split_drag = app.editor.diff_split.drag.take().is_some()
                        | app.terminal.ui.terminal_split_drag.take().is_some()
                        | app.layout.application_sash_drag.take().is_some();
                    let terminal_scrollbar =
                        app.terminal.ui.terminal_scrollbar_drag.take().is_some()
                            | app.terminal.ui.hovered_terminal.take().is_some();
                    app.editor.images.drag = None;
                    crate::app::editor::finish_scrollbar_drag(app)
                        | super::tabs::cancel_pointer_interaction(app)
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
                changed |= std::mem::take(&mut app.log_panel.hovered);
                changed |= app.terminal.ui.hovered_terminal.take().is_some();
                let outline = &mut app.editor.language.outline;
                changed |= std::mem::take(&mut outline.pointer_inside);
                changed |= outline.hovered.take().is_some();
                changed
            });
        }
    });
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
                        super::close_dialog::finish(state, next, &windows, None);
                    },
                );
            }
        }
    });
    cx.use_effect((), || {
        window_geometry::remember_native_window();
        || {}
    });

    // Snapshot toggles for this frame.
    let content_area = UiRect::new(
        0.0,
        theme::TITLEBAR_H,
        w.max(1.0),
        (h - theme::STATUS_H).max(theme::TITLEBAR_H + 1.0),
    );
    let session_ids = terminal_tab_snapshot
        .tabs()
        .iter()
        .map(|t| t.id)
        .collect::<Vec<_>>();
    let session_groups = terminal_tab_snapshot
        .tabs()
        .iter()
        .map(|t| (t.id, t.group_id))
        .collect::<Vec<_>>();
    state.try_update(|app| {
        let visible = super::layout_map::visibility(app);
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
    let s = state.get();
    crate::features::output::hub().observe(matches!(
        s.log_panel_visible(),
        Some(crate::ui::terminal::state::PanelTab::Output)
    ));
    let environment_git_state = state.clone();
    cx.use_effect((), move || {
        super::environment_git::install(environment_git_state)
    });
    let editing_key = s
        .workspace
        .documents
        .iter()
        .filter(|(_, d)| d.is_text())
        .map(|(&id, d)| {
            (
                id,
                d.incarnation,
                super::editing::effective(&s, id),
                d.buffer.options().clone(),
                d.buffer.chosen_line_ending(),
            )
        })
        .collect::<Vec<_>>();
    let editing_state = state.clone();
    cx.use_effect(editing_key, move || {
        editing_state.try_update(super::editing::configure_all);
        || {}
    });
    if let Some(markdown) = runtime.markdown() {
        markdown.sync(&s);
    }
    if let Some(images) = runtime.images() {
        images.sync(&s);
    }
    let syntax_runtime = runtime.clone();
    let syntax_open = s.workspace.ordered_documents();
    cx.use_effect(syntax_open.clone(), move || {
        if let Some(highlighter) = syntax_runtime.highlighter() {
            highlighter.worker.retain(syntax_open);
        }
        || {}
    });
    layout_map::refresh(&s, &layout_map_store, content_area, session_ids.clone());
    let display_theme = super::palette::display_theme(&s);
    theme::set(display_theme);
    crate::ui::fonts::set(
        &s.preferences.values().editor_font,
        &s.preferences.values().terminal_font,
    );
    let editor_layout = crate::app::workspace_commands::saved_app_editor_layout(&s);
    let git_roots = s.explorer.model.roots().to_vec();
    let git_scan_roots = super::git_poll::scan_roots(&s);
    let git_target = super::git_poll::poll_target(&s);
    // Keep the history of the active repository's HEAD while it is shown.
    let history_key = super::git_poll::history_key(&s, &git_store.get());
    let history_file = super::git_poll::history_file(&s, &git_store.get());
    let history_state = state.clone();
    let history_query_focus =
        cx.focus_handle(UiId::new(crate::ui::git::workbench::HISTORY_QUERY_ID));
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
    // Switching tabs only retargets line decorations; the poller keeps running.
    let git_poll = git_poll_control.clone();
    let poll_target = git_poll.clone();
    cx.use_effect(git_target.clone(), move || {
        poll_target.set_target(git_target);
        || {}
    });
    cx.use_effect(git_scan_roots.clone(), move || {
        let handle = super::git_poll::start(git_scan_roots, git_poll, move |notification| {
            scan_notifications.send(notification)
        });
        move || drop(handle)
    });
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
    terminal_effects::install_save(cx, &terminal_tabs, &s);
    let show_drawer = s.drawer.visible;
    let search_key = crate::app::search::key(&s);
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
    let settings = s.settings();
    let text_windows = application_context.windows();
    let text_rendering = theme::text_rendering(display_theme);
    cx.use_effect(text_rendering, move || {
        text_windows.set_text_rendering("loog", text_rendering);
        || {}
    });
    let scale_windows = application_context.windows();
    cx.use_effect(settings.ui_scale, move || {
        scale_windows.set_scale_preference(window_geometry::scale_preference(settings.ui_scale));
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
    let show_clone_dialog = s.git.ui.clone_visible;
    let editing_explorer_entry = s.explorer.model.create_request().is_some()
        || s.explorer.model.rename_request().is_some()
        || s.explorer.resources.edit.is_some();

    // ---- Region layout ------------------------------------------------
    let titlebar_rect = UiRect::new(0.0, 0.0, w, theme::TITLEBAR_H);
    let statusbar_rect = UiRect::new(0.0, h - theme::STATUS_H, w, h);
    let application_layout = s.layout.application_layout.as_ref().unwrap();
    let layout_visibility = layout_map::visibility(&s);
    let application_snapshot = application_layout.snapshot(content_area.into(), layout_visibility);
    let source_control_left = s.source_control.visible;
    // Each pane is a tab strip above its surface; the focused pane's rects
    // drive the editor-wide handlers (selection auto-scroll, menus, keys).
    let editor_region = application_layout
        .content_rect(&application_snapshot, &Content::Editor)
        .map(UiRect::from);
    let editor_visible = editor_region.is_some();
    let editor_region = editor_region.unwrap_or(content_area);
    let default_terminal_region = application_layout.default_terminal_region();
    let dock_rect = application_snapshot
        .regions
        .iter()
        .find(|(region, _, _)| Some(*region) == default_terminal_region)
        .map(|(_, _, rect)| UiRect::from(*rect));
    // History uses the same dock as terminals. With no sessions, reserve it
    // below the editor without manufacturing or starting a shell.
    let (editor_area, fallback_commits_rect) = if s.dock_other_visible() && dock_rect.is_none() {
        crate::ui::git::workbench::split(editor_region, true, Some(s.terminal_chrome.terminal_h))
    } else {
        (editor_region, None)
    };
    let git_panel_rect = s
        .git_panel_visible()
        .then(|| dock_rect.or(fallback_commits_rect))
        .flatten();
    // The navigator replaces the stash, worktree and tag tabs, so the log is the
    // one tab left and must be what loads.
    let navigator = git_panel_rect
        .is_some_and(|rect| rect.width() >= crate::ui::git::workbench::BRANCHES_MIN_W);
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
    let focused_pane = s.workspace.active_pane();
    let pane_rects: Vec<_> = if editor_visible {
        s.workspace
            .layout()
            .layout(editor_area.into())
            .into_iter()
            .map(|(pane, rect)| (pane, UiRect::from(rect)))
            .collect()
    } else {
        vec![]
    };
    // A pane that shows only the welcome page or the workspace home has no tabs, so it gets no
    // strip either: its surface starts right under the title bar.
    let strip_drawn = |pane| {
        !matches!(
            s.pane_surface(pane),
            MainSurface::Welcome | MainSurface::WorkspaceHome
        )
    };
    let strips = pane_rects
        .iter()
        .map(|(pane, rect)| (*pane, pane_strip_rect(*rect, strip_drawn(*pane))))
        .collect::<Vec<_>>();
    let bodies = pane_rects
        .iter()
        .map(|(pane, rect)| (*pane, pane_body_rect(*rect, strip_drawn(*pane))))
        .collect::<Vec<_>>();
    let regions = pane_rects
        .iter()
        .map(|(pane, rect)| tabs::PaneRegion {
            pane: *pane,
            strip: pane_strip_rect(*rect, strip_drawn(*pane)),
            body: pane_body_rect(*rect, strip_drawn(*pane)),
        })
        .collect::<Vec<_>>();
    let focused_rect = pane_rects
        .iter()
        .find(|(pane, _)| *pane == focused_pane)
        .map_or(editor_area, |(_, rect)| *rect);
    let code_rect = pane_body_rect(focused_rect, strip_drawn(focused_pane));
    let external_drop_state = state.clone();
    let external_drop_focus = editor_focus.clone();
    let external_drop_application = application.as_ref().clone();
    let external_drop_panes = pane_rects.clone();
    cx.use_effect(pane_rects.clone(), move || {
        let cleanup = crate::infrastructure::file_drop::install(w, move |paths, (x, y)| {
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
                        || app.git.ui.confirm.is_some()
                        || app.git.ui.clone_visible
                        || app.git.ui.stash_switch.is_some()
                    {
                        return false;
                    }
                    let paths = paths.into_iter().filter(|path| !path.is_dir()).collect();
                    opened = super::file_loading::request_files(app, pane, paths, loader.as_ref());
                    opened
                });
                if opened {
                    focus.focus();
                }
            });
        });
        cleanup
    });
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
                    super::tabs::active_visible_scroll(*strip, &snapshot, *pane),
                )
            })
            .collect::<Vec<_>>();
        tab_visibility_state.try_update(move |app| {
            let mut changed = false;
            for (pane, scroll) in desired {
                if (super::tabs::tab_scroll_x(app, pane) - scroll).abs() > f32::EPSILON {
                    app.editor.tabs.tab_scroll.insert(pane, scroll);
                    changed = true;
                }
            }
            changed
        });
        || {}
    });
    let source_control_rect = application_layout
        .content_rect(&application_snapshot, &Content::Git)
        .map(UiRect::from)
        .unwrap_or_default();
    let explorer_rect = application_layout
        .content_rect(&application_snapshot, &Content::Files)
        .map(UiRect::from)
        .unwrap_or_default();
    // The drawer stacks the file tree over the Search and Outline sections.
    let super::drawer_layout::Stack {
        tree: explorer_tree_rect,
        search: search_rect,
        outline: outline_rect,
    } = super::drawer_layout::stack(explorer_rect, &s.drawer);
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
    let active_visible_terminal = active_terminal_id.filter(|id| {
        application_layout.terminal_visible(*id, layout_visibility)
            && (!s.dock_other_visible()
                || application_layout.terminal_region(*id) != default_terminal_region)
    });
    let terminal_visible = active_visible_terminal.is_some();
    cx.use_effect(terminal_start_key, move || {
        terminal_effects::start_visible(terminal_starts, terminal_cwd, terminal_start_application)
    });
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
    // The close confirmation takes keyboard focus while open so Enter/Esc go
    // to the dialog rather than the editor; it hands focus back on resolve.
    let showing_close_request = s.editor.close_request.is_some();
    let mounted_close_focus = close_dialog_focus.clone();
    cx.use_effect(showing_close_request, move || {
        if showing_close_request {
            mounted_close_focus.focus();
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
    let asking_about = super::trust_prompt::question(&s);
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
    let key_env = KeyEnv {
        state: state.clone(),
        git_store: git_store.clone(),
        application: application_context.clone(),
        editor_focus: editor_focus.clone(),
        editor_rect: code_rect,
        terminal: Some(TerminalEnv {
            tabs: terminal_tabs.clone(),
            focus: terminal_focus.clone(),
            controller: terminal_controller.clone(),
        }),
    };
    // A key sequence waiting for its next keystroke times out after a pause;
    // each new keystroke bumps the sequence number and restarts the timer.
    let pending_timer = (!s.keymap.pending().is_empty()).then_some(s.keymap.pending_seq());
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
        super::update::start(update_state, check_for_updates)
    });
    let blink_focused =
        s.terminal.ui.terminal_focused && s.preferences.values().terminal_cursor_blink;
    let blink_state = terminal_cursor_blink.clone();
    cx.use_effect(
        (terminal_visible, blink_focused, active_visible_terminal),
        move || terminal_effects::blink(blink_state, terminal_visible, blink_focused),
    );

    // ---- Root (global shortcut listener) ------------------------------
    let layout_view = super::layout_visibility::binding(
        &state,
        &terminal_tabs,
        &layout_visibility_drag,
        content_area,
        (
            editor_focus.clone(),
            terminal_focus.clone(),
            terminal_tabs.clone(),
        ),
    );
    let layout_anchor = crate::ui::titlebar::layout_toggle_rect(titlebar_rect);
    let mut root = crate::ui::layout_visibility::attach(
        window_root(vp),
        vp,
        layout_anchor,
        layout_view.clone(),
    );
    root = layout_map::attach(
        root,
        state.clone(),
        layout_map_store.clone(),
        terminal_tabs.clone(),
        content_area,
        terminal_focus.clone(),
    );
    for kind in [UiEventKind::KeyDown, UiEventKind::KeyUp] {
        let modifiers_state = state.clone();
        root = root.on_event_capture(kind, move |_, payload| {
            if let UiEventPayload::Keyboard { event } = payload {
                modifiers_state.try_update(|app| {
                    let mut modifiers = event.modifiers;
                    // Winit can report the modifier transition after the key event itself.
                    if event.key == lgui::core::LogicalKey::Named(lgui::core::NamedKey::Shift) {
                        modifiers.set(
                            lgui::core::KeyModifiers::SHIFT,
                            event.state == lgui::core::KeyState::Down,
                        );
                    }
                    if event.key == lgui::core::LogicalKey::Named(lgui::core::NamedKey::Control) {
                        modifiers.set(
                            lgui::core::KeyModifiers::CONTROL,
                            event.state == lgui::core::KeyState::Down,
                        );
                    }
                    let changed = app.editor.modifiers != modifiers;
                    app.editor.modifiers = modifiers;
                    changed
                });
            }
        });
    }
    // Every bound key resolves here, in the capture phase, before the focused
    // element sees it (see `key_actions`).
    root = key_actions::attach(root, key_env.clone());

    // Each visible terminal split reveals its own scrollbar on pointer entry.
    let terminal_hover_sessions = application_snapshot
        .regions
        .iter()
        .flat_map(|(region, content, rect)| {
            if s.dock_other_visible() && Some(*region) == default_terminal_region {
                return Vec::new();
            }
            let Content::Terminal { tabs, active } = content else {
                return Vec::new();
            };
            let sessions = terminal_tab_snapshot
                .region_view(tabs, *active)
                .active_group();
            let weights = sessions
                .iter()
                .map(|session| session.width_weight)
                .collect::<Vec<_>>();
            let rects = crate::ui::terminal::view::weighted_pane_rects((*rect).into(), &weights);
            sessions
                .into_iter()
                .zip(rects)
                .map(|(session, rect)| (session.id, rect))
                .collect::<Vec<_>>()
        })
        .collect();
    root = crate::ui::terminal::view::track_hover(
        root,
        terminal::binding(&state, &terminal_tabs, &application).0,
        terminal_hover_sessions,
    );

    // Output and Problems fade their scrollbar when the pointer leaves the list.
    root = super::log_panel::track_hover(
        root,
        &state,
        s.log_panel_visible()
            .and(dock_rect.or(fallback_commits_rect))
            .map(|dock| UiRect::new(dock.left, dock.top + theme::TABS_H, dock.right, dock.bottom)),
    );

    // Track the whole drawer at the root so moving into sibling regions or
    // overlays hides its scrollbar immediately.
    let st_hover = state.clone();
    let st_hover_row = explorer_hover.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |_ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let hovered = show_drawer && explorer_tree_rect.contains(pointer.point);
            if !hovered {
                st_hover_row.set(None);
            }
            st_hover.try_update(move |app| {
                let changed = app.explorer.ui.hovered != hovered;
                app.explorer.ui.hovered = hovered;
                changed
            });
        }
    });

    // The Outline section shows its scrollbar on the same terms.
    let outline_drawer = show_drawer && s.drawer.outline_open;
    let st_outline_hover = state.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |_ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let inside = outline_drawer && outline_rect.contains(pointer.point);
            st_outline_hover.try_update(move |app| {
                let ui = &mut app.editor.language.outline;
                let changed = ui.pointer_inside != inside || (!inside && ui.hovered.is_some());
                ui.pointer_inside = inside;
                if !inside {
                    ui.hovered = None;
                }
                changed
            });
        }
    });

    // Keep Source Control's overlay scrollbar behavior aligned with Explorer:
    // it is visible while the pointer is inside the drawer or while its thumb
    // is being dragged.
    let st_git_hover = state.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |_ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let hovered = (source_control_left && source_control_rect.contains(pointer.point))
                || git_panel_rect.is_some_and(|rect| rect.contains(pointer.point));
            st_git_hover.try_update(move |app| {
                let mut changed = app.git.ui.hovered != hovered;
                app.git.ui.hovered = hovered;
                if !hovered && app.git.ui.scroll_hover.take().is_some() {
                    changed = true;
                }
                // Leaving the drawer drops its row hover; the drawer only
                // tracks moves inside itself.
                if !hovered && app.git.ui.hover.is_some() {
                    app.git.ui.hover = None;
                    app.git.ui.clear_hover_cards();
                    changed = true;
                }
                changed
            });
        }
    });

    let st_editor_hover = state.clone();
    let hover_bodies = bodies.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |_ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            let hovered = hover_bodies
                .iter()
                .find(|(_, rect)| rect.contains(pointer.point))
                .map(|(pane, _)| *pane);
            st_editor_hover.try_update(move |app| {
                let mut changed = app.editor.editor_hovered != hovered
                    || (hovered.is_none()
                        && (app.chrome.welcome_hover.is_some()
                            || app.chrome.workspace_home_hover.is_some()));
                app.editor.editor_hovered = hovered;
                // A pane's gutter only sees moves inside it; drop its hover
                // once the pointer leaves the pane.
                if app
                    .editor
                    .editor_gutter_hover
                    .is_some_and(|(pane, _)| Some(pane) != hovered)
                {
                    app.editor.editor_gutter_hover = None;
                    changed = true;
                }
                if app
                    .editor
                    .editor_diagnostic_hover
                    .as_ref()
                    .is_some_and(|(pane, _)| Some(*pane) != hovered)
                {
                    app.editor.editor_diagnostic_hover = None;
                    changed = true;
                }
                if hovered.is_none() {
                    app.chrome.welcome_hover = None;
                    app.chrome.workspace_home_hover = None;
                }
                changed
            });
        }
    });

    // Pressing anywhere in a pane focuses it before the pressed element reacts,
    // so surface handlers can keep acting on the active pane. Open overlays
    // keep focus where it is: their actions target the pane they opened for.
    let st_pane_focus = state.clone();
    let focus_panes = pane_rects.clone();
    root = root.on_event_capture(UiEventKind::PointerDown, move |_ctx, payload| {
        if let UiEventPayload::PointerDown { pointer, .. } = payload
            && let Some(pane) = focus_panes
                .iter()
                .find(|(_, rect)| rect.contains(pointer.point))
                .map(|(pane, _)| *pane)
        {
            st_pane_focus.try_update(move |app| {
                let overlay = app.layout.visibility_popup.is_some()
                    || app.editor.menu.is_some()
                    || app.explorer.ui.menu.is_some()
                    || app.editor.tabs.tab_context_menu.is_some()
                    || app.terminal.ui.terminal_tab_context_menu.is_some()
                    || app.terminal.ui.terminal_workspace_picker.is_some()
                    || app.git.ui.branch_picker.is_some()
                    || app.palette.visible
                    || app.highlight_menu.visible
                    || app.git.ui.stash_switch.is_some()
                    || app.git.ui.menu.is_some()
                    || app.git.ui.confirm.is_some()
                    || app.editor.close_request.is_some()
                    || app.git.ui.clone_visible;
                !overlay && app.workspace.activate_pane(pane)
            });
        }
    });

    root = super::tabs::track_pointer(root, &state, &regions, tab_drag_x.clone());

    // A release that never arrived must not drop a stale file on the next
    // click; a file row press records a fresh drag after this runs.
    let st_stale_file_drag = state.clone();
    root = root.on_event_capture(UiEventKind::PointerDown, move |_ctx, _payload| {
        st_stale_file_drag.try_update(|app| {
            let local = app.editor.tabs.file_drag.take().is_some();
            let provided = app.explorer.ui.pressed_resource.take().is_some();
            local || provided
        });
    });
    // A drawer file press becomes a drag into the editor once it moves;
    // its release either opens it like a click or drops it on a pane.
    let st_file_drag = state.clone();
    let file_drag_regions = regions.clone();
    root = root.on_event_capture(UiEventKind::PointerDrag, move |_ctx, payload| {
        if let UiEventPayload::PointerDrag { pointer } = payload {
            st_file_drag.try_update(|app| {
                super::tabs::update_file_drag(
                    app,
                    &file_drag_regions,
                    pointer.point.x,
                    pointer.point.y,
                )
            });
        }
    });
    let st_file_drop = state.clone();
    let file_drop_store = git_store.clone();
    let file_drop_focus = editor_focus.clone();
    root = root.on_event_capture(UiEventKind::PointerUp, move |_ctx, _payload| {
        if crate::app::explorer::finish_drawer_file_drag(&st_file_drop, file_drop_store.get()) {
            file_drop_focus.focus();
        }
    });

    // Keep editor scrollbar drags alive while the pointer is anywhere in the
    // window. Relying only on the narrow thumb/track as the drag source makes
    // the interaction fragile once the pointer leaves that hit region.
    let st_editor_scrollbar_drag = state.clone();
    root = root.on_event_capture(UiEventKind::PointerMove, move |_ctx, payload| {
        if let UiEventPayload::PointerMove { pointer } = payload {
            st_editor_scrollbar_drag.try_update(|app| {
                if app.editor.images.drag.is_some() {
                    return super::image_preview::drag(app, pointer.point.x, pointer.point.y);
                }
                if app.main_surface() == MainSurface::Diff {
                    crate::app::diff_view::drag_scrollbars(
                        app,
                        code_rect,
                        pointer.point.x,
                        pointer.point.y,
                    )
                } else {
                    crate::app::editor::drag_scrollbars(
                        app,
                        code_rect,
                        pointer.point.x,
                        pointer.point.y,
                    )
                }
            });
        }
    });
    // A press that began in a file preview goes on after the pointer leaves it, even
    // out of the window, so dragging a scrollbar or a selection does not stop at an edge.
    // A plain move is only reported over an element that takes hover, while a drag is
    // reported for as long as the press lasts, wherever the pointer is.
    let st_preview_move = state.clone();
    root = root.on_event_capture(UiEventKind::PointerDrag, move |_ctx, payload| {
        if let UiEventPayload::PointerDrag { pointer } = payload {
            super::file_preview::follow_press(
                &st_preview_move,
                pointer.point.x,
                pointer.point.y,
                false,
            );
        }
    });
    let st_preview_up = state.clone();
    root = root.on_event_capture(UiEventKind::PointerUp, move |_ctx, payload| {
        // Whatever the button, the press ends; where the pointer is comes from the last move.
        let (x, y) = match payload {
            UiEventPayload::PointerUp { pointer, .. } => (pointer.point.x, pointer.point.y),
            _ => return,
        };
        super::file_preview::follow_press(&st_preview_up, x, y, true);
    });
    let st_editor_scrollbar_up = state.clone();
    root = root.on_event_capture(UiEventKind::PointerUp, move |_ctx, _payload| {
        st_editor_scrollbar_up.try_update(|app| {
            let image = app.editor.images.drag.take().is_some();
            crate::app::editor::finish_scrollbar_drag(app) || image
        });
    });

    // ---- Compose chrome (back-to-front) -------------------------------
    // The title bar is its own component: a hover or other local change elsewhere re-renders
    // only that component and reuses this output. An application state change dirties this
    // component and forces it to render again.
    root = root.child({
        let state = state.clone();
        component(titlebar_rect, move |_cx, &titlebar_rect| {
            super::chrome::title(titlebar_rect, state.clone())
        })
    });

    for (&(pane, strip), &(_, body)) in strips.iter().zip(bodies.iter()) {
        // Only the focused pane's surface carries the focusable id, so
        // keyboard and IME input always reach the focused pane.
        let surface_id = if pane == focused_pane {
            main_surface_id.clone()
        } else {
            UiId::owned(format!("pane-surface-{}", pane.get()))
        };
        root = root.child(match s.pane_surface(pane) {
            MainSurface::Settings => super::settings::render(body, state.clone()),
            MainSurface::Keymap => super::keymap_view::render(
                body,
                state.clone(),
                keymap_search_id.clone(),
                keymap_search_focus.clone(),
            ),
            MainSurface::Extensions => super::extensions_view::render(
                pane,
                body,
                state.clone(),
                extensions_search_id.clone(),
                extensions_search_focus.clone(),
            ),
            MainSurface::Diff => crate::app::diff_view::render(
                pane,
                body,
                state.clone(),
                super::git_view::binding(&state, &git_store),
                surface_id,
                editor_focus.clone(),
                super::editor_view::binding(state.clone(), git_store.clone(), pane, body),
            ),
            MainSurface::Markdown => super::markdown_view::render(
                pane,
                body,
                state.clone(),
                surface_id,
                editor_focus.clone(),
                application_context.clipboard(),
            ),
            MainSurface::Image => super::image_preview::render(
                pane,
                body,
                state.clone(),
                surface_id,
                editor_focus.clone(),
            ),
            MainSurface::FilePreview => super::file_preview::render(
                pane,
                body,
                state.clone(),
                surface_id,
                editor_focus.clone(),
            ),
            MainSurface::Editor => editor_view::render(
                pane,
                body,
                super::editor_view::binding(state.clone(), git_store.clone(), pane, body),
                surface_id,
                editor_focus.clone(),
            ),
            MainSurface::Empty => {
                if let Some(error) = s.workspace.pane_open_error(pane) {
                    let activate = state.clone();
                    let focus = editor_focus.clone();
                    crate::ui::file_error::render(body, error, surface_id)
                        .event_policy(lgui::core::EventPolicy::INTERACTIVE)
                        .on_click(move || {
                            activate.update(|app| {
                                app.workspace.activate_pane(pane);
                            });
                            focus.focus();
                        })
                } else {
                    Element::new(move |_cx| {
                        UiElement::panel(surface_id, body, VisualStyle::filled(theme::c().bg))
                    })
                }
            }
            MainSurface::WorkspaceHome => super::chrome::workspace_home(
                body,
                state.clone(),
                surface_id,
                editor_focus.clone(),
                terminal_focus.clone(),
                terminal_tabs.clone(),
            ),
            MainSurface::Welcome => {
                super::chrome::welcome(body, state.clone(), surface_id, editor_focus.clone())
            }
        });
        // The surface's fractional top edge must not paint over the tab border. A pane with no
        // strip has no tab border to protect.
        if strip.height() > 0.0 {
            root = root.child({
                let (state, editor_focus) = (state.clone(), editor_focus.clone());
                component((pane, strip), move |_cx, &(pane, strip)| {
                    super::tabs::render(pane, strip, state.clone(), editor_focus.clone())
                })
            });
        }
    }
    if editor_visible {
        for sash in s.workspace.layout().sashes(editor_area.into()) {
            root = root.child(super::pane_chrome::render(sash, state.clone()));
        }
    }
    if let Some(rect) = fallback_commits_rect {
        if let Some(tab) = s.log_panel_visible() {
            root = root.child(super::log_panel::render(
                rect,
                tab,
                state.clone(),
                terminal_tabs.clone(),
                editor_focus.clone(),
                terminal_focus.clone(),
                application.clone(),
                None,
                editor_region.height(),
                editor_area,
            ));
        } else {
            let (state, terminal_tabs, git_store, application) = (
                state.clone(),
                terminal_tabs.clone(),
                git_store.clone(),
                application.clone(),
            );
            let (editor_focus, terminal_focus, history_query_focus) = (
                editor_focus.clone(),
                terminal_focus.clone(),
                history_query_focus.clone(),
            );
            let max_height = editor_region.height();
            root = root.child(local_space_component(rect, move |_cx, local| {
                terminal::render_commits(
                    local,
                    state,
                    terminal_tabs,
                    git_store,
                    editor_focus,
                    terminal_focus,
                    application,
                    None,
                    max_height,
                    history_query_focus,
                )
            }));
        }
    }
    if source_control_left {
        let (state, git_store, editor_focus) =
            (state.clone(), git_store.clone(), editor_focus.clone());
        root = root.child(local_space_component(source_control_rect, move |_cx, local| {
            git_panel::render(
                local,
                super::git_view::binding(&state, &git_store),
                git_store.into(),
                editor_focus,
                commit_input_focus,
                commit_input_id,
            )
        }));
    }
    let explorer_services = super::explorer_view::Services {
        application: application_context.clone(),
        editor_focus: editor_focus.clone(),
        terminal_tabs: terminal_tabs.clone(),
        hover: explorer_hover.clone(),
        tree_focus: cx.focus_handle(UiId::new("explorer-tree")),
    };
    if show_drawer {
        root = root.child({
            let (state, git_store, services) =
                (state.clone(), git_store.clone(), explorer_services.clone());
            let (input_id, input_focus) = (
                explorer_create_input_id.clone(),
                explorer_create_input_focus.clone(),
            );
            component(explorer_tree_rect, move |_cx, &explorer_rect| {
                super::explorer_view::render(
                    explorer_rect,
                    &state,
                    &git_store,
                    &services,
                    crate::ui::explorer::commands::EditInput {
                        id: input_id.clone(),
                        focus: input_focus.clone(),
                    },
                )
            })
        });
        root = root.child(super::search::render(
            search_rect,
            explorer_rect,
            state.clone(),
            application.as_ref().clone(),
            editor_focus.clone(),
            code_rect,
            crate::ui::search::view::Inputs {
                ids: [search_query_id, search_include_id, search_exclude_id],
                focus: [
                    search_query_focus,
                    search_include_focus,
                    search_exclude_focus,
                ],
                results_id: search_results_id,
                results_focus: search_results_focus,
            },
        ));
        root = root.child(super::outline_view::render(
            outline_rect,
            explorer_rect,
            &state,
            code_rect,
        ));
    }

    for (region, content, rect) in &application_snapshot.regions {
        if !matches!(content, Content::Terminal { .. }) {
            continue;
        }
        if let Some(tab) = s.log_panel_visible()
            && Some(*region) == default_terminal_region
        {
            root = root.child(super::log_panel::render(
                (*rect).into(),
                tab,
                state.clone(),
                terminal_tabs.clone(),
                editor_focus.clone(),
                terminal_focus.clone(),
                application.clone(),
                Some(*region),
                editor_region.height(),
                editor_region,
            ));
            continue;
        }
        if s.git_panel_visible() && Some(*region) == default_terminal_region {
            let (state, terminal_tabs, git_store, application) = (
                state.clone(),
                terminal_tabs.clone(),
                git_store.clone(),
                application.clone(),
            );
            let (editor_focus, terminal_focus, history_query_focus) = (
                editor_focus.clone(),
                terminal_focus.clone(),
                history_query_focus.clone(),
            );
            let (region, max_height) = (*region, editor_region.height());
            root = root.child(local_space_component((*rect).into(), move |_cx, local| {
                terminal::render_commits(
                    local,
                    state,
                    terminal_tabs,
                    git_store,
                    editor_focus,
                    terminal_focus,
                    application,
                    Some(region),
                    max_height,
                    history_query_focus,
                )
            }));
            continue;
        }
        root = root.child(terminal::render_region(
            (*rect).into(),
            state.clone(),
            layout_map_store.clone(),
            editor_focus.clone(),
            terminal_focus.clone(),
            terminal_id.clone(),
            terminal_tabs.clone(),
            application.clone(),
            terminal_cursor_visible,
            *region,
        ));
    }
    for divider in &application_snapshot.dividers {
        root = root.child(layout_map::render_divider(divider.clone(), state.clone()));
    }

    root = root.child({
        let (state, git_store) = (state.clone(), git_store.clone());
        component(
            (statusbar_rect, s.git.model.diff_loading().is_some()),
            move |_cx, &(statusbar_rect, diff_loading)| {
                let app = state.get();
                let manage = crate::ui::git::badge::Manage {
                    open: app
                        .chrome
                        .menu
                        .is_some_and(|open| open.kind == super::action_menu::Kind::Manage),
                    attention: super::extensions_view::needs_attention(&state),
                    press: {
                        let state = state.clone();
                        std::sync::Arc::new(move || {
                            state.update(|app| {
                                super::action_menu::toggle(app, super::action_menu::Kind::Manage)
                            })
                        })
                    },
                };
                let leading_state = state.clone();
                let leading_store = git_store.clone();
                super::chrome::status_with(
                    statusbar_rect,
                    state.clone(),
                    Some(move |origin| {
                        crate::ui::git::badge::status_leading(
                            origin,
                            statusbar_rect.height(),
                            statusbar_rect.left + crate::ui::git::badge::LEFT,
                            manage.clone(),
                            super::git_view::binding(&leading_state, &leading_store),
                            leading_store.clone().into(),
                            diff_loading,
                        )
                    }),
                )
            },
        )
    });
    // Content backgrounds can blend onto the same physical pixel row at
    // fractional scales. Paint the title bar rule above them, before popups.
    root = root.child(crate::ui::titlebar::bottom_border(titlebar_rect));

    let tab_tooltip_allowed = s.explorer.ui.menu.is_none()
        && s.editor.tabs.tab_context_menu.is_none()
        && s.terminal.ui.terminal_tab_context_menu.is_none()
        && s.terminal.ui.terminal_workspace_picker.is_none()
        && s.git.ui.branch_picker.is_none()
        && !s.palette.visible
        && !s.highlight_menu.visible
        && s.git.ui.stash_switch.is_none()
        && s.git.ui.menu.is_none()
        && s.git.ui.confirm.is_none()
        && !show_clone_dialog
        && s.editor.close_request.is_none();
    root = root.child(super::tabs::render_tooltip(
        vp,
        &strips,
        &s,
        tab_tooltip_allowed,
    ));
    if s.git_panel_visible()
        && s.explorer.ui.menu.is_none()
        && s.git.ui.menu.is_none()
        && s.git.ui.confirm.is_none()
        && s.git.ui.branch_picker.is_none()
        && s.git.ui.stash_switch.is_none()
        && !show_clone_dialog
        && s.editor.close_request.is_none()
        && let Some(card) = git_panel::render_commit_card(vp, &s.git).or_else(|| {
            git_store
                .get()
                .active()
                .and_then(|repository| crate::ui::git::tag_card::render(vp, &s.git, repository))
        })
    {
        root = root.child(card);
    }

    root = root.child(crate::ui::layout_visibility::render(
        vp,
        layout_anchor,
        layout_view,
    ));

    // ---- Overlays ------------------------------------------------------
    if s.log_panel_visible().is_some() {
        let narrow = dock_rect
            .or(fallback_commits_rect)
            .is_some_and(|rect| rect.width() < 560.0);
        if let Some(menu) = super::log_panel::menu_overlay(vp, &state, narrow) {
            root = root.child(menu);
        }
    }
    let image_menu = s.editor.images.menu.filter(|menu| {
        s.workspace.active() == Some(menu.view)
            && s.workspace
                .view(menu.view)
                .is_some_and(|v| v.presentation == crate::domain::view::Presentation::Image)
    });
    let image_focus = cx.focus_handle(UiId::new(crate::ui::image_preview::FOCUS_ID));
    crate::ui::hold_focus(
        cx,
        image_menu.map(|_| s.terminal.ui.terminal_focused),
        image_focus,
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    if let Some(menu) = image_menu {
        if let Some(frame) = super::image_preview::frame(&s, menu.view) {
            let (zoom, background) =
                crate::ui::image_preview::status_anchors(statusbar_rect, &frame);
            root = root.child(crate::ui::image_preview::menu(
                vp,
                if menu.kind == crate::ui::image_preview::MenuKind::Zoom {
                    zoom
                } else {
                    background
                },
                menu.kind,
                menu.selected,
                menu.hovered,
                frame.position,
                super::image_preview::send(&state, menu.view),
            ));
        }
    }
    let chrome_menu_focus = cx.focus_handle(UiId::new(crate::ui::action_menu::FOCUS_ID));
    crate::ui::hold_focus(
        cx,
        s.chrome
            .menu
            .map(|open| open.restore_terminal)
            .or(s
                .chrome
                .path_menu
                .as_ref()
                .map(|menu| menu.restore_terminal))
            .or(s
                .chrome
                .path_context
                .as_ref()
                .map(|menu| menu.restore_terminal)),
        chrome_menu_focus,
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    if let Some(open) = s.chrome.menu {
        use super::action_menu::Kind;
        use crate::ui::action_menu::Placement;
        let (anchor, placement) = match open.kind {
            // The project button's left edge, under the title bar.
            Kind::Project => (
                UiRect::new(
                    titlebar_rect.left + 6.0,
                    titlebar_rect.top,
                    titlebar_rect.left + 6.0,
                    titlebar_rect.bottom,
                ),
                Placement::Below,
            ),
            // The manage button, above the status bar.
            Kind::Manage => (
                UiRect::new(
                    statusbar_rect.left + crate::ui::git::badge::LEFT,
                    statusbar_rect.top,
                    statusbar_rect.left
                        + crate::ui::git::badge::LEFT
                        + crate::ui::git::badge::MANAGE_W,
                    statusbar_rect.bottom,
                ),
                Placement::Above,
            ),
        };
        let menu_state = state.clone();
        root = root.child(crate::ui::action_menu::render(
            vp,
            anchor,
            placement,
            super::action_menu::items(&state, &s, open.kind),
            open.selected,
            std::sync::Arc::new(move |event| super::action_menu::run(&menu_state, event)),
        ));
    }
    // The lists a part of the title bar's path opened, side by side.
    if let Some(menu) = &s.chrome.path_menu {
        let menu_state = state.clone();
        root = root.child(crate::ui::action_menu::render_cascade(
            vp,
            menu.anchor,
            menu.levels(vp),
            std::sync::Arc::new(move |event| {
                super::path_menu::run(&menu_state, event, vp, code_rect)
            }),
        ));
    }
    // The actions the right button opened on a part of the title bar's path.
    if let Some(menu) = &s.chrome.path_context {
        let (menu_state, services) = (state.clone(), explorer_services.clone());
        root = root.child(crate::ui::action_menu::render(
            vp,
            menu.anchor,
            crate::ui::action_menu::Placement::Below,
            menu.items(),
            menu.selected,
            std::sync::Arc::new(move |event| {
                super::path_context::run(&menu_state, &services, event, code_rect)
            }),
        ));
    }
    let editing_focus = cx.focus_handle(UiId::new(crate::ui::editing_menu::FOCUS_ID));
    crate::ui::hold_focus(
        cx,
        s.editor
            .editing
            .menu
            .filter(|(view, _)| s.workspace.active() == Some(*view))
            .map(|_| s.terminal.ui.terminal_focused),
        editing_focus.clone(),
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    if let Some((view, kind)) = s.editor.editing.menu
        && s.workspace.active() == Some(view)
    {
        let ending = kind == super::editing::Menu::Ending;
        let status = super::chrome::status_binding(&state).frame();
        if let Some(anchor) = crate::ui::statusbar::editing_anchor(statusbar_rect, &status, ending)
        {
            let labels = if ending {
                vec![
                    "LF",
                    "CRLF",
                    "User editor defaults…",
                    "Project editor defaults…",
                ]
            } else {
                vec![
                    "Indent: 2 spaces",
                    "Indent: 4 spaces",
                    "Indent: Tabs",
                    "Tab width: 2",
                    "Tab width: 4",
                    "Tab width: 8",
                    "User editor defaults…",
                    "Project editor defaults…",
                ]
            };
            let menu_state = state.clone();
            root = root.child(crate::ui::editing_menu::render(
                vp,
                anchor,
                if ending {
                    "statusbar.line-ending"
                } else {
                    "statusbar.indentation"
                },
                labels.into_iter().map(str::to_owned).collect(),
                s.editor.editing.selected,
                std::sync::Arc::new(move |event| super::editing::menu_event(&menu_state, event)),
            ));
        }
    }
    let encoding_focus = cx.focus_handle(UiId::new(crate::ui::encoding_picker::FOCUS_ID));
    crate::ui::hold_focus(
        cx,
        s.chrome
            .encoding
            .as_ref()
            .map(|_| s.terminal.ui.terminal_focused),
        encoding_focus.clone(),
        terminal_focus.clone(),
        editor_focus.clone(),
    );
    if s.chrome.encoding.is_some() {
        let status = super::chrome::status_binding(&state).frame();
        root = root.child(crate::ui::encoding_picker::render(
            vp,
            crate::ui::statusbar::encoding_anchor(statusbar_rect, &status),
            super::encoding::binding(&state),
        ));
    }

    if let Some(pos) = s.editor.menu {
        root = root.child(super::editor_view::menu(
            vp,
            code_rect,
            pos,
            state.clone(),
            editor_focus.clone(),
        ));
    }
    if let Some(pos) = s.explorer.ui.menu {
        root = root.child(super::explorer_view::render_menu(
            vp,
            pos,
            &state,
            &explorer_services,
        ));
    }
    if s.editor.tabs.tab_context_menu.is_some() {
        root = root.child(super::tab_menu::render(vp, state.clone()));
    }
    if s.terminal.ui.terminal_tab_context_menu.is_some()
        || s.terminal.ui.terminal_workspace_picker.is_some()
    {
        root = root.child(crate::app::terminal_view::menu(
            vp,
            state.clone(),
            terminal_tabs.clone(),
            application.clone(),
            terminal_focus.clone(),
            editor_focus.clone(),
        ));
    }
    if let Some(picker) = &s.git.ui.branch_picker {
        root = root.child(branch_picker::render(
            vp,
            statusbar_rect.top,
            true,
            picker,
            s.git.ui.branch_picker_input.text(),
            super::git_view::binding(&state, &git_store),
            git_store.clone().into(),
            branch_picker_input_focus.clone(),
            branch_picker_input_id.clone(),
        ));
    }
    if let Some(request) = &s.git.ui.stash_switch {
        root = root.child(stash_switch::render(
            vp,
            request,
            super::git_view::binding(&state, &git_store),
            git_store.clone().into(),
            stash_switch_id.clone(),
        ));
    }
    if let Some(menu) = &s.git.ui.menu {
        root = root.child(git_menu::render(
            vp,
            menu,
            super::git_view::binding(&state, &git_store),
            git_store.clone().into(),
            editor_focus.clone(),
        ));
    }
    if let Some(confirm) = &s.git.ui.confirm {
        root = root.child(git_confirm::render(
            vp,
            confirm,
            super::git_view::binding(&state, &git_store),
            git_store.clone().into(),
            git_confirm_id.clone(),
            git_tag_input_focus.clone(),
        ));
    }
    if show_clone_dialog {
        root = root.child(clone_repository::render(
            vp,
            super::git_view::binding(&state, &git_store),
            clone_input_focus,
            clone_input_id,
        ));
    }
    if s.editor.close_request.is_some() {
        root = root.child(super::close_dialog::render(
            vp,
            state.clone(),
            close_dialog_id,
            editor_focus.clone(),
            application_context.windows(),
        ));
    }
    if crate::ui::explorer::confirm::visible(&s.explorer) {
        root = root.child(super::explorer_view::render_confirmation(
            vp,
            &state,
            &explorer_services,
            crate::ui::explorer::commands::EditInput {
                id: explorer_create_input_id,
                focus: explorer_create_input_focus,
            },
        ));
    }
    if super::trust_prompt::question(&s).is_some() {
        root = root.child(super::trust_prompt::render(
            vp,
            state.clone(),
            trust_dialog_id,
            editor_focus.clone(),
        ));
    }
    if let Some(prompt) =
        super::deeplink::prompt_element(vp, &state, link_dialog_id, editor_focus.clone())
    {
        root = root.child(prompt);
    }
    if s.highlight_menu.visible {
        root = root.child(crate::ui::highlight_menu::render(
            vp,
            super::highlight_menu::binding(&state),
            highlight_menu_input_focus.clone(),
            highlight_menu_input_id.clone(),
        ));
    }
    if s.language_services_menu.visible {
        root = root.child(crate::ui::language_services_menu::render(
            vp,
            super::language_services_menu::binding(&state),
        ));
    }
    if s.palette.visible {
        root = root.child(crate::ui::palette::render(
            vp,
            super::palette::binding(&state, key_env.clone()),
            palette_input_focus.clone(),
            palette_input_id.clone(),
        ));
    }
    root = root.child(toast::render(
        vp,
        super::presentation::toast(&state),
        super::presentation::dismiss_toast(state.clone()),
    ));

    // Keep the overlays in a fixed child slot so adding a preview only damages
    // the feedback itself, even when window-wide overlays follow it.
    let mut drag_feedback = group(UiRect::default()).key("drag-feedback");
    let file_drop = s
        .editor
        .tabs
        .file_drag
        .as_ref()
        .filter(|drag| drag.active)
        .and_then(|drag| drag.drop);
    if let Some(TabDrop::Pane { pane, split }) = s
        .editor
        .tabs
        .tab_drag
        .as_ref()
        .filter(|drag| drag.active)
        .and_then(|drag| drag.drop)
        .or(file_drop)
        && let Some(region) = regions.iter().find(|region| region.pane == pane)
    {
        drag_feedback = drag_feedback.child(lgui::prelude::panel(
            tabs::drop_preview(region.body, split),
            VisualStyle::filled(theme::c().accent).alpha(40),
        ));
    }

    // The dragged drawer file's name follows the pointer.
    if let Some(drag) = s.editor.tabs.file_drag.as_ref().filter(|drag| drag.active) {
        let name = drag.path.file_name().map_or_else(
            || drag.path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let width = tabs::measure(&name, theme::SMALL, 400) + 20.0;
        let left = (drag.point.0 + 12.0).min(vp.right - width - 4.0);
        let top = (drag.point.1 + 8.0).min(vp.bottom - 28.0);
        let label = UiRect::new(left, top, left + width, top + 24.0);
        drag_feedback = drag_feedback.child(
            theme::bordered(label, theme::c().surface, theme::c().border, 4.0, 1.0).child(
                lgui::prelude::text(
                    UiRect::new(
                        label.left + 9.0,
                        label.top + 4.0,
                        label.right - 9.0,
                        label.bottom - 3.0,
                    ),
                    name,
                    theme::mono(theme::c().text_soft, theme::SMALL),
                ),
            ),
        );
    }

    if let Some(tab) = super::tabs::render_dragged_tab(&s, tab_drag_x) {
        drag_feedback = drag_feedback.child(tab);
    }
    root = root.child(drag_feedback);

    root = root.child(crate::ui::extension_widgets::overlays(vp));
    if let Some(layer) = super::file_preview::status_layer(vp, &s, state.clone()) {
        root = root.child(layer);
    }
    let ui_state = state.clone();
    let extension_layer = crate::ui::extension_widgets::layer(
        vp,
        s.extension_widgets.roots_for(
            s.workspace
                .active()
                .and_then(|view| s.workspace.view_meta(view))
                .map(|meta| meta.context_key())
                .as_deref(),
        ),
        Arc::new(move |origin, payload| {
            if let Some(host) = ui_state.services().and_then(|runtime| runtime.extensions()) {
                host.ui_event(&ui_state.get(), origin, payload);
            }
        }),
    );
    lgui::core::context_provider(
        theme::widget_theme(),
        root.child(extension_layer).child(layout_map::render(
            content_area,
            state.clone(),
            layout_map_store.clone(),
            terminal_tabs.clone(),
            terminal_focus.clone(),
        )),
    )
}

/// The tab strip across the top of a pane. A pane without one has an empty strip.
fn pane_strip_rect(pane: UiRect, drawn: bool) -> UiRect {
    let height = if drawn { theme::TABS_H } else { 0.0 };
    UiRect::new(pane.left, pane.top, pane.right, pane.top + height)
}

/// A pane's surface below its tab strip.
fn pane_body_rect(pane: UiRect, strip_drawn: bool) -> UiRect {
    let top = pane_strip_rect(pane, strip_drawn).bottom;
    UiRect::new(pane.left, top, pane.right, pane.bottom)
}

pub(super) fn window_root(rect: UiRect) -> Element {
    // Antialiased fractional pane edges leave translucent pixels between surfaces.
    // Back them with an opaque fill: software presentation copies premultiplied RGB
    // without alpha, which would otherwise turn those pixels into dark seams.
    // Keep the fill on a separate node so hovering the event root does not
    // damage the entire background.
    group(rect)
        .paint_bounds(UiRect::default())
        .child(lgui::prelude::panel(
            rect,
            VisualStyle::filled(theme::c().bg),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::context::AppContext;
    use lgui::application::{AppView, ApplicationContext};
    use lgui::core::{PhysicalRect, UiScale};
    use lgui::prelude::panel;
    use lgui::renderer::{FrameInfo, FrameReason};
    use lgui::session::UiSession;
    use std::sync::Arc;

    #[test]
    fn a_pane_without_a_tab_strip_gives_its_whole_height_to_the_surface() {
        let pane = UiRect::new(0.0, 40.0, 600.0, 400.0);
        let with = (pane_strip_rect(pane, true), pane_body_rect(pane, true));
        assert_eq!(with.0.height(), theme::TABS_H);
        assert_eq!(with.1.top, pane.top + theme::TABS_H);
        let without = (pane_strip_rect(pane, false), pane_body_rect(pane, false));
        assert_eq!(without.0.height(), 0.0, "no strip");
        assert_eq!(without.1, pane, "the surface starts at the pane's top edge");
    }

    #[test]
    fn fractional_history_boundary_stays_opaque() {
        let viewport = UiRect::new(0.0, 0.0, 160.0, 128.0);
        let context = ApplicationContext::empty(Default::default());
        let _fonts = lgui::backend::install_text_environment(
            &context,
            lgui::render_skia::skia_text_system_handle(),
        );
        for factor in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let scale = UiScale::new(factor);
            for fraction in [0.0, 0.25, 0.5, 0.75] {
                let top = (40.0 + fraction) / factor;
                for expanded in [false, true] {
                    let view: AppView = Arc::new(move |cx| {
                        let state = AppContext::detached(cx.state_with(|| {
                            let mut app = AppState::new();
                            app.git.ui.panel_open = expanded;
                            app
                        }));
                        let store = cx.state_with(GitStoreSnapshot::default);
                        let editor = UiRect::new(0.0, 0.0, viewport.right, top);
                        let history = UiRect::new(0.0, top, viewport.right, viewport.bottom);
                        window_root(viewport)
                            .child(panel(editor, VisualStyle::filled(theme::c().bg)))
                            .child(crate::ui::git::workbench::render(
                                history,
                                crate::app::git_view::binding(&state, &store),
                                store.into(),
                                cx.focus_handle(UiId::new("seam-test-editor")),
                            ))
                    });
                    let mut session = UiSession::new();
                    session.render_view(&view, viewport, scale);
                    let physical = scale.physical_rect(viewport);
                    let boundary = PhysicalRect::new(0, 38, physical.right, 44);
                    let mut surface = lgui::render_skia::SkiaSoftwareSurface::new(1024 * 1024);
                    // Check a full frame and a repaint of just the shared edge.
                    for full_redraw in [true, false] {
                        let dirty = [boundary];
                        let frame = FrameInfo::new(
                            physical,
                            &dirty,
                            scale,
                            FrameReason::SceneChange,
                            full_redraw,
                        );
                        lgui::assets::backend::with_render_resources(
                            &context,
                            lgui::RenderResources::new(),
                            || {
                                surface.draw(
                                    &session.tree().scene().project_to_physical(scale),
                                    &frame,
                                )
                            },
                        )
                        .unwrap();
                        let x = physical.width() as usize / 2;
                        for y in 38..44 {
                            let offset = (y * physical.width() as usize + x) * 4;
                            let pixel = &surface.pixels()[offset..offset + 4];
                            assert_eq!(
                                pixel[3], 255,
                                "transparent seam: scale={factor}, fraction={fraction}, expanded={expanded}, full={full_redraw}, y={y}, BGRA={pixel:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

fn lap(name: &'static str) {
    #[cfg(debug_assertions)]
    super::bench::lap(name);
    #[cfg(not(debug_assertions))]
    let _ = name;
}
