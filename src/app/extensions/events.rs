//! Events from the workers and the interface, applied to the service.
use super::*;

impl ExtensionService {
    pub fn handle_event(&mut self, app: &mut AppState, event: Event) -> Vec<Effect> {
        let event = match self.on_workspace_event(app, event) {
            Ok(done) => return done,
            Err(other) => *other,
        };
        let event = match self.on_providers_configured(app, event) {
            Ok(done) => return done,
            Err(other) => *other,
        };
        let event = match self.on_ui_event(app, event) {
            Ok(done) => return done,
            Err(other) => *other,
        };
        let event = match self.on_findings_event(app, event) {
            Ok(done) => return done,
            Err(other) => *other,
        };
        // Add a new event to exactly one of the handler groups above.
        match self.on_guest_event(app, event) {
            Ok(done) => done,
            Err(_) => unreachable!("every extension event belongs to a handler group"),
        }
    }

    /// Workspace submissions, wake-ups and operations, and expired providers.
    fn on_workspace_event(
        &mut self,
        app: &mut AppState,
        event: Event,
    ) -> Result<Vec<Effect>, Box<Event>> {
        Ok(match event {
            Event::WorkspaceSubmissions {
                id,
                generation,
                submissions,
            } => self.workspace_submissions(app, &id, generation, submissions),
            Event::WorkspaceWake => {
                let mut effects = self.observe_resource_documents(app);
                effects.extend(self.pump_workspaces());
                effects
            }
            Event::WorkspaceOperation {
                id,
                generation,
                operation,
                request,
            } => self.workspace_operation(app, &id, generation, operation, request),
            Event::ProviderExpired {
                id,
                generation,
                request,
            } => {
                let mut effects = Vec::new();
                if self
                    .provider_calls
                    .get(&request)
                    .is_some_and(|c| c.extension == id && c.generation == generation)
                {
                    self.cancel_provider(request, &mut effects);
                }
                effects
            }
            other => return Err(Box::new(other)),
        })
    }

    /// A package configured its language providers.
    fn on_providers_configured(
        &mut self,
        app: &mut AppState,
        event: Event,
    ) -> Result<Vec<Effect>, Box<Event>> {
        Ok(match event {
            Event::ProvidersConfigured {
                id,
                generation,
                configurations,
            } => {
                let mut changed = Vec::new();
                let mut disabled = Vec::new();
                let mut invalidate = Vec::new();
                if let Some(package) = self
                    .packages
                    .get_mut(&id)
                    .filter(|p| p.lifecycle.accepts(generation))
                {
                    for configuration in configurations {
                        if package
                            .manifest
                            .contributes
                            .language_service
                            .providers
                            .iter()
                            .any(|p| p.id == configuration.provider)
                        {
                            if package
                                .provider_configurations
                                .get(&configuration.provider)
                                .is_some_and(|before| {
                                    language::same_configuration(before, &configuration)
                                })
                            {
                                continue;
                            }
                            if package
                                .provider_configurations
                                .contains_key(&configuration.provider)
                                || !configuration.enabled
                            {
                                invalidate.push(configuration.provider.clone());
                            }
                            changed.push(configuration.provider.clone());
                            if !configuration.enabled {
                                disabled.push(configuration.provider.clone());
                            }
                            package
                                .provider_configurations
                                .insert(configuration.provider.clone(), configuration);
                            package.provider_revision += 1;
                        } else {
                            if package.logs.len() >= LOG_LIMIT {
                                package.logs.remove(0);
                            }
                            package
                                .logs
                                .push((1, "undeclared provider configuration refused".into()));
                        }
                    }
                    self.provider_seen.retain(|(owner, provider, _), _| {
                        owner != &id || !changed.contains(provider)
                    });
                }
                let mut effects = Vec::new();
                // COMPAT(native-provider-events): Base configuration controls
                // local documents only. Resource batches carry exact contexts;
                // retain the local ABI without a scheduled removal version.
                let pending = self
                    .provider_calls
                    .iter()
                    .filter(|(_, call)| {
                        call.extension == id
                            && call.resource.local_path().is_some()
                            && invalidate.contains(&call.provider)
                    })
                    .map(|(request, _)| *request)
                    .collect::<Vec<_>>();
                for request in pending {
                    self.cancel_provider(request, &mut effects);
                }
                for provider in disabled {
                    if let Some(source) = self.sources.get(&(id.clone(), provider)) {
                        effects.push(Effect::ClearLocalDiagnostics { source: *source });
                    }
                }
                effects.extend(self.observe(app));
                effects
            }
            other => return Err(Box::new(other)),
        })
    }

