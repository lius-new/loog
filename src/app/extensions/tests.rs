//! End-to-end tests: real Rust component, real executor thread, real
//! workspace edit service. Events are pumped by hand on the test thread, which
//! plays the role of the UI thread.
use super::*;
use crate::infrastructure::extensions::tasks;
use crate::infrastructure::extensions::{Event, Executor};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
#[path = "../../../tests/fixtures/language_migration_metrics.rs"]
mod migration_metrics;
fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// Build the guest once and return the component bytes.
pub(crate) fn component() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let root = repo();
        let target = root.join("target/extension-guest");
        let status = std::process::Command::new("cargo")
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-unknown-unknown",
                "--target-dir",
            ])
            .arg(&target)
            .current_dir(root.join("tests/extensions/rust-guest"))
            .status()
            .expect("cargo is available");
        assert!(status.success(), "the Rust guest failed to build");
        let module =
            std::fs::read(target.join("wasm32-unknown-unknown/release/loog_rust_guest.wasm"))
                .unwrap();
        wit_component::ComponentEncoder::default()
            .module(&module)
            .unwrap()
            .validate(true)
            .encode()
            .unwrap()
    })
}

/// UI correctness tests start after cold fixture compilation; startup cost is
/// covered separately by the migration benchmarks. Share the warm cache once.
pub(crate) fn precompiled_cache() -> &'static PathBuf {
    static CACHE: OnceLock<PathBuf> = OnceLock::new();
    CACHE.get_or_init(|| {
        let cache = repo().join("target/test-native-rust-guest-cache");
        loog_extension_host::Runtime::new()
            .unwrap()
            .compile_cached(component(), &cache)
            .unwrap();
        cache
    })
}

const MANIFEST: &str = r#"{
    "schema": 1,
    "id": "example.tools",
    "version": "0.1.0",
    "api": "loog:extension@0.1.0",
    "component": "extension.wasm",
    "activation": [
        { "kind": "command", "id": "example.tools.uppercase" },
        { "kind": "command", "id": "example.tools.trap" },
        { "kind": "command", "id": "example.tools.spin" }
    ],
    "capabilities": ["documents.read", "workspace.edit"],
    "contributes": { "commands": [
        { "id": "example.tools.uppercase", "title": "Uppercase Selection" },
        { "id": "example.tools.trap", "title": "Trap" },
        { "id": "example.tools.spin", "title": "Spin" }
    ] }
}"#;

fn package_dir(name: &str) -> PathBuf {
    package_dir_with(name, MANIFEST)
}

pub(crate) fn package_dir_with(name: &str, manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("loog-ext-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"), manifest).unwrap();
    std::fs::write(dir.join("extension.wasm"), component()).unwrap();
    dir
}

/// A completion answer: its source and, if it came in time, the items and the incomplete flag.
type OfferedList = (u64, Option<(Vec<serde_json::Value>, bool)>);

struct Fixture {
    event_timeout: Duration,
    wake: Receiver<()>,
    trace: std::collections::VecDeque<String>,
    runner: tasks::Runner,
    task_events: Receiver<tasks::TaskEvent>,
    processes: crate::infrastructure::extensions::processes::Runner,
    process_events: Receiver<crate::infrastructure::extensions::processes::ProcessEvent>,
    watches: crate::infrastructure::extensions::watches::Runner,
    watch_events: Receiver<crate::infrastructure::extensions::watches::WatchEvent>,
    service: ExtensionService,
    executor: Executor,
    events: Receiver<Event>,
    app: AppState,
    path: PathBuf,
    published: Vec<(
        u64,
        Vec<crate::features::language_service::diagnostics::Diagnostic>,
    )>,
    cleared: Vec<u64>,
    /// What services found in files that are not open, and the sources withdrawn.
    findings: Vec<(u64, PathBuf, Vec<crate::features::problems::Finding>)>,
    findings_cleared: Vec<u64>,
    offered: Vec<OfferedList>,
    ready: Vec<(u64, bool, Option<String>)>,
    changed: Vec<String>,
    submitted: Vec<Job>,
    resolved: Vec<(u64, serde_json::Value)>,
    /// Answers to language requests, by the token they were asked under.
    language: Vec<(u64, Option<super::LanguageAnswer>)>,
}

