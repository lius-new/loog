//! The loaded packages: reading, replacing, granting and reporting.
use super::*;

impl ExtensionService {
    pub fn package(&self, id: &str) -> Option<&Package> {
        self.packages.get(id)
    }

    pub fn packages(&self) -> impl Iterator<Item = &Package> + Clone {
        self.packages.values()
    }

    fn read_package(
        dir: &Path,
    ) -> Result<(Manifest, Option<ComponentFile>, PackageIdentity), String> {
        let source = std::fs::read_to_string(dir.join("manifest.json"))
            .map_err(|e| format!("manifest.json: {e}"))?;
        let manifest = Manifest::parse(&source).map_err(|e| e.to_string())?;
        // The identity covers the manifest and the component, but the component is only
        // streamed through the hash here: its bytes are read again when the package activates.
        let mut whole = ring::digest::Context::new(&ring::digest::SHA256);
        whole.update(source.as_bytes());
        let component = match &manifest.component {
            Some(path) => Some(
                ComponentFile::hash(dir.join(path), &mut whole)
                    .map_err(|e| format!("{path}: {e}"))?,
            ),
            None => None,
        };
        let identity = PackageIdentity {
            id: manifest.id.clone(),
            digest: digest_text(whole.finish().as_ref()),
        };
        Ok((manifest, component, identity))
    }

    /// Read and validate a package from a user-selected directory. Nothing runs.
    pub fn load_package(&mut self, dir: &Path) -> Result<String, String> {
        let package = Self::read_package(dir)?;
        Ok(self.replace_package(dir, package))
    }

    fn replace_package(
        &mut self,
        dir: &Path,
        (manifest, component, identity): (Manifest, Option<ComponentFile>, PackageIdentity),
    ) -> String {
        let id = manifest.id.clone();
        let disabled = self.packages.get(&id).is_some_and(|old| old.disabled);
        let mut lifecycle = self
            .packages
            .get(&id)
            .map(|old| Lifecycle::after(old.lifecycle.generation()))
            .unwrap_or_else(|| Lifecycle::after(self.last_retired_generation));
        lifecycle.validated().expect("discovered package");
        lifecycle.dormant().expect("validated package");
        if disabled {
            lifecycle.stopping().expect("dormant package");
            lifecycle.stopped().expect("stopping package");
        }
        // A reload replaces the old package: its generation moves on first.
        if let Some(old) = self.packages.remove(&id) {
            self.calls
                .retain(|_, call| call.extension != old.manifest.id);
        }
        let (mut resources, themes, snippets, locales) = accept_resources(dir, &manifest);
        let keymaps = accept_keymaps(dir, &manifest, &mut resources);
        let icon = manifest.icon.as_deref().and_then(|path| {
            match crate::infrastructure::extensions::icon::prepare(dir, path) {
                Ok(image) => Some(std::sync::Arc::new(image)),
                Err(error) => {
                    resources.rejected.push(("icon".to_owned(), error));
                    None
                }
            }
        });
        let mut document = |field: &str, path: Option<&str>| {
            path.and_then(|path| {
                match crate::infrastructure::extensions::documentation::load(dir, path) {
                    Ok(content) => Some(content),
                    Err(error) => {
                        resources.rejected.push((field.to_owned(), error));
                        None
                    }
                }
            })
        };
        let readme = document("readme", manifest.readme.as_deref());
        let changelog = document("changelog", manifest.changelog.as_deref());
        self.resources_revision += 1;
        let resolved = crate::features::extensions::settings::resolve(
            &manifest.contributes.settings,
            &self.settings.user,
            self.settings.project.as_ref(),
            self.settings.trusted,
        );
        self.packages.insert(
            id.clone(),
            Package {
                manifest,
                icon,
                readme,
                changelog,
                resources,
                disabled,
                resource_revision: self.resources_revision,
                themes,
                snippets,
                locales,
                keymaps,
                dir: dir.to_path_buf(),
                identity,
                lifecycle,
                feeds: HashMap::new(),
                document_views: HashMap::new(),
                documents_initialized: false,
                last_selection: None,
                provider_configurations: HashMap::new(),
                provider_revision: 0,
                pending_saved: HashMap::new(),
                pending_files: Vec::new(),
                resolved,
                ledger: OperationLedger::new(RECEIPTS),
                pending: PendingTriggers::new(PENDING_COMMANDS),
                logs: Vec::new(),
                last_error: None,
                component,
                code_source: None,
            },
        );
        id
    }

