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
use crate::infrastructure::extensions::{Event, Job, Outcome, Run};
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
mod packages;
mod processes;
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
            state.update(|app| app.show_error(error));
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
        state.update(|app| app.show_error(format!("Extensions: {}", problems.join("; "))));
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

/// Data resources of a package after each one was checked on its own. A bad
/// resource is dropped without touching the others or the behaviour (design §6.6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Accepted {
    pub languages: Vec<String>,
    pub themes: Vec<String>,
    pub highlight: Vec<String>,
    pub snippets: Vec<String>,
    /// `(resource id, why it was rejected)`
    pub rejected: Vec<(String, String)>,
}

/// Check a data resource: inside the package after resolving links, readable,
/// and valid JSON. Contents are checked again by the subsystem that loads them.
fn read_resource(dir: &Path, path: &str) -> Result<String, String> {
    let base = dir.canonicalize().map_err(|e| e.to_string())?;
    let file = dir
        .join(path)
        .canonicalize()
        .map_err(|_| "the file does not exist".to_owned())?;
    if !file.starts_with(&base) {
        return Err("the file is outside the package".to_owned());
    }
    if std::fs::metadata(&file).map_err(|e| e.to_string())?.len() > MAX_RESOURCE_BYTES {
        return Err("the file is too large".to_owned());
    }
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    serde_json::from_str::<serde_json::Value>(&text).map_err(|e| format!("invalid JSON: {e}"))?;
    Ok(text)
}

/// Largest data resource a package may contribute.
const MAX_RESOURCE_BYTES: u64 = 1024 * 1024;

/// A theme a package contributes: id, name and the finished palette.
pub(crate) type PackageTheme = (String, String, crate::ui::theme::Palette);

