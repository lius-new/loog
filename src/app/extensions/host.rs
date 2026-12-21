//! Connects the extension service to the executor thread and the UI thread.
use super::{Effect, ExtensionService, LanguageAsk};
use crate::app::context::AppContext;
use crate::app::language_services::ExternalAnswers;
use crate::app::state::AppState;
use crate::domain::identity::FileId;
use crate::domain::language::Registry;
use crate::features::language_service::capabilities::PositionEncoding;
use crate::features::providers::{Cancellation, Part, PartSink, RequestSpec};
use crate::infrastructure::extensions::processes;
use crate::infrastructure::extensions::tasks;
use crate::infrastructure::extensions::trust_store::TrustStore;
use crate::infrastructure::extensions::watches;
use crate::infrastructure::extensions::{Event, Executor, Job, Outcome};
use crate::infrastructure::language_packs::{self, ExtensionSources};
use lgui::ApplicationHandle;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

struct Inner {
    session: u64,
    service: Mutex<ExtensionService>,
    executor: OnceLock<Executor>,
    runner: OnceLock<tasks::Runner>,
    processes: OnceLock<processes::Runner>,
    watches: OnceLock<watches::Runner>,
    /// The host's own handle, so background work can come back to it.
    self_ref: OnceLock<std::sync::Weak<Inner>>,
    trust: Arc<TrustStore>,
    user_settings: Option<PathBuf>,
    context: AppContext,
    application: ApplicationHandle,
    /// What to do when a save chain ends, by chain number.
    saves: Mutex<std::collections::HashMap<u64, SaveContinuation>>,
    resource_callbacks:
        Mutex<BTreeMap<loog_workspace_api::RequestId, (bool, ResourceContinuation)>>,
    resource_observers: Mutex<
        BTreeMap<
            (
                loog_workspace_api::ScopeId,
                loog_workspace_api::Capability,
                u64,
            ),
            ResourceObserver,
        >,
    >,
    /// Where the answers of a language request go, with how many are still owed.
    language_sinks: Mutex<std::collections::HashMap<u64, (PartSink, usize)>>,
    next_language: std::sync::atomic::AtomicU64,
    hooked: std::sync::atomic::AtomicBool,
    /// The resource revision last published.
    resources_seen: std::sync::atomic::AtomicU64,
    language_sources: OnceLock<Mutex<Option<BTreeMap<String, u64>>>>,
    /// The registry index and what is being done with it.
    registry: Mutex<registry::State>,
}

mod effects;
mod lifecycle;
mod preview;
mod publishing;
mod registry;
#[cfg(test)]
mod resource_acceptance;
mod resources;
mod startup;

/// Runs on the UI thread when the participants are done; `true` means write the files.
pub(crate) type SaveContinuation = Box<dyn FnOnce(&AppContext, bool) + Send>;
pub(crate) type ResourceContinuation = Box<
    dyn FnOnce(&mut AppState, Result<loog_workspace_api::Answer, loog_workspace_api::Failure>)
        + Send,
>;
pub(crate) type ResourceObserver = Arc<
    dyn Fn(Result<loog_workspace_api::Notification, loog_workspace_api::Failure>) + Send + Sync,
>;

fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

impl Drop for Inner {
    fn drop(&mut self) {
        for observer in std::mem::take(self.resource_observers.get_mut().unwrap()).into_values() {
            observer(Err(loog_workspace_api::Failure::new(
                loog_workspace_api::FailureKind::Unavailable,
                "Resource provider stopped",
            )));
        }
        if let Some(runner) = self.watches.get() {
            runner.cancel_all();
        }
        if let Some(runner) = self.processes.get() {
            runner.cancel_all();
        }
        if let Some(runner) = self.runner.get() {
            runner.cancel_all();
        }
    }
}

