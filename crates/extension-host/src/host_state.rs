//! The per-instance host state and its launch validation.

use super::*;

/// State behind the host imports.
pub struct HostState {
    pub(super) workspace: workspace::Mailbox,
    pub(super) clock_origin: std::time::Instant,
    pub(super) timers: BTreeMap<u64, std::time::Instant>,
    pub(super) next_timer: u64,
    pub(super) processes: processes::Processes,
    pub(super) watches: watches::Watches,
    pub(super) ui: ui::Tree,
    pub(super) service: service::Reports,
    pub(super) context: context::Keys,
    pub(super) row_events: list_events::Events,
    pub(super) component_events: component_events::Events,
    pub(super) canvas_events: canvas_events::Events,
    pub(super) selections: selection::Selections,
    pub(super) hook_events: hook_events::Events,
    pub(super) writes: crate::writes::Writes,
    pub(super) commands: commands::Commands,
    pub(super) runnables: runnables::Runnables,
    pub(super) palette: palette::Palette,
    pub(super) links: deeplink::Links,
    pub(super) notifications: notify::Notifications,
    pub(super) recents: recent::Recents,
    pub(super) findings: findings::Findings,
    pub(super) documents: Option<documents::Documents>,
    pub(super) limits: StoreLimits,
    pub(super) pending_limit: usize,
    pub(super) next_operation: u64,
    pub(super) snapshots: BTreeMap<u64, Arc<String>>,
    pub(super) outstanding: usize,
    pub(super) settings: BTreeMap<String, String>,
    pub(super) provided: Vec<Provided>,
    pub(super) provided_bytes: usize,
    pub(super) provider_configurations: BTreeMap<String, ProviderConfiguration>,
    pub(super) roots: Vec<RootRef>,
    pub(super) next_task: u64,
    pub(super) started_tasks: Vec<StartedTask>,
    pub(super) started_file_ops: Vec<StartedFileOps>,
    pub(super) workspace_operations: Vec<(u64, WorkspaceOperation)>,
    pub(super) workspace_operation_bytes: usize,
    pub(super) cancelled_tasks: Vec<u64>,
    pub(super) live_tasks: usize,
    pub(super) task_limit: usize,
    pub(super) published: Vec<PublishedDiagnostics>,
    pub(super) publication_budget: publication_budget::Budget,
    /// Open save-participant requests. While any is open the instance may
    /// read but not cause side effects (design §6.5).
    pub(super) save_requests: std::collections::BTreeSet<u64>,
    pub(super) storage: Option<Box<dyn StoragePort>>,
    pub(super) files: Option<Box<dyn FilePort>>,
    pub(super) http: Option<Box<dyn HttpPort>>,
    pub(super) scopes: BTreeMap<String, BTreeMap<String, String>>,
    pub(super) root_paths: BTreeMap<u64, std::path::PathBuf>,
    pub(super) root_keys: BTreeMap<u64, String>,
    pub(super) workspace_key: String,
    pub accepted: Vec<AcceptedEdit>,
    pub cancelled: Vec<u64>,
    pub logs: Vec<(u8, String)>,
}

