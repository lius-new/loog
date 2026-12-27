//! The services that live as long as the window.

use super::extensions::host::ExtensionHost;
use super::language_services::LanguageServices;
use crate::infrastructure::extensions::trust_store::TrustStore;
use std::sync::{Arc, OnceLock};

pub(crate) struct AppRuntime {
    trust: Arc<TrustStore>,
    language_services: Arc<LanguageServices>,
    extensions: OnceLock<Arc<ExtensionHost>>,
}

impl AppRuntime {
    pub(crate) fn new(trust: Arc<TrustStore>) -> Self {
        AppRuntime {
            trust,
            language_services: Arc::new(LanguageServices::new()),
            extensions: OnceLock::new(),
        }
    }

    pub(crate) fn trust(&self) -> &Arc<TrustStore> {
        &self.trust
    }

    pub(crate) fn language_services(&self) -> Option<Arc<LanguageServices>> {
        Some(self.language_services.clone())
    }

    pub(crate) fn extensions(&self) -> Option<Arc<ExtensionHost>> {
        self.extensions.get().cloned()
    }

    pub(crate) fn install_extensions(&self, host: ExtensionHost) {
        let _ = self.extensions.set(Arc::new(host));
    }
}
