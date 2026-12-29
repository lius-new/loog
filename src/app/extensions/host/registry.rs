//! The extension registry in the application: the index the Available list is
//! made from, fetching it, and installing or updating from it.
//!
//! What is shown comes from the cached or shipped index at once (no network), and
//! the newest index is fetched on request. Installing plans what the extension
//! requires, asks the user first when the plan asks for anything that matters, then
//! downloads and installs in the background and loads the result.
use super::ExtensionHost;
use crate::app::context::AppContext;
use crate::app::state::AppState;
use crate::features::extensions::registry::{
    ContributionRow, Details, Entry as IndexEntry, Installed, VersionEntry, current_platform,
    plan_install, updates,
};
use crate::features::markdown::content::Markup;
use crate::infrastructure::extensions::registry::{self as fetch, Loaded};
use crate::infrastructure::extensions::{install, package::Imported};
use crate::infrastructure::image_filesystem;
use crate::ui::extensions_binding::{
    Contribution, Documentation, Entry, Frame, IconImage, RegistryStatus, Table, Update,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use std::collections::{BTreeMap, BTreeSet};

const LOOG: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub(super) struct State {
    loaded: Option<Loaded>,
    /// The cache and the shipped index were looked at.
    local_tried: bool,
    refreshing: bool,
    /// A fetch was started in this run, so opening the list does not start another.
    refreshed: bool,
    problem: Option<String>,
    installing: BTreeSet<String>,
    /// The updates already announced, as `(id, version)`, so a refresh does not
    /// announce them again.
    announced: BTreeSet<(String, String)>,
    /// The extensions whose details were asked for in this run and not yet held.
    loading: BTreeSet<String>,
    /// What the index carries for the list, decoded once per index: the sequence
    /// it was made from, and the result by extension id.
    previews: (u64, BTreeMap<String, Preview>),
    /// The details of the extensions whose pages were opened last, as `(id, sha256 of
    /// the details file, details)`, newest last. A few, so going back is instant and
    /// memory stays small; the rest is read from the cache again.
    details: Vec<(String, String, Details)>,
    /// The README and changelog of those details as documents, by extension id, with the
    /// sha256 of the details file they were made from. Made once: a document is a new
    /// identity each time it is made, and the page restarts its layout when it changes.
    documents: BTreeMap<String, (String, Option<Documentation>, Option<Documentation>)>,
}

/// How many pages' details stay in memory.
const KEPT_DETAILS: usize = 4;

/// The icon, README and changelog of an extension that is not installed.
#[derive(Clone, Default)]
struct Preview {
    icon: Option<IconImage>,
    readme: Option<Documentation>,
    changelog: Option<Documentation>,
}

/// Decode the icon `entry` carries; one that cannot be read is left out. The documents
/// are in the entry's details file and join the preview when it has been fetched.
fn preview(entry: &IndexEntry) -> Preview {
    let icon = entry.icon.as_ref().and_then(|artwork| {
        let image = match artwork.format.as_str() {
            "svg" => image_filesystem::svg(&artwork.data, 2.0),
            "png" => BASE64
                .decode(artwork.data.as_bytes())
                .map_err(|error| error.to_string())
                .and_then(|bytes| image_filesystem::decode(&bytes)),
            other => Err(format!("unknown icon format {other}")),
        }
        .ok()?;
        Some(IconImage {
            identity: image.identity,
            bytes: image.frames.first()?.bytes.clone(),
        })
    });
    Preview {
        icon,
        readme: None,
        changelog: None,
    }
}

/// What an extension asks for, in words. Only what the user would want to know first.
fn asks(version: &VersionEntry) -> Vec<String> {
    let mut asks = Vec::new();
    for capability in &version.capabilities {
        let text = match capability.as_str() {
            "process.execute-local" => "Run programs on your computer, such as a language server",
            "process.execute-tool" => "Run user tools on your computer even without an open folder",
            "workspace.provide" => "Provide workspaces and their file operations",
            "process.execute-environment" => "Run programs in a provided workspace",
            "terminal.provide" => "Use terminals in a provided workspace",
            "network" => "Connect to the internet",
            "workspace.edit" => "Change the text of your open files",
            "workspace.files.write" => "Create, rename and delete files in your folders",
            "workspace.files.read" => "Read files in your folders",
            "tasks" => "Run background tasks",
            "clipboard" => "Read and change the clipboard",
            _ => continue,
        };
        asks.push(text.to_owned());
    }
    for requirement in &version.requires {
        asks.push(format!(
            "Install {requirement} with it, which it needs to run"
        ));
    }
    asks
}

/// The file types a file name can be recognized by, longest first: `a.d.ts` is
/// `d.ts` and `ts`; a name without a dot (`Dockerfile`, `.gitignore`) stands for itself.
fn file_types(name: &str) -> Vec<String> {
    crate::features::highlight_menu::file_types(name)
}

/// The tables of what an extension contributes, one per kind in the order the
/// installed page lists them. A kind this Loog does not know is listed as Other.
fn contribution_tables(rows: &[ContributionRow]) -> Vec<Contribution> {
    const KINDS: [(&str, &str); 10] = [
        ("commands", "Commands"),
        ("themes", "Themes"),
        ("languages", "Language identities"),
        ("highlight", "Highlight"),
        ("snippets", "Snippets"),
        ("locales", "Display languages"),
        ("highlight_queries", "Highlight queries"),
        ("language_service", "Language features"),
        ("previews", "File previews"),
        ("settings", "Settings"),
    ];
    let known = |kind: &str| KINDS.iter().any(|(known, _)| *known == kind);
    let table = |title: &'static str, rows: Vec<&ContributionRow>| {
        Contribution::Table(Table {
            icon: "extensions",
            title,
            total: rows.len(),
            head: ["Identifier", "Details", ""],
            mono: [true, false, false],
            rows: rows
                .iter()
                .map(|row| [row.id.clone(), row.detail.clone(), String::new()])
                .collect(),
            more: 0,
        })
    };
    let mut tables = Vec::new();
    for (kind, title) in KINDS {
        let of_kind: Vec<_> = rows.iter().filter(|row| row.kind == kind).collect();
        if !of_kind.is_empty() {
            tables.push(table(title, of_kind));
        }
    }
    let other: Vec<_> = rows.iter().filter(|row| !known(&row.kind)).collect();
    if !other.is_empty() {
        tables.push(table("Other", other));
    }
    tables
}

