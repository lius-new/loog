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
fn an_untitled_document_reaches_extensions_without_a_path_until_it_is_named() {
    let mut f = fixture_with("untitled", "abc", 0..0, EVENT_MANIFEST);
    let untitled = f.app.workspace.open_untitled();
    f.observe();
    // The file of the fixture, then the untitled buffer.
    f.wait_for_log("opened 2");
    let feed = &f.service.packages["example.tools"].feeds[&f.service.seen[&untitled]];
    assert_eq!(feed.path, "");
    let life = feed.stream.lifecycle();

    let named = f.path.with_extension("named");
    assert!(f.app.workspace.name_untitled(untitled, named.clone()));
    f.observe();
    let feed = &f.service.packages["example.tools"].feeds[&f.service.seen[&untitled]];
    assert_eq!(feed.path, named.display().to_string());
    assert!(feed.stream.lifecycle() > life);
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

fn command_fixture(name: &str) -> Fixture {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"]
        .as_array_mut()
        .unwrap()
        .push("commands.call".into());
    manifest["contributes"]["commands"].as_array_mut().unwrap().push(serde_json::json!({
        "id": "example.tools.open",
        "title": "Open",
        "public": true,
        "context": "window",
        "args": { "type": "object", "required": ["path"], "properties": { "path": { "type": "string" } } },
        "result": { "type": "object", "properties": { "lines": { "type": "integer" } } }
    }));
    manifest["contributes"]["commands"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "example.tools.gated", "title": "Gated", "public": true, "context": "window",
            "when": "ready"
        }));
    let mut f = fixture_with(name, "hello", 0..0, &manifest.to_string());
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    f
}

fn call(command: &str, args: &str, number: u64) -> loog_extension_host::CommandRequest {
    loog_extension_host::CommandRequest::Call {
        call: number,
        command: command.into(),
        args: args.into(),
    }
}

