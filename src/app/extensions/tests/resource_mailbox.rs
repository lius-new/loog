use super::*;

#[test]
fn resource_documents_activate_only_explicit_matching_granted_consumers() {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["activation"] = serde_json::json!([
        {"kind":"event","name":"resource.documents"},
        {"kind":"document","selector":{"languages":["rust"]}}
    ]);
    manifest["capabilities"] = serde_json::json!(["documents.read", "events"]);
    manifest["contributes"] = serde_json::json!({});
    let mut f = fixture_with(
        "resource-document-activation",
        "",
        0..0,
        &manifest.to_string(),
    );
    f.app = AppState::new();
    assert!(f.service.observe_resource_documents(&f.app).is_empty());
    let file = f.app.workspace.open_prepared_text(
        crate::domain::workspace::PreparedTextFile::with_resource(
            loog_workspace_api::ResourceRef::provided(
                loog_workspace_api::EnvironmentKey::new("memory", "one").unwrap(),
                "/work/code.rs",
            )
            .unwrap(),
            "code.rs".into(),
            "fn main() {}".into(),
            crate::domain::document::DiskState::from_contents("fn main() {}"),
        ),
        crate::domain::workspace::OpenMode::Permanent,
    );
    let package = f.service.packages.get_mut("example.tools").unwrap();
    package
        .manifest
        .capabilities
        .retain(|cap| cap != "documents.read");
    assert!(f.service.observe_resource_documents(&f.app).is_empty());
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .manifest
        .capabilities
        .push("documents.read".into());
    let effects = f.service.observe_resource_documents(&f.app);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Submit(Job::Load { .. })))
    );
    assert!(f.service.observe_resource_documents(&f.app).is_empty());
    f.apply(effects);
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    assert!(!f.service.seen.contains_key(&file));
    assert!(f.service.packages["example.tools"].feeds.is_empty());
}

