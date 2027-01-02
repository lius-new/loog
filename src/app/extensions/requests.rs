//! Language and provider requests issued to the extensions.
use super::*;

/// What a language request adds to the question a provider is asked.
#[derive(Default)]
struct Asked {
    context: Option<loog_extension_host::ProviderContext>,
    timeout_ms: Option<u64>,
}

impl ExtensionService {
    pub(super) fn source_for(&mut self, extension: &str, provider: &str) -> u64 {
        static SOURCES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let key = (extension.to_owned(), provider.to_owned());
        if let Some(source) = self.sources.get(&key) {
            return *source;
        }
        let source = EXTERNAL_SOURCE | SOURCES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.sources.insert(key, source);
        source
    }

    /// Withdraw what an extension published; its provider calls are void.
    pub(super) fn clear_sources(&mut self, extension: &str) -> Vec<Effect> {
        self.pending_workspace_restores.remove(extension);
        self.pending_palette_entries.remove(extension);
        self.pending_recent_entries.remove(extension);
        self.forget_links(extension);
        self.runnables.remove(extension);
        self.retire_workspaces(extension);
        if let Some(package) = self.packages.get_mut(extension) {
            package.document_views.clear();
            package.feeds.clear();
            package.documents_initialized = false;
            package.provider_configurations.clear();
            package.provider_revision += 1;
            package.pending_saved.clear();
            package.pending_files.clear();
        }
        // Language requests waiting on this extension are told there is no answer.
        let mut gone = self.pump_workspaces();
        gone.extend(self.end_invocations(extension));
        gone.push(Effect::ClearNotifications {
            id: extension.to_owned(),
        });
        let chains = self
            .save_calls
            .iter()
            .filter(|(request, _)| {
                self.provider_calls
                    .get(request)
                    .is_some_and(|call| call.extension == extension)
            })
            .map(|(_, chain)| *chain)
            .collect::<Vec<_>>();
        for chain in chains {
            self.fail(chain, format!("{extension} is not running"), &mut gone);
        }
        if self.ui_events.remove(extension).is_some() {
            gone.push(Effect::ClearUi {
                session: self.ui_session,
                owner: extension.to_owned(),
            });
        }
        for (request, call) in &self.provider_calls {
            if call.extension == extension
                && let Some(token) = self.language_calls.get(request)
            {
                gone.push(Effect::LanguageAnswer {
                    token: *token,
                    answer: None,
                });
            }
        }
        self.language_calls.retain(|request, _| {
            self.provider_calls
                .get(request)
                .is_none_or(|c| c.extension != extension)
        });
        self.provider_calls
            .retain(|_, call| call.extension != extension);
        self.provider_seen
            .retain(|(owner, _, _), _| owner != extension);
        self.queued
            .retain(|request| self.provider_calls.contains_key(request));
        gone.extend(
            self.sources
                .iter()
                .filter(|((owner, _), _)| owner == extension)
                .map(|(_, source)| Effect::ClearDiagnostics { source: *source }),
        );
        self.sources.retain(|(owner, _), _| owner != extension);
        gone
    }

    /// The providers that answer `feature` for documents in `language`, as
    /// (extension, provider id). Only packages that may read documents and
    /// declared the language capability count.
    pub fn language_providers(
        &self,
        feature: crate::features::language_service::request::Feature,
        language: &str,
    ) -> Vec<(String, String)> {
        self.language_providers_for(feature, language, None)
    }

    fn language_providers_for(
        &self,
        feature: crate::features::language_service::request::Feature,
        language: &str,
        resource: Option<&loog_workspace_api::ResourceRef>,
    ) -> Vec<(String, String)> {
        let Some((_, declared)) = language_kinds(feature) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (owner, package) in &self.packages {
            let allowed = ["documents.read", "languages"]
                .iter()
                .all(|c| self.authorize(package, c).is_ok());
            let allowed = allowed
                && (!matches!(
                    feature,
                    crate::features::language_service::request::Feature::Formatting
                        | crate::features::language_service::request::Feature::RangeFormatting
                        | crate::features::language_service::request::Feature::OnTypeFormatting
                        | crate::features::language_service::request::Feature::Rename
                ) || self.authorize(package, "workspace.edit").is_ok());
            if !allowed || !package.manifest.has_behaviour() {
                continue;
            }
            for provider in &package.manifest.contributes.language_service.providers {
                // Resource bindings describe their own availability; a local
                // server stopping must not disable another environment's client.
                let provided = resource.is_some_and(|r| r.environment().is_some());
                let configuration = self.provider_configuration(package, &provider.id, resource);
                if provider.kind == declared
                    && (!provided || self.resource_provider_bound(owner, &provider.id))
                    && super::language::supports_mode(feature, configuration)
                    && (feature == crate::features::language_service::request::Feature::WorkspaceSymbol || provider.selector.languages.iter().any(|l| l == language))
                    && !matches!(package.lifecycle.state(), State::Stopped | State::Failed)
                    && configuration.is_none_or(|c| c.enabled && (feature != crate::features::language_service::request::Feature::PrepareRename || c.prepare) && (!matches!(feature, crate::features::language_service::request::Feature::CodeActionResolve | crate::features::language_service::request::Feature::CodeLensResolve) || c.resolve))
                {
                    found.push((owner.clone(), provider.id.clone()));
                }
            }
        }
        found.sort();
        found
    }

