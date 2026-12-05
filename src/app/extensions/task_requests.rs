//! Tasks the extensions request and the events that end them.
use super::*;

impl ExtensionService {
    /// Stop what extensions already run in `root`, for when its trust is taken away.
    pub fn stop_tools_in(&mut self, root: &Path) -> Vec<Effect> {
        // Tasks are found by the folder handle they were started for.
        let handles: Vec<u64> = self
            .roots
            .iter()
            .filter(|(_, path)| path.starts_with(root))
            .map(|(id, _)| *id)
            .collect();
        let mut effects: Vec<_> = self
            .tasks
            .iter()
            .filter(|(_, record)| {
                record
                    .root_id
                    .is_some_and(|id| handles.contains(&id) || record.cwd.starts_with(root))
            })
            .map(|(task, _)| Effect::CancelTask { task: *task })
            .collect();
        effects.extend(
            self.processes
                .iter()
                .filter(|(_, record)| {
                    record
                        .root_id
                        .is_some_and(|id| handles.contains(&id) || record.cwd.starts_with(root))
                })
                .map(|(process, _)| Effect::KillProcess { process: *process }),
        );
        effects
    }

    pub(super) fn cancel_tasks_of(&mut self, extension: &str) -> Vec<Effect> {
        let mut effects: Vec<_> = self
            .tasks
            .iter()
            .filter(|(_, record)| record.extension == extension)
            .map(|(task, _)| Effect::CancelTask { task: *task })
            .collect();
        effects.extend(
            self.processes
                .iter()
                .filter(|(_, record)| record.extension == extension)
                .map(|(process, _)| Effect::KillProcess { process: *process }),
        );
        effects.extend(
            self.watches
                .iter()
                .filter(|(_, record)| record.extension == extension)
                .map(|(watch, _)| Effect::StopWatch { watch: *watch }),
        );
        self.watches
            .retain(|_, record| record.extension != extension);
        effects
    }

    /// Check a task request against everything that has to allow it and turn
    /// it into a run. Nothing here starts a process.
    /// The working directory of a task: inside `root`, resolved through links,
    /// and in a trusted folder.
    fn task_cwd(
        &self,
        root: &Path,
        request: &loog_extension_host::TaskRequest,
    ) -> Result<PathBuf, ExtensionError> {
        let base = root.canonicalize().map_err(|_| {
            ExtensionError::new(ErrorKind::ExpiredHandle, "the folder cannot be read")
        })?;
        let cwd = match request.cwd.as_deref().filter(|c| !c.is_empty()) {
            None => base.clone(),
            Some(relative) => {
                if crate::features::extensions::manifest::check_package_path(relative).is_err() {
                    return denied(
                        ErrorKind::PermissionDenied,
                        "the working directory must stay inside the folder",
                    );
                }
                let joined = base.join(relative).canonicalize().map_err(|_| {
                    ExtensionError::new(
                        ErrorKind::InvalidEdit,
                        "the working directory does not exist",
                    )
                })?;
                if !joined.starts_with(&base) {
                    return denied(
                        ErrorKind::PermissionDenied,
                        "the working directory must stay inside the folder",
                    );
                }
                joined
            }
        };
        // Preserve the workspace's spelling after resolving links. On Windows
        // canonicalize adds a verbatim prefix, which is not necessarily how the
        // same root is stored by the workspace/trust service.
        let cwd = root.join(cwd.strip_prefix(&base).expect("cwd was confined to root"));
        if !self
            .trust
            .as_ref()
            .is_some_and(|trust| trust.is_trusted(&cwd))
        {
            return denied(
                ErrorKind::PermissionDenied,
                "the working directory is in an untrusted folder",
            );
        }
        Ok(cwd)
    }