fn fixture(name: &str, text: &str, select: std::ops::Range<usize>) -> Fixture {
    fixture_with(name, text, select, MANIFEST)
}

fn fixture_with(name: &str, text: &str, select: std::ops::Range<usize>, manifest: &str) -> Fixture {
    // These fixtures retain the real five-second command budget.
    // Cold compilation under parallel load is measured by
    // separate startup tests, not charged to the correctness fixture's command.
    fixture_package(
        name,
        text,
        select,
        &package_dir_with(name, manifest),
        Some(precompiled_cache().clone()),
    )
}

fn fixture_package(
    name: &str,
    text: &str,
    select: std::ops::Range<usize>,
    package: &Path,
    cache: Option<PathBuf>,
) -> Fixture {
    // A full test run starts many fixtures at once, and each compiles the same
    // component into one shared cache, so the first event can take far longer than
    // when this test runs alone (about two seconds). A failure here is a hang, not
    // slowness, so the bound only has to be well beyond a loaded machine.
    let event_timeout = Duration::from_secs(if cache.is_some() { 600 } else { 300 });
    let (wake_sender, wake) = channel();
    let executor_wake = wake_sender.clone();
    let (sender, events) = channel();
    let sender = Mutex::new(sender);
    let executor = Executor::spawn(Box::new(move |event| {
        let _ = sender.lock().unwrap().send(event);
        let _ = executor_wake.send(());
    }))
    .unwrap();
    let mut service = ExtensionService::new(cache.unwrap_or_else(|| {
        std::env::temp_dir().join(format!("loog-ext-cache-{}", std::process::id()))
    }));
    // Correctness tests run many real guests in parallel. Epoch deadlines count
    // time descheduled by the OS and synchronous host I/O too, so the production
    // 200 ms round limit can fail an otherwise trivial storage operation on CI.
    // Keep rounds bounded, but leave headroom for a loaded runner. Deadline tests
    // explicitly restore a short round limit before activating their guest.
    service.set_guest_limits(Limits {
        round_ticks: 3_000, // 30 seconds at the host's 10 ms epoch interval.
        ..Limits::default()
    });
    let id = service.load_package(package).unwrap();
    service.grant_declared(&id);
    let mut app = AppState::new();
    app.extension_widgets.begin_session(service.ui_session);
    let path = std::env::temp_dir().join(format!("loog-ext-doc-{}-{name}.txt", std::process::id()));
    app.workspace.open_path(path.clone(), text.into());
    {
        let mut editor = app.workspace.active_editor_mut().unwrap();
        editor.set_selection(loog_editor_core::text::Selection {
            anchor: Some(select.start),
            cursor: select.end,
            ..loog_editor_core::text::Selection::caret(select.end)
        });
    }
    let (task_sender, task_events) = channel();
    let task_sender = Mutex::new(task_sender);
    let task_wake = wake_sender.clone();
    let runner = tasks::Runner::new(move |event| {
        let _ = task_sender.lock().unwrap().send(event);
        let _ = task_wake.send(());
    });
    let (process_sender, process_events) = channel();
    let process_wake = wake_sender.clone();
    let processes = crate::infrastructure::extensions::processes::Runner::new(move |event| {
        let _ = process_sender.send(event);
        let _ = process_wake.send(());
    });
    let (watch_sender, watch_events) = channel();
    let watches = crate::infrastructure::extensions::watches::Runner::new(move |event| {
        let _ = watch_sender.send(event);
        let _ = wake_sender.send(());
    });
    Fixture {
        event_timeout,
        wake,
        trace: Default::default(),
        watches,
        watch_events,
        processes,
        process_events,
        runner,
        task_events,
        service,
        executor,
        events,
        app,
        path,
        published: Vec::new(),
        cleared: Vec::new(),
        findings: Vec::new(),
        findings_cleared: Vec::new(),
        offered: Vec::new(),
        ready: Vec::new(),
        changed: Vec::new(),
        submitted: Vec::new(),
        resolved: Vec::new(),
        language: Vec::new(),
    }
}

