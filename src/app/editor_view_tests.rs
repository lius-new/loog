use super::*;
use crate::app::context::AppContext;
use crate::domain::identity::PaneId;
use crate::features::git::{GitStoreSnapshot, LineChange};
use lgui::core::{CursorIcon, KeyState, PointerButton, UiId};
use lgui::core::{KeyModifiers, KeyboardEvent, LogicalKey};
use lgui::prelude::State;
use lgui::prelude::{Element, group};
use lgui::services::{Clipboard, ClipboardError};
use loog_editor_core::text::TextBuffer;
use std::collections::BTreeMap;
use std::sync::Mutex;
#[derive(Default)]
struct TestClipboard {
    text: Mutex<Option<String>>,
    fail: bool,
}
impl Clipboard for TestClipboard {
    fn read_text(&self) -> Result<Option<String>, ClipboardError> {
        if self.fail {
            Err(ClipboardError::AccessDenied)
        } else {
            Ok(self.text.lock().unwrap().clone())
        }
    }
    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        if self.fail {
            return Err(ClipboardError::AccessDenied);
        }
        *self.text.lock().unwrap() = Some(text.to_owned());
        Ok(())
    }
}
fn document(contents: &str) -> AppState {
    let mut app = AppState::new();
    app.workspace
        .open_path("editing-test.txt".into(), contents.into());
    app
}

fn render(
    pane: crate::domain::identity::PaneId,
    rect: UiRect,
    state: AppContext,
    git: State<GitStoreSnapshot>,
    id: UiId,
    focus: lgui::core::UiFocusHandle,
) -> Element {
    let binding = crate::app::editor_view::binding(state, git, pane, rect);
    crate::ui::editor::view::render(pane, rect, binding, id, focus)
}

use std::sync::Arc;

/// Starts extensions other than the deterministic fixture, once the harness exists.
type InstallHook = Box<dyn FnOnce(&AppContext, &Arc<crate::app::runtime::AppRuntime>)>;

/// What a language-server feature test needs: the real editor view over a real
/// fake-server process, with a way to pump the UI and move the pointer.
struct LanguageHarness {
    session: lgui::session::UiSession,
    view: lgui::application::AppView,
    context: lgui::application::ApplicationContext,
    state: AppContext,
    tasks: crate::app::test_support::UiTasks,
    runtime: Arc<crate::app::runtime::AppRuntime>,
    rect: UiRect,
}

impl LanguageHarness {
    fn new(source: &str, server_args: &[&str]) -> Self {
        Self::configured(source, server_args, |_| {})
    }

    /// Like `new`, with the person's settings changed by `configure` first.
    fn configured(
        source: &str,
        server_args: &[&str],
        configure: impl FnOnce(&mut AppState),
    ) -> Self {
        Self::built(source, None, server_args, configure, None)
    }

