//! Wasmtime component host for Loog extensions (design §7, §8).
//!
//! One `Instance` owns one Store. The host drives the guest in short rounds:
//! `dispatch` delivers a batch and must return; host operations are accepted
//! synchronously and complete in a later round. Epoch deadlines bound every
//! round and `StoreLimits` bound guest memory, so a looping or hoarding guest
//! fails its instance instead of the application.
use loog_extension_api::{ErrorKind, ExtensionError};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap};

mod bindings {
    wasmtime::component::bindgen!({
        path: "../../wit/loog-extension",
        world: "extension-workspace",
        additional_derives: [serde::Serialize],
    });
}

pub mod aot;
pub use aot::{CodeSource, LoadedCode};
mod completion_batch;
mod documents;
mod processes;
pub mod workspace;
pub use bindings::loog::extension::types::DocumentSnapshot;
pub use documents::DocumentView;
pub use processes::ProcessControl;
mod watches;
pub use bindings::loog::extension::types::{
    FileChange, FileChangeKind, FileChanged, WatchFailure, WatchRequest,
};
pub use watches::WatchControl;
mod deeplink;
mod findings;
mod notify;
pub use bindings::loog::notify::notifications::{
    Action as NotificationAction, Notification as ExtensionNotification,
    Progress as NotificationProgress, Severity as NotificationSeverity,
};
pub use deeplink::{
    Completion as LinkCompletion, Formatter as LinkFormatter, within_limits as link_within_limits,
};
pub use notify::Request as NotificationRequest;
mod recent;
pub use bindings::loog::recent::entries::{Entry as RecentEntryWords, Event as RecentEvent};
pub use recent::Request as RecentRequest;
mod palette;
pub use bindings::loog::palette::picker::{
    Accepted as PaletteAccepted, Activity as PaletteActivity, Choice as PaletteChoice,
    Entry as PaletteEntry, Event as PaletteEvent, Icon as PaletteIcon, Input as PaletteInput,
    Mode as PaletteMode, Picked as PaletteFilePicked, Trigger as PaletteTrigger,
    View as PaletteView,
};
pub use palette::Command as PaletteCommand;
mod context;
mod publication_budget;
mod service;
pub mod when;
pub use bindings::loog::service::findings::{
    Encoding as FindingEncoding, Finding, Position as FindingPosition,
};
pub use findings::{FileFindings, FindingChanges};
pub use when::{Value as ContextValue, When};
mod ui;
pub use bindings::loog::extension::types::{
    UiDescription, UiEvent, UiEventPayload, UiKind, UiParent,
};
pub use bindings::loog::service::status::{Report as ServiceReport, State as ServiceState};
pub use bindings::loog::ui::cursor::Style as UiCursor;
pub use bindings::loog::ui::motion::{
    Animation as MotionAnimation, Direction as MotionDirection, Easing as MotionEasing,
    Keyframe as MotionKeyframe, Property as MotionProperty, Smoothing as MotionSmoothing,
    Track as MotionTrack,
};
pub use bindings::loog::ui::rows::{Event as RowsEvent, Spec as UiRows};
pub use bindings::loog::ui::scroll::Spec as UiScroll;
mod canvas_events;
mod commands;
mod hook_events;
mod runnables;
mod selection;
mod writes;
pub use bindings::loog::editor::selection::{Caret as WriteCaret, Range as WriteRange};
pub use bindings::loog::editor::write::{
    Action as WriteAction, Applied as WriteApplied, Change as WriteChange, Edit as WriteEdit, Group as WriteGroup,
    Outcome as WriteOutcome, Rejection as WriteRejection, Request as WriteRequest,
    Status as WriteStatus, Reveal as WriteReveal,
};
pub use bindings::loog::editor::selection::Event as SelectionEvent;
pub use bindings::loog::ui::canvas::{
    Button as CanvasButton, Event as CanvasEvent, Phase as CanvasPhase,
};
pub use commands::{CommandDelivery, CommandRequest};
pub use runnables::{RunnableChange, RunnableItem};
mod component_events;
pub mod components;
mod list_events;
pub use bindings::loog::ui::components::Event as ComponentEvent;
pub use bindings::loog::ui::controls::{
    ButtonRole as ControlButton, CheckState as ControlCheck, Control as UiControl,
    Role as ControlRole,
};
pub use bindings::loog::ui::shared::Contribution as UiContribution;
pub use bindings::loog::ui::style::{
    Align as StyleAlign, Color as StyleColor, ColorRole as StyleColorRole, Colors as StyleColors,
    Family as StyleFamily, Justify as StyleJustify, Layout as StyleLayout, Style as UiStyle,
    TextSize as StyleTextSize, TextStyle as StyleText, Weight as StyleWeight,
};
pub use bindings::loog::ui::tree::{
    Placement as UiPlacement, Relation as UiRelation, Target as UiTarget,
};
pub use ui::UiMotion;