impl Fixture {
    /// The next executor event; task output and exits are handled on the way,
    /// as the UI thread would.
    fn recv(&mut self) -> Event {
        let limit = std::time::Instant::now() + self.event_timeout;
        loop {
            while let Ok(event) = self.watch_events.try_recv() {
                let effects = self.service.handle_watch_event(event);
                self.apply(effects);
            }
            while let Ok(event) = self.process_events.try_recv() {
                if std::env::var_os("LOOG_MIGRATION_TRACE").is_some() {
                    if let crate::infrastructure::extensions::processes::ProcessEvent::Output {
                        bytes,
                        ..
                    } = &event
                        && let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes)
                    {
                        self.trace.push_back(format!("in: {value}"));
                    }
                    while self.trace.len() > 12 {
                        self.trace.pop_front();
                    }
                }
                let effects = self.service.handle_process_event(event);
                self.apply(effects);
            }
            while let Ok(event) = self.task_events.try_recv() {
                let effects = self.service.handle_task_event(event);
                self.apply(effects);
            }
            if let Ok(event) = self.events.try_recv() {
                return event;
            }
            assert!(
                std::time::Instant::now() < limit,
                "the executor produced no event; the packages are {:?}",
                self.service
                    .packages()
                    .map(|package| (
                        package.manifest.id.clone(),
                        package.lifecycle.state(),
                        package.last_error.clone(),
                        package.logs.clone(),
                    ))
                    .collect::<Vec<_>>()
            );
            let _ = self
                .wake
                .recv_timeout(limit.saturating_duration_since(std::time::Instant::now()));
        }
    }

    fn text(&self) -> String {
        let id = self.app.workspace.file_id_for_path(&self.path).unwrap();
        self.app.workspace.documents[&id].buffer.text().to_owned()
    }

    /// Apply effects the way the host does; returns user-facing messages.
    fn apply(&mut self, effects: Vec<Effect>) -> Vec<String> {
        let mut messages = Vec::new();
        for effect in effects {
            match effect {
                Effect::ResourceBookmarks(bookmarks) => {
                    self.app.explorer.resources.bookmarks = bookmarks
                }
                Effect::ResourceRoots(roots) => self.app.explorer.resources.sync(roots),
                Effect::ResourceDelivery(_) => {}
                Effect::ResourceWorkspaceEdit {
                    owner,
                    ticket,
                    title,
                    edit,
                    stamps,
                } => {
                    let result = if self
                        .service
                        .resource_edit_current(&self.app, &owner, ticket)
                    {
                        crate::app::language_ui::resource_edits::commit(
                            &mut self.app,
                            &crate::app::language_ui::edit::Request {
                                title,
                                edit,
                                stamps,
                                rect: Default::default(),
                                reply: None,
                            },
                            HashMap::new(),
                        )
                    } else {
                        Err("Resource edit origin or authorization changed".into())
                    };
                    let result = result
                        .map(|changed| loog_workspace_api::session::Reply::EditsApplied {
                            changed: changed as u32,
                            transaction: if changed == 0 {
                                0
                            } else {
                                self.app.editor.language.next_transaction
                            },
                        })
                        .map_err(|reason| {
                            loog_workspace_api::Failure::new(
                                loog_workspace_api::FailureKind::Conflict,
                                reason,
                            )
                        });
                    let effects = self.service.finish_resource_edit(&owner, ticket, result);
                    messages.extend(self.apply(effects));
                }
                Effect::WorkspaceOperation {
                    id,
                    generation,
                    operation,
                    action,
                } => {
                    let super::language::WorkspaceAction::Edit {
                        title,
                        edit,
                        stamps,
                    } = action
                    else {
                        panic!("native navigation is checked through its typed effect");
                    };
                    let loaded = crate::app::language_ui::edit::unopened(&self.app, &edit)
                        .unwrap()
                        .into_iter()
                        .map(|path| {
                            let text = std::fs::read_to_string(&path).unwrap();
                            (path, text)
                        })
                        .collect();
                    let request = crate::app::language_ui::edit::Request {
                        title,
                        edit,
                        stamps,
                        rect: Default::default(),
                        reply: None,
                    };
                    let result =
                        crate::app::language_ui::edit::apply_now(&mut self.app, &request, loaded);
                    self.executor.submit(Job::Complete {
                        id,
                        generation,
                        operation,
                        outcome: match result {
                            Ok(_) => Outcome::Committed {
                                transaction: 0,
                                version: 0,
                            },
                            Err(message) => Outcome::Failed(ExtensionError::new(
                                ErrorKind::InvalidEdit,
                                message,
                            )),
                        },
                    });
                }
                // Notifications are shown by the host; these tests apply only the effects they check.
                Effect::Notifications { .. } | Effect::ClearNotifications { .. } => {}
                Effect::Recent {
                    id,
                    version,
                    requests,
                } => crate::app::recent_extensions::apply(&mut self.app, &id, &version, requests),
                Effect::ClearUi { session, owner } => {
                    self.app.extension_widgets.remove(session, &owner)
                }
                Effect::Palette {
                    id,
                    generation,
                    commands,
                } => {
                    crate::app::palette::apply_commands(&mut self.app, &id, generation, commands);
                }
                Effect::StartWatch { watch, spec } => self.watches.start(watch, spec),
                Effect::StopWatch { watch } => self.watches.stop(watch),
                Effect::StartProcess { process, spec } => self.processes.start(process, spec),
                Effect::WriteProcess { process, bytes } => {
                    if std::env::var_os("LOOG_MIGRATION_TRACE").is_some() {
                        if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                            self.trace.push_back(format!("out: {value}"));
                        }
                        while self.trace.len() > 12 {
                            self.trace.pop_front();
                        }
                    }
                    self.processes.write(process, bytes).unwrap();
                }
                Effect::CloseProcess { process } => {
                    self.processes.close_stdin(process).unwrap();
                }
                Effect::KillProcess { process } => self.processes.kill(process),
                Effect::Submit(job) => {
                    if matches!(job, Job::EndSave { .. }) {
                        self.submitted.push(Job::Shutdown);
                    }
                    assert!(self.executor.submit(job));
                }
                Effect::HostCommand(action) => self.app.apply(action),
                Effect::Toast(m) | Effect::Error(m) => messages.push(m),
                Effect::Failed { id, title, text } => {
                    messages.push(format!("{id}: {title}: {text}"))
                }
                Effect::PublishHighlights { .. } => {}
                Effect::PublishDiagnostics { source, items, .. } => {
                    self.published.push((source, items))
                }
                Effect::ClearDiagnostics { source } => self.cleared.push(source),
                Effect::ClearLocalDiagnostics { source } => self.cleared.push(source),
                Effect::ClearResourceDiagnostics { .. } => {}
                Effect::PublishFindings {
                    source,
                    path,
                    items,
                } => self.findings.push((source, path, items)),
                Effect::ClearFindings { source } => self.findings_cleared.push(source),
                Effect::SaveReady { chain, ok, message } => self.ready.push((chain, ok, message)),
                Effect::RunFileOps { key, ops } => {
                    // The host runs this on a background thread; here it runs inline.
                    let outcome = crate::infrastructure::extensions::fileops::run(&ops, |_| {});
                    let effects = self.service.file_ops_done(&mut self.app, key, outcome);
                    messages.extend(self.apply(effects));
                }
                Effect::FilesChanged(changes) => {
                    self.changed
                        .extend(changes.iter().map(|c| format!("{c:?}")));
                }
                Effect::StartTask { task, spec } => self.runner.start(task, spec),
                Effect::CancelTask { task } => self.runner.cancel(task),
                Effect::OfferCompletion { source, items, .. } => self.offered.push((source, items)),
                Effect::ResolvedCompletion { source, item, .. } => {
                    self.resolved.push((source, item))
                }
                Effect::LanguageAnswer { token, answer } => self.language.push((token, answer)),
                Effect::LanguageFailure { token, message } => {
                    self.language.push((token, None));
                    messages.push(message);
                }
                Effect::OfferSnippets { source, items, .. } => {
                    self.offered.push((source, Some((items, false))))
                }
            }
        }
        messages
    }

    fn run(&mut self, command: &str) -> Vec<String> {
        let effects = self.service.run_command(&self.app, command);
        self.apply(effects)
    }

    /// Handle events until `done` says so (or time runs out).
    fn pump(&mut self, mut done: impl FnMut(&Fixture, &Event) -> bool) -> Vec<String> {
        let mut messages = Vec::new();
        loop {
            let event = self.recv();
            let stop = done(self, &event);
            let effects = self.service.handle_event(&mut self.app, event);
            messages.extend(self.apply(effects));
            if stop {
                return messages;
            }
        }
    }
}

