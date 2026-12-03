//! Links that reach an extension (`loog:deeplink/links`, `loog://ext/<id>/<route>`).
//!
//! The user has already confirmed the link, or it came from the command line. Here the link
//! is checked against what the extension declared, the extension is started if it is not
//! running, and the link is handed over once it is. Nothing here chooses a route's meaning: a
//! route's name, its parameters and what they do are the extension's.
use super::*;
use crate::features::extensions::activation::{Trigger, matches as wakes};
use std::time::{Duration, Instant};

/// Links waiting for one extension that is still starting.
pub const MAX_PENDING: usize = 8;
/// How long the extension has to answer a link it was given.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(15);

/// A confirmed link that waits for its extension to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Waiting {
    pub(super) link: u64,
    pub(super) route: String,
    pub(super) params: Vec<(String, String)>,
}

/// What the confirmation prompt may say about a link, taken from the manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The name people know the extension by.
    pub extension: String,
    /// What the route's declaration says it does.
    pub label: String,
}

impl ExtensionService {
    /// Whether a link can reach `route` of `id` now, and what to call both. A link never
    /// installs, enables or updates anything: an extension that is missing, disabled or does
    /// not declare the route is an error that names it.
    pub fn link_target(&self, id: &str, route: &str) -> Result<Target, String> {
        let Some(package) = self.packages.get(id) else {
            return Err(format!("The extension {id} is not installed"));
        };
        let name = package
            .manifest
            .name
            .clone()
            .unwrap_or_else(|| package.manifest.id.clone());
        if package.disabled {
            return Err(format!("The extension {name} is disabled"));
        }
        let declared = package
            .manifest
            .contributes
            .deeplinks
            .iter()
            .find(|decl| decl.route == route);
        let Some(declared) = declared else {
            return Err(format!("The extension {name} has no link route {route}"));
        };
        if !package
            .manifest
            .capabilities
            .iter()
            .any(|cap| cap == "deeplink")
            || !wakes(&package.manifest, &Trigger::Deeplink(route.to_owned()))
        {
            return Err(format!("The extension {name} cannot be started by {route}"));
        }
        Ok(Target {
            extension: name,
            label: declared.label.clone(),
        })
    }

    /// Hand a confirmed link to its extension, starting it if it is not running. The link
    /// reaches the extension in a round of its own; until then the extension has seen none of it.
    pub fn deliver_link(
        &mut self,
        id: &str,
        route: &str,
        params: Vec<(String, String)>,
    ) -> Vec<Effect> {
        if let Err(error) = self.link_target(id, route) {
            return vec![Effect::Error(error)];
        }
        if let Err(error) = loog_extension_host::link_within_limits(route, &params) {
            return vec![Effect::Error(format!("{id}: {error}"))];
        }
        if matches!(
            self.packages[id].lifecycle.state(),
            State::Failed | State::Stopped
        ) && let Err(error) = self.retry(id)
        {
            return vec![Effect::Error(format!("{id}: {error}"))];
        }
        self.next_link += 1;
        let link = self.next_link;
        let package = self
            .packages
            .get_mut(id)
            .expect("a linkable package exists");
        let generation = package.lifecycle.generation();
        let job = |link, route: &str, params| {
            Effect::Submit(Job::Link {
                id: id.to_owned(),
                generation,
                link,
                route: route.to_owned(),
                params,
            })
        };
        match package.lifecycle.state() {
            State::Active => {
                if self
                    .open_links
                    .iter()
                    .filter(|(_, (owner, _))| owner == id)
                    .count()
                    >= MAX_PENDING
                {
                    return vec![Effect::Error(format!(
                        "{id}: too many links are waiting for it"
                    ))];
                }
                self.open_links
                    .insert(link, (id.to_owned(), Instant::now() + ANSWER_WITHIN));
                vec![job(link, route, params)]
            }
            State::Dormant | State::Activating => {
                let waiting = self.pending_links.entry(id.to_owned()).or_default();
                if waiting.len() >= MAX_PENDING {
                    return vec![Effect::Error(format!(
                        "{id}: too many links are waiting for it to start"
                    ))];
                }
                waiting.push(Waiting {
                    link,
                    route: route.to_owned(),
                    params,
                });
                if package.lifecycle.state() == State::Activating {
                    return Vec::new();
                }
                if let Err(error) = package.lifecycle.activating() {
                    self.pending_links.remove(id);
                    return vec![Effect::Error(format!("{id}: {error}"))];
                }
                vec![Effect::Submit(Job::Load {
                    id: id.to_owned(),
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
            other => vec![Effect::Error(format!("{id}: the extension is {other:?}"))],
        }
    }

    /// The links that waited for `id` to start, now that it has.
    pub(super) fn links_after_start(&mut self, id: &str, generation: u64) -> Vec<Effect> {
        let waiting = self.pending_links.remove(id).unwrap_or_default();
        waiting
            .into_iter()
            .map(|link| {
                self.open_links
                    .insert(link.link, (id.to_owned(), Instant::now() + ANSWER_WITHIN));
                Effect::Submit(Job::Link {
                    id: id.to_owned(),
                    generation,
                    link: link.link,
                    route: link.route,
                    params: link.params,
                })
            })
            .collect()
    }

    /// The extension answered some links: a failure is shown to the user as the extension
    /// worded it, with the extension's name in front.
    pub(super) fn links_completed(
        &mut self,
        id: &str,
        completions: Vec<loog_extension_host::LinkCompletion>,
    ) -> Vec<Effect> {
        let name = self
            .packages
            .get(id)
            .map(|package| {
                package
                    .manifest
                    .name
                    .clone()
                    .unwrap_or_else(|| id.to_owned())
            })
            .unwrap_or_else(|| id.to_owned());
        completions
            .into_iter()
            .filter_map(|completion| {
                self.open_links.remove(&completion.id);
                completion
                    .failure
                    .map(|failure| Effect::Error(format!("{name}: {failure}")))
            })
            .collect()
    }

    /// Links whose extension has not answered within the time it was given. Each is
    /// reported once.
    pub fn expire_links(&mut self, now: Instant) -> Vec<Effect> {
        let late: Vec<u64> = self
            .open_links
            .iter()
            .filter(|(_, (_, deadline))| *deadline <= now)
            .map(|(link, _)| *link)
            .collect();
        late.into_iter()
            .filter_map(|link| self.open_links.remove(&link))
            .map(|(owner, _)| Effect::Error(format!("{owner} is not responding to the link")))
            .collect()
    }

    /// Forget what waits for an extension that stopped.
    pub(super) fn forget_links(&mut self, id: &str) {
        self.pending_links.remove(id);
        self.open_links.retain(|_, (owner, _)| owner != id);
    }
}
