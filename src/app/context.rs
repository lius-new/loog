//! Explicit application command context. Reactive values contain no service handles.
use super::{runtime::AppRuntime, state::AppState};
use std::sync::{Arc, Weak};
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
        if before.is_some()
            && app.editor.pending_file.is_none()
            && let Some(loader) = self.services().and_then(|r| r.file_loader())
        {
            loader.invalidate();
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
            .is_some_and(|host| host.publish_resources(app) | host.publish_input_mode(app))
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
    /// What follows every change of the state, the same for `update` and
    /// `try_update`: derived data and services catch up. `changed` says whether the
    /// change may have touched what the Markdown views and their sources derive from;
    /// a change that reports none (pointer geometry, say) skips that work. Returns
    /// whether the state changed, counting what the extensions published.
    fn settle(&self, app: &mut AppState, before: Option<u64>, changed: bool) -> bool {
        let changed =
            super::perf::stage("extension-resources", || self.sync_extension_resources(app))
                || changed;
        if changed {
            super::perf::stage("markdown-sources", || {
                super::markdown_view::sync_sources(app)
            });
            app.editor
                .markdown_views
                .retain(|id, _| app.workspace.views.contains_key(id));
        }
        super::image_preview::cleanup(app);
        super::file_preview::cleanup(self, app);
        self.invalidate_cancelled(before, app);
        super::perf::stage("trust", || self.sync_trust(app));
        super::overwrite_prompt::sync(app);
        self.sync_document_services(app);
        super::perf::stage("language-ui.observe", || {
            super::language_ui::observe(self, app)
        });
        changed
    }
    pub(crate) fn update(&self, change: impl FnOnce(&mut AppState)) {
        self.model.update(|app| {
            let started = std::time::Instant::now();
            let before = app.editor.pending_file.as_ref().map(|p| p.generation);
            super::perf::stage("change", || change(app));
            self.settle(app, before, true);
            super::perf::finish("update", started.elapsed());
        });
    }
    pub(crate) fn try_update(&self, change: impl FnOnce(&mut AppState) -> bool) -> bool {
        self.model.try_update(|app| {
            let started = std::time::Instant::now();
            let before = app.editor.pending_file.as_ref().map(|p| p.generation);
            let changed = super::perf::stage("change", || change(app));
            let changed = self.settle(app, before, changed);
            super::perf::finish("try_update", started.elapsed());
            changed
        })
    }
    /// The raw state, for what binds a part of it to a widget (`StateAccess::project`,
    /// `InputBinding`) and for bookkeeping that must not invalidate anything. A write
    /// through it skips everything `update` and `try_update` do afterwards (see
    /// `settle`), so a change that other state or a service follows goes through them.
    pub(crate) fn model(&self) -> lgui::prelude::State<AppState> {
        self.model.clone()
    }
    pub(crate) fn services(&self) -> Option<Arc<AppRuntime>> {
        self.runtime.upgrade()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lgui::{
        application::{AppView, ApplicationContext},
        core::{UiRect, UiScale},
        session::UiSession,
    };
    use std::sync::{Arc, Mutex};

    fn context_with(app: AppState) -> AppContext {
        let exposed = Arc::new(Mutex::new(None::<AppContext>));
        let output = exposed.clone();
        let app = Mutex::new(Some(app));
        let view: AppView = Arc::new(move |cx| {
            let app = app.lock().unwrap().take();
            let state = AppContext::detached(cx.state_with(|| app.unwrap_or_else(AppState::new)));
            *output.lock().unwrap() = Some(state);
            lgui::prelude::group(UiRect::new(0.0, 0.0, 10.0, 10.0))
        });
        let context = ApplicationContext::empty(Default::default());
        let _text = crate::ui::test_support::install_text_environment(&context);
        UiSession::new().render_view(&view, UiRect::new(0.0, 0.0, 10.0, 10.0), UiScale::ONE);
        let state = exposed.lock().unwrap().clone();
        state.unwrap()
    }

    /// `update` and `try_update` leave the state in the same shape: the Markdown state
    /// of a view that is gone is dropped by either, once the change reports a change.
    #[test]
    fn both_updates_drop_markdown_state_of_closed_views() {
        let mut app = AppState::new();
        app.workspace
            .open_path(std::path::PathBuf::from("C:/p/a.md"), "# a\n".into());
        let view = *app.workspace.views.keys().next().unwrap();
        app.editor.markdown_views.insert(view, Default::default());
        let state = context_with(app);

        assert!(!state.try_update(|app| {
            app.workspace.views.remove(&view);
            false
        }));
        assert!(
            state.get().editor.markdown_views.contains_key(&view),
            "a change that reports none is not looked at"
        );
        assert!(state.try_update(|_| true));
        assert!(
            !state.get().editor.markdown_views.contains_key(&view),
            "try_update left the Markdown state of a closed view behind"
        );

        let mut app = state.get();
        app.editor.markdown_views.insert(view, Default::default());
        let state = context_with(app);
        state.update(|_| {});
        assert!(!state.get().editor.markdown_views.contains_key(&view));
    }
}
