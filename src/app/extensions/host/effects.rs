//! Applies the effects the service returns to the application and the extension workers.
use super::*;

impl Inner {
    pub(super) fn apply(&self, app: &mut AppState, effects: Vec<Effect>) {
        for effect in effects {
            let started = crate::app::perf::enabled().then(|| {
                (
                    std::time::Instant::now(),
                    crate::app::perf::variant_of(&effect),
                )
            });
            let timed = started;
            self.apply_one(app, effect);
            if let Some((started, name)) = timed {
                crate::app::perf::record(
                    std::borrow::Cow::Owned(format!("effect.{name}")),
                    started.elapsed(),
                );
            }
        }
    }

    fn apply_one(&self, app: &mut AppState, effect: Effect) {
        let Some(effect) = self.apply_resource(app, effect) else {
            return;
        };
        let Some(effect) = self.apply_misc(app, effect) else {
            return;
        };
        let Some(effect) = self.apply_workspace_edit(effect) else {
            return;
        };
        let Some(effect) = self.apply_workspace_operation(effect) else {
            return;
        };
        let Some(effect) = self.apply_diagnostics(effect) else {
            return;
        };
        let _ = self.apply_language(app, effect);
    }

    /// Resource session, roots and delivery effects.
    fn apply_resource(&self, app: &mut AppState, effect: Effect) -> Option<Effect> {
        match effect {
            Effect::ResourceBookmarks(bookmarks) => {
                if app.explorer.resources.session == self.session {
                    app.explorer.resources.bookmarks = bookmarks;
                }
            }
            Effect::ResourceRoots(roots) => {
                if app.explorer.resources.session != self.session {
                    return None;
                }
                // A root that was not shown yet: the person is looking at it, so the file tree
                // is shown and the root opened, as when a folder of this computer is opened.
                let fresh: Vec<_> = roots
                    .iter()
                    .filter(|root| app.explorer.resources.root(root.scope).is_none())
                    .filter_map(|root| match &root.resource {
                        loog_workspace_api::ResourceRef::Provided { path, .. } => {
                            Some((root.scope, path.clone()))
                        }
                        _ => None,
                    })
                    .collect();
                let added = roots
                    .iter()
                    .any(|root| app.explorer.resources.root(root.scope).is_none());
                if added {
                    app.drawer.visible = true;
                }
                app.explorer.resources.sync(roots);
                let scopes: Vec<_> = app
                    .explorer
                    .resources
                    .roots
                    .iter()
                    .map(|root| root.descriptor.scope)
                    .collect();
                self.disconnect_removed_observers(scopes);
                if added {
                    let context = self.context.clone();
                    self.application.post(move || {
                        crate::app::resources::reconnect_active(&context);
                        crate::app::resource_watch::start(&context);
                        for (scope, path) in fresh {
                            crate::app::resources::directory(&context, scope, path, false);
                        }
                    });
                }
            }
            Effect::ResourceDelivery(loog_workspace_api::Delivery::Complete {
                request,
                result,
            }) => {
                self.complete_resource_request(request, result);
            }
            Effect::ResourceDelivery(loog_workspace_api::Delivery::Notification {
                scope,
                event,
                ..
            }) => {
                let context = self.context.clone();
                let session = self.session;
                let weak = self.self_ref.get().cloned();
                self.application.post(move || {
                    if context.get().explorer.resources.session == session {
                        if let Some(inner) = weak.and_then(|weak| weak.upgrade()) {
                            use loog_workspace_api::Notification as N;
                            let (handle, ended) = match &event {
                                N::TerminalOutput { handle, .. }
                                | N::TerminalDirectory { handle, .. }
                                | N::TerminalWritable { handle, .. }
                                | N::Output { handle, .. }
                                | N::Writable { handle, .. } => (*handle, false),
                                N::TerminalExited { handle, .. } | N::Exited { handle, .. } => {
                                    (*handle, true)
                                }
                                N::Changed { watch, .. } => (*watch, false),
                                N::WatchStopped { watch, .. } => (*watch, true),
                            };
                            let key = (scope, event.capability(), handle);
                            let observer = {
                                let mut observers = inner.resource_observers.lock().unwrap();
                                if ended {
                                    observers.remove(&key)
                                } else {
                                    observers.get(&key).cloned()
                                }
                            };
                            if let Some(observer) = observer {
                                observer(Ok(event.clone()));
                            }
                        }
                        crate::app::resource_watch::notify(&context, scope, event);
                    }
                });
            }
            Effect::ResourceDelivery(_) => {}
            other => return Some(other),
        }
        None
    }

