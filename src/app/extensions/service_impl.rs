//! The extension service's operations.

use super::*;

impl ExtensionService {
    pub fn new(cache: PathBuf) -> Self {
        static UI_SESSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let start = std::time::Instant::now();
        let storage_dir = cache.with_file_name("storage");
        Self {
            packages: HashMap::new(),
            workspace_bookmarks: Vec::new(),
            workspace_bookmarks_dirty: false,
            pending_workspace_restores: HashMap::new(),
            retained: Default::default(),
            pending_palette_entries: HashMap::new(),
            pending_recent_entries: HashMap::new(),
            context_keys: HashMap::new(),
            invocations: HashMap::new(),
            next_invocation: 0,
            runnables: HashMap::new(),
            pending_links: HashMap::new(),
            open_links: HashMap::new(),
            next_link: 0,
            workspace_router: Default::default(),
            workspace_roots: Vec::new(),
            workspace_consumers: Default::default(),
            resource_documents: Default::default(),
            resource_configurations: Default::default(),
            workspace_budget: Default::default(),
            calls: HashMap::new(),
            grants: Grants::default(),
            next_call: 0,
            next_token: 0,
            limits: EditLimits::default(),
            guest_limits: Limits::default(),
            clock: Box::new(move || start.elapsed().as_millis() as u64),
            cache,
            waiting_runs: HashMap::new(),
            seen: HashMap::new(),
            document_languages: HashMap::new(),
            language_preferences: Default::default(),
            next_document: 0,
            settings: SettingSources::default(),
            workspace_settings: std::collections::BTreeMap::new(),
            provider_calls: HashMap::new(),
            position_indices: Default::default(),
            provider_seen: HashMap::new(),
            queued: Vec::new(),
            next_request: 0,
            sources: HashMap::new(),
            roots: Vec::new(),
            next_root: 0,
            tasks: HashMap::new(),
            next_task: 0,
            processes: HashMap::new(),
            next_process: 0,
            watches: HashMap::new(),
            next_watch: 0,
            ui_events: HashMap::new(),
            ui_session: UI_SESSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            service_status: HashMap::new(),
            started: Default::default(),
            file_jobs: HashMap::new(),
            next_file_job: 0,
            saves: HashMap::new(),
            save_calls: HashMap::new(),
            next_save: 0,
            storage_dir,
            trust: None,
            language_calls: HashMap::new(),
            resources_revision: 0,
            last_retired_generation: 0,
        }
    }

    pub(crate) fn resources_revision(&self) -> u64 {
        self.resources_revision
    }

    pub fn set_clock(&mut self, clock: impl Fn() -> u64 + Send + 'static) {
        self.clock = Box::new(clock);
    }