    /// UI changes, service status, links and the palette.
    fn on_ui_event(&mut self, app: &mut AppState, event: Event) -> Result<Vec<Effect>, Box<Event>> {
        Ok(match event {
            Event::UiChanged {
                id,
                generation,
                snapshot,
            } => {
                let snapshot = snapshot.lock().unwrap().take();
                match snapshot {
                    Some(snapshot) => self.ui_changed(app, &id, generation, snapshot),
                    None => vec![],
                }
            }
            Event::ServiceStatus {
                id,
                generation,
                reports,
            } => {
                if self
                    .packages
                    .get(&id)
                    .is_some_and(|package| package.lifecycle.accepts(generation))
                {
                    self.service_status.insert(id, (generation, reports));
                }
                vec![]
            }
            Event::Runnables {
                id,
                generation,
                changes,
            } => {
                self.runnables_changed(id, generation, changes);
                vec![]
            }
            Event::CommandRequests {
                id,
                generation,
                requests,
            } => self.commands_requested(id, generation, requests),
            Event::ContextKeys {
                id,
                generation,
                keys,
            } => {
                self.context_keys_changed(id, generation, keys);
                vec![]
            }
            Event::Notifications {
                id,
                generation,
                requests,
            } => {
                let Some(package) = self
                    .packages
                    .get(&id)
                    .filter(|package| package.lifecycle.accepts(generation))
                else {
                    return Ok(vec![]);
                };
                if !package
                    .manifest
                    .capabilities
                    .iter()
                    .any(|cap| cap == "notify")
                {
                    return Ok(vec![Effect::Error(format!(
                        "{id}: raising notifications needs the notify capability"
                    ))]);
                }
                let name = package.manifest.name.clone().unwrap_or_else(|| id.clone());
                vec![Effect::Notifications {
                    id,
                    generation,
                    name,
                    requests,
                }]
            }
            Event::Recent {
                id,
                generation,
                requests,
            } => {
                let Some(package) = self
                    .packages
                    .get(&id)
                    .filter(|package| package.lifecycle.accepts(generation))
                else {
                    return Ok(vec![]);
                };
                if !package
                    .manifest
                    .capabilities
                    .iter()
                    .any(|cap| cap == "recent")
                {
                    return Ok(vec![Effect::Error(format!(
                        "{id}: adding to the recent list needs the recent capability"
                    ))]);
                }
                let version = package.manifest.version.clone();
                vec![Effect::Recent {
                    id,
                    version,
                    requests,
                }]
            }
            Event::LinkCompleted {
                id,
                generation,
                completions,
            } => {
                if !self
                    .packages
                    .get(&id)
                    .is_some_and(|package| package.lifecycle.accepts(generation))
                {
                    return Ok(vec![]);
                }
                self.links_completed(&id, completions)
            }
            Event::Palette {
                id,
                generation,
                commands,
            } => {
                if !self
                    .packages
                    .get(&id)
                    .is_some_and(|package| package.lifecycle.accepts(generation))
                {
                    return Ok(vec![]);
                }
                // Rows to keep are stored here, where the package's version is known; the
                // palette only ever sees the rest. The last request of a round is the one kept.
                let (retain, commands): (Vec<_>, Vec<_>) =
                    commands.into_iter().partition(|command| {
                        matches!(command, loog_extension_host::PaletteCommand::Retain(_))
                    });
                if let Some(loog_extension_host::PaletteCommand::Retain(entries)) =
                    retain.into_iter().next_back()
                {
                    self.keep_retained(&id, entries);
                }
                if commands.is_empty() {
                    vec![]
                } else {
                    vec![Effect::Palette {
                        id,
                        generation,
                        commands,
                    }]
                }
            }
            other => return Err(Box::new(other)),
        })
    }

