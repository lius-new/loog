//! Background executor for extension instances (design §5, §7.1, §8).
//!
//! One thread owns every instance; a bounded worker compiles code with the shared
//! runtime while existing guests keep running. The UI never waits on guest code.
//! The application sends [`Job`]s and receives
//! [`Event`]s through a sink; nothing UI-shaped crosses this boundary, only
//! typed values and opaque ids (design §5, last layering rule).
mod component_loader;
pub(crate) mod document_queue;
pub mod documentation;
pub mod fileops;
pub mod http;
pub mod icon;
pub mod state;
// Used by the extensions page and on-demand installs, which are built on it next.
#[allow(dead_code)]
pub mod install;
pub mod package;
pub mod ports;
pub(crate) mod preview;
// Read by the extensions page and the installer, which are built on it next.
pub mod processes;
#[allow(dead_code)]
pub mod registry;
pub mod retained;
pub mod tasks;
pub mod trust_store;
pub mod watches;

use loog_extension_api::{ErrorKind, ExtensionError};
use loog_extension_host::{
    AcceptedEdit, ByteRange, CommandContext, CommittedReceipt, Completion, HostError, Inbound,
    Instance, Limits, Provided, ProviderKind, ProviderRequest, PublishedDiagnostics, RootRef,
    RoundStatus, Runtime, Selection, StartedFileOps, StartedTask, WitErrorKind,
};
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

/// Rounds in a row the executor gives one instance when it keeps reporting
/// `runnable`, before other instances and controls get their turn.
const MAX_CONSECUTIVE_ROUNDS: usize = 8;

/// A request to a registered provider for one state of one document.
#[derive(Clone, Debug)]
pub struct ProviderJob {
    pub request: u64,
    pub provider: String,
    pub kind: ProviderKind,
    pub token: u64,
    pub text: Arc<String>,
    pub document: u64,
    pub resource: Option<loog_workspace_api::session::DocumentResource>,
    pub version: u64,
    pub range: Option<Range<usize>>,
    /// Completion: the caret, the triggering character and, for a resolve request,
    /// the item to complete.
    pub cursor: Option<usize>,
    pub trigger: Option<String>,
    pub item: Option<loog_extension_host::WireCompletionItem>,
    pub context: Option<loog_extension_host::ProviderContext>,
    pub timeout_ms: u64,
}

/// What the application tells an instance happened to an operation.
#[derive(Clone, Debug)]
pub enum Outcome {
    Committed { transaction: u64, version: u64 },
    Failed(ExtensionError),
}

#[derive(Clone, Debug)]
pub struct Run {
    pub call: u64,
    pub command: String,
    /// Captured target text, readable by the guest through this token.
    pub snapshot: Option<(u64, Arc<String>)>,
    /// `(range, reversed)` for every selection, in document order.
    pub selections: Vec<(Range<usize>, bool)>,
    pub selection_precondition: Option<u64>,
}

// Jobs are moved through a channel once each; the size gap between loading a
// component and the small messages is not worth boxing every field.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Job {
    ComponentLoaded(Box<component_loader::Completed>),
    WorkspaceEvent {
        id: String,
        generation: u64,
        event: loog_extension_host::workspace::Event,
        _credit: loog_extension_host::PublicationCredit,
    },
    WorkspaceWakeAfter {
        milliseconds: u64,
    },
    /// The person chose a runnable item.
    Runnable {
        id: String,
        generation: u64,
        set: String,
        item: String,
    },
    /// The application answers, forwards or withdraws a call between extensions.
    Command {
        id: String,
        generation: u64,
        delivery: loog_extension_host::CommandDelivery,
    },
    /// A key rule sent keys to one of the extension's hooks.
    Hook {
        id: String,
        generation: u64,
        hook: String,
        keys: String,
    },
    /// Where the caret is in the focused text document, for an extension that reads documents.
    Selection {
        id: String,
        generation: u64,
        document: Option<u64>,
        /// `(start, end, reversed)` in bytes.
        carets: Vec<(u64, u64, bool)>,
    },
    /// How a write the extension asked for ended.
    Written {
        id: String,
        generation: u64,
        ticket: u64,
        status: loog_extension_host::WriteStatus,
    },
    /// What the person did over a canvas the extension made.
    Canvas {
        id: String,
        generation: u64,
        node: u64,
        event: CanvasInput,
    },
    /// What the person did with a component the extension asked for.
    Component {
        id: String,
        generation: u64,
        node: u64,
        action: String,
        value: String,
    },
    /// What the person did with a windowed list the extension made.
    Rows {
        id: String,
        generation: u64,
        node: u64,
        event: RowsInput,
    },
    WorkspaceFiles {
        id: String,
        generation: u64,
        changes: Vec<loog_extension_host::WorkspaceFileChange>,
    },
    DocumentSaved {
        id: String,
        generation: u64,
        reference: loog_extension_host::DocumentRef,
        text: Arc<String>,
    },
    CancelProvider {
        id: String,
        generation: u64,
        request: u64,
    },
    Documents {
        id: String,
        generation: u64,
        changed: Vec<loog_extension_host::DocumentView>,
        closed: Vec<u64>,
    },
    DocumentEvents {
        id: String,
        generation: u64,
        references: Vec<loog_extension_host::DocumentRef>,
        messages: Vec<Inbound>,
    },
    DocumentBatch {
        id: String,
        generation: u64,
        queue: Arc<Mutex<document_queue::Queue>>,
    },
    UiEvents {
        id: String,
        generation: u64,
        events: UiEvents,
    },
    /// What the user did in the command palette for this extension.
    PaletteEvent {
        id: String,
        generation: u64,
        event: loog_extension_host::PaletteEvent,
    },
    /// What the person did with a notification the extension raised: ran one of its
    /// actions, or (without an action) dismissed it.
    Notification {
        id: String,
        generation: u64,
        key: String,
        action: Option<String>,
    },
    /// What the person did with an entry the extension put in the recent list: chose it, or
    /// (with `removed`) took it off the list.
    Recent {
        id: String,
        generation: u64,
        key: String,
        removed: bool,
    },
    /// A link the user confirmed for this extension.
    Link {
        id: String,
        generation: u64,
        link: u64,
        route: String,
        params: Vec<(String, String)>,
    },
    Load {
        id: String,
        generation: u64,
        component: Vec<u8>,
        package_dir: PathBuf,
        version: String,
        cache: PathBuf,
        limits: Limits,
        /// Where this extension's stored values live; `None` when storage is not granted.
        storage: Option<PathBuf>,
        /// Whether bounded file access is granted.
        files: bool,
        /// Hosts the extension may reach; empty when network access is not granted.
        domains: Vec<String>,
    },
    Run {
        id: String,
        generation: u64,
        run: Run,
    },
    Complete {
        id: String,
        generation: u64,
        operation: u64,
        outcome: Outcome,
    },
    Cancel {
        id: String,
        generation: u64,
        call: u64,
    },
    /// Ask a provider; the answer comes back as [`Event::Provided`].
    Provide {
        id: String,
        generation: u64,
        job: Box<ProviderJob>,
    },
    /// Lift the side-effect restriction of a save request that ended unanswered.
    EndSave {
        id: String,
        generation: u64,
        request: u64,
    },
    /// The workspace folders the extension may name.
    Roots {
        id: String,
        generation: u64,
        /// Handle, path and stable storage key of every folder.
        roots: Vec<(RootRef, PathBuf, String)>,
        /// Identifies the current set of folders for workspace-scoped storage.
        workspace_key: String,
    },
    /// Something happened to a task of the extension. `ended` frees its slot.
    Task {
        id: String,
        generation: u64,
        message: Inbound,
        ended: bool,
    },
    Process {
        id: String,
        generation: u64,
        message: Inbound,
        credit: Option<processes::Credit>,
    },
    Watch {
        id: String,
        generation: u64,
        message: Inbound,
        credit: Option<watches::Credit>,
    },
    /// New resolved setting values; `changed` lists the keys whose value differs.
    Settings {
        id: String,
        generation: u64,
        values: std::collections::BTreeMap<String, String>,
        changed: Vec<String>,
    },
    /// Document events, in order, for an instance that subscribed to them.
    Deliver {
        id: String,
        generation: u64,
        messages: Vec<Inbound>,
    },
    Stop {
        id: String,
    },
    Shutdown,
}

