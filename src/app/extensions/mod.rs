//! Orchestration of extension packages (design §5.1, §6.1, §7.2, §8).
//!
//! The service is plain state plus rules: it takes application state in and
//! returns [`Effect`]s (jobs for the executor, messages for the user). It
//! owns no thread, so every rule here is testable without a UI; `host.rs`
//! connects it to the executor and the UI thread.
use crate::app::state::AppState;
use crate::app::workspace_edits::{self, DocumentChange, TextTransaction};
use crate::domain::document::DocumentStamp;
use crate::domain::identity::FileId;
use crate::features::extensions::activation::{PendingCommand, PendingTriggers};
use crate::features::extensions::lifecycle::{FailureStage, Lifecycle, State};
use crate::features::extensions::manifest::Manifest;
use crate::features::extensions::manifest::ProviderKind as DeclKind;
use crate::features::extensions::providers::{self, Reported};
use crate::features::extensions::trust::RootTrust;
use crate::features::extensions::trust::{Denial, Grants, PackageIdentity};
use crate::features::language_service::sync::Stamp;
use crate::infrastructure::extensions::ProviderJob;
use crate::infrastructure::extensions::tasks;
use crate::infrastructure::extensions::{CanvasInput, Event, Job, Outcome, RowsInput, Run};
use loog_extension_api::admission::EditLimits;
use loog_extension_api::budget::{CallBudget, InteractionLimits};
use loog_extension_api::events::{Delivery, DocumentStream};
use loog_extension_api::ledger::{Begin, OperationLedger};
use loog_extension_api::{ErrorKind, ExtensionError};
use loog_extension_host::{
    AcceptedEdit, DocumentChange as WireChange, DocumentRef, Inbound, Limits,
};
use loog_extension_host::{Provided, ProviderKind as WireKind};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};

mod answers;
pub(crate) mod bundled;
mod completion;
mod documents;
mod events;
mod feeds;
mod files;
pub(crate) mod host;
mod language;
mod links;
pub(crate) use links::Target as LinkTarget;
mod commands;
mod hooks;
mod packages;
mod processes;
mod recent;
mod runnable_sets;
pub(crate) use recent::RecentStatus;
pub(crate) use runnable_sets::RunnableRow;
mod requests;
mod resource_documents;
mod resource_providers;
mod retained;
mod roots;
mod save;
mod task_requests;
mod ui;
mod watches;
mod workspaces;

const PROVIDER_DEADLINE_MS: u64 = 500;
const FORMAT_DEADLINE_MS: u64 = 5_000;
/// Requests one extension may have open at once, over all its providers and documents.
const MAX_PROVIDER_CALLS: usize = 32;
const MAX_BACKGROUND_CALLS: usize = 16;
/// Extension candidates list after every language server's.
const COMPLETION_RANK: usize = crate::features::providers::EXTERNAL_RANK;
const EXTERNAL_SOURCE: u64 = crate::features::providers::EXTERNAL_SOURCE;

/// The state of a document a provider is asked about.
struct Target {
    file: FileId,
    stamp: DocumentStamp,
    resource: loog_workspace_api::ResourceRef,
    text: std::sync::Arc<String>,
    doc_id: u64,
    version: u64,
    range: Option<Range<usize>>,
    /// Completion: where the word being completed starts, the caret, the
    /// triggering character and (for a resolve request) the item.
    word_start: usize,
    cursor: Option<usize>,
    trigger: Option<String>,
    item: Option<loog_extension_host::WireCompletionItem>,
    item_raw: Option<serde_json::Value>,
}

/// A running task and who it belongs to.
struct TaskRecord {
    extension: String,
    generation: u64,
    /// The number the guest knows it by.
    local: u64,
    root_id: Option<u64>,
    cwd: PathBuf,
}

/// A provider request in flight, with the state it was asked about.
struct ProviderCall {
    extension: String,
    generation: u64,
    provider: String,
    file: FileId,
    stamp: DocumentStamp,
    resource: loog_workspace_api::ResourceRef,
    text: std::sync::Arc<String>,
    doc_id: u64,
    deadline: u64,
    range: Option<Range<usize>>,
    word_start: usize,
    item_raw: Option<serde_json::Value>,
    job: ProviderJob,
    rank: usize,
}

