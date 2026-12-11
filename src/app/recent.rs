//! The recent list's behavior: the rows the welcome page and the project menu draw, what
//! choosing or removing an entry runs, and keeping the list on disk.
//!
//! Entries are opaque. This module reads an entry's owner and its actions, never what the
//! entry points to; an extension's entries are opened by the extension that registered them.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::domain::action::{ActionRef, Resolution};
use crate::domain::recent::{OPEN_EXTENSION_ENTRY, OPEN_FOLDER, Owner, RecentEntry, RecentId};
use crate::features::localization::tr;
use crate::ui::chrome::RecentRow;

/// What running an entry's action does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Handler {
    /// Open a local folder as the workspace.
    OpenFolder(PathBuf),
    /// Hand the entry to the extension that registered it.
    Extension { owner: String, key: String },
}

/// Turn `action`, carried by `entry`, into something that runs. An action that cannot run
/// now says why; the row is drawn disabled with that reason and never fails silently.
pub(crate) fn resolve(
    state: &AppContext,
    entry: &RecentEntry,
    action: &ActionRef,
) -> Resolution<Handler> {
    match action.id.as_str() {
        OPEN_FOLDER if entry.owner == Owner::Application => {
            match std::str::from_utf8(&action.args) {
                Ok(path) if !path.is_empty() => Resolution::Run(Handler::OpenFolder(path.into())),
                _ => Resolution::Unavailable(tr("This folder cannot be opened").to_owned()),
            }
        }
        // An extension's action runs only in the extension that owns the entry.
        OPEN_EXTENSION_ENTRY => match &entry.owner {
            Owner::Extension(owner) => {
                match crate::app::recent_extensions::status(state, entry).availability {
                    Ok(()) => Resolution::Run(Handler::Extension {
                        owner: owner.clone(),
                        key: String::from_utf8_lossy(&action.args).into_owned(),
                    }),
                    Err(reason) => Resolution::Unavailable(reason),
                }
            }
            Owner::Application => {
                Resolution::Unavailable(tr("This entry cannot be opened").to_owned())
            }
        },
        _ => Resolution::Unavailable(tr("This entry cannot be opened").to_owned()),
    }
}

/// The rows to draw, most recent first.
pub(crate) fn rows(state: &AppContext) -> Vec<RecentRow> {
    let app = state.get();
    let roots = app.explorer.model.roots();
    app.explorer
        .model
        .recents()
        .entries()
        .iter()
        .map(|entry| {
            let folder = crate::features::explorer::roots::entry_path(entry);
            let current = folder.as_ref().is_some_and(|path| roots.contains(path));
            let status = crate::app::recent_extensions::status(state, entry);
            RecentRow {
                id: entry.id(),
                label: entry.label.clone(),
                detail: match &folder {
                    Some(path) => Some(crate::ui::display_path(path)),
                    None => entry.detail.clone(),
                },
                icon: entry.icon.clone(),
                source: status.name,
                unavailable: match resolve(state, entry, &entry.activate) {
                    Resolution::Unavailable(reason) => Some(reason),
                    Resolution::Run(_) => None,
                },
                current,
            }
        })
        .collect()
}

/// Open the entry. An entry that cannot be opened is reported, never ignored.
pub(crate) fn open(state: &AppContext, id: RecentId) -> bool {
    let snapshot = state.get();
    let Some(entry) = snapshot.explorer.model.recents().get(&id).cloned() else {
        return false;
    };
    drop(snapshot);
    match resolve(state, &entry, &entry.activate) {
        Resolution::Run(Handler::OpenFolder(path)) => {
            crate::app::explorer::open_recent_folder(state, path)
        }
        Resolution::Run(Handler::Extension { owner, key }) => {
            crate::app::recent_extensions::activate(state, &owner, &key)
        }
        Resolution::Unavailable(reason) => {
            state.update(move |app| app.show_error(reason));
            false
        }
    }
}

/// Whether the person may take the entry off the list. The open project stays: it is shown
/// as the current one.
pub(crate) fn removable(app: &AppState, id: &RecentId) -> bool {
    let Some(entry) = app.explorer.model.recents().get(id) else {
        return false;
    };
    crate::features::explorer::roots::entry_path(entry)
        .is_none_or(|path| !app.explorer.model.is_root(&path))
}

/// Take the entry off the list, as the person asked. What it points to is untouched. The
/// entry's owner is told afterward so it can drop what it kept for the entry.
pub(crate) fn forget(state: &AppContext, id: RecentId) {
    let taken = Arc::new(Mutex::new(None));
    let slot = taken.clone();
    state.update(move |app| {
        if !removable(app, &id) {
            return;
        }
        *slot.lock().unwrap() = app.explorer.model.recents_mut().forget(&id);
        crate::app::explorer::persist_workspace(app);
    });
    let removed = taken.lock().unwrap().take();
    if let Some(entry) = removed {
        crate::app::recent_extensions::removed(state, &entry);
    }
}
