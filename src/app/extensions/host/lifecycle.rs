//! Installing, enabling, stopping and restarting extensions.
use super::*;

impl ExtensionHost {
    /// Retry process-capable language owners only for documents inside a newly
    /// trusted folder. Every process launch still checks the persisted trust store.
    pub(crate) fn resume_tools_in(&self, context: &AppContext, root: &Path) {
        context.update(|app| {
            let mut service = self.inner.service.lock().unwrap();
            let languages = app
                .workspace
                .documents
                .values()
                .filter(|d| {
                    d.is_text()
                        && d.meta
                            .local_path()
                            .is_some_and(|path| path.starts_with(root))
                })
                .map(|d| d.meta.lang.definition().name.as_ref())
                .collect::<Vec<_>>();
            let ids = service
                .packages()
                .filter(|p| {
                    !matches!(
                        p.lifecycle.state(),
                        crate::features::extensions::lifecycle::State::Stopped
                            | crate::features::extensions::lifecycle::State::Stopping
                    ) && p
                        .manifest
                        .capabilities
                        .iter()
                        .any(|c| c == "process.execute-local")
                        && p.manifest
                            .contributes
                            .language_service
                            .providers
                            .iter()
                            .any(|provider| {
                                provider
                                    .selector
                                    .languages
                                    .iter()
                                    .any(|lang| languages.contains(&lang.as_str()))
                            })
                })
                .map(|p| p.manifest.id.clone())
                .collect::<Vec<_>>();
            for id in ids {
                match service.reload(&id) {
                    Ok(effects) => self.inner.apply(app, effects),
                    Err(error) => {
                        app.report_extension_failure(
                            &id,
                            "Could not reload the extension",
                            format!("{id}: {error}"),
                        );
                    }
                }
            }
        });
    }

    /// A folder lost its trust: what runs there stops.
    pub(crate) fn stop_tools_in(&self, root: &Path) {
        let effects = self.inner.service.lock().unwrap().stop_tools_in(root);
        for effect in effects {
            match effect {
                Effect::CancelTask { task } => {
                    if let Some(runner) = self.inner.runner.get() {
                        runner.cancel(task);
                    }
                }
                Effect::KillProcess { process } => {
                    if let Some(runner) = self.inner.processes.get() {
                        runner.kill(process);
                    }
                }
                _ => {}
            }
        }
    }

    /// Whether save participants would run for these files.
    pub(crate) fn participates(&self, app: &AppState, files: &[FileId]) -> bool {
        self.inner
            .service
            .lock()
            .unwrap()
            .has_participants(app, files)
    }