const EVENT_MANIFEST: &str = r#"{
    "schema": 1,
    "id": "example.tools",
    "version": "0.1.0",
    "api": "loog:extension@0.1.0",
    "component": "extension.wasm",
    "activation": [
        { "kind": "event", "name": "document.open" },
        { "kind": "event", "name": "document.change" },
        { "kind": "event", "name": "document.close" }
    ],
    "capabilities": ["events"]
}"#;

impl Fixture {
    fn observe(&mut self) {
        let effects = self.service.observe(&self.app);
        self.apply(effects);
    }

    fn wait_for_log(&mut self, needle: &str) {
        let needle = needle.to_owned();
        self.pump(
            move |_, event| matches!(event, Event::Log { text, .. } if text.contains(&needle)),
        );
    }
}

/// `EVENT_MANIFEST` for the documents of `language` only.
fn language_event_manifest(language: &str) -> String {
    EVENT_MANIFEST.replace(
        "\"activation\": [",
        &format!(
            "\"activation\": [\n        {{ \"kind\": \"document\", \"selector\": {{ \"languages\": [\"{language}\"] }} }},"
        ),
    )
}

const SETTINGS_MANIFEST: &str = r#"{
    "schema": 1,
    "id": "example.tools",
    "version": "0.1.0",
    "api": "loog:extension@0.1.0",
    "component": "extension.wasm",
    "activation": [{ "kind": "command", "id": "example.tools.uppercase" }],
    "capabilities": ["documents.read", "workspace.edit"],
    "contributes": {
        "commands": [{ "id": "example.tools.uppercase", "title": "Uppercase Selection" }],
        "settings": [
            { "key": "example.tools.width", "kind": "number", "default": 80 },
            { "key": "example.tools.token", "kind": "string", "default": "", "scope": "user" }
        ]
    }
}"#;

