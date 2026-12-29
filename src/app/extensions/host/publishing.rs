//! What the host publishes to the editor: settings, language services, snippets and themes.
use super::*;

impl ExtensionHost {
    /// What the Settings page lists for extensions.
    pub(crate) fn settings_sections(&self) -> Vec<crate::features::extensions::settings::Section> {
        self.inner.service.lock().unwrap().settings_sections()
    }

    /// Read the user and project setting files again and tell running
    /// extensions which values changed. Project values only count in a trusted
    /// folder. Files are read when asked for (start, reload), not watched.
    pub(crate) fn refresh_settings(&self, app: &AppState) {
        let user = self
            .inner
            .user_settings
            .as_deref()
            .and_then(read_json)
            .unwrap_or_else(|| serde_json::json!({}));
        let root = app.explorer.model.roots().first().cloned();
        let project = root
            .as_ref()
            .and_then(|root| read_json(&root.join(".loog/extension-settings.json")));
        let trusted = root
            .as_ref()
            .is_some_and(|root| self.inner.trust.is_trusted(root));
        let effects = self
            .inner
            .service
            .lock()
            .unwrap()
            .set_setting_sources(user, project, trusted);
        for effect in effects {
            if let (Effect::Submit(job), Some(executor)) = (effect, self.inner.executor.get()) {
                executor.submit(job);
            }
        }
    }

    /// The installed extensions that answer for languages, for the language services panel
    /// and the status bar. What a running extension reports about `document`
    /// decides how it is doing; the lifecycle tells the rest.
    pub(crate) fn needs_attention(&self) -> bool {
        use crate::features::extensions::lifecycle::State;
        let service = self.inner.service.lock().unwrap();
        let failed = service.packages().any(|package| package.lifecycle.state() == State::Failed);
        failed
    }

    pub(crate) fn language_services(
        &self,
        document: Option<&loog_workspace_api::ResourceRef>,
    ) -> Vec<crate::features::language_services_menu::Service> {
        use crate::app::language_services_menu::{report_state, short, state_of};
        use crate::features::language_services_menu::{Service, State};
        let service = self.inner.service.lock().unwrap();
        service
            .packages()
            .filter(|package| {
                !package
                    .manifest
                    .contributes
                    .language_service
                    .providers
                    .is_empty()
            })
            .map(|package| {
                let declared = &package.manifest.contributes.language_service;
                let mut languages: Vec<String> = declared
                    .providers
                    .iter()
                    .flat_map(|provider| provider.selector.languages.iter().cloned())
                    .collect();
                languages.sort();
                languages.dedup();
                let mut state = state_of(package.lifecycle.state());
                let mut note = String::new();
                if state == State::Failed {
                    note = package.last_error.as_deref().map(short).unwrap_or_default();
                } else if state == State::Ready {
                    // Running: what it says about itself, the most urgent first.
                    let reports = service.service_reports(&package.manifest.id, document);
                    let reported =
                        State::most_urgent(reports.iter().map(|report| report_state(report.0)));
                    if let Some(reported) = reported {
                        state = reported;
                        note = reports
                            .iter()
                            .find(|report| report_state(report.0) == reported)
                            .and_then(|report| report.1)
                            .map(short)
                            .unwrap_or_default();
                    }
                }
                Service {
                    extension: package.manifest.id.clone(),
                    name: declared
                        .name
                        .clone()
                        .or_else(|| package.manifest.name.clone())
                        .unwrap_or_else(|| package.manifest.id.clone()),
                    languages,
                    state,
                    note,
                }
            })
            .collect()
    }

    /// Add the snippets packages contribute for this language to the open
    /// completion session.
    pub(crate) fn offer_snippets(&self, app: &mut AppState, word_start: usize) {
        let effects = self
            .inner
            .service
            .lock()
            .unwrap()
            .snippet_offers(app, word_start);
        self.inner.apply(app, effects);
    }

    pub(crate) fn execute_provider_command(&self, source: u64, raw: &serde_json::Value) {
        let effects = self
            .inner
            .service
            .lock()
            .unwrap()
            .execute_provider_command(source, raw);
        self.submit(effects);
    }

    pub(crate) fn start_language_resources(&self, app: &mut AppState) {
        self.inner.language_sources.get_or_init(Mutex::default);
        self.inner.resources_seen.store(u64::MAX, Ordering::Relaxed);
        self.publish_resources(app);
    }