/// The date part of a time the index writes (`2026-11-01T00:00:00.000Z`).
fn date_of(time: &str) -> String {
    time.get(..10).unwrap_or_default().to_owned()
}

fn index_entry(
    entry: &IndexEntry,
    version: &VersionEntry,
    preview: Preview,
    details: Option<&Details>,
) -> Entry {
    let mut contributions = Vec::new();
    if let Some(details) = details.filter(|details| !details.contributions.is_empty()) {
        contributions = contribution_tables(&details.contributions);
    } else if entry.is_highlight() {
        let rows: Vec<[String; 3]> = entry
            .highlight
            .iter()
            .map(|language| {
                [
                    language.name.clone(),
                    language.file_types.join(", "),
                    String::new(),
                ]
            })
            .collect();
        contributions.push(Contribution::Table(Table {
            icon: "extensions",
            title: "Highlight",
            total: rows.len(),
            head: ["Language", "File types", ""],
            mono: [true, true, false],
            rows,
            more: 0,
        }));
    }
    Entry {
        id: entry.id.clone(),
        name: entry.name.clone(),
        publisher: entry.publisher.clone(),
        version: version.version.clone(),
        tagline: entry.description.clone(),
        updated: version
            .published
            .as_deref()
            .map(date_of)
            .unwrap_or_default(),
        icon: if entry.categories.iter().any(|c| c == "Themes") {
            "extension-theme"
        } else {
            "extension-code"
        },
        tint: 0x38bdf8,
        icon_image: preview.icon,
        categories: entry.categories.clone(),
        readme: Vec::new(),
        readme_document: preview.readme,
        contributions,
        changelog: Vec::new(),
        changelog_document: preview.changelog,
        installed: None,
    }
}

impl ExtensionHost {
    fn root(&self) -> Option<std::path::PathBuf> {
        self.directory().map(std::path::Path::to_path_buf)
    }

    /// Read the cached or shipped index, once. No network.
    fn read_local(&self) {
        let mut state = self.inner.registry.lock().unwrap();
        if state.local_tried {
            return;
        }
        state.local_tried = true;
        if state.loaded.is_some() {
            return;
        }
        let now = fetch::now();
        let cached = self
            .root()
            .and_then(|root| fetch::load_cached(&fetch::cache_dir(&root), fetch::KEYS, now));
        let shipped =
            fetch::shipped_dir().and_then(|dir| fetch::load_snapshot(&dir, fetch::KEYS, now));
        state.loaded = [cached, shipped]
            .into_iter()
            .flatten()
            .max_by_key(|loaded| loaded.index.sequence);
    }