impl Inner {
    /// Tell an extension what the person did with a notification it raised: an action
    /// when `action` is given, a dismissal otherwise.
    fn notification_event(&self, id: &str, generation: u64, key: String, action: Option<String>) {
        if let Some(executor) = self.executor.get() {
            executor.submit(Job::Notification {
                id: id.to_owned(),
                generation,
                key,
                action,
            });
        }
    }

    /// Hand what the user did in the palette to the extension it is for.
    fn palette_event(&self, id: &str, generation: u64, event: loog_extension_host::PaletteEvent) {
        if let Some(executor) = self.executor.get() {
            executor.submit(Job::PaletteEvent {
                id: id.to_owned(),
                generation,
                event,
            });
        }
    }

    /// Show the system file dialog an extension asked for and answer it. The
    /// dialog blocks, so it runs on the application thread outside any state update.
    fn pick_file(&self, id: &str, generation: u64, request: u64, title: String) {
        let weak = self.self_ref.get().cloned();
        let id = id.to_owned();
        self.application.post(move || {
            let options = lgui::dialogs::FileDialogOptions::new().title(title);
            let path = lgui::dialogs::system_file_dialogs()
                .pick_file(&options)
                .map(|path| path.to_string_lossy().into_owned());
            if let Some(inner) = weak.and_then(|weak| weak.upgrade()) {
                inner.palette_event(
                    &id,
                    generation,
                    loog_extension_host::PaletteEvent::File(
                        loog_extension_host::PaletteFilePicked { request, path },
                    ),
                );
            }
        });
    }
}

/// The outcome of a workspace edit that changed `changed` documents: the
/// transaction it ran in and the version of the single document it touched.
fn committed_outcome(app: &AppState, changed: usize) -> Outcome {
    let transaction = if changed == 0 {
        0
    } else {
        app.editor.language.next_transaction
    };
    let version = app
        .editor
        .language
        .transactions
        .get(&transaction)
        .filter(|documents| documents.len() == 1)
        .and_then(|documents| app.workspace.documents.get(&documents[0]))
        .map_or(0, |document| document.buffer.version());
    Outcome::Committed {
        transaction,
        version,
    }
}

/// Lets hover, definition, outline, signature and inlay requests of the
/// language UI reach extension providers (see `LanguageServices::request`).
struct LanguageHook {
    inner: std::sync::Weak<Inner>,
}

