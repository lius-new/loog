//! Search application adapter: composes feature state, services and Workspace navigation.
use crate::app::context::AppContext;
use crate::app::drawer_layout;
use crate::app::state::AppState;
use crate::features::search::model::SearchKey as Key;
use crate::features::search::{FileMatches, Request, Results};
use crate::infrastructure::ui_dispatch::LatestNotification;
use crate::ui::drawer::DrawerSection;
use lgui::ApplicationHandle;
use lgui::core::UiFocusHandle;
use lgui::prelude::UiRect;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn key(app: &AppState) -> Key {
    let mut key = Key {
        spec: app.search.spec(),
        roots: app
            .explorer
            .model
            .roots()
            .iter()
            .map(loog_workspace_api::ResourceRef::from)
            .chain(
                app.explorer
                    .resources
                    .roots
                    .iter()
                    .map(|root| root.descriptor.resource.clone()),
            )
            .collect(),
        versions: app
            .workspace
            .dirty_text_versions()
            .into_iter()
            .filter(|(path, _)| {
                app.explorer
                    .model
                    .roots()
                    .iter()
                    .any(|root| path.starts_with(root))
            })
            .map(|(path, version)| (path.into(), version))
            .chain(
                app.workspace
                    .documents
                    .values()
                    .filter(|doc| {
                        doc.is_dirty()
                            && doc.meta.resource.environment().is_some()
                            && app.explorer.resources.roots.iter().any(|root| {
                                root.descriptor.resource.environment()
                                    == doc.meta.resource.environment()
                            })
                    })
                    .map(|doc| (doc.meta.resource.clone(), doc.buffer.version())),
            )
            .collect(),
        scopes: app
            .explorer
            .resources
            .roots
            .iter()
            .map(|root| root.descriptor.scope)
            .collect(),
        composing: app.search.composing(),
        refresh: app.search.ui.refresh,
    };
    key.versions.sort();
    key
}

/// Effect cleanup cancels only its own ticket, never a later search.
pub fn start(state: AppContext, application: ApplicationHandle, expected: Key) -> impl FnOnce() {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut request = None;
    let mut generation = 0;
    state.try_update(|app| {
        if key(app) != expected {
            return false;
        }
        let begin = app.search.model.begin(expected.clone());
        generation = begin.generation;
        if let Some(runtime) = state.services() {
            runtime.install_search_cancel(cancel.clone());
        }
        crate::infrastructure::ui_dispatch::retire(begin.retired);
        if !begin.retained {
            app.search.ui.selected = None;
            app.search.ui.scroll_y = 0.0;
        }
        if begin.running {
            request = Some(Request {
                spec: expected.spec.clone(),
                roots: expected
                    .roots
                    .iter()
                    .filter_map(|root| root.local_path().map(std::path::Path::to_path_buf))
                    .collect(),
                buffers: app.workspace.text_snapshots(),
            });
        }
        true
    });
    let apply_state = state.clone();
    let apply_cancel = cancel.clone();
    let queue = LatestNotification::new(application, move |update: Result<Results, String>| {
        apply_state.try_update(|app| {
            let current = key(app);
            let applied = app.search.model.apply(
                generation,
                &expected,
                &current,
                apply_cancel.load(Ordering::Relaxed),
                update,
            );
            if applied.replaced
                && let Some((path, index)) = &app.search.ui.selected
                && !app
                    .search
                    .model
                    .status()
                    .results
                    .files
                    .iter()
                    .any(|file| &file.path == path && *index < file.matches.len())
            {
                app.search.ui.selected = None;
            }
            crate::infrastructure::ui_dispatch::retire(applied.retired);
            applied.changed
        });
    });
    let resource = super::resource_search::Request::capture(&state, &state.get());
    let ticket =
        super::search_tasks::SearchTasks::launch(generation, request, resource, cancel, queue);
    move || ticket.stop()
}

pub fn reset_filters(state: &AppContext) {
    state.update(|app| {
        app.search.ui.include.clear();
        app.search.ui.exclude.clear();
        app.search.ui.include_hidden = false;
        app.search.ui.include_ignored = false;
    });
}