    /// Add to the installed entries what is recorded about their versions: whether
    /// the version is kept, and which earlier one they can go back to.
    /// Everything the Extensions page lists: what is installed and what the
    /// registry offers.
    pub(crate) fn frame(&self) -> Frame {
        let mut frame =
            crate::app::extensions_view::installed_frame(&self.inner.service.lock().unwrap());
        self.add_registry(&mut frame);
        self.add_management(&mut frame);
        frame
    }

    pub(super) fn add_management(&self, frame: &mut Frame) {
        use crate::infrastructure::extensions::state;
        let Some(root) = self.root() else {
            return;
        };
        let recorded = state::read(&root);
        for entry in &mut frame.installed {
            let (Some(installed), Some(kept)) =
                (&mut entry.installed, recorded.extensions.get(&entry.id))
            else {
                continue;
            };
            installed.pinned = kept.pinned;
            installed.previous = kept.previous.clone().filter(|previous| {
                state::version_dir(&root, &entry.id, previous)
                    .join("manifest.json")
                    .is_file()
            });
        }
    }

    /// Keep `id` at its version (or stop keeping it there).
    pub(crate) fn set_pinned(&self, context: &AppContext, id: &str, pinned: bool) {
        let Some(root) = self.root() else {
            return;
        };
        let id = id.to_owned();
        context.update(move |app| {
            match crate::infrastructure::extensions::state::set_pinned(&root, &id, pinned) {
                Ok(()) => app.show_toast(if pinned {
                    format!("{id} stays at this version")
                } else {
                    format!("{id} may be updated again")
                }),
                Err(error) => {
                    app.report_extension_failure(
                        &id,
                        "Could not update the extension",
                        format!("{id}: {error}"),
                    );
                }
            }
        });
    }

    /// Go back to the version of `id` in use before the current one, and keep it there:
    /// the newer one would otherwise be offered at once.
    pub(crate) fn roll_back(&self, context: &AppContext, id: &str) {
        use crate::infrastructure::extensions::state;
        let Some(root) = self.root() else {
            return;
        };
        let host = self.clone_handle();
        let id = id.to_owned();
        context.update(move |app| {
            let (from, to) = match state::roll_back(&root, &id) {
                Ok(versions) => versions,
                Err(error) => {
                    app.report_extension_failure(
                        &id,
                        "Could not change the version",
                        format!("{id}: {error}"),
                    );
                    return;
                }
            };
            let _ = state::set_pinned(&root, &id, true);
            let dir = state::version_dir(&root, &id, &to);
            let adopted = host.inner.service.lock().unwrap().adopt(&dir);
            match adopted {
                Ok((_, effects)) => host.inner.apply(app, effects),
                Err(error) => {
                    app.report_extension_failure(
                        &id,
                        "Could not change the version",
                        format!("{id}: {error}"),
                    );
                    return;
                }
            }
            host.refresh_settings(app);
            app.show_success(format!(
                "{id} is back at {to} (it was {from}), and stays there"
            ));
        });
    }

    /// The installed extensions an update can apply to, with their versions, and the
    /// ids of every loaded extension.
    fn installed_versions(&self) -> (BTreeMap<String, Installed>, BTreeSet<String>) {
        let recorded = self
            .root()
            .map(|root| crate::infrastructure::extensions::state::read(&root))
            .unwrap_or_default();
        let mut installed = BTreeMap::new();
        let mut known = BTreeSet::new();
        for package in self.inner.service.lock().unwrap().packages() {
            known.insert(package.manifest.id.clone());
            // What ships with Loog is updated with Loog.
            if !package.is_bundled() {
                installed.insert(
                    package.manifest.id.clone(),
                    Installed {
                        version: package.manifest.version.clone(),
                        requires: package.manifest.requires.clone(),
                        pinned: recorded
                            .extensions
                            .get(&package.manifest.id)
                            .is_some_and(|entry| entry.pinned),
                    },
                );
            }
        }
        (installed, known)
    }