    /// Re-read a package from its directory (development reload, design §8.2).
    ///
    /// The old instance is stopped first and the generation moves on, so its
    /// unconfirmed operations are never replayed and its callbacks cannot act
    /// on the new instance. Grants follow the content digest: an unchanged
    /// package keeps what it was granted, a changed one must be granted again.
    pub fn reload(&mut self, id: &str) -> Result<Vec<Effect>, String> {
        let dir = self
            .packages
            .get(id)
            .ok_or("unknown extension")?
            .dir
            .clone();
        let package = Self::read_package(&dir)?;
        if package.0.id != id {
            return Err(format!("manifest now identifies {}", package.0.id));
        }
        let old_digest = self.packages[id].identity.digest.clone();
        let mut effects = self.stop(id);
        let new_id = self.replace_package(&dir, package);
        if self.packages[&new_id].identity.digest == old_digest {
            self.grant_declared(&new_id);
        } else {
            effects.push(Effect::Toast(format!(
                "{new_id} changed on disk; its permissions must be granted again"
            )));
        }
        Ok(effects)
    }

    /// Start using the package folder `dir`, a new install or a new version of one
    /// that is loaded: what ran before from another folder is stopped, and the
    /// capabilities the package declares are granted, because the user asked for
    /// this install (and confirmed what it asks for). Returns its id.
    pub fn adopt(&mut self, dir: &Path) -> Result<(String, Vec<Effect>), String> {
        let package = Self::read_package(dir)?;
        let effects = if self.packages.contains_key(&package.0.id) {
            self.stop(&package.0.id)
        } else {
            Vec::new()
        };
        let id = self.replace_package(dir, package);
        self.grant_declared(&id);
        Ok((id, effects))
    }

    /// The user approves the package's declared capabilities.
    pub fn grant_declared(&mut self, id: &str) {
        if let Some(package) = self.packages.get(id) {
            for capability in &package.manifest.capabilities {
                self.grants.grant_package(&package.identity, capability);
            }
        }
    }

    pub(super) fn authorize(
        &self,
        package: &Package,
        capability: &str,
    ) -> Result<(), ExtensionError> {
        if !package
            .manifest
            .capabilities
            .iter()
            .any(|c| c == capability)
        {
            return Err(ExtensionError::new(
                ErrorKind::PermissionDenied,
                format!("`{capability}` is not declared by {}", package.manifest.id),
            ));
        }
        self.grants
            .authorize(&package.identity, capability, None)
            .map_err(|denial| {
                ExtensionError::new(
                    ErrorKind::PermissionDenied,
                    match denial {
                        Denial::PackageNotGranted => format!(
                            "`{capability}` has not been granted to {}",
                            package.manifest.id
                        ),
                        other => format!("{other:?}"),
                    },
                )
            })
    }

    pub(super) fn owner_of(&self, command: &str) -> Option<&str> {
        self.packages
            .values()
            .find(|package| {
                package
                    .manifest
                    .contributes
                    .commands
                    .iter()
                    .any(|c| c.id == command)
            })
            .map(|package| package.manifest.id.as_str())
    }

    /// The settings of the loaded packages that declare any, by name.
    pub(crate) fn settings_sections(&self) -> Vec<crate::features::extensions::settings::Section> {
        use crate::features::extensions::settings::{Section, shown};
        let mut sections: Vec<Section> = self
            .packages
            .values()
            .filter(|package| !package.disabled && !package.manifest.contributes.settings.is_empty())
            .map(|package| Section {
                id: package.manifest.id.clone(),
                name: package.manifest.name.clone().unwrap_or_else(|| package.manifest.id.clone()),
                settings: shown(
                    &package.manifest.contributes.settings,
                    &self.settings.user,
                    self.settings.project.as_ref(),
                    self.settings.trusted,
                ),
            })
            .collect();
        sections.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        sections
    }

