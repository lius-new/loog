//! Folders that live in another environment are not shown by this window yet.

use super::context::AppContext;
use loog_workspace_api::{ProviderPath, ScopeId};

pub(crate) fn directory(_context: &AppContext, _scope: ScopeId, _path: ProviderPath, _more: bool) {}