    pub(super) fn matching_language_providers(
        &self,
        feature: crate::features::language_service::request::Feature,
        language: &str,
        target: Option<u64>,
        server: Option<&str>,
    ) -> Vec<(String, String)> {
        self.matching_language_providers_for(feature, language, target, server, None)
    }

    pub(super) fn matching_language_providers_for(
        &self,
        feature: crate::features::language_service::request::Feature,
        language: &str,
        target: Option<u64>,
        server: Option<&str>,
        resource: Option<&loog_workspace_api::ResourceRef>,
    ) -> Vec<(String, String)> {
        let mut providers = self.language_providers_for(feature, language, resource).into_iter().filter(|(owner, provider)| {
            target.is_none_or(|id| self.sources.iter().any(|((source_owner, source_provider), source)| *source == id && source_owner == owner && (source_provider == provider || feature == crate::features::language_service::request::Feature::ExecuteCommand))) && server.is_none_or(|name| name == owner || name == provider || self.provider_configuration(&self.packages[owner], provider, resource).is_some_and(|c|c.aliases.iter().any(|alias|alias == name)))
        }).collect::<Vec<_>>();
        if target.is_none()
            && server.is_none()
            && let Some((_, kind)) = language_kinds(feature)
            && let Ok(serde_json::Value::String(key)) = serde_json::to_value(kind)
            && let Some(order) = self
                .language_preferences
                .get(language)
                .and_then(|s| s.providers.get(&key))
            && !order.is_empty()
        {
            let mut arranged = Vec::new();
            for wanted in order {
                for candidate in &providers {
                    let named = |id: &str| id == candidate.0 || id == candidate.1;
                    if (named(wanted) || (wanted == "..." && !order.iter().any(|id| named(id))))
                        && !arranged.contains(candidate)
                    {
                        arranged.push(candidate.clone());
                    }
                }
            }
            providers = arranged;
        }
        if feature.merge() == crate::features::language_service::request::Merge::Primary {
            providers.truncate(1);
        }
        providers
    }

    /// The id extensions know a document by: a resource document's own, or a
    /// local one's, assigned on first sight.
    fn language_document_id(
        &mut self,
        app: &AppState,
        file: FileId,
        resource: &loog_workspace_api::ResourceRef,
    ) -> Option<u64> {
        if resource.environment().is_some() {
            let descriptor = self.describe_resource_document(app, file)?;
            return Some(descriptor.stamp.document);
        }
        Some(match self.seen.get(&file) {
            Some(id) => *id,
            None => {
                self.next_document += 1;
                self.seen.insert(file, self.next_document);
                self.next_document
            }
        })
    }

