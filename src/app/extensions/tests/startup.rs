use super::*;

#[test]
fn window_commands_activate_without_documents_or_edit_permissions() {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"] = serde_json::json!(["workspace.provide"]);
    manifest["activation"] = serde_json::json!([{"kind":"command","id":"example.tools.workspace"}]);
    manifest["contributes"]["commands"] = serde_json::json!([{
        "id":"example.tools.workspace", "title":"Workspace fixture", "context":"window"
    }]);
    let mut f = fixture_with("window-command", "", 0..0, &manifest.to_string());
    f.app = AppState::new();
    f.run("example.tools.workspace");
    f.pump(|_, event| matches!(event, Event::Log { text, .. } if text.contains("workspace event") && text.contains("\"environment\"")));
    assert!(
        f.service
            .calls
            .values()
            .all(|call| call.snapshots.is_empty())
    );
    assert!(
        f.service
            .workspace_router
            .resolve(&loog_workspace_api::EnvironmentKey::new("example.tools", "memory").unwrap())
            .is_some()
    );
    assert!(f.app.workspace.active_document().is_none());
}

#[test]
fn an_extension_that_asks_to_start_with_the_application_is_woken_once() {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"] = serde_json::json!(["events"]);
    manifest["activation"] = serde_json::json!([{"kind":"event","name":"application.start"}]);
    manifest["contributes"] = serde_json::json!({});
    let mut f = fixture_with("start-with-app", "", 0..0, &manifest.to_string());
    f.app = AppState::new();
    let effects = f.service.observe(&f.app);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Submit(Job::Load { .. })))
    );
    assert!(
        !f.service
            .observe(&f.app)
            .iter()
            .any(|effect| matches!(effect, Effect::Submit(Job::Load { .. }))),
        "it is asked once, not on every observation"
    );
}

#[test]
fn resource_recovery_activates_without_documents_and_respects_disabled_or_missing_packages() {
    use loog_workspace_api::{
        EnvironmentKey, ProviderPath, ResourceRef, session::ResourceBookmark,
    };
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"] = serde_json::json!(["workspace.provide"]);
    manifest["activation"] = serde_json::json!([{"kind":"event","name":"workspace.restore"}]);
    manifest["contributes"] = serde_json::json!({});
    let mut f = fixture_with("resource-recovery", "", 0..0, &manifest.to_string());
    f.app = AppState::new();
    let bookmark = ResourceBookmark {
        resource: ResourceRef::Provided {
            environment: EnvironmentKey::new("example.tools", "memory").unwrap(),
            path: ProviderPath::new("opaque:root").unwrap(),
        },
        name: "Memory workspace".into(),
        state: "{\"profile\":\"example\"}".into(),
    };
    let effects = f.service.restore_resource(bookmark.clone()).unwrap();
    assert!(matches!(&effects[..], [Effect::Submit(Job::Load { .. })]));
    assert!(
        f.service
            .restore_resource(bookmark.clone())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        f.service.pending_workspace_restores["example.tools"].len(),
        1
    );
    f.apply(effects);
    f.pump(|_, event| {
        matches!(event, Event::Log { text, .. }
        if text.contains("workspace event") && text.contains("\"restore\""))
    });
    assert!(f.service.pending_workspace_restores.is_empty());
    assert!(f.app.workspace.active_document().is_none());
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .disabled = true;
    assert!(
        f.service
            .restore_resource(bookmark.clone())
            .unwrap_err()
            .contains("disabled")
    );
    f.service.packages.remove("example.tools");
    assert!(
        f.service
            .restore_resource(bookmark)
            .unwrap_err()
            .contains("not installed")
    );
}
