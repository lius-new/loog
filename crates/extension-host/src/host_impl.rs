//! The main host import implementation.

use super::*;

impl host::Host for HostState {
    fn monotonic_nanoseconds(&mut self) -> u64 {
        self.clock_origin.elapsed().as_nanos().min(u64::MAX as u128) as u64
    }
    fn timer_start(&mut self, milliseconds: u32) -> Result<u64, HostError> {
        if self.timers.len() >= 64 || milliseconds > 86_400_000 {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "timer budget exceeded",
            ));
        }
        let timer = self.next_timer;
        self.next_timer += 1;
        self.timers.insert(
            timer,
            std::time::Instant::now() + Duration::from_millis(milliseconds as u64),
        );
        Ok(timer)
    }

    fn timer_cancel(&mut self, timer: u64) {
        self.timers.remove(&timer);
    }
    fn perform_workspace_operation(
        &mut self,
        request: WorkspaceOperation,
    ) -> Result<u64, HostError> {
        self.unrestricted("workspace operations")?;
        if self.outstanding >= self.pending_limit {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "too many pending operations",
            ));
        }
        // Limit recursively nested strings and edits before retaining the request.
        let size = match &request {
            WorkspaceOperation::ShowDocument(location) => location.path.len(),
            WorkspaceOperation::Edit(request) => {
                if request.title.len() > 4096 || request.edit.changes.len() > 1024 {
                    return Err(host_error(
                        ErrorKind::LimitExceeded,
                        "workspace edit budget exceeded",
                    ));
                }
                request.title.len()
                    + request
                        .edit
                        .changes
                        .iter()
                        .map(|change| match change {
                            WorkspaceChange::Text(d) => {
                                d.path.len()
                                    + d.edits
                                        .iter()
                                        .map(|e| e.text.len().saturating_add(128))
                                        .sum::<usize>()
                            }
                            WorkspaceChange::Create(op) => op.path.len(),
                            WorkspaceChange::Rename(op) => op.source.len() + op.target.len(),
                            WorkspaceChange::Delete(op) => op.path.len(),
                        })
                        .sum::<usize>()
            }
        };
        if size.saturating_add(self.workspace_operation_bytes) > 8 * 1024 * 1024
            || self
                .workspace_operations
                .iter()
                .map(|(_, op)| match op {
                    WorkspaceOperation::Edit(r) => r.edit.changes.len(),
                    _ => 1,
                })
                .sum::<usize>()
                > 1024
        {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "workspace operation budget exceeded",
            ));
        }
        self.workspace_operation_bytes += size;
        let operation = self.next_operation;
        self.next_operation += 1;
        self.outstanding += 1;
        self.workspace_operations.push((operation, request));
        Ok(operation)
    }
    fn configure_provider(
        &mut self,
        configuration: ProviderConfiguration,
    ) -> Result<(), HostError> {
        self.unrestricted("configuring providers")?;
        if configuration.provider.len() > 128
            || configuration
                .modes
                .as_ref()
                .is_some_and(|modes| modes.len() > 16)
            || configuration.provider.is_empty()
            || configuration.triggers.len() > 64
            || configuration.retriggers.len() > 64
            || configuration.commands.len() > 256
            || configuration.aliases.len() > 32
            || configuration
                .triggers
                .iter()
                .chain(&configuration.retriggers)
                .any(|s| s.is_empty() || s.len() > 32)
            || configuration
                .commands
                .iter()
                .chain(&configuration.aliases)
                .any(|s| s.is_empty() || s.len() > 256)
            || (!self
                .provider_configurations
                .contains_key(&configuration.provider)
                && self.provider_configurations.len() >= 64)
        {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "provider configuration budget exceeded",
            ));
        }
        self.provider_configurations
            .insert(configuration.provider.clone(), configuration);
        Ok(())
    }
    fn provide_language(
        &mut self,
        request: u64,
        answer: WireLanguageAnswer,
    ) -> Result<(), HostError> {
        self.push_provided(Provided::Language { request, answer })
    }
    fn capture_document(&mut self, document: u64) -> Result<DocumentSnapshot, HostError> {
        let documents = self.documents.as_mut().ok_or_else(|| {
            host_error(
                ErrorKind::PermissionDenied,
                "document reading is not granted",
            )
        })?;
        let (snapshot, text) = documents.capture(document)?;
        self.snapshots.insert(snapshot.snapshot, text);
        Ok(snapshot)
    }
    fn ui_create(
        &mut self,
        parent: UiParent,
        description: UiDescription,
    ) -> Result<u64, HostError> {
        self.unrestricted("creating UI nodes")?;
        self.ui.create(parent, description)
    }
    fn ui_update(&mut self, node: u64, description: UiDescription) -> Result<(), HostError> {
        self.unrestricted("updating UI nodes")?;
        self.ui.update(node, description)
    }
    fn ui_remove(&mut self, node: u64) -> Result<(), HostError> {
        self.unrestricted("removing UI nodes")?;
        self.ui.remove(node)
    }
    fn watch_files(&mut self, request: WatchRequest) -> Result<u64, HostError> {
        self.unrestricted("registering a file watch")?;
        self.watches.start(request)
    }
    fn unwatch_files(&mut self, watch: u64) {
        self.watches.stop(watch);
    }
    fn process_spawn(&mut self, request: ProcessRequest) -> Result<u64, HostError> {
        self.unrestricted("starting a process")?;
        validate_launch(
            &request.program,
            &request.args,
            request.cwd.as_deref(),
            &request.env,
        )?;
        self.processes.spawn(request, self.task_limit)
    }
    fn process_write(&mut self, process: u64, bytes: Vec<u8>) -> Result<u32, HostError> {
        self.unrestricted("writing a process")?;
        self.processes.write(process, bytes)
    }
    fn process_close_stdin(&mut self, process: u64) -> Result<(), HostError> {
        self.unrestricted("closing process input")?;
        self.processes.close(process)
    }
    fn process_write_text(&mut self, process: u64, text: String) -> Result<u32, HostError> {
        self.process_write(process, text.into_bytes())
    }
    fn process_kill(&mut self, process: u64) {
        self.processes.kill(process);
    }
    fn read_range(&mut self, snapshot: u64, range: ByteRange) -> Result<String, HostError> {
        let text = self
            .snapshots
            .get(&snapshot)
            .ok_or_else(|| host_error(ErrorKind::ExpiredHandle, "unknown snapshot"))?;
        let (start, end) = (range.start as usize, range.end as usize);
        if start > end
            || end > text.len()
            || !text.is_char_boundary(start)
            || !text.is_char_boundary(end)
        {
            return Err(host_error(
                ErrorKind::InvalidEdit,
                "range is outside the snapshot",
            ));
        }
        Ok(text[start..end].to_owned())
    }

    fn release_snapshot(&mut self, snapshot: u64) {
        if let Some(documents) = &mut self.documents {
            documents.release(snapshot);
        }
        self.snapshots.remove(&snapshot);
    }

    fn apply_edit(&mut self, request: ApplyEditRequest) -> Result<u64, HostError> {
        self.unrestricted("applying an edit")?;
        if self.outstanding >= self.pending_limit {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "too many pending operations",
            ));
        }
        self.selections.check(request.selection_precondition)?;
        let operation = self.next_operation;
        self.next_operation += 1;
        self.outstanding += 1;
        self.accepted.push(AcceptedEdit {
            operation,
            title: request.title,
            call: request.call,
            sequence: request.sequence,
            edit_count: request
                .documents
                .iter()
                .map(|document| document.edits.len())
                .sum(),
            selection_precondition: request.selection_precondition,
            documents: request.documents,
        });
        Ok(operation)
    }

    fn provide_diagnostics(
        &mut self,
        request: u64,
        items: Vec<WireDiagnostic>,
    ) -> Result<(), HostError> {
        self.push_provided(Provided::Diagnostics { request, items })
    }

    fn provide_completions(
        &mut self,
        request: u64,
        items: Vec<WireCompletionItem>,
        incomplete: bool,
    ) -> Result<(), HostError> {
        self.push_provided(Provided::Completions {
            request,
            items,
            incomplete,
        })
    }

    fn provide_completion_batch(
        &mut self,
        request: u64,
        items: Vec<u8>,
        incomplete: bool,
    ) -> Result<(), HostError> {
        let json = std::str::from_utf8(&items)
            .map_err(|_| host_error(ErrorKind::InvalidEdit, "completion batch is not UTF-8"))?;
        self.provide_completions(request, completion_batch::decode(json)?, incomplete)
    }

    fn provide_hover(&mut self, request: u64, answer: Option<WireHover>) -> Result<(), HostError> {
        self.push_provided(Provided::Hover { request, answer })
    }

    fn provide_locations(
        &mut self,
        request: u64,
        items: Vec<WireLocation>,
    ) -> Result<(), HostError> {
        self.push_provided(Provided::Locations { request, items })
    }

    fn provide_symbols(&mut self, request: u64, items: Vec<WireSymbol>) -> Result<(), HostError> {
        self.push_provided(Provided::Symbols { request, items })
    }

    fn provide_signature(
        &mut self,
        request: u64,
        answer: Option<WireSignature>,
    ) -> Result<(), HostError> {
        self.push_provided(Provided::Signature { request, answer })
    }

    fn provide_inlay_hints(
        &mut self,
        request: u64,
        items: Vec<WireInlayHint>,
    ) -> Result<(), HostError> {
        self.push_provided(Provided::InlayHints { request, items })
    }

    fn provide_code_actions(
        &mut self,
        request: u64,
        items: Vec<WireCodeAction>,
    ) -> Result<(), HostError> {
        self.push_provided(Provided::CodeActions { request, items })
    }

    fn provide_edits(&mut self, request: u64, edits: Vec<TextEdit>) -> Result<(), HostError> {
        self.push_provided(Provided::Edits { request, edits })?;
        // Answering ends the restriction of a save request.
        self.save_requests.remove(&request);
        Ok(())
    }

    fn storage_get(&mut self, scope: StorageScope, key: String) -> Option<String> {
        let scope = self.scope_key(&scope).ok()?;
        self.scope_values(&scope)?.get(&key).cloned()
    }

    fn storage_set(
        &mut self,
        scope: StorageScope,
        key: String,
        value: String,
    ) -> Result<(), HostError> {
        self.unrestricted("storing a value")?;
        let scope = self.scope_key(&scope)?;
        if key.is_empty() || key.len() > storage_limits::KEY {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "the key is empty or too long",
            ));
        }
        if value.len() > storage_limits::VALUE {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "the value is too large",
            ));
        }
        let Some(values) = self.scope_values(&scope) else {
            return Err(host_error(
                ErrorKind::PermissionDenied,
                "storage is not granted to this extension",
            ));
        };
        let mut next = values.clone();
        next.insert(key, value);
        let total: usize = next.iter().map(|(k, v)| k.len() + v.len()).sum();
        if next.len() > storage_limits::KEYS || total > storage_limits::TOTAL {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "this storage scope is full",
            ));
        }
        self.write_scope(&scope, next)
    }

    fn storage_delete(&mut self, scope: StorageScope, key: String) -> Result<(), HostError> {
        self.unrestricted("deleting a value")?;
        let scope = self.scope_key(&scope)?;
        let Some(values) = self.scope_values(&scope) else {
            return Err(host_error(
                ErrorKind::PermissionDenied,
                "storage is not granted to this extension",
            ));
        };
        let mut next = values.clone();
        if next.remove(&key).is_none() {
            return Ok(());
        }
        self.write_scope(&scope, next)
    }

    fn http_get(&mut self, url: String, max_bytes: u32) -> Result<HttpResponse, HostError> {
        self.unrestricted("a network request")?;
        let port = self.http.as_deref().ok_or_else(|| {
            host_error(
                ErrorKind::PermissionDenied,
                "network access is not granted to this extension",
            )
        })?;
        port.get(&url, (max_bytes as usize).min(MAX_HTTP_BODY))
            .map_err(|error| host_error(error.kind, &error.message))
    }

    fn read_file(
        &mut self,
        root: u64,
        path: String,
        max_bytes: u32,
    ) -> Result<FileContent, HostError> {
        let (port, root) = self.file_access(root)?;
        let max = (max_bytes as usize).min(MAX_READ);
        port.read(&root, &path, max)
            .map(|(text, truncated)| FileContent { text, truncated })
            .map_err(|error| host_error(error.kind, &error.message))
    }

    fn find_files(
        &mut self,
        root: u64,
        pattern: String,
        limit: u32,
    ) -> Result<Vec<String>, HostError> {
        let (port, root) = self.file_access(root)?;
        port.find(&root, &pattern, (limit as usize).min(MAX_FOUND))
            .map_err(|error| host_error(error.kind, &error.message))
    }

    fn apply_file_ops(&mut self, request: FileOpsRequest) -> Result<u64, HostError> {
        self.unrestricted("changing files")?;
        if self.outstanding >= self.pending_limit {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "too many pending operations",
            ));
        }
        let operation = self.next_operation;
        self.next_operation += 1;
        self.outstanding += 1;
        self.started_file_ops
            .push(StartedFileOps { operation, request });
        Ok(operation)
    }

    fn list_roots(&mut self) -> Vec<RootRef> {
        self.roots.clone()
    }

    fn task_start(&mut self, request: TaskRequest) -> Result<u64, HostError> {
        self.unrestricted("starting a task")?;
        validate_launch(
            &request.program,
            &request.args,
            request.cwd.as_deref(),
            &request.env,
        )?;
        if self.live_tasks >= self.task_limit {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "too many running tasks",
            ));
        }
        let task = self.next_task;
        self.next_task += 1;
        self.live_tasks += 1;
        self.started_tasks.push(StartedTask { task, request });
        Ok(task)
    }

    fn task_cancel(&mut self, task: u64) {
        self.cancelled_tasks.push(task);
    }

    fn publish_diagnostics(
        &mut self,
        provider: String,
        path: String,
        version: u64,
        items: Vec<WireDiagnostic>,
    ) -> Result<(), HostError> {
        self.unrestricted("publishing diagnostics")?;
        if self.published.len() >= self.pending_limit {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "too many unconsumed diagnostics",
            ));
        }
        if provider.len() > 128 || path.len() > 32768 {
            return Err(host_error(
                ErrorKind::LimitExceeded,
                "diagnostic identity budget exceeded",
            ));
        }
        let bytes = items
            .iter()
            .fold(provider.len().saturating_add(path.len()), |bytes, item| {
                bytes
                    .saturating_add(std::mem::size_of_val(item))
                    .saturating_add(item.message.len())
                    .saturating_add(item.source.as_ref().map_or(0, String::len))
                    .saturating_add(item.code.as_ref().map_or(0, String::len))
            });
        let credit = self.publication_budget.reserve(bytes).ok_or_else(|| {
            host_error(
                ErrorKind::LimitExceeded,
                "unconsumed diagnostic publication budget exceeded",
            )
        })?;
        self.published.push(PublishedDiagnostics {
            _credit: credit,
            provider,
            path,
            version,
            items,
        });
        Ok(())
    }

    fn get_setting(&mut self, key: String) -> Option<String> {
        self.settings.get(&key).cloned()
    }

    fn cancel(&mut self, operation: u64) {
        self.cancelled.push(operation);
    }

    fn log(&mut self, level: u8, message: String) {
        if self.logs.len() < 256 {
            let mut end = message.len().min(4096);
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            self.logs.push((level, message[..end].to_owned()));
        }
    }
}