#[test]
fn resource_documents_cross_the_real_wasm_mailbox_with_typed_identity_and_stale_read_failures() {
    use loog_workspace_api::{
        self as api,
        session::{Command, Event as WorkspaceEvent, Reply},
    };
    fn query(f: &mut Fixture, command: Command) -> Result<Reply, api::Failure> {
        let submitted = f.op(serde_json::json!({"op":"workspace","command":command}));
        let ticket: u64 = submitted
            .strip_prefix("workspace submitted ")
            .unwrap()
            .parse()
            .unwrap();
        let result = |f: &Fixture| {
            f.service
                .package("example.tools")
                .unwrap()
                .logs
                .iter()
                .find_map(|(_, log)| {
                    let event: WorkspaceEvent =
                        serde_json::from_str(log.strip_prefix("workspace event ")?).ok()?;
                    match event {
                        WorkspaceEvent::Reply { ticket: id, result } if id == ticket => {
                            Some(result)
                        }
                        _ => None,
                    }
                })
        };
        f.pump_until(|f| result(f).is_some());
        result(f).unwrap()
    }
    let (mut f, _) = Fixture::ops(
        "resource-documents-wasm",
        r#"["documents.read", "workspace.edit", "languages"]"#,
    );
    let resource = api::ResourceRef::provided(
        api::EnvironmentKey::new("memory", "independent").unwrap(),
        "/work/a\\中.rs",
    )
    .unwrap();
    let file = f.app.workspace.open_prepared_text(
        crate::domain::workspace::PreparedTextFile::with_resource(
            resource.clone(),
            "a\\中.rs".into(),
            "a😀b".into(),
            crate::domain::document::DiskState::from_contents("a😀b"),
        ),
        crate::domain::workspace::OpenMode::Permanent,
    );
    f.app.workspace.open_path(f.path.clone(), "text".into());
    let report = api::session::ResourceServiceReport {
        key: "environment-session".into(),
        state: api::session::ServiceState::Working,
        detail: Some("Indexing project".into()),
        contexts: Some(vec![resource.clone()]),
    };
    query(
        &mut f,
        Command::ReportServices {
            reports: vec![report.clone()],
        },
    )
    .unwrap();
    let other = api::ResourceRef::provided(
        api::EnvironmentKey::new("memory", "other").unwrap(),
        "/work/a\\中.rs",
    )
    .unwrap();
    assert_eq!(
        f.service
            .service_reports("example.tools", Some(&resource))
            .len(),
        1
    );
    assert!(
        f.service
            .service_reports("example.tools", Some(&other))
            .is_empty()
    );
    assert!(
        f.service
            .service_reports(
                "example.tools",
                Some(&api::ResourceRef::local("/work/a\\中.rs"))
            )
            .is_empty()
    );
    assert!(f.service.service_reports("example.tools", None).is_empty());
    let mut invalid = report.clone();
    invalid.detail = Some("x".repeat(201));
    assert!(
        query(
            &mut f,
            Command::ReportServices {
                reports: vec![invalid]
            }
        )
        .is_err()
    );
    assert!(
        query(
            &mut f,
            Command::ReportServices {
                reports: vec![report.clone(); 17]
            }
        )
        .is_err()
    );
    assert!(
        query(
            &mut f,
            Command::ReportServices {
                reports: vec![report.clone(); 2]
            }
        )
        .is_err()
    );
    assert_eq!(
        f.service.service_reports("example.tools", Some(&resource))[0].1,
        Some("Indexing project")
    );
    let capabilities = f.service.packages["example.tools"]
        .manifest
        .capabilities
        .clone();
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .manifest
        .capabilities
        .retain(|cap| cap != "languages");
    assert_eq!(
        query(&mut f, Command::ReportServices { reports: vec![] })
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .manifest
        .capabilities = capabilities;
    assert_eq!(
        f.service
            .service_reports("example.tools", Some(&resource))
            .len(),
        1
    );
    let generation = f
        .service
        .package("example.tools")
        .unwrap()
        .lifecycle
        .generation();
    assert!(
        f.service
            .report_resource_services(
                &api::Owner {
                    id: "example.tools".into(),
                    generation: generation + 1
                },
                vec![]
            )
            .is_err()
    );
    assert_eq!(
        f.service
            .service_reports("example.tools", Some(&resource))
            .len(),
        1
    );
    query(&mut f, Command::ReportServices { reports: vec![] }).unwrap();
    assert!(
        f.service
            .service_reports("example.tools", Some(&resource))
            .is_empty()
    );
    let Reply::Documents { documents, .. } = query(
        &mut f,
        Command::Documents {
            after: None,
            revision: None,
            limit: 32,
        },
    )
    .unwrap() else {
        panic!("documents")
    };
    let stamp = documents
        .into_iter()
        .find(|document| document.resource == resource)
        .unwrap()
        .stamp;
    let Reply::DocumentChunk { text, next, .. } = query(
        &mut f,
        Command::ReadDocument {
            stamp,
            offset: 1,
            limit: 4,
        },
    )
    .unwrap() else {
        panic!("chunk")
    };
    assert_eq!(text, "😀");
    assert_eq!(next, Some(5));
    let language = f.app.workspace.documents[&file]
        .meta
        .lang
        .definition()
        .name
        .to_string();
    f.service.packages.get_mut("example.tools").unwrap().manifest.contributes.language_service.providers.push(
        serde_json::from_value(serde_json::json!({"id":"example.tools.resource-diagnostics", "kind":"diagnostics", "selector":{"languages":[language]}})).unwrap()
    );
    f.service.packages.get_mut("example.tools").unwrap().manifest.contributes.language_service.providers.push(
        serde_json::from_value(serde_json::json!({"id":"example.tools.resource-hover", "kind":"hover", "selector":{"languages":[language]}})).unwrap()
    );
    let ask = LanguageAsk {
        feature: crate::features::providers::Feature::Hover,
        resource: resource.clone(),
        stamp: Stamp {
            incarnation: f.app.workspace.documents[&file].incarnation,
            version: stamp.version,
        },
        start: 0,
        end: 0,
        extra: serde_json::Value::Null,
        target: None,
        server: None,
        timeout: Some(Duration::from_secs(5)),
    };
    let mut effects = vec![];
    assert_eq!(
        f.service.request_language(&f.app, &ask, 5001, &mut effects),
        0,
        "old providers must not receive resource requests"
    );
    assert!(
        query(
            &mut f,
            Command::BindLanguageProviders {
                providers: vec!["someone.else".into()]
            }
        )
        .is_err()
    );
    query(
        &mut f,
        Command::BindLanguageProviders {
            providers: vec!["example.tools.resource-hover".into()],
        },
    )
    .unwrap();
    assert_eq!(
        f.service.request_language(&f.app, &ask, 5001, &mut effects),
        1
    );
    f.apply(effects);
    f.pump_until(|f| f.language.iter().any(|(token, _)| *token == 5001));
    assert!(f.language.iter().any(|(token, answer)| {
        *token == 5001
            && answer
                .as_ref()
                .is_some_and(|answer| answer.value.to_string().contains("hover at 0"))
    }));
    f.pump_until(|f| {
        f.service.packages["example.tools"]
            .logs
            .iter()
            .any(|(_, text)| text.contains("provider_document"))
    });
    query(&mut f, Command::BindLanguageProviders { providers: vec![] }).unwrap();
    assert_eq!(
        f.service.request_language(&f.app, &ask, 5002, &mut vec![]),
        0
    );
    f.service.packages.get_mut("example.tools").unwrap().manifest.contributes.language_service.providers.push(
        serde_json::from_value(serde_json::json!({"id":"example.tools.resource-definition", "kind":"definition", "selector":{"languages":[language]}})).unwrap()
    );
    query(
        &mut f,
        Command::BindLanguageProviders {
            providers: vec!["example.tools.resource-definition".into()],
        },
    )
    .unwrap();
    let location_ask = LanguageAsk {
        feature: crate::features::providers::Feature::Definition,
        resource: resource.clone(),
        stamp: ask.stamp,
        start: 0,
        end: 0,
        extra: serde_json::Value::Null,
        target: None,
        server: None,
        timeout: Some(Duration::from_secs(5)),
    };
    // Keep the request pending while the real guest mailbox submits typed
    // locations; the base fixture's native-path location handler is not used.
    assert_eq!(
        f.service
            .request_language(&f.app, &location_ask, 5003, &mut vec![]),
        1
    );
    let request = *f
        .service
        .language_calls
        .iter()
        .find(|(_, token)| **token == 5003)
        .unwrap()
        .0;
    let location = api::session::ResourceLocation {
        resource: api::ResourceRef::provided(
            resource.environment().unwrap().clone(),
            "/work/unopened\\中.rs",
        )
        .unwrap(),
        range: api::session::ResourceRange {
            start: api::session::ResourcePosition {
                line: 8,
                character: 2,
            },
            end: api::session::ResourcePosition {
                line: 8,
                character: 5,
            },
            encoding: api::session::ColumnEncoding::Utf16,
        },
    };
    let mut foreign = location.clone();
    foreign.resource = api::ResourceRef::provided(
        api::EnvironmentKey::new("memory", "different").unwrap(),
        "/work/unopened\\中.rs",
    )
    .unwrap();
    assert_eq!(
        query(
            &mut f,
            Command::ProvideLocations {
                request,
                stamp,
                locations: vec![foreign]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    let mut local = location.clone();
    local.resource = api::ResourceRef::local(f.path.clone());
    assert_eq!(
        query(
            &mut f,
            Command::ProvideLocations {
                request,
                stamp,
                locations: vec![local]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    assert_eq!(
        query(
            &mut f,
            Command::ProvideLocations {
                request,
                stamp: api::session::DocumentVersion {
                    lifecycle: stamp.lifecycle + 1,
                    ..stamp
                },
                locations: vec![]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::Conflict
    );
    let mut backwards = location.clone();
    backwards.range.end = api::session::ResourcePosition {
        line: 0,
        character: 0,
    };
    assert_eq!(
        query(
            &mut f,
            Command::ProvideLocations {
                request,
                stamp,
                locations: vec![backwards]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    assert_eq!(
        query(
            &mut f,
            Command::ProvideLocations {
                request,
                stamp,
                locations: vec![location.clone(); 257]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::LimitExceeded
    );
    query(
        &mut f,
        Command::ProvideLocations {
            request,
            stamp,
            locations: vec![location.clone()],
        },
    )
    .unwrap();
    let answer = f
        .language
        .iter()
        .find(|(token, _)| *token == 5003)
        .unwrap()
        .1
        .as_ref()
        .unwrap();
    assert_eq!(answer.provider, "example.tools.resource-definition");
    assert_eq!(
        answer.value[0]["resource"],
        serde_json::to_value(&location.resource).unwrap()
    );
    assert_eq!(answer.value[0]["range"]["x-loog-column-unit"], "utf16");
    assert!(!f.service.provider_calls.contains_key(&request));
    assert_eq!(
        query(
            &mut f,
            Command::ProvideLocations {
                request,
                stamp,
                locations: vec![]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::PermissionDenied
    );
    query(&mut f, Command::BindLanguageProviders { providers: vec![] }).unwrap();
    f.service.packages.get_mut("example.tools").unwrap().manifest.contributes.language_service.providers.push(
        serde_json::from_value(serde_json::json!({"id":"example.tools.resource-rename", "kind":"rename", "selector":{"languages":[language]}})).unwrap()
    );
    query(
        &mut f,
        Command::BindLanguageProviders {
            providers: vec!["example.tools.resource-rename".into()],
        },
    )
    .unwrap();
    let edit_ask = LanguageAsk {
        feature: crate::features::providers::Feature::Rename,
        ..location_ask.clone()
    };
    assert_eq!(
        f.service
            .request_language(&f.app, &edit_ask, 5004, &mut vec![]),
        1
    );
    let request = *f
        .service
        .language_calls
        .iter()
        .find(|(_, token)| **token == 5004)
        .unwrap()
        .0;
    let edited = api::session::ResourceDocumentEdit {
        resource: resource.clone(),
        version: Some(stamp),
        edits: vec![api::session::ResourceTextEdit {
            range: api::session::ResourceRange {
                start: api::session::ResourcePosition {
                    line: 0,
                    character: 0,
                },
                end: api::session::ResourcePosition {
                    line: 0,
                    character: 1,
                },
                encoding: api::session::ColumnEncoding::Utf8,
            },
            new_text: "renamed".into(),
            snippet: false,
        }],
    };
    let mut invalid = edited.clone();
    invalid.resource = other.clone();
    invalid.version = None;
    assert_eq!(
        query(
            &mut f,
            Command::ProvideWorkspaceEdit {
                request,
                stamp,
                documents: vec![invalid]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    let mut invalid = edited.clone();
    invalid.version.as_mut().unwrap().lifecycle += 1;
    assert_eq!(
        query(
            &mut f,
            Command::ProvideWorkspaceEdit {
                request,
                stamp,
                documents: vec![invalid]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::Conflict
    );
    let mut invalid = edited.clone();
    invalid.edits[0].new_text = "x".repeat(512 * 1024 + 1);
    assert_eq!(
        query(
            &mut f,
            Command::ProvideWorkspaceEdit {
                request,
                stamp,
                documents: vec![invalid]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::LimitExceeded
    );
    assert_eq!(
        query(
            &mut f,
            Command::ProvideWorkspaceEdit {
                request,
                stamp,
                documents: vec![edited.clone(); 2]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    let package = f.service.packages.get_mut("example.tools").unwrap();
    package
        .manifest
        .capabilities
        .retain(|c| c != "workspace.edit");
    // The fixture's document command itself needs workspace.edit. Check this
    // denial directly so that refusal to launch it cannot hide the result.
    let owner = api::Owner {
        id: "example.tools".into(),
        generation: f.service.packages["example.tools"].lifecycle.generation(),
    };
    assert_eq!(
        f.service
            .provide_resource_edit(&f.app, &owner, request, stamp, vec![edited.clone()])
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .manifest
        .capabilities
        .push("workspace.edit".into());
    let generation = f.service.packages["example.tools"].lifecycle.generation();
    assert!(
        f.service
            .provide_resource_edit(
                &f.app,
                &api::Owner {
                    id: "example.tools".into(),
                    generation: generation + 1
                },
                request,
                stamp,
                vec![]
            )
            .is_err()
    );
    query(
        &mut f,
        Command::ProvideWorkspaceEdit {
            request,
            stamp,
            documents: vec![edited.clone()],
        },
    )
    .unwrap();
    let answer = f
        .language
        .iter()
        .find(|(token, _)| *token == 5004)
        .unwrap()
        .1
        .as_ref()
        .unwrap();
    assert_eq!(answer.provider, "example.tools.resource-rename");
    assert_eq!(
        answer.value["resourceChanges"][0],
        serde_json::to_value(&edited).unwrap()
    );
    assert!(!f.service.provider_calls.contains_key(&request));
    assert_eq!(
        query(
            &mut f,
            Command::ProvideWorkspaceEdit {
                request,
                stamp,
                documents: vec![]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::PermissionDenied
    );
    query(&mut f, Command::BindLanguageProviders { providers: vec![] }).unwrap();
    f.service.packages.get_mut("example.tools").unwrap().manifest.contributes.language_service.providers.push(
        serde_json::from_value(serde_json::json!({"id":"example.tools.resource-actions", "kind":"code-actions", "selector":{"languages":[language]}})).unwrap()
    );
    query(
        &mut f,
        Command::BindLanguageProviders {
            providers: vec!["example.tools.resource-actions".into()],
        },
    )
    .unwrap();
    let begin_action = |f: &mut Fixture, token| {
        let ask = LanguageAsk {
            feature: crate::features::providers::Feature::CodeAction,
            ..location_ask.clone()
        };
        assert_eq!(
            f.service.request_language(&f.app, &ask, token, &mut vec![]),
            1
        );
        *f.service
            .language_calls
            .iter()
            .find(|(_, value)| **value == token)
            .unwrap()
            .0
    };
    let request = begin_action(&mut f, 5005);
    let action = api::session::ResourceCodeAction {
        title: "Resource action".into(),
        kind: Some("quickfix".into()),
        preferred: true,
        disabled: None,
        data: Some("opaque".into()),
        documents: Some(vec![edited]),
        command: Some(api::session::ResourceCommand {
            name: "after".into(),
            arguments: vec![],
        }),
    };
    let mut invalid = action.clone();
    invalid.documents.as_mut().unwrap()[0].resource = other.clone();
    invalid.documents.as_mut().unwrap()[0].version = None;
    assert_eq!(
        query(
            &mut f,
            Command::ProvideCodeActions {
                request,
                stamp,
                actions: vec![invalid]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    let stale = api::session::DocumentVersion {
        version: stamp.version + 1,
        ..stamp
    };
    assert_eq!(
        query(
            &mut f,
            Command::ProvideCodeActions {
                request,
                stamp: stale,
                actions: vec![]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::Conflict
    );
    assert_eq!(
        query(
            &mut f,
            Command::ProvideCodeActions {
                request,
                stamp,
                actions: vec![action.clone(); 65]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::LimitExceeded
    );
    query(
        &mut f,
        Command::ProvideCodeActions {
            request,
            stamp,
            actions: vec![action],
        },
    )
    .unwrap();
    let answer = f
        .language
        .iter()
        .find(|(token, _)| *token == 5005)
        .unwrap()
        .1
        .as_ref()
        .unwrap();
    assert_eq!(answer.provider, "example.tools.resource-actions");
    assert_eq!(
        answer.value[0]["edit"]["resourceChanges"][0]["resource"],
        serde_json::to_value(&resource).unwrap()
    );
    assert_eq!(answer.value[0]["command"]["command"], "after");
    assert!(!f.service.provider_calls.contains_key(&request));
    assert!(
        query(
            &mut f,
            Command::ProvideCodeActions {
                request,
                stamp,
                actions: vec![]
            }
        )
        .is_err()
    );
    let request = begin_action(&mut f, 5006);
    assert_eq!(
        query(
            &mut f,
            Command::FinishLanguageRequest {
                request,
                stamp,
                error: None
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    query(
        &mut f,
        Command::FinishLanguageRequest {
            request,
            stamp,
            error: Some("provider refused".into()),
        },
    )
    .unwrap();
    assert!(
        f.language
            .iter()
            .any(|(token, answer)| *token == 5006 && answer.is_none())
    );
    assert!(!f.service.provider_calls.contains_key(&request));
    query(&mut f, Command::BindLanguageProviders { providers: vec![] }).unwrap();
    let diagnostic = api::session::ResourceDiagnostic {
        start: 1,
        end: 5,
        severity: 1,
        message: "resource finding".into(),
        source: None,
        code: None,
        documentation_url: None,
    };
    assert!(matches!(
        query(
            &mut f,
            Command::PublishDiagnostics {
                provider: "example.tools.resource-diagnostics".into(),
                stamp,
                diagnostics: vec![diagnostic.clone()]
            }
        )
        .unwrap(),
        Reply::Done
    ));
    assert!(f.published.iter().any(|(_, items)| {
        items
            .iter()
            .any(|item| item.message == "resource finding" && item.range == (1..5))
    }));
    assert_eq!(
        query(
            &mut f,
            Command::PublishDiagnostics {
                provider: "someone.else".into(),
                stamp,
                diagnostics: vec![]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::PermissionDenied
    );
    let mut malformed = diagnostic.clone();
    malformed.start = 2;
    assert_eq!(
        query(
            &mut f,
            Command::PublishDiagnostics {
                provider: "example.tools.resource-diagnostics".into(),
                stamp,
                diagnostics: vec![malformed]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    // The real mailbox returns a committed receipt only after the consumer has
    // applied the buffer transaction; malformed ranges produce a failed receipt.
    let mut edit = api::session::ResourceDocumentEdit {
        resource: resource.clone(),
        version: Some(stamp),
        edits: vec![api::session::ResourceTextEdit {
            range: api::session::ResourceRange {
                start: api::session::ResourcePosition {
                    line: 0,
                    character: 0,
                },
                end: api::session::ResourcePosition {
                    line: 0,
                    character: 99,
                },
                encoding: api::session::ColumnEncoding::Utf8,
            },
            new_text: "A".into(),
            snippet: false,
        }],
    };
    assert_eq!(
        query(
            &mut f,
            Command::ApplyWorkspaceEdit {
                origin: stamp,
                title: "Server edit".into(),
                documents: vec![edit.clone()]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::Conflict
    );
    assert_eq!(f.app.workspace.documents[&file].buffer.text(), "a😀b");
    let edit_owner = api::Owner {
        id: "example.tools".into(),
        generation,
    };
    for ticket in 9000..9004 {
        assert!(matches!(
            f.service
                .prepare_resource_edit(
                    &f.app,
                    &edit_owner,
                    ticket,
                    stamp,
                    "Deferred".into(),
                    vec![]
                )
                .unwrap(),
            Effect::ResourceWorkspaceEdit { .. }
        ));
        assert!(f.service.resource_edit_current(&f.app, &edit_owner, ticket));
    }
    assert_eq!(
        f.service
            .prepare_resource_edit(&f.app, &edit_owner, 9004, stamp, "Deferred".into(), vec![])
            .unwrap_err()
            .kind,
        api::FailureKind::LimitExceeded
    );
    assert!(
        f.service
            .cancel_resource_edit(
                &api::Owner {
                    id: "example.tools".into(),
                    generation: generation + 1
                },
                9000
            )
            .is_err()
    );
    f.service.cancel_resource_edit(&edit_owner, 9000).unwrap();
    assert!(!f.service.resource_edit_current(&f.app, &edit_owner, 9000));
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .manifest
        .capabilities
        .retain(|c| c != "workspace.edit");
    assert!(!f.service.resource_edit_current(&f.app, &edit_owner, 9001));
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .manifest
        .capabilities
        .push("workspace.edit".into());
    assert!(f.service.resource_edit_current(&f.app, &edit_owner, 9001));
    let clock = std::mem::replace(&mut f.service.clock, Box::new(|| u64::MAX));
    assert!(!f.service.resource_edit_current(&f.app, &edit_owner, 9001));
    f.service.clock = clock;
    for ticket in 9000..9004 {
        let result = Err(api::Failure::new(
            api::FailureKind::Cancelled,
            "Cancelled test edit",
        ));
        assert_eq!(
            f.service
                .finish_resource_edit(&edit_owner, ticket, result)
                .len(),
            1
        );
        assert!(
            f.service
                .finish_resource_edit(&edit_owner, ticket, Ok(Reply::Done))
                .is_empty()
        );
    }
    assert!(f.service.cancel_resource_edit(&edit_owner, 9000).is_err());
    edit.edits[0].range.end.character = 1;
    let receipt = query(
        &mut f,
        Command::ApplyWorkspaceEdit {
            origin: stamp,
            title: "Server edit".into(),
            documents: vec![edit],
        },
    )
    .unwrap();
    assert!(matches!(receipt, Reply::EditsApplied { transaction, changed: 1 } if transaction > 0));
    assert_eq!(f.app.workspace.documents[&file].buffer.text(), "A😀b");
    loog_editor_core::normal::insert(
        &mut f.app.workspace.document_editor_mut(file).unwrap(),
        "edit",
    );
    f.observe();
    f.wait_for_log("documents_changed");
    assert_eq!(
        query(
            &mut f,
            Command::PublishDiagnostics {
                provider: "example.tools.resource-diagnostics".into(),
                stamp,
                diagnostics: vec![diagnostic]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::Conflict
    );
    assert_eq!(
        query(
            &mut f,
            Command::ReadDocument {
                stamp,
                offset: 0,
                limit: 16
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::Conflict
    );
    query(
        &mut f,
        Command::ReportServices {
            reports: vec![report],
        },
    )
    .unwrap();
    let owner = api::Owner {
        id: "example.tools".into(),
        generation,
    };
    let effects = f.service.stop("example.tools");
    f.apply(effects);
    assert!(
        f.service
            .resource_documents
            .reports(&owner, Some(&resource))
            .is_empty()
    );
}

#[test]
fn resource_provider_configurations_cross_the_mailbox_without_native_or_environment_interference() {
    use loog_workspace_api::{
        self as api,
        session::{
            Command, Event as WorkspaceEvent, LanguageMode, Reply, ResourceProviderConfiguration,
        },
    };
    fn query(f: &mut Fixture, command: Command) -> Result<Reply, api::Failure> {
        let answer = f.op(serde_json::json!({"op":"workspace","command":command}));
        let ticket: u64 = answer
            .strip_prefix("workspace submitted ")
            .unwrap()
            .parse()
            .unwrap();
        let result = |f: &Fixture| {
            f.service.packages["example.tools"]
                .logs
                .iter()
                .find_map(|(_, log)| {
                    let event: WorkspaceEvent =
                        serde_json::from_str(log.strip_prefix("workspace event ")?).ok()?;
                    match event {
                        WorkspaceEvent::Reply { ticket: id, result } if id == ticket => {
                            Some(result)
                        }
                        _ => None,
                    }
                })
        };
        f.pump_until(|f| result(f).is_some());
        result(f).unwrap()
    }
    let (mut f, _) = Fixture::ops(
        "resource-capabilities",
        r#"["documents.read","workspace.edit","languages"]"#,
    );
    let mut resources = vec![];
    let mut files = vec![];
    for environment in ["one", "two"] {
        let resource = api::ResourceRef::provided(
            api::EnvironmentKey::new("memory", environment).unwrap(),
            "/same.rs",
        )
        .unwrap();
        files.push(f.app.workspace.open_prepared_text(
            crate::domain::workspace::PreparedTextFile::with_resource(
                resource.clone(),
                "same.rs".into(),
                "fn main() {}".into(),
                crate::domain::document::DiskState::from_contents("fn main() {}"),
            ),
            crate::domain::workspace::OpenMode::Permanent,
        ));
        resources.push(resource);
    }
    let native = f.app.workspace.file_id_for_path(&f.path).unwrap();
    f.app.workspace.activate_document(native);
    let provider = "example.tools.resource-definition";
    let language = f.app.workspace.documents[&files[0]]
        .meta
        .lang
        .definition()
        .name
        .to_string();
    f.service.packages.get_mut("example.tools").unwrap().manifest.contributes.language_service.providers.push(
        serde_json::from_value(serde_json::json!({"id":provider,"kind":"definition","selector":{"languages":[language]}})).unwrap());
    query(
        &mut f,
        Command::BindLanguageProviders {
            providers: vec![provider.into()],
        },
    )
    .unwrap();
    let configuration = |resource: api::ResourceRef, mode| ResourceProviderConfiguration {
        provider: provider.into(),
        contexts: vec![resource],
        enabled: true,
        modes: Some(vec![mode]),
        revision: 1,
        resolve: false,
        prepare: false,
        triggers: vec!["\n".into()],
        retriggers: vec![],
        commands: vec![],
        aliases: vec!["Environment server".into()],
    };
    let first = configuration(resources[0].clone(), LanguageMode::Definition);
    let second = configuration(resources[1].clone(), LanguageMode::Declaration);
    query(
        &mut f,
        Command::ConfigureLanguageProviders {
            configurations: vec![first.clone(), second.clone()],
        },
    )
    .unwrap();
    assert!(
        f.service
            .capability_sources(Some(&resources[0]))
            .iter()
            .any(|s| s.providers.definition && !s.providers.declaration)
    );
    assert!(
        f.service
            .capability_sources(Some(&resources[1]))
            .iter()
            .any(|s| !s.providers.definition && s.providers.declaration)
    );
    let native_resource = api::ResourceRef::local(f.path.with_extension("rs"));
    assert!(
        f.service
            .capability_sources(Some(&native_resource))
            .iter()
            .any(|s| s.providers.definition && s.providers.declaration)
    );
    assert_eq!(
        query(
            &mut f,
            Command::ConfigureLanguageProviders {
                configurations: vec![first.clone(); 2]
            }
        )
        .unwrap_err()
        .kind,
        api::FailureKind::InvalidRequest
    );
    assert!(
        f.service
            .capability_sources(Some(&resources[1]))
            .iter()
            .any(|s| s.providers.declaration)
    );
    let doc = &f.app.workspace.documents[&files[0]];
    let ask = LanguageAsk {
        feature: crate::features::providers::Feature::Definition,
        resource: resources[0].clone(),
        stamp: Stamp {
            incarnation: doc.incarnation,
            version: doc.buffer.version(),
        },
        start: 0,
        end: 0,
        extra: serde_json::Value::Null,
        target: None,
        server: Some("Environment server".into()),
        timeout: Some(Duration::from_secs(10)),
    };
    assert_eq!(
        f.service.request_language(&f.app, &ask, 8001, &mut vec![]),
        1
    );
    let request = *f
        .service
        .language_calls
        .iter()
        .find(|(_, token)| **token == 8001)
        .unwrap()
        .0;
    let generation = f.service.packages["example.tools"].lifecycle.generation();
    let mut base = f
        .service
        .provider_configuration(
            &f.service.packages["example.tools"],
            provider,
            Some(&resources[0]),
        )
        .unwrap()
        .clone();
    base.enabled = false;
    let effects = f.service.handle_event(
        &mut f.app,
        Event::ProvidersConfigured {
            id: "example.tools".into(),
            generation,
            configurations: vec![base],
        },
    );
    assert!(f.service.provider_calls.contains_key(&request));
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::ClearLocalDiagnostics { .. }))
    );
    assert!(!effects.iter().any(|e| matches!(
        e,
        Effect::ClearDiagnostics { .. } | Effect::ClearResourceDiagnostics { .. }
    )));
    f.apply(effects);
    assert!(
        f.service
            .capability_sources(Some(&resources[1]))
            .iter()
            .any(|s| s.providers.declaration)
    );
    let owner = api::Owner {
        id: "example.tools".into(),
        generation,
    };
    assert!(
        f.service
            .configure_resource_providers(
                &api::Owner {
                    generation: generation + 1,
                    ..owner.clone()
                },
                vec![]
            )
            .is_err()
    );
    let mut disabled = first;
    disabled.enabled = false;
    query(
        &mut f,
        Command::ConfigureLanguageProviders {
            configurations: vec![disabled, second],
        },
    )
    .unwrap();
    assert!(!f.service.provider_calls.contains_key(&request));
    assert!(
        f.language
            .iter()
            .any(|(token, answer)| *token == 8001 && answer.is_none())
    );
    assert!(f.service.capability_sources(Some(&resources[0])).is_empty());
    assert!(
        f.service
            .capability_sources(Some(&resources[1]))
            .iter()
            .any(|s| s.providers.declaration)
    );
    query(
        &mut f,
        Command::ConfigureLanguageProviders {
            configurations: vec![],
        },
    )
    .unwrap();
    assert!(f.service.capability_sources(Some(&resources[1])).is_empty());
}