    /// Findings, watch and process controls, and a package finishing loading.
    fn on_findings_event(
        &mut self,
        app: &mut AppState,
        event: Event,
    ) -> Result<Vec<Effect>, Box<Event>> {
        Ok(match event {
            Event::Findings {
                id,
                generation,
                changes,
            } => {
                if !self
                    .packages
                    .get(&id)
                    .is_some_and(|package| package.lifecycle.accepts(generation))
                {
                    return Ok(vec![]);
                }
                let mut effects = Vec::new();
                for key in changes.withdrawn {
                    let source = self.source_for(&id, &format!("findings:{key}"));
                    effects.push(Effect::ClearFindings { source });
                }
                for file in changes.files {
                    let source = self.source_for(&id, &format!("findings:{}", file.key));
                    effects.push(Effect::PublishFindings {
                        source,
                        path: PathBuf::from(&file.path),
                        items: processes::closed_findings(&file),
                    });
                }
                effects
            }
            Event::WatchControls {
                id,
                generation,
                controls,
            } => self.watch_controls(&id, generation, controls),
            Event::ProcessControls {
                id,
                generation,
                controls,
            } => self.process_controls(&id, generation, controls),
            Event::Loaded {
                id,
                generation,
                result,
                source,
                aot_rejection,
                ..
            } => {
                if let Some(package) = self
                    .packages
                    .get_mut(&id)
                    .filter(|p| p.lifecycle.generation() == generation)
                {
                    package.code_source = Some(source);
                    if let Some(reason) = aot_rejection {
                        package
                            .logs
                            .push((1, format!("Published AOT not used: {reason}")));
                    }
                }
                let effects = self.loaded(&id, generation, result);
                let (mut setup, work): (Vec<_>, Vec<_>) = effects.into_iter().partition(|effect| {
                    matches!(
                        effect,
                        Effect::Submit(Job::Settings { .. } | Job::Roots { .. })
                    )
                });
                // Populate document views and deliver lifecycle boundaries before
                // replaying commands/provider calls that waited for activation.
                setup.extend(self.observe(app));
                setup.extend(self.flush_saved(app, &id));
                setup.extend(self.flush_files(&id));
                setup.extend(work);
                setup
            }
            other => return Err(Box::new(other)),
        })
    }

    /// Requests and reports from a running guest.
    fn on_guest_event(
        &mut self,
        app: &mut AppState,
        event: Event,
    ) -> Result<Vec<Effect>, Box<Event>> {
        Ok(match event {
            Event::FileOpsRequested {
                id,
                generation,
                started,
            } => self.file_ops_requested(app, &id, generation, started),
            Event::TaskRequested {
                id,
                generation,
                task,
            } => self.task_requested(&id, generation, task),
            Event::TasksCancelled {
                id,
                generation,
                tasks,
            } => self.tasks_cancelled(&id, generation, &tasks),
            Event::DiagnosticsPublished {
                id,
                generation,
                published,
            } => self.diagnostics_published(app, &id, generation, published),
            Event::Provided {
                id,
                generation,
                provided,
            } => self.provided(app, &id, generation, provided),
            Event::EditRequested {
                id,
                generation,
                edit,
            } => self.edit_requested(app, &id, generation, edit),
            Event::WriteRequested {
                id,
                generation,
                ticket,
                request,
            } => self.write_requested(app, &id, generation, ticket, request),
            Event::Failed {
                id,
                generation,
                error,
            } => self.failed(&id, generation, error),
            Event::Log {
                id, level, text, ..
            } => {
                if let Some(package) = self.packages.get_mut(&id) {
                    // What an extension logs is what the person reads in Output.
                    // Levels are the host's: 0 information, 1 warning, 2 error.
                    crate::features::output::extension_log(
                        &id,
                        match level {
                            0 => crate::features::output::Level::Info,
                            1 => crate::features::output::Level::Warn,
                            _ => crate::features::output::Level::Error,
                        },
                        &text,
                    );
                    if package.logs.len() >= LOG_LIMIT {
                        package.logs.remove(0);
                    }
                    package.logs.push((level, text));
                }
                vec![]
            }
            other => return Err(Box::new(other)),
        })
    }