fn deliveries(effects: Vec<Effect>) -> Vec<(String, loog_extension_host::CommandDelivery)> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Submit(Job::Command { id, delivery, .. }) => Some((id, delivery)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_call_is_checked_routed_to_the_callee_and_its_answer_checked_and_returned() {
    use loog_extension_host::CommandDelivery::{Completed, Invoked};
    let mut f = command_fixture("command-route");
    let generation = f.service.packages["example.tools"].lifecycle.generation();
    let route = |f: &mut Fixture, requests| {
        deliveries(
            f.service
                .commands_requested("example.tools".into(), generation, requests),
        )
    };
    let failed = |sent: &[(String, loog_extension_host::CommandDelivery)], call: u64| {
        sent.iter()
            .any(|(_, d)| matches!(d, Completed { call: c, outcome: Err(_) } if *c == call))
    };

    // Refusals come back to the caller and never reach the callee.
    for (command, args) in [
        ("example.tools.open", r#"{"path":3}"#),
        ("example.tools.open", "{}"),
        ("example.tools.open", "not json"),
        ("example.tools.nothing", "null"),
        ("example.tools.gated", "null"),
        ("host.workspace.revoke_workspace_trust", "null"),
        ("host.workspace.toggle_output", "1"),
    ] {
        let sent = route(&mut f, vec![call(command, args, 1)]);
        assert!(failed(&sent, 1), "{command} {args}: {sent:?}");
        assert!(!sent.iter().any(|(_, d)| matches!(d, Invoked { .. })));
    }

    // A good call is delivered with the callee's own number, not the caller's.
    let sent = route(
        &mut f,
        vec![call("example.tools.open", r#"{"path":"a.rs"}"#, 5)],
    );
    let [
        (
            callee,
            Invoked {
                call: number,
                command,
                args,
            },
        ),
    ] = &sent[..]
    else {
        panic!("{sent:?}")
    };
    assert_eq!(callee, "example.tools");
    assert_eq!(command, "example.tools.open");
    assert_eq!(args, r#"{"path":"a.rs"}"#);
    let number = *number;

    // An answer that does not fit the result schema is turned into an error.
    let bad = route(
        &mut f,
        vec![loog_extension_host::CommandRequest::Respond {
            call: number,
            outcome: Ok(r#"{"lines":"many"}"#.into()),
        }],
    );
    assert!(failed(&bad, 5), "{bad:?}");
    // Answering a call that is gone does nothing.
    assert!(
        route(
            &mut f,
            vec![loog_extension_host::CommandRequest::Respond {
                call: number,
                outcome: Ok("null".into())
            }]
        )
        .is_empty()
    );

    // A fitting answer reaches the caller under the caller's number.
    let sent = route(
        &mut f,
        vec![call("example.tools.open", r#"{"path":"b.rs"}"#, 6)],
    );
    let [(_, Invoked { call: number, .. })] = &sent[..] else {
        panic!("{sent:?}")
    };
    let done = route(
        &mut f,
        vec![loog_extension_host::CommandRequest::Respond {
            call: *number,
            outcome: Ok(r#"{"lines":12}"#.into()),
        }],
    );
    assert!(
        matches!(&done[..], [(_, Completed { call: 6, outcome: Ok(text) })] if text == r#"{"lines":12}"#)
    );

    // Cancelling withdraws the invocation and completes the call as an error.
    let sent = route(
        &mut f,
        vec![call("example.tools.open", r#"{"path":"c.rs"}"#, 7)],
    );
    assert_eq!(sent.len(), 1);
    let cancelled = route(
        &mut f,
        vec![loog_extension_host::CommandRequest::Cancel { call: 7 }],
    );
    assert!(failed(&cancelled, 7));
    assert!(
        cancelled
            .iter()
            .any(|(_, d)| matches!(d, loog_extension_host::CommandDelivery::Cancelled { .. }))
    );
}

#[test]
fn a_gated_command_follows_its_when_and_an_application_command_runs_without_the_callee() {
    use loog_extension_host::{
        CommandDelivery::{Completed, Invoked},
        ContextValue::Bool,
    };
    let mut f = command_fixture("command-when");
    let generation = f.service.packages["example.tools"].lifecycle.generation();
    f.service.context_keys_changed(
        "example.tools".into(),
        generation,
        vec![("ready".into(), Bool(true))],
    );
    let sent = deliveries(f.service.commands_requested(
        "example.tools".into(),
        generation,
        vec![call("example.tools.gated", "null", 1)],
    ));
    assert!(matches!(&sent[..], [(_, Invoked { .. })]), "{sent:?}");

    let effects = f.service.commands_requested(
        "example.tools".into(),
        generation,
        vec![call("host.workspace.toggle_output", "null", 2)],
    );
    assert!(effects.iter().any(|e| matches!(e, Effect::HostCommand(_))));
    assert!(deliveries(effects).iter().any(|(_, d)| matches!(
        d,
        Completed {
            call: 2,
            outcome: Ok(_)
        }
    )));

    // Without the grant nothing is routed.
    f.service.grants = Grants::default();
    let sent = deliveries(f.service.commands_requested(
        "example.tools".into(),
        generation,
        vec![call("example.tools.gated", "null", 3)],
    ));
    assert!(
        matches!(
            &sent[..],
            [(
                _,
                Completed {
                    call: 3,
                    outcome: Err(_)
                }
            )]
        ),
        "{sent:?}"
    );
}

#[test]
fn calls_nest_to_a_depth_and_stopping_an_extension_ends_its_calls() {
    use loog_extension_host::CommandDelivery::{Completed, Invoked};
    let mut f = command_fixture("command-depth");
    let generation = f.service.packages["example.tools"].lifecycle.generation();
    // Each call is made by the extension that is already answering one: a chain.
    let mut depth = 0;
    let mut refused = false;
    for number in 1..=8 {
        let sent = deliveries(f.service.commands_requested(
            "example.tools".into(),
            generation,
            vec![call("example.tools.open", r#"{"path":"x"}"#, number)],
        ));
        match &sent[..] {
            [(_, Invoked { .. })] => depth += 1,
            [
                (
                    _,
                    Completed {
                        outcome: Err(why), ..
                    },
                ),
            ] => {
                assert!(why.contains("nest"), "{why}");
                refused = true;
                break;
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(refused, "the chain ended");
    assert_eq!(depth, 4);

    let ended = deliveries(f.service.end_invocations("example.tools"));
    assert!(!ended.is_empty());
    assert!(f.service.invocations.is_empty());
}

fn runnable_fixture(name: &str) -> Fixture {
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["capabilities"]
        .as_array_mut()
        .unwrap()
        .push("tasks".into());
    manifest["contributes"]["runnables"] = serde_json::json!([
        { "id": "example.tools.tests", "selector": { "languages": ["Rust"] } },
        { "id": "example.tools.scripts" }
    ]);
    let mut f = fixture_with(name, "hello", 0..0, &manifest.to_string());
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    f
}

fn items(ids: &[&str]) -> Vec<loog_extension_host::RunnableItem> {
    ids.iter()
        .map(|id| loog_extension_host::RunnableItem {
            id: (*id).into(),
            label: format!("Run {id}"),
            detail: None,
            group: vec![],
            kind: "test".into(),
        })
        .collect()
}

#[test]
fn offered_items_are_listed_by_selector_and_choosing_one_tells_only_the_current_extension() {
    use loog_extension_host::RunnableChange;
    let mut f = runnable_fixture("runnables");
    let generation = f.service.packages["example.tools"].lifecycle.generation();
    let change = |set: &str, ids: &[&str]| RunnableChange {
        set: set.into(),
        items: Some(items(ids)),
    };
    f.service.runnables_changed(
        "example.tools".into(),
        generation,
        vec![
            change("example.tools.tests", &["a", "b"]),
            change("example.tools.scripts", &["s"]),
            change("example.tools.undeclared", &["x"]),
        ],
    );
    let labels = |f: &Fixture, language: Option<&str>| -> Vec<String> {
        f.service
            .runnable_rows(language)
            .into_iter()
            .map(|row| row.item.id)
            .collect()
    };
    // The selector keeps the Rust set to Rust documents; the unselected one is always listed;
    // the set it did not declare never is.
    assert_eq!(labels(&f, Some("Rust")), ["a", "b", "s"]);
    assert_eq!(labels(&f, Some("Python")), ["s"]);
    assert_eq!(labels(&f, None), ["s"]);

    let effects = f
        .service
        .run_runnable("example.tools", generation, "example.tools.tests", "b");
    assert!(matches!(
        &effects[..],
        [Effect::Submit(Job::Runnable { set, item, .. })] if set == "example.tools.tests" && item == "b"
    ));
    // An item that is gone, or from another generation, is refused.
    for (generation, item) in [(generation, "gone"), (generation + 1, "b")] {
        let effects =
            f.service
                .run_runnable("example.tools", generation, "example.tools.tests", item);
        assert!(matches!(&effects[..], [Effect::Error(_)]), "{effects:?}");
    }

    // Withdrawing a set takes it off the list; stopping the extension takes everything.
    f.service.runnables_changed(
        "example.tools".into(),
        generation,
        vec![RunnableChange {
            set: "example.tools.tests".into(),
            items: None,
        }],
    );
    assert_eq!(labels(&f, Some("Rust")), ["s"]);
    f.service
        .packages
        .get_mut("example.tools")
        .unwrap()
        .disabled = true;
    assert!(labels(&f, Some("Rust")).is_empty());
}

#[test]
fn items_need_the_tasks_grant() {
    let mut f = runnable_fixture("runnables-grant");
    let generation = f.service.packages["example.tools"].lifecycle.generation();
    f.service.grants = Grants::default();
    f.service.runnables_changed(
        "example.tools".into(),
        generation,
        vec![loog_extension_host::RunnableChange {
            set: "example.tools.scripts".into(),
            items: Some(items(&["s"])),
        }],
    );
    assert!(f.service.runnable_rows(None).is_empty());
}

#[test]
fn input_is_captured_and_written_only_for_a_granted_extension_that_saw_the_document() {
    use crate::features::extensions::input::{CAPTURE_KEY, MODE_KEY};
    use loog_extension_host::{
        ContextValue::Text, WriteAction, WriteRejection, WriteRequest, WriteStatus,
    };
    let mut f = hook_fixture("input-writes");
    f.run("example.tools.uppercase");
    f.pump_until(|f| f.service.packages["example.tools"].lifecycle.state() == State::Active);
    f.observe();
    let generation = f.service.packages["example.tools"].lifecycle.generation();

    // Capture needs the owner of a mode, and a hook it declared.
    let keys = |hook: &str| {
        vec![
            (MODE_KEY.to_owned(), Text("normal".into())),
            (CAPTURE_KEY.to_owned(), Text(hook.into())),
        ]
    };
    let set = |f: &mut Fixture, keys| {
        f.service
            .context_keys_changed("example.tools".into(), generation, keys)
    };
    set(&mut f, keys("example.tools.other"));
    assert_eq!(f.service.input_capture(), None);
    set(&mut f, keys("example.tools.mode")[1..].to_vec());
    assert_eq!(f.service.input_capture(), None);
    set(&mut f, keys("example.tools.mode"));
    assert_eq!(f.service.input_capture().as_deref(), Some("example.tools.mode"));

    let document = *f.service.packages["example.tools"]
        .document_views
        .keys()
        .next()
        .expect("the open document was synchronized");
    let request = |lifecycle| WriteRequest {
        document,
        lifecycle,
        version: 0,
        action: WriteAction::Undo,
    };
    let lifecycle = f.service.packages["example.tools"].document_views[&document].lifecycle;
    let effects = f.service.write_requested(&mut f.app, "example.tools", generation, 1, request(lifecycle));
    assert!(effects.is_empty());
    assert_eq!(f.app.writes.len(), 1);

    let rejected = |effects: &[Effect], reason| {
        matches!(effects, [Effect::Submit(Job::Written { status: WriteStatus::Rejected(r), .. })]
            if *r == reason)
    };
    // Another load of the document is not the one it saw.
    let effects = f.service.write_requested(&mut f.app, "example.tools", generation, 2, request(lifecycle + 1));
    assert!(rejected(&effects, WriteRejection::Stale));
    f.service.grants = Grants::default();
    let effects = f.service.write_requested(&mut f.app, "example.tools", generation, 3, request(lifecycle));
    assert!(rejected(&effects, WriteRejection::Denied));
    assert_eq!(f.service.input_capture(), None);
    assert_eq!(f.app.writes.len(), 1);
}
