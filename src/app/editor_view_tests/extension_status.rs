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
fn the_language_extension_owns_its_ready_status_color_and_text() {
    let mut h = LanguageHarness::new("x\n", &["--features", "hover,definition,rename"]);
    h.until_ready();
    let roots = h.state.get().extension_widgets.roots();
    let status = roots
        .iter()
        .find(|node| node.origin.owner.as_ref() == "example.language-fixture")
        .unwrap();
    assert_eq!(status.properties.background, Some(0x10b981));
    assert_eq!(status.properties.label.as_deref(), Some("Fixture: Ready"));
    assert_eq!(
        status
            .children
            .iter()
            .find(|node| node.properties.id.as_ref() == "language-status-text")
            .unwrap()
            .properties
            .text
            .as_deref(),
        Some("Fixture")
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
    h.until("trust revocation stops the client", |h| {
        !h.state
            .get()
            .extension_widgets
            .roots()
            .iter()
            .any(|root| root.properties.label.as_deref() == Some("Fixture: Ready"))
    });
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
        h.state.get().extension_widgets.roots().iter().any(|root| {
            root.properties.background == Some(0x818cf8)
                && root.children.iter().any(|node| {
                    node.properties.text.as_deref() == Some("Fixture: Loading project 3/10 30%")
                })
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
        h.state.get().extension_widgets.roots().is_empty()
    });
}