    /// Publish which extension owns input and its mode, so the key engine sees it as the
    /// focus path's `input_mode` scope. Returns whether it changed.
    pub(crate) fn publish_input_mode(&self, app: &mut AppState) -> bool {
        let (mode, capture, caret) = {
            let service = self.inner.service.lock().unwrap();
            (service.input_mode(), service.input_capture(), service.input_caret())
        };
        let input = &mut app.extension_input;
        if input.mode == mode && input.capture == capture && input.caret == caret {
            return false;
        }
        input.mode = mode;
        input.capture = capture;
        input.caret = caret;
        true
    }

    /// The window's answer to a write an extension asked for.
    pub(crate) fn written(
        &self,
        id: String,
        generation: u64,
        ticket: u64,
        status: loog_extension_host::WriteStatus,
    ) {
        self.submit(vec![Effect::Submit(Job::Written {
            id,
            generation,
            ticket,
            status,
        })]);
    }

    /// Publish the enabled contribution set before syncing open documents and
    /// providers. Every operation that changes the package set advances its
    /// resource revision, including replacement at the same disk path.
    pub(crate) fn publish_resources(&self, app: &mut AppState) -> bool {
        let (themes, locales, keymaps, language_sources) = {
            let service = self.inner.service.lock().unwrap();
            let revision = service.resources_revision();
            if self.inner.resources_seen.swap(revision, Ordering::Relaxed) == revision {
                return false;
            }
            let sources = self.inner.language_sources.get().and_then(|published| {
                let packages = service.contributing_packages().filter(|package| {
                    let contributes = &package.manifest.contributes;
                    !contributes.languages.is_empty()
                        || !contributes.highlight.is_empty()
                        || !contributes.highlight_queries.is_empty()
                });
                let stamps = packages
                    .clone()
                    .map(|p| (p.manifest.id.clone(), p.resource_revision))
                    .collect();
                let mut published = published.lock().unwrap();
                if published.as_ref() == Some(&stamps) {
                    return None;
                }
                *published = Some(stamps);
                Some(ExtensionSources::new(
                    packages.map(|p| (p.dir.as_path(), &p.manifest)),
                ))
            });
            (
                service.themes(),
                service.locales(),
                service.keymap_layers(),
                sources,
            )
        };
        self.publish_themes(app, themes);
        // The chosen language (`ui_language`) is kept by the localization module, so a
        // package that loads after the setting was read is picked up here.
        crate::features::localization::set_available(locales);
        // Contributed key layers follow the package set the same way, and a pending key
        // sequence means nothing under the new keymap.
        crate::features::keys::active::set_contributed(keymaps);
        app.keymap.clear();
        if let Some(sources) = language_sources {
            self.publish_language_resources(app, sources);
        }
        true
    }

    fn publish_language_resources(&self, app: &mut AppState, sources: ExtensionSources) {
        let packages = sources.load();
        match packages.registry() {
            Ok(registry) => {
                let errors = packages.activity().errors;
                Registry::install(registry);
                language_packs::resources().replace(packages);
                if app.refresh_language_rules() {
                }
                if !errors.is_empty() {
                    app.report_failure(
                        "extensions",
                        "Extensions",
                        "Could not load some language resources",
                        format!(
                            "Could not load some language resources. {}",
                            errors.into_iter().take(4).collect::<Vec<_>>().join("\n")
                        ),
                    );
                }
            }
            Err(error) => {
                app.report_failure(
                    "extensions",
                    "Extensions",
                    "Could not load language resources",
                    format!("Could not load language resources: {error}"),
                );
            }
        }
    }

    fn publish_themes(&self, app: &mut AppState, themes: Vec<super::super::PackageTheme>) {
        crate::ui::theme::set_package_themes(themes);
        // Settings are read before packages load, so a package theme they name is
        // picked up here.
        if let Some(wanted) = crate::features::settings::theme_id::ThemeId::take_wanted()
            && app.preferences.values().theme == Default::default()
        {
            app.preferences.values_mut().theme = wanted;
        }
        // A package may have changed the colours of the theme in use.
        crate::app::theme_cache::remember(app.preferences.values().theme);
    }

    /// Whether an extension declares a language server for the language `name`.
    pub(crate) fn serves_language(&self, name: &str) -> bool {
        self.inner.service.lock().unwrap().serves_language(name)
    }
}