// COMPAT(base-extension-world): Keep optional UI properties outside the original WIT
// ui-node record so installed base/tree components retain their ABI. New components
// use independent loog:ui interfaces. Revisit this split
// only when the base 0.1.0 ABI is retired; no removal version has been scheduled.
#[derive(Clone, Debug, serde::Serialize)]
pub struct UiNode {
    pub node: u64,
    pub parent: UiParent,
    pub description: UiDescription,
    pub placement: Option<UiPlacement>,
    /// What the extension asked the host to move, turn, scale or fade; separate from the
    /// description for the same reason as `placement`.
    pub motion: UiMotion,
    pub shared: Option<UiContribution>,
    pub cursor: Option<UiCursor>,
    /// Layout, text and color beyond the description, from `loog:ui/style`.
    pub style: Option<UiStyle>,
    /// The application control the node is drawn as, from `loog:ui/controls`.
    pub control: Option<UiControl>,
    /// The application component the node is drawn as, from `loog:ui/components`.
    pub component: Option<std::sync::Arc<components::Component>>,
    /// The length of the component's description, against the tree's budget.
    pub component_bytes: usize,
    /// Set when the node is a windowed list, from `loog:ui/rows`.
    pub rows: Option<UiRows>,
    /// Which row of its parent list this node is.
    pub row: Option<u32>,
    /// Set when the node scrolls its children, from `loog:ui/scroll`.
    pub scroll: Option<UiScroll>,
    /// Set when the node is a canvas, from `loog:ui/canvas`.
    pub canvas: Option<UiCanvas>,
}
pub use publication_budget::{Budget as PublicationBudget, Credit as PublicationCredit};

pub use bindings::loog::extension::types::ProviderConfiguration;
pub use bindings::loog::extension::types::WorkspaceChange;
pub use bindings::loog::extension::types::WorkspaceFileChange;
pub use bindings::loog::extension::types::WorkspaceOperation;
pub use bindings::loog::extension::types::{
    ApplyEditRequest, ByteRange, CommandContext, CommittedReceipt, Completion, DocumentChange,
    DocumentEdits, DocumentRef, ErrorKind as WitErrorKind, HostError, Inbound, OutputChannel,
    ProcessExit, ProcessFraming, ProcessOutput, ProcessRequest, ProcessWritable, ProviderCommand,
    ProviderCommandCall, ProviderKind, ProviderRequest, RootRef, RoundStatus, Selection, TaskExit,
    TaskOutput, TaskRequest, TextEdit,
};
pub use bindings::loog::extension::types::{
    ColumnUnit, FileLocation, FileRange, HierarchyItem as WireHierarchyItem,
    LanguageAnswer as WireLanguageAnswer, ProviderContext, ProviderMode,
    WorkspaceEdit as WireWorkspaceEdit,
};
pub use bindings::loog::extension::types::{
    SelectionRange as WireSelectionRange, SignatureEntry, SignatureParameter, SignatureSet,
    TextPosition,
};
use bindings::loog::extension::{host, types};

/// Resource limits of one instance.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Total linear memory the guest may hold.
    pub memory_bytes: usize,
    /// Wall-clock budget of one `dispatch` round, in epoch ticks.
    pub round_ticks: u64,
    pub instances: usize,
    pub memories: usize,
    pub tables: usize,
    /// Operations accepted but not yet completed.
    pub pending_operations: usize,
    /// Tasks one instance may have running at once.
    pub tasks: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_bytes: 256 * 1024 * 1024,
            round_ticks: 20,
            instances: 8,
            memories: 4,
            tables: 8,
            pending_operations: 64,
            tasks: 4,
        }
    }
}

/// An operation the guest asked for; the application decides its outcome.
#[derive(Clone, Debug)]
pub struct AcceptedEdit {
    pub operation: u64,
    pub title: String,
    pub call: u64,
    pub sequence: u64,
    pub edit_count: usize,
    pub selection_precondition: Option<u64>,
    pub documents: Vec<DocumentEdits>,
}

pub use bindings::loog::extension::types::CompletionItem as WireCompletionItem;
pub use bindings::loog::extension::types::Diagnostic as WireDiagnostic;
pub use bindings::loog::extension::types::{
    CodeAction as WireCodeAction, DocumentSymbol as WireSymbol, HoverAnswer as WireHover,
    InlayHint as WireInlayHint, Location as WireLocation, SignatureAnswer as WireSignature,
};
pub use bindings::loog::extension::types::{FileContent, HttpResponse, StorageScope};