impl ExternalAnswers for LanguageHook {
    fn document_languages(&self, languages: Vec<(PathBuf, String)>) {
        if let Some(inner) = self.inner.upgrade() {
            inner.service.lock().unwrap().document_languages = languages.into_iter().collect();
        }
    }
    fn files_changed(&self, change: crate::features::providers::FileChange) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let context = inner.context.clone();
        let weak = self.inner.clone();
        inner.application.clone().post(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            context.update(|app| {
                let effects = inner
                    .service
                    .lock()
                    .unwrap()
                    .workspace_files_changed(app, change);
                inner.apply(app, effects);
            });
        });
    }
    fn saved(&self, saved: crate::domain::document::SaveSnapshot) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let context = inner.context.clone();
        let weak = self.inner.clone();
        inner.application.clone().post(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            context.update(|app| {
                let effects = inner.service.lock().unwrap().document_saved(app, saved);
                inner.apply(app, effects);
            });
        });
    }
    fn capabilities(
        &self,
        path: Option<&loog_workspace_api::ResourceRef>,
    ) -> Vec<crate::app::language_services::CapabilitySource> {
        let Some(inner) = self.inner.upgrade() else {
            return Vec::new();
        };
        inner.service.lock().unwrap().capability_sources(path)
    }
    fn expected(&self, spec: &RequestSpec) -> usize {
        let Some(inner) = self.inner.upgrade() else {
            return 0;
        };
        let registry = Registry::builtin();
        let service = inner.service.lock().unwrap();
        let language = if let Some(path) = spec.resource.local_path() {
            service
                .document_languages
                .get(path)
                .cloned()
                .unwrap_or_else(|| registry.resolve_path(path).definition().name.to_string())
        } else {
            let Some(language) = service.resource_documents.language(&spec.resource) else {
                return 0;
            };
            language.to_owned()
        };
        service
            .matching_language_providers_for(
                spec.feature,
                &language,
                spec.target,
                spec.server.as_deref(),
                Some(&spec.resource),
            )
            .len()
    }

    fn ask(&self, spec: RequestSpec, expected: usize, sink: PartSink) -> Option<Cancellation> {
        let inner = self.inner.upgrade()?;
        let token = inner.next_language.fetch_add(1, Ordering::Relaxed);
        // The request is made on the UI thread, possibly inside an update; the
        // providers are asked from the next turn of the application.
        let application = inner.application.clone();
        let requested = self.inner.clone();
        application.post(move || {
            if !sink.is_live() {
                return;
            }
            let Some(inner) = requested.upgrade() else {
                return;
            };
            let context = inner.context.clone();
            context.update(|app| {
                let ask = LanguageAsk {
                    feature: spec.feature,
                    resource: spec.resource.clone(),
                    stamp: spec.stamp,
                    start: spec.start,
                    end: spec.end,
                    extra: spec.extra.clone(),
                    target: spec.target,
                    server: spec.server.clone(),
                    timeout: spec.timeout,
                };
                let mut effects = Vec::new();
                let asked =
                    inner
                        .service
                        .lock()
                        .unwrap()
                        .request_language(app, &ask, token, &mut effects);
                // The tokens of providers that were not asked still owe an answer.
                for _ in asked..expected {
                    sink.deliver(None);
                }
                if asked > 0 {
                    inner
                        .language_sinks
                        .lock()
                        .unwrap()
                        .insert(token, (sink, asked));
                }
                inner.apply(app, effects);
            });
            crate::app::language_ui::tick(&context);
        });
        let cancelled = self.inner.clone();
        Some(Arc::new(move || {
            let cancelled = cancelled.clone();
            application.post(move || {
                let Some(inner) = cancelled.upgrade() else {
                    return;
                };
                let context = inner.context.clone();
                context.update(|app| {
                    let mut effects = Vec::new();
                    {
                        let mut service = inner.service.lock().unwrap();
                        let requests = service
                            .language_calls
                            .iter()
                            .filter(|(_, t)| **t == token)
                            .map(|(request, _)| *request)
                            .collect::<Vec<_>>();
                        for request in requests {
                            service.cancel_provider(request, &mut effects);
                        }
                    }
                    inner.apply(app, effects);
                    inner.language_sinks.lock().unwrap().remove(&token);
                });
            });
        }))
    }
}

/// The running extension subsystem of one mounted application.
pub(crate) struct ExtensionHost {
    inner: Arc<Inner>,
}

impl Drop for ExtensionHost {
    fn drop(&mut self) {
        let session = self.inner.service.lock().unwrap().ui_session;
        let context = self.inner.context.clone();
        let saves = std::mem::take(&mut *self.inner.saves.lock().unwrap());
        let resources = std::mem::take(&mut *self.inner.resource_callbacks.lock().unwrap());
        self.inner.application.post(move || {
            context.update(|app| {
                app.extension_widgets.end_session(session);
                if app.explorer.resources.session == session {
                    app.explorer.resources.sync(Vec::new());
                }
                for (changes_state, callback) in resources.into_values() {
                    callback(
                        app,
                        Err(loog_workspace_api::Failure::new(
                            if changes_state {
                                loog_workspace_api::FailureKind::UnknownOutcome
                            } else {
                                loog_workspace_api::FailureKind::Unavailable
                            },
                            "Resource subsystem stopped",
                        )),
                    );
                }
            });
            for then in saves.into_values() {
                then(&context, false);
            }
        });
    }
}

impl ExtensionHost {
    /// Tell an extension what the user did in the command palette.
    pub(crate) fn palette_event(
        &self,
        id: &str,
        generation: u64,
        event: loog_extension_host::PaletteEvent,
    ) {
        self.inner.palette_event(id, generation, event);
    }