    /// Ask the providers for a language feature of one state of a document.
    /// Returns how many were asked; each of those ends in an
    /// [`Effect::LanguageAnswer`] with `token`, also when it fails or is cut off.
    pub fn request_language(
        &mut self,
        app: &AppState,
        ask: &LanguageAsk,
        token: u64,
        effects: &mut Vec<Effect>,
    ) -> usize {
        let Some((kind, _)) = language_kinds(ask.feature) else {
            return 0;
        };
        let found = app
            .workspace
            .documents
            .iter()
            .find(|(_, d)| d.meta.resource == ask.resource);
        let Some((file, document)) = found.map(|(file, d)| (*file, d)) else {
            return 0;
        };
        if !document.within_language_limit(
            app.preferences
                .values()
                .language_features
                .max_document_bytes,
        ) {
            return 0;
        }
        // Only the state the request was made for; a document that moved on is not asked.
        let now = document.stamp(file);
        if (now.incarnation, now.version) != (ask.stamp.incarnation, ask.stamp.version) {
            return 0;
        }
        let language = document.meta.lang.definition().name.to_string();
        let Some(doc_id) = self.language_document_id(app, file, &ask.resource) else {
            return 0;
        };
        let text = document.buffer.text_snapshot();
        let range = language_range(ask, text.len());
        let mut asked = 0;
        for (rank, (owner, provider)) in self
            .matching_language_providers_for(
                ask.feature,
                &language,
                ask.target,
                ask.server.as_deref(),
                Some(&ask.resource),
            )
            .into_iter()
            .enumerate()
        {
            let target = Target {
                file,
                stamp: document.stamp(file),
                resource: ask.resource.clone(),
                text: text.clone(),
                doc_id,
                version: document.buffer.version(),
                range: range.clone(),
                word_start: crate::features::language_service::completion::word_start(
                    &text,
                    ask.start.min(text.len()),
                ),
                cursor: Some(ask.start),
                trigger: ask
                    .extra
                    .get("ch")
                    .or_else(|| ask.extra.pointer("/context/triggerCharacter"))
                    .and_then(|v| v.as_str())
                    .map(str::to_owned),
                item: (ask.feature
                    == crate::features::language_service::request::Feature::CompletionResolve)
                    .then(|| language::completion_item(&ask.extra))
                    .flatten(),
                item_raw: (ask.feature
                    == crate::features::language_service::request::Feature::CompletionResolve)
                    .then(|| ask.extra.clone()),
            };
            let request = self.next_request + 1;
            self.issue_context(
                &owner,
                &provider,
                kind,
                target,
                Asked {
                    context: Some(language::context(ask, &text)),
                    timeout_ms: Some(ask_timeout_ms(ask)),
                },
                effects,
            );
            if self.provider_calls.contains_key(&request) {
                self.provider_calls.get_mut(&request).unwrap().rank = COMPLETION_RANK + rank;
                self.language_calls.insert(request, token);
                asked += 1;
            }
        }
        asked
    }

    /// Turn a provider's answer to a language request into the reply a server
    /// would give. `None` when it is late, for another state, or empty.
    pub(super) fn language_reply(
        &mut self,
        app: &AppState,
        id: &str,
        call: &ProviderCall,
        answer: Provided,
    ) -> Option<LanguageAnswer> {
        use providers::language as lang;
        let compatible = call_fits_document(app, call);
        if (self.clock)() > call.deadline || !compatible {
            return None;
        }
        let text = call.text.as_str();
        let (value, dropped) = match answer {
            Provided::Completions {
                items, incomplete, ..
            } => {
                let index = self.position_indices.index(&call.text);
                let (items, dropped) =
                    language::completions(&call.extension, &call.provider, text, &index, items);
                (
                    if matches!(call.job.kind, WireKind::CompletionResolve) {
                        items.into_iter().next()?
                    } else {
                        let mut list = serde_json::Map::with_capacity(2);
                        list.insert("isIncomplete".into(), incomplete.into());
                        list.insert("items".into(), serde_json::Value::Array(items));
                        serde_json::Value::Object(list)
                    },
                    dropped,
                )
            }
            Provided::Language { answer, .. } => {
                // COMPAT(native-language-answers): The base union embeds native
                // paths in navigation and workspace edits. Keep those variants
                // local-only for old components; typed workspace results replace
                // them for resources. Path-free union variants work in either
                // environment. No base ABI removal version is scheduled.
                if call.resource.local_path().is_none()
                    && !matches!(
                        &answer,
                        loog_extension_host::WireLanguageAnswer::RenameTarget(_)
                            | loog_extension_host::WireLanguageAnswer::DocumentHighlights(_)
                            | loog_extension_host::WireLanguageAnswer::Folds(_)
                            | loog_extension_host::WireLanguageAnswer::Selections(_)
                            | loog_extension_host::WireLanguageAnswer::Signatures(_)
                            | loog_extension_host::WireLanguageAnswer::Highlights(_)
                            | loog_extension_host::WireLanguageAnswer::Completed
                    )
                {
                    return None;
                }
                // A refused answer reaches the user only as "the server gave no
                // result"; the reason goes to stderr for whoever runs from a terminal.
                if let Err(error) =
                    self.validate_language_answer(app, self.packages.get(id)?, &answer)
                {
                    eprintln!("{id}: language answer refused: {error}");
                    return None;
                }
                let Some(value) = language::answer(text, answer, call.job.context.as_ref()) else {
                    eprintln!("{id}: language answer could not be converted (range or path)");
                    return None;
                };
                (value, 0)
            }
            Provided::Edits { mut edits, .. } => {
                if let Some(range) = &call.range {
                    edits.retain(|e| {
                        e.range.start >= range.start as u64 && e.range.end <= range.end as u64
                    });
                }
                (language::edits(text, edits)?, 0)
            }
            Provided::Hover { answer, .. } => (
                lang::hover_indexed(
                    text,
                    &lang::Hover {
                        contents: answer.as_ref()?.contents.clone(),
                        range: answer
                            .as_ref()?
                            .range
                            .map(|r| (r.start as usize, r.end as usize)),
                    },
                    &self.position_indices.index(&call.text),
                )?,
                0,
            ),
            other => language_list_value(call, other)?,
        };
        if dropped > 0
            && let Some(package) = self.packages.get_mut(id)
        {
            let note =
                format!("{dropped} entr(ies) of an answer could not be placed and were dropped");
            crate::features::output::extension_log(id, crate::features::output::Level::Warn, &note);
            package.logs.push((1, note));
        }
        let source = self.source_for(&call.extension, &call.provider);
        Some(LanguageAnswer {
            source,
            provider: call.provider.clone(),
            value,
            rank: call.rank,
        })
    }