#[derive(Debug)]
pub enum Event {
    WorkspaceSubmissions {
        id: String,
        generation: u64,
        submissions: Vec<loog_extension_host::workspace::Submitted>,
    },
    WorkspaceWake,
    Runnables {
        id: String,
        generation: u64,
        changes: Vec<loog_extension_host::RunnableChange>,
    },
    CommandRequests {
        id: String,
        generation: u64,
        requests: Vec<loog_extension_host::CommandRequest>,
    },
    ContextKeys {
        id: String,
        generation: u64,
        keys: Vec<(String, loog_extension_host::ContextValue)>,
    },
    WorkspaceOperation {
        id: String,
        generation: u64,
        operation: u64,
        request: loog_extension_host::WorkspaceOperation,
    },
    ProviderExpired {
        id: String,
        generation: u64,
        request: u64,
    },
    ProvidersConfigured {
        id: String,
        generation: u64,
        configurations: Vec<loog_extension_host::ProviderConfiguration>,
    },
    UiChanged {
        id: String,
        generation: u64,
        snapshot: UiMailbox,
    },
    /// Everything the extension reports about its service, after a change.
    ServiceStatus {
        id: String,
        generation: u64,
        reports: Vec<loog_extension_host::ServiceReport>,
    },
    /// What the extension asked the command palette to show, in order.
    Palette {
        id: String,
        generation: u64,
        commands: Vec<loog_extension_host::PaletteCommand>,
    },
    /// What the extension asked to show or withdraw in a round.
    Notifications {
        id: String,
        generation: u64,
        requests: Vec<loog_extension_host::NotificationRequest>,
    },
    /// What the extension asked to add to or take off the recent list in a round.
    Recent {
        id: String,
        generation: u64,
        requests: Vec<loog_extension_host::RecentRequest>,
    },
    /// How links the extension answered ended; `failure` is the line to show the user.
    LinkCompleted {
        id: String,
        generation: u64,
        completions: Vec<loog_extension_host::LinkCompletion>,
    },
    /// What the extension found in files that are not open.
    Findings {
        id: String,
        generation: u64,
        changes: loog_extension_host::FindingChanges,
    },
    WatchControls {
        id: String,
        generation: u64,
        controls: Vec<loog_extension_host::WatchControl>,
    },
    ProcessControls {
        id: String,
        generation: u64,
        controls: Vec<loog_extension_host::ProcessControl>,
    },
    Loaded {
        id: String,
        generation: u64,
        cache_hit: bool,
        source: loog_extension_host::CodeSource,
        aot_rejection: Option<String>,
        result: Result<(), ExtensionError>,
    },
    EditRequested {
        id: String,
        generation: u64,
        edit: AcceptedEdit,
    },
    /// The guest asked to change the focused document (`loog:editor/write`).
    WriteRequested {
        id: String,
        generation: u64,
        ticket: u64,
        request: loog_extension_host::WriteRequest,
    },
    /// A provider answered. The application decides whether the answer is
    /// still current before using it.
    Provided {
        id: String,
        generation: u64,
        provided: Provided,
    },
    /// The guest asked to start a task. The application decides whether it may run.
    TaskRequested {
        id: String,
        generation: u64,
        task: StartedTask,
    },
    /// The guest asked to create, rename or delete files.
    FileOpsRequested {
        id: String,
        generation: u64,
        started: StartedFileOps,
    },
    /// The guest asked to cancel tasks (their local numbers).
    TasksCancelled {
        id: String,
        generation: u64,
        tasks: Vec<u64>,
    },
    /// The guest pushed findings for one state of a file.
    DiagnosticsPublished {
        id: String,
        generation: u64,
        published: PublishedDiagnostics,
    },
    /// The instance trapped or ran past a limit; it has been dropped.
    Failed {
        id: String,
        generation: u64,
        error: ExtensionError,
    },
    Log {
        id: String,
        level: u8,
        text: String,
        _credit: loog_extension_host::PublicationCredit,
    },
}

