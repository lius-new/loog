//! Document event feeds to the extensions that subscribed.
use super::*;

impl ExtensionService {
    /// Compare the open documents with what each subscribed package has been
    /// told and deliver the difference (design §7.3, §8.1). The continuity
    /// rules live in `DocumentStream`: contiguous changes merge, gaps become
    /// a resync, and open/close are boundaries.
    pub fn observe(&mut self, app: &AppState) -> Vec<Effect> {
        self.language_preferences = app.preferences.values().languages.clone();
        self.position_indices.prune();
        let mut effects = self.activate_on_start();
        effects.extend(self.sync_roots(app));
        effects.extend(self.observe_resource_documents(app));
        let stale = self
            .provider_calls
            .iter()
            .filter(|(_, call)| {
                app.workspace.documents.get(&call.file).is_none_or(|d| {
                    d.incarnation != call.stamp.incarnation
                        || d.meta.resource != call.resource
                        || d.meta.language_generation != call.stamp.language_generation
                        || (!matches!(
                            call.job.kind,
                            WireKind::Completion
                                | WireKind::CompletionResolve
                                | WireKind::Save
                                | WireKind::ExecuteCommand
                        ) && d.buffer.version() != call.stamp.version)
                })
            })
            .map(|(request, _)| *request)
            .collect::<Vec<_>>();
        for request in stale {
            self.cancel_provider(request, &mut effects);
        }
        let document_events = self.observe_documents(app);
        effects.extend(self.sync_document_views(app));
        effects.extend(self.sync_selection(app));
        effects.extend(document_events);
        effects
    }

