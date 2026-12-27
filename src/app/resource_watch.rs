//! Changes reported by folders in another environment are not followed yet.

use super::context::AppContext;
use loog_workspace_api::{Notification, ScopeId};

pub(crate) fn notify(_context: &AppContext, _scope: ScopeId, _event: Notification) {}
