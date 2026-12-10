//! Resource handles and their grants, restored and observed on behalf of the extensions.
use super::*;

impl ExtensionHost {
    pub(crate) fn refresh_resource_grants(&self) {
        let effects = self.inner.service.lock().unwrap().pump_workspaces();
        self.inner
            .context
            .update(|app| self.inner.apply(app, effects));
    }

    pub(crate) fn restore_resource(&self, bookmark: loog_workspace_api::session::ResourceBookmark) {
        let result = self
            .inner
            .service
            .lock()
            .unwrap()
            .restore_resource(bookmark);
        self.inner.context.update(|app| match result {
            Ok(effects) => self.inner.apply(app, effects),
            Err(error) => {
                app.report_failure(
                    "extensions",
                    "Extensions",
                    "Extension resources failed",
                    error,
                );
            }
        });
    }

    pub(crate) fn restore_resources(&self) {
        let bookmarks = self
            .inner
            .service
            .lock()
            .unwrap()
            .workspace_bookmarks
            .clone();
        for bookmark in bookmarks {
            self.restore_resource(bookmark);
        }
    }

    pub(crate) fn forget_resource(&self, resource: &loog_workspace_api::ResourceRef) {
        let effects = {
            let mut service = self.inner.service.lock().unwrap();
            service
                .workspace_bookmarks
                .retain(|bookmark| &bookmark.resource != resource);
            service.workspace_bookmarks_dirty = true;
            service.pump_workspaces()
        };
        self.inner
            .context
            .update(|app| self.inner.apply(app, effects));
    }

    pub(crate) fn request_resource(
        &self,
        scope: loog_workspace_api::ScopeId,
        operation: loog_workspace_api::Operation,
        callback: ResourceContinuation,
    ) -> Result<loog_workspace_api::RequestId, loog_workspace_api::Failure> {
        let mut service = self.inner.service.lock().unwrap();
        let changes_state = operation.changes_state();
        let request = service.resource_request(scope, operation)?;
        self.inner
            .resource_callbacks
            .lock()
            .unwrap()
            .insert(request, (changes_state, callback));
        // Deliver on a later UI turn, including immediate provider failures.
        let weak = Arc::downgrade(&self.inner);
        self.inner.application.post(move || {
            if let Some(inner) = weak.upgrade() {
                let effects = inner.service.lock().unwrap().pump_workspaces();
                inner.context.update(|app| inner.apply(app, effects));
            }
        });
        Ok(request)
    }

    pub(crate) fn observe_resource_handle(
        &self,
        scope: loog_workspace_api::ScopeId,
        capability: loog_workspace_api::Capability,
        handle: u64,
        observer: ResourceObserver,
    ) {
        self.inner
            .resource_observers
            .lock()
            .unwrap()
            .insert((scope, capability, handle), observer);
    }

    pub(crate) fn forget_resource_handle(
        &self,
        scope: loog_workspace_api::ScopeId,
        capability: loog_workspace_api::Capability,
        handle: u64,
    ) {
        self.inner
            .resource_observers
            .lock()
            .unwrap()
            .remove(&(scope, capability, handle));
    }

    pub(crate) fn cancel_resource(&self, request: loog_workspace_api::RequestId) {
        self.inner.service.lock().unwrap().resource_cancel(request);
        let weak = Arc::downgrade(&self.inner);
        self.inner.application.post(move || {
            if let Some(inner) = weak.upgrade() {
                let effects = inner.service.lock().unwrap().pump_workspaces();
                inner.context.update(|app| inner.apply(app, effects));
            }
        });
    }
}