    /// Wake, once, the extensions that asked to start with the application (design §8.1).
    fn activate_on_start(&mut self) -> Vec<Effect> {
        let due: Vec<String> = self
            .packages
            .iter()
            .filter(|(id, package)| {
                !self.started.contains(*id)
                    && !package.disabled
                    && package.lifecycle.state() == State::Dormant
                    && wants(&package.manifest, "application.start")
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut effects = Vec::new();
        for id in due {
            self.started.insert(id.clone());
            let Some(package) = self.packages.get_mut(&id) else {
                continue;
            };
            let generation = package.lifecycle.generation();
            let _ = package.lifecycle.activating();
            effects.push(Effect::Submit(load_job(
                id,
                generation,
                package,
                &LoadEnv {
                    cache: &self.cache,
                    limits: self.guest_limits,
                    grants: &self.grants,
                    storage_dir: &self.storage_dir,
                },
            )));
        }
        effects
    }

    fn observe_documents(&mut self, app: &AppState) -> Vec<Effect> {
        let grants = &self.grants;
        let has_providers = self.packages.values().any(|p| {
            p.manifest.has_behaviour()
                && !p.manifest.contributes.language_service.providers.is_empty()
        });
        let has_readers = self
            .packages
            .values()
            .any(|p| p.lifecycle.state() == State::Active && documents::allowed(&self.grants, p));
        if !has_providers
            && !has_readers
            && !self
                .packages
                .values()
                .any(|p| document_events_of(grants, p))
        {
            return Vec::new();
        }
        let mut current = Vec::new();
        for (file, document) in app.workspace.documents.iter().filter(|(_, d)| d.is_text()) {
            // COMPAT(local-document-interface): The base DocumentRef path is a
            // native path. Only local documents enter this projection; provided
            // documents require a resource-aware interface. Remove with the base
            // document ABI; no removal version is scheduled.
            let Some(path) = document.meta.local_path() else {
                continue;
            };
            current.push((
                *file,
                path.display().to_string(),
                document.meta.lang.definition().name.to_string(),
                document.buffer.version(),
            ));
        }
        self.document_languages = current
            .iter()
            .map(|(_, path, language, _)| (PathBuf::from(path), language.clone()))
            .collect();
        let ids = self.feed_documents(app, &current);
        self.close_feeds(&current, &ids);
        let mut effects = self.drain_feeds(&ids);
        if has_providers {
            self.request_diagnostics(app, &current, &mut effects);
        }
        effects
    }

    /// Registers every open document with the packages that hear about it and
    /// returns their ids. A package sees a document of a language it serves.
    fn feed_documents(
        &mut self,
        app: &AppState,
        current: &[(FileId, String, String, u64)],
    ) -> Vec<u64> {
        let grants = &self.grants;
        let mut ids = Vec::new();
        for (file, path, language, version) in current {
            let id = match self.seen.get(file) {
                Some(id) => *id,
                None => {
                    self.next_document += 1;
                    self.seen.insert(*file, self.next_document);
                    self.next_document
                }
            };
            ids.push(id);
            let document = &app.workspace.documents[file];
            let synchronized = document.within_language_limit(
                app.preferences
                    .values()
                    .language_features
                    .max_document_bytes,
            );
            // A package for some languages hears only about their documents, so a document
            // of another language neither feeds it nor wakes it.
            for package in self
                .packages
                .values_mut()
                .filter(|p| document_events_of(grants, p) && serves(&p.manifest, language))
            {
                let feed = package.feeds.entry(id).or_insert_with(|| {
                    let mut stream = DocumentStream::new(FEED_MAX_EDITS, FEED_MAX_MESSAGES);
                    stream.open(*version);
                    Feed {
                        stream,
                        path: path.clone(),
                        language: language.clone(),
                        variant: Some(document.meta.lang.variant_name().to_owned()),
                        language_generation: document.meta.language_generation,
                        version: *version,
                        incarnation: document.incarnation,
                        synchronized,
                    }
                });
                if feed.incarnation != document.incarnation
                    || feed.path != *path
                    || feed.language != *language
                    || feed.language_generation != document.meta.language_generation
                    || feed.synchronized != synchronized
                {
                    feed.stream.open(*version);
                    feed.path.clone_from(path);
                    feed.language.clone_from(language);
                    feed.incarnation = document.incarnation;
                    feed.synchronized = synchronized;
                    feed.version = *version;
                    feed.language_generation = document.meta.language_generation;
                    feed.variant = Some(document.meta.lang.variant_name().to_owned());
                } else if feed.version != *version {
                    feed.stream.changed(feed.version, *version, 1);
                    feed.version = *version;
                }
                feed.language.clone_from(language);
            }
        }
        ids
    }

    /// Closes the feeds of documents that are no longer open.
    fn close_feeds(&mut self, current: &[(FileId, String, String, u64)], ids: &[u64]) {
        let open_files: Vec<FileId> = current.iter().map(|(file, ..)| *file).collect();
        let closed: Vec<u64> = self
            .seen
            .iter()
            .filter(|(file, _)| !open_files.contains(file))
            .map(|(_, id)| *id)
            .collect();
        self.seen.retain(|file, _| open_files.contains(file));
        self.provider_seen
            .retain(|(_, _, document), _| ids.contains(document));
        for id in closed {
            for package in self.packages.values_mut() {
                if let Some(feed) = package.feeds.get_mut(&id) {
                    feed.stream.close();
                }
            }
        }
    }

    /// Turns what each feed gathered into messages for active packages and wakes
    /// dormant ones that declared an interest.
    fn drain_feeds(&mut self, ids: &[u64]) -> Vec<Effect> {
        let grants = &self.grants;
        let mut effects = Vec::new();
        for (name, package) in self
            .packages
            .iter_mut()
            .filter(|(_, p)| document_events_of(grants, p))
        {
            let wants_open = wants(&package.manifest, "document.open");
            let wants_change = wants(&package.manifest, "document.change");
            let wants_close = wants(&package.manifest, "document.close");
            let relevant = |d: &Delivery| match d {
                Delivery::Opened { .. } => wants_open,
                Delivery::Changed { .. } | Delivery::ResyncRequired { .. } => wants_change,
                Delivery::Closed { .. } => wants_close,
            };
            match package.lifecycle.state() {
                State::Active => {
                    let generation = package.lifecycle.generation();
                    let (messages, references) = drain_active_feeds(package, ids, &relevant);
                    if !messages.is_empty() {
                        effects.push(Effect::Submit(Job::DocumentEvents {
                            id: name.clone(),
                            generation,
                            references,
                            messages,
                        }));
                    }
                }
                State::Dormant => {
                    // A declared event is a reason to wake the extension (design §8.1).
                    let due = package
                        .feeds
                        .values()
                        .any(|feed| feed.stream.peek().iter().any(&relevant));
                    if due {
                        let generation = package.lifecycle.generation();
                        let _ = package.lifecycle.activating();
                        effects.push(Effect::Submit(load_job(
                            name.clone(),
                            generation,
                            package,
                            &LoadEnv {
                                cache: &self.cache,
                                limits: self.guest_limits,
                                grants: &self.grants,
                                storage_dir: &self.storage_dir,
                            },
                        )));
                    }
                }
                _ => {}
            }
        }
        effects
    }
}