impl HostState {
    pub fn timer_wait(&self) -> Option<Duration> {
        let now = std::time::Instant::now();
        self.timers
            .values()
            .map(|deadline| deadline.saturating_duration_since(now))
            .min()
    }
    /// Queue an answer for the application, within the unconsumed-answer limit.
    pub(super) fn push_provided(&mut self, answer: Provided) -> Result<(), HostError> {
        if self.provided.len() >= self.pending_limit {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "too many unconsumed provider answers",
            ));
        }
        // Count a closed serialization without allocating it. This includes
        // empty records and metadata but avoids Debug's per-character formatting
        // on large interactive answers. Stop at the same shared byte budget.
        struct Counter {
            bytes: usize,
            remaining: usize,
        }
        impl std::io::Write for Counter {
            fn write(&mut self, value: &[u8]) -> std::io::Result<usize> {
                if value.len() > self.remaining {
                    return Err(std::io::Error::other("provider answer budget exceeded"));
                }
                self.bytes += value.len();
                self.remaining -= value.len();
                Ok(value.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut count = Counter {
            bytes: 0,
            remaining: (32 * 1024 * 1024usize).saturating_sub(self.provided_bytes),
        };
        if serde_json::to_writer(&mut count, &answer).is_err() {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "unconsumed provider answer budget exceeded",
            ));
        }
        self.provided_bytes += count.bytes;
        self.provided.push(answer);
        Ok(())
    }

    /// Refuse an import that causes a side effect while a save participant runs.
    pub(super) fn unrestricted(&self, what: &str) -> Result<(), HostError> {
        if self.save_requests.is_empty() {
            Ok(())
        } else {
            Err(host_error(
                ErrorKind::PermissionDenied,
                &format!("{what} is not allowed while a save participant runs"),
            ))
        }
    }

    pub(super) fn scope_key(&self, scope: &StorageScope) -> Result<String, HostError> {
        match scope {
            StorageScope::User => Ok("user".to_owned()),
            StorageScope::Workspace => Ok(format!("workspace-{}", self.workspace_key)),
            StorageScope::Root(id) => self
                .root_keys
                .get(id)
                .map(|key| format!("root-{key}"))
                .ok_or_else(|| {
                    host_error(ErrorKind::ExpiredHandle, "the folder is no longer open")
                }),
        }
    }

    /// The values of a scope, read from the port once. `None` when this
    /// extension has no storage port (not granted).
    pub(super) fn scope_values(&mut self, scope: &str) -> Option<&BTreeMap<String, String>> {
        let port = self.storage.as_mut()?;
        if !self.scopes.contains_key(scope) {
            let loaded = port.load(scope);
            self.scopes.insert(scope.to_owned(), loaded);
        }
        self.scopes.get(scope)
    }

    pub(super) fn write_scope(
        &mut self,
        scope: &str,
        next: BTreeMap<String, String>,
    ) -> Result<(), HostError> {
        let port = self.storage.as_mut().ok_or_else(|| {
            host_error(
                ErrorKind::PermissionDenied,
                "storage is not granted to this extension",
            )
        })?;
        port.save(scope, &next)
            .map_err(|message| host_error(ErrorKind::ExtensionFailed, &message))?;
        self.scopes.insert(scope.to_owned(), next);
        Ok(())
    }

    pub(super) fn file_access(
        &self,
        root: u64,
    ) -> Result<(&dyn FilePort, std::path::PathBuf), HostError> {
        let port = self.files.as_deref().ok_or_else(|| {
            host_error(
                ErrorKind::PermissionDenied,
                "file access is not granted to this extension",
            )
        })?;
        let path = self
            .root_paths
            .get(&root)
            .ok_or_else(|| host_error(ErrorKind::ExpiredHandle, "the folder is no longer open"))?;
        Ok((port, path.clone()))
    }

    pub(super) fn new(limits: &Limits) -> Self {
        Self {
            workspace: Default::default(),
            clock_origin: std::time::Instant::now(),
            timers: BTreeMap::new(),
            next_timer: 1,
            limits: StoreLimitsBuilder::new()
                .memory_size(limits.memory_bytes)
                .instances(limits.instances)
                .memories(limits.memories)
                .tables(limits.tables)
                .trap_on_grow_failure(true)
                .build(),
            pending_limit: limits.pending_operations,
            next_operation: 1,
            snapshots: BTreeMap::new(),
            outstanding: 0,
            settings: BTreeMap::new(),
            provided: Vec::new(),
            provided_bytes: 0,
            provider_configurations: BTreeMap::new(),
            roots: Vec::new(),
            next_task: 1,
            processes: Default::default(),
            watches: Default::default(),
            ui: Default::default(),
            service: Default::default(),
            context: Default::default(),
            row_events: Default::default(),
            component_events: Default::default(),
            canvas_events: Default::default(),
            selections: Default::default(),
            hook_events: Default::default(),
            writes: Default::default(),
            commands: Default::default(),
            runnables: Default::default(),
            palette: Default::default(),
            links: Default::default(),
            notifications: Default::default(),
            recents: Default::default(),
            findings: Default::default(),
            documents: None,
            started_tasks: Vec::new(),
            started_file_ops: Vec::new(),
            workspace_operations: Vec::new(),
            workspace_operation_bytes: 0,
            cancelled_tasks: Vec::new(),
            live_tasks: 0,
            task_limit: limits.tasks,
            published: Vec::new(),
            publication_budget: Default::default(),
            save_requests: std::collections::BTreeSet::new(),
            storage: None,
            files: None,
            http: None,
            scopes: BTreeMap::new(),
            root_paths: BTreeMap::new(),
            root_keys: BTreeMap::new(),
            workspace_key: String::new(),
            accepted: Vec::new(),
            cancelled: Vec::new(),
            logs: Vec::new(),
        }
    }
}

pub(super) fn host_error(kind: ErrorKind, message: &str) -> HostError {
    HostError {
        kind: wit_kind(kind),
        message: message.to_owned(),
        committed: false,
    }
}

pub(super) fn validate_launch(
    program: &str,
    args: &[String],
    cwd: Option<&str>,
    env: &[(String, String)],
) -> Result<(), HostError> {
    if program.is_empty()
        || program.len() > 1024
        || program.contains('\0')
        || args.len() > 128
        || args
            .iter()
            .any(|arg| arg.len() > 8192 || arg.contains('\0'))
        || cwd.is_some_and(|cwd| cwd.len() > 4096 || cwd.contains('\0'))
        || env.len() > 32
        || env.iter().any(|(key, value)| {
            key.len() > 64 || key.contains('\0') || value.len() > 1024 || value.contains('\0')
        })
    {
        return Err(host_error(
            ErrorKind::LimitExceeded,
            "process launch fields exceed their budget",
        ));
    }
    Ok(())
}

pub(super) fn wit_kind(kind: ErrorKind) -> WitErrorKind {
    match kind {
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
    }
}