pub(crate) fn provider_manifest(language: &str) -> String {
    r#"{
    "schema": 1,
    "id": "example.tools",
    "version": "0.1.0",
    "api": "loog:extension@0.1.0",
    "component": "extension.wasm",
    "capabilities": ["documents.read", "workspace.edit", "languages"],
    "contributes": { "language_service": { "providers": [
        { "id": "example.tools.todo", "kind": "diagnostics", "selector": { "languages": ["LANG"] } },
        { "id": "example.tools.trim", "kind": "formatting", "selector": { "languages": ["LANG"] } },
        { "id": "example.tools.complete", "kind": "completion", "selector": { "languages": ["LANG"] } }
    ] } }
}"#
    .replace("LANG", language)
}

pub(crate) fn language_of(path: &Path) -> String {
    let mut app = AppState::new();
    app.workspace.open_path(path.to_path_buf(), String::new());
    let id = app.workspace.file_id_for_path(path).unwrap();
    app.workspace.documents[&id]
        .meta
        .lang
        .definition()
        .name
        .to_string()
}

impl Fixture {
    /// Handle executor events one at a time until \`done\` holds.
    fn pump_until(&mut self, mut done: impl FnMut(&Fixture) -> bool) {
        while !done(self) {
            let event = self.recv();
            let effects = self.service.handle_event(&mut self.app, event);
            self.apply(effects);
        }
    }