    /// Run the save participants over `files`, then call `then` on the UI
    /// thread with whether the files may be written. Without any participant
    /// it is called straight away.
    pub(crate) fn prepare_save(
        &self,
        context: &AppContext,
        files: Vec<FileId>,
        then: SaveContinuation,
    ) {
        let mut then = Some(then);
        context.update(|app| {
            let busy = {
                let service = self.inner.service.lock().unwrap();
                files.iter().any(|file| service.saving(*file))
            };
            if busy {
                app.show_error("A save is already waiting for the extensions");
                if let Some(then) = then.take() {
                    let context = self.inner.context.clone();
                    self.inner.application.post(move || then(&context, false));
                }
                return;
            }
            let (chain, effects) = self.inner.service.lock().unwrap().begin_save(app, files);
            if let Some(then) = then.take() {
                self.inner.saves.lock().unwrap().insert(chain, then);
            }
            self.inner.apply(app, effects);
            // A participant that never answers is cut off by the chain deadline.
            let inner = Arc::downgrade(&self.inner);
            let context = self.inner.context.clone();
            let application = self.inner.application.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(
                    super::super::save::SAVE_DEADLINE_MS + 100,
                ));
                application.post(move || {
                    let Some(inner) = inner.upgrade() else {
                        return;
                    };
                    context.update(|app| {
                        let effects = inner.service.lock().unwrap().expire_save(chain);
                        inner.apply(app, effects);
                    });
                });
            });
        });
    }

    /// Reload every package from disk; failures are shown, nothing is replayed.
    pub(crate) fn reload_all(&self, context: &AppContext) {
        context.update(|app| {
            crate::app::file_preview::retire_owner(context, app, None);
            let mut service = self.inner.service.lock().unwrap();
            let mut ids: Vec<String> = service.packages().map(|p| p.manifest.id.clone()).collect();
            ids.sort();
            let mut reloaded = 0;
            for id in ids {
                match service.reload(&id) {
                    Ok(effects) => {
                        reloaded += 1;
                        self.inner.apply(app, effects);
                    }
                    Err(error) => {
                        app.report_extension_failure(
                            &id,
                            "Could not reload the extension",
                            format!("{id}: {error}"),
                        );
                    }
                }
            }
            drop(service);
            self.refresh_settings(app);
            app.show_toast(format!("Reloaded {reloaded} extension(s)"));
        });
    }

    /// Install the extension package `archive` and start using it. The result is
    /// shown as a message: what was installed, or why it was not.
    pub(crate) fn import(&self, context: &AppContext, archive: &Path) {
        let Some(directory) =
            crate::infrastructure::language_packs::user_resource_directory("extensions")
        else {
            context
                .update(|app| app.show_error("There is no folder for extensions on this system"));
            return;
        };
        self.import_into(context, archive, &directory);
    }

    pub(in crate::app::extensions) fn import_into(
        &self,
        context: &AppContext,
        archive: &Path,
        directory: &Path,
    ) {
        let imported = crate::infrastructure::extensions::package::import(
            archive,
            directory,
            env!("CARGO_PKG_VERSION"),
        );
        context.update(|app| match imported {
            Err(error) => app.show_error(crate::features::localization::tr_with(
                "Could not import {path}: {error}",
                &[
                    ("path", &archive.display().to_string()),
                    ("error", &error.to_string()),
                ],
            )),
            Ok(done) => {
                let mut service = self.inner.service.lock().unwrap();
                // A new version lives in a folder of its own, so the old one is
                // stopped and the new folder is loaded in its place.
                let loaded = service.adopt(&done.directory).map(|(_, effects)| {
                    self.inner.apply(app, effects);
                });
                let rejected = service
                    .package(&done.id)
                    .map(|package| {
                        package
                            .resources
                            .rejected
                            .iter()
                            .map(|(id, error)| format!("{id}: {error}"))
                            .collect::<Vec<_>>()
                            .join("; ")
                    })
                    .unwrap_or_default();
                drop(service);
                self.refresh_settings(app);
                match loaded {
                    Err(error) => {
                        app.report_extension_failure(
                            &done.id,
                            "Imported, but could not load",
                            format!("Imported {} but could not load it: {error}", done.name),
                        );
                    }
                    Ok(()) => {
                        app.extensions_ui.show_installed(done.id.clone());
                        app.apply(crate::features::keymap::action::Action::OpenExtensions);
                        if !rejected.is_empty() {
                            app.report_extension_failure(
                                &done.id,
                                "Some resources could not load",
                                format!(
                                    "Imported {} but some resources could not load: {rejected}",
                                    done.name
                                ),
                            );
                            return;
                        }
                        app.show_success(format!(
                            "{} {} {}",
                            if done.replaced.is_some() {
                                "Updated"
                            } else {
                                "Imported"
                            },
                            done.name,
                            done.version,
                        ));
                    }
                }
            }
        });
    }

    /// The folder installed packages live in, when this host has one.
    pub(super) fn directory(&self) -> Option<&Path> {
        self.inner.user_settings.as_deref()?.parent()
    }

    /// Stop the extensions the user turned off in an earlier run, right after loading.
    pub(crate) fn restore_disabled(&self, app: &mut AppState) {
        let Some(directory) = self.directory() else {
            return;
        };
        let disabled = crate::infrastructure::extensions::state::disabled(directory);
        for id in disabled {
            let result = self.inner.service.lock().unwrap().disable(&id);
            if let Ok(effects) = result {
                self.inner.apply(app, effects);
            }
        }
    }

    /// Turn an extension off or on now and keep the choice for the next run.
    pub(crate) fn set_enabled(&self, context: &AppContext, id: &str, enabled: bool) {
        context.update(|app| {
            let result = {
                let mut service = self.inner.service.lock().unwrap();
                let Some(package) = service.package(id) else {
                    return app.show_error(format!("{id}: unknown extension"));
                };
                if let Some(directory) = self.directory()
                    && let Err(error) = crate::infrastructure::extensions::state::set_enabled(
                        directory, id, enabled,
                    )
                {
                    let name = package.manifest.name.as_deref().unwrap_or(id);
                    return app
                        .show_error(format!("Could not keep the choice for {name}: {error}"));
                }
                if enabled {
                    service.enable(id).map(|()| Vec::new())
                } else {
                    service.disable(id)
                }
            };
            let effects = match result {
                Ok(effects) => effects,
                Err(error) => return app.show_error(format!("{id}: {error}")),
            };
            crate::app::file_preview::retire_owner(context, app, Some(id));
            self.inner.apply(app, effects);
        });
    }

    /// Stop an installed extension and delete its folder. A package loaded from
    /// anywhere else is left alone: only what Loog installed is Loog's to delete.
    pub(crate) fn uninstall(&self, context: &AppContext, id: &str) {
        context.update(|app| {
            let Some(directory) = self.directory().map(Path::to_path_buf) else {
                return app.show_error("There is no folder for extensions on this system");
            };
            let mut service = self.inner.service.lock().unwrap();
            let Some(package) = service.package(id) else {
                return app.show_error(format!("{id}: unknown extension"));
            };
            let name = package
                .manifest
                .name
                .clone()
                .unwrap_or_else(|| id.to_owned());
            if crate::infrastructure::extensions::state::installed_id(&directory, &package.dir)
                .as_deref()
                != Some(id)
            {
                let place = package.dir.display().to_string();
                return app.show_error(crate::features::localization::tr_with(
                    "{name} was not installed by Loog; delete {place} yourself",
                    &[("name", &name.to_string()), ("place", &place)],
                ));
            }
            // Another extension that requires this one keeps it installed.
            let unused_runtimes =
                match crate::infrastructure::extensions::install::removal_check(&directory, id) {
                    Ok(unused) => unused,
                    Err(why) => {
                        return app.show_error(crate::features::localization::tr_with(
                            "Cannot uninstall {name}: {error}",
                            &[("name", &name.to_string()), ("error", &why.to_string())],
                        ));
                    }
                };
            let effects = match service.uninstall(id) {
                Ok((_, effects)) => effects,
                Err(error) => return app.show_error(format!("{id}: {error}")),
            };
            drop(service);
            self.inner.apply(app, effects);
            // What it put in the recent list cannot be opened any more.
            crate::app::recent_extensions::forget_owner(app, id);
            if app.extensions_ui.selected.as_deref() == Some(id) {
                app.extensions_ui.selected = None;
            }
            // Every installed version goes, and the record of it.
            if let Err(error) = crate::infrastructure::extensions::state::remove(&directory, id) {
                return app.show_error(format!(
                    "Uninstalled {name} but could not delete it: {error}"
                ));
            }
            // A user-installed version can shadow an extension that ships with Loog.
            // Removing the override exposes the bundled version again.
            if let Some(bundled) =
                language_packs::bundled_extensions_directory().map(|root| root.join(id))
                && bundled.join("manifest.json").is_file()
                && let Err(error) = self.load_package(&bundled)
            {
                app.report_extension_failure(
                    id,
                    "Could not restore the bundled version",
                    format!("Could not restore the bundled version of {name}. {error}"),
                );
                return;
            }
            if !unused_runtimes.is_empty() {
                app.show_toast(format!(
                    "Nothing uses {} any more; you can uninstall it",
                    unused_runtimes.join(", ")
                ));
            }
        });
    }

    /// Give every failed extension a new generation; it starts again when it is next needed.
    pub(crate) fn retry_failed(&self, context: &AppContext) {
        context.update(|app| {
            let mut service = self.inner.service.lock().unwrap();
            let failed: Vec<String> = service
                .packages()
                .filter(|p| p.lifecycle.state() == super::super::State::Failed)
                .map(|p| p.manifest.id.clone())
                .collect();
            let retried = failed.iter().filter(|id| service.retry(id).is_ok()).count();
            app.show_toast(match retried {
                0 => "No extension has failed".to_owned(),
                n => format!("Retrying {n} extension(s) when they are next needed"),
            });
        });
    }

    /// Stop every running extension, which also stops the language servers they
    /// declare. `workspace::ReloadExtensions` brings them back.
    pub(crate) fn stop_all(&self, context: &AppContext) {
        context.update(|app| {
            let mut service = self.inner.service.lock().unwrap();
            let running: Vec<String> = service
                .packages()
                .filter(|p| p.lifecycle.state() != super::super::State::Stopped)
                .map(|p| p.manifest.id.clone())
                .collect();
            let count = running.len();
            for id in running {
                let effects = service.stop(&id);
                self.inner.apply(app, effects);
            }
            app.show_toast(format!(
                "Stopped {count} extension(s); reload them with workspace::ReloadExtensions"
            ));
        });
    }

    /// Stop an extension and make it ready again: it starts when something it serves
    /// next needs it. Unlike `set_enabled`, nothing is kept for the next run.
    pub(crate) fn restart(&self, context: &AppContext, id: &str) {
        context.update(|app| {
            let result = {
                let mut service = self.inner.service.lock().unwrap();
                service
                    .disable(id)
                    .and_then(|effects| service.enable(id).map(|()| effects))
            };
            match result {
                Ok(effects) => self.inner.apply(app, effects),
                Err(error) => app.show_error(format!("{id}: {error}")),
            }
        });
    }

    /// Turn an extension on again. One that failed has only to be retried; one that was
    /// turned off is enabled, which is kept for the next run.
    pub(crate) fn turn_on(&self, context: &AppContext, id: &str) {
        let failed = self
            .inner
            .service
            .lock()
            .unwrap()
            .package(id)
            .is_some_and(|package| package.lifecycle.state() == super::super::State::Failed);
        if failed {
            if let Err(error) = self.retry(id) {
                context.update(|app| app.show_error(format!("{id}: {error}")));
            }
        } else {
            self.set_enabled(context, id, true);
        }
    }

    pub(crate) fn report(&self) -> String {
        self.inner.service.lock().unwrap().report()
    }

    pub(crate) fn retry(&self, id: &str) -> Result<(), String> {
        self.inner.service.lock().unwrap().retry(id)
    }
}
