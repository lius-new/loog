use super::*;

#[test]
fn native_resource_consumers_require_owned_presented_scopes_and_stop_with_the_provider() {
    use loog_workspace_api::{
        self as api,
        session::{Command, Reply},
    };
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!("workspace.provide"));
    let mut f = fixture_with("native-resources", "", 0..0, &manifest.to_string());
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    let owner = api::Owner {
        id: "example.tools".into(),
        generation: f.service.packages["example.tools"].lifecycle.generation(),
    };
    let Reply::Environment { id: environment } = f
        .service
        .workspace_command(
            &owner,
            Command::Register {
                descriptor: api::EnvironmentDescriptor {
                    key: api::EnvironmentKey::new("example.tools", "native-test").unwrap(),
                    name: "Test provider".into(),
                    platform: "memory".into(),
                    capabilities: vec![
                        api::Capability::FilesRead,
                        api::Capability::FilesWrite,
                        api::Capability::Process,
                    ],
                    badge: None,
                },
            },
        )
        .unwrap()
    else {
        panic!("environment")
    };
    let path = api::ProviderPath::new("opaque:root").unwrap();
    let Reply::Scope { id: scope } = f
        .service
        .workspace_command(
            &owner,
            Command::Mount {
                environment,
                root: path.clone(),
            },
        )
        .unwrap()
    else {
        panic!("scope")
    };
    assert_eq!(
        f.service
            .resource_request(scope, api::Operation::Stat { path: path.clone() })
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    let wrong = api::Owner {
        generation: owner.generation + 1,
        ..owner.clone()
    };
    assert_eq!(
        f.service
            .workspace_command(&wrong, Command::Present { scope })
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    f.service
        .workspace_command(&owner, Command::Present { scope })
        .unwrap();
    let effects = f.service.pump_workspaces();
    f.apply(effects);
    assert_eq!(f.app.explorer.resources.roots.len(), 1);
    f.service
        .workspace_command(
            &owner,
            Command::Remember {
                scope,
                state: "{\"profile\":\"memory\"}".into(),
            },
        )
        .unwrap();
    assert_eq!(f.service.workspace_bookmarks.len(), 1);
    let remembered = f.service.workspace_bookmarks[0].resource.clone();
    let effects = f.service.pump_workspaces();
    f.apply(effects);
    assert_eq!(
        f.service
            .workspace_command(
                &wrong,
                Command::Forget {
                    resource: remembered.clone()
                }
            )
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    assert_eq!(f.service.workspace_bookmarks.len(), 1);
    assert_eq!(
        f.service
            .resource_request(
                scope,
                api::Operation::Spawn {
                    program: "untrusted".into(),
                    args: vec![],
                    cwd: path.clone(),
                    env: vec![],
                }
            )
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    let request = f
        .service
        .resource_request(
            scope,
            api::Operation::Read {
                path,
                offset: 0,
                limit: 8,
            },
        )
        .unwrap();
    let pending = f.service.workspace_router.poll(&owner, 1);
    assert!(matches!(&pending[0], api::Delivery::Request(value) if value.id == request));
    f.service
        .workspace_router
        .complete(
            &owner,
            request,
            Ok(api::Answer::Bytes {
                bytes: vec![0, 255],
                revision: Some("r1".into()),
                eof: true,
            }),
        )
        .unwrap();
    assert!(f.service.pump_workspaces().iter().any(|effect| matches!(effect,
        Effect::ResourceDelivery(api::Delivery::Complete { request: id, result: Ok(api::Answer::Bytes { bytes, .. }) }) if *id == request && bytes == &[0, 255])));
    let effects = f.service.stop(&owner.id);
    f.apply(effects);
    assert!(f.app.explorer.resources.roots.is_empty());
    assert_eq!(
        f.app.explorer.resources.bookmarks.len(),
        1,
        "retirement preserves recovery"
    );
    assert_eq!(
        f.service
            .resource_request(
                scope,
                api::Operation::Read {
                    path: api::ProviderPath::new("opaque:file").unwrap(),
                    offset: 0,
                    limit: 8
                }
            )
            .unwrap_err()
            .kind,
        api::FailureKind::Unavailable
    );
}

#[test]
fn workspace_consumers_discover_bounded_pages_and_require_package_grants_and_root_trust() {
    use loog_workspace_api::{
        self as api,
        session::{Command, Event as WorkspaceEvent, Reply},
    };
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"] = serde_json::json!([
        "documents.read",
        "workspace.edit",
        "workspace.provide",
        "workspace.files.read",
        "process.execute-environment"
    ]);
    let mut f = fixture_with("resource-consumer", "", 0..0, &manifest.to_string());
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    let owner = api::Owner {
        id: "example.tools".into(),
        generation: f.service.packages["example.tools"].lifecycle.generation(),
    };
    f.service
        .packages
        .get_mut(&owner.id)
        .unwrap()
        .manifest
        .contributes
        .settings = serde_json::from_value(serde_json::json!([
        {"key":"example.tools.projectValue","kind":"string","default":"default"},
        {"key":"example.tools.userValue","kind":"string","default":"default","scope":"user"}
    ]))
    .unwrap();
    f.service.set_setting_sources(serde_json::json!({"example.tools.projectValue":"user","example.tools.userValue":"user","another.plugin.secret":"hidden"}),
        Some(serde_json::json!({"example.tools.projectValue":"wrong-local-project"})), true);
    let resolve = |f: &mut Fixture, scope, project| {
        let Reply::Settings { values } = f
            .service
            .workspace_command(&owner, Command::ResolveSettings { scope, project })
            .unwrap()
        else {
            panic!("settings")
        };
        values
            .into_iter()
            .map(|(key, value)| (key, serde_json::from_str::<String>(&value).unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let project_settings = || {
        Some(
            serde_json::json!({"example.tools.projectValue":"remote-project","example.tools.userValue":"forbidden"}),
        )
    };
    let defaults = resolve(&mut f, None, None);
    assert_eq!(defaults.len(), 2);
    assert_eq!(defaults["example.tools.projectValue"], "user");
    let notices = |effects: &[Effect]| {
        effects
            .iter()
            .filter(|effect| {
                matches!(
                    effect,
                    Effect::Submit(Job::WorkspaceEvent {
                        event: WorkspaceEvent::SettingsChanged,
                        ..
                    })
                )
            })
            .count()
    };
    let set_user = |f: &mut Fixture, value: &str| {
        f.service.set_setting_sources(
        serde_json::json!({"example.tools.projectValue":value,"example.tools.userValue":"user"}),
        Some(serde_json::json!({"example.tools.projectValue":"wrong-local-project"})), true)
    };
    let effects = set_user(&mut f, "user-two");
    assert_eq!(
        notices(&effects),
        1,
        "a native project override must not hide user-layer changes"
    );
    assert!(effects.iter().any(|effect| matches!(effect, Effect::Submit(Job::Settings { changed, .. }) if changed.is_empty())));
    assert_eq!(
        notices(&set_user(&mut f, "user-three")),
        0,
        "coalesced until acknowledged"
    );
    assert_eq!(
        resolve(&mut f, None, None)["example.tools.projectValue"],
        "user-three"
    );
    assert_eq!(notices(&set_user(&mut f, "user")), 1);
    assert_eq!(resolve(&mut f, None, None), defaults);
    let effects = f.service.set_setting_sources(
        serde_json::json!({"example.tools.projectValue":"user","example.tools.userValue":"user","another.plugin.secret":"changed"}),
        Some(serde_json::json!({"example.tools.projectValue":"another-native-project"})), true);
    assert_eq!(
        notices(&effects),
        0,
        "unrelated keys and native-project changes do not invalidate resource settings"
    );
    assert_eq!(
        f.service
            .workspace_command(
                &owner,
                Command::ResolveSettings {
                    scope: None,
                    project: project_settings()
                }
            )
            .unwrap_err()
            .kind,
        api::FailureKind::InvalidRequest
    );
    let trust =
        std::sync::Arc::new(crate::infrastructure::extensions::trust_store::TrustStore::default());
    f.service.set_trust(trust.clone());
    let key = api::EnvironmentKey::new("example.tools", "consumer-test").unwrap();
    let Reply::Environment { id: environment } = f
        .service
        .workspace_command(
            &owner,
            Command::Register {
                descriptor: api::EnvironmentDescriptor {
                    key: key.clone(),
                    name: "Memory".into(),
                    platform: "test".into(),
                    capabilities: vec![
                        api::Capability::FilesRead,
                        api::Capability::FilesWrite,
                        api::Capability::Process,
                    ],
                    badge: None,
                },
            },
        )
        .unwrap()
    else {
        panic!("environment")
    };
    let mut scopes = Vec::new();
    for token in ["\u{1}".repeat(32 * 1024), "\u{2}".repeat(32 * 1024)] {
        let path = api::ProviderPath::new(token).unwrap();
        let Reply::Scope { id } = f
            .service
            .workspace_command(
                &owner,
                Command::Mount {
                    environment,
                    root: path.clone(),
                },
            )
            .unwrap()
        else {
            panic!("scope")
        };
        f.service
            .workspace_command(&owner, Command::Present { scope: id })
            .unwrap();
        scopes.push((id, path));
    }
    let (scope, path) = &scopes[0];
    let read = || Command::Request {
        scope: *scope,
        operation: api::Operation::Stat { path: path.clone() },
        timeout_ms: 1000,
    };
    assert_eq!(
        f.service
            .workspace_command(&owner, read())
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    let Reply::Roots { roots, next } = f
        .service
        .workspace_command(
            &owner,
            Command::Roots {
                after: None,
                limit: 32,
            },
        )
        .unwrap()
    else {
        panic!("roots")
    };
    assert_eq!(roots.len(), 1, "JSON byte limit, not just the item limit");
    assert_eq!(next, Some(*scope));
    assert_eq!(roots[0].capabilities, vec![api::Capability::FilesRead]);
    let resource = roots[0].resource.clone();
    assert_eq!(resolve(&mut f, Some(*scope), project_settings()), defaults);
    assert_eq!(
        f.service
            .workspace_command(
                &owner,
                Command::ResolveSettings {
                    scope: Some(u64::MAX),
                    project: project_settings()
                }
            )
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    assert_eq!(
        f.service
            .workspace_command(
                &owner,
                Command::ResolveSettings {
                    scope: Some(*scope),
                    project: Some(
                        serde_json::json!({"example.tools.projectValue":"x".repeat(256 * 1024)})
                    )
                }
            )
            .unwrap_err()
            .kind,
        api::FailureKind::LimitExceeded
    );
    let Reply::Roots {
        roots: second,
        next,
    } = f
        .service
        .workspace_command(
            &owner,
            Command::Roots {
                after: next,
                limit: 32,
            },
        )
        .unwrap()
    else {
        panic!("next page")
    };
    assert_eq!(second.len(), 1);
    assert_eq!(next, None);
    assert_eq!(second[0].scope, scopes[1].0);
    f.service.pump_workspaces();
    let Reply::Request { id } = f.service.workspace_command(&owner, read()).unwrap() else {
        panic!("request")
    };
    assert!(
        matches!(&f.service.workspace_router.poll(&owner, 1)[0], api::Delivery::Request(request) if request.id == id)
    );
    f.service
        .workspace_router
        .complete(
            &owner,
            id,
            Err(api::Failure::new(api::FailureKind::NotFound, "fixture")),
        )
        .unwrap();
    f.service.workspace_router.poll(&owner, 1);
    let spawn = || Command::Request {
        scope: *scope,
        operation: api::Operation::Spawn {
            program: "tool".into(),
            args: vec![],
            cwd: path.clone(),
            env: vec![],
        },
        timeout_ms: 1000,
    };
    assert_eq!(
        f.service
            .workspace_command(&owner, spawn())
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    trust.decide_resource(&resource, true).unwrap();
    let settings = resolve(&mut f, Some(*scope), project_settings());
    assert_eq!(settings["example.tools.projectValue"], "remote-project");
    assert_eq!(settings["example.tools.userValue"], "user");
    assert_eq!(
        resolve(&mut f, Some(scopes[1].0), project_settings()),
        defaults
    );
    let effects = f.service.pump_workspaces();
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Submit(Job::WorkspaceEvent {
            event: WorkspaceEvent::RootsChanged,
            ..
        })
    )));
    let Reply::Request { id } = f.service.workspace_command(&owner, spawn()).unwrap() else {
        panic!("spawn")
    };
    let requests = f.service.workspace_router.poll(&owner, 1);
    assert!(
        matches!(&requests[0], api::Delivery::Request(request) if request.excluded_roots == vec![scopes[1].1.clone()])
    );
    f.service
        .workspace_router
        .complete(&owner, id, Ok(api::Answer::Started { handle: 99 }))
        .unwrap();
    f.service.workspace_router.poll(&owner, 1);
    trust.decide_resource(&resource, false).unwrap();
    assert_eq!(resolve(&mut f, Some(*scope), project_settings()), defaults);
    let effects = f.service.pump_workspaces();
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Submit(Job::WorkspaceEvent {
            event: WorkspaceEvent::Delivery {
                event: api::Delivery::Notification {
                    event: api::Notification::Exited { handle: 99, .. },
                    ..
                }
            },
            ..
        })
    )));
    assert_eq!(
        f.service
            .workspace_command(&owner, spawn())
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    assert!(f.service.workspace_command(&owner, read()).is_ok());
    assert_eq!(
        f.service
            .workspace_command(
                &owner,
                Command::Request {
                    scope: *scope,
                    operation: api::Operation::CreateFile { path: path.clone() },
                    timeout_ms: 1000
                }
            )
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    f.service.retire_workspaces(&owner.id);
    assert!(f.service.workspace_consumers.is_empty());
    assert!(f.service.workspace_settings.is_empty());
}

#[test]
fn resource_documents_require_current_package_grants_and_coalesce_changes_without_legacy_path_leaks()
 {
    use loog_workspace_api::{
        self as api,
        session::{Command, Event as WorkspaceEvent, Reply},
    };
    let mut f = fixture("resource-documents", "", 0..0);
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    let owner = api::Owner {
        id: "example.tools".into(),
        generation: f.service.packages["example.tools"].lifecycle.generation(),
    };
    let resource = api::ResourceRef::provided(
        api::EnvironmentKey::new("memory", "offline").unwrap(),
        "/project/中.rs",
    )
    .unwrap();
    let file = f.app.workspace.open_prepared_text(
        crate::domain::workspace::PreparedTextFile::with_resource(
            resource.clone(),
            "中.rs".into(),
            "unsaved".into(),
            crate::domain::document::DiskState::from_contents("disk"),
        ),
        crate::domain::workspace::OpenMode::Permanent,
    );
    let query = || Command::Documents {
        after: None,
        revision: None,
        limit: 32,
    };
    let Reply::Documents { documents, .. } = f
        .service
        .resource_document_command(&f.app, &owner, query())
        .unwrap()
    else {
        panic!("documents")
    };
    let descriptor = documents
        .into_iter()
        .find(|d| d.resource == resource)
        .unwrap();
    let Reply::DocumentChunk { text, .. } = f
        .service
        .resource_document_command(
            &f.app,
            &owner,
            Command::ReadDocument {
                stamp: descriptor.stamp,
                offset: 0,
                limit: 16,
            },
        )
        .unwrap()
    else {
        panic!("text")
    };
    assert_eq!(text, "unsaved");
    let mut notices = 0;
    for _ in 0..100 {
        loog_editor_core::normal::insert(
            &mut f.app.workspace.document_editor_mut(file).unwrap(),
            "x",
        );
        notices += f
            .service
            .observe_resource_documents(&f.app)
            .iter()
            .filter(|effect| {
                matches!(
                    effect,
                    Effect::Submit(Job::WorkspaceEvent {
                        event: WorkspaceEvent::DocumentsChanged { .. },
                        ..
                    })
                )
            })
            .count();
    }
    assert_eq!(
        notices, 1,
        "a slow consumer gets one invalidation until it queries again"
    );
    f.service
        .resource_document_command(&f.app, &owner, query())
        .unwrap();
    assert!(f.service.observe_resource_documents(&f.app).is_empty());
    let effects = f.service.observe(&f.app);
    for effect in effects {
        if let Effect::Submit(Job::Documents { changed, .. }) = effect {
            assert!(
                changed
                    .iter()
                    .all(|view| view.reference.path != "/project/中.rs")
            );
        }
    }
    let stale = api::Owner {
        generation: owner.generation + 1,
        ..owner.clone()
    };
    assert_eq!(
        f.service
            .resource_document_command(&f.app, &stale, query())
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    f.service.grants = Grants::default();
    assert_eq!(
        f.service
            .resource_document_command(&f.app, &owner, query())
            .unwrap_err()
            .kind,
        api::FailureKind::PermissionDenied
    );
    assert!(f.service.observe_resource_documents(&f.app).is_empty());
}

#[test]
fn workspace_registration_uses_the_real_executor_and_is_withdrawn_on_stop() {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!("workspace.provide"));
    manifest["activation"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"kind":"command","id":"example.tools.workspace"}));
    manifest["contributes"]["commands"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"id":"example.tools.workspace","title":"Workspace fixture"}));
    let mut fixture = fixture_with("workspace-register", "hello", 0..0, &manifest.to_string());
    fixture.run("example.tools.workspace");
    fixture.pump(|_, event| matches!(event, Event::Log { text, .. } if text.contains("workspace event") && text.contains("\"environment\"")));
    let key = loog_workspace_api::EnvironmentKey::new("example.tools", "memory").unwrap();
    assert!(fixture.service.workspace_router.resolve(&key).is_some());
    let effects = fixture.service.stop("example.tools");
    fixture.apply(effects);
    assert!(fixture.service.workspace_router.resolve(&key).is_none());
}