/// An answer a provider gave, in the order it was given.
#[derive(Clone, Debug, serde::Serialize)]
pub enum Provided {
    Language {
        request: u64,
        answer: WireLanguageAnswer,
    },
    Diagnostics {
        request: u64,
        items: Vec<WireDiagnostic>,
    },
    Edits {
        request: u64,
        edits: Vec<TextEdit>,
    },
    Completions {
        request: u64,
        items: Vec<WireCompletionItem>,
        incomplete: bool,
    },
    Hover {
        request: u64,
        answer: Option<WireHover>,
    },
    Locations {
        request: u64,
        items: Vec<WireLocation>,
    },
    Symbols {
        request: u64,
        items: Vec<WireSymbol>,
    },
    Signature {
        request: u64,
        answer: Option<WireSignature>,
    },
    InlayHints {
        request: u64,
        items: Vec<WireInlayHint>,
    },
    CodeActions {
        request: u64,
        items: Vec<WireCodeAction>,
    },
}

impl Provided {
    /// The request this answers.
    pub fn request(&self) -> u64 {
        match self {
            Self::Language { request, .. }
            | Self::Diagnostics { request, .. }
            | Self::Edits { request, .. }
            | Self::Completions { request, .. }
            | Self::Hover { request, .. }
            | Self::Locations { request, .. }
            | Self::Symbols { request, .. }
            | Self::Signature { request, .. }
            | Self::InlayHints { request, .. }
            | Self::CodeActions { request, .. } => *request,
        }
    }
}

/// Findings a guest pushed for one state of a file.
#[derive(Clone, Debug)]
pub struct PublishedDiagnostics {
    _credit: publication_budget::Credit,
    pub provider: String,
    pub path: String,
    pub version: u64,
    pub items: Vec<WireDiagnostic>,
}

/// A task the guest asked to start; the host numbers it, the application decides.
#[derive(Clone, Debug)]
pub struct StartedTask {
    pub task: u64,
    pub request: TaskRequest,
}

/// Where an extension's stored values live. The host enforces the limits;
/// a port only reads and writes whole scopes.
pub trait StoragePort: Send {
    fn load(&mut self, scope: &str) -> BTreeMap<String, String>;
    fn save(&mut self, scope: &str, values: &BTreeMap<String, String>) -> Result<(), String>;
}

/// Bounded access to files inside a folder. Implementations must keep every
/// path inside `root` after resolving links.
pub trait FilePort: Send {
    fn read(
        &self,
        root: &std::path::Path,
        relative: &str,
        max: usize,
    ) -> Result<(String, bool), ExtensionError>;
    fn find(
        &self,
        root: &std::path::Path,
        pattern: &str,
        limit: usize,
    ) -> Result<Vec<String>, ExtensionError>;
}

/// A bounded HTTP client. The port decides which hosts are reachable.
pub trait HttpPort: Send {
    fn get(&self, url: &str, max: usize) -> Result<HttpResponse, ExtensionError>;
}

/// Limits of one storage scope of one extension.
pub mod storage_limits {
    pub const KEY: usize = 256;
    pub const VALUE: usize = 64 * 1024;
    pub const KEYS: usize = 256;
    pub const TOTAL: usize = 512 * 1024;
}

/// Most bytes one `http-get` returns, whatever was asked.
pub const MAX_HTTP_BODY: usize = 2 * 1024 * 1024;

/// Most bytes one `read-file` returns, whatever was asked.
pub const MAX_READ: usize = 4 * 1024 * 1024;
/// Most paths one `find-files` returns.
pub const MAX_FOUND: usize = 1000;

pub use bindings::loog::extension::types::{CreateOp, DeleteOp, FileOp, FileOpsRequest, RenameOp};

/// File operations the guest asked for; the application decides and runs them.
#[derive(Clone, Debug)]
pub struct StartedFileOps {
    pub operation: u64,
    pub request: FileOpsRequest,
}

mod host_state;
#[cfg(test)]
mod timer_tests;
pub use self::host_state::*;
mod host_impl;
mod runtime;
mod wit_hosts;
pub use self::runtime::*;

/// A pixel surface an extension draws, as the host keeps it.
#[derive(Clone, Debug, serde::Serialize)]
pub struct UiCanvas {
    pub width: u32,
    pub height: u32,
    /// Counts the frames presented, so a changed frame is told from an unchanged one
    /// without comparing pixels.
    pub revision: u64,
    /// Premultiplied BGRA, `width * height * 4` bytes, once the extension has drawn.
    #[serde(skip)]
    pub frame: Option<std::sync::Arc<[u8]>>,
}
