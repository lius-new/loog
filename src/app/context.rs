//! The application's state as extensions and language services reach it.

use super::runtime::AppRuntime;
use super::state::AppState;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone)]
pub(crate) struct AppContext {
    model: Arc<Mutex<AppState>>,
    runtime: Weak<AppRuntime>,
}

impl AppContext {
    pub(crate) fn new(model: AppState, runtime: &Arc<AppRuntime>) -> Self {
        AppContext { model: Arc::new(Mutex::new(model)), runtime: Arc::downgrade(runtime) }
    }

    pub(crate) fn services(&self) -> Option<Arc<AppRuntime>> {
        self.runtime.upgrade()
    }

    /// A copy of the state as it is now.
    pub(crate) fn get(&self) -> AppState {
        self.model.lock().unwrap().clone()
    }

    /// Changes the state, and lets the services catch up.
    pub(crate) fn update<R>(&self, change: impl FnOnce(&mut AppState) -> R) -> R {
        let mut app = self.model.lock().unwrap();
        let result = change(&mut app);
        self.settle(&mut app);
        result
    }

    /// The state itself, for the window to lend its open documents to.
    pub(crate) fn lend(&self, change: impl FnOnce(&mut AppState)) {
        change(&mut self.model.lock().unwrap());
    }

    fn settle(&self, app: &mut AppState) {
        let Some(runtime) = self.services() else { return };
        if let Some(extensions) = runtime.extensions() {
            extensions.publish_resources(app);
            extensions.publish_input_mode(app);
        }
        if let Some(services) = runtime.language_services() {
            services.sync(app);
        }
        if let Some(extensions) = runtime.extensions() {
            extensions.observe(app);
        }
    }
}
