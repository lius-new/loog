//! Completion, resolve and format requests.
use super::*;

impl ExtensionService {
    /// Ask every completion provider registered for the active document's
    /// language. Returns the requests that were actually issued; the answers
    /// arrive as [`Effect::OfferCompletion`].
    #[cfg(test)]
    pub fn request_completion(
        &mut self,
        app: &AppState,
        word_start: usize,
        cursor: usize,
        trigger: Option<char>,
    ) -> (usize, Vec<Effect>) {
        let mut effects = Vec::new();
        let Some(file) = app.workspace.active_document() else {
            return (0, effects);
        };
        let Some(document) = app.workspace.documents.get(&file) else {
            return (0, effects);
        };
        let language = document.meta.lang.definition().name.to_string();
        let mut wanted: Vec<(String, String)> = Vec::new();
        for (owner, package) in &self.packages {
            let allowed = ["documents.read", "languages"]
                .iter()
                .all(|c| self.authorize(package, c).is_ok());
            if !allowed || !package.manifest.has_behaviour() {
                continue;
            }
            for provider in &package.manifest.contributes.language_service.providers {
                if provider.kind == DeclKind::Completion
                    && provider.selector.languages.contains(&language)
                {
                    wanted.push((owner.clone(), provider.id.clone()));
                }
            }
        }
        wanted.sort();
        let doc_id = match self.seen.get(&file) {
            Some(id) => *id,
            None => {
                self.next_document += 1;
                self.seen.insert(file, self.next_document);
                self.next_document
            }
        };
        let mut asked = 0;
        for (owner, provider) in wanted {
            let target = Target {
                file,
                stamp: document.stamp(file),
                resource: document.meta.resource.clone(),
                text: document.buffer.text_snapshot(),
                doc_id,
                version: document.buffer.version(),
                range: None,
                word_start,
                cursor: Some(cursor),
                trigger: trigger.map(|c| c.to_string()),
                item: None,
                item_raw: None,
            };
            let before = self.provider_calls.len();
            self.issue(
                &owner,
                &provider,
                WireKind::Completion,
                target,
                &mut effects,
            );
            if self.provider_calls.values().any(|c| {
                c.extension == owner
                    && c.provider == provider
                    && c.file == file
                    && matches!(c.job.kind, WireKind::Completion)
            }) {
                asked += 1;
            }
            let _ = before;
        }
        (asked, effects)
    }

    /// The snippets that packages contribute for the active document's language.
    /// Packages that were stopped offer nothing; snippets are data, so no grant
    /// is needed.
    pub fn snippet_offers(&mut self, app: &AppState, word_start: usize) -> Vec<Effect> {
        let Some(file) = app.workspace.active_document() else {
            return Vec::new();
        };
        let Some(document) = app.workspace.documents.get(&file) else {
            return Vec::new();
        };
        let language = document.meta.lang.definition().name.to_string();
        let incarnation = document.stamp(file).incarnation;
        let mut found: Vec<(String, String, Vec<serde_json::Value>)> = Vec::new();
        for (owner, package) in &self.packages {
            if package.lifecycle.state() == State::Stopped {
                continue;
            }
            for (id, snippets) in &package.snippets {
                if snippets.language == language {
                    found.push((
                        owner.clone(),
                        id.clone(),
                        crate::features::extensions::snippets::completion_items(snippets),
                    ));
                }
            }
        }
        found.sort_by(|a, b| a.1.cmp(&b.1));
        found
            .into_iter()
            .map(|(owner, id, items)| Effect::OfferSnippets {
                file,
                incarnation,
                word_start,
                source: self.source_for(&owner, &id),
                rank: COMPLETION_RANK,
                items,
            })
            .collect()
    }

    /// The snippets for `language` as completion items, each set with the
    /// number it answers to.
    pub fn snippet_sets(&mut self, language: &str) -> Vec<(u64, Vec<serde_json::Value>)> {
        let mut found: Vec<(String, String, Vec<serde_json::Value>)> = Vec::new();
        for (owner, package) in &self.packages {
            if package.lifecycle.state() == State::Stopped {
                continue;
            }
            for (id, snippets) in &package.snippets {
                if snippets.language == language {
                    let items = crate::features::extensions::snippets::completion_items(snippets);
                    found.push((owner.clone(), id.clone(), items));
                }
            }
        }
        found.sort_by(|a, b| a.1.cmp(&b.1));
        found.into_iter().map(|(owner, id, items)| (self.source_for(&owner, &id), items)).collect()
    }

    /// Execute an accepted item's command only in its owning provider instance.
    pub fn execute_provider_command(&self, source: u64, raw: &serde_json::Value) -> Vec<Effect> {
        let origin = &raw["x-loog"];
        let (Some(extension), Some(provider), Some(name)) = (
            origin["extension"].as_str(),
            origin["provider"].as_str(),
            raw["command"]["command"].as_str(),
        ) else {
            return vec![];
        };
        if self
            .sources
            .get(&(extension.to_owned(), provider.to_owned()))
            != Some(&source)
        {
            return vec![];
        }
        let Some(package) = self
            .packages
            .get(extension)
            .filter(|package| package.lifecycle.accepts(package.lifecycle.generation()))
        else {
            return vec![];
        };
        vec![Effect::Submit(Job::Deliver {
            id: extension.to_owned(),
            generation: package.lifecycle.generation(),
            messages: vec![Inbound::ProviderCommand(
                loog_extension_host::ProviderCommandCall {
                    provider: provider.to_owned(),
                    command: loog_extension_host::ProviderCommand {
                        name: name.to_owned(),
                        arguments: raw["command"]["arguments"].to_string(),
                    },
                },
            )],
        })]
    }

