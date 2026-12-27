//! There is no list of recent places yet for extensions to add to.

use super::state::AppState;

pub(crate) fn apply(
    _app: &mut AppState,
    _id: &str,
    _version: &str,
    _requests: Vec<loog_extension_host::RecentRequest>,
) {
}

pub(crate) fn forget_owner(_app: &mut AppState, _id: &str) {}