    /// Replace the clock (milliseconds); tests drive time by hand.
    pub fn with_clock(mut self, clock: impl Fn() -> u64 + Send + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    pub fn with_guest_limits(mut self, limits: Limits) -> Self {
        self.guest_limits = limits;
        self
    }

    pub fn set_storage_dir(&mut self, dir: PathBuf) {
        self.storage_dir = dir;
    }

    pub fn set_guest_limits(&mut self, limits: Limits) {
        self.guest_limits = limits;
    }

    /// What the extension reports about its service that is about `document`, or about every
    /// document it serves; empty when it reports nothing, or is not running.
    pub fn service_reports(
        &self,
        id: &str,
        document: Option<&loog_workspace_api::ResourceRef>,
    ) -> Vec<(loog_extension_host::ServiceState, Option<&str>)> {
        let Some(package) = self
            .packages
            .get(id)
            .filter(|package| package.lifecycle.state() == State::Active)
        else {
            return Vec::new();
        };
        // COMPAT(native-service-contexts): Base service reports contain literal
        // DocumentRef.path strings. Keep their exact local-path matching while
        // that ABI is supported; ReportServices carries ResourceRef instead.
        // No removal version is scheduled.
        let local = document
            .and_then(|resource| resource.local_path())
            .map(|path| path.to_string_lossy());
        let mut found: Vec<_> = self
            .service_status
            .get(id)
            .into_iter()
            .filter(|(generation, _)| *generation == package.lifecycle.generation())
            .flat_map(|(_, reports)| reports)
            .filter(|report| match (&report.contexts, document) {
                (None, _) => true,
                (Some(contexts), _) => local
                    .as_ref()
                    .is_some_and(|local| contexts.iter().any(|path| path == local)),
            })
            .map(|report| (report.state, report.detail.as_deref()))
            .collect();
        let owner = loog_workspace_api::Owner {
            id: id.into(),
            generation: package.lifecycle.generation(),
        };
        use loog_extension_host::ServiceState as NativeState;
        use loog_workspace_api::session::ServiceState as ResourceState;
        found.extend(
            self.resource_documents
                .reports(&owner, document)
                .into_iter()
                .map(|report| {
                    (
                        match report.state {
                            ResourceState::Stopped => NativeState::Stopped,
                            ResourceState::Starting => NativeState::Starting,
                            ResourceState::Ready => NativeState::Ready,
                            ResourceState::Working => NativeState::Working,
                            ResourceState::Error => NativeState::Error,
                        },
                        report.detail.as_deref(),
                    )
                }),
        );
        found
    }

    /// Commands the user can run, with titles, for menus and keymap checks.
    pub fn commands(&self) -> Vec<(String, String)> {
        let mut commands: Vec<_> = self
            .packages
            .values()
            .flat_map(|p| {
                p.manifest
                    .contributes
                    .commands
                    .iter()
                    .map(|c| (c.id.clone(), c.title.clone()))
            })
            .collect();
        commands.sort();
        commands
    }

    /// Trigger `command` on the active document. The target is captured now
    /// and never re-resolved later. Explicit window commands have no document.
    pub fn run_command(&mut self, app: &AppState, command: &str) -> Vec<Effect> {
        let Some(owner) = self.owner_of(command).map(str::to_owned) else {
            return vec![Effect::Error(format!(
                "unknown extension command {command}"
            ))];
        };
        let package = &self.packages[&owner];
        let window = package.manifest.contributes.commands.iter().any(|decl| {
            decl.id == command
                && decl.context == crate::features::extensions::manifest::CommandContext::Window
        });
        let mut snapshots = HashMap::new();
        let (snapshot, selections) = if window {
            (None, Vec::new())
        } else {
            // COMPAT(document-command-default): Preserve existing document
            // commands and their permission gates. Window commands are explicit;
            // retire this projection only with the legacy snapshot contract.
            // No removal version is scheduled.
            if let Err(error) = self
                .authorize(package, "documents.read")
                .and_then(|_| self.authorize(package, "workspace.edit"))
            {
                return vec![Effect::Error(error.to_string())];
            }
            let Some(file) = app.workspace.active_document() else {
                return vec![Effect::Error(format!(
                    "{command}: there is no active document"
                ))];
            };
            let Some(editor) = app.workspace.active_editor() else {
                return vec![Effect::Error(format!(
                    "{command}: the active tab is not a text file"
                ))];
            };
            let document = &app.workspace.documents[&file];
            self.next_token += 1;
            snapshots.insert(self.next_token, (file, document.stamp(file)));
            let selections = editor
                .selections()
                .into_iter()
                .filter_map(|s| s.anchor.map(|anchor| (s.range(), s.cursor < anchor)))
                .filter_map(|(range, reversed)| range.map(|r| (r, reversed)))
                .collect();
            (
                Some((self.next_token, document.buffer.text_snapshot())),
                selections,
            )
        };

        self.next_call += 1;
        let call = self.next_call;
        let title = self.packages[&owner]
            .manifest
            .contributes
            .commands
            .iter()
            .find(|c| c.id == command)
            .map(|c| c.title.clone())
            .unwrap_or_default();
        let package = self.packages.get_mut(&owner).expect("owner exists");
        let generation = package.lifecycle.generation();
        let now = (self.clock)();
        self.calls.insert(
            call,
            Call {
                extension: owner.clone(),
                generation,
                snapshots,
                budget: CallBudget::new(now, CallBudget::COMMAND_MS, InteractionLimits::default()),
                title,
            },
        );
        let run = Run {
            call,
            command: command.to_owned(),
            snapshot,
            selections,
            selection_precondition: None,
        };
        self.start_command(owner, generation, call, command, run)
    }

    /// Runs a command now when its extension is active, otherwise queues it
    /// behind the activation.
    pub(super) fn start_command(
        &mut self,
        owner: String,
        generation: u64,
        call: u64,
        command: &str,
        run: Run,
    ) -> Vec<Effect> {
        let package = self.packages.get_mut(&owner).expect("owner exists");
        match package.lifecycle.state() {
            State::Active => vec![Effect::Submit(Job::Run {
                id: owner,
                generation,
                run,
            })],
            State::Dormant => {
                // Cold activation: queue the command, then ask for the instance once.
                let queued = package.pending.push_command(PendingCommand {
                    command: command.to_owned(),
                    call,
                });
                self.calls_run_store(call, run);
                if !queued {
                    self.calls.remove(&call);
                    return vec![Effect::Error(format!(
                        "{command}: too many commands waiting for activation"
                    ))];
                }
                let package = self.packages.get_mut(&owner).expect("owner exists");
                let generation = package.lifecycle.generation();
                let _ = package.lifecycle.activating();
                vec![Effect::Submit(load_job(
                    owner,
                    generation,
                    package,
                    &LoadEnv {
                        cache: &self.cache,
                        limits: self.guest_limits,
                        grants: &self.grants,
                        storage_dir: &self.storage_dir,
                    },
                ))]
            }
            State::Activating => {
                let queued = package.pending.push_command(PendingCommand {
                    command: command.to_owned(),
                    call,
                });
                if queued {
                    self.calls_run_store(call, run);
                    vec![]
                } else {
                    self.calls.remove(&call);
                    vec![Effect::Error(format!(
                        "{command}: too many commands waiting for activation"
                    ))]
                }
            }
            other => {
                self.calls.remove(&call);
                vec![Effect::Error(format!(
                    "{command}: the extension is {other:?}; retry it first"
                ))]
            }
        }
    }

    // Commands waiting for activation keep the captured run next to their call.
    pub(super) fn calls_run_store(&mut self, call: u64, run: Run) {
        self.waiting_runs.insert(call, run);
    }

    /// Explicit retry after a failure: a new generation, back to dormant.
    pub fn retry(&mut self, id: &str) -> Result<(), String> {
        let package = self.packages.get_mut(id).ok_or("unknown extension")?;
        package.lifecycle.retry().map_err(|e| e.to_string())?;
        package.last_error = None;
        Ok(())
    }

    /// Turn an extension off: it runs nothing and contributes nothing until
    /// it is enabled again. A failed one is made dormant first so it can stop.
    pub fn disable(&mut self, id: &str) -> Result<Vec<Effect>, String> {
        let package = self.packages.get(id).ok_or("unknown extension")?;
        if package.lifecycle.state() == State::Failed {
            self.retry(id)?;
        }
        self.packages.get_mut(id).expect("known package").disabled = true;
        Ok(self.stop(id))
    }

    /// Turn a disabled extension back on; it starts when it is next needed.
    pub fn enable(&mut self, id: &str) -> Result<(), String> {
        let package = self.packages.get(id).ok_or("unknown extension")?;
        if package.lifecycle.state() == State::Stopped {
            self.retry(id)?;
            self.resources_revision += 1;
        }
        self.packages.get_mut(id).expect("known package").disabled = false;
        Ok(())
    }

    /// Stop an extension and forget it; returns the folder it was loaded from.
    pub fn uninstall(&mut self, id: &str) -> Result<(PathBuf, Vec<Effect>), String> {
        let package = self.packages.get(id).ok_or("unknown extension")?;
        if package.is_bundled() {
            return Err("it ships with Loog; disable it instead".to_owned());
        }
        let effects = self.stop(id);
        let package = self.packages.remove(id).ok_or("unknown extension")?;
        self.last_retired_generation = self
            .last_retired_generation
            .max(package.lifecycle.generation());
        Ok((package.dir, effects))
    }

    /// Stop an extension: the generation advances, so late work is refused.
    pub fn stop(&mut self, id: &str) -> Vec<Effect> {
        let Some(package) = self.packages.get_mut(id) else {
            return vec![];
        };
        if package.lifecycle.stopping().is_ok() {
            let _ = package.lifecycle.stopped();
        }
        self.resources_revision += 1;
        self.service_status.remove(id);
        self.calls.retain(|_, call| call.extension != id);
        let mut effects = self.clear_sources(id);
        effects.extend(self.cancel_tasks_of(id));
        effects.push(Effect::Submit(Job::Stop { id: id.to_owned() }));
        effects
    }

    pub(super) fn edit_requested(
        &mut self,
        app: &mut AppState,
        id: &str,
        generation: u64,
        edit: AcceptedEdit,
    ) -> Vec<Effect> {
        let operation = edit.operation;
        let complete = |outcome: Outcome| {
            Effect::Submit(Job::Complete {
                id: id.to_owned(),
                generation,
                operation,
                outcome,
            })
        };
        let Some(package) = self.packages.get_mut(id) else {
            return vec![];
        };
        // Stop, reload and failure all move the generation: nothing from the old one may act.
        if !package.lifecycle.accepts(generation) {
            return vec![];
        }
        let print = fingerprint(&edit);
        match package.ledger.begin(edit.sequence, print) {
            Ok(Begin::Fresh) => {}
            Ok(Begin::Duplicate(state)) => {
                // Same sequence and input: report the existing outcome, never run it twice.
                let outcome = duplicate_outcome(state);
                return vec![complete(outcome)];
            }
            Err(error) => return vec![complete(Outcome::Failed(error))],
        }
        let _ = package.ledger.validating(edit.sequence);

        let Some(call) = self
            .calls
            .get_mut(&edit.call)
            .filter(|c| c.extension == id && c.generation == generation)
        else {
            let _ = package.ledger.reject(edit.sequence);
            return vec![complete(Outcome::Failed(ExtensionError::new(
                ErrorKind::ExpiredHandle,
                "the command call has ended",
            )))];
        };
        let now = (self.clock)();
        if let Err(error) = call.budget.check(now) {
            let _ = package.ledger.reject(edit.sequence);
            return vec![complete(Outcome::Failed(error))];
        }

        let documents = match edit_documents(call, &edit) {
            Ok(documents) => documents,
            Err(error) => {
                let _ = package.ledger.reject(edit.sequence);
                return vec![complete(Outcome::Failed(error))];
            }
        };
        let transaction = TextTransaction {
            title: call.title.clone(),
            documents,
        };
        let result = workspace_edits::commit(app, &transaction, &self.limits);
        if result.is_ok() {
            app.committed.push(transaction);
        }
        let package = self.packages.get_mut(id).expect("package exists");
        match result {
            Ok(receipt) => {
                let version = receipt.versions.first().map(|(_, v)| *v).unwrap_or(0);
                let _ = package
                    .ledger
                    .commit(edit.sequence, receipt.transaction, version);
                let _ = package.ledger.settle(edit.sequence);
                vec![complete(Outcome::Committed {
                    transaction: receipt.transaction,
                    version,
                })]
            }
            Err(error) => {
                let _ = package.ledger.reject(edit.sequence);
                vec![complete(Outcome::Failed(error))]
            }
        }
    }

    /// Findings an extension pushed for one state of an open file.
    pub(super) fn diagnostics_published(
        &mut self,
        app: &AppState,
        id: &str,
        generation: u64,
        published: loog_extension_host::PublishedDiagnostics,
    ) -> Vec<Effect> {
        let allowed = self.packages.get(id).is_some_and(|package| {
            package.lifecycle.accepts(generation)
                && self.authorize(package, "documents.read").is_ok()
                && package
                    .provider_configurations
                    .get(&published.provider)
                    .is_none_or(|c| c.enabled)
        });
        // A source name must be the extension's own, so it cannot speak as another.
        if !allowed || !published.provider.starts_with(&format!("{id}.")) {
            return Vec::new();
        }
        let Some(file) = app.workspace.file_id_for_path(Path::new(&published.path)) else {
            return Vec::new();
        };
        let document = &app.workspace.documents[&file];
        if document.buffer.version() != published.version {
            // Describes a state that is gone: never shown.
            return Vec::new();
        }
        let text = document.buffer.text_snapshot();
        let reported: Vec<Reported> = published
            .items
            .into_iter()
            .map(|d| Reported {
                start: d.range.start as usize,
                end: d.range.end as usize,
                severity: d.severity,
                message: d.message,
                source: d.source,
                code: d.code,
                documentation_url: d.documentation_url,
            })
            .collect();
        let converted = providers::convert(&text, &reported, &published.provider);
        let stamp = document.stamp(file);
        let source = self.source_for(id, &published.provider);
        vec![Effect::PublishDiagnostics {
            source,
            resource: document.meta.resource.clone(),
            stamp,
            text,
            items: converted.diagnostics,
        }]
    }

    /// End of a command call: its snapshot leases are released.
    pub fn finish_call(&mut self, call: u64) {
        self.calls.remove(&call);
    }

    pub fn active_calls(&self) -> usize {
        self.calls.len()
    }
}