    fn provider_fixture(name: &str, text: &str) -> Fixture {
        let probe =
            std::env::temp_dir().join(format!("loog-ext-doc-{}-{name}.txt", std::process::id()));
        let manifest = provider_manifest(&language_of(&probe));
        // Providers answer within a deadline that starts with the request, and a cold
        // compile of the guest in a debug build can outlast it: start from the warm cache.
        fixture_package(
            name,
            text,
            0..0,
            &package_dir_with(name, &manifest),
            Some(precompiled_cache().clone()),
        )
    }
}

/// A fixture whose extension has started, so its events are accepted.
fn activated(name: &str) -> Fixture {
    let mut f = fixture(name, "x", 0..1);
    f.run("example.tools.uppercase");
    f.pump(|_, event| matches!(event, Event::Log { text, .. } if text.contains("committed as")));
    f
}

fn finding_changes(
    key: &str,
    path: &str,
    severity: u8,
    line: u32,
) -> loog_extension_host::FindingChanges {
    use loog_extension_host::{FileFindings, Finding, FindingEncoding, FindingPosition};
    loog_extension_host::FindingChanges {
        withdrawn: Vec::new(),
        files: vec![FileFindings {
            key: key.into(),
            path: path.into(),
            encoding: FindingEncoding::Utf16,
            items: vec![Finding {
                start: FindingPosition { line, character: 3 },
                end: FindingPosition { line, character: 7 },
                severity,
                message: "boom".into(),
                source: Some("check".into()),
                code: Some("E1".into()),
            }],
        }],
    }
}

const TASK_MANIFEST: &str = r#"{
    "schema": 1,
    "id": "example.tools",
    "version": "0.1.0",
    "api": "loog:extension@0.1.0",
    "component": "extension.wasm",
    "activation": [
        { "kind": "command", "id": "example.tools.run" },
        { "kind": "command", "id": "example.tools.check" },
        { "kind": "command", "id": "example.tools.cancel" },
        { "kind": "event", "name": "document.open" }
    ],
    "capabilities": ["documents.read", "workspace.edit", "process.execute-local", "events"],
    "contributes": {
        "commands": [
            { "id": "example.tools.run", "title": "Run" },
            { "id": "example.tools.check", "title": "Check" },
            { "id": "example.tools.cancel", "title": "Cancel" }
        ],
        "settings": [{ "key": "example.tools.task", "kind": "string", "default": "" }]
    }
}"#;

fn task_json(script_windows: &str, script_unix: &str) -> String {
    let (program, flag, script) = if cfg!(windows) {
        ("cmd", "/c", script_windows)
    } else {
        ("sh", "-c", script_unix)
    };
    serde_json::json!({ "program": program, "args": [flag, script] }).to_string()
}

impl Fixture {
    /// A fixture with a workspace folder, the task setting and (optionally) trust.
    fn tasks(name: &str, task: String, trusted: bool) -> (Fixture, PathBuf) {
        Self::tasks_with(TASK_MANIFEST, name, task, trusted)
    }

    fn tasks_with(manifest: &str, name: &str, task: String, trusted: bool) -> (Fixture, PathBuf) {
        let mut f = fixture_with(name, "TODO text", 0..0, manifest);
        let folder =
            std::env::temp_dir().join(format!("loog-task-root-{}-{name}", std::process::id()));
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        f.app.explorer.model.add_root(
            &crate::infrastructure::explorer_filesystem::ExplorerFilesystem,
            folder.clone(),
        );
        let store = std::sync::Arc::new(
            crate::infrastructure::extensions::trust_store::TrustStore::default(),
        );
        if trusted {
            store.trust(&folder).unwrap();
        }
        f.service.set_trust(store);
        let effects = f.service.set_setting_sources(
            serde_json::json!({ "example.tools.task": task }),
            None,
            false,
        );
        f.apply(effects);
        (f, folder)
    }