    pub(super) fn plan_task(
        &self,
        extension: &str,
        request: &loog_extension_host::TaskRequest,
    ) -> Result<(u64, tasks::Spec), ExtensionError> {
        let deny = |kind, message: &str| Err(ExtensionError::new(kind, message));
        let package = self
            .packages
            .get(extension)
            .ok_or_else(|| ExtensionError::new(ErrorKind::ExpiredHandle, "unknown extension"))?;
        if !package
            .manifest
            .capabilities
            .iter()
            .any(|c| c == "process.execute-local")
        {
            return deny(
                ErrorKind::PermissionDenied,
                "process.execute-local is not declared by this extension",
            );
        }
        let Some((root_id, root)) = self.roots.iter().find(|(id, _)| *id == request.root) else {
            return deny(ErrorKind::ExpiredHandle, "the folder is no longer open");
        };
        let trust = match &self.trust {
            Some(trust) => trust.is_trusted(root),
            None => false,
        };
        self.grants
            .authorize(
                &package.identity,
                "process.execute-local",
                Some((
                    &Self::root_key(root),
                    if trust {
                        RootTrust::Trusted
                    } else {
                        RootTrust::Untrusted
                    },
                )),
            )
            .map_err(|denial| {
                ExtensionError::new(ErrorKind::PermissionDenied, execution_denial(denial))
            })?;

        validate_task_request(request)?;
        let program = request.program.trim();
        let cwd = self.task_cwd(root, request)?;
        // A relative path with a separator means "from the working directory";
        // a bare name is looked up on PATH by the operating system.
        let program = if program.contains(['/', '\\']) && Path::new(program).is_relative() {
            cwd.join(program).to_string_lossy().into_owned()
        } else {
            program.to_owned()
        };
        let timeout = request.timeout_ms.unwrap_or(120_000).clamp(100, 600_000);
        Ok((
            *root_id,
            tasks::Spec {
                program,
                args: request.args.clone(),
                cwd,
                env: request.env.clone(),
                timeout: std::time::Duration::from_millis(u64::from(timeout)),
            },
        ))
    }

    pub(super) fn task_requested(
        &mut self,
        id: &str,
        generation: u64,
        started: loog_extension_host::StartedTask,
    ) -> Vec<Effect> {
        if !self
            .packages
            .get(id)
            .is_some_and(|p| p.lifecycle.accepts(generation))
        {
            return Vec::new();
        }
        let local = started.task;
        let refuse = |error: ExtensionError| {
            vec![Effect::Submit(Job::Task {
                id: id.to_owned(),
                generation,
                message: Inbound::TaskExited(loog_extension_host::TaskExit {
                    task: local,
                    code: None,
                    cancelled: false,
                    timed_out: false,
                    output_truncated: false,
                    error: Some(crate::infrastructure::extensions::wire_error(&error)),
                }),
                ended: true,
            })]
        };
        match self.plan_task(id, &started.request) {
            Err(error) => refuse(error),
            Ok((root_id, spec)) => {
                self.next_task += 1;
                let global = self.next_task;
                self.tasks.insert(
                    global,
                    TaskRecord {
                        extension: id.to_owned(),
                        generation,
                        local,
                        root_id: Some(root_id),
                        cwd: spec.cwd.clone(),
                    },
                );
                vec![Effect::StartTask { task: global, spec }]
            }
        }
    }

    /// The guest asked to cancel tasks by their own numbers.
    pub(super) fn tasks_cancelled(&self, id: &str, generation: u64, locals: &[u64]) -> Vec<Effect> {
        self.tasks
            .iter()
            .filter(|(_, r)| {
                r.extension == id && r.generation == generation && locals.contains(&r.local)
            })
            .map(|(task, _)| Effect::CancelTask { task: *task })
            .collect()
    }

    /// Output and exits of running tasks, on their way to the owning guest.
    pub fn handle_task_event(&mut self, event: tasks::TaskEvent) -> Vec<Effect> {
        use loog_extension_host::{OutputChannel, TaskExit, TaskOutput};
        let (task, ended) = match &event {
            tasks::TaskEvent::Output { task, .. } => (*task, false),
            tasks::TaskEvent::Exited { task, .. } => (*task, true),
        };
        let Some(record) = self.tasks.get(&task) else {
            return Vec::new();
        };
        let (extension, generation, local) =
            (record.extension.clone(), record.generation, record.local);
        if ended {
            self.tasks.remove(&task);
        }
        let message = match event {
            tasks::TaskEvent::Output {
                channel,
                text,
                truncated,
                ..
            } => Inbound::TaskOutput(TaskOutput {
                task: local,
                channel: match channel {
                    tasks::Channel::Stdout => OutputChannel::Stdout,
                    tasks::Channel::Stderr => OutputChannel::Stderr,
                },
                text,
                truncated,
            }),
            tasks::TaskEvent::Exited {
                code,
                cancelled,
                timed_out,
                output_truncated,
                error,
                ..
            } => Inbound::TaskExited(TaskExit {
                task: local,
                code,
                cancelled,
                timed_out,
                output_truncated,
                error: error.map(|message| {
                    crate::infrastructure::extensions::wire_error(&ExtensionError::new(
                        ErrorKind::ExtensionFailed,
                        message,
                    ))
                }),
            }),
        };
        vec![Effect::Submit(Job::Task {
            id: extension,
            generation,
            message,
            ended,
        })]
    }
}
