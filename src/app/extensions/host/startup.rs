//! Starting the host: the UI session, the runners and the event sink.
use super::*;

impl ExtensionHost {
    /// Start the executor. Events are handled on the UI thread through `application`.
    pub(crate) fn start(
        context: AppContext,
        application: ApplicationHandle,
        cache: PathBuf,
        trust: Arc<TrustStore>,
        user_settings: Option<PathBuf>,
    ) -> Result<Self, String> {
        let mut service = ExtensionService::new(cache);
        service.workspace_bookmarks = context.get().explorer.resources.bookmarks.clone();
        let session = service.ui_session;
        let inner = Arc::new(Inner {
            session,
            service: Mutex::new(service),
            executor: OnceLock::new(),
            runner: OnceLock::new(),
            processes: OnceLock::new(),
            watches: OnceLock::new(),
            self_ref: OnceLock::new(),
            trust,
            user_settings,
            context: context.clone(),
            application: application.clone(),
            saves: Mutex::new(std::collections::HashMap::new()),
            resource_callbacks: Mutex::new(BTreeMap::new()),
            resource_observers: Mutex::new(BTreeMap::new()),
            language_sinks: Mutex::new(std::collections::HashMap::new()),
            next_language: std::sync::atomic::AtomicU64::new(1),
            hooked: std::sync::atomic::AtomicBool::new(false),
            resources_seen: std::sync::atomic::AtomicU64::new(0),
            language_sources: OnceLock::new(),
            registry: Mutex::new(registry::State::default()),
        });
        let _ = inner.self_ref.set(Arc::downgrade(&inner));
        Self::begin_ui_session(&context, &application, session);
        inner.service.lock().unwrap().set_trust(inner.trust.clone());
        Self::install_runners(&inner, &context, &application);
        // The subsystem owns these sinks. Weak captures let unloading reclaim
        // the executor, processes and watches even with queued UI callbacks.
        let executor = Executor::spawn(Self::event_sink(&inner, context, application))?;
        let _ = inner.executor.set(executor);
        let host = Self { inner, owner: true };
        host.attach_language_hook();
        Ok(host)
    }

    /// Brings the shared UI state to this session: the widgets start empty and
    /// resource documents of an older session lose their providers.
    fn begin_ui_session(context: &AppContext, application: &ApplicationHandle, session: u64) {
        let ui_context = context.clone();
        application.post(move || {
            ui_context.update(|app| {
                app.extension_widgets.begin_session(session);
                if app.explorer.resources.session < session {
                    app.explorer.resources.session = session;
                    app.explorer.resources.sync(Vec::new());
                    app.explorer.resources.open_generation += 1;
                    app.explorer.resources.pending_open = None;
                    for document in app.workspace.documents.values_mut() {
                        if document.meta.resource.environment().is_some() {
                            document.provider = None;
                        }
                    }
                }
            })
        });
    }

    /// The watch, process and task runners, whose events reach the service on the UI thread.
    fn install_runners(inner: &Arc<Inner>, context: &AppContext, application: &ApplicationHandle) {
        let watch_inner = Arc::downgrade(inner);
        let watch_context = context.clone();
        let watch_application = application.clone();
        let _ = inner.watches.set(watches::Runner::new(move |event| {
            let inner = watch_inner.clone();
            let context = watch_context.clone();
            watch_application.post(move || {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                context.update(|app| {
                    let effects = inner.service.lock().unwrap().handle_watch_event(event);
                    inner.apply(app, effects);
                })
            });
        }));
        let process_inner = Arc::downgrade(inner);
        let process_context = context.clone();
        let process_application = application.clone();
        let _ = inner.processes.set(processes::Runner::new(move |event| {
            let inner = process_inner.clone();
            let context = process_context.clone();
            process_application.post(move || {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                context.update(|app| {
                    let effects = inner.service.lock().unwrap().handle_process_event(event);
                    inner.apply(app, effects);
                })
            });
        }));
        // Output and exits of tasks reach their guest through the UI thread, where
        // the service knows which extension and generation a task belongs to.
        let task_inner = Arc::downgrade(inner);
        let task_context = context.clone();
        let task_application = application.clone();
        let _ = inner.runner.set(tasks::Runner::new(move |event| {
            let inner = task_inner.clone();
            let context = task_context.clone();
            task_application.post(move || {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                context.update(|app| {
                    let effects = inner.service.lock().unwrap().handle_task_event(event);
                    inner.apply(app, effects);
                });
            });
        }));
    }

    /// The executor's event sink: each event is handled on the UI thread by the service.
    fn event_sink(
        inner: &Arc<Inner>,
        context: AppContext,
        application: ApplicationHandle,
    ) -> crate::infrastructure::extensions::Sink {
        let sink_inner = Arc::downgrade(inner);
        Box::new(move |event: Event| {
            let inner = sink_inner.clone();
            let context = context.clone();
            application.post(move || {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                let mut language_changed = matches!(
                    &event,
                    Event::Provided { .. }
                        | Event::ProviderExpired { .. }
                        | Event::ProvidersConfigured { .. }
                        | Event::DiagnosticsPublished { .. }
                        | Event::Failed { .. }
                        | Event::Loaded { .. }
                );
                language_changed |= matches!(&event, Event::WorkspaceSubmissions { submissions, .. }
                    if submissions.iter().any(|item| matches!(item.command, loog_workspace_api::session::Command::ConfigureLanguageProviders { .. })));
                context.update(|app| {
                    let name = crate::app::perf::enabled().then(|| {
                        std::borrow::Cow::Owned(format!(
                            "event.{}",
                            crate::app::perf::variant_of(&event)
                        ))
                    });
                    let mut service = crate::app::perf::stage("event.service-lock", || {
                        inner.service.lock().unwrap()
                    });
                    let effects = match name {
                        Some(name) => crate::app::perf::stage_named(name, || {
                            service.handle_event(app, event)
                        }),
                        None => service.handle_event(app, event),
                    };
                    drop(service);
                    // Results may arrive through any guest interface. Observe
                    // the effects rather than assuming the base provider event
                    // is the only delivery route that can complete a UI request.
                    language_changed |= effects.iter().any(|effect| {
                        matches!(
                            effect,
                            Effect::LanguageAnswer { .. }
                                | Effect::LanguageFailure { .. }
                                | Effect::PublishDiagnostics { .. }
                                | Effect::PublishHighlights { .. }
                                | Effect::ClearLocalDiagnostics { .. }
                                | Effect::ClearResourceDiagnostics { .. }
                        )
                    });
                    inner.apply(app, effects);
                });
                if language_changed {
                    crate::app::language_ui::tick(&context);
                }
            });
        })
    }

    /// Let the language service ask extension providers too. Retried on every
    /// update until the language service exists.
    pub(super) fn attach_language_hook(&self) {
        if self.inner.hooked.load(Ordering::Relaxed) {
            return;
        }
        if let Some(services) = self
            .inner
            .context
            .services()
            .and_then(|runtime| runtime.language_services())
        {
            services.set_external(Arc::new(LanguageHook {
                inner: Arc::downgrade(&self.inner),
            }));
            self.inner.hooked.store(true, Ordering::Relaxed);
        }
    }
}
