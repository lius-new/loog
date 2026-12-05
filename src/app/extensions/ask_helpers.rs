//! Request validation, feed draining and language ask helpers.

use super::*;

pub(super) fn denied<T>(kind: ErrorKind, message: &str) -> Result<T, ExtensionError> {
    Err(ExtensionError::new(kind, message))
}

/// Rejects a task whose program, arguments or environment are malformed or not allowed.
pub(super) fn validate_task_request(
    request: &loog_extension_host::TaskRequest,
) -> Result<(), ExtensionError> {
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
pub(super) fn duplicate_outcome(state: loog_extension_api::ledger::OperationState) -> Outcome {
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
pub(super) fn edit_documents(
    call: &Call,
    edit: &AcceptedEdit,
) -> Result<Vec<DocumentChange>, ExtensionError> {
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
pub(super) fn drain_active_feeds(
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
pub(super) fn call_fits_document(app: &AppState, call: &ProviderCall) -> bool {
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
pub(super) struct Ticket {
    pub(super) request: u64,
    pub(super) token: u64,
}

pub(super) fn provider_job(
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
pub(super) fn bound_resource(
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
pub(super) fn default_deadline_ms(kind: &WireKind) -> u64 {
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
pub(super) fn location_places(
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
pub(super) fn language_range(ask: &LanguageAsk, length: usize) -> Option<Range<usize>> {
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
pub(super) fn ask_timeout_ms(ask: &LanguageAsk) -> u64 {
    ask.timeout
        .unwrap_or(crate::features::providers::DEFAULT_TIMEOUT)
        .as_millis()
        .min(u64::MAX as u128) as u64
}

/// The JSON value of a list-shaped provider answer (locations, symbols, signature,
/// inlay hints, code actions) and how many entries were dropped; `None` for any other answer.
pub(super) fn language_list_value(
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