    pub(crate) fn load_package(&self, dir: &Path) -> Result<String, String> {
        let mut service = self.inner.service.lock().unwrap();
        let id = service.load_package(dir)?;
        // Local development packages are granted what they declare; a packaged
        // install flow would ask the user instead (design §9).
        service.grant_declared(&id);
        Ok(id)
    }

    pub(crate) fn commands(&self) -> Vec<(String, String)> {
        self.inner.service.lock().unwrap().commands()
    }

    pub(crate) fn run_command(&self, context: &AppContext, command: &str) {
        context.update(|app| {
            let effects = self.inner.service.lock().unwrap().run_command(app, command);
            self.inner.apply(app, effects);
        });
    }

    /// What running extensions offer to run while the active document is in `language`.
    pub(crate) fn runnable_rows(
        &self,
        language: Option<&str>,
    ) -> Vec<super::runnable_sets::RunnableRow> {
        self.inner.service.lock().unwrap().runnable_rows(language)
    }

    /// The person chose a runnable item in the palette.
    pub(crate) fn run_runnable(
        &self,
        context: &AppContext,
        owner: &str,
        generation: u64,
        set: &str,
        item: &str,
    ) {
        context.update(|app| {
            let effects = self
                .inner
                .service
                .lock()
                .unwrap()
                .run_runnable(owner, generation, set, item);
            self.inner.apply(app, effects);
        });
    }

    /// A key rule sent `keys` to an extension's hook.
    pub(crate) fn run_hook(&self, context: &AppContext, hook: &str, keys: &str) {
        context.update(|app| {
            let effects = self.inner.service.lock().unwrap().run_hook(hook, keys);
            self.inner.apply(app, effects);
        });
    }

    /// The palette rows kept for extensions that are not running.
    pub(crate) fn retained_rows(&self) -> Vec<(String, Vec<loog_extension_host::PaletteEntry>)> {
        self.inner.service.lock().unwrap().retained_rows()
    }

    /// What the recent list needs to know about the extension that owns an entry.
    pub(crate) fn recent_status(&self, owner: &str, version: Option<&str>) -> super::RecentStatus {
        self.inner
            .service
            .lock()
            .unwrap()
            .recent_status(owner, version)
    }

    /// An entry of the recent list was chosen: start its extension and hand it the key.
    pub(crate) fn activate_recent(&self, context: &AppContext, owner: &str, key: &str) {
        context.update(|app| {
            let effects = self
                .inner
                .service
                .lock()
                .unwrap()
                .activate_recent(owner, key);
            self.inner.apply(app, effects);
        });
    }

    /// The person removed an entry the extension had put in the recent list.
    pub(crate) fn recent_removed(&self, context: &AppContext, owner: &str, key: &str) {
        context.update(|app| {
            let effects = self
                .inner
                .service
                .lock()
                .unwrap()
                .recent_removed(owner, key);
            self.inner.apply(app, effects);
        });
    }

    /// A kept palette row was chosen: start its extension and hand it the row's id.
    pub(crate) fn choose_retained_entry(&self, context: &AppContext, owner: &str, entry: &str) {
        context.update(|app| {
            let effects = self
                .inner
                .service
                .lock()
                .unwrap()
                .choose_retained_entry(owner, entry);
            self.inner.apply(app, effects);
        });
    }

    /// What the confirmation of a link may say, or why the link cannot reach its extension.
    pub(crate) fn link_target(&self, id: &str, route: &str) -> Result<super::LinkTarget, String> {
        self.inner.service.lock().unwrap().link_target(id, route)
    }