    /// Answers the observers of roots that are gone with an "unavailable" failure.
    fn disconnect_removed_observers(&self, scopes: Vec<loog_workspace_api::ScopeId>) {
        let weak = self.self_ref.get().cloned();
        self.application.post(move || {
            let Some(inner) = weak.and_then(|weak| weak.upgrade()) else {
                return;
            };
            let removed: Vec<_> = {
                let mut observers = inner.resource_observers.lock().unwrap();
                let keys: Vec<_> = observers
                    .keys()
                    .filter(|(scope, _, _)| !scopes.contains(scope))
                    .copied()
                    .collect();
                keys.into_iter()
                    .filter_map(|key| observers.remove(&key))
                    .collect()
            };
            for observer in removed {
                observer(Err(loog_workspace_api::Failure::new(
                    loog_workspace_api::FailureKind::Unavailable,
                    "Resource environment disconnected",
                )));
            }
        });
    }

    /// Runs file operations off the UI thread and reports the outcome to the service.
    fn run_file_ops(&self, key: u64, ops: Vec<crate::infrastructure::extensions::fileops::Op>) {
        let inner = self.context.clone();
        let application = self.application.clone();
        let service = self.self_ref.get().cloned();
        std::thread::spawn(move || {
            let outcome = crate::infrastructure::extensions::fileops::run(&ops, |_| {});
            application.post(move || {
                inner.update(|app| {
                    if let Some(this) = service.and_then(|weak| weak.upgrade()) {
                        let effects = this
                            .service
                            .lock()
                            .unwrap()
                            .file_ops_done(app, key, outcome);
                        this.apply(app, effects);
                    }
                });
            });
        });
    }

    /// Answers the callback of a resource request, on a later UI turn.
    fn complete_resource_request(
        &self,
        request: loog_workspace_api::RequestId,
        result: Result<loog_workspace_api::Answer, loog_workspace_api::Failure>,
    ) {
        let callback = self.resource_callbacks.lock().unwrap().remove(&request);
        if let Some((changes_state, callback)) = callback {
            // Effects can be applied during package retirement while
            // the service is borrowed. Consumers may submit their
            // next chunk, so always resume them on a later UI turn.
            let context = self.context.clone();
            let session = self.session;
            self.application.post(move || {
                context.update(|app| {
                    let result = if app.explorer.resources.session == session {
                        result
                    } else {
                        Err(loog_workspace_api::Failure::new(
                            if changes_state {
                                loog_workspace_api::FailureKind::UnknownOutcome
                            } else {
                                loog_workspace_api::FailureKind::Unavailable
                            },
                            "Resource session was replaced",
                        ))
                    };
                    callback(app, result);
                })
            });
        }
    }

    /// Reports why a save stopped, or resumes the save that waited for the extensions.
    fn finish_save(&self, app: &mut AppState, chain: u64, ok: bool, message: Option<String>) {
        if let Some(message) = message {
            app.show_error(format!(
                "Not saved: {message}. Use Save Without Extensions to skip them."
            ));
        }
        if let Some(then) = self.saves.lock().unwrap().remove(&chain) {
            // Not inside this update: the continuation updates the state itself.
            let context = self.context.clone();
            self.application.post(move || then(&context, ok));
        }
    }