pub type Sink = Box<dyn Fn(Event) + Send + 'static>;
type DocumentQueues = HashMap<(String, u64), Arc<Mutex<document_queue::Queue>>>;

pub struct Executor {
    jobs: Sender<Job>,
    stopped: Arc<std::sync::atomic::AtomicBool>,
    documents: Mutex<DocumentQueues>,
    thread: Option<JoinHandle<()>>,
}

impl Executor {
    pub fn spawn(sink: Sink) -> Result<Self, String> {
        let (jobs, inbox) = channel();
        let replies = jobs.clone();
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_stopped = stopped.clone();
        let thread = std::thread::Builder::new()
            .name("loog-extensions".to_owned())
            .spawn(move || {
                Worker {
                    workspace_wake: None,
                    stopped: worker_stopped,
                    runtime: None,
                    replies,
                    loader: None,
                    loading: HashMap::new(),
                    sink,
                    instances: HashMap::new(),
                    inbox,
                }
                .run();
            })
            .map_err(|error| format!("could not start the extension executor: {error}"))?;
        Ok(Self {
            jobs,
            stopped,
            documents: Mutex::new(HashMap::new()),
            thread: Some(thread),
        })
    }

    pub fn submit(&self, job: Job) -> bool {
        if self.stopped.load(std::sync::atomic::Ordering::Acquire) {
            return false;
        }
        let mut queues = self.documents.lock().unwrap();
        let (id, generation) = match &job {
            Job::Documents { id, generation, .. }
            | Job::DocumentEvents { id, generation, .. }
            | Job::DocumentSaved { id, generation, .. }
            | Job::WorkspaceFiles { id, generation, .. } => (id.clone(), *generation),
            Job::Load { id, .. } | Job::Stop { id } => {
                queues.retain(|(owner, _), _| owner != id);
                return self.jobs.send(job).is_ok();
            }
            Job::Shutdown => {
                queues.clear();
                return self.jobs.send(job).is_ok();
            }
            _ => return self.jobs.send(job).is_ok(),
        };
        let queue = queues.entry((id.clone(), generation)).or_default().clone();
        let mut pending = queue.lock().unwrap();
        match job {
            Job::Documents {
                changed, closed, ..
            } => pending.documents(changed, closed),
            Job::DocumentEvents {
                references,
                messages,
                ..
            } => pending.events(references, messages),
            Job::DocumentSaved {
                reference, text, ..
            } => pending.saved(reference, text),
            Job::WorkspaceFiles { changes, .. } => pending.files(changes),
            _ => unreachable!(),
        }
        if pending.queued {
            return true;
        }
        pending.queued = true;
        self.jobs
            .send(Job::DocumentBatch {
                id,
                generation,
                queue: queue.clone(),
            })
            .is_ok()
    }

    /// Stop accepting work and wait for the executor to finish its queue.
    pub fn shutdown(&mut self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::Release);
        self.documents.lock().unwrap().clear();
        let _ = self.jobs.send(Job::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Executor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Slot {
    generation: u64,
    instance: Instance,
    ui: UiMailbox,
    ui_published: std::time::Instant,
    requests: HashMap<u64, (u64, std::time::Instant)>,
    logs: loog_extension_host::PublicationBudget,
}
/// What the person did over a canvas, in pixels of its surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanvasInput {
    Pointer {
        x: f32,
        y: f32,
        phase: crate::features::extensions::ui::PointerPhase,
        button: Option<crate::features::extensions::ui::PointerKey>,
    },
    Wheel {
        x: f32,
        y: f32,
    },
}
/// What the person did with a row of a windowed list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowsInput {
    /// Rows `first..last` are visible.
    Range {
        first: u32,
        last: u32,
    },
    Selected {
        index: u32,
    },
    Activated {
        index: u32,
    },
}
pub type UiMailbox = Arc<Mutex<Option<Vec<loog_extension_host::UiNode>>>>;
pub type UiEvents = Arc<Mutex<Vec<loog_extension_host::UiEvent>>>;

struct Worker {
    workspace_wake: Option<std::time::Instant>,
    stopped: Arc<std::sync::atomic::AtomicBool>,
    // Resource-only packages and workspace timers do not need a Wasm runtime.
    runtime: Option<Arc<Runtime>>,
    replies: Sender<Job>,
    loader: Option<component_loader::Loader>,
    loading: HashMap<String, (u64, Arc<std::sync::atomic::AtomicBool>)>,
    sink: Sink,
    instances: HashMap<String, Slot>,
    inbox: Receiver<Job>,
}

pub fn wire_error(error: &ExtensionError) -> HostError {
    wit_error(error)
}

fn wit_error(error: &ExtensionError) -> HostError {
    HostError {
        kind: match error.kind {
            ErrorKind::UnsupportedApi => WitErrorKind::UnsupportedApi,
            ErrorKind::PermissionDenied => WitErrorKind::PermissionDenied,
            ErrorKind::StaleSnapshot => WitErrorKind::StaleSnapshot,
            ErrorKind::ExpiredHandle => WitErrorKind::ExpiredHandle,
            ErrorKind::Cancelled => WitErrorKind::Cancelled,
            ErrorKind::DeadlineExceeded => WitErrorKind::DeadlineExceeded,
            ErrorKind::LimitExceeded => WitErrorKind::LimitExceeded,
            ErrorKind::Conflict => WitErrorKind::Conflict,
            ErrorKind::InvalidEdit => WitErrorKind::InvalidEdit,
            ErrorKind::ExtensionFailed => WitErrorKind::ExtensionFailed,
        },
        message: error.message.clone(),
        committed: error.committed,
    }
}

