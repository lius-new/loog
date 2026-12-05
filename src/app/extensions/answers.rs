//! Provider answers that came back from the workers.
use super::*;

impl ExtensionService {
    pub(super) fn provided(
        &mut self,
        app: &mut AppState,
        id: &str,
        generation: u64,
        answer: Provided,
    ) -> Vec<Effect> {
        let request = answer.request();
        let Some(call) = self.provider_calls.get(&request) else {
            return Vec::new();
        };
        if call.extension != id || call.generation != generation {
            return Vec::new();
        }
        let call = self.provider_calls.remove(&request).expect("checked above");
        let language = self.language_calls.remove(&request);
        if !self
            .packages
            .get(id)
            .is_some_and(|p| p.lifecycle.accepts(generation))
        {
            return language
                .map(|token| Effect::LanguageAnswer {
                    token,
                    answer: None,
                })
                .into_iter()
                .collect();
        }
        if let Some(token) = language {
            // An answer of the wrong shape for its request is no answer.
            let fits = matches!(
                (&call.job.kind, &answer),
                (WireKind::Hover, Provided::Hover { .. })
                    | (
                        WireKind::Completion | WireKind::CompletionResolve,
                        Provided::Completions { .. }
                    )
                    | (WireKind::Definition, Provided::Locations { .. })
                    | (WireKind::DocumentSymbols, Provided::Symbols { .. })
                    | (WireKind::SignatureHelp, Provided::Signature { .. })
                    | (WireKind::InlayHints, Provided::InlayHints { .. })
                    | (WireKind::CodeActions, Provided::CodeActions { .. })
            ) || language::fits(&call.job.kind, &answer);
            let answer = if fits {
                self.language_reply(app, id, &call, answer)
            } else {
                None
            };
            return vec![Effect::LanguageAnswer { token, answer }];
        }
        if matches!(call.job.kind, WireKind::Save) {
            return match answer {
                Provided::Edits { edits, .. } => self.save_answered(app, request, edits),
                _ => {
                    let mut effects = Vec::new();
                    if let Some(chain) = self.save_calls.remove(&request) {
                        self.fail(
                            chain,
                            "unexpected answer from a save participant".into(),
                            &mut effects,
                        );
                    }
                    effects
                }
            };
        }
        let formatting = matches!(call.job.kind, WireKind::Formatting);
        let completion = matches!(
            call.job.kind,
            WireKind::Completion | WireKind::CompletionResolve
        );
        if completion {
            return self.completion_answered(app, id, call, answer);
        }
        // An answer that came too late, or describes a state that is gone, is
        // never shown. For diagnostics the current state is asked about again, so
        // a slow cold start still ends with findings for what is on screen.
        let too_late = (self.clock)() > call.deadline;
        let current = app
            .workspace
            .documents
            .get(&call.file)
            .filter(|document| document.meta.resource == call.resource)
            .map(|d| d.stamp(call.file));
        if too_late || current != Some(call.stamp) {
            return self.stale_answer(app, call, too_late, formatting);
        }
        self.current_answer(app, id, call, answer, formatting)
    }

    /// A completion answer: offered while it still serves the word being completed.
    fn completion_answered(
        &mut self,
        app: &AppState,
        id: &str,
        call: ProviderCall,
        answer: Provided,
    ) -> Vec<Effect> {
        // Typing continues while a provider works, so the text may have moved on;
        // the answer still serves the session while the word being completed is
        // the same. A document that was closed and reopened is a different one.
        let same_life = app
            .workspace
            .documents
            .get(&call.file)
            .is_some_and(|d| d.stamp(call.file).incarnation == call.stamp.incarnation);
        let source = self.source_for(&call.extension, &call.provider);
        let offer = |items| Effect::OfferCompletion {
            file: call.file,
            incarnation: call.stamp.incarnation,
            word_start: call.word_start,
            source,
            rank: COMPLETION_RANK,
            items,
        };
        let on_time = (self.clock)() <= call.deadline && same_life;
        match answer {
            Provided::Completions {
                items, incomplete, ..
            } => {
                let offered: Vec<providers::Offered> = items
                    .into_iter()
                    .map(|i| providers::Offered {
                        label: i.label,
                        label_detail: i.label_detail,
                        label_description: i.label_description,
                        deprecated: i.deprecated,
                        preselect: i.preselect,
                        insert_text_mode: i.insert_text_mode,
                        detail: i.detail,
                        documentation: i.documentation,
                        kind: i.kind,
                        insert_text: i.insert_text,
                        text_edit: i.text_edit.map(|edit| {
                            (
                                edit.range.start as usize..edit.range.end as usize,
                                edit.text,
                            )
                        }),
                        additional_text_edits: i
                            .additional_text_edits
                            .into_iter()
                            .map(|edit| {
                                (
                                    edit.range.start as usize..edit.range.end as usize,
                                    edit.text,
                                )
                            })
                            .collect(),
                        insert_text_format: i.insert_text_format,
                        commit_characters: i.commit_characters,
                        command: i.command.map(|command| (command.name, command.arguments)),
                        sort_text: i.sort_text,
                        filter_text: i.filter_text,
                        data: i.data,
                    })
                    .collect();
                let (json, dropped) = providers::completion_json(
                    &call.extension,
                    &call.provider,
                    &call.text,
                    &offered,
                );
                if dropped > 0
                    && let Some(package) = self.packages.get_mut(id)
                {
                    package
                        .logs
                        .push((1, format!("{dropped} completion item(s) were dropped")));
                }
                match (call.job.kind, call.item_raw.clone()) {
                    (WireKind::CompletionResolve, Some(raw)) if on_time => json
                        .into_iter()
                        .next()
                        .map(|item| vec![Effect::ResolvedCompletion { source, raw, item }])
                        .unwrap_or_default(),
                    (WireKind::CompletionResolve, _) => Vec::new(),
                    _ if on_time => vec![offer(Some((json, incomplete)))],
                    _ => vec![offer(None)],
                }
            }
            _ => vec![offer(None)],
        }
    }