    /// Tell the person about the updates the index just loaded offers: one
    /// notification per extension and version, raised once. A newer version replaces
    /// the older notice of the same extension. An update that asks for something that
    /// matters is only announced; it is accepted on the extension's page, where what it
    /// asks for is shown.
    fn announce_updates(&self, context: &AppContext, app: &mut AppState) {
        use crate::domain::notification_center::{Raise, Severity};
        use crate::features::localization::{tr_dynamic, tr_with};
        let found = {
            let state = self.inner.registry.lock().unwrap();
            let Some(loaded) = state.loaded.as_ref().filter(|loaded| !loaded.expired) else {
                return;
            };
            let Some(platform) = current_platform() else {
                return;
            };
            let (installed, _) = self.installed_versions();
            updates(&loaded.index, &installed, LOOG, platform)
                .into_iter()
                .map(|(id, from, to)| {
                    let name = loaded
                        .index
                        .entry(&id)
                        .map_or_else(|| id.clone(), |entry| entry.name.clone());
                    let simple = loaded
                        .index
                        .entry(&id)
                        .and_then(|e| e.versions.iter().find(|v| v.version == to))
                        .is_none_or(|version| asks(version).is_empty());
                    (id, name, from, to, simple)
                })
                .collect::<Vec<_>>()
        };
        for (id, name, from, to, simple) in found {
            if !self
                .inner
                .registry
                .lock()
                .unwrap()
                .announced
                .insert((id.clone(), to.clone()))
            {
                continue;
            }
            let raise = Raise::new(
                "app",
                tr_dynamic("Extensions"),
                Severity::Info,
                tr_with("Update available for {name}", &[("name", &name)]),
            )
            .key(format!("extension.update.{id}"))
            .summary(tr_with(
                "Version {from} can be updated to {to}.",
                &[("from", &from), ("to", &to)],
            ));
            let mut handlers: Vec<(String, crate::app::notifications::Handler)> = Vec::new();
            if simple {
                let host = self.clone_handle();
                let context = context.clone();
                handlers.push((
                    tr_dynamic("Update"),
                    std::sync::Arc::new(move || host.install(&context, &id)),
                ));
            }
            app.notify_with(raise, handlers);
        }
    }

    /// Add what the registry offers to `frame`: the extensions to install, the
    /// updates of installed ones, and how the registry stands.
    pub(super) fn add_registry(&self, frame: &mut Frame) {
        self.read_local();
        let mut state = self.inner.registry.lock().unwrap();
        frame.registry = RegistryStatus {
            refreshing: state.refreshing,
            problem: state
                .problem
                .clone()
                .or_else(|| state.loaded.as_ref().and_then(|l| l.problem.clone())),
            expired: state.loaded.as_ref().is_some_and(|l| l.expired),
            installing: state.installing.iter().cloned().collect(),
            loaded: state.loaded.is_some(),
        };
        let state = &mut *state;
        let Some(loaded) = &state.loaded else {
            return;
        };
        if state.previews.0 != loaded.index.sequence {
            state.previews = (loaded.index.sequence, BTreeMap::new());
        }
        let previews = &mut state.previews.1;
        let documents = &mut state.documents;
        let preview_base = self.root().unwrap_or_default().join("registry-preview");
        // An expired index offers nothing new.
        let Some(platform) = current_platform().filter(|_| !loaded.expired) else {
            return;
        };
        let (installed, known) = self.installed_versions();
        for (id, _, to) in updates(&loaded.index, &installed, LOOG, platform) {
            let Some(entry) = frame.installed.iter_mut().find(|entry| entry.id == id) else {
                continue;
            };
            if let Some(installed) = &mut entry.installed {
                installed.update = Some(Update {
                    version: to.clone(),
                    notes: String::new(),
                });
            }
            if let Some(version) = loaded
                .index
                .entry(&id)
                .and_then(|e| e.versions.iter().find(|v| v.version == to))
            {
                let asks = asks(version);
                if !asks.is_empty() {
                    frame.asks.insert(id, asks);
                }
            }
        }
        for entry in &loaded.index.extensions {
            if known.contains(&entry.id) {
                continue;
            }
            if let Some((version, _)) = entry.best_for(LOOG, platform) {
                let mut preview = previews
                    .entry(entry.id.clone())
                    .or_insert_with(|| preview(entry))
                    .clone();
                // The documents are in the entry's details file, fetched when the page
                // was opened; only what matches the index is used.
                let details = entry
                    .details
                    .as_ref()
                    .and_then(|reference| {
                        state
                            .details
                            .iter()
                            .find(|(id, sha256, _)| *id == entry.id && *sha256 == reference.sha256)
                    })
                    .map(|(_, _, details)| details);
                if let Some(details) = details {
                    let sha256 = entry
                        .details
                        .as_ref()
                        .map(|reference| reference.sha256.as_str())
                        .unwrap_or_default();
                    let made = documents
                        .get(&entry.id)
                        .filter(|(from, _, _)| from == sha256);
                    let (readme, changelog) = match made {
                        Some((_, readme, changelog)) => (readme.clone(), changelog.clone()),
                        None => {
                            let base = preview_base.join(&entry.id);
                            let document = |text: &Option<String>| {
                                text.as_ref().map(|text| Documentation {
                                    content: Markup::markdown(text.clone()),
                                    path: base.clone(),
                                })
                            };
                            let made = (document(&details.readme), document(&details.changelog));
                            documents.insert(
                                entry.id.clone(),
                                (sha256.to_owned(), made.0.clone(), made.1.clone()),
                            );
                            made
                        }
                    };
                    preview.readme = readme;
                    preview.changelog = changelog;
                }
                frame
                    .available
                    .push(index_entry(entry, version, preview, details));
                let asks = asks(version);
                if !asks.is_empty() {
                    frame.asks.insert(entry.id.clone(), asks);
                }
            }
        }
        frame.available.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
    }