/// Start the extension subsystem and load the packages installed for this user.
pub(crate) fn start(
    state: &crate::app::context::AppContext,
    application: &lgui::ApplicationHandle,
    runtime: &std::sync::Arc<crate::app::runtime::AppRuntime>,
) {
    let Some(root) = crate::infrastructure::language_packs::user_resource_directory("extensions")
    else {
        return;
    };
    let host = match host::ExtensionHost::start(
        state.clone(),
        application.clone(),
        root.join(".cache"),
        runtime.trust().clone(),
        Some(root.join("settings.json")),
    ) {
        Ok(host) => host,
        Err(error) => {
            state.update(|app| {
                app.report_failure(
                    "extensions",
                    "Extensions",
                    "Extensions could not load",
                    error,
                );
            });
            return;
        }
    };
    let mut problems = Vec::new();
    for dir in bundled::directories() {
        if let Err(error) = host.load_package(&dir) {
            problems.push(format!("{}: {error}", dir.display()));
        }
    }
    // The version in use of every installed extension; a turned-off one loads and is stopped below.
    for dir in crate::infrastructure::extensions::state::folders(&root, false) {
        if let Err(error) = host.load_package(&dir) {
            problems.push(format!("{}: {error}", dir.display()));
        }
    }
    state.update(|app| {
        host.restore_disabled(app);
        host.start_language_resources(app);
        host.refresh_settings(app);
    });
    runtime.install_extensions(host);
    if let Some(host) = runtime.extensions() {
        host.restore_resources();
    }
    if !problems.is_empty() {
        state.update(|app| {
            app.report_failure(
                "extensions",
                "Extensions",
                "Some extensions could not load",
                format!("Extensions: {}", problems.join("; ")),
            );
        });
    }
}

/// Logs kept per package for the diagnostics entry (design §8.2).
const LOG_LIMIT: usize = 200;
const RECEIPTS: usize = 256;
const PENDING_COMMANDS: usize = 16;

/// What the caller must do after the service handled something.
// Effects carry bounded jobs by value; avoid a second allocation for each dispatch.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Effect {
    /// An application command an extension called through `loog:commands/registry`.
    HostCommand(crate::features::keys::actions::Action),
    /// Notifications an extension raised or withdrew, in order. `name` is what people
    /// know the extension by; it is the only source label the extension gets.
    Notifications {
        id: String,
        generation: u64,
        name: String,
        requests: Vec<loog_extension_host::NotificationRequest>,
    },
    /// Entries an extension added to or took off the recent list, in order. `version` is
    /// the package version that registered them.
    Recent {
        id: String,
        version: String,
        requests: Vec<loog_extension_host::RecentRequest>,
    },
    /// An extension stopped: what it showed goes with it.
    ClearNotifications {
        id: String,
    },
    ClearLocalDiagnostics {
        source: u64,
    },
    ClearResourceDiagnostics {
        source: u64,
        resource: loog_workspace_api::ResourceRef,
    },
    ResourceWorkspaceEdit {
        owner: loog_workspace_api::Owner,
        ticket: u64,
        title: String,
        edit: crate::features::language_service::reply::WorkspaceEdit,
        stamps: Vec<(loog_workspace_api::ResourceRef, DocumentStamp)>,
    },
    ResourceBookmarks(Vec<loog_workspace_api::session::ResourceBookmark>),
    ResourceRoots(Vec<loog_workspace_api::PresentedRoot>),
    ResourceDelivery(loog_workspace_api::Delivery),
    WorkspaceOperation {
        id: String,
        generation: u64,
        operation: u64,
        action: language::WorkspaceAction,
    },
    ClearUi {
        session: u64,
        owner: String,
    },
    /// What an extension asked of the command palette, in order.
    Palette {
        id: String,
        generation: u64,
        commands: Vec<loog_extension_host::PaletteCommand>,
    },
    StartWatch {
        watch: u64,
        spec: crate::infrastructure::extensions::watches::Spec,
    },
    StopWatch {
        watch: u64,
    },
    StartProcess {
        process: u64,
        spec: crate::infrastructure::extensions::processes::Spec,
    },
    WriteProcess {
        process: u64,
        bytes: Vec<u8>,
    },
    CloseProcess {
        process: u64,
    },
    KillProcess {
        process: u64,
    },
    Submit(Job),
    PublishDiagnostics {
        source: u64,
        resource: loog_workspace_api::ResourceRef,
        stamp: DocumentStamp,
        text: std::sync::Arc<String>,
        items: Vec<crate::features::language_service::diagnostics::Diagnostic>,
    },
    PublishHighlights {
        source: u64,
        resource: loog_workspace_api::ResourceRef,
        stamp: DocumentStamp,
        length: usize,
        items: Vec<crate::features::syntax::TokenSpan>,
    },
    ClearDiagnostics {
        source: u64,
    },
    /// What a service found in a file that is not open; none removes the file.
    PublishFindings {
        source: u64,
        path: PathBuf,
        items: Vec<crate::features::problems::Finding>,
    },
    /// Everything one session of a service found in files that are not open.
    ClearFindings {
        source: u64,
    },
    /// Run these file operations on a background thread, then call `file_ops_done`.
    RunFileOps {
        key: u64,
        ops: Vec<crate::infrastructure::extensions::fileops::Op>,
    },
    /// Files were created, renamed or deleted: the language servers are told.
    FilesChanged(Vec<crate::features::providers::FileChange>),
    /// A save chain ended. `ok` means the files may be written now.
    SaveReady {
        chain: u64,
        ok: bool,
        message: Option<String>,
    },
    StartTask {
        task: u64,
        spec: tasks::Spec,
    },
    CancelTask {
        task: u64,
    },
    /// A completion provider answered (or could not in time: `items` is `None`).
    OfferCompletion {
        file: FileId,
        incarnation: u64,
        word_start: usize,
        source: u64,
        rank: usize,
        items: Option<(Vec<serde_json::Value>, bool)>,
    },
    /// Snippets of a package for the language being completed. Unlike a
    /// provider's answer nothing is awaited, so the session does not count them.
    OfferSnippets {
        file: FileId,
        incarnation: u64,
        word_start: usize,
        source: u64,
        rank: usize,
        items: Vec<serde_json::Value>,
    },
    /// A completion item was resolved by the extension that offered it.
    ResolvedCompletion {
        source: u64,
        raw: serde_json::Value,
        item: serde_json::Value,
    },
    /// A provider answered a language request (`None`: it had nothing, or could
    /// not answer in time). `token` names the request the application waits on.
    LanguageAnswer {
        token: u64,
        answer: Option<LanguageAnswer>,
    },
    LanguageFailure {
        token: u64,
        message: String,
    },
    Toast(String),
    Error(String),
    /// An extension that could not start or stopped on its own. It becomes a
    /// notification of that extension, with its channel in Output one action away; the
    /// cause is already in that channel, so nothing is written to it again.
    Failed {
        id: String,
        title: &'static str,
        text: String,
    },
}