    /// New contents of the settings files (design §6). Each package resolves
    /// its own keys; running ones are told which values changed.
    pub fn set_setting_sources(
        &mut self,
        user: serde_json::Value,
        project: Option<serde_json::Value>,
        trusted: bool,
    ) -> Vec<Effect> {
        let previous_user = self.settings.user.clone();
        self.settings = SettingSources {
            user,
            project,
            trusted,
        };
        let mut effects = Vec::new();
        for (id, package) in self.packages.iter_mut() {
            let declarations = &package.manifest.contributes.settings;
            let user_changed = crate::features::extensions::settings::resolve(
                declarations,
                &previous_user,
                None,
                false,
            )
            .values
                != crate::features::extensions::settings::resolve(
                    declarations,
                    &self.settings.user,
                    None,
                    false,
                )
                .values;
            if user_changed {
                let owner = loog_workspace_api::Owner {
                    id: id.clone(),
                    generation: package.lifecycle.generation(),
                };
                if let Some(notice) = self.workspace_settings.get_mut(&owner)
                    && *notice == workspaces::SettingNotice::Clean
                {
                    *notice = workspaces::SettingNotice::Dirty;
                }
            }
            let resolved = crate::features::extensions::settings::resolve(
                &package.manifest.contributes.settings,
                &self.settings.user,
                self.settings.project.as_ref(),
                self.settings.trusted,
            );
            let changed = crate::features::extensions::settings::changed(
                &package.resolved.values,
                &resolved.values,
            );
            package.resolved = resolved;
            if package.lifecycle.state() == State::Active {
                effects.push(Effect::Submit(Job::Settings {
                    id: id.clone(),
                    generation: package.lifecycle.generation(),
                    values: package.resolved.values.clone(),
                    changed,
                }));
            }
        }
        effects.extend(self.publish_settings_notices());
        effects
    }

    /// One block per package for the diagnostics entry (design §8.2): identity,
    /// state, why it failed, what it may do, and its latest log lines. Document
    /// text and command arguments are never included.
    pub fn report(&self) -> String {
        if self.packages.is_empty() {
            return "No extensions installed".to_owned();
        }
        let mut ids: Vec<_> = self.packages.keys().collect();
        ids.sort();
        ids.into_iter()
            .map(|id| {
                let package = &self.packages[id];
                let granted: Vec<_> = package
                    .manifest
                    .capabilities
                    .iter()
                    .filter(|c| self.authorize(package, c).is_ok())
                    .map(String::as_str)
                    .collect();
                let mut block = format!(
                    "{} {} [{:?}] generation {} api {}\n  permissions: {}",
                    id,
                    package.manifest.version,
                    package.lifecycle.state(),
                    package.lifecycle.generation(),
                    package.manifest.api.as_deref().unwrap_or("resources only"),
                    if granted.is_empty() {
                        "none granted".to_owned()
                    } else {
                        granted.join(", ")
                    },
                );
                if let Some(stage) = package.lifecycle.failure() {
                    block.push_str(&format!("\n  failed at: {stage:?}"));
                }
                if let Some(error) = &package.last_error {
                    block.push_str(&format!("\n  error: {error}"));
                }
                if package.resources != Accepted::default() {
                    let r = &package.resources;
                    block.push_str(&format!(
                        "\n  resources: {} theme(s), {} highlight pack(s), {} snippet file(s), {} display language(s)",
                        r.themes.len(),
                        r.highlight.len(),
                        r.snippets.len(),
                        r.locales.len()
                    ));
                    for (id, reason) in &r.rejected {
                        block.push_str(&format!("\n  resource rejected: {id} ({reason})"));
                    }
                }
                for ignored in &package.resolved.ignored {
                    block.push_str(&format!(
                        "\n  setting ignored: {} ({})",
                        ignored.key, ignored.reason
                    ));
                }
                for (level, line) in package.logs.iter().rev().take(3).rev() {
                    block.push_str(&format!("\n  log[{level}]: {line}"));
                }
                block
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