    /// Read the details (README, changelog, contributions) of the registry's `id` in
    /// the background, when its index names a details file and they are not at hand.
    /// The page repaints when they arrive; until then it shows what the index lists.
    pub(crate) fn load_details(&self, context: &AppContext, id: &str) {
        let Some(root) = self.root() else {
            return;
        };
        let reference = {
            let mut state = self.inner.registry.lock().unwrap();
            let Some(reference) = state
                .loaded
                .as_ref()
                .and_then(|loaded| loaded.index.entry(id))
                .and_then(|entry| entry.details.clone())
            else {
                return;
            };
            if state
                .details
                .iter()
                .any(|(held, sha256, _)| held == id && *sha256 == reference.sha256)
            {
                return;
            }
            // The page asks on every frame for what it shows; one fetch at a time.
            if !state.loading.insert(id.to_owned()) {
                return;
            }
            reference
        };
        let inner = self.inner.clone();
        let context = context.clone();
        let id = id.to_owned();
        let _ = std::thread::Builder::new()
            .name("loog-registry-details".into())
            .spawn(move || {
                let result =
                    fetch::details(&fetch::cache_dir(&root), &id, &reference, &fetch::http);
                let application = inner.application.clone();
                application.post(move || {
                    // A page without details still shows what the index lists. A fetch
                    // that failed stays marked, so the page does not retry it on every frame.
                    let Ok(details) = result else {
                        return;
                    };
                    {
                        let mut state = inner.registry.lock().unwrap();
                        state.loading.remove(&id);
                        state.details.retain(|(held, _, _)| *held != id);
                        state.details.push((id, reference.sha256, details));
                        let excess = state.details.len().saturating_sub(KEPT_DETAILS);
                        state.details.drain(..excess);
                        let State {
                            details, documents, ..
                        } = &mut *state;
                        documents.retain(|held, _| details.iter().any(|(id, _, _)| id == held));
                    }
                    context.update(|_| {});
                });
            });
    }

    /// Fetch the newest index in the background. Without `force`, only the first time
    /// in a run.
    pub(crate) fn refresh_registry(&self, context: &AppContext, force: bool) {
        let Some(root) = self.root() else {
            return;
        };
        {
            let mut state = self.inner.registry.lock().unwrap();
            if state.refreshing || (state.refreshed && !force) {
                return;
            }
            state.refreshing = true;
            state.refreshed = true;
        }
        let inner = self.inner.clone();
        let context = context.clone();
        let started = std::thread::Builder::new()
            .name("loog-registry".into())
            .spawn({
                let inner = inner.clone();
                move || {
                    let result = fetch::current(
                        &fetch::cache_dir(&root),
                        fetch::shipped_dir().as_deref(),
                        fetch::BASE,
                        fetch::KEYS,
                        fetch::now(),
                        &fetch::http,
                    );
                    let application = inner.application.clone();
                    application.post(move || {
                        {
                            let mut state = inner.registry.lock().unwrap();
                            state.refreshing = false;
                            match result {
                                Ok(loaded) => {
                                    state.problem = loaded.problem.clone();
                                    state.loaded = Some(loaded);
                                }
                                Err(problem) => state.problem = Some(problem),
                            }
                        }
                        // Repaint with the new index, and say what it offers to update.
                        let host = ExtensionHost::borrowed(inner);
                        let announcing = context.clone();
                        context.update(move |app| host.announce_updates(&announcing, app));
                    });
                }
            });
        if started.is_err() {
            self.inner.registry.lock().unwrap().refreshing = false;
        }
    }