    /// An answer that came too late or describes a state that is gone. It is
    /// never shown; diagnostics ask again about what is on screen now.
    fn stale_answer(
        &mut self,
        app: &AppState,
        call: ProviderCall,
        too_late: bool,
        formatting: bool,
    ) -> Vec<Effect> {
        self.provider_seen
            .remove(&(call.extension.clone(), call.provider.clone(), call.doc_id));
        if formatting {
            return vec![Effect::Error(if too_late {
                "Format: the provider answered too late".into()
            } else {
                "Format: the document changed while the provider worked".into()
            })];
        }
        let mut effects = Vec::new();
        if let Some(document) = app.workspace.documents.get(&call.file) {
            let version = document.buffer.version();
            self.provider_seen.insert(
                (call.extension.clone(), call.provider.clone(), call.doc_id),
                document.stamp(call.file),
            );
            let target = Target {
                file: call.file,
                stamp: document.stamp(call.file),
                resource: call.resource.clone(),
                text: document.buffer.text_snapshot(),
                doc_id: call.doc_id,
                version,
                range: None,
                word_start: 0,
                cursor: None,
                trigger: None,
                item: None,
                item_raw: None,
            };
            self.issue(
                &call.extension,
                &call.provider,
                call.job.kind,
                target,
                &mut effects,
            );
        }
        return effects;
    }

    /// An answer for the current document: highlights, diagnostics or format edits.
    fn current_answer(
        &mut self,
        app: &mut AppState,
        id: &str,
        call: ProviderCall,
        answer: Provided,
        formatting: bool,
    ) -> Vec<Effect> {
        match answer {
            Provided::Language {
                answer: loog_extension_host::WireLanguageAnswer::Highlights(items),
                ..
            } if matches!(call.job.kind, WireKind::Highlights) => {
                let mut spans = items
                    .into_iter()
                    .filter_map(|item| {
                        let start = usize::try_from(item.range.start).ok()?;
                        let end = usize::try_from(item.range.end).ok()?;
                        if start >= end
                            || end > call.text.len()
                            || !call.text.is_char_boundary(start)
                            || !call.text.is_char_boundary(end)
                        {
                            return None;
                        }
                        Some(crate::features::syntax::TokenSpan {
                            range: start..end,
                            class: Some(crate::features::highlighting::HighlightId::from_name(
                                &item.theme,
                            )?),
                        })
                    })
                    .collect::<Vec<_>>();
                spans.sort_by_key(|s| (s.range.start, s.range.end));
                if spans
                    .windows(2)
                    .any(|pair| pair[0].range.end > pair[1].range.start)
                {
                    return vec![Effect::Error(format!("{id}: overlapping highlight ranges"))];
                }
                let source = self.source_for(&call.extension, &call.provider);
                vec![Effect::PublishHighlights {
                    source,
                    resource: call.resource,
                    stamp: call.stamp,
                    length: call.text.len(),
                    items: spans,
                }]
            }
            Provided::Diagnostics { items, .. } if !formatting => {
                self.diagnostics_answered(id, call, items)
            }
            Provided::Edits { edits, .. } if formatting => {
                let mut changes: Vec<(Range<usize>, String)> = edits
                    .into_iter()
                    .map(|e| (e.range.start as usize..e.range.end as usize, e.text))
                    .collect();
                if let Some(range) = &call.range {
                    changes = providers::within(changes, range);
                }
                if changes.is_empty() {
                    return vec![Effect::Toast("Format: nothing to change".into())];
                }
                let transaction = TextTransaction {
                    title: "Format".into(),
                    documents: vec![DocumentChange {
                        file: call.file,
                        stamp: call.stamp,
                        edits: changes,
                    }],
                };
                match workspace_edits::commit(app, &transaction, &self.limits) {
                    Ok(_) => Vec::new(),
                    Err(error) => vec![Effect::Error(format!("Format: {error}"))],
                }
            }
            _ => vec![Effect::Error(format!(
                "{id}: the answer does not match the request"
            ))],
        }
    }

    /// Diagnostics for the current document, converted to byte ranges.
    fn diagnostics_answered(
        &mut self,
        id: &str,
        call: ProviderCall,
        items: Vec<loog_extension_host::WireDiagnostic>,
    ) -> Vec<Effect> {
        let reported: Vec<Reported> = items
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
        let converted = providers::convert(&call.text, &reported, &call.provider);
        let source = self.source_for(&call.extension, &call.provider);
        let mut effects = vec![Effect::PublishDiagnostics {
            source,
            resource: call.resource.clone(),
            stamp: call.stamp,
            text: call.text.clone(),
            items: converted.diagnostics,
        }];
        if converted.dropped > 0
            && let Some(package) = self.packages.get_mut(id)
        {
            let note = format!(
                "{} diagnostic(s) could not be placed and were dropped",
                converted.dropped
            );
            crate::features::output::extension_log(id, crate::features::output::Level::Warn, &note);
            package.logs.push((1, note));
        }
        effects.shrink_to_fit();
        effects
    }
}
