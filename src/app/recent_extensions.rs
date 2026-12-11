//! Where the recent list meets extensions: what an extension registers, whether its entry can
//! be opened now, how a chosen entry reaches its owner, and telling the owner when the person
//! removed one.
//!
//! Nothing here names an extension or reads what an entry points to.
use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::domain::recent::{Owner, RecentEntry, RecentId};
use crate::features::localization::tr;

/// What an extension asked to add to or take off the list, in order. The entry is labeled with
/// the extension's id as its owner and the package version it was registered by, so it can be
/// told apart from an entry of an updated package.
pub(crate) fn apply(
    app: &mut AppState,
    id: &str,
    version: &str,
    requests: Vec<loog_extension_host::RecentRequest>,
) {
    use loog_extension_host::RecentRequest;
    let owner = Owner::Extension(id.to_owned());
    for request in requests {
        match request {
            RecentRequest::Remember { key, entry } => {
                let built = RecentEntry::new(owner.clone(), key, &entry.label)
                    .and_then(|built| match &entry.detail {
                        Some(detail) => built.with_detail(detail),
                        None => Ok(built),
                    })
                    .map(|built| match &entry.icon {
                        Some(icon) => built.with_icon(icon),
                        None => built,
                    })
                    .map(|built| built.with_version(version));
                match built {
                    Ok(built) => app.explorer.model.recents_mut().remember(built),
                    Err(refusal) => crate::features::output::extension_log(
                        id,
                        crate::features::output::Level::Warn,
                        &format!("a recent entry was refused: {refusal}"),
                    ),
                }
            }
            RecentRequest::Forget { key } => {
                app.explorer
                    .model
                    .recents_mut()
                    .forget(&RecentId::new(owner.clone(), key));
            }
        }
    }
    crate::app::explorer::persist_workspace(app);
}

/// Drop everything `id` registered, as when the extension is uninstalled.
pub(crate) fn forget_owner(app: &mut AppState, id: &str) {
    let owner = Owner::Extension(id.to_owned());
    if app
        .explorer
        .model
        .recents_mut()
        .retain(|entry| entry.owner != owner)
        > 0
    {
        crate::app::explorer::persist_workspace(app);
    }
}

/// What the recent list needs to know about the owner of `entry`: its name, and whether the
/// entry can be opened now.
pub(crate) struct Status {
    pub name: Option<String>,
    pub availability: Result<(), String>,
}

pub(crate) fn status(state: &AppContext, entry: &RecentEntry) -> Status {
    let Owner::Extension(owner) = &entry.owner else {
        return Status {
            name: None,
            availability: Ok(()),
        };
    };
    match state.services().and_then(|runtime| runtime.extensions()) {
        Some(host) => {
            let found = host.recent_status(owner, entry.version.as_deref());
            Status {
                name: Some(found.name),
                availability: found.availability,
            }
        }
        None => Status {
            name: Some(owner.clone()),
            availability: Err(tr("Extensions are not available").to_owned()),
        },
    }
}

/// Hand the chosen entry to its owner, starting it if it is not running.
pub(crate) fn activate(state: &AppContext, owner: &str, key: &str) -> bool {
    match state.services().and_then(|runtime| runtime.extensions()) {
        Some(host) => {
            host.activate_recent(state, owner, key);
            true
        }
        None => false,
    }
}

/// Tell the owner the person removed its entry.
pub(crate) fn removed(state: &AppContext, entry: &RecentEntry) {
    let Owner::Extension(owner) = &entry.owner else {
        return;
    };
    if let Some(host) = state.services().and_then(|runtime| runtime.extensions()) {
        host.recent_removed(state, owner, &entry.key);
    }
}
