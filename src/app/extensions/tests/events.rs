use super::*;

#[test]
fn document_events_wake_a_dormant_extension_and_arrive_in_order_with_a_baseline_first() {
    let mut f = fixture_with("events", "one", 0..0, EVENT_MANIFEST);
    assert_eq!(
        f.service
            .package("example.tools")
            .unwrap()
            .lifecycle
            .state(),
        State::Dormant
    );
    f.observe();
    assert_eq!(
        f.service
            .package("example.tools")
            .unwrap()
            .lifecycle
            .state(),
        State::Activating
    );
    // The document was open before the extension started: it still gets its opened event first.
    f.wait_for_log("opened 1 v");

    let id = f.app.workspace.file_id_for_path(&f.path).unwrap();
    f.app
        .workspace
        .document_editor_mut(id)
        .unwrap()
        .set_cursor(3);
    loog_editor_core::normal::insert(&mut f.app.workspace.document_editor_mut(id).unwrap(), "!");
    f.observe();
    f.wait_for_log("changed 1");

    // Two quick changes reach the extension as one contiguous message.
    loog_editor_core::normal::insert(&mut f.app.workspace.document_editor_mut(id).unwrap(), "?");
    loog_editor_core::normal::insert(&mut f.app.workspace.document_editor_mut(id).unwrap(), "#");
    f.observe();
    f.wait_for_log("x");
    let logs = f.service.package("example.tools").unwrap().logs.clone();
    let texts: Vec<_> = logs
        .iter()
        .map(|(_, t)| t.as_str())
        .filter(|text| !text.starts_with("roots changed"))
        .collect();
    assert!(texts[0].starts_with("opened 1"), "{texts:?}");
    assert!(
        texts.iter().any(|t| t.starts_with("changed 1")),
        "{texts:?}"
    );
}

#[test]
fn a_closed_document_is_reported_and_a_reopened_one_gets_a_new_identity() {
    let mut f = fixture_with("lives", "abc", 0..0, EVENT_MANIFEST);
    f.observe();
    f.wait_for_log("opened 1");
    let id = f.app.workspace.file_id_for_path(&f.path).unwrap();
    f.app.workspace.close(id);
    f.observe();
    f.wait_for_log("closed 1 life 1");
    f.app.workspace.open_path(f.path.clone(), "abc".into());
    f.observe();
    f.wait_for_log("opened 2");
}

#[test]
fn extensions_without_event_declarations_are_never_woken_by_documents() {
    let mut f = fixture("quiet", "abc", 0..0);
    f.observe();
    f.observe();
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
fn a_package_for_other_languages_is_not_woken_by_a_document_of_another_language() {
    // The document is plain text; the package is for Rust.
    let mut f = fixture_with(
        "other-language",
        "abc",
        0..0,
        &language_event_manifest("rust"),
    );
    f.observe();
    f.observe();
    let package = f.service.package("example.tools").unwrap();
    assert_eq!(package.lifecycle.state(), State::Dormant);
    assert!(
        package.feeds.is_empty(),
        "no feed of a document it is not for"
    );
}

#[test]
fn a_package_for_a_language_is_woken_by_its_documents() {
    let mut f = fixture_with(
        "same-language",
        "abc",
        0..0,
        &language_event_manifest("plaintext"),
    );
    f.observe();
    assert_eq!(
        f.service
            .package("example.tools")
            .unwrap()
            .lifecycle
            .state(),
        State::Activating
    );
    f.wait_for_log("opened 1");
}

#[test]
fn a_document_reading_extension_is_told_where_the_caret_is_once_and_again_only_when_it_moves() {
    let mut f = fixture("selection-sync", "hello world", 2..5);
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    let told = |f: &mut Fixture| -> Vec<(Option<u64>, Vec<(u64, u64, bool)>)> {
        f.service
            .observe(&f.app)
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Submit(Job::Selection {
                    document, carets, ..
                }) => Some((document, carets)),
                _ => None,
            })
            .collect()
    };
    // Pumping the fixture already told it once; what it was told is the caret it had.
    assert_eq!(
        f.service.packages["example.tools"]
            .last_selection
            .as_ref()
            .map(|(_, carets)| carets.clone()),
        Some(vec![(2, 5, false)])
    );
    assert!(told(&mut f).is_empty(), "nothing moved");
    f.app
        .workspace
        .active_editor_mut()
        .unwrap()
        .set_selection(loog_editor_core::text::Selection::caret(7));
    let moved = told(&mut f);
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].1, [(7, 7, false)]);
}