pub fn clear(state: &AppContext) {
    state.update(|app| {
        if let Some(runtime) = state.services() {
            runtime.cancel_search();
        }
        app.search.ui.query.clear();
        app.search.ui.selected = None;
        app.search.ui.scroll_y = 0.0;
        app.search.ui.details_open = false;
        app.search.ui.collapsed.clear();
        let previous = app.search.model.clear();
        crate::infrastructure::ui_dispatch::retire(previous);
    });
}

pub fn refresh(state: &AppContext) {
    state.update(|app| app.search.ui.refresh += 1);
}

/// Enter in an input. Typing already searches, so the same inputs must not search again; only a
/// search that was stopped, or never applied, starts over.
pub fn submit(state: &AppContext) {
    state.try_update(|app| {
        if !submit_searches(app) {
            return false;
        }
        app.search.ui.refresh += 1;
        true
    });
}

fn submit_searches(app: &AppState) -> bool {
    let status = app.search.model.status();
    let current = status
        .applied_key
        .as_ref()
        .is_some_and(|key| key.spec == app.search.spec());
    !current || status.cancelled
}

pub fn cancel(state: &AppContext) {
    state.try_update(|app| {
        if !app.search.model.status().running {
            return false;
        }
        if let Some(runtime) = state.services() {
            runtime.cancel_search();
        }
        app.search.model.cancel()
    });
}

pub fn selected(app: &AppState) -> Option<(Arc<FileMatches>, usize)> {
    crate::ui::search::commands::selected(&app.search)
}
pub fn move_selection(app: &mut AppState, delta: isize) {
    crate::ui::search::commands::move_selection(&mut app.search, delta);
}
pub fn reveal_selection(app: &mut AppState) {
    crate::ui::search::commands::reveal_selection(&mut app.search);
}
pub fn toggle_filters(search: &mut crate::ui::search::state::SearchPanelState) {
    crate::ui::search::commands::toggle_filters(&mut search.ui);
}

pub fn navigate_selected(
    state: &AppContext,
    application: ApplicationHandle,
    rect: UiRect,
    editor_focus: UiFocusHandle,
    permanent: bool,
    focus_editor: bool,
) {
    let app = state.get();
    let Some((file, index)) = selected(&app) else {
        return;
    };
    navigate(
        state,
        Surface {
            application,
            rect,
            editor_focus,
        },
        file,
        index,
        permanent,
        focus_editor,
    );
}

/// Whether a result in this file was located without its text being read: files over the size
/// search reads whole are searched in pieces, so the document is opened afterwards, by the
/// same function that opens any file, whatever size it is.
fn found_without_reading(path: &std::path::Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.len() > crate::features::search::MAX_FILE_BYTES as u64)
}

/// What the opened file must still match when the worker's answer lands.
struct Landing<'a> {
    path: &'a std::path::Path,
    before: &'a Option<crate::domain::document_snapshot::DocumentSnapshot>,
    permanent: bool,
    focus_editor: bool,
    rect: UiRect,
}

fn open_mode(permanent: bool) -> crate::app::workspace::OpenMode {
    if permanent {
        crate::app::workspace::OpenMode::Permanent
    } else {
        crate::app::workspace::OpenMode::Preview
    }
}

