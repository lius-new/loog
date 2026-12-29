//! The component runtime and instance round driver.

use super::*;

/// Shared engine plus the thread that advances its epoch.
pub struct Runtime {
    pub(super) engine: Engine,
    pub(super) aot_engine: Option<Engine>,
    pub(super) aot_keys: Vec<(String, String)>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) ticker: Option<JoinHandle<()>>,
}

/// Loog interfaces a component may import. An import of another version of a
/// Loog interface is a structural mismatch and is refused before instantiation
/// (design §7.4); only toolchain WASI imports are stubbed.
pub const KNOWN_IMPORTS: &[&str] = &[
    "loog:extension/types@0.1.0",
    "loog:extension/host@0.1.0",
    "loog:ui/tree@0.1.0",
    "loog:ui/cursor@0.1.0",
    "loog:ui/style@0.1.0",
    "loog:ui/controls@0.1.0",
    "loog:ui/components@0.1.0",
    "loog:ui/rows@0.1.0",
    "loog:ui/scroll@0.1.0",
    "loog:ui/canvas@0.1.0",
    "loog:ui/motion@0.1.0",
    "loog:ui/shared@0.1.0",
    "loog:service/status@0.1.0",
    "loog:service/findings@0.1.0",
    "loog:context/keys@0.1.0",
    "loog:workspace/session@0.1.0",
    "loog:workspace/tools@0.1.0",
    "loog:palette/picker@0.1.0",
    "loog:palette/retained@0.1.0",
    "loog:deeplink/links@0.1.0",
    "loog:notify/notifications@0.1.0",
    "loog:recent/entries@0.1.0",
    "loog:editor/selection@0.1.0",
    "loog:editor/write@0.1.0",
    "loog:input/hooks@0.1.0",
    "loog:commands/registry@0.1.0",
    "loog:tasks/runnables@0.1.0",
];

/// Length of one epoch tick.
pub const TICK: Duration = Duration::from_millis(10);