#[test]
fn user_tools_run_without_workspace_roots_and_require_their_own_package_grant() {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!("process.execute-tool"));
    let mut f = fixture_with("user-tool", "", 0..0, &manifest.to_string());
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    assert!(f.service.roots.is_empty());
    assert!(f.service.trust.is_none());
    let package = &f.service.packages["example.tools"];
    let generation = package.lifecycle.generation();
    let cwd = package.dir.clone();
    let (program, args) = if cfg!(windows) {
        (
            "cmd.exe",
            vec!["/d".into(), "/c".into(), "echo tool-fixture".into()],
        )
    } else {
        ("printf", vec!["tool-fixture\\n".into()])
    };
    let plan = f
        .service
        .plan_user_tool("example.tools", program, &args)
        .unwrap();
    assert_eq!(plan.cwd, cwd);
    assert!(plan.env.is_empty());
    let effects = f.service.process_controls(
        "example.tools",
        generation,
        vec![loog_extension_host::ProcessControl::LaunchTool {
            process: 91,
            program: program.into(),
            args,
        }],
    );
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::StartProcess { .. }))
    );
    f.apply(effects);
    f.pump_until(|f| {
        f.log_lines()
            .iter()
            .any(|text| text.contains("process exited 91"))
    });
    assert!(
        f.log_lines()
            .iter()
            .any(|text| text.contains("process output 91"))
    );
    let mut ungranted = fixture("user-tool-ungranted", "", 0..0);
    assert!(
        ungranted
            .service
            .plan_user_tool("example.tools", program, &[])
            .is_err()
    );
    ungranted
        .service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .manifest
        .capabilities
        .push("process.execute-tool".into());
    assert!(
        ungranted
            .service
            .plan_user_tool("example.tools", program, &[])
            .is_err()
    );
}

#[test]
fn workspace_registration_without_its_package_grant_returns_a_failure() {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["activation"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"kind":"command","id":"example.tools.workspace"}));
    manifest["contributes"]["commands"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"id":"example.tools.workspace","title":"Workspace fixture"}));
    let mut fixture = fixture_with(
        "workspace-register-denied",
        "hello",
        0..0,
        &manifest.to_string(),
    );
    fixture.run("example.tools.workspace");
    fixture.pump(|_, event| matches!(event, Event::Log { text, .. } if text.contains("workspace event") && text.contains("permission_denied")));
    let key = loog_workspace_api::EnvironmentKey::new("example.tools", "memory").unwrap();
    assert!(fixture.service.workspace_router.resolve(&key).is_none());
}
