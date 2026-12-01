//! Explicit application command context. Reactive values contain no service handles.
use super::{runtime::AppRuntime, state::AppState};
use std::{
    ops::Deref,
    sync::{Arc, Weak},
};
#[derive(Clone)]
pub(crate) struct AppContext {
    model: lgui::prelude::State<AppState>,
    runtime: Weak<AppRuntime>,
}
impl AppContext {
    pub(crate) fn detached(model: lgui::prelude::State<AppState>) -> Self {
        Self {
            model,
            runtime: Weak::new(),
        }
    }
    /// A copy of the application state. The framework's `State::get` clones its value
    /// on every call, so a read costs as much as the state is big: what is in it
    /// should be cheap to clone. Timed, to show what the reads of one update cost.
    pub(crate) fn get(&self) -> AppState {
        super::perf::stage("state.get", || self.model.get())
    }
    pub(crate) fn with_runtime(mut self, runtime: &Arc<AppRuntime>) -> Self {
        self.runtime = Arc::downgrade(runtime);
        self
    }
    fn invalidate_cancelled(&self, before: Option<u64>, app: &AppState) {
        if before.is_some() && app.editor.pending_file.is_none() {
            if let Some(loader) = self.services().and_then(|r| r.file_loader()) {
                loader.invalidate();
            }
        }
    }
    /// Judges trust against the folders that are open, and asks about the ones
    /// nobody has decided on, before anything that runs programs asks.
    fn sync_trust(&self, app: &mut AppState) {
        if let Some(runtime) = self.services() {
            super::trust_prompt::sync(app, runtime.trust(), |language| {
                runtime
                    .extensions()
                    .is_some_and(|host| host.serves_language(language))
            });
        }
    }
    fn sync_extension_resources(&self, app: &mut AppState) -> bool {
        self.services()
            .and_then(|runtime| runtime.extensions())
            .is_some_and(|host| host.publish_resources(app))
    }
    /// Tells the language servers about document changes this update made.
    fn sync_document_services(&self, app: &AppState) {
        if let Some(services) = self.services().and_then(|r| r.language_services()) {
            super::perf::stage("language-services.sync", || services.sync(app));
        }
        if let Some(markdown) = self.services().and_then(|r| r.markdown()) {
            super::perf::stage("markdown.sync", || markdown.sync(app));
        }
        if let Some(extensions) = self.services().and_then(|r| r.extensions()) {
            super::perf::stage("extensions.observe", || extensions.observe(app));
        }
    }
    pub(crate) fn update(&self, change: impl FnOnce(&mut AppState)) {
        self.model.update(|app| {
            let started = std::time::Instant::now();
            let before = app.editor.pending_file.as_ref().map(|p| p.generation);
            super::perf::stage("change", || change(app));
            super::perf::stage("extension-resources", || self.sync_extension_resources(app));
            super::perf::stage("markdown-sources", || {
                super::markdown_view::sync_sources(app)
            });
            app.editor
                .markdown_views
                .retain(|id, _| app.workspace.views.contains_key(id));
            super::image_preview::cleanup(app);
            super::file_preview::cleanup(self, app);
            self.invalidate_cancelled(before, app);
            super::perf::stage("trust", || self.sync_trust(app));
            self.sync_document_services(app);
            super::perf::stage("language-ui.observe", || {
                super::language_ui::observe(self, app)
            });
            super::perf::finish("update", started.elapsed());
        });
    }
    pub(crate) fn try_update(&self, change: impl FnOnce(&mut AppState) -> bool) -> bool {
        self.model.try_update(|app| {
            let started = std::time::Instant::now();
            let before = app.editor.pending_file.as_ref().map(|p| p.generation);
            let changed = super::perf::stage("change", || change(app));
            let changed =
                super::perf::stage("extension-resources", || self.sync_extension_resources(app))
                    || changed;
            super::image_preview::cleanup(app);
            super::file_preview::cleanup(self, app);
            if changed {
                super::perf::stage("markdown-sources", || {
                    super::markdown_view::sync_sources(app)
                });
            }
            self.invalidate_cancelled(before, app);
            super::perf::stage("trust", || self.sync_trust(app));
            self.sync_document_services(app);
            super::perf::stage("language-ui.observe", || {
                super::language_ui::observe(self, app)
            });
            super::perf::finish("try_update", started.elapsed());
            changed
        })
    }
    pub(crate) fn model(&self) -> lgui::prelude::State<AppState> {
        self.model.clone()
    }
    pub(crate) fn services(&self) -> Option<Arc<AppRuntime>> {
        self.runtime.upgrade()
    }
}
impl Deref for AppContext {
    type Target = lgui::prelude::State<AppState>;
    fn deref(&self) -> &Self::Target {
        &self.model
    }
}