impl Runtime {
    pub fn new() -> Result<Self, ExtensionError> {
        let mut config = Config::new();
        config.epoch_interruption(true);
        let engine = Engine::new(&config).map_err(|error| failed(&error))?;
        let aot_engine = (aot::target() != "unsupported")
            .then(|| aot::portable_engine(aot::target()))
            .transpose()?;
        let stop = Arc::new(AtomicBool::new(false));
        let ticker = {
            let (engine, portable, stop) = (engine.clone(), aot_engine.clone(), stop.clone());
            std::thread::Builder::new()
                .name("loog-extension-epoch".into())
                .spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(TICK);
                        engine.increment_epoch();
                        if let Some(engine) = &portable {
                            engine.increment_epoch();
                        }
                    }
                })
                .map_err(|error| {
                    ExtensionError::new(ErrorKind::ExtensionFailed, error.to_string())
                })?
        };
        Ok(Self {
            engine,
            aot_engine,
            aot_keys: aot::OFFICIAL_KEYS
                .iter()
                .map(|(id, key)| (id.to_string(), key.to_string()))
                .collect(),
            stop,
            ticker: Some(ticker),
        })
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Compile a component (binary or WAT text) and check it against the world.
    pub fn compile(&self, bytes: &[u8]) -> Result<Component, ExtensionError> {
        Component::new(&self.engine, bytes).map_err(|error| failed(&error))
    }

    /// Compile through an on-disk cache of precompiled code.
    ///
    /// Large components (a JavaScript engine is ~12 MiB) take seconds to
    /// compile cold, so the compiled form is kept next to the package and only
    /// deserialized afterwards. The file name covers the component bytes and
    /// the engine's compatibility hash, so a different Wasmtime or engine
    /// configuration never loads stale code. Returns whether the cache hit.
    pub fn compile_cached(
        &self,
        bytes: &[u8],
        directory: &std::path::Path,
    ) -> Result<(Component, bool), ExtensionError> {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        self.engine
            .precompile_compatibility_hash()
            .hash(&mut hasher);
        let file = directory.join(format!("{:016x}.cwasm", hasher.finish()));
        if file.is_file() {
            // SAFETY: the file was produced by `precompile_component` of an
            // engine with the same compatibility hash (part of the name) and
            // lives in a directory only the user can write to.
            if let Ok(component) = unsafe { Component::deserialize_file(&self.engine, &file) } {
                return Ok((component, true));
            }
            let _ = std::fs::remove_file(&file);
        }
        let compiled = self
            .engine
            .precompile_component(bytes)
            .map_err(|error| failed(&error))?;
        std::fs::create_dir_all(directory)
            .and_then(|_| {
                // Unique per writer, so concurrent activations never share a temp file.
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let partial = file.with_extension(format!(
                    "{}-{}.partial",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::write(&partial, &compiled)?;
                match std::fs::rename(&partial, &file) {
                    Ok(()) => Ok(()),
                    // Another activation finished first (Windows cannot replace a mapped file).
                    Err(_) if file.is_file() => std::fs::remove_file(&partial),
                    Err(error) => Err(error),
                }
            })
            .map_err(|error| ExtensionError::new(ErrorKind::ExtensionFailed, error.to_string()))?;
        // SAFETY: as above, just written by this process.
        let component = unsafe { Component::deserialize(&self.engine, &compiled) }
            .map_err(|error| failed(&error))?;
        Ok((component, false))
    }

    pub fn instantiate(
        &self,
        component: &Component,
        limits: Limits,
    ) -> Result<Instance, ExtensionError> {
        let engine = component.engine();
        if !Engine::same(engine, &self.engine)
            && !self
                .aot_engine
                .as_ref()
                .is_some_and(|owned| Engine::same(engine, owned))
        {
            return Err(ExtensionError::new(
                ErrorKind::UnsupportedApi,
                "component does not belong to a runtime-managed epoch engine",
            ));
        }
        // Inspect the real imports (design §9): anything that is neither the Loog
        // contract nor a WASI interface is an unsupported API, rejected before
        // instantiation. Toolchain-required WASI imports are linked as denied
        // stubs that trap if they are ever called.
        for (name, _) in component.component_type().imports(engine) {
            let known = KNOWN_IMPORTS.contains(&name);
            if !known && !name.starts_with("wasi:") {
                return Err(ExtensionError::new(
                    ErrorKind::UnsupportedApi,
                    format!(
                        "unsupported import `{name}`; this host provides {}",
                        KNOWN_IMPORTS.join(", ")
                    ),
                ));
            }
        }
        let mut linker = Linker::<HostState>::new(engine);
        // COMPAT(base-extension-world): Register the supported interfaces; existing components
        // may import only the base host, tree or motion. New components use the
        // independent workspace/session interface for capability routing.
        // Remove this optional-import compatibility only when those older worlds retire;
        // no removal version has been scheduled.
        bindings::ExtensionWorkspace::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)
            .map_err(|error| failed(&error))?;
        linker
            .define_unknown_imports_as_traps(component)
            .map_err(|error| failed(&error))?;
        let mut store = Store::new(engine, HostState::new(&limits));
        store.limiter(|state| &mut state.limits);
        store.set_epoch_deadline(limits.round_ticks);
        let bindings = bindings::ExtensionWorkspace::instantiate(&mut store, component, &linker)
            .map_err(|error| failed(&error))?;
        Ok(Instance {
            store,
            bindings,
            limits,
        })
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(ticker) = self.ticker.take() {
            let _ = ticker.join();
        }
    }
}

pub(super) fn failed(error: &wasmtime::Error) -> ExtensionError {
    ExtensionError::new(ErrorKind::ExtensionFailed, format!("{error:#}"))
}

/// Map a trap from a round to the error category the application reports.
pub(super) fn classify(error: wasmtime::Error) -> ExtensionError {
    match error.downcast_ref::<Trap>() {
        Some(Trap::Interrupt) => ExtensionError::new(
            ErrorKind::DeadlineExceeded,
            "the round used its whole time slice",
        ),
        Some(Trap::OutOfFuel) => {
            ExtensionError::new(ErrorKind::DeadlineExceeded, "the round ran out of fuel")
        }
        _ => {
            let text = format!("{error:#}");
            let kind = if text.contains("forcing a memory growth failure")
                || text.contains("exceeds memory limits")
            {
                ErrorKind::LimitExceeded
            } else {
                ErrorKind::ExtensionFailed
            };
            ExtensionError::new(kind, text)
        }
    }
}