/// Queue latency of one UI -> extension worker -> UI exchange (P3.1): from submitting a
/// command to the first event coming back to the UI thread. The guest's work for the command
/// (a small upper-casing) is included and was about 20 µs when measured alone. Ignored by
/// default; run `cargo test -p loog --bin Loog -- --ignored --nocapture measure_queue_round_trip`
/// (debug build: an upper bound).
#[test]
#[ignore]
fn measure_queue_round_trip() {
    let mut f = fixture("queue-latency", "hello world", 0..0);
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    std::thread::sleep(std::time::Duration::from_millis(300));
    while let Ok(event) = f.events.try_recv() {
        let effects = f.service.handle_event(&mut f.app, event);
        f.apply(effects);
    }
    let mut samples = Vec::new();
    for _ in 0..200 {
        let start = std::time::Instant::now();
        let effects = f.service.run_command(&f.app, "example.tools.uppercase");
        f.apply(effects);
        let event = f.recv();
        samples.push(start.elapsed());
        let effects = f.service.handle_event(&mut f.app, event);
        f.apply(effects);
        // Let the rest of this command's events arrive so they do not count for the next.
        std::thread::sleep(std::time::Duration::from_millis(30));
        while let Ok(event) = f.events.try_recv() {
            let effects = f.service.handle_event(&mut f.app, event);
            f.apply(effects);
        }
    }
    samples.sort();
    let at = |p: f64| samples[((samples.len() - 1) as f64 * p).round() as usize];
    println!(
        "queue round trip over {} runs: p50 {:?} p95 {:?} max {:?}",
        samples.len(),
        at(0.5),
        at(0.95),
        samples.last().unwrap()
    );
}

fn hook_fixture(name: &str) -> Fixture {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"]
        .as_array_mut()
        .unwrap()
        .push("input".into());
    manifest["contributes"]["hooks"] = serde_json::json!([{ "id": "example.tools.mode" }]);
    fixture_with(name, "hello", 0..0, &manifest.to_string())
}

#[test]
fn a_declared_hook_of_a_running_extension_with_the_grant_gets_the_keys_and_nothing_else_does() {
    let mut f = hook_fixture("hook-keys");
    // Not running yet: nothing is sent, and an unknown hook is an error.
    assert!(f.service.run_hook("example.tools.mode", "h").is_empty());
    assert!(matches!(
        &f.service.run_hook("example.tools.other", "h")[..],
        [Effect::Error(_)]
    ));
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    let effects = f.service.run_hook("example.tools.mode", "ctrl+k h");
    assert!(matches!(
        &effects[..],
        [Effect::Submit(Job::Hook { hook, keys, .. })]
            if hook == "example.tools.mode" && keys == "ctrl+k h"
    ));
    // Without the grant nothing is sent.
    f.service.grants = Grants::default();
    assert!(f.service.run_hook("example.tools.mode", "h").is_empty());
}

#[test]
fn the_input_mode_belongs_to_a_running_extension_and_goes_when_it_does() {
    use loog_extension_host::ContextValue::Text;
    let mut f = hook_fixture("hook-mode");
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    assert_eq!(f.service.input_mode(), None);
    let generation = f.service.packages["example.tools"].lifecycle.generation();
    f.service.context_keys_changed(
        "example.tools".into(),
        generation,
        vec![("input.mode".into(), Text("normal".into()))],
    );
    assert_eq!(
        f.service.input_mode(),
        Some(("example.tools".to_owned(), "normal".to_owned()))
    );
    // A stale generation is ignored.
    f.service.context_keys_changed(
        "example.tools".into(),
        generation + 1,
        vec![("input.mode".into(), Text("insert".into()))],
    );
    assert_eq!(f.service.input_mode().unwrap().1, "normal");
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .disabled = true;
    assert_eq!(
        f.service.input_mode(),
        None,
        "disabling gives the keys back"
    );
}
