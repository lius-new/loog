//! Edits that also create, rename and remove files.

use super::edit::Request;
use crate::app::context::AppContext;
use crate::app::state::AppState;

pub(crate) fn apply_guarded(
    context: &AppContext,
    request: Request,
    valid: std::sync::Arc<dyn Fn(&AppState) -> bool + Send + Sync>,
) {
    if valid(&context.get()) {
        super::edit::apply(context, request);
    }
}