/// Outcome of a round.
pub type RoundResult = Result<RoundStatus, ExtensionError>;

pub struct Instance {
    pub(super) store: Store<HostState>,
    pub(super) bindings: bindings::ExtensionWorkspace,
    pub(super) limits: Limits,
}

impl Instance {
    pub fn take_workspace_submissions(&mut self) -> Vec<workspace::Submitted> {
        self.store.data_mut().workspace.take()
    }
    pub fn deliver_workspace(&mut self, event: &workspace::Event) -> Result<(), String> {
        self.store.data_mut().workspace.deliver(event)
    }
    pub fn has_workspace_events(&self) -> bool {
        self.store.data().workspace.has_events()
    }
    /// What the extension asked the palette to show, in order.
    pub fn take_palette_commands(&mut self) -> Vec<PaletteCommand> {
        self.store.data_mut().palette.take()
    }
    /// Queue what the user did in the palette for the extension's next round.
    pub fn deliver_palette(&mut self, event: PaletteEvent) -> Result<(), String> {
        self.store.data_mut().palette.deliver(event)
    }
    pub fn has_palette_events(&self) -> bool {
        self.store.data().palette.has_events()
    }
    /// Give the extension the way to turn a route and parameters into a link to itself.
    pub fn set_link_formatter(&mut self, formatter: LinkFormatter) {
        self.store.data_mut().links.set_formatter(formatter);
    }
    /// Queue a link the user confirmed for the extension's next round.
    pub fn deliver_link(
        &mut self,
        id: u64,
        route: String,
        params: Vec<(String, String)>,
    ) -> Result<(), String> {
        self.store.data_mut().links.deliver(id, route, params)
    }
    pub fn has_link_events(&self) -> bool {
        self.store.data().links.has_events()
    }
    /// How the links the extension has answered ended.
    pub fn take_link_completions(&mut self) -> Vec<LinkCompletion> {
        self.store.data_mut().links.take_completions()
    }
    /// What the extension asked to show or withdraw, in order.
    pub fn take_notification_requests(&mut self) -> Vec<NotificationRequest> {
        self.store.data_mut().notifications.take_requests()
    }
    /// The person ran an action of the notification under `key`.
    pub fn deliver_notification_action(
        &mut self,
        key: String,
        action: String,
    ) -> Result<(), String> {
        self.store
            .data_mut()
            .notifications
            .deliver_action(key, action)
    }
    /// The person dismissed the notification under `key`.
    pub fn deliver_notification_dismissed(&mut self, key: String) -> Result<(), String> {
        self.store.data_mut().notifications.deliver_dismissed(key)
    }
    pub fn has_notification_events(&self) -> bool {
        self.store.data().notifications.has_events()
    }
    /// What the extension asked to add to or remove from the recent list, in order.
    pub fn take_recent_requests(&mut self) -> Vec<RecentRequest> {
        self.store.data_mut().recents.take_requests()
    }
    /// The person chose the recent entry under `key`.
    pub fn deliver_recent_activated(&mut self, key: String) -> Result<(), String> {
        self.store.data_mut().recents.deliver_activated(key)
    }
    /// The person removed the recent entry under `key`.
    pub fn deliver_recent_removed(&mut self, key: String) -> Result<(), String> {
        self.store.data_mut().recents.deliver_removed(key)
    }
    pub fn has_recent_events(&self) -> bool {
        self.store.data().recents.has_events()
    }
    /// Remove due timers before dispatch so callbacks may schedule replacements.
    pub fn poll_timers(&mut self) -> (Vec<Inbound>, Option<Duration>) {
        let now = std::time::Instant::now();
        let state = self.store.data_mut();
        let due: Vec<_> = state
            .timers
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(id, _)| *id)
            .collect();
        for id in &due {
            state.timers.remove(id);
        }
        let wait = state
            .timers
            .values()
            .map(|deadline| deadline.saturating_duration_since(now))
            .min();
        (due.into_iter().map(Inbound::TimerElapsed).collect(), wait)
    }
    /// Deliver `batch` and advance the guest by one bounded round.
    ///
    /// A trap fails the instance; the caller must discard it (no automatic
    /// resume), keeping committed operations as the real receipts.
    pub fn dispatch(&mut self, batch: &[Inbound]) -> RoundResult {
        self.store.data_mut().ui.begin_round();
        self.store.set_epoch_deadline(self.limits.round_ticks);
        let result = self
            .bindings
            .loog_extension_guest()
            .call_dispatch(&mut self.store, batch);
        match result {
            Ok(Ok(status)) => Ok(status),
            Ok(Err(error)) => Err(ExtensionError::new(
                ErrorKind::ExtensionFailed,
                error.message,
            )),
            Err(trap) => Err(classify(trap)),
        }
    }

    pub fn state(&self) -> &HostState {
        self.store.data()
    }

    pub fn state_mut(&mut self) -> &mut HostState {
        self.store.data_mut()
    }

    /// Provide snapshot text readable through `read-range`.
    pub fn put_snapshot(&mut self, token: u64, text: impl Into<Arc<String>>) {
        self.store.data_mut().snapshots.insert(token, text.into());
    }
    pub fn end_provider(&mut self, request: u64, token: u64) {
        self.store.data_mut().save_requests.remove(&request);
        self.store.data_mut().snapshots.remove(&token);
    }
    pub fn saved_snapshot(
        &mut self,
        reference: DocumentRef,
        text: Arc<String>,
    ) -> Result<DocumentSnapshot, HostError> {
        let state = self.store.data_mut();
        let documents = state.documents.as_mut().ok_or_else(|| {
            host_error(
                ErrorKind::PermissionDenied,
                "document reading is not granted",
            )
        })?;
        let (snapshot, text) = documents.capture_text(reference, text)?;
        state.snapshots.insert(snapshot.snapshot, text);
        Ok(snapshot)
    }
    /// Installed only for instances authorized to read documents. `None` text
    /// keeps metadata while enforcing the host's large-document policy.
    pub fn put_documents(&mut self, changed: Vec<DocumentView>, closed: &[u64]) {
        let documents = self
            .store
            .data_mut()
            .documents
            .get_or_insert_with(Default::default);
        documents.update(changed, closed);
    }

    /// A save-participant request is about to be delivered: restrict side effects.
    pub fn begin_save(&mut self, request: u64) {
        self.store.data_mut().save_requests.insert(request);
    }

    /// The chain ended without an answer (timeout, failure): lift the restriction.
    pub fn end_save(&mut self, request: u64) {
        self.store.data_mut().save_requests.remove(&request);
    }

    /// Replace the resolved setting values the guest can read.
    pub fn put_settings(&mut self, values: BTreeMap<String, String>) {
        self.store.data_mut().settings = values;
    }

    /// The folders the guest can name.
    pub fn put_roots(&mut self, roots: Vec<RootRef>) {
        self.store.data_mut().roots = roots;
    }

    /// The folders with their paths and stable storage keys, and the key of
    /// the whole set of folders. Cached storage of folders that went away is dropped.
    pub fn put_root_details(
        &mut self,
        roots: Vec<(RootRef, std::path::PathBuf, String)>,
        workspace_key: String,
    ) {
        let state = self.store.data_mut();
        state.root_paths = roots
            .iter()
            .map(|(r, path, _)| (r.id, path.clone()))
            .collect();
        state.root_keys = roots
            .iter()
            .map(|(r, _, key)| (r.id, key.clone()))
            .collect();
        state.roots = roots.into_iter().map(|(r, ..)| r).collect();
        state.workspace_key = workspace_key;
    }

    /// Give the guest persistent storage (a granted capability).
    pub fn set_storage(&mut self, port: Box<dyn StoragePort>) {
        self.store.data_mut().storage = Some(port);
    }

    /// Give the guest bounded network access (a granted capability).
    pub fn set_http(&mut self, port: Box<dyn HttpPort>) {
        self.store.data_mut().http = Some(port);
    }

    /// Give the guest bounded file access (a granted capability).
    pub fn set_files(&mut self, port: Box<dyn FilePort>) {
        self.store.data_mut().files = Some(port);
    }

    pub fn take_started_file_ops(&mut self) -> Vec<StartedFileOps> {
        std::mem::take(&mut self.store.data_mut().started_file_ops)
    }

    pub fn take_started_tasks(&mut self) -> Vec<StartedTask> {
        std::mem::take(&mut self.store.data_mut().started_tasks)
    }

    pub fn take_process_controls(&mut self) -> Vec<ProcessControl> {
        self.store.data_mut().processes.take()
    }
    pub fn take_watch_controls(&mut self) -> Vec<WatchControl> {
        self.store.data_mut().watches.take()
    }
    pub fn take_ui_snapshot(&mut self) -> Option<Vec<UiNode>> {
        self.store.data_mut().ui.take()
    }
    pub fn ui_dirty(&self) -> bool {
        self.store.data().ui.dirty()
    }
    /// What the extension reports about its service, once after a change.
    pub fn take_service_reports(&mut self) -> Option<Vec<ServiceReport>> {
        self.store.data_mut().service.take()
    }
    pub fn service_dirty(&self) -> bool {
        self.store.data().service.dirty()
    }
    /// The rows `first..last` of the list `node` are now visible.
    pub fn deliver_rows_range(&mut self, node: u64, first: u32, last: u32) {
        self.store.data_mut().row_events.range(node, first, last);
    }
    /// The person selected a row of the list `node`.
    pub fn deliver_rows_selected(&mut self, node: u64, index: u32) {
        self.store.data_mut().row_events.selected(node, index);
    }
    /// The person activated a row of the list `node`.
    pub fn deliver_rows_activated(&mut self, node: u64, index: u32) {
        self.store.data_mut().row_events.activated(node, index);
    }
    /// The pointer did something over the canvas `node`, at a position in surface pixels.
    pub fn deliver_canvas_pointer(
        &mut self,
        node: u64,
        x: f32,
        y: f32,
        phase: CanvasPhase,
        button: Option<CanvasButton>,
    ) {
        self.store.data_mut().canvas_events.pointer(
            crate::bindings::loog::ui::canvas::PointerEvent {
                node,
                x,
                y,
                phase,
                button,
            },
        );
    }
    /// The wheel turned over the canvas `node`, by `x` and `y` pixels.
    pub fn deliver_canvas_wheel(&mut self, node: u64, x: f32, y: f32) {
        self.store
            .data_mut()
            .canvas_events
            .wheel(crate::bindings::loog::ui::canvas::WheelEvent { node, x, y });
    }
    /// The focused text document and its selections `(start, end, reversed)` as they are now.
    pub fn deliver_selection(&mut self, document: Option<u64>, carets: Vec<(u64, u64, bool)>) {
        self.store.data_mut().selections.observe(document, carets);
    }
    pub fn has_selection_events(&self) -> bool {
        self.store.data().selections.has_events()
    }
    /// A key rule named one of the extension's hooks.
    pub fn deliver_hook(&mut self, hook: String, keys: String) {
        self.store.data_mut().hook_events.push(hook, keys);
    }
    pub fn has_hook_events(&self) -> bool {
        self.store.data().hook_events.has_events()
    }
    /// Writes to the focused document asked for since the last call, each with its ticket.
    pub fn take_writes(&mut self) -> Vec<(u64, WriteRequest)> {
        self.store.data_mut().writes.take_requests()
    }
    /// The application made the change of `ticket`, or refused it.
    pub fn deliver_write(&mut self, ticket: u64, status: WriteStatus) {
        self.store.data_mut().writes.answer(ticket, status);
    }
    pub fn has_write_events(&self) -> bool {
        self.store.data().writes.has_events()
    }
    /// What the extension asked of other extensions this round.
    pub fn take_command_requests(&mut self) -> Vec<CommandRequest> {
        self.store.data_mut().commands.take_requests()
    }
    /// The application answers, forwards or withdraws a call.
    pub fn deliver_command(&mut self, delivery: CommandDelivery) {
        self.store.data_mut().commands.deliver(delivery);
    }
    pub fn has_command_events(&self) -> bool {
        self.store.data().commands.has_events()
    }
    /// Sets of runnable items the extension published or withdrew since the last call.
    pub fn take_runnable_changes(&mut self) -> Vec<RunnableChange> {
        self.store.data_mut().runnables.take_changes()
    }
    /// The person chose a runnable item.
    pub fn deliver_runnable_choice(&mut self, set: String, id: String) {
        self.store.data_mut().runnables.choose(set, id);
    }
    pub fn has_runnable_events(&self) -> bool {
        self.store.data().runnables.has_events()
    }
    pub fn has_canvas_events(&self) -> bool {
        self.store.data().canvas_events.has_events()
    }
    /// The person did `action` with the component of `node`.
    pub fn deliver_component(&mut self, node: u64, action: String, value: String) {
        self.store
            .data_mut()
            .component_events
            .push(crate::ComponentEvent { node, action, value });
    }
    pub fn has_component_events(&self) -> bool {
        self.store.data().component_events.has_events()
    }
    pub fn has_rows_events(&self) -> bool {
        self.store.data().row_events.has_events()
    }
    /// The context keys the extension has set, by the name it chose (the application
    /// qualifies them with the extension id), once after a change.
    pub fn take_context_keys(&mut self) -> Option<Vec<(String, crate::when::Value)>> {
        self.store.data_mut().context.take()
    }
    pub fn context_dirty(&self) -> bool {
        self.store.data().context.dirty()
    }
    /// What the extension found in files that are not open, since the last call.
    pub fn take_findings(&mut self) -> Option<FindingChanges> {
        self.store.data_mut().findings.take()
    }
    pub fn watch_ended(&mut self, watch: u64) {
        self.store.data_mut().watches.ended(watch);
    }
    pub fn process_ended(&mut self, process: u64) {
        self.store.data_mut().processes.ended(process);
    }
    pub fn process_writable(&mut self, process: u64, bytes: usize) {
        self.store.data_mut().processes.writable(process, bytes);
    }

    pub fn take_cancelled_tasks(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.store.data_mut().cancelled_tasks)
    }

    pub fn take_published(&mut self) -> Vec<PublishedDiagnostics> {
        std::mem::take(&mut self.store.data_mut().published)
    }

    /// A task ended: its slot is free again.
    pub fn task_ended(&mut self) {
        let state = self.store.data_mut();
        state.live_tasks = state.live_tasks.saturating_sub(1);
    }

    /// Provider answers since the last call, in the order given.
    pub fn take_provided(&mut self) -> Vec<Provided> {
        self.store.data_mut().provided_bytes = 0;
        std::mem::take(&mut self.store.data_mut().provided)
    }
    pub fn take_provider_configurations(&mut self) -> Vec<ProviderConfiguration> {
        std::mem::take(&mut self.store.data_mut().provider_configurations)
            .into_values()
            .collect()
    }
    pub fn take_workspace_operations(&mut self) -> Vec<(u64, WorkspaceOperation)> {
        self.store.data_mut().workspace_operation_bytes = 0;
        std::mem::take(&mut self.store.data_mut().workspace_operations)
    }

    /// Edits accepted since the last call, in acceptance order.
    pub fn take_accepted(&mut self) -> Vec<AcceptedEdit> {
        std::mem::take(&mut self.store.data_mut().accepted)
    }

    /// The application settled `operation`; its pending slot is free again.
    pub fn operation_settled(&mut self) {
        let state = self.store.data_mut();
        state.outstanding = state.outstanding.saturating_sub(1);
    }

    pub fn take_logs(&mut self) -> Vec<(u8, String)> {
        std::mem::take(&mut self.store.data_mut().logs)
    }
}
