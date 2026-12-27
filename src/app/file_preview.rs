//! What the rest of the application tells the window about previews.

use super::context::AppContext;
use super::state::AppState;

/// The window stops the previews of `owner`, or all of them, when it next looks.
pub(crate) fn retire_owner(_context: &AppContext, app: &mut AppState, owner: Option<&str>) {
    app.retired_previews.push(owner.map(str::to_owned));
}