/// What a provider said, as the reply a language server would give.
#[derive(Clone, Debug)]
pub struct LanguageAnswer {
    /// The provider's source id (`EXTERNAL_SOURCE` set) and its declared id.
    pub source: u64,
    pub provider: String,
    pub value: serde_json::Value,
    pub rank: usize,
}

/// A hover, definition, outline, signature or inlay request of the language UI.
#[derive(Clone, Debug)]
pub struct LanguageAsk {
    pub feature: crate::features::language_service::request::Feature,
    pub resource: loog_workspace_api::ResourceRef,
    pub stamp: Stamp,
    /// Byte offsets of the state `stamp` names.
    pub start: usize,
    pub end: usize,
    pub extra: serde_json::Value,
    pub target: Option<u64>,
    pub server: Option<String>,
    pub timeout: Option<std::time::Duration>,
}

/// The kinds of provider that answer a language feature.
fn language_kinds(
    feature: crate::features::language_service::request::Feature,
) -> Option<(WireKind, DeclKind)> {
    use crate::features::language_service::request::Feature;
    Some(match feature {
        Feature::Hover => (WireKind::Hover, DeclKind::Hover),
        Feature::Completion => (WireKind::Completion, DeclKind::Completion),
        Feature::CompletionResolve => (WireKind::CompletionResolve, DeclKind::Completion),
        Feature::Definition
        | Feature::Declaration
        | Feature::TypeDefinition
        | Feature::Implementation => (WireKind::Definition, DeclKind::Definition),
        Feature::DocumentSymbol => (WireKind::DocumentSymbols, DeclKind::DocumentSymbols),
        Feature::SignatureHelp => (WireKind::SignatureHelp, DeclKind::SignatureHelp),
        Feature::InlayHint => (WireKind::InlayHints, DeclKind::InlayHints),
        Feature::CodeAction => (WireKind::CodeActions, DeclKind::CodeActions),
        Feature::CodeActionResolve => (WireKind::CodeActionResolve, DeclKind::CodeActions),
        Feature::References => (WireKind::References, DeclKind::References),
        Feature::WorkspaceSymbol => (WireKind::WorkspaceSymbols, DeclKind::WorkspaceSymbols),
        Feature::DocumentHighlight => (WireKind::DocumentHighlights, DeclKind::DocumentHighlights),
        Feature::PrepareRename => (WireKind::PrepareRename, DeclKind::Rename),
        Feature::Rename => (WireKind::Rename, DeclKind::Rename),
        Feature::FoldingRange => (WireKind::FoldingRanges, DeclKind::FoldingRanges),
        Feature::SelectionRange => (WireKind::SelectionRanges, DeclKind::SelectionRanges),
        Feature::PrepareCallHierarchy | Feature::IncomingCalls | Feature::OutgoingCalls => {
            (WireKind::CallHierarchy, DeclKind::CallHierarchy)
        }
        Feature::PrepareTypeHierarchy | Feature::Supertypes | Feature::Subtypes => {
            (WireKind::TypeHierarchy, DeclKind::TypeHierarchy)
        }
        Feature::CodeLens => (WireKind::CodeLens, DeclKind::CodeLens),
        Feature::CodeLensResolve => (WireKind::CodeLensResolve, DeclKind::CodeLens),
        Feature::Formatting | Feature::RangeFormatting => {
            (WireKind::Formatting, DeclKind::Formatting)
        }
        Feature::OnTypeFormatting => (WireKind::FormatOnType, DeclKind::FormatOnType),
        Feature::ExecuteCommand => (WireKind::ExecuteCommand, DeclKind::ExecuteCommand),
    })
}