impl Worker {
    fn run(mut self) {
        loop {
            if self.stopped.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            let pending = self.flush_ui();
            let workspace_wait = match self.workspace_wake {
                Some(deadline) if deadline <= std::time::Instant::now() => {
                    self.workspace_wake = None;
                    (self.sink)(Event::WorkspaceWake);
                    None
                }
                Some(deadline) => {
                    Some(deadline.saturating_duration_since(std::time::Instant::now()))
                }
                None => None,
            };
            let provider_wait = self
                .expire_providers()
                .into_iter()
                .chain(self.poll_timers())
                .chain(workspace_wait)
                .min();
            let wait = match (pending, provider_wait) {
                (true, Some(wait)) => Some(wait.min(std::time::Duration::from_millis(16))),
                (true, None) => Some(std::time::Duration::from_millis(16)),
                (false, wait) => wait,
            };
            let job = if let Some(wait) = wait {
                match self.inbox.recv_timeout(wait) {
                    Ok(job) => job,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                }
            } else {
                match self.inbox.recv() {
                    Ok(job) => job,
                    Err(_) => break,
                }
            };
            if !self.handle(job) {
                break;
            }
        }
    }

    /// Handles one job. `false` ends the worker.
    fn handle(&mut self, job: Job) -> bool {
        if matches!(job, Job::Shutdown) {
            return false;
        }
        let Some(job) = self.handle_documents(job) else {
            return true;
        };
        let Some(job) = self.handle_workspace(job) else {
            return true;
        };
        let Some(job) = self.handle_run(job) else {
            return true;
        };
        let Some(job) = self.handle_provide(job) else {
            return true;
        };
        let _ = self.handle_host(job);
        true
    }