    /// Activate the extension and let it learn the folders.
    fn start_with_roots(&mut self) {
        let effects = self.service.observe(&self.app);
        self.apply(effects);
        self.pump_until(|f| {
            f.service
                .package("example.tools")
                .unwrap()
                .lifecycle
                .state()
                == State::Active
        });
    }
}

fn op_manifest(capabilities: &str) -> String {
    op_manifest_with(capabilities, "")
}

fn op_manifest_with(capabilities: &str, extra: &str) -> String {
    r#"{
    EXTRA
    "schema": 1,
    "id": "example.tools",
    "version": "0.1.0",
    "api": "loog:extension@0.1.0",
    "component": "extension.wasm",
    "activation": [{ "kind": "command", "id": "example.tools.op" }],
    "capabilities": CAPS,
    "contributes": {
        "commands": [{ "id": "example.tools.op", "title": "Op" }],
        "settings": [{ "key": "example.tools.spec", "kind": "string", "default": "" }]
    }
}"#
    .replace("CAPS", capabilities)
    .replace("EXTRA", extra)
}

impl Fixture {
    /// A fixture with a workspace folder, its own storage directory and the given capabilities.
    fn ops(name: &str, capabilities: &str) -> (Fixture, PathBuf) {
        let mut f = fixture_with(name, "text", 0..0, &op_manifest(capabilities));
        let base = std::env::temp_dir().join(format!("loog-ops-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let folder = base.join("project");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(folder.join("src/lib.rs"), "fn main() {}\n").unwrap();
        std::fs::write(folder.join("notes.txt"), "0123456789").unwrap();
        std::fs::write(folder.join("blob.bin"), [0u8, 1, 2]).unwrap();
        f.app.explorer.model.add_root(
            &crate::infrastructure::explorer_filesystem::ExplorerFilesystem,
            folder.clone(),
        );
        f.service.set_storage_dir(base.join("storage"));
        (f, folder)
    }

    /// Run one operation in the guest and return what it reported.
    fn op(&mut self, spec: serde_json::Value) -> String {
        let before = self.op_results().len();
        let effects = self.service.set_setting_sources(
            serde_json::json!({ "example.tools.spec": spec.to_string() }),
            None,
            false,
        );
        self.apply(effects);
        // Settings reach the guest before the command, and a running guest answers in order.
        let observed = self.service.observe(&self.app);
        self.apply(observed);
        self.run("example.tools.op");
        self.pump_until(|f| {
            let package = f.service.package("example.tools").unwrap();
            assert_ne!(
                package.lifecycle.state(),
                State::Failed,
                "guest failed while running {spec}: {:?}; logs: {:?}",
                package.last_error,
                package.logs,
            );
            f.op_results().len() > before
        });
        self.op_results().pop().unwrap()
    }

    fn op_results(&self) -> Vec<String> {
        self.service
            .package("example.tools")
            .unwrap()
            .logs
            .iter()
            .filter_map(|(_, l)| l.strip_prefix("op result: ").map(str::to_owned))
            .collect()
    }
}

/// Copy a directory tree (test helper).
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn serve_hello() -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buffer = [0u8; 2048];
            let _ = stream.read(&mut buffer);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello",
            );
        }
    });
    port
}

fn save_manifest(language: &str) -> String {
    r#"{
    "schema": 1,
    "id": "example.tools",
    "version": "0.1.0",
    "api": "loog:extension@0.1.0",
    "component": "extension.wasm",
    "capabilities": ["documents.read", "workspace.edit"],
    "contributes": { "language_service": { "providers": [
        { "id": "example.tools.trim", "kind": "save-participant", "selector": { "languages": ["LANG"] } }
    ] } }
}"#
    .replace("LANG", language)
}

impl Fixture {
    fn saver(name: &str, text: &str) -> Fixture {
        let probe =
            std::env::temp_dir().join(format!("loog-ext-doc-{}-{name}.txt", std::process::id()));
        let mut f = fixture_with(name, text, 0..0, &save_manifest(&language_of(&probe)));
        f.service.set_clock(|| 0); // cold start time is not what these tests measure
        f
    }