/// The target a command call captured when it was triggered.
struct Call {
    extension: String,
    generation: u64,
    /// Snapshot token -> the document and state it was read from.
    snapshots: HashMap<u64, (FileId, DocumentStamp)>,
    budget: CallBudget,
    title: String,
}

/// What one package has been told about one document.
struct Feed {
    stream: DocumentStream,
    path: String,
    language: String,
    variant: Option<String>,
    language_generation: u64,
    version: u64,
    incarnation: u64,
    synchronized: bool,
}

/// Whether a manifest asks for the named event (design §6).
fn wants(manifest: &Manifest, event: &str) -> bool {
    manifest.activation.iter().any(|a| {
        matches!(a, crate::features::extensions::manifest::Activation::Event { name } if name == event)
    })
}

/// The languages a package says it is for: those its providers select and those its
/// document activations name. `None` when it names none, so it is not about any language.
fn language_scope(manifest: &Manifest) -> Option<Vec<&str>> {
    use crate::features::extensions::manifest::Activation;
    let mut languages: Vec<&str> = manifest
        .contributes
        .language_service
        .providers
        .iter()
        .flat_map(|provider| provider.selector.languages.iter().map(String::as_str))
        .collect();
    for activation in &manifest.activation {
        if let Activation::Document { selector } = activation {
            languages.extend(selector.languages.iter().map(String::as_str));
        }
    }
    (!languages.is_empty()).then_some(languages)
}

/// Whether the documents of `language` are the package's business. A package that names
/// no language is about every document, as before.
fn serves(manifest: &Manifest, language: &str) -> bool {
    language_scope(manifest).is_none_or(|languages| languages.contains(&language))
}

fn subscribed(manifest: &Manifest) -> bool {
    manifest.has_behaviour()
        && ["document.open", "document.change", "document.close"]
            .iter()
            .any(|event| wants(manifest, event))
}

fn document_events_of(grants: &Grants, package: &Package) -> bool {
    subscribed(&package.manifest)
        && !matches!(
            package.lifecycle.state(),
            State::Stopped | State::Failed | State::Stopping
        )
        && package
            .manifest
            .capabilities
            .iter()
            .any(|cap| cap == "events")
        && grants.authorize(&package.identity, "events", None).is_ok()
}

const FEED_MAX_EDITS: usize = 4096;
const FEED_MAX_MESSAGES: usize = 64;