/// Opens the match's file and selects it, unless the buffer changed meanwhile.
/// Returns whether the editor should take focus.
fn apply_opened(
    app: &mut AppState,
    landing: &Landing<'_>,
    opened: Result<
        (Arc<String>, std::ops::Range<usize>),
        crate::features::search::navigation::OpenError,
    >,
    in_place: Option<Result<crate::app::workspace::PreparedTextFile, String>>,
) -> bool {
    let Landing {
        path,
        before: buffer,
        permanent,
        focus_editor,
        rect,
    } = *landing;
    let path = path.to_path_buf();
    let mut focused = false;
    match opened {
        Ok((text, range)) => {
            let current = app
                .workspace
                .text_snapshots()
                .into_iter()
                .find(|snapshot| snapshot.path == path);
            let unchanged = match (&buffer, &current) {
                (Some(before), Some(current)) => {
                    before.version == current.version && Arc::ptr_eq(&before.text, &current.text)
                }
                (None, None) => true,
                _ => false,
            };
            if !unchanged {
                app.search.ui.refresh += 1;
                return false;
            }
            let contents = if current.is_some() {
                String::new()
            } else {
                text.as_ref().clone()
            };
            let mode = open_mode(permanent);
            match in_place {
                Some(Ok(prepared)) => {
                    app.workspace.open_prepared_text(prepared, mode);
                }
                Some(Err(error)) => {
                    app.workspace.open_failed(path.clone(), error, mode);
                }
                None if permanent => {
                    app.workspace.open_path(path.clone(), contents);
                }
                None => {
                    app.workspace.preview_path(path.clone(), contents);
                }
            }
            if let Some(mut editor) = app.workspace.active_editor_mut() {
                editor.select_range(range);
            }
            crate::app::editor::reveal_cursor(app, rect);
            app.editor.drag = None;
            app.editor.ime = None;
            focused = focus_editor;
        }
        Err(crate::features::search::navigation::OpenError::Read(error)) => {
            let mode = open_mode(permanent);
            app.workspace.open_failed(path.clone(), error, mode);
            app.chrome.toast = None;
            focused = focus_editor;
            app.search.ui.refresh += 1;
        }
        Err(crate::features::search::navigation::OpenError::Changed(_)) => {
            app.search.ui.refresh += 1;
        }
    }
    focused
}

/// The window a search result opens in: what the editor needs to take the caret.
pub struct Surface {
    pub application: ApplicationHandle,
    pub rect: UiRect,
    pub editor_focus: UiFocusHandle,
}

pub fn navigate(
    state: &AppContext,
    surface: Surface,
    file: Arc<FileMatches>,
    index: usize,
    permanent: bool,
    focus_editor: bool,
) {
    let Surface {
        application,
        rect,
        editor_focus,
    } = surface;
    let app = state.get();
    if index >= file.matches.len() {
        return;
    }
    let Some(intent) =
        app.search
            .model
            .navigation(&key(&app), file.clone(), index, permanent, focus_editor)
    else {
        return;
    };
    let generation = intent.generation;
    let Some(path) = file.path.local_path().map(std::path::Path::to_path_buf) else {
        super::resource_search::navigate(state, application, rect, editor_focus, intent);
        return;
    };
    let buffer = app
        .workspace
        .text_snapshots()
        .into_iter()
        .find(|buffer| buffer.path == path);
    state.update(|app| app.search.ui.selected = Some((file.path.clone(), index)));
    let state = state.clone();
    let worker_state = state.clone();
    let failed_path = path.clone();
    let worker = std::thread::Builder::new()
        .name("loog-search-open".into())
        .spawn(move || {
            let opened = crate::features::search::navigation::prepare(
                &crate::infrastructure::search_filesystem::SearchFilesystem,
                &intent,
                buffer.as_ref(),
            );
            // A file too large to hold, not open yet, is opened in place: prepared here, off the
            // UI thread, since reading its lines takes a moment.
            let in_place = match (&opened, &buffer) {
                // The match was found without reading the file, so open it the way it opens
                // by hand, which keeps a file this large in place.
                (Ok(_), None) if found_without_reading(&path) => {
                    Some(crate::app::encoding::prepare(&path))
                }

                _ => None,
            };
            application.post(move || {
                let mut focused = false;
                worker_state.try_update(|app| {
                    if app.search.model.status().generation != generation
                        || app.search.model.status().applied_key.as_ref() != Some(&key(app))
                        || app.search.ui.selected != Some((file.path.clone(), index))
                    {
                        return false;
                    }
                    focused = apply_opened(
                        app,
                        &Landing {
                            path: &path,
                            before: &buffer,
                            permanent,
                            focus_editor,
                            rect,
                        },
                        opened,
                        in_place,
                    );
                    true
                });
                if focused {
                    editor_focus.focus();
                }
            });
        });
    if let Err(error) = worker {
        state.update(|app| {
            let mode = if permanent {
                crate::app::workspace::OpenMode::Permanent
            } else {
                crate::app::workspace::OpenMode::Preview
            };
            app.workspace.open_failed(
                failed_path,
                format!("Could not open search result: {error}"),
                mode,
            );
            app.chrome.toast = None;
        });
    }
}