    /// A resource workspace edit.
    fn apply_workspace_edit(&self, effect: Effect) -> Option<Effect> {
        match effect {
            Effect::ResourceWorkspaceEdit {
                owner,
                ticket,
                title,
                edit,
                stamps,
            } => {
                let weak = self.self_ref.get().cloned()?;
                let context = self.context.clone();
                self.application.post(move || {
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    let valid = {
                        let weak = weak.clone();
                        let owner = owner.clone();
                        Arc::new(move |app: &AppState| {
                            weak.upgrade().is_some_and(|inner| {
                                inner
                                    .service
                                    .lock()
                                    .unwrap()
                                    .resource_edit_current(app, &owner, ticket)
                            })
                        })
                    };
                    let completion = Arc::new(move |result: Result<usize, String>| {
                        let Some(inner) = weak.upgrade() else {
                            return;
                        };
                        let result = result
                            .map(|changed| loog_workspace_api::session::Reply::EditsApplied {
                                transaction: if changed == 0 {
                                    0
                                } else {
                                    inner.context.get().editor.language.next_transaction
                                },
                                changed: changed as u32,
                            })
                            .map_err(|reason| {
                                loog_workspace_api::Failure::new(
                                    loog_workspace_api::FailureKind::Conflict,
                                    reason,
                                )
                            });
                        let effects = inner
                            .service
                            .lock()
                            .unwrap()
                            .finish_resource_edit(&owner, ticket, result);
                        inner.context.update(|app| inner.apply(app, effects));
                    });
                    let rect = context.get().editor.language.rect.unwrap_or_default();
                    crate::app::language_ui::resource_edits::apply_guarded(
                        &context,
                        crate::app::language_ui::edit::Request {
                            title,
                            edit,
                            stamps,
                            rect,
                            reply: Some(crate::app::language_ui::edit::Reply::Native(completion)),
                        },
                        valid,
                    );
                    drop(inner);
                });
            }
            other => return Some(other),
        }
        None
    }

    /// A workspace operation.
    fn apply_workspace_operation(&self, effect: Effect) -> Option<Effect> {
        match effect {
            Effect::WorkspaceOperation {
                id,
                generation,
                operation,
                action,
            } => {
                let weak = self.self_ref.get().cloned()?;
                let context = self.context.clone();
                self.application.post(move || {
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    if !inner
                        .service
                        .lock()
                        .unwrap()
                        .package(&id)
                        .is_some_and(|p| p.lifecycle.accepts(generation))
                    {
                        return;
                    }
                    let completion = {
                        let weak = Arc::downgrade(&inner);
                        let id = id.clone();
                        Arc::new(move |result: Result<usize, String>| {
                            let Some(inner) = weak.upgrade() else {
                                return;
                            };
                            if !inner
                                .service
                                .lock()
                                .unwrap()
                                .package(&id)
                                .is_some_and(|p| p.lifecycle.accepts(generation))
                            {
                                return;
                            }
                            if let Some(executor) = inner.executor.get() {
                                executor.submit(Job::Complete {
                                    id: id.clone(),
                                    generation,
                                    operation,
                                    outcome: match result {
                                        Ok(changed) => {
                                            committed_outcome(&inner.context.get(), changed)
                                        }
                                        Err(message) => Outcome::Failed(
                                            loog_extension_api::ExtensionError::new(
                                                loog_extension_api::ErrorKind::InvalidEdit,
                                                message,
                                            ),
                                        ),
                                    },
                                });
                            }
                        })
                    };
                    let rect = context.get().editor.language.rect.unwrap_or_default();
                    match action {
                        super::super::language::WorkspaceAction::Edit {
                            title,
                            edit,
                            stamps,
                        } => crate::app::language_ui::edit::apply(
                            &context,
                            crate::app::language_ui::edit::Request {
                                title,
                                edit,
                                stamps,
                                rect,
                                reply: Some(crate::app::language_ui::edit::Reply::Native(
                                    completion,
                                )),
                            },
                        ),
                        super::super::language::WorkspaceAction::Show { path, span } => {
                            crate::app::language_ui::navigate::go(
                                &context,
                                crate::app::language_ui::navigate::Place::span(path, span),
                                rect,
                                true,
                            );
                            completion(Ok(0));
                        }
                    }
                });
            }
            other => return Some(other),
        }
        None
    }

    /// Diagnostics, findings and highlights.
    fn apply_diagnostics(&self, effect: Effect) -> Option<Effect> {
        match effect {
            Effect::PublishDiagnostics {
                source,
                resource,
                stamp,
                text,
                items,
            } => {
                if let Some(services) = self
                    .context
                    .services()
                    .and_then(|runtime| runtime.language_services())
                {
                    services.publish_external(source, resource, stamp, text, items.into());
                }
            }
            Effect::PublishFindings {
                source,
                path,
                items,
            } => {
                if let Some(services) = self
                    .context
                    .services()
                    .and_then(|runtime| runtime.language_services())
                {
                    services.publish_findings(source, path, items);
                }
            }
            Effect::ClearFindings { source } => {
                if let Some(services) = self
                    .context
                    .services()
                    .and_then(|runtime| runtime.language_services())
                {
                    services.clear_findings(source);
                }
            }
            Effect::ClearLocalDiagnostics { source } => {
                if let Some(services) = self
                    .context
                    .services()
                    .and_then(|runtime| runtime.language_services())
                {
                    services.clear_findings(source);
                    services.clear_external_matching(source, |r| r.local_path().is_some());
                }
            }
            Effect::ClearResourceDiagnostics { source, resource } => {
                if let Some(services) = self
                    .context
                    .services()
                    .and_then(|runtime| runtime.language_services())
                {
                    services.clear_external_matching(source, |r| r == &resource);
                }
            }
            Effect::ClearDiagnostics { source } => {
                if let Some(services) = self
                    .context
                    .services()
                    .and_then(|runtime| runtime.language_services())
                {
                    services.clear_external(source);
                }
            }
            Effect::PublishHighlights {
                source,
                resource,
                stamp,
                length,
                items,
            } => {
                if let Some(services) = self
                    .context
                    .services()
                    .and_then(|runtime| runtime.language_services())
                {
                    services.publish_highlights(source, resource, stamp, length, items);
                }
            }
            other => return Some(other),
        }
        None
    }

