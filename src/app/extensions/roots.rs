//! Workspace roots, trust and the packages that contribute to them.
use super::*;

impl ExtensionService {
    pub fn set_trust(
        &mut self,
        trust: std::sync::Arc<crate::infrastructure::extensions::trust_store::TrustStore>,
    ) {
        self.trust = Some(trust);
    }

    pub(super) fn root_key(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    pub(super) fn contributing_packages(&self) -> impl Iterator<Item = &Package> + Clone {
        self.packages()
            .filter(|p| p.lifecycle.state() != State::Stopped)
    }

    /// The themes of loaded packages that were not stopped, in id order. Themes
    /// are data, so they need no grant and no trusted folder.
    pub(crate) fn themes(&self) -> Vec<PackageTheme> {
        let mut themes: Vec<PackageTheme> = self
            .contributing_packages()
            .flat_map(|package| package.themes.iter().cloned())
            .collect();
        themes.sort_by(|a, b| a.0.cmp(&b.0));
        themes
    }

    /// The display languages of loaded packages that were not stopped, in package id
    /// order. Like themes they are data, so they need no grant and no trusted folder.
    pub(crate) fn locales(&self) -> Vec<crate::features::localization::Locale> {
        let mut packages: Vec<&Package> = self.contributing_packages().collect();
        packages.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        packages
            .into_iter()
            .flat_map(|package| package.locales.iter().cloned())
            .collect()
    }

    /// The key binding layers of loaded packages that were not stopped, in package id order,
    /// each package's layers in manifest order. Like themes they are data, so they need no
    /// grant and no trusted folder.
    pub(crate) fn keymap_layers(&self) -> Vec<crate::features::keys::rules::Layer> {
        let mut packages: Vec<&Package> = self.contributing_packages().collect();
        packages.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        packages
            .into_iter()
            .flat_map(|package| package.keymaps.iter().cloned())
            .collect()
    }

    /// Whether an execution-capable extension supplies providers for `name`.
    pub fn serves_language(&self, name: &str) -> bool {
        self.packages.values().any(|package| {
            !matches!(package.lifecycle.state(), State::Stopped | State::Failed)
                && package.manifest.has_behaviour()
                && package
                    .manifest
                    .capabilities
                    .iter()
                    .any(|cap| cap == "process.execute-local")
                && package
                    .manifest
                    .contributes
                    .language_service
                    .providers
                    .iter()
                    .any(|provider| {
                        provider
                            .selector
                            .languages
                            .iter()
                            .any(|language| language == name)
                    })
        })
    }

    fn root_refs(&self) -> Vec<loog_extension_host::RootRef> {
        self.roots
            .iter()
            .map(|(id, path)| loog_extension_host::RootRef {
                id: *id,
                path: path.to_string_lossy().into_owned(),
                name: path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string()),
            })
            .collect()
    }

    /// Folders with their paths and stable storage keys, and the key of the
    /// whole set (workspace-scoped storage follows the set of folders).
    fn root_details(&self) -> (Vec<(loog_extension_host::RootRef, PathBuf, String)>, String) {
        let refs = self.root_refs();
        let details: Vec<_> = refs
            .into_iter()
            .zip(&self.roots)
            .map(|(reference, (_, path))| {
                (reference, path.clone(), stable_key(&Self::root_key(path)))
            })
            .collect();
        let mut paths: Vec<String> = self.roots.iter().map(|(_, p)| Self::root_key(p)).collect();
        paths.sort();
        (details, stable_key(&paths.join("\n")))
    }

    pub(super) fn roots_job(&self, id: &str, generation: u64) -> Effect {
        let (roots, workspace_key) = self.root_details();
        Effect::Submit(Job::Roots {
            id: id.to_owned(),
            generation,
            roots,
            workspace_key,
        })
    }

    /// Follow the workspace folders. A folder that is gone ends its tasks; a
    /// folder that is added again gets a new handle (design §5.1).
    pub(super) fn sync_roots(&mut self, app: &AppState) -> Vec<Effect> {
        let current: Vec<PathBuf> = app.explorer.model.roots().to_vec();
        if self.roots.iter().map(|(_, path)| path).eq(current.iter()) {
            return Vec::new();
        }
        let mut effects = Vec::new();
        let gone: Vec<u64> = self
            .roots
            .iter()
            .filter(|(_, path)| !current.contains(path))
            .map(|(id, _)| *id)
            .collect();
        let gone_paths: Vec<_> = self
            .roots
            .iter()
            .filter(|(id, _)| gone.contains(id))
            .map(|(_, path)| path.clone())
            .collect();
        for (task, record) in &self.tasks {
            if record.root_id.is_some_and(|id| {
                gone.contains(&id) || gone_paths.iter().any(|path| record.cwd.starts_with(path))
            }) {
                effects.push(Effect::CancelTask { task: *task });
            }
        }
        let removed_watches: Vec<_> = self
            .watches
            .iter()
            .filter(|(_, record)| gone.contains(&record.root))
            .map(|(watch, _)| *watch)
            .collect();
        for watch in removed_watches {
            if let Some(record) = self.watches.remove(&watch) {
                effects.push(Effect::Submit(Job::Watch {
                    id: record.extension,
                    generation: record.generation,
                    credit: None,
                    message: Inbound::WatchFailed(loog_extension_host::WatchFailure {
                        watch: record.local,
                        error: crate::infrastructure::extensions::wire_error(&ExtensionError::new(
                            ErrorKind::ExpiredHandle,
                            "the watched folder is no longer open",
                        )),
                    }),
                }));
            }
            effects.push(Effect::StopWatch { watch });
        }
        effects.extend(
            self.processes
                .iter()
                .filter(|(_, record)| {
                    record.root_id.is_some_and(|id| {
                        gone.contains(&id)
                            || gone_paths.iter().any(|path| record.cwd.starts_with(path))
                    })
                })
                .map(|(process, _)| Effect::KillProcess { process: *process }),
        );
        // Something an extension left half-done in a folder that was opened since is reported once.
        for path in current
            .iter()
            .filter(|p| !self.roots.iter().any(|(_, known)| known == *p))
        {
            for note in crate::infrastructure::extensions::fileops::unfinished_notes(path) {
                effects.push(Effect::Error(format!(
                    "An extension's file operation did not finish; see {}",
                    note.display()
                )));
            }
        }
        let mut next = Vec::new();
        for path in current {
            let id = match self.roots.iter().find(|(_, known)| *known == path) {
                Some((id, _)) => *id,
                None => {
                    self.next_root += 1;
                    self.next_root
                }
            };
            next.push((id, path));
        }
        self.roots = next;
        for (id, package) in &self.packages {
            if package.lifecycle.state() == State::Active {
                effects.push(self.roots_job(id, package.lifecycle.generation()));
            }
        }
        effects
    }
}