    /// Ask the extension that offered a completion item to complete it. The
    /// `raw` JSON carries the origin; an item whose origin does not match
    /// the source it is filed under is not resolved.
    #[cfg(test)]
    pub fn request_completion_resolve(
        &mut self,
        app: &AppState,
        source: u64,
        raw: &serde_json::Value,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        let origin = &raw["x-loog"];
        let (Some(extension), Some(provider)) =
            (origin["extension"].as_str(), origin["provider"].as_str())
        else {
            return effects;
        };
        if self
            .sources
            .get(&(extension.to_owned(), provider.to_owned()))
            != Some(&source)
        {
            return effects;
        }
        let Some(file) = app.workspace.active_document() else {
            return effects;
        };
        let Some(document) = app.workspace.documents.get(&file) else {
            return effects;
        };
        let text_of = |key: &str| raw[key].as_str().map(str::to_owned);
        let edit_of = |value: &serde_json::Value| {
            Some(loog_extension_host::TextEdit {
                range: loog_extension_host::ByteRange {
                    start: value["start"].as_u64()?,
                    end: value["end"].as_u64()?,
                },
                text: value["text"].as_str()?.to_owned(),
            })
        };
        let item = loog_extension_host::WireCompletionItem {
            label_detail: raw
                .pointer("/labelDetails/detail")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            label_description: raw
                .pointer("/labelDetails/description")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            deprecated: raw["deprecated"].as_bool(),
            preselect: raw["preselect"].as_bool(),
            insert_text_mode: raw["insertTextMode"]
                .as_u64()
                .and_then(|value| u8::try_from(value).ok()),
            label: text_of("label").unwrap_or_default(),
            detail: text_of("detail"),
            documentation: text_of("documentation"),
            kind: raw["kind"].as_u64().map(|k| k as u32),
            insert_text: text_of("insertText"),
            text_edit: edit_of(&origin["text-edit"]),
            additional_text_edits: origin["additional-text-edits"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(&edit_of)
                .collect(),
            insert_text_format: raw["insertTextFormat"]
                .as_u64()
                .and_then(|v| u8::try_from(v).ok()),
            commit_characters: raw["commitCharacters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect(),
            command: raw.get("command").and_then(|c| {
                Some(loog_extension_host::ProviderCommand {
                    name: c["command"].as_str()?.to_owned(),
                    arguments: c["arguments"].to_string(),
                })
            }),
            sort_text: text_of("sortText"),
            filter_text: text_of("filterText"),
            data: origin["data"].as_str().map(str::to_owned),
        };
        let doc_id = self.seen.get(&file).copied().unwrap_or(0);
        let target = Target {
            file,
            stamp: document.stamp(file),
            resource: document.meta.resource.clone(),
            text: document.buffer.text_snapshot(),
            doc_id,
            version: document.buffer.version(),
            range: None,
            word_start: 0,
            cursor: None,
            trigger: None,
            item: Some(item),
            item_raw: Some(raw.clone()),
        };
        self.issue(
            extension,
            provider,
            WireKind::CompletionResolve,
            target,
            &mut effects,
        );
        effects
    }

    /// Request formatting from an extension provider for the active document,
    /// if one is registered for its language. The extension provider wins over
    /// the language server for that language (one provider, never several).
    /// \`None\` means no extension provider applies.
    #[cfg(test)]
    pub fn request_format(&mut self, app: &AppState, selection_only: bool) -> Option<Vec<Effect>> {
        let file = app.workspace.active_document()?;
        let editor = app.workspace.active_editor()?;
        let document = app.workspace.documents.get(&file)?;
        let language = document.meta.lang.definition().name.to_string();
        let mut owners: Vec<&String> = self.packages.keys().collect();
        owners.sort();
        let (owner, provider) = owners.into_iter().find_map(|owner| {
            let package = &self.packages[owner];
            let allowed = ["documents.read", "workspace.edit", "languages"]
                .iter()
                .all(|c| self.authorize(package, c).is_ok());
            allowed
                .then(|| {
                    package
                        .manifest
                        .contributes
                        .language_service
                        .providers
                        .iter()
                        .find(|p| {
                            p.kind == DeclKind::Formatting
                                && p.selector.languages.contains(&language)
                        })
                        .map(|p| (owner.clone(), p.id.clone()))
                })
                .flatten()
        })?;
        let range = if selection_only {
            editor.selection()
        } else {
            None
        };
        let doc_id = match self.seen.get(&file) {
            Some(id) => *id,
            None => {
                self.next_document += 1;
                self.seen.insert(file, self.next_document);
                self.next_document
            }
        };
        let target = Target {
            file,
            stamp: document.stamp(file),
            resource: document.meta.resource.clone(),
            text: document.buffer.text_snapshot(),
            doc_id,
            version: document.buffer.version(),
            range,
            word_start: 0,
            cursor: None,
            trigger: None,
            item: None,
            item_raw: None,
        };
        let mut effects = Vec::new();
        self.issue(
            &owner,
            &provider,
            WireKind::Formatting,
            target,
            &mut effects,
        );
        Some(effects)
    }
}