    pub(super) fn loaded(
        &mut self,
        id: &str,
        generation: u64,
        result: Result<(), ExtensionError>,
    ) -> Vec<Effect> {
        let Some(package) = self.packages.get_mut(id) else {
            return vec![];
        };
        if package.lifecycle.generation() != generation {
            return vec![];
        }
        match result {
            Ok(()) => {
                let _ = package.lifecycle.active();
                crate::features::output::extension_log(
                    id,
                    crate::features::output::Level::Info,
                    "activated",
                );
                let (commands, _, _) = package.pending.drain();
                // The guest can read its settings before it handles anything.
                let initial = Effect::Submit(Job::Settings {
                    id: id.to_owned(),
                    generation,
                    values: package.resolved.values.clone(),
                    changed: Vec::new(),
                });
                let runs: Vec<Effect> = commands
                    .into_iter()
                    .filter_map(|pending| {
                        self.waiting_runs.remove(&pending.call).map(|run| {
                            Effect::Submit(Job::Run {
                                id: id.to_owned(),
                                generation,
                                run,
                            })
                        })
                    })
                    .collect();
                let mut effects: Vec<Effect> = std::iter::once(initial).collect();
                effects.push(self.roots_job(id, generation));
                effects.extend(runs);
                for bookmark in self
                    .pending_workspace_restores
                    .remove(id)
                    .unwrap_or_default()
                {
                    effects.extend(self.workspace_restore_job(id, generation, bookmark));
                }
                effects.extend(self.palette_entries_after_start(id, generation));
                effects.extend(self.recent_after_start(id, generation));
                effects.extend(self.links_after_start(id, generation));
                // Provider requests that waited for the start keep the deadline they
                // were given; one that already ran out is answered as too late.
                let ready: Vec<u64> = self
                    .queued
                    .iter()
                    .copied()
                    .filter(|request| {
                        self.provider_calls
                            .get(request)
                            .is_some_and(|call| call.extension == id)
                    })
                    .collect();
                self.queued.retain(|request| !ready.contains(request));
                for request in ready {
                    let call = &self.provider_calls[&request];
                    let mut job = Box::new(call.job.clone());
                    job.timeout_ms = call.deadline.saturating_sub((self.clock)());
                    effects.push(Effect::Submit(Job::Provide {
                        id: id.to_owned(),
                        generation,
                        job,
                    }));
                }
                effects
            }
            Err(error) => {
                package.lifecycle.fail(FailureStage::Activation);
                package.last_error = Some(error.to_string());
                crate::features::output::extension_log(
                    id,
                    crate::features::output::Level::Error,
                    &format!("could not start: {error}"),
                );
                let waiting = package.pending.fail_all();
                for pending in &waiting {
                    self.calls.remove(&pending.call);
                    self.waiting_runs.remove(&pending.call);
                }
                let mut effects = self.clear_sources(id);
                effects.push(Effect::Failed {
                    id: id.to_owned(),
                    title: "Could not start extension",
                    text: error.to_string(),
                });
                effects
            }
        }
    }

    pub(super) fn failed(
        &mut self,
        id: &str,
        generation: u64,
        error: ExtensionError,
    ) -> Vec<Effect> {
        let Some(package) = self.packages.get_mut(id) else {
            return vec![];
        };
        if package.lifecycle.generation() != generation {
            return vec![];
        }
        let stage = match error.kind {
            ErrorKind::DeadlineExceeded | ErrorKind::LimitExceeded => FailureStage::BudgetExceeded,
            _ => FailureStage::Execution,
        };
        package.lifecycle.fail(stage);
        package.last_error = Some(error.to_string());
        crate::features::output::extension_log(
            id,
            crate::features::output::Level::Error,
            &format!("stopped: {error}"),
        );
        self.calls.retain(|_, call| call.extension != id);
        let mut effects = self.clear_sources(id);
        effects.extend(self.cancel_tasks_of(id));
        effects.push(Effect::Failed {
            id: id.to_owned(),
            title: "Extension stopped",
            text: error.to_string(),
        });
        effects
    }
}
