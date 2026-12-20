use super::*;

#[test]
fn typing_a_trigger_character_lets_the_server_format() {
    let mut h = LanguageHarness::new("let x = 1\n", &["--features", "onType"]);
    h.until_ready();
    h.set_cursor(9);
    h.type_text(";");
    h.until("the formatting", |h| {
        h.document_text().starts_with("// after ;\n")
    });
    assert_eq!(h.document_text(), "// after ;\nlet x = 1;\n");
}

#[test]
fn the_language_extension_reports_that_it_is_ready_for_the_open_document() {
    let mut h = LanguageHarness::new("x\n", &["--features", "hover,definition,rename"]);
    h.until_ready();
    // Loog draws the icon and the words; the extension only says how it is doing.
    assert!(
        h.service_reports()
            .iter()
            .all(|(state, _)| matches!(state, loog_extension_host::ServiceState::Ready))
    );
    assert!(
        !h.runtime
            .language_services()
            .unwrap()
            .capability_sources(None)
            .is_empty()
    );
}

#[test]
fn granting_workspace_trust_again_restarts_the_relevant_language_owner() {
    let mut h = LanguageHarness::new("fn alpha() {}\n", &["--features", "hover"]);
    h.until_ready();
    let previous = h
        .runtime
        .language_services()
        .unwrap()
        .capability_sources(None)[0]
        .run;
    let root = std::env::temp_dir();
    crate::app::trust_prompt::decide(&h.state, &root, false);
    h.until("trust revocation stops the client", |h| !h.is_ready());
    crate::app::trust_prompt::decide(&h.state, &root, true);
    h.until_ready();
    assert!(
        h.runtime
            .language_services()
            .unwrap()
            .capability_sources(None)
            .iter()
            .any(|source| source.run > previous && source.providers.hover)
    );
}

#[test]
fn the_language_extension_updates_progress_and_reclaims_its_status_on_stop() {
    let mut h = LanguageHarness::new("fn alpha() {}\n", &["--progress", "--progress-cancellable"]);
    h.until("extension progress status", |h| {
        h.service_reports().iter().any(|(state, detail)| {
            matches!(state, loog_extension_host::ServiceState::Working)
                && detail.contains("Loading project")
                && detail.contains("3/10")
        })
    });
    let app = h.state.get();
    let file = app.workspace.active_document().unwrap();
    let document = &app.workspace.documents[&file];
    let path = document.meta.local_path().unwrap().to_path_buf();
    let text = document.buffer.text_snapshot();
    drop(app);
    crate::app::test_support::language::saved(&h.state, path, text);
    h.until_ready();
    h.runtime.extensions().unwrap().stop_all(&h.state);
    h.until("status reclaimed with its owner", |h| {
        h.service_reports().is_empty()
    });
}