    /// Ask one provider about one state of a document. A newer request for the
    /// same provider and document replaces an older one; waiting for a cold
    /// activation never extends the deadline fixed here (design §6.3).
    pub(super) fn issue(
        &mut self,
        owner: &str,
        provider: &str,
        kind: WireKind,
        target: Target,
        effects: &mut Vec<Effect>,
    ) {
        self.issue_context(owner, provider, kind, target, Asked::default(), effects);
    }

    /// Cancels the open requests this one replaces: the same kind of question
    /// to the same provider about the same document.
    fn supersede_calls(
        &mut self,
        owner: &str,
        provider: &str,
        kind: &WireKind,
        file: FileId,
        effects: &mut Vec<Effect>,
    ) {
        let replaces = matches!(
            *kind,
            WireKind::Diagnostics
                | WireKind::Highlights
                | WireKind::Completion
                | WireKind::Hover
                | WireKind::SignatureHelp
                | WireKind::DocumentHighlights
                | WireKind::CodeActions
                | WireKind::InlayHints
                | WireKind::FoldingRanges
                | WireKind::CodeLens
                | WireKind::DocumentSymbols
                | WireKind::PrepareRename
        );
        let superseded = self
            .provider_calls
            .iter()
            .filter(|(_, call)| {
                replaces
                    && call.extension == owner
                    && call.provider == provider
                    && call.file == file
                    && std::mem::discriminant(&call.job.kind) == std::mem::discriminant(kind)
            })
            .map(|(request, _)| *request)
            .collect::<Vec<_>>();
        for request in superseded {
            self.cancel_provider(request, effects);
        }
        self.queued
            .retain(|queued| self.provider_calls.contains_key(queued));
    }

    /// Whether `owner` already has too many requests open, in which case the
    /// provider is not asked and the reason is logged.
    fn refuse_when_busy(&mut self, owner: &str, provider: &str) -> bool {
        // One extension never has more than this many requests open at once; the
        // newest is refused, as if it had no answer, rather than queued without end.
        let open = self
            .provider_calls
            .values()
            .filter(|call| call.extension == owner)
            .count();
        if open >= MAX_PROVIDER_CALLS {
            if let Some(package) = self.packages.get_mut(owner) {
                let note = format!("too many open requests; {provider} was not asked");
                crate::features::output::extension_log(
                    owner,
                    crate::features::output::Level::Warn,
                    &note,
                );
                package.logs.push((1, note));
            }
            return true;
        }
        false
    }

    fn issue_context(
        &mut self,
        owner: &str,
        provider: &str,
        kind: WireKind,
        target: Target,
        asked: Asked,
        effects: &mut Vec<Effect>,
    ) {
        let Asked {
            context,
            timeout_ms,
        } = asked;
        self.next_request += 1;
        self.next_token += 1;
        let (request, token) = (self.next_request, self.next_token);
        self.supersede_calls(owner, provider, &kind, target.file, effects);
        if self.refuse_when_busy(owner, provider) {
            return;
        }
        let now = (self.clock)();
        let limit = timeout_ms.unwrap_or_else(|| default_deadline_ms(&kind));
        let Some(package) = self.packages.get_mut(owner) else {
            return;
        };
        if target.resource.environment().is_none()
            && package
                .provider_configurations
                .get(provider)
                .is_some_and(|c| !c.enabled)
        {
            return;
        }
        let generation = package.lifecycle.generation();
        let resource = if target.resource.environment().is_some() {
            let Some(descriptor) = bound_resource(
                &mut self.resource_documents,
                owner,
                provider,
                generation,
                &target,
            ) else {
                return;
            };
            Some(descriptor)
        } else {
            None
        };
        let job = provider_job(
            Ticket { request, token },
            provider,
            kind,
            &target,
            resource,
            context,
            limit,
        );
        let mut load = None;
        match package.lifecycle.state() {
            State::Active => effects.push(Effect::Submit(Job::Provide {
                id: owner.to_owned(),
                generation,
                job: Box::new(job.clone()),
            })),
            State::Dormant => {
                let _ = package.lifecycle.activating();
                load = Some(load_job(
                    owner.to_owned(),
                    generation,
                    package,
                    &LoadEnv {
                        cache: &self.cache,
                        limits: self.guest_limits,
                        grants: &self.grants,
                        storage_dir: &self.storage_dir,
                    },
                ));
                self.queued.push(request);
            }
            State::Activating => self.queued.push(request),
            _ => return,
        }
        effects.extend(load.map(Effect::Submit));
        self.provider_calls.insert(
            request,
            ProviderCall {
                extension: owner.to_owned(),
                generation,
                provider: provider.to_owned(),
                file: target.file,
                stamp: target.stamp,
                resource: target.resource,
                text: target.text,
                doc_id: target.doc_id,
                deadline: now + limit,
                range: target.range,
                word_start: target.word_start,
                item_raw: target.item_raw,
                job,
                rank: COMPLETION_RANK,
            },
        );
    }