/// Composition stays here; Search receives no editor, Workspace or application handle.
pub fn render(
    rect: UiRect,
    drawer: UiRect,
    state: AppContext,
    application: ApplicationHandle,
    editor_focus: UiFocusHandle,
    editor_rect: UiRect,
    inputs: crate::ui::search::view::Inputs,
) -> lgui::prelude::Element {
    use crate::ui::components::state_access::StateAccess;
    use crate::ui::search::{
        commands::{Command, Commands},
        view,
    };
    let app = state.get();
    let root_count = app.explorer.model.roots().len() + app.explorer.resources.roots.len();
    let has_roots = root_count > 0;
    let section = view::Section {
        open: app.drawer.search_open,
        splitting: app.drawer.splitting == Some(DrawerSection::Search),
    };
    let projected = StateAccess::project(state.model(), |app| &app.search, |app| &mut app.search);
    let commands = Commands::new(move |command| match command {
        Command::Refresh => refresh(&state),
        Command::Submit => submit(&state),
        Command::Cancel => cancel(&state),
        Command::Clear => clear(&state),
        Command::ResetFilters => reset_filters(&state),
        Command::ToggleOpen => {
            state.update(|app| drawer_layout::toggle(app, DrawerSection::Search))
        }
        Command::SplitStart => {
            state.update(|app| drawer_layout::begin_drag(app, DrawerSection::Search))
        }
        Command::Split(y) => {
            state.update(move |app| drawer_layout::drag_to(app, drawer, DrawerSection::Search, y))
        }
        Command::SplitEnd => state.update(drawer_layout::end_drag),
        Command::ReplaceMatch { file, index } => {
            super::search_replace::replace(&state, super::search_replace::Scope::One(file, index))
        }
        Command::ReplaceSelected => {
            if let Some((file, index)) = selected(&state.get()) {
                super::search_replace::replace(
                    &state,
                    super::search_replace::Scope::One(file, index),
                );
            }
        }
        Command::ReplaceAll => {
            super::search_replace::replace(&state, super::search_replace::Scope::All)
        }
        Command::Select { file, index, point } => {
            let mut clicks = 1;
            state.update(|app| clicks = app.editor.tree_click_count(&file.path, point.0, point.1));
            navigate(
                &state,
                Surface {
                    application: application.clone(),
                    rect: editor_rect,
                    editor_focus: editor_focus.clone(),
                },
                file,
                index,
                clicks > 1,
                clicks > 1,
            );
        }
    });
    view::render(
        rect,
        projected,
        commands,
        has_roots,
        root_count > 1,
        inputs,
        section,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keymap::action::Action;
    use crate::features::search;
    use crate::features::search::{Matcher, SearchSpec};
    use loog_workspace_api::ResourceRef;
    use std::time::Duration;
    #[test]
    fn enter_with_unchanged_inputs_does_not_search_again() {
        let mut app = AppState::new();
        app.explorer
            .model
            .restore(vec![PathBuf::from("project")], Vec::new());
        app.search.ui.query.set_text("needle");
        assert!(submit_searches(&app), "nothing was searched yet");
        let expected = key(&app);
        app.search.model.begin(expected);
        assert!(!submit_searches(&app));
        app.search.ui.include.set_text("*.rs");
        assert!(submit_searches(&app), "the inputs changed");
        let expected = key(&app);
        app.search.model.begin(expected);
        assert!(!submit_searches(&app));
        app.search.model.cancel();
        assert!(submit_searches(&app), "a stopped search starts over");
    }

    #[test]
    fn selection_and_clicks_distinguish_equal_provider_paths() {
        let make = |instance: &str| {
            let environment = loog_workspace_api::EnvironmentKey::new("fixture", instance).unwrap();
            let mut file = (*crate::features::search::tests::result("needle").files[0]).clone();
            file.path = ResourceRef::provided(environment.clone(), "opaque:file").unwrap();
            file.root = ResourceRef::provided(environment, "opaque:root").unwrap();
            Arc::new(file)
        };
        let first = make("first");
        let second = make("second");
        let mut app = AppState::new();
        app.search.model.fixture_status().results = Arc::new(Results {
            files: vec![first.clone(), second.clone()],
            matches: 2,
            complete: true,
            ..Default::default()
        });
        app.search.ui.collapsed.insert(first.path.clone());
        move_selection(&mut app, 1);
        assert_eq!(app.search.ui.selected, Some((second.path.clone(), 0)));
        assert_eq!(app.editor.tree_click_count(&first.path, 10.0, 20.0), 1);
        assert_eq!(app.editor.tree_click_count(&second.path, 10.0, 20.0), 1);
        assert_eq!(app.editor.tree_click_count(&second.path, 10.0, 20.0), 2);
    }
    #[test]
    fn selection_scroll_uses_file_and_match_heights_with_collapsed_groups() {
        let mut app = AppState::new();
        let matcher = Matcher::new(&SearchSpec {
            query: "x".into(),
            include: String::new(),
            exclude: String::new(),
            case_sensitive: false,
            whole_word: false,
            regex: false,
            include_hidden: false,
            include_ignored: false,
        })
        .unwrap();
        let files = ["a.rs", "b.rs", "c.rs"]
            .into_iter()
            .map(|name| {
                Arc::new(FileMatches {
                    path: ResourceRef::local(name),
                    root: PathBuf::new().into(),
                    provider: None,
                    content_hash: search::hash("x\nx\n"),
                    matches: matcher.matches("x\nx\n", &AtomicBool::new(false), 10),
                })
            })
            .collect::<Vec<_>>();
        app.search.model.fixture_status().results = Arc::new(Results {
            files,
            matches: 6,
            complete: true,
            ..Results::default()
        });
        app.search.ui.collapsed.insert(ResourceRef::local("a.rs"));
        move_selection(&mut app, 1);
        assert_eq!(
            app.search.ui.selected,
            Some((ResourceRef::local("b.rs"), 0))
        );
        assert_eq!(app.search.ui.scroll_y, 0.0);
        app.search.ui.viewport_height = 40.0;
        reveal_selection(&mut app);
        assert_eq!(app.search.ui.scroll_y, 28.0);
        move_selection(&mut app, 1);
        assert_eq!(
            app.search.ui.selected,
            Some((ResourceRef::local("b.rs"), 1))
        );
        assert_eq!(app.search.ui.scroll_y, 48.0);
        move_selection(&mut app, 1);
        assert_eq!(
            app.search.ui.selected,
            Some((ResourceRef::local("c.rs"), 0))
        );
        assert_eq!(app.search.ui.scroll_y, 92.0);
        move_selection(&mut app, -1);
        move_selection(&mut app, -1);
        assert_eq!(app.search.ui.scroll_y, 48.0);
    }
    #[test]
    fn query_key_tracks_search_inputs_and_workspace_edits_but_not_view_state() {
        let mut app = AppState::new();
        app.explorer
            .model
            .restore(vec![PathBuf::from("project")], Vec::new());
        let original = key(&app);
        app.apply(Action::OpenSearch);
        assert!(key(&app) == original);
        app.search.ui.query.set_text("needle");
        let query = key(&app);
        app.workspace
            .open_path(PathBuf::from("project/test.rs"), "needle".into());
        assert!(key(&app) == query);
        let before = key(&app);
        app.workspace
            .active_editor_mut()
            .unwrap()
            .replace_selection("x", loog_editor_core::text::EditKind::Other)
            .unwrap();
        assert!(key(&app) != before);
        app.search.ui.query.preedit = "中".into();
        assert!(key(&app).composing);
        app.apply(Action::OpenExplorer);
        assert!(
            !app.search.composing(),
            "Hidden inputs must not retain IME ownership"
        );
        let hidden = key(&app);
        app.workspace
            .active_editor_mut()
            .unwrap()
            .replace_selection("y", loog_editor_core::text::EditKind::Other)
            .unwrap();
        assert!(
            key(&app) != hidden,
            "Content changes must invalidate cached results even with the drawer hidden"
        );
        let edited = key(&app);
        app.workspace
            .open_path(PathBuf::from("outside.rs"), "needle".into());
        app.workspace
            .active_editor_mut()
            .unwrap()
            .replace_selection("z", loog_editor_core::text::EditKind::Other)
            .unwrap();
        assert!(
            key(&app) == edited,
            "Files outside the workspace do not affect searching"
        );
        app.search.ui.case_sensitive = true;
        assert!(key(&app) != edited);
    }

    #[test]
    fn search_effect_preserves_results_across_unrelated_ui_and_drawer_changes() {
        use lgui::application::AppView;
        use lgui::core::UiScale;
        use lgui::prelude::{VisualStyle, panel};
        use lgui::session::UiSession;
        use std::sync::Mutex;
        use std::time::Instant;
        type Task = Box<dyn FnOnce() + Send>;
        let root = std::env::temp_dir().join(format!("loog-search-cache-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), "needle").unwrap();
        let fixture_root = root.clone();
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let tasks = Arc::new(Mutex::new(Vec::<Task>::new()));
        let posted = tasks.clone();
        let application =
            ApplicationHandle::new(move |task| posted.lock().unwrap().push(task), || {});
        let viewport = UiRect::new(0.0, 0.0, 500.0, 400.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.explorer
                    .model
                    .restore(vec![fixture_root.clone()], Vec::new());
                app.apply(Action::OpenSearch);
                app.search.ui.query.set_text("needle");
                app
            }));
            *output.lock().unwrap() = Some(state.clone());
            let expected = key(&state.get());
            let application = application.clone();
            cx.use_effect(expected.clone(), move || {
                start(state, application, expected)
            });
            panel(viewport, VisualStyle::default())
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        let state = exposed.lock().unwrap().clone().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while state.get().search.model.status().running && Instant::now() < deadline {
            for task in std::mem::take(&mut *tasks.lock().unwrap()) {
                task();
            }
            session.render_view(&view, viewport, UiScale::ONE);
            session.runtime().run_effects();
            std::thread::sleep(Duration::from_millis(10));
        }
        let result = state.get().search.model.status().results.clone();
        assert!(result.complete);
        assert_eq!(result.matches, 1);
        let generation = state.get().search.model.status().generation;
        for action in [Action::OpenExplorer, Action::OpenSearch] {
            state.update(|app| app.apply(action));
            session.render_view(&view, viewport, UiScale::ONE);
            session.runtime().run_effects();
            assert_eq!(state.get().search.model.status().generation, generation);
            assert!(Arc::ptr_eq(
                &state.get().search.model.status().results,
                &result
            ));
        }
        state.update(|app| {
            app.search.ui.filters_open = true;
            app.search.ui.details_open = true;
            app.search.ui.scroll_y = 20.0;
            app.source_control.visible = !app.source_control.visible;
            app.drawer.visible = false;
        });
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        state.update(|app| app.drawer.visible = true);
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        assert_eq!(state.get().search.model.status().generation, generation);
        assert!(Arc::ptr_eq(
            &state.get().search.model.status().results,
            &result
        ));
        // Folding the Search section and hiding the drawer are not searches.
        for _ in 0..2 {
            state.update(|app| crate::app::drawer_layout::toggle(app, DrawerSection::Search));
            session.render_view(&view, viewport, UiScale::ONE);
            session.runtime().run_effects();
            state.update(|app| app.apply(Action::ToggleDrawer));
            session.render_view(&view, viewport, UiScale::ONE);
            session.runtime().run_effects();
        }
        assert_eq!(state.get().search.model.status().generation, generation);
        assert!(Arc::ptr_eq(
            &state.get().search.model.status().results,
            &result
        ));
        refresh(&state);
        session.render_view(&view, viewport, UiScale::ONE);
        session.runtime().run_effects();
        assert_eq!(state.get().search.model.status().generation, generation + 1);
        drop(session);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn older_search_notifications_cannot_replace_new_query_and_navigation_uses_buffer() {
        use lgui::application::AppView;
        use lgui::core::UiScale;
        use lgui::prelude::{VisualStyle, panel};
        use lgui::session::UiSession;
        use std::sync::Mutex;
        use std::time::Instant;
        type Task = Box<dyn FnOnce() + Send>;
        let root = std::env::temp_dir().join(format!("loog-search-actions-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("document.txt");
        std::fs::write(&path, "old disk\n").unwrap();
        let fixture_root = root.clone();
        let fixture_path = path.clone();
        let exposed = Arc::new(Mutex::new(None::<(AppContext, UiFocusHandle)>));
        let output = exposed.clone();
        let viewport = UiRect::new(0.0, 0.0, 500.0, 400.0);
        let view: AppView = Arc::new(move |cx| {
            let state = AppContext::detached(cx.state_with(|| {
                let mut app = AppState::new();
                app.apply(Action::OpenSearch);
                app.explorer
                    .model
                    .restore(vec![fixture_root.clone()], Vec::new());
                app.workspace
                    .open_path(fixture_path.clone(), "old disk\n".into());
                app.workspace.active_editor_mut().unwrap().select_all();
                app.workspace
                    .active_editor_mut()
                    .unwrap()
                    .replace_selection("new 中文\r\n", loog_editor_core::text::EditKind::Other)
                    .unwrap();
                app.search.ui.query.set_text("old");
                app
            }));
            *output.lock().unwrap() =
                Some((state, cx.focus_handle(lgui::core::UiId::new("test-editor"))));
            panel(viewport, VisualStyle::default())
        });
        let mut session = UiSession::new();
        session.render_view(&view, viewport, UiScale::ONE);
        let (state, focus) = exposed.lock().unwrap().clone().unwrap();
        let tasks = Arc::new(Mutex::new(Vec::<Task>::new()));
        let posted = tasks.clone();
        let application =
            ApplicationHandle::new(move |task| posted.lock().unwrap().push(task), || {});
        let stop_old = start(state.clone(), application.clone(), key(&state.get()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while tasks.lock().unwrap().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!tasks.lock().unwrap().is_empty());
        state.update(|app| app.search.ui.query.set_text("中文"));
        let stop_new = start(state.clone(), application.clone(), key(&state.get()));
        stop_old();
        let stale = std::mem::take(&mut *tasks.lock().unwrap());
        for task in stale {
            task();
        }
        assert_eq!(state.get().search.model.status().results.matches, 0);
        while state.get().search.model.status().running && Instant::now() < deadline {
            let pending = std::mem::take(&mut *tasks.lock().unwrap());
            for task in pending {
                task();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(state.get().search.model.status().results.matches, 1);
        state.update(|app| move_selection(app, 1));
        navigate_selected(&state, application, viewport, focus, false, false);
        while tasks.lock().unwrap().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let pending = std::mem::take(&mut *tasks.lock().unwrap());
        for task in pending {
            task();
        }
        let app = state.get();
        assert_eq!(
            app.workspace.active_editor().unwrap().selected_text(),
            Some("中文")
        );
        assert!(app.workspace.is_view_dirty(app.workspace.active().unwrap()));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old disk\n");
        stop_new();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_result_in_a_file_between_4_and_64_mib_opens_with_its_text() {
        // Such a file is searched in pieces, so its text is not read for the result; opening it
        // must still load it, not open it empty.
        let path = std::env::temp_dir().join(format!("loog-nav-mid-{}", std::process::id()));
        std::fs::write(&path, "needle line\n".repeat(600_000)).unwrap(); // about 7 MiB
        assert!(found_without_reading(&path));
        let prepared = crate::app::encoding::prepare(&path).unwrap();
        let mut workspace = crate::app::workspace::Workspace::new();
        let id = workspace.open_prepared_text(prepared, crate::app::workspace::OpenMode::Permanent);
        assert_eq!(
            workspace.active_editor().unwrap().line_text(0),
            "needle line"
        );
        assert!(workspace.documents[&id].buffer.len() > 7_000_000);
        std::fs::write(&path, "small\n").unwrap();
        assert!(!found_without_reading(&path));
        std::fs::remove_file(&path).ok();
    }
}