    /// The general form: the file may be at `path`, and `install` may start other
    /// extensions than the deterministic fixture.
    fn built(
        source: &str,
        path: Option<std::path::PathBuf>,
        server_args: &[&str],
        configure: impl FnOnce(&mut AppState),
        install: Option<InstallHook>,
    ) -> Self {
        use lgui::{
            application::{AppView, ApplicationContext},
            core::UiScale,
            session::UiSession,
        };
        let context = ApplicationContext::empty(Default::default());
        let fonts_handle = crate::ui::test_support::install_text_environment(&context);
        std::mem::forget(fonts_handle);
        fonts::set(&fonts::FontSettings::EDITOR, &fonts::FontSettings::TERMINAL);
        let mut app = AppState::new();
        let name = format!(
            "loog-language-ui-{}-{}.rs",
            std::process::id(),
            LANGUAGE_CASES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        app.workspace.open_path(
            path.unwrap_or_else(|| std::env::temp_dir().join(name)),
            source.into(),
        );
        app.editor.focused = true;
        let mut args: Vec<String> = ["--sync", "object"].map(String::from).into();
        args.extend(server_args.iter().map(|a| a.to_string()));
        configure(&mut app);
        let rect = UiRect::new(0.0, 0.0, 800.0, 400.0);
        let initial = Arc::new(Mutex::new(Some(app)));
        let exposed = Arc::new(Mutex::new(None));
        let output = exposed.clone();
        let runtime = Arc::new(crate::app::runtime::AppRuntime::default());
        let view_runtime = runtime.clone();
        let tasks = crate::app::test_support::UiTasks::default();
        let application = tasks.application();
        runtime.set_application(application.clone());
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
                view_runtime.install_language_services(
                    crate::app::language_services::LanguageServices::new(),
                );
            }
            let git = cx.state_with(GitStoreSnapshot::default);
            *output.lock().unwrap() = Some(state.clone());
            let id = UiId::new("language-ui-test");
            let focus = cx.focus_handle(id.clone());
            render(PaneId::new(1), rect, state, git, id, focus)
        });
        let mut session = UiSession::new();
        session.render_view(&view, rect, UiScale::ONE);
        let state: AppContext = exposed.lock().unwrap().clone().unwrap();
        match install {
            Some(install) => install(&state, &runtime),
            None => crate::app::test_support::language::install(&state, &runtime, &args),
        }
        state.update(|app| app.editor.syntax_revision = app.editor.syntax_revision.wrapping_add(1));
        Self {
            session,
            view,
            context,
            state,
            tasks,
            runtime,
            rect,
        }
    }

    fn render(&mut self) {
        self.tasks.run_all();
        self.session
            .render_view(&self.view, self.rect, lgui::core::UiScale::ONE);
    }

    fn send(&mut self, input: lgui::core::InputEvent) {
        let events = self.session.handle_input(input);
        self.session.dispatch_output(
            events,
            &self.context,
            &lgui::window::WindowId::new("language-ui-test"),
        );
        self.render();
    }

    fn move_to(&mut self, x: f32, y: f32) {
        use lgui::core::{InputEvent, Point, PointerData};
        self.send(InputEvent::PointerMove(PointerData::mouse(Point::new(
            x, y,
        ))));
    }

    fn has_text(&self, wanted: &str) -> bool {
        self.session.tree().nodes().iter().any(|node| {
            node.text.as_deref().or_else(|| {
                node.semantics
                    .as_ref()
                    .and_then(|semantics| semantics.value.as_deref())
            }) == Some(wanted)
        })
    }

    /// Whether a list row shows `label`: its matched and unmatched parts are
    /// drawn as separate runs, so the label is read from them joined.
    fn has_label(&self, label: &str) -> bool {
        self.session
            .tree()
            .nodes()
            .iter()
            .filter_map(|node| node.text.as_deref())
            .collect::<String>()
            .contains(label)
    }

    /// Keeps rendering until `check` passes, or fails with `what`.
    fn until(&mut self, what: &str, mut check: impl FnMut(&mut Self) -> bool) {
        self.until_for(what, std::time::Duration::from_secs(15), &mut check);
    }

    fn until_for(
        &mut self,
        what: &str,
        timeout: std::time::Duration,
        mut check: impl FnMut(&mut Self) -> bool,
    ) {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            self.render();
            if check(self) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {what}; infos {:?}; client {:?}; completion {:?}",
                self.runtime
                    .language_services()
                    .map(|s| s.capability_sources(None)),
                self.runtime.extensions().map(|host| host
                    .service()
                    .package("example.language-fixture")
                    .map(|package| (package.last_error.clone(), package.logs.clone()))),
                self.completion_labels()
            );
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    }

    /// Waits until a server is ready and holds the document.
    fn until_ready(&mut self) {
        self.until("the server to be ready", |h| h.is_ready());
    }

    /// What the language extension says about its service for the open document:
    /// each state with its words. Empty when it says nothing or is not running.
    fn service_reports(&self) -> Vec<(loog_extension_host::ServiceState, String)> {
        let app = self.state.get();
        let Some(resource) = app
            .workspace
            .active_document()
            .and_then(|id| app.workspace.documents.get(&id))
            .map(|document| document.meta.resource.clone())
        else {
            return Vec::new();
        };
        self.runtime
            .extensions()
            .map(|host| {
                host.service()
                    .service_reports("example.language-fixture", Some(&resource))
                    .into_iter()
                    .map(|(state, detail)| (state, detail.unwrap_or_default().to_owned()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn is_ready(&self) -> bool {
        self.service_reports()
            .iter()
            .any(|(state, _)| matches!(state, loog_extension_host::ServiceState::Ready))
    }

    /// The screen position of the character at `column` of `line`.
    fn point_at(&self, line: usize, column: usize) -> (f32, f32) {
        let lines = self
            .state
            .get()
            .workspace
            .active_editor()
            .map_or(1, |buffer| buffer.line_count());
        let code_left =
            self.rect.left + fonts::editor().gutter_w_for_lines(lines) + theme::CODE_PAD;
        (
            code_left + (column as f32 + 0.5) * fonts::editor().char_w,
            self.rect.top + (line as f32 + 0.5) * fonts::editor().line_h,
        )
    }
}

static LANGUAGE_CASES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[path = "signature_help_tests.rs"]
mod signature_help;

#[path = "snippet_choice_tests.rs"]
mod snippet_choice;

#[path = "code_action_lightbulb_tests.rs"]
mod code_action_lightbulb;

#[path = "conflict_buttons_tests.rs"]
mod conflict_buttons;

impl LanguageHarness {
    /// Performs a keymap action the way the key handler does.
    fn act(&mut self, action: crate::features::keymap::action::Action) {
        crate::app::language_ui::keys::perform_with(&self.state, self.rect, action);
        self.render();
    }

    fn set_cursor(&mut self, offset: usize) {
        self.state.update(|app| {
            app.workspace
                .active_editor_mut()
                .unwrap()
                .set_cursor(offset)
        });
        self.render();
    }

    fn selection(&self) -> Option<std::ops::Range<usize>> {
        self.state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .selection()
    }

    fn cursor(&self) -> usize {
        self.state.get().workspace.active_editor().unwrap().cursor()
    }

    fn popup_labels(&self) -> Vec<String> {
        self.state
            .get()
            .editor
            .language
            .popup
            .as_ref()
            .map(|p| {
                p.shown
                    .iter()
                    .map(|(at, _)| p.items[*at].label.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn until_popup(&mut self, what: &str) {
        self.until(what, |h| h.state.get().editor.language.popup.is_some());
    }
}

const NAV_SOURCE: &str = "fn alpha() {}\nsecond line\nthird\n";

impl LanguageHarness {
    fn type_text(&mut self, text: &str) {
        let rect = self.rect;
        for ch in text.chars() {
            self.state.update(|app| {
                crate::app::editor::insert_text(app, &ch.to_string(), rect);
            });
            self.render();
        }
    }

    fn document_text(&self) -> String {
        self.state
            .get()
            .workspace
            .active_editor()
            .unwrap()
            .text()
            .to_owned()
    }

    fn completion_labels(&self) -> Vec<String> {
        let app = self.state.get();
        app.editor
            .language
            .completion
            .as_ref()
            .map(|s| {
                s.shown
                    .iter()
                    .map(|shown| s.data.entries[shown.entry].item.label.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn server_log(h: &LanguageHarness, path: &std::path::Path) -> Vec<String> {
    let _ = h;
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|message| message["method"].as_str().map(str::to_owned))
        .collect()
}

fn server_responses(path: &std::path::Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message.get("method").is_none() && message.get("result").is_some())
        .collect()
}

fn on_save(kinds: &[&str], format: bool) -> impl FnOnce(&mut AppState) + use<> {
    let kinds: Vec<String> = kinds.iter().map(|k| k.to_string()).collect();
    move |app: &mut AppState| {
        app.preferences.values_mut().languages.insert(
            "rust".to_owned(),
            crate::features::settings::language::LanguageSetting {
                format_on_save: format,
                providers: [("formatting".into(), vec!["example.language-fixture".into()])].into(),
                code_actions_on_save: kinds,
            },
        );
    }
}

/// Fill of every indent guide of `code` with the cursor at `cursor`, by line
/// from the top and left to right.
fn indent_guide_fills(code: &'static str, cursor: usize) -> Vec<Vec<Option<lgui::prelude::Color>>> {
    use lgui::application::AppView;
    use lgui::core::UiScale;
    use lgui::session::UiSession;
    use std::sync::Arc;

    let rect = UiRect::new(0.0, 0.0, 420.0, 230.0);
    let view: AppView = Arc::new(move |cx| {
        let mut initial = document(code);
        initial
            .workspace
            .active_editor_mut()
            .unwrap()
            .set_cursor(cursor);
        let state = AppContext::detached(cx.state(initial));
        let git = cx.state(GitStoreSnapshot::default());
        let id = UiId::new("indent-guide-color-test");
        let focus = cx.focus_handle(id.clone());
        render(PaneId::new(1), rect, state, git, id, focus)
    });
    let mut session = UiSession::new();
    session.render_view(&view, rect, UiScale::ONE);
    let mut rows: std::collections::BTreeMap<i32, Vec<(f32, Option<lgui::prelude::Color>)>> =
        Default::default();
    for node in session.tree().nodes().iter().filter(|node| {
        node.semantics
            .as_ref()
            .is_some_and(|s| s.name.as_deref() == Some("Indent guide"))
    }) {
        rows.entry(node.layout_rect.top.round() as i32)
            .or_default()
            .push((node.layout_rect.left, node.style.fill));
    }
    rows.into_values()
        .map(|mut guides| {
            guides.sort_by(|a, b| a.0.total_cmp(&b.0));
            guides.into_iter().map(|guide| guide.1).collect()
        })
        .collect()
}

impl LanguageHarness {
    /// Rasterises the current frame to `<dir>/<name>.png` with the software surface.
    fn save_png(&self, dir: &std::ffi::OsStr, name: &str) {
        self.save_png_scaled(dir, name, lgui::core::UiScale::ONE);
    }

    /// As `save_png`, at a display scale such as 1.25.
    fn save_png_scaled(&self, dir: &std::ffi::OsStr, name: &str, scale: lgui::core::UiScale) {
        use lgui::core::PhysicalRect;
        use lgui::renderer::{FrameInfo, FrameReason};
        let physical = PhysicalRect::new(
            0,
            0,
            scale.physical_value(self.rect.width()),
            scale.physical_value(self.rect.height()),
        );
        let dirty = [physical];
        let frame = FrameInfo::new(physical, &dirty, scale, FrameReason::SceneChange, true);
        let mut surface = crate::ui::test_support::TestSurface::new(16 * 1024 * 1024);
        lgui::assets::backend::with_render_resources(
            &self.context,
            lgui::assets::backend::render_resources(),
            || {
                surface.draw(
                    &self.session.tree().scene().project_to_physical(scale),
                    &frame,
                )
            },
        )
        .unwrap();
        let mut rgba = surface.pixels().to_vec();
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        image::save_buffer(
            std::path::Path::new(dir).join(format!("{name}.png")),
            &rgba,
            physical.width() as u32,
            physical.height() as u32,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}

#[path = "editor_view_tests/completion.rs"]
mod completion;
#[path = "editor_view_tests/editing.rs"]
mod editing;
#[path = "editor_view_tests/events.rs"]
mod events;
#[path = "editor_view_tests/extension_status.rs"]
mod extension_status;
#[path = "editor_view_tests/geometry.rs"]
mod geometry;
#[path = "editor_view_tests/fold_cursor.rs"]
mod fold_cursor;
#[path = "editor_view_tests/gutter_guides.rs"]
mod gutter_guides;
#[path = "editor_view_tests/hover_navigation.rs"]
mod hover_navigation;
#[path = "editor_view_tests/ime.rs"]
mod ime;
#[path = "editor_view_tests/layout.rs"]
mod layout;
#[path = "editor_view_tests/lenses_hints.rs"]
mod lenses_hints;
#[path = "editor_view_tests/menu.rs"]
mod menu;
#[path = "editor_view_tests/multicursor.rs"]
mod multicursor;
#[path = "editor_view_tests/perf_preview.rs"]
mod perf_preview;
#[path = "editor_view_tests/rename_actions.rs"]
mod rename_actions;
#[path = "editor_view_tests/server_edits.rs"]
mod server_edits;
#[path = "editor_view_tests/sticky.rs"]
mod sticky;
#[path = "editor_view_tests/typing.rs"]
mod typing;
#[path = "editor_view_tests/vim.rs"]
mod vim;
#[path = "editor_view_tests/wrap_fold.rs"]
mod wrap_fold;