    /// Hand a confirmed link to its extension, starting it if needed. One that is not
    /// answered in time is reported.
    pub(crate) fn deliver_link(
        &self,
        context: &AppContext,
        id: &str,
        route: &str,
        params: Vec<(String, String)>,
    ) {
        context.update(|app| {
            let effects = self
                .inner
                .service
                .lock()
                .unwrap()
                .deliver_link(id, route, params);
            self.inner.apply(app, effects);
        });
        let inner = Arc::downgrade(&self.inner);
        let context = self.inner.context.clone();
        let application = self.inner.application.clone();
        std::thread::spawn(move || {
            std::thread::sleep(super::links::ANSWER_WITHIN + std::time::Duration::from_millis(100));
            application.post(move || {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                context.update(|app| {
                    let effects = inner
                        .service
                        .lock()
                        .unwrap()
                        .expire_links(std::time::Instant::now());
                    inner.apply(app, effects);
                });
            });
        });
    }

    #[cfg(test)]
    pub(crate) fn service(&self) -> std::sync::MutexGuard<'_, ExtensionService> {
        self.inner.service.lock().unwrap()
    }

    pub(crate) fn ui_event(
        &self,
        app: &AppState,
        origin: crate::features::extensions::ui::Origin,
        payload: crate::features::extensions::ui::Payload,
    ) {
        let effects = self
            .inner
            .service
            .lock()
            .unwrap()
            .ui_event(app, origin, payload);
        self.submit(effects);
    }

    fn submit(&self, effects: Vec<Effect>) {
        for effect in effects {
            if let (Effect::Submit(job), Some(executor)) = (effect, self.inner.executor.get()) {
                executor.submit(job);
            }
        }
    }

    /// Tell subscribed extensions about document changes this update made.
    pub(crate) fn observe(&self, app: &AppState) {
        crate::app::perf::stage("extensions.attach-hook", || self.attach_language_hook());
        // The application thread waits here while another thread holds the service.
        let mut service = crate::app::perf::stage("extensions.service-lock", || {
            self.inner.service.lock().unwrap()
        });
        let effects =
            crate::app::perf::stage("extensions.service-observe", || service.observe(app));
        drop(service);
        crate::app::perf::stage("extensions.submit", || self.submit(effects));
    }
}

