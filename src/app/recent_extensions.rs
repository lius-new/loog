//! What extensions ask of the recent list. The window holds the list, so the
//! requests are passed on to it.
//!
//! Nothing here names an extension or reads what an entry points to.

use super::state::AppState;
use crate::ui::recents::Asked;

pub(crate) fn apply(
    app: &mut AppState,
    id: &str,
    version: &str,
    requests: Vec<loog_extension_host::RecentRequest>,
) {
    app.recent_asked.push(Asked::Entries { owner: id.to_owned(), version: version.to_owned(), requests });
}

/// Drop everything `id` registered, as when the extension is uninstalled.
pub(crate) fn forget_owner(app: &mut AppState, id: &str) {
    app.recent_asked.push(Asked::Uninstalled(id.to_owned()));
}