    /// Completions, snippets, files, tasks and language answers.
    fn apply_language(&self, app: &mut AppState, effect: Effect) -> Option<Effect> {
        match effect {
            Effect::OfferCompletion {
                file,
                incarnation,
                word_start,
                source,
                rank,
                items,
            } => crate::app::language_ui::completion::offer_external(
                app,
                file,
                incarnation,
                word_start,
                source,
                rank,
                items,
            ),
            Effect::ResolvedCompletion { source, raw, item } => {
                crate::app::language_ui::completion::offer_resolved(app, source, &raw, &item)
            }
            Effect::OfferSnippets {
                file,
                incarnation,
                word_start,
                source,
                rank,
                items,
            } => crate::app::language_ui::completion::offer_snippets(
                app,
                file,
                incarnation,
                word_start,
                source,
                rank,
                items,
            ),
            Effect::RunFileOps { key, ops } => self.run_file_ops(key, ops),
            Effect::FilesChanged(changes) => {
                if let Some(services) = self
                    .context
                    .services()
                    .and_then(|runtime| runtime.language_services())
                {
                    for change in changes {
                        services.files_changed(change);
                    }
                }
            }
            Effect::SaveReady { chain, ok, message } => self.finish_save(app, chain, ok, message),
            Effect::StartTask { task, spec } => {
                if let Some(runner) = self.runner.get() {
                    runner.start(task, spec);
                }
            }
            Effect::CancelTask { task } => {
                if let Some(runner) = self.runner.get() {
                    runner.cancel(task);
                }
            }
            Effect::LanguageAnswer { token, answer } => {
                // One request may wait on several providers; the sink goes
                // when the last of them has answered.
                let mut sinks = self.language_sinks.lock().unwrap();
                if let Some((sink, remaining)) = sinks.get_mut(&token) {
                    sink.deliver(answer.map(|answer| Part {
                        instance: answer.source,
                        server: answer.provider.into(),
                        rank: answer.rank,
                        encoding: PositionEncoding::Utf8,
                        value: answer.value,
                    }));
                    *remaining -= 1;
                    if *remaining == 0 {
                        sinks.remove(&token);
                    }
                }
            }
            Effect::LanguageFailure { token, message } => {
                let mut sinks = self.language_sinks.lock().unwrap();
                if let Some((sink, remaining)) = sinks.get_mut(&token) {
                    sink.fail(message);
                    *remaining -= 1;
                    if *remaining == 0 {
                        sinks.remove(&token);
                    }
                }
            }
            other => return Some(other),
        }
        None
    }