/// Check every data resource on its own. Themes are read completely, so one that
/// names a color wrongly is rejected here with the reason rather than drawn wrong.
fn accept_resources(
    dir: &Path,
    manifest: &Manifest,
) -> (Accepted, Vec<PackageTheme>, Vec<PackageSnippets>) {
    let mut accepted = Accepted::default();
    let mut themes = Vec::new();
    let mut snippets = Vec::new();
    let c = &manifest.contributes;
    for resource in &c.themes {
        match read_resource(dir, &resource.path)
            .and_then(|text| crate::ui::theme_package::parse(&text))
        {
            Ok(parsed) => {
                accepted.themes.push(resource.id.clone());
                let name = if parsed.name.is_empty() {
                    resource.id.clone()
                } else {
                    parsed.name
                };
                themes.push((resource.id.clone(), name, parsed.palette));
            }
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    for resource in &c.snippets {
        match read_resource(dir, &resource.path)
            .and_then(|text| crate::features::extensions::snippets::parse(&text))
        {
            Ok(file) => {
                accepted.snippets.push(resource.id.clone());
                snippets.push((resource.id.clone(), file));
            }
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    for resource in &c.languages {
        match crate::infrastructure::language_packs::check_extension_identity(dir, &resource.path) {
            Ok(()) => accepted.languages.push(resource.id.clone()),
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    for resource in &c.highlight {
        // A highlight resource is a language pack; live discovery loads it
        // (design §6.6.1), so it is held to the rules of a pack here.
        match crate::infrastructure::language_packs::check_extension_pack(dir, &resource.path) {
            Ok(()) => accepted.highlight.push(resource.id.clone()),
            Err(reason) => accepted.rejected.push((resource.id.clone(), reason)),
        }
    }
    (accepted, themes, snippets)
}

/// A snippet file a package contributes, under its resource id.
pub(crate) type PackageSnippets = (String, crate::features::extensions::snippets::File);

pub struct Package {
    pub manifest: Manifest,
    pub icon: Option<std::sync::Arc<crate::infrastructure::extensions::icon::Icon>>,
    pub readme: Option<crate::features::markdown::content::Markup>,
    pub changelog: Option<crate::features::markdown::content::Markup>,
    pub resources: Accepted,
    disabled: bool,
    resource_revision: u64,
    /// The accepted themes, ready to draw with.
    themes: Vec<PackageTheme>,
    /// The accepted snippet files.
    snippets: Vec<PackageSnippets>,
    feeds: HashMap<u64, Feed>,
    document_views: HashMap<u64, documents::ViewStamp>,
    documents_initialized: bool,
    provider_configurations: HashMap<String, loog_extension_host::ProviderConfiguration>,
    provider_revision: u64,
    pending_saved: HashMap<FileId, crate::domain::document::SaveSnapshot>,
    pending_files: Vec<loog_extension_host::WorkspaceFileChange>,
    /// Resolved setting values (JSON text per key) and what could not be used.
    resolved: crate::features::extensions::settings::Resolved,
    pub dir: PathBuf,
    pub identity: PackageIdentity,
    pub lifecycle: Lifecycle,
    ledger: OperationLedger,
    pending: PendingTriggers,
    pub logs: Vec<(u8, String)>,
    pub last_error: Option<String>,
    /// Where the WebAssembly component is on disk. Not held in memory until it activates.
    component: Option<ComponentFile>,
    code_source: Option<loog_extension_host::CodeSource>,
}

impl Package {
    /// Whether it ships with Loog rather than being installed by the user.
    pub fn is_bundled(&self) -> bool {
        bundled::is_bundled(&self.dir)
    }
}

pub struct ExtensionService {
    workspace_bookmarks: Vec<loog_workspace_api::session::ResourceBookmark>,
    workspace_bookmarks_dirty: bool,
    pending_workspace_restores: HashMap<String, Vec<loog_workspace_api::session::ResourceBookmark>>,
    /// What the extensions asked to keep for the palette (`loog:palette/retained`), by id; read from
    /// disk the first time the palette needs it.
    retained: retained::Kept,
    /// Palette rows chosen while an extension was starting, handed over once it has.
    pending_palette_entries: HashMap<String, Vec<String>>,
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
            "the folder is not trusted; trust it when Loog asks, or run workspace::TrustWorkspace"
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

/// A package's component file and the SHA-256 it had when the package was read.
#[derive(Clone, Debug)]
pub(crate) struct ComponentFile {
    path: PathBuf,
    sha256: Vec<u8>,
}

impl ComponentFile {
    /// Hash `path` in chunks, feeding the same bytes to `whole`, without keeping them.
    fn hash(path: PathBuf, whole: &mut ring::digest::Context) -> std::io::Result<Self> {
        use std::io::Read;
        let mut file = std::fs::File::open(&path)?;
        let mut own = ring::digest::Context::new(&ring::digest::SHA256);
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let read = file.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            own.update(&chunk[..read]);
            whole.update(&chunk[..read]);
        }
        Ok(Self {
            path,
            sha256: own.finish().as_ref().to_vec(),
        })
    }
}

impl ComponentFile {
    /// Reads the component now, refusing a file that is no longer the one the package was
    /// trusted as.
    fn read(&self) -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(&self.path).map_err(|error| error.to_string())?;
        if ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref() != self.sha256.as_slice() {
            return Err("the component changed on disk since the package was read".to_owned());
        }
        Ok(bytes)
    }
}

impl Package {
    /// The component bytes, read now. Empty when there is none, or when the file is gone or no
    /// longer the one the package was trusted as; loading empty bytes then fails visibly.
    fn read_component(&self) -> Vec<u8> {
        let Some(file) = &self.component else {
            return Vec::new();
        };
        file.read().unwrap_or_else(|error| {
            eprintln!("{}: {error}", file.path.display());
            Vec::new()
        })
    }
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
    fn start_command(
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
    fn calls_run_store(&mut self, call: u64, run: Run) {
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

    fn edit_requested(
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
    fn diagnostics_published(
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

fn denied<T>(kind: ErrorKind, message: &str) -> Result<T, ExtensionError> {
    Err(ExtensionError::new(kind, message))
}

/// Rejects a task whose program, arguments or environment are malformed or not allowed.
fn validate_task_request(request: &loog_extension_host::TaskRequest) -> Result<(), ExtensionError> {
    let program = request.program.trim();
    let bad_text = |text: &str| text.contains('\0');
    if program.is_empty() || program.len() > 1024 || bad_text(program) {
        return denied(ErrorKind::InvalidEdit, "the program name is not valid");
    }
    if request.args.len() > 128 || request.args.iter().any(|a| a.len() > 8192 || bad_text(a)) {
        return denied(ErrorKind::LimitExceeded, "too many or too long arguments");
    }
    for (name, value) in &request.env {
        if !tasks::SETTABLE.contains(&name.as_str()) || value.len() > 1024 || bad_text(value) {
            return denied(
                ErrorKind::PermissionDenied,
                "that environment variable is not allowed",
            );
        }
    }
    Ok(())
}

/// What to report for an edit whose sequence number was already seen: the
/// recorded outcome, never a second run.
fn duplicate_outcome(state: loog_extension_api::ledger::OperationState) -> Outcome {
    use loog_extension_api::ledger::OperationState as S;
    match state {
        S::Committed {
            transaction,
            version,
        }
        | S::Settled {
            transaction: Some(transaction),
            version,
        } => Outcome::Committed {
            transaction,
            version,
        },
        other => Outcome::Failed(ExtensionError::new(
            ErrorKind::Conflict,
            format!("the request is still {other:?}"),
        )),
    }
}

/// The document changes of `edit`, each against a snapshot this call was given.
fn edit_documents(call: &Call, edit: &AcceptedEdit) -> Result<Vec<DocumentChange>, ExtensionError> {
    let mut documents = Vec::new();
    for document in &edit.documents {
        let Some((file, stamp)) = call.snapshots.get(&document.snapshot).copied() else {
            return Err(ExtensionError::new(
                ErrorKind::ExpiredHandle,
                "the snapshot does not belong to this call",
            ));
        };
        documents.push(DocumentChange {
            file,
            stamp,
            edits: document
                .edits
                .iter()
                .map(|e| (e.range.start as usize..e.range.end as usize, e.text.clone()))
                .collect(),
        });
    }
    Ok(documents)
}

/// Drains the feeds of an active package into messages and the references they
/// concern, keeping only the deliveries the package subscribed to. Feeds of
/// closed documents are dropped.
fn drain_active_feeds(
    package: &mut Package,
    ids: &[u64],
    relevant: &impl Fn(&Delivery) -> bool,
) -> (Vec<Inbound>, Vec<DocumentRef>) {
    let mut messages = Vec::new();
    let mut references = Vec::new();
    let mut finished = Vec::new();
    let mut keys: Vec<u64> = package.feeds.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        let feed = package.feeds.get_mut(&key).expect("key exists");
        let drained = feed.stream.drain();
        let closed = drained.iter().any(|d| matches!(d, Delivery::Closed { .. }));
        for delivery in drained.into_iter().filter(|d| relevant(d)) {
            let reference = |lifecycle: u64, version: u64| DocumentRef {
                document: key,
                lifecycle,
                path: feed.path.clone(),
                language: feed.language.clone(),
                variant: feed.variant.clone(),
                version,
            };
            references.push(reference(feed.stream.lifecycle(), feed.version));
            messages.push(match delivery {
                Delivery::Opened { lifecycle, version } => {
                    Inbound::DocumentOpened(reference(lifecycle, version))
                }
                Delivery::Changed {
                    lifecycle,
                    from,
                    to,
                    edits,
                } => Inbound::DocumentChanged(WireChange {
                    document: key,
                    lifecycle,
                    from_version: from,
                    to_version: to,
                    edits: edits as u32,
                }),
                Delivery::ResyncRequired { lifecycle, version } => {
                    Inbound::DocumentResync(reference(lifecycle, version))
                }
                Delivery::Closed { lifecycle } => {
                    Inbound::DocumentClosed(reference(lifecycle, feed.version))
                }
            });
        }
        if closed && !ids.contains(&key) {
            finished.push(key);
        }
    }
    for key in finished {
        package.feeds.remove(&key);
    }
    (messages, references)
}

/// Whether the document still matches what `call` asked about: the same text
/// state, or for completions and commands only the same life of the document.
fn call_fits_document(app: &AppState, call: &ProviderCall) -> bool {
    let current = app
        .workspace
        .documents
        .get(&call.file)
        .filter(|document| document.meta.resource == call.resource)
        .map(|d| d.stamp(call.file));
    let completion = matches!(
        call.job.kind,
        WireKind::Completion | WireKind::CompletionResolve
    );
    if matches!(call.job.kind, WireKind::ExecuteCommand) {
        current.is_some_and(|stamp| {
            stamp.incarnation == call.stamp.incarnation
                && stamp.language_generation == call.stamp.language_generation
        })
    } else if completion {
        current.is_some_and(|stamp| stamp.incarnation == call.stamp.incarnation)
    } else {
        current == Some(call.stamp)
    }
}

/// The request sent to a provider for `target`.
/// The numbers a provider request is known by: its request id and its cancellation token.
struct Ticket {
    request: u64,
    token: u64,
}

fn provider_job(
    ticket: Ticket,
    provider: &str,
    kind: WireKind,
    target: &Target,
    resource: Option<loog_workspace_api::session::DocumentResource>,
    context: Option<loog_extension_host::ProviderContext>,
    timeout_ms: u64,
) -> ProviderJob {
    let Ticket { request, token } = ticket;
    ProviderJob {
        request,
        provider: provider.to_owned(),
        kind,
        token,
        text: target.text.clone(),
        document: target.doc_id,
        resource,
        version: target.version,
        range: target.range.clone(),
        cursor: target.cursor,
        trigger: target.trigger.clone(),
        item: target.item.clone(),
        context,
        timeout_ms,
    }
}

/// The resource descriptor of a target in an environment, when the document
/// is known and the provider is bound to this extension.
fn bound_resource(
    documents: &mut resource_documents::Documents,
    owner: &str,
    provider: &str,
    generation: u64,
    target: &Target,
) -> Option<loog_workspace_api::session::DocumentResource> {
    let descriptor = documents.request(target.file, target.stamp)?;
    documents
        .bound(
            &loog_workspace_api::Owner {
                id: owner.into(),
                generation,
            },
            provider,
        )
        .then_some(descriptor)
}

/// How long a provider may take for `kind` when the caller set no limit.
fn default_deadline_ms(kind: &WireKind) -> u64 {
    if matches!(
        kind,
        WireKind::Formatting | WireKind::Save | WireKind::Highlights
    ) {
        FORMAT_DEADLINE_MS
    } else {
        PROVIDER_DEADLINE_MS
    }
}

/// The places a provider reported, in the shape the language formatters take.
fn location_places(
    items: Vec<loog_extension_host::WireLocation>,
) -> Vec<providers::language::Place> {
    items
        .into_iter()
        .map(|l| providers::language::Place {
            path: l.path,
            line: l.line,
            column: l.column,
        })
        .collect()
}

/// The byte range a range-shaped language request covers, clamped to the text.
fn language_range(ask: &LanguageAsk, length: usize) -> Option<Range<usize>> {
    use crate::features::language_service::request::Feature;
    match ask.feature {
        Feature::InlayHint | Feature::CodeAction | Feature::RangeFormatting => {
            let (start, end) = (ask.start.min(length), ask.end.min(length));
            Some(start.min(end)..start.max(end))
        }
        _ => None,
    }
}

/// How long a provider may take to answer `ask`, in milliseconds.
fn ask_timeout_ms(ask: &LanguageAsk) -> u64 {
    ask.timeout
        .unwrap_or(crate::features::providers::DEFAULT_TIMEOUT)
        .as_millis()
        .min(u64::MAX as u128) as u64
}

#[cfg(test)]
mod package_tests;
#[cfg(test)]
pub(crate) mod tests;
/// The JSON value of a list-shaped provider answer (locations, symbols, signature,
/// inlay hints, code actions) and how many entries were dropped; `None` for any other answer.
fn language_list_value(
    call: &ProviderCall,
    answer: Provided,
) -> Option<(serde_json::Value, usize)> {
    use providers::language as lang;
    let text = call.text.as_str();
    Some(match answer {
        Provided::Locations { items, .. } => {
            let places = location_places(items);
            // COMPAT(native-location-answers): Base location strings are local
            // paths. Resource locations need the resource answer interface;
            // retain this guard while the base ABI exists. No removal is scheduled.
            let base = call
                .resource
                .local_path()?
                .parent()
                .map(PathBuf::from)
                .unwrap_or_default();
            lang::locations(&base, &places)
        }
        Provided::Symbols { items, .. } => {
            let deprecated = items
                .iter()
                .map(|item| item.deprecated.unwrap_or(false))
                .collect::<Vec<_>>();
            let symbols: Vec<lang::Symbol> = items
                .into_iter()
                .map(|s| lang::Symbol {
                    name: s.name,
                    detail: s.detail,
                    kind: s.kind,
                    range: (s.range.start as usize, s.range.end as usize),
                    selection: (s.selection.start as usize, s.selection.end as usize),
                    parent: s.parent.map(|p| p as usize),
                })
                .collect();
            lang::symbols_with_deprecated(text, &symbols, &deprecated)
        }
        Provided::Signature { answer, .. } => {
            let answer = answer?;
            (
                lang::signature(&lang::Signature {
                    label: answer.label,
                    documentation: answer.documentation,
                    parameters: answer
                        .parameters
                        .into_iter()
                        .map(|p| (p.label, p.documentation))
                        .collect(),
                    active: answer.active_parameter,
                })?,
                0,
            )
        }
        Provided::InlayHints { items, .. } => {
            let hints: Vec<lang::Hint> = items
                .into_iter()
                .filter(|h| {
                    call.range.as_ref().is_none_or(|range| {
                        range.contains(&(h.offset as usize)) || range.end == h.offset as usize
                    })
                })
                .map(|h| lang::Hint {
                    offset: h.offset as usize,
                    label: h.label,
                    kind: h.kind,
                    padding_left: h.padding_left,
                    padding_right: h.padding_right,
                    tooltip: h.tooltip,
                })
                .collect();
            lang::hints(text, &hints)
        }
        Provided::CodeActions { items, .. } => {
            let actions: Vec<lang::Action> = items
                .into_iter()
                .map(|a| lang::Action {
                    title: a.title,
                    kind: a.kind,
                    preferred: a.preferred,
                    edits: a
                        .edits
                        .into_iter()
                        .map(|e| (e.range.start as usize, e.range.end as usize, e.text))
                        .collect(),
                })
                .collect();
            let uri =
                crate::features::language_service::uri::file_uri(call.resource.local_path()?)?;
            lang::code_actions(text, &uri, &actions)
        }
        _ => return None,
    })
}