    /// The language extensions of the registry, for the language panel. `None` while
    /// there is no usable index (none cached or shipped, or it has expired).
    pub(crate) fn language_candidates(
        &self,
    ) -> Option<Vec<crate::features::highlight_menu::Candidate>> {
        self.read_local();
        let state = self.inner.registry.lock().unwrap();
        let loaded = state.loaded.as_ref().filter(|loaded| !loaded.expired)?;
        let platform = current_platform();
        let service = self.inner.service.lock().unwrap();
        Some(
            loaded
                .index
                .extensions
                .iter()
                .filter(|entry| entry.is_highlight())
                .map(|entry| crate::features::highlight_menu::Candidate {
                    extension: entry.id.clone(),
                    name: entry.name.trim_end_matches(" Language").to_owned(),
                    languages: entry
                        .highlight
                        .iter()
                        .map(|language| language.name.clone())
                        .collect(),
                    file_types: entry
                        .highlight
                        .iter()
                        .flat_map(|language| &language.file_types)
                        .map(|file_type| file_type.trim_start_matches('.').to_lowercase())
                        .collect(),
                    installed: service.package(&entry.id).is_some(),
                    installable: platform
                        .is_some_and(|platform| entry.best_for(LOOG, platform).is_some()),
                    installing: state.installing.contains(&entry.id),
                })
                .collect(),
        )
    }

    /// The language service extensions of the registry, for the language services
    /// panel. `None` while there is no usable index.
    pub(crate) fn service_candidates(
        &self,
    ) -> Option<Vec<crate::features::language_services_menu::Candidate>> {
        self.read_local();
        let state = self.inner.registry.lock().unwrap();
        let loaded = state.loaded.as_ref().filter(|loaded| !loaded.expired)?;
        let platform = current_platform();
        let service = self.inner.service.lock().unwrap();
        Some(
            loaded
                .index
                .extensions
                .iter()
                .filter_map(|entry| {
                    let info = entry.language_service.as_ref()?;
                    Some(crate::features::language_services_menu::Candidate {
                        extension: entry.id.clone(),
                        name: info.name.clone().unwrap_or_else(|| entry.name.clone()),
                        languages: info.languages.clone(),
                        installed: service.package(&entry.id).is_some(),
                        installable: platform
                            .is_some_and(|platform| entry.best_for(LOOG, platform).is_some()),
                        installing: state.installing.contains(&entry.id),
                    })
                })
                .collect(),
        )
    }

    /// Show what the registry offers for a file called `name`: the Extensions page,
    /// on the extensions that recognize its type.
    pub(crate) fn find_for_file(&self, context: &AppContext, name: &str) {
        let types = file_types(name);
        let mut frame = Frame {
            installed: crate::app::extensions_view::installed_frame(
                &self.inner.service.lock().unwrap(),
            )
            .installed,
            ..Frame::default()
        };
        self.add_registry(&mut frame);
        let found: Vec<String> = {
            let state = self.inner.registry.lock().unwrap();
            state
                .loaded
                .iter()
                .flat_map(|loaded| types.iter().flat_map(|t| loaded.index.for_file_type(t)))
                .map(|entry| entry.id.clone())
                .filter(|id| frame.available.iter().any(|offered| offered.id == *id))
                .collect()
        };
        let loaded = frame.registry.loaded;
        let search = types.first().cloned().unwrap_or_default();
        let name = name.to_owned();
        let first = found.first().cloned();
        context.update(move |app| {
            if found.is_empty() && loaded {
                return app.show_toast(format!(
                    "No extension in the registry adds anything for {name}"
                ));
            }
            app.extensions_ui
                .show_installed(found.first().cloned().unwrap_or_default());
            app.extensions_ui.search = search.into();
            app.apply(crate::features::keys::actions::Action::OpenExtensions);
        });
        if let Some(id) = first {
            self.load_details(context, &id);
        }
        self.refresh_registry(context, false);
    }

    /// What installing or updating `id` would ask the user to accept.
    fn asks_for(&self, id: &str) -> Vec<String> {
        // The installed entries are only needed to find the updates.
        let mut frame = Frame {
            installed: crate::app::extensions_view::installed_frame(
                &self.inner.service.lock().unwrap(),
            )
            .installed,
            ..Frame::default()
        };
        self.add_registry(&mut frame);
        frame.asks.remove(id).unwrap_or_default()
    }

    /// The user pressed Install or Update for `id`. When the install asks for
    /// something that matters, the first press only shows what it asks for.
    pub(crate) fn install(&self, context: &AppContext, id: &str) {
        let asks = self.asks_for(id);
        let host = self.clone_handle();
        let context = context.clone();
        let id = id.to_owned();
        context.clone().update(move |app| {
            if !asks.is_empty() && app.extensions_ui.confirming.as_deref() != Some(id.as_str()) {
                app.extensions_ui.confirming = Some(id);
                return;
            }
            app.extensions_ui.confirming = None;
            host.install_now(&context, app, &id);
        });
    }