pub struct ExtensionService {
    workspace_bookmarks: Vec<loog_workspace_api::session::ResourceBookmark>,
    workspace_bookmarks_dirty: bool,
    pending_workspace_restores: HashMap<String, Vec<loog_workspace_api::session::ResourceBookmark>>,
    /// What the extensions asked to keep for the palette (`loog:palette/retained`), by id; read from
    /// disk the first time the palette needs it.
    retained: retained::Kept,
    /// Palette rows chosen while an extension was starting, handed over once it has.
    pending_palette_entries: HashMap<String, Vec<String>>,
    /// Recent entries chosen while an extension was starting, handed over once it has.
    pending_recent_entries: HashMap<String, Vec<String>>,
    /// The context keys each running extension has set, with the generation that set them.
    context_keys: HashMap<String, (u64, Vec<(String, loog_extension_host::ContextValue)>)>,
    /// Calls between extensions that have not finished, by the number the callee answers with.
    invocations: HashMap<u64, commands::Invocation>,
    next_invocation: u64,
    /// What each running extension offers to run: its sets, and the generation that sent them.
    runnables: HashMap<String, (u64, HashMap<String, Vec<loog_extension_host::RunnableItem>>)>,
    /// Confirmed links waiting for their extension to start, by extension id.
    pending_links: HashMap<String, Vec<links::Waiting>>,
    /// Links handed to an extension that has not answered: the extension and the deadline.
    open_links: HashMap<u64, (String, std::time::Instant)>,
    next_link: u64,
    workspace_router: loog_workspace_api::Router,
    workspace_roots: Vec<loog_workspace_api::PresentedRoot>,
    /// Only consumers that requested discovery receive grant-change notices.
    workspace_consumers: std::collections::BTreeMap<
        loog_workspace_api::Owner,
        Vec<(
            loog_workspace_api::ScopeId,
            Vec<loog_workspace_api::Capability>,
        )>,
    >,
    workspace_budget: loog_extension_host::PublicationBudget,
    packages: HashMap<String, Package>,
    calls: HashMap<u64, Call>,
    grants: Grants,
    next_call: u64,
    next_token: u64,
    limits: EditLimits,
    guest_limits: Limits,
    clock: Box<dyn Fn() -> u64 + Send>,
    cache: PathBuf,
    /// Commands waiting for a cold activation, with what they captured.
    waiting_runs: HashMap<u64, Run>,
    /// Document identities handed to extensions, stable while the document lives.
    seen: HashMap<FileId, u64>,
    resource_documents: resource_documents::Documents,
    resource_configurations: resource_providers::Configurations,
    document_languages: HashMap<PathBuf, String>,
    language_preferences:
        std::collections::BTreeMap<String, crate::features::settings::language::LanguageSetting>,
    next_document: u64,
    settings: SettingSources,
    workspace_settings:
        std::collections::BTreeMap<loog_workspace_api::Owner, workspaces::SettingNotice>,
    provider_calls: HashMap<u64, ProviderCall>,
    position_indices: crate::features::providers::position::IndexCache,
    /// Last document version each (extension, provider, document) was asked about.
    provider_seen: HashMap<(String, String, u64), DocumentStamp>,
    /// Requests waiting for a cold activation to finish.
    queued: Vec<u64>,
    next_request: u64,
    sources: HashMap<(String, String), u64>,
    /// Folders extensions may name, by handle.
    roots: Vec<(u64, PathBuf)>,
    next_root: u64,
    tasks: HashMap<u64, TaskRecord>,
    next_task: u64,
    processes: HashMap<u64, TaskRecord>,
    next_process: u64,
    watches: HashMap<u64, watches::WatchRecord>,
    next_watch: u64,
    ui_events: HashMap<String, (u64, crate::infrastructure::extensions::UiEvents)>,
    ui_session: u64,
    /// What each extension reports about its service, with the generation it came from.
    service_status: HashMap<String, (u64, Vec<loog_extension_host::ServiceReport>)>,
    /// Extensions already woken because they asked to start with the application.
    started: std::collections::HashSet<String>,
    file_jobs: HashMap<u64, files::FileJob>,
    next_file_job: u64,
    saves: HashMap<u64, save::Chain>,
    /// Open save-participant requests and the chain each belongs to.
    save_calls: HashMap<u64, u64>,
    next_save: u64,
    storage_dir: PathBuf,
    trust: Option<std::sync::Arc<crate::infrastructure::extensions::trust_store::TrustStore>>,
    /// Provider request -> the language request it answers.
    language_calls: HashMap<u64, u64>,
    /// Advances whenever the enabled set of package resources may have changed.
    resources_revision: u64,
    last_retired_generation: u64,
}

/// The setting files as last read.
#[derive(Default)]
struct SettingSources {
    user: serde_json::Value,
    project: Option<serde_json::Value>,
    trusted: bool,
}

