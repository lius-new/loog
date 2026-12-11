//! Entries an extension put in the recent list (`loog:recent/entries`).
//!
//! The application stores and shows the entries (see `app::recent`); this is the part that
//! knows about extensions: whether an entry can be opened now, starting its extension when
//! it is chosen, and telling the extension when the person removed it. It never reads what
//! an entry points to.
use super::*;
use crate::features::extensions::activation::{Trigger, matches as wakes};
use crate::features::localization::tr;

/// The most entries chosen while an extension is still starting.
const MAX_PENDING: usize = 8;

/// What the recent list needs to know about the extension that owns an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentStatus {
    /// What people know the extension by.
    pub name: String,
    /// Whether the entry can be opened now; the error is the reason it cannot.
    pub availability: Result<(), String>,
}

impl ExtensionService {
    /// An entry registered by `owner` at package `version` is available while the extension
    /// is installed, enabled, declares the `recent-entry` activation and is still at that
    /// version. This is worked out each time from the current state.
    pub fn recent_status(&self, owner: &str, version: Option<&str>) -> RecentStatus {
        let Some(package) = self.packages.get(owner) else {
            return RecentStatus {
                name: owner.to_owned(),
                availability: Err(tr("Extension not installed").to_owned()),
            };
        };
        let availability = if package.disabled {
            Err(tr("Extension disabled").to_owned())
        } else if !wakes(&package.manifest, &Trigger::RecentEntry) {
            Err(tr("This extension cannot be started from the recent list").to_owned())
        } else if version.is_some_and(|stored| stored != package.manifest.version) {
            Err(tr("Extension was updated; open it once to refresh").to_owned())
        } else {
            Ok(())
        };
        RecentStatus {
            name: package
                .manifest
                .name
                .clone()
                .unwrap_or_else(|| owner.to_owned()),
            availability,
        }
    }

    /// An entry of `owner` was chosen: start the extension if it is not running, then hand it
    /// the key as `activated`. The key is the extension's own and may be out of date, so it is
    /// the extension that checks it; the application only passes on keys it was given.
    pub fn activate_recent(&mut self, owner: &str, key: &str) -> Vec<Effect> {
        if !self.packages.contains_key(owner) {
            return vec![Effect::Error(format!("{owner}: extension not installed"))];
        }
        if matches!(
            self.packages[owner].lifecycle.state(),
            State::Failed | State::Stopped
        ) && let Err(error) = self.retry(owner)
        {
            return vec![Effect::Error(format!("{owner}: {error}"))];
        }
        let package = self.packages.get_mut(owner).expect("checked above");
        let generation = package.lifecycle.generation();
        match package.lifecycle.state() {
            State::Active => vec![Effect::Submit(Job::Recent {
                id: owner.to_owned(),
                generation,
                key: key.to_owned(),
                removed: false,
            })],
            State::Dormant | State::Activating => {
                let pending = self
                    .pending_recent_entries
                    .entry(owner.to_owned())
                    .or_default();
                if !pending.iter().any(|waiting| waiting == key) {
                    if pending.len() >= MAX_PENDING {
                        return vec![Effect::Error(format!(
                            "{owner}: too many recent entries waiting for it to start"
                        ))];
                    }
                    pending.push(key.to_owned());
                }
                if package.lifecycle.state() == State::Activating {
                    return Vec::new();
                }
                if let Err(error) = package.lifecycle.activating() {
                    self.pending_recent_entries.remove(owner);
                    return vec![Effect::Error(format!("{owner}: {error}"))];
                }
                vec![Effect::Submit(Job::Load {
                    id: owner.to_owned(),
                    generation,
                    component: package.read_component(),
                    package_dir: package.dir.clone(),
                    version: package.manifest.version.clone(),
                    cache: self.cache.clone(),
                    limits: self.guest_limits,
                    storage: storage_of(&self.grants, package)
                        .then(|| self.storage_dir.join(&package.manifest.id)),
                    files: files_of(&self.grants, package),
                    domains: domains_of(&self.grants, package),
                })]
            }
            other => vec![Effect::Error(format!(
                "{owner}: the extension is {other:?}"
            ))],
        }
    }

    /// The chosen entries that waited for `id` to start, now that it has.
    pub(super) fn recent_after_start(&mut self, id: &str, generation: u64) -> Vec<Effect> {
        self.pending_recent_entries
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .map(|key| {
                Effect::Submit(Job::Recent {
                    id: id.to_owned(),
                    generation,
                    key,
                    removed: false,
                })
            })
            .collect()
    }

    /// The person removed the entry under `key`. A running extension is told; a stopped one is
    /// not started for it.
    pub fn recent_removed(&mut self, owner: &str, key: &str) -> Vec<Effect> {
        let Some(package) = self.packages.get(owner) else {
            return Vec::new();
        };
        if package.lifecycle.state() != State::Active {
            return Vec::new();
        }
        vec![Effect::Submit(Job::Recent {
            id: owner.to_owned(),
            generation: package.lifecycle.generation(),
            key: key.to_owned(),
            removed: true,
        })]
    }
}