    /// Widgets, palette, watches and processes.
    fn apply_misc(&self, app: &mut AppState, effect: Effect) -> Option<Effect> {
        match effect {
            Effect::ClearUi { session, owner } => app.extension_widgets.remove(session, &owner),
            Effect::Palette {
                id,
                generation,
                commands,
            } => {
                let dialogs = crate::app::palette::apply_commands(app, &id, generation, commands);
                // A session this replaced is answered as cancelled.
                for answer in crate::app::palette::take_answers(app) {
                    self.palette_event(&answer.owner, answer.generation, answer.event);
                }
                for (request, title) in dialogs {
                    self.pick_file(&id, generation, request, title);
                }
            }
            Effect::StartWatch { watch, spec } => {
                if let Some(runner) = self.watches.get() {
                    runner.start(watch, spec);
                }
            }
            Effect::StopWatch { watch } => {
                if let Some(runner) = self.watches.get() {
                    runner.stop(watch);
                }
            }
            Effect::StartProcess { process, spec } => {
                if let Some(runner) = self.processes.get() {
                    runner.start(process, spec);
                }
            }
            Effect::WriteProcess { process, bytes } => {
                if let Some(runner) = self.processes.get() {
                    let length = bytes.len();
                    match runner.write(process, bytes) {
                        Ok(accepted) if accepted == length => {}
                        Ok(_) => {
                            runner.fail(process, "process input admission was exhausted".into())
                        }
                        Err(error) => runner.fail(process, error),
                    }
                }
            }
            Effect::CloseProcess { process } => {
                if let Some(runner) = self.processes.get()
                    && let Err(error) = runner.close_stdin(process)
                {
                    runner.fail(process, error);
                }
            }
            Effect::KillProcess { process } => {
                if let Some(runner) = self.processes.get() {
                    runner.kill(process);
                }
            }
            Effect::Submit(job) => {
                if let Some(executor) = self.executor.get() {
                    executor.submit(job);
                }
            }
            Effect::Notifications {
                id,
                generation,
                name,
                requests,
            } => self.show_notifications(app, &id, generation, &name, requests),
            Effect::ClearNotifications { id } => app.withdraw_owner(&id),
            Effect::Recent {
                id,
                version,
                requests,
            } => crate::app::recent_extensions::apply(app, &id, &version, requests),
            Effect::HostCommand(action) => app.apply(action),
            Effect::Toast(message) => app.show_toast(message),
            Effect::Error(message) => app.show_error(message),
            Effect::Failed { id, title, text } => {
                let channel = crate::features::output::extension_channel(&id);
                // One notification per extension: a second failure replaces the first
                // instead of folding two extensions together by their shared title.
                let raise = crate::app::notifications::failure(&id, &channel, title, &text)
                    .key(format!("extension.failed.{id}"));
                app.notify(raise);
            }
            other => return Some(other),
        }
        None
    }
}

impl Inner {
    /// An extension's notifications, in the center under its own id. The source label is
    /// the name from its manifest; an action runs back in the extension that raised it.
    fn show_notifications(
        &self,
        app: &mut AppState,
        id: &str,
        generation: u64,
        name: &str,
        requests: Vec<loog_extension_host::NotificationRequest>,
    ) {
        use crate::domain::notification_center::{Progress, Raise, Severity};
        use loog_extension_host::{
            NotificationProgress, NotificationRequest, NotificationSeverity,
        };
        for request in requests {
            match request {
                NotificationRequest::Withdraw { key } => app.withdraw_notification(id, &key),
                NotificationRequest::Raise { key, notification } => {
                    let severity = match notification.severity {
                        NotificationSeverity::Info => Severity::Info,
                        NotificationSeverity::Success => Severity::Success,
                        NotificationSeverity::Warning => Severity::Warning,
                        NotificationSeverity::Error => Severity::Error,
                    };
                    let mut raise = Raise::new(id, name, severity, notification.title)
                        .key(key.clone())
                        .summary(notification.summary.unwrap_or_default())
                        .details(notification.details.unwrap_or_default());
                    if let Some(progress) = notification.progress {
                        raise = raise.progress(match progress {
                            NotificationProgress::Percent(value) => {
                                Progress::Percent(value.min(100))
                            }
                            NotificationProgress::Indeterminate => Progress::Indeterminate,
                        });
                    }
                    let weak = self.self_ref.get().cloned();
                    let send = |key: String, action: Option<String>| {
                        let (weak, id) = (weak.clone(), id.to_owned());
                        move || {
                            if let Some(inner) = weak.as_ref().and_then(|weak| weak.upgrade()) {
                                inner.notification_event(
                                    &id,
                                    generation,
                                    key.clone(),
                                    action.clone(),
                                );
                            }
                        }
                    };
                    let handlers = notification
                        .actions
                        .into_iter()
                        .map(|action| {
                            let run: crate::app::notifications::Handler =
                                std::sync::Arc::new(send(key.clone(), Some(action.id)));
                            (action.label, run)
                        })
                        .collect();
                    let dismissed: crate::app::notifications::Handler =
                        std::sync::Arc::new(send(key, None));
                    app.notify_owned(raise, handlers, Some(dismissed));
                }
            }
        }
    }
}