    /// Ask diagnostics providers about documents whose state they have not seen.
    pub(super) fn request_diagnostics(
        &mut self,
        app: &AppState,
        current: &[(FileId, String, String, u64)],
        effects: &mut Vec<Effect>,
    ) {
        let owners = self.background_providers();
        for (file, path, language, version) in current {
            // A provider answers about a file.
            if path.is_empty() {
                continue;
            }
            if !app.workspace.documents[file].within_language_limit(
                app.preferences
                    .values()
                    .language_features
                    .max_document_bytes,
            ) {
                continue;
            }
            let Some(doc_id) = self.seen.get(file).copied() else {
                continue;
            };
            for (owner, provider, languages, kind) in &owners {
                if !languages.contains(language) {
                    continue;
                }
                if self.background_calls_full(owner) {
                    continue;
                }
                let key = (owner.clone(), provider.clone(), doc_id);
                let document = &app.workspace.documents[file];
                let stamp = document.stamp(*file);
                if self.provider_seen.get(&key) == Some(&stamp) {
                    continue;
                }
                let target = Target {
                    file: *file,
                    stamp: document.stamp(*file),
                    resource: loog_workspace_api::ResourceRef::local(path),
                    text: document.buffer.text_snapshot(),
                    doc_id,
                    version: *version,
                    range: None,
                    word_start: 0,
                    cursor: None,
                    trigger: None,
                    item: None,
                    item_raw: None,
                };
                self.issue(
                    owner,
                    provider,
                    if *kind == DeclKind::Highlights {
                        WireKind::Highlights
                    } else {
                        WireKind::Diagnostics
                    },
                    target,
                    effects,
                );
                if self.provider_calls.contains_key(&self.next_request) {
                    self.provider_seen.insert(key, stamp);
                }
            }
        }
    }

    /// The diagnostics and highlights providers that may be asked in the
    /// background: (extension, provider, languages, kind).
    fn background_providers(&self) -> Vec<(String, String, Vec<String>, DeclKind)> {
        self.packages
            .iter()
            .filter(|(_, p)| {
                !matches!(
                    p.lifecycle.state(),
                    State::Stopped | State::Failed | State::Stopping
                ) && ["documents.read", "languages"]
                    .iter()
                    .all(|c| self.authorize(p, c).is_ok())
            })
            .flat_map(|(owner, p)| {
                p.manifest
                    .contributes
                    .language_service
                    .providers
                    .iter()
                    .filter(|d| {
                        matches!(d.kind, DeclKind::Diagnostics | DeclKind::Highlights)
                            && p.provider_configurations
                                .get(&d.id)
                                .is_none_or(|c| c.enabled)
                    })
                    .map(move |d| {
                        (
                            owner.clone(),
                            d.id.clone(),
                            d.selector.languages.clone(),
                            d.kind,
                        )
                    })
            })
            .collect()
    }

    /// Whether `owner` has too many requests open, in total or in the background.
    fn background_calls_full(&self, owner: &str) -> bool {
        let open = |only_background: bool| {
            self.provider_calls
                .values()
                .filter(|call| {
                    call.extension == owner
                        && (!only_background
                            || matches!(
                                call.job.kind,
                                WireKind::Diagnostics | WireKind::Highlights
                            ))
                })
                .count()
        };
        open(false) >= MAX_PROVIDER_CALLS || open(true) >= MAX_BACKGROUND_CALLS
    }
}