    /// Component loading and the document, UI and palette jobs.
    fn handle_documents(&mut self, job: Job) -> Option<Job> {
        match job {
            Job::ComponentLoaded(completed) => self.loaded(*completed),
            Job::CancelProvider {
                id,
                generation,
                request,
            } => {
                if let Some(slot) = self.slot(&id, generation)
                    && let Some((token, _)) = slot.requests.remove(&request)
                {
                    slot.instance.end_provider(request, token);
                }
                self.deliver(&id, generation, vec![Inbound::ProviderCancelled(request)]);
            }
            Job::Documents { .. }
            | Job::DocumentEvents { .. }
            | Job::DocumentSaved { .. }
            | Job::WorkspaceFiles { .. } => unreachable!("document jobs must pass the outbox"),
            Job::DocumentBatch {
                id,
                generation,
                queue,
            } => {
                let batch = queue.lock().unwrap().drain();
                if batch.port
                    && let Some(slot) = self.slot(&id, generation)
                {
                    slot.instance.put_documents(batch.views, &batch.closed);
                }
                let mut messages = batch.events;
                if !batch.files.is_empty() {
                    messages.push(Inbound::WorkspaceFilesChanged(batch.files));
                }
                if let Some(slot) = self.slot(&id, generation) {
                    for (reference, text) in batch.saved {
                        match slot.instance.saved_snapshot(reference, text) {
                            Ok(snapshot) => messages.push(Inbound::DocumentSaved(snapshot)),
                            Err(error) => slot.instance.state_mut().logs.push((1, error.message)),
                        }
                    }
                }
                self.deliver(&id, generation, messages);
            }
            Job::UiEvents {
                id,
                generation,
                events,
            } => {
                let messages = std::mem::take(&mut *events.lock().unwrap())
                    .into_iter()
                    .map(Inbound::UiEvent)
                    .collect();
                self.deliver(&id, generation, messages);
            }
            Job::Notification {
                id,
                generation,
                key,
                action,
            } => {
                let result = self.slot(&id, generation).map(|slot| match action {
                    Some(action) => slot.instance.deliver_notification_action(key, action),
                    None => slot.instance.deliver_notification_dismissed(key),
                });
                // A refused delivery (a full queue, a key that is no longer live) is the
                // person's click arriving late; the extension is not at fault.
                if let Some(Ok(())) = result {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Runnable {
                id,
                generation,
                set,
                item,
            } => {
                let delivered = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_runnable_choice(set, item));
                if delivered.is_some() {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Command {
                id,
                generation,
                delivery,
            } => {
                let delivered = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_command(delivery));
                if delivered.is_some() {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Hook {
                id,
                generation,
                hook,
                keys,
            } => {
                let delivered = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_hook(hook, keys));
                if delivered.is_some() {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Written {
                id,
                generation,
                ticket,
                status,
            } => {
                let delivered = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_write(ticket, status));
                if delivered.is_some() {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Selection {
                id,
                generation,
                document,
                carets,
            } => {
                let delivered = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_selection(document, carets));
                if delivered.is_some() {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Canvas {
                id,
                generation,
                node,
                event,
            } => {
                use crate::features::extensions::ui::{PointerKey, PointerPhase};
                use loog_extension_host::{CanvasButton, CanvasPhase};
                let delivered = self.slot(&id, generation).map(|slot| match event {
                    CanvasInput::Pointer {
                        x,
                        y,
                        phase,
                        button,
                    } => slot.instance.deliver_canvas_pointer(
                        node,
                        x,
                        y,
                        match phase {
                            PointerPhase::Down => CanvasPhase::Down,
                            PointerPhase::Move => CanvasPhase::Move,
                            PointerPhase::Up => CanvasPhase::Up,
                        },
                        button.map(|button| match button {
                            PointerKey::Primary => CanvasButton::Primary,
                            PointerKey::Secondary => CanvasButton::Secondary,
                            PointerKey::Middle => CanvasButton::Middle,
                        }),
                    ),
                    CanvasInput::Wheel { x, y } => slot.instance.deliver_canvas_wheel(node, x, y),
                });
                if delivered.is_some() {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Component {
                id,
                generation,
                node,
                action,
                value,
            } => {
                let delivered = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_component(node, action, value));
                if delivered.is_some() {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Rows {
                id,
                generation,
                node,
                event,
            } => {
                let delivered = self.slot(&id, generation).map(|slot| match event {
                    RowsInput::Range { first, last } => {
                        slot.instance.deliver_rows_range(node, first, last)
                    }
                    RowsInput::Selected { index } => {
                        slot.instance.deliver_rows_selected(node, index)
                    }
                    RowsInput::Activated { index } => {
                        slot.instance.deliver_rows_activated(node, index)
                    }
                });
                if delivered.is_some() {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::Recent {
                id,
                generation,
                key,
                removed,
            } => {
                let result = self.slot(&id, generation).map(|slot| {
                    if removed {
                        slot.instance.deliver_recent_removed(key)
                    } else {
                        slot.instance.deliver_recent_activated(key)
                    }
                });
                // A refused delivery (a full queue) is the person's click arriving late;
                // the extension is not at fault.
                if let Some(Ok(())) = result {
                    self.deliver(&id, generation, Vec::new());
                }
            }
            Job::PaletteEvent {
                id,
                generation,
                event,
            } => {
                let result = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_palette(event));
                match result {
                    Some(Ok(())) => self.deliver(&id, generation, Vec::new()),
                    Some(Err(message)) => {
                        self.instances.remove(&id);
                        (self.sink)(Event::Failed {
                            id,
                            generation,
                            error: ExtensionError::new(ErrorKind::LimitExceeded, message),
                        });
                    }
                    None => {}
                }
            }
            other => return Some(other),
        }
        None
    }

    /// Workspace wake-ups and events, and loading.
    fn handle_workspace(&mut self, job: Job) -> Option<Job> {
        match job {
            Job::Link {
                id,
                generation,
                link,
                route,
                params,
            } => {
                let result = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_link(link, route, params));
                match result {
                    Some(Ok(())) => self.deliver(&id, generation, Vec::new()),
                    Some(Err(message)) => (self.sink)(Event::LinkCompleted {
                        id,
                        generation,
                        completions: vec![loog_extension_host::LinkCompletion {
                            id: link,
                            failure: Some(message),
                        }],
                    }),
                    None => {}
                }
            }
            Job::WorkspaceWakeAfter { milliseconds } => {
                let deadline = std::time::Instant::now()
                    + std::time::Duration::from_millis(milliseconds.min(60_000));
                self.workspace_wake = Some(
                    self.workspace_wake
                        .map_or(deadline, |old| old.min(deadline)),
                );
            }
            Job::WorkspaceEvent {
                id,
                generation,
                event,
                ..
            } => {
                let result = self
                    .slot(&id, generation)
                    .map(|slot| slot.instance.deliver_workspace(&event));
                match result {
                    Some(Ok(())) => self.deliver(&id, generation, Vec::new()),
                    Some(Err(message)) => {
                        self.instances.remove(&id);
                        (self.sink)(Event::Failed {
                            id,
                            generation,
                            error: ExtensionError::new(ErrorKind::LimitExceeded, message),
                        });
                    }
                    None => {}
                }
            }
            Job::Load {
                id,
                generation,
                component,
                package_dir,
                version,
                cache,
                limits,
                storage,
                files,
                domains,
            } => self.load(component_loader::Request {
                id,
                generation,
                component,
                package_dir,
                version,
                cache,
                limits,
                storage,
                files,
                domains,
                cancelled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            }),
            other => return Some(other),
        }
        None
    }

    /// Running, completing and cancelling.
    fn handle_run(&mut self, job: Job) -> Option<Job> {
        match job {
            Job::Run {
                id,
                generation,
                run,
            } => {
                let message = Inbound::RunCommand(CommandContext {
                    call: run.call,
                    command: run.command,
                    snapshot: run.snapshot.as_ref().map(|(token, _)| *token),
                    selections: run
                        .selections
                        .iter()
                        .map(|(range, reversed)| Selection {
                            range: ByteRange {
                                start: range.start as u64,
                                end: range.end as u64,
                            },
                            reversed: *reversed,
                        })
                        .collect(),
                    selection_precondition: run.selection_precondition,
                });
                if let (Some(slot), Some((token, text))) =
                    (self.slot(&id, generation), run.snapshot)
                {
                    slot.instance.put_snapshot(token, text);
                }
                self.deliver(&id, generation, vec![message]);
            }
            Job::Complete {
                id,
                generation,
                operation,
                outcome,
            } => {
                let completion = match outcome {
                    Outcome::Committed {
                        transaction,
                        version,
                    } => Completion::Committed(CommittedReceipt {
                        transaction,
                        version,
                    }),
                    Outcome::Failed(error) => Completion::Failed(wit_error(&error)),
                };
                if let Some(slot) = self.slot(&id, generation) {
                    slot.instance.operation_settled();
                }
                self.deliver(
                    &id,
                    generation,
                    vec![Inbound::OperationComplete((operation, completion))],
                );
            }
            Job::Cancel {
                id,
                generation,
                call,
            } => {
                self.deliver(&id, generation, vec![Inbound::Cancel(call)]);
            }
            other => return Some(other),
        }
        None
    }

    /// Provider requests.
    fn handle_provide(&mut self, job: Job) -> Option<Job> {
        match job {
            Job::Provide {
                id,
                generation,
                job,
            } => {
                let job = *job;
                if job.timeout_ms == 0 {
                    (self.sink)(Event::ProviderExpired {
                        id,
                        generation,
                        request: job.request,
                    });
                    return None;
                }
                let message = Inbound::ProviderRequest(ProviderRequest {
                    request: job.request,
                    provider: job.provider,
                    kind: job.kind,
                    snapshot: job.token,
                    document: job.document,
                    version: job.version,
                    length: job.text.len() as u64,
                    range: job.range.map(|range| ByteRange {
                        start: range.start as u64,
                        end: range.end as u64,
                    }),
                    cursor: job.cursor.map(|cursor| cursor as u64),
                    trigger: job.trigger,
                    item: job.item,
                    context: job.context,
                });
                if let Some(slot) = self.slot(&id, generation) {
                    if let Some(document) = job.resource {
                        let event = loog_workspace_api::session::Event::ProviderDocument {
                            request: job.request,
                            document,
                        };
                        if let Err(message) = slot.instance.deliver_workspace(&event) {
                            self.instances.remove(&id);
                            (self.sink)(Event::Failed {
                                id,
                                generation,
                                error: ExtensionError::new(ErrorKind::LimitExceeded, message),
                            });
                            return None;
                        }
                    }
                    slot.requests.insert(
                        job.request,
                        (
                            job.token,
                            std::time::Instant::now()
                                + std::time::Duration::from_millis(job.timeout_ms),
                        ),
                    );
                    slot.instance.put_snapshot(job.token, job.text);
                    if matches!(job.kind, ProviderKind::Save) {
                        slot.instance.begin_save(job.request);
                    }
                }
                self.deliver(&id, generation, vec![message]);
            }
            other => return Some(other),
        }
        None
    }

    /// Saves, roots, watches, processes, tasks and settings.
    fn handle_host(&mut self, job: Job) -> Option<Job> {
        match job {
            Job::EndSave {
                id,
                generation,
                request,
            } => {
                if let Some(slot) = self.slot(&id, generation) {
                    if let Some((token, _)) = slot.requests.remove(&request) {
                        slot.instance.end_provider(request, token);
                    } else {
                        slot.instance.end_save(request);
                    }
                }
                self.deliver(&id, generation, vec![Inbound::ProviderCancelled(request)]);
            }
            Job::Roots {
                id,
                generation,
                roots,
                workspace_key,
            } => {
                let message =
                    Inbound::RootsChanged(roots.iter().map(|(root, _, _)| root.clone()).collect());
                if let Some(slot) = self.slot(&id, generation) {
                    slot.instance.put_root_details(roots, workspace_key);
                }
                self.deliver(&id, generation, vec![message]);
            }
            Job::Watch {
                id,
                generation,
                message,
                credit,
            } => {
                if let Inbound::WatchFailed(failure) = &message
                    && let Some(slot) = self.slot(&id, generation)
                {
                    slot.instance.watch_ended(failure.watch);
                }
                self.deliver(&id, generation, vec![message]);
                drop(credit);
            }
            Job::Process {
                id,
                generation,
                message,
                credit,
            } => {
                if let Some(slot) = self.slot(&id, generation) {
                    match &message {
                        Inbound::ProcessExited(exit) => slot.instance.process_ended(exit.process),
                        Inbound::ProcessWritable(writable) => slot
                            .instance
                            .process_writable(writable.process, writable.bytes as usize),
                        _ => {}
                    }
                }
                self.deliver(&id, generation, vec![message]);
                drop(credit);
            }
            Job::Task {
                id,
                generation,
                message,
                ended,
            } => {
                if ended && let Some(slot) = self.slot(&id, generation) {
                    slot.instance.task_ended();
                }
                self.deliver(&id, generation, vec![message]);
            }
            Job::Settings {
                id,
                generation,
                values,
                changed,
            } => {
                if let Some(slot) = self.slot(&id, generation) {
                    slot.instance.put_settings(values);
                }
                if !changed.is_empty() {
                    self.deliver(&id, generation, vec![Inbound::SettingsChanged(changed)]);
                }
            }
            Job::Deliver {
                id,
                generation,
                messages,
            } => self.deliver(&id, generation, messages),
            Job::Stop { id } => {
                self.cancel_load(&id);
                self.instances.remove(&id);
            }
            // Add a new job to exactly one handler group above.
            _ => unreachable!("every job belongs to a handler group"),
        }
        None
    }

    fn slot(&mut self, id: &str, generation: u64) -> Option<&mut Slot> {
        self.instances
            .get_mut(id)
            .filter(|slot| slot.generation == generation)
    }
    fn poll_timers(&mut self) -> Option<std::time::Duration> {
        let mut due = Vec::new();
        for (id, slot) in &mut self.instances {
            let (events, _) = slot.instance.poll_timers();
            if !events.is_empty() {
                due.push((id.clone(), slot.generation, events));
            }
        }
        for (id, generation, events) in due {
            self.deliver(&id, generation, events);
        }
        // A callback may have installed an earlier timer during delivery.
        self.instances
            .values()
            .filter_map(|slot| slot.instance.state().timer_wait())
            .min()
    }

    fn expire_providers(&mut self) -> Option<std::time::Duration> {
        let now = std::time::Instant::now();
        let mut due = Vec::new();
        let mut next = None;
        for (id, slot) in &mut self.instances {
            let expired = slot
                .requests
                .iter()
                .filter(|(_, (_, deadline))| *deadline <= now)
                .map(|(request, _)| *request)
                .collect::<Vec<_>>();
            for request in expired {
                let (token, _) = slot.requests.remove(&request).unwrap();
                slot.instance.end_provider(request, token);
                due.push((id.clone(), slot.generation, request));
            }
            for (_, deadline) in slot.requests.values() {
                let wait = deadline.saturating_duration_since(now);
                next = Some(next.map_or(wait, |before: std::time::Duration| before.min(wait)));
            }
        }
        for (id, generation, request) in due {
            (self.sink)(Event::ProviderExpired {
                id: id.clone(),
                generation,
                request,
            });
            self.deliver(&id, generation, vec![Inbound::ProviderCancelled(request)]);
        }
        next
    }
    fn flush_ui(&mut self) -> bool {
        let mut pending = false;
        for (id, slot) in &mut self.instances {
            // A report is a few words: it goes as it is, without the pacing of a tree.
            if let Some(reports) = slot.instance.take_service_reports() {
                (self.sink)(Event::ServiceStatus {
                    id: id.clone(),
                    generation: slot.generation,
                    reports,
                });
            }
            if let Some(changes) = slot.instance.take_findings() {
                (self.sink)(Event::Findings {
                    id: id.clone(),
                    generation: slot.generation,
                    changes,
                });
            }
            if !slot.instance.ui_dirty() {
                continue;
            }
            if slot.ui_published.elapsed() < std::time::Duration::from_millis(16) {
                pending = true;
                continue;
            }
            if let Some(nodes) = slot.instance.take_ui_snapshot() {
                slot.ui_published = std::time::Instant::now();
                let notify = slot.ui.lock().unwrap().replace(nodes).is_none();
                if notify {
                    (self.sink)(Event::UiChanged {
                        id: id.clone(),
                        generation: slot.generation,
                        snapshot: slot.ui.clone(),
                    });
                }
            }
        }
        pending
    }

    fn cancel_load(&mut self, id: &str) {
        if let Some((_, cancelled)) = self.loading.remove(id) {
            cancelled.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    fn ensure_runtime(&mut self) -> Result<Arc<Runtime>, ExtensionError> {
        if let Some(runtime) = &self.runtime {
            return Ok(runtime.clone());
        }
        #[cfg(test)]
        let runtime = match std::env::var("LOOG_MIGRATION_AOT_PUBLIC_KEY") {
            Ok(key) => Runtime::with_aot_authorities(vec![("benchmark-only".into(), key)]),
            Err(_) => Runtime::new(),
        };
        #[cfg(not(test))]
        let runtime = Runtime::new();
        let runtime = Arc::new(runtime?);
        self.runtime = Some(runtime.clone());
        Ok(runtime)
    }

    fn load(&mut self, request: component_loader::Request) {
        // A reload replaces the old instance first, so its callbacks cannot act on the new one.
        let id = request.id.clone();
        let generation = request.generation;
        self.cancel_load(&id);
        self.instances.remove(&id);
        if self.loader.is_none() {
            let runtime = match self.ensure_runtime() {
                Ok(runtime) => runtime,
                Err(error) => {
                    self.load_failed(id, generation, error);
                    return;
                }
            };
            match component_loader::Loader::new(runtime, self.replies.clone(), self.stopped.clone())
            {
                Ok(loader) => self.loader = Some(loader),
                Err(message) => {
                    self.load_failed(
                        id,
                        generation,
                        ExtensionError::new(ErrorKind::ExtensionFailed, message),
                    );
                    return;
                }
            }
        }
        self.loading
            .insert(id.clone(), (generation, request.cancelled.clone()));
        if let Err(error) = self.loader.as_ref().unwrap().submit(request) {
            self.cancel_load(&id);
            self.load_failed(id, generation, error);
        }
    }

    fn load_failed(&self, id: String, generation: u64, error: ExtensionError) {
        (self.sink)(Event::Loaded {
            id,
            generation,
            cache_hit: false,
            source: loog_extension_host::CodeSource::Compiled,
            aot_rejection: None,
            result: Err(error),
        });
    }

    fn loaded(&mut self, completed: component_loader::Completed) {
        let request = completed.request;
        let id = request.id;
        let generation = request.generation;
        if self
            .loading
            .get(&id)
            .is_none_or(|(current, _)| *current != generation)
            || request.cancelled.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        self.loading.remove(&id);
        let result = completed.code.and_then(|loaded| {
            let source = loaded.source;
            self.runtime
                .as_ref()
                .expect("a component load initializes the runtime")
                .instantiate(&loaded.component, request.limits)
                .map(|instance| (instance, source, loaded.aot_rejection))
        });
        match result {
            Ok((mut instance, source, rejection)) => {
                // Capabilities are granted by giving the instance the port; without one
                // every call fails with permission-denied.
                if let Some(dir) = request.storage {
                    instance.set_storage(Box::new(ports::FsStorage::new(dir)));
                }
                {
                    let owner = id.clone();
                    instance.set_link_formatter(Arc::new(move |route, params| {
                        crate::features::deeplink::extension_url(&owner, route, params)
                    }));
                }
                if request.files {
                    instance.set_files(Box::new(ports::FsFiles));
                }
                if !request.domains.is_empty() {
                    instance.set_http(Box::new(http::BoundedHttp::new(request.domains)));
                }
                self.instances.insert(
                    id.clone(),
                    Slot {
                        logs: Default::default(),
                        requests: HashMap::new(),
                        generation,
                        instance,
                        ui: Arc::default(),
                        ui_published: std::time::Instant::now()
                            - std::time::Duration::from_millis(16),
                    },
                );
                (self.sink)(Event::Loaded {
                    id,
                    generation,
                    cache_hit: source == loog_extension_host::CodeSource::LocalCache,
                    source,
                    aot_rejection: rejection,
                    result: Ok(()),
                });
            }
            Err(error) => (self.sink)(Event::Loaded {
                id,
                generation,
                cache_hit: false,
                source: loog_extension_host::CodeSource::Compiled,
                aot_rejection: None,
                result: Err(error),
            }),
        }
    }

    /// Deliver one message, then keep running while the guest asks for more rounds.
    fn deliver(&mut self, id: &str, generation: u64, messages: Vec<Inbound>) {
        let mut batch = messages;
        for _ in 0..MAX_CONSECUTIVE_ROUNDS {
            if self.stopped.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            let Some(slot) = self.slot(id, generation) else {
                return;
            };
            let (events, status, workspace_pending) = round_events(slot, id, generation, &batch);
            for event in events {
                (self.sink)(event);
            }
            match status {
                Ok(RoundStatus::Runnable) => batch = Vec::new(),
                Ok(_) if workspace_pending => batch = Vec::new(),
                Ok(_) => return,
                Err(error) => {
                    // A trap or limit fails the instance; the application reports it
                    // and a retry creates a new generation (design §8).
                    self.instances.remove(id);
                    (self.sink)(Event::Failed {
                        id: id.to_owned(),
                        generation,
                        error,
                    });
                    return;
                }
            }
        }
    }
}

/// Runs one round of `slot` on `batch` and collects what the guest produced as
/// events, in the order they are reported, with the round's status and whether
/// the guest still has workspace, palette or link events waiting.
fn round_events(
    slot: &mut Slot,
    id: &str,
    generation: u64,
    batch: &[Inbound],
) -> (Vec<Event>, loog_extension_host::RoundResult, bool) {
    let status = slot.instance.dispatch(batch);
    let workspace_pending = slot.instance.has_workspace_events()
        || slot.instance.has_palette_events()
        || slot.instance.has_link_events()
        || slot.instance.has_notification_events()
        || slot.instance.has_recent_events()
        || slot.instance.has_rows_events()
        || slot.instance.has_component_events()
        || slot.instance.has_canvas_events()
        || slot.instance.has_selection_events()
        || slot.instance.has_hook_events()
        || slot.instance.has_write_events()
        || slot.instance.has_command_events()
        || slot.instance.has_runnable_events();
    let mut events = Vec::new();
    workspace_events(slot, id, generation, &mut events);
    output_events(slot, id, generation, &mut events);
    (events, status, workspace_pending)
}

/// Link, palette and workspace requests of a round, and the process and watch controls.
fn workspace_events(slot: &mut Slot, id: &str, generation: u64, events: &mut Vec<Event>) {
    let workspace_submissions = slot.instance.take_workspace_submissions();
    let link_completions = slot.instance.take_link_completions();
    let notifications = slot.instance.take_notification_requests();
    let recents = slot.instance.take_recent_requests();
    let palette_commands = slot.instance.take_palette_commands();
    let controls = slot.instance.take_process_controls();
    let watches = slot.instance.take_watch_controls();
    let configurations = slot.instance.take_provider_configurations();
    let operations = slot.instance.take_workspace_operations();
    if let Some(keys) = slot.instance.take_context_keys() {
        events.push(Event::ContextKeys {
            id: id.to_owned(),
            generation,
            keys,
        });
    }
    let runnable_changes = slot.instance.take_runnable_changes();
    if !runnable_changes.is_empty() {
        events.push(Event::Runnables {
            id: id.to_owned(),
            generation,
            changes: runnable_changes,
        });
    }
    let command_requests = slot.instance.take_command_requests();
    if !command_requests.is_empty() {
        events.push(Event::CommandRequests {
            id: id.to_owned(),
            generation,
            requests: command_requests,
        });
    }
    if !notifications.is_empty() {
        events.push(Event::Notifications {
            id: id.to_owned(),
            generation,
            requests: notifications,
        });
    }
    if !recents.is_empty() {
        events.push(Event::Recent {
            id: id.to_owned(),
            generation,
            requests: recents,
        });
    }
    if !link_completions.is_empty() {
        events.push(Event::LinkCompleted {
            id: id.to_owned(),
            generation,
            completions: link_completions,
        });
    }
    if !palette_commands.is_empty() {
        events.push(Event::Palette {
            id: id.to_owned(),
            generation,
            commands: palette_commands,
        });
    }
    if !workspace_submissions.is_empty() {
        events.push(Event::WorkspaceSubmissions {
            id: id.to_owned(),
            generation,
            submissions: workspace_submissions,
        });
    }
    for (operation, request) in operations {
        events.push(Event::WorkspaceOperation {
            id: id.to_owned(),
            generation,
            operation,
            request,
        });
    }
    if !configurations.is_empty() {
        events.push(Event::ProvidersConfigured {
            id: id.to_owned(),
            generation,
            configurations,
        });
    }
    if !watches.is_empty() {
        events.push(Event::WatchControls {
            id: id.to_owned(),
            generation,
            controls: watches,
        });
    }
    if !controls.is_empty() {
        events.push(Event::ProcessControls {
            id: id.to_owned(),
            generation,
            controls,
        });
    }
}

/// Logs, file operations, tasks, diagnostics, answers and edits of a round.
fn output_events(slot: &mut Slot, id: &str, generation: u64, events: &mut Vec<Event>) {
    let accepted = slot.instance.take_accepted();
    let logs = slot
        .instance
        .take_logs()
        .into_iter()
        .filter_map(|(level, text)| {
            slot.logs
                .reserve(text.len())
                .map(|credit| (level, text, credit))
        })
        .collect::<Vec<_>>();
    let provided = slot
        .instance
        .take_provided()
        .into_iter()
        .filter(|answer| {
            if let Some((token, _)) = slot.requests.remove(&answer.request()) {
                slot.instance.end_provider(answer.request(), token);
                true
            } else {
                false
            }
        })
        .collect::<Vec<_>>();
    let started = slot.instance.take_started_tasks();
    let file_ops = slot.instance.take_started_file_ops();
    let cancelled = slot.instance.take_cancelled_tasks();
    let published = slot.instance.take_published();
    for (level, text, credit) in logs {
        events.push(Event::Log {
            id: id.to_owned(),
            level,
            text,
            _credit: credit,
        });
    }
    for started in file_ops {
        events.push(Event::FileOpsRequested {
            id: id.to_owned(),
            generation,
            started,
        });
    }
    for task in started {
        events.push(Event::TaskRequested {
            id: id.to_owned(),
            generation,
            task,
        });
    }
    if !cancelled.is_empty() {
        events.push(Event::TasksCancelled {
            id: id.to_owned(),
            generation,
            tasks: cancelled,
        });
    }
    for published in published {
        events.push(Event::DiagnosticsPublished {
            id: id.to_owned(),
            generation,
            published,
        });
    }
    for answer in provided {
        events.push(Event::Provided {
            id: id.to_owned(),
            generation,
            provided: answer,
        });
    }
    for (ticket, request) in slot.instance.take_writes() {
        events.push(Event::WriteRequested {
            id: id.to_owned(),
            generation,
            ticket,
            request,
        });
    }
    for edit in accepted {
        events.push(Event::EditRequested {
            id: id.to_owned(),
            generation,
            edit,
        });
    }
}