    fn begin_save(&mut self) -> u64 {
        let file = self.app.workspace.file_id_for_path(&self.path).unwrap();
        let (chain, effects) = self.service.begin_save(&mut self.app, vec![file]);
        self.apply(effects);
        chain
    }
}

impl Fixture {
    fn file_ops(&mut self, ops: serde_json::Value) {
        let accepted = self.op(serde_json::json!({ "op": "fileops", "ops": ops }));
        assert!(accepted.starts_with("file ops accepted"), "{accepted}");
    }

    fn log_lines(&self) -> Vec<String> {
        self.service
            .package("example.tools")
            .unwrap()
            .logs
            .iter()
            .filter(|(_, text)| !text.starts_with("roots changed"))
            .map(|l| l.1.clone())
            .collect()
    }
}

const WRITER: &str = r#"["documents.read", "workspace.edit", "workspace.files.write"]"#;

fn retained_fixture(name: &str, activation: serde_json::Value) -> Fixture {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"] = serde_json::json!(["events"]);
    manifest["activation"] = activation;
    manifest["contributes"] = serde_json::json!({});
    let mut f = fixture_with(name, "", 0..0, &manifest.to_string());
    f.app = AppState::new();
    // The kept rows live beside the storage folder: keep each test's own.
    let dir = std::env::temp_dir().join(format!("loog-retained-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    f.service.set_storage_dir(dir.join("storage"));
    f
}

fn kept_entry(id: &str) -> loog_extension_host::PaletteEntry {
    loog_extension_host::PaletteEntry {
        id: id.into(),
        title: format!("Title {id}"),
        detail: None,
        category: "Saved".into(),
    }
}

fn kept_ids(f: &mut Fixture) -> Vec<String> {
    f.service
        .retained_rows()
        .into_iter()
        .flat_map(|(_, rows)| rows.into_iter().map(|row| row.id))
        .collect()
}

const MAX_PENDING_TEST: usize = 8;

fn link_fixture(name: &str, capability: bool, activation: bool) -> Fixture {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"] = if capability {
        serde_json::json!(["deeplink"])
    } else {
        serde_json::json!(["events"])
    };
    manifest["activation"] = if activation {
        serde_json::json!([{"kind": "deeplink", "route": "connect"}])
    } else {
        serde_json::json!([{"kind": "event", "name": "workspace.restore"}])
    };
    manifest["contributes"] = if capability {
        serde_json::json!({"deeplinks": [{"route": "connect", "label": "Connect to a server"}]})
    } else {
        serde_json::json!({})
    };
    let mut f = fixture_with(name, "", 0..0, &manifest.to_string());
    f.app = AppState::new();
    f
}

fn errors(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Error(message) => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn links_max() -> usize {
    crate::app::extensions::links::MAX_PENDING
}

#[path = "tests/diagnostics_formatting.rs"]
mod diagnostics_formatting;
#[path = "tests/events.rs"]
mod events;
#[path = "tests/findings.rs"]
mod findings;
#[path = "tests/guest_events.rs"]
mod guest_events;
#[path = "tests/guest_operations.rs"]
mod guest_operations;
#[path = "tests/host_tasks.rs"]
mod host_tasks;
#[path = "tests/kept_palette.rs"]
mod kept_palette;
#[path = "tests/lifecycle.rs"]
mod lifecycle;
#[path = "tests/links.rs"]
mod links;
#[path = "tests/native_resources.rs"]
mod native_resources;
#[path = "tests/official_components.rs"]
mod official_components;
#[path = "tests/packages.rs"]
mod packages;
#[path = "tests/providers.rs"]
mod providers;
#[path = "tests/recent_entries.rs"]
mod recent_entries;
#[path = "tests/resource_mailbox.rs"]
mod resource_mailbox;
#[path = "tests/save_participants.rs"]
mod save_participants;
#[path = "tests/startup.rs"]
mod startup;
#[path = "tests/storage_network.rs"]
mod storage_network;