#[cfg(test)]
mod lifetime_tests {
    use super::*;
    #[test]
    fn an_extension_completion_and_its_resolve_reach_the_native_ui_without_a_host_server() {
        let cache = super::super::tests::precompiled_cache().clone();
        let mut app = AppState::new();
        let path =
            std::env::temp_dir().join(format!("loog-provider-native-{}.txt", std::process::id()));
        let file = app.workspace.open_path(path.clone(), "lo".into());
        app.workspace.active_editor_mut().unwrap().set_cursor(2);
        app.preferences.values_mut().file_associations.push(
            crate::features::settings::rules::FileAssociation {
                pattern: path.file_name().unwrap().to_string_lossy().into_owned(),
                language: "rust".into(),
            },
        );
        app.refresh_language_rules();
        assert_eq!(
            app.workspace.documents[&file]
                .meta
                .lang
                .definition()
                .name
                .as_ref(),
            "rust"
        );
        let language = app
            .workspace
            .documents
            .values()
            .next()
            .unwrap()
            .meta
            .lang
            .definition()
            .name
            .to_string();
        let ui = crate::app::test_support::SavingUi::new(app);
        ui.runtime
            .install_language_services(crate::app::language_services::LanguageServices::new());
        let host = ExtensionHost::start(
            ui.state.clone(),
            ui.tasks.application(),
            cache,
            Arc::new(TrustStore::default()),
            None,
        )
        .unwrap();
        let manifest = serde_json::json!({"schema":1,"id":"example.tools","version":"0.1.0","api":"loog:extension@0.1.0","component":"extension.wasm","activation":[],"capabilities":["documents.read","languages"],"contributes":{"language_service":{"providers":[{"id":"example.tools.complete","kind":"completion","selector":{"languages":[language]}}]}}}).to_string();
        host.load_package(&super::super::tests::package_dir_with(
            "native-completion",
            &manifest,
        ))
        .unwrap();
        host.inner.service.lock().unwrap().set_clock(|| 0);
        ui.runtime.install_extensions(host);
        ui.state
            .update(|app| crate::app::language_ui::completion::request(&ui.state, app, true, None));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while ui
            .state
            .get()
            .editor
            .language
            .completion
            .as_ref()
            .is_none_or(|s| s.data.entries.is_empty())
        {
            ui.tasks.run_all();
            assert!(
                std::time::Instant::now() < deadline,
                "completion did not reach the UI"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        ui.state.update(|app| {
            let session = app.editor.language.completion.as_mut().unwrap();
            let index = session
                .shown
                .iter()
                .position(|shown| session.data.entries[shown.entry].item.label == "loog_world")
                .unwrap();
            session.set_selected(index);
            crate::app::language_ui::completion::resolve_selected(&ui.state, app);
        });
        while !ui
            .state
            .get()
            .editor
            .language
            .completion
            .as_ref()
            .unwrap()
            .data
            .entries
            .iter()
            .any(|e| {
                e.item
                    .documentation
                    .as_ref()
                    .is_some_and(|doc| doc.contains("world"))
            })
        {
            ui.tasks.run_all();
            assert!(
                std::time::Instant::now() < deadline,
                "resolve did not return to its originating provider"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(
            !ui.runtime
                .language_services()
                .unwrap()
                .capability_sources(None)
                .is_empty()
        );
        ui.runtime.clear_extensions();
        ui.runtime.clear_language_services();
    }
    #[test]
    fn a_replaced_resource_session_rejects_old_results_and_old_drop_keeps_new_roots() {
        use loog_workspace_api::{
            Answer, Delivery, EnvironmentKey, FailureKind, PresentedRoot, ResourceRef,
        };
        let ui = crate::app::test_support::SavingUi::new(AppState::new());
        let make = || {
            ExtensionHost::start(
                ui.state.clone(),
                ui.tasks.application(),
                std::env::temp_dir().join("loog-resource-session-cache"),
                Arc::new(TrustStore::default()),
                None,
            )
            .unwrap()
        };
        let old = make();
        ui.tasks.run_all();
        let result = Arc::new(Mutex::new(None));
        let received = result.clone();
        old.inner.resource_callbacks.lock().unwrap().insert(
            1,
            (
                false,
                Box::new(move |_, value| {
                    *received.lock().unwrap() = Some(value);
                }),
            ),
        );
        let new = make();
        ui.tasks.run_all();
        let root = PresentedRoot {
            scope: 1,
            resource: ResourceRef::provided(
                EnvironmentKey::new("fixture", "new").unwrap(),
                "opaque:root",
            )
            .unwrap(),
            name: "New session".into(),
            capabilities: vec![],
            badge: None,
        };
        ui.state.update(|app| {
            app.explorer.resources.sync(vec![root.clone()]);
            old.inner.apply(
                app,
                vec![
                    Effect::ResourceRoots(Vec::new()),
                    Effect::ResourceDelivery(Delivery::Complete {
                        request: 1,
                        result: Ok(Answer::Ok),
                    }),
                ],
            );
        });
        ui.tasks.run_all();
        assert_eq!(
            result.lock().unwrap().take().unwrap().unwrap_err().kind,
            FailureKind::Unavailable
        );
        drop(old);
        ui.tasks.run_all();
        assert_eq!(ui.state.get().explorer.resources.roots[0].descriptor, root);
        drop(new);
        ui.tasks.run_all();
        assert!(ui.state.get().explorer.resources.roots.is_empty());
    }

    #[test]
    fn unloading_the_host_releases_its_runners_and_executor() {
        let queue = crate::app::test_support::UiTasks::default();
        let state = crate::app::test_support::live(AppState::new());
        let host = ExtensionHost::start(
            state,
            queue.application(),
            std::env::temp_dir().join("loog-host-lifetime-cache"),
            Arc::new(TrustStore::default()),
            None,
        )
        .unwrap();
        let observed = Arc::downgrade(&host.inner);
        drop(host);
        assert!(
            observed.upgrade().is_none(),
            "background sinks must not retain the owning host"
        );
        queue.run_all();
    }
}