    pub(super) fn clone_handle(&self) -> ExtensionHost {
        ExtensionHost::borrowed(self.inner.clone())
    }

    fn install_now(&self, context: &AppContext, app: &mut AppState, id: &str) {
        let Some(root) = self.root() else {
            return app.show_error("There is no folder for extensions on this system");
        };
        let plan = {
            let state = self.inner.registry.lock().unwrap();
            let Some(loaded) = state.loaded.as_ref().filter(|loaded| !loaded.expired) else {
                return app.show_error("The extension registry is out of date; refresh it first");
            };
            let Some(platform) = current_platform() else {
                return app.show_error("There are no extensions for this kind of computer");
            };
            plan_install(
                &loaded.index,
                &install::installed(&root),
                id,
                LOOG,
                platform,
            )
        };
        let steps = match plan {
            Ok(steps) if steps.is_empty() => {
                return app.show_toast(format!("{id} is up to date"));
            }
            Ok(steps) => steps,
            Err(error) => {
                app.report_failure(
                    "extensions",
                    "Extensions",
                    "Cannot install the extension",
                    format!("Cannot install {id}: {error}"),
                );
                return;
            }
        };
        let ids: Vec<String> = steps.iter().map(|step| step.id.clone()).collect();
        {
            let mut state = self.inner.registry.lock().unwrap();
            if let Some(busy) = ids.iter().find(|id| state.installing.contains(*id)) {
                return app.show_toast(format!("{busy} is already being installed"));
            }
            state.installing.extend(ids.iter().cloned());
        }
        let inner = self.inner.clone();
        let context = context.clone();
        let planned = ids.clone();
        let spawned = std::thread::Builder::new()
            .name("loog-extension-install".into())
            .spawn(move || {
                let ids = planned;
                let result = install::install(&root, &steps, LOOG, &install::download);
                let application = inner.application.clone();
                application.post(move || {
                    context.update(|app| {
                        ExtensionHost::borrowed(inner).finish_install(app, &ids, result);
                    });
                });
            });
        if spawned.is_err() {
            let mut state = self.inner.registry.lock().unwrap();
            for id in &ids {
                state.installing.remove(id);
            }
            app.show_error("Could not start the installation");
        }
    }

    /// The installation ended: load what was installed, or say why not.
    fn finish_install(
        &self,
        app: &mut AppState,
        ids: &[String],
        result: Result<Vec<Imported>, String>,
    ) {
        {
            let mut state = self.inner.registry.lock().unwrap();
            for id in ids {
                state.installing.remove(id);
            }
        }
        let done = match result {
            Ok(done) => done,
            Err(error) => {
                app.report_failure(
                    "extensions",
                    "Extensions",
                    "Could not install",
                    format!("Could not install: {error}"),
                );
                return;
            }
        };
        let mut problems = Vec::new();
        for imported in &done {
            let adopted = self
                .inner
                .service
                .lock()
                .unwrap()
                .adopt(&imported.directory);
            match adopted {
                Ok((_, effects)) => self.inner.apply(app, effects),
                Err(error) => problems.push(format!("{}: {error}", imported.id)),
            }
        }
        self.refresh_settings(app);
        // The extension that was asked for is the last of the plan.
        let Some(asked) = done.last() else {
            return;
        };
        app.extensions_ui.show_installed(asked.id.clone());
        if !problems.is_empty() {
            app.report_failure(
                "extensions",
                "Extensions",
                "Installed, but could not load",
                format!(
                    "Installed {} but could not load: {}",
                    asked.name,
                    problems.join("; ")
                ),
            );
            return;
        }
        let also = done.len() - 1;
        let suggested = self.recommended_after(asked);
        app.show_success(format!(
            "{} {} installed{}{}",
            asked.name,
            asked.version,
            if also > 0 {
                format!(", with {also} it needs")
            } else {
                String::new()
            },
            if suggested.is_empty() {
                String::new()
            } else {
                format!(". You may also want {}", suggested.join(", "))
            }
        ));
    }

