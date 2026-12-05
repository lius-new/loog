use super::*;

#[test]
fn a_guest_captures_current_document_text_without_a_provider_request() {
    let (mut f, _) = Fixture::ops(
        "capture-document",
        r#"["documents.read", "workspace.edit"]"#,
    );
    assert_eq!(
        f.op(serde_json::json!({"op":"capture"})),
        "captured 1 v0 \"text\""
    );
    f.app
        .workspace
        .active_editor_mut()
        .unwrap()
        .replace_selection("中😀", loog_editor_core::text::EditKind::Typing)
        .unwrap();
    let captured = f.op(serde_json::json!({"op":"capture"}));
    assert!(
        captured.starts_with("captured 1 v1") && captured.contains("中😀"),
        "{captured}"
    );
    f.app
        .preferences
        .values_mut()
        .language_features
        .max_document_bytes = 3;
    assert!(
        f.op(serde_json::json!({"op":"capture"}))
            .contains("synchronization limit")
    );
    let file = f.app.workspace.active_document().unwrap();
    f.app.workspace.close(file);
    f.app
        .workspace
        .open_path(f.path.with_extension("other.txt"), "other".into());
    assert!(
        f.op(serde_json::json!({"op":"capture"}))
            .contains("no longer open")
    );
}

#[test]
fn a_saved_event_wakes_the_guest_with_the_saved_version_even_after_more_typing() {
    let manifest = EVENT_MANIFEST
        .replace("\"document.close\"", "\"document.save\"")
        .replace("[\"events\"]", "[\"events\",\"documents.read\"]");
    let mut f = fixture_with("saved-snapshot", "old", 0..0, &manifest);
    let file = f.app.workspace.active_document().unwrap();
    let saved = f.app.workspace.shared_save_snapshot(file).unwrap();
    f.app.workspace.active_editor_mut().unwrap().set_cursor(3);
    f.app
        .workspace
        .active_editor_mut()
        .unwrap()
        .replace_selection("new", loog_editor_core::text::EditKind::Typing)
        .unwrap();
    let effects = f.service.document_saved(&f.app, saved);
    f.apply(effects);
    f.wait_for_log("saved 1 v0 \"old\"");
    assert_eq!(f.text(), "oldnew");
}

#[test]
fn saving_a_file_of_another_language_does_not_wake_a_package_for_one_language() {
    // The package names a language no document here has, so it is not about this file.
    let scoped = EVENT_MANIFEST
        .replace("\"document.close\"", "\"document.save\"")
        .replace("[\"events\"]", "[\"events\",\"documents.read\"]")
        .replace(
            "\"activation\": [",
            "\"activation\": [\n        { \"kind\": \"document\", \"selector\": { \"languages\": [\"no-such-language\"] } },",
        );
    let mut f = fixture_with("saved-other-language", "old", 0..0, &scoped);
    let file = f.app.workspace.active_document().unwrap();
    let saved = f.app.workspace.shared_save_snapshot(file).unwrap();
    let effects = f.service.document_saved(&f.app, saved);
    assert!(effects.is_empty(), "nothing is loaded or sent");
    assert_eq!(
        f.service
            .package("example.tools")
            .unwrap()
            .lifecycle
            .state(),
        State::Dormant
    );
}

#[test]
fn provider_preferences_filter_by_kind_and_targeted_resolve_keeps_its_owner() {
    use crate::features::providers::Feature;
    let mut f = Fixture::provider_fixture("provider-preferences", "hello");
    f.observe();
    f.pump_until(|f| !f.published.is_empty());
    let language = language_of(&f.path);
    let choice = crate::features::settings::language::LanguageSetting {
        providers: [("formatting".into(), vec!["uninstalled.provider".into()])].into(),
        ..Default::default()
    };
    f.app
        .preferences
        .values_mut()
        .languages
        .insert(language.clone(), choice);
    f.observe();
    assert!(
        f.service
            .matching_language_providers(Feature::Formatting, &language, None, None)
            .is_empty()
    );
    assert!(
        !f.service
            .matching_language_providers(Feature::Completion, &language, None, None)
            .is_empty()
    );
    assert_eq!(
        f.service
            .matching_language_providers(
                Feature::Formatting,
                &language,
                None,
                Some("example.tools.trim")
            )
            .len(),
        1
    );
    f.app
        .preferences
        .values_mut()
        .languages
        .get_mut(&language)
        .unwrap()
        .providers
        .get_mut("formatting")
        .unwrap()
        .push("...".into());
    f.observe();
    assert_eq!(
        f.service
            .matching_language_providers(Feature::Formatting, &language, None, None)
            .len(),
        1
    );
}