/// What loading a package needs from the service: the compiled-component cache,
/// the guest limits, the grants and the storage root.
struct LoadEnv<'a> {
    cache: &'a Path,
    limits: Limits,
    grants: &'a Grants,
    storage_dir: &'a Path,
}

/// The job that loads `package` as `generation` of `id`.
fn load_job(id: String, generation: u64, package: &Package, env: &LoadEnv) -> Job {
    Job::Load {
        id,
        generation,
        component: package.read_component(),
        package_dir: package.dir.clone(),
        version: package.manifest.version.clone(),
        cache: env.cache.to_path_buf(),
        limits: env.limits,
        storage: storage_of(env.grants, package)
            .then(|| env.storage_dir.join(&package.manifest.id)),
        files: files_of(env.grants, package),
        domains: domains_of(env.grants, package),
    }
}

/// Whether a package may keep stored values / read files in folders. Both are
/// plain package grants: declared in the manifest and approved by the user.
fn storage_of(grants: &Grants, package: &Package) -> bool {
    package.manifest.capabilities.iter().any(|c| c == "storage")
        && grants.authorize(&package.identity, "storage", None).is_ok()
}

fn files_of(grants: &Grants, package: &Package) -> bool {
    package
        .manifest
        .capabilities
        .iter()
        .any(|c| c == "workspace.files.read")
        && grants
            .authorize(&package.identity, "workspace.files.read", None)
            .is_ok()
}

/// Hosts a package may reach: its declared list, once the user granted `network`.
fn domains_of(grants: &Grants, package: &Package) -> Vec<String> {
    let granted = package.manifest.capabilities.iter().any(|c| c == "network")
        && grants.authorize(&package.identity, "network", None).is_ok();
    match (&package.manifest.network, granted) {
        (Some(network), true) => network.domains.clone(),
        _ => Vec::new(),
    }
}

/// What a person is told when local execution is refused, and how to change it.
fn execution_denial(denial: Denial) -> &'static str {
    match denial {
        Denial::PackageNotGranted => "this extension has not been granted local execution",
        Denial::RootNotTrusted => {
            "the folder is not trusted; trust it when Loog asks, or run workspace.trust_workspace"
        }
        Denial::NoTargetRoot => "a task needs a folder",
    }
}

/// A short stable name for a path: the first bytes of its SHA-256.
fn stable_key(text: &str) -> String {
    use std::fmt::Write;
    let hash = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    hash.as_ref()
        .iter()
        .take(10)
        .fold(String::new(), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

fn fingerprint(edit: &AcceptedEdit) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    edit.title.hash(&mut hasher);
    edit.call.hash(&mut hasher);
    for document in &edit.documents {
        document.snapshot.hash(&mut hasher);
        for text_edit in &document.edits {
            (text_edit.range.start, text_edit.range.end, &text_edit.text).hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn digest(bytes: &[u8]) -> String {
    digest_text(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

fn digest_text(hash: &[u8]) -> String {
    use std::fmt::Write;
    hash.iter().fold(String::from("sha256:"), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod component_file_tests {
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("loog-component-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn streamed_identity_matches_hashing_the_whole_package_in_memory() {
        let directory = temporary("identity");
        let component: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(directory.join("extension.wasm"), &component).unwrap();
        let source = "{\"id\":\"demo\"}";
        let mut whole = ring::digest::Context::new(&ring::digest::SHA256);
        whole.update(source.as_bytes());
        let file = ComponentFile::hash(directory.join("extension.wasm"), &mut whole).unwrap();
        assert_eq!(
            digest_text(whole.finish().as_ref()),
            digest(&[source.as_bytes(), &component].concat())
        );
        assert_eq!(file.read().unwrap(), component);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_changed_or_missing_component_is_refused() {
        let directory = temporary("tamper");
        let path = directory.join("extension.wasm");
        std::fs::write(&path, b"original").unwrap();
        let mut whole = ring::digest::Context::new(&ring::digest::SHA256);
        let file = ComponentFile::hash(path.clone(), &mut whole).unwrap();
        std::fs::write(&path, b"replaced").unwrap();
        assert!(file.read().is_err(), "a swapped file must not load");
        std::fs::remove_file(&path).unwrap();
        assert!(file.read().is_err(), "a missing file must not load");
        let _ = std::fs::remove_dir_all(&directory);
    }
}

mod package;
#[cfg(test)]
mod package_tests;
#[cfg(test)]
pub(crate) mod tests;
pub use self::package::*;
mod ask_helpers;
mod service_impl;
use self::ask_helpers::*;