    /// The names of the extensions the installed `imported` recommends that the
    /// registry offers and that are not installed.
    fn recommended_after(&self, imported: &Imported) -> Vec<String> {
        let recommends = std::fs::read_to_string(imported.directory.join("manifest.json"))
            .ok()
            .and_then(|text| crate::features::extensions::manifest::Manifest::parse(&text).ok())
            .map(|manifest| manifest.recommends)
            .unwrap_or_default();
        if recommends.is_empty() {
            return Vec::new();
        }
        let state = self.inner.registry.lock().unwrap();
        let Some(loaded) = state.loaded.as_ref() else {
            return Vec::new();
        };
        let service = self.inner.service.lock().unwrap();
        recommends
            .iter()
            .filter(|id| service.package(id).is_none())
            .filter_map(|id| loaded.index.entry(id))
            .map(|entry| entry.name.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(capabilities: &[&str], requires: &[&str]) -> VersionEntry {
        VersionEntry {
            api: None,
            version: "1.0.0".into(),
            engines: None,
            capabilities: capabilities.iter().map(|c| (*c).to_owned()).collect(),
            requires: requires.iter().map(|r| (*r).to_owned()).collect(),
            recommends: Vec::new(),
            published: None,
            yanked: None,
            artifacts: Vec::new(),
        }
    }

    #[test]
    fn what_the_index_carries_for_the_list_is_decoded_for_the_detail() {
        use crate::features::extensions::registry::Index;
        let sha = "a".repeat(64);
        let index = Index::parse(
            format!(
                r##"{{ "schema": 2, "generated": "2026-11-01T00:00:00.000Z",
                  "expires": "2026-12-01T00:00:00.000Z", "sequence": 1, "keyId": "k",
                  "extensions": [
                    {{ "id": "loog.lang.go", "name": "Go Language", "publisher": "Loog",
                       "details": {{ "url": "https://x/go.json", "sha256": "{sha}", "size": 9 }},
                       "icon": {{ "format": "svg", "data": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 8\"><rect width=\"8\" height=\"8\"/></svg>" }},
                       "versions": [{{ "version": "1.0.0", "artifacts": [
                         {{ "platform": "any", "url": "https://x/g", "sha256": "{sha}", "size": 3 }}] }}] }}
                  ] }}"##
            )
            .as_bytes(),
        )
        .unwrap();
        let entry = &index.extensions[0];
        let made = preview(entry);
        assert!(made.icon.is_some());
        // The documents wait for the details file.
        assert!(made.readme.is_none() && made.changelog.is_none());
        // An entry published without an icon still gives a bare one.
        let bare = IndexEntry {
            icon: None,
            ..entry.clone()
        };
        assert!(preview(&bare).icon.is_none());
    }

    #[test]
    fn a_file_name_is_recognized_by_its_suffixes_longest_first() {
        assert_eq!(file_types("lib.rs"), ["rs"]);
        assert_eq!(file_types("types.D.ts"), ["d.ts", "ts"]);
        assert_eq!(file_types("Dockerfile"), ["dockerfile"]);
        assert_eq!(file_types(".gitignore"), ["gitignore"]);
        assert_eq!(file_types("a.b.c"), ["b.c", "c"]);
    }

    #[test]
    fn only_what_matters_is_put_to_the_user() {
        assert!(asks(&version(&[], &[])).is_empty());
        assert!(asks(&version(&["documents.read", "events", "settings"], &[])).is_empty());
        let asked = asks(&version(
            &["process.execute-local", "events"],
            &["loog.runtime.node@^22"],
        ));
        assert_eq!(asked.len(), 2);
        assert!(asked[0].contains("Run programs"));
        assert!(asked[1].contains("loog.runtime.node@^22"));
    }

    #[test]
    fn details_become_the_contribution_tables_and_the_published_date_the_updated_one() {
        let row = |kind: &str, id: &str, detail: &str| ContributionRow {
            kind: kind.into(),
            id: id.into(),
            detail: detail.into(),
        };
        let tables = contribution_tables(&[
            row("settings", "a.size", "number"),
            row("themes", "a.dark", "themes/dark.json"),
            row("themes", "a.light", "themes/light.json"),
            row("future-kind", "a.later", ""),
        ]);
        let titles: Vec<_> = tables
            .iter()
            .map(|table| match table {
                Contribution::Table(table) => (table.title, table.total),
            })
            .collect();
        // The installed page's order, with kinds this Loog does not know last.
        assert_eq!(titles, [("Themes", 2), ("Settings", 1), ("Other", 1)]);
        let Contribution::Table(themes) = &tables[0];
        assert_eq!(themes.rows[0], ["a.dark", "themes/dark.json", ""]);

        assert_eq!(date_of("2026-11-01T00:00:00.000Z"), "2026-11-01");
        // A time too short to hold a date shows nothing.
        assert_eq!(date_of("soon"), "");
        assert_eq!(date_of(""), "");
    }
}