#[test]
fn negotiated_provider_changes_disable_work_and_named_formatters_and_noops_are_stable() {
    use crate::features::language_service::request::Feature;
    let mut f = Fixture::provider_fixture("provider-config", "hello");
    f.service.set_clock(|| 0);
    f.observe();
    f.pump_until(|f| !f.published.is_empty());
    let language = language_of(&f.path);
    let generation = f
        .service
        .package("example.tools")
        .unwrap()
        .lifecycle
        .generation();
    let configuration = |provider: &str, enabled| loog_extension_host::ProviderConfiguration {
        provider: provider.into(),
        enabled,
        modes: None,
        revision: None,
        resolve: true,
        prepare: true,
        triggers: vec![".".into()],
        retriggers: vec![],
        commands: vec![],
        aliases: vec!["named-formatter".into()],
    };
    let effects = f.service.handle_event(
        &mut f.app,
        Event::ProvidersConfigured {
            id: "example.tools".into(),
            generation,
            configurations: vec![
                configuration("example.tools.complete", false),
                configuration("example.tools.trim", true),
            ],
        },
    );
    f.apply(effects);
    assert!(
        f.service
            .language_providers(Feature::Completion, &language)
            .is_empty()
    );
    assert_eq!(
        f.service
            .matching_language_providers(
                Feature::Formatting,
                &language,
                None,
                Some("named-formatter")
            )
            .len(),
        1
    );
    let revision = f
        .service
        .package("example.tools")
        .unwrap()
        .provider_revision;
    let effects = f.service.handle_event(
        &mut f.app,
        Event::ProvidersConfigured {
            id: "example.tools".into(),
            generation,
            configurations: vec![configuration("example.tools.trim", true)],
        },
    );
    f.apply(effects);
    assert_eq!(
        f.service
            .package("example.tools")
            .unwrap()
            .provider_revision,
        revision
    );
    let mut range_only = configuration("example.tools.trim", true);
    range_only.modes = Some(vec![loog_extension_host::ProviderMode::Range]);
    let effects = f.service.handle_event(
        &mut f.app,
        Event::ProvidersConfigured {
            id: "example.tools".into(),
            generation,
            configurations: vec![range_only],
        },
    );
    f.apply(effects);
    assert!(
        f.service
            .language_providers(Feature::Formatting, &language)
            .is_empty()
    );
    assert_eq!(
        f.service
            .language_providers(Feature::RangeFormatting, &language)
            .len(),
        1
    );
}

#[test]
fn application_file_notifications_wake_only_authorized_subscribers() {
    use crate::features::providers::FileChange;
    let (mut f, folder) = Fixture::ops(
        "workspace-events",
        r#"["documents.read","workspace.edit","workspace.files.read","events"]"#,
    );
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .manifest
        .activation
        .push(crate::features::extensions::manifest::Activation::Event {
            name: "workspace.files".into(),
        });
    let effects = f.service.workspace_files_changed(
        &f.app,
        FileChange::Renamed {
            from: folder.join("a"),
            to: folder.join("b"),
        },
    );
    assert!(!effects.is_empty());
    f.apply(effects);
    f.wait_for_log("workspace files");
    assert!(
        f.service
            .package("example.tools")
            .unwrap()
            .logs
            .iter()
            .any(|(_, text)| text.contains("Renamed") && text.contains("a") && text.contains("b"))
    );
    assert!(
        f.service
            .workspace_files_changed(
                &f.app,
                FileChange::Created(std::env::temp_dir().join("outside-workspace"))
            )
            .is_empty()
    );
}

#[test]
fn file_notifications_do_not_wake_a_package_for_particular_languages() {
    use crate::features::extensions::manifest::{Activation, Selector};
    use crate::features::providers::FileChange;
    let (mut f, folder) = Fixture::ops(
        "workspace-events-scoped",
        r#"["documents.read","workspace.edit","workspace.files.read","events"]"#,
    );
    let package = f.service.packages.get_mut("example.tools").unwrap();
    package.manifest.activation.push(Activation::Event {
        name: "workspace.files".into(),
    });
    package.manifest.activation.push(Activation::Document {
        selector: Selector {
            languages: vec!["rust".into()],
        },
    });
    let effects = f.service.workspace_files_changed(
        &f.app,
        FileChange::Renamed {
            from: folder.join("a"),
            to: folder.join("b"),
        },
    );
    assert!(effects.is_empty(), "nothing woke it");
    assert_eq!(
        f.service
            .package("example.tools")
            .unwrap()
            .lifecycle
            .state(),
        State::Dormant
    );
}
