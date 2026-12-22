//! M0 host tests against a real Rust component (design §7.1, §8, §11.1).
//!
//! The guest in `tests/extensions/rust-guest` is built for
//! `wasm32-unknown-unknown` and wrapped into a component with `wit-component`,
//! importing the base host and the independent UI placement and motion interfaces.
use loog_extension_api::ErrorKind;
use loog_extension_host::{
    ByteRange, CommandContext, CommittedReceipt, Completion, Inbound, Limits, Provided,
    ProviderKind, ProviderRequest, RoundStatus, Runtime, Selection, WireCompletionItem,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use wasmtime::component::Component;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Build the guest once per test run and return the component bytes.
fn guest_component() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let root = repo();
        let target = root.join("target/extension-guest");
        let status = Command::new("cargo")
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-unknown-unknown",
                "--target-dir",
            ])
            .arg(&target)
            .current_dir(root.join("tests/extensions/rust-guest"))
            .status()
            .expect("cargo is available");
        assert!(status.success(), "the Rust guest failed to build");
        let module =
            std::fs::read(target.join("wasm32-unknown-unknown/release/loog_rust_guest.wasm"))
                .unwrap();
        wit_component::ComponentEncoder::default()
            .module(&module)
            .unwrap()
            .validate(true)
            .encode()
            .unwrap()
    })
}

fn runtime() -> (Runtime, Component) {
    let runtime = Runtime::new().unwrap();
    let component = runtime.compile(guest_component()).unwrap();
    (runtime, component)
}

fn command(name: &str, snapshot: Option<u64>, selections: Vec<Selection>) -> Inbound {
    Inbound::RunCommand(CommandContext {
        call: 7,
        command: name.into(),
        snapshot,
        selections,
        selection_precondition: Some(99),
    })
}

fn selection(start: u64, end: u64) -> Selection {
    Selection {
        range: ByteRange { start, end },
        reversed: false,
    }
}

#[test]
fn user_tool_launch_crosses_the_independent_wit_interface() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[command(
            r#"example.tools.launch:{"program":"example-tool","args":["--probe"]}"#,
            None,
            vec![],
        )])
        .unwrap();
    let controls = instance.take_process_controls();
    assert!(matches!(&controls[..],
        [loog_extension_host::ProcessControl::LaunchTool { program, args, .. }]
        if program == "example-tool" && args == &["--probe"]));
}

#[test]
fn workspace_requests_cross_two_real_component_instances_without_reentry() {
    use loog_extension_host::workspace::{
        Command as WorkspaceCommand, Event as WorkspaceEvent, api,
    };
    let (runtime, component) = runtime();
    let mut provider = runtime.instantiate(&component, Limits::default()).unwrap();
    let mut consumer = runtime.instantiate(&component, Limits::default()).unwrap();
    let p = api::Owner {
        id: "example.provider".into(),
        generation: 1,
    };
    let c = api::Owner {
        id: "example.consumer".into(),
        generation: 1,
    };
    let send = |instance: &mut loog_extension_host::Instance, value: serde_json::Value| {
        instance
            .dispatch(&[command(&format!("example.workspace:{value}"), None, vec![])])
            .unwrap();
        instance.take_workspace_submissions().pop().unwrap().command
    };
    let registration = send(
        &mut provider,
        serde_json::json!({
            "kind":"register","descriptor":{"key":{"provider":p.id,"instance":"test"},
            "name":"Memory files","platform":"independent","capabilities":["files_read"]}
        }),
    );
    let WorkspaceCommand::Register { descriptor } = registration else {
        panic!("registration")
    };
    let mut router = api::Router::default();
    let env = router.register(p.clone(), descriptor).unwrap();
    let scope = router
        .mount(&p, env, api::ProviderPath::new("/").unwrap())
        .unwrap();
    router
        .grant(c.clone(), scope, [api::Capability::FilesRead])
        .unwrap();
    let request = send(
        &mut consumer,
        serde_json::json!({
            "kind":"request","scope":scope,"timeout_ms":1000,
            "operation":{"kind":"read","path":"/file","offset":0,"limit":32}
        }),
    );
    let WorkspaceCommand::Request {
        operation,
        timeout_ms,
        ..
    } = request
    else {
        panic!("request")
    };
    let request = router
        .submit(&c, scope, operation, 0, u64::from(timeout_ms))
        .unwrap();
    assert!(router.poll(&c, 1).is_empty());
    provider
        .deliver_workspace(&WorkspaceEvent::Delivery {
            event: router.poll(&p, 1).pop().unwrap(),
        })
        .unwrap();
    provider.dispatch(&[]).unwrap();
    assert!(
        provider
            .take_logs()
            .iter()
            .any(|(_, text)| text.contains("\"kind\":\"read\""))
    );
    let response = send(
        &mut provider,
        serde_json::json!({
            "kind":"complete","request":request,
            "result":{"Ok":{"kind":"bytes","bytes":[104,105],"revision":"v1","eof":true}}
        }),
    );
    let WorkspaceCommand::Complete { result, .. } = response else {
        panic!("response")
    };
    router.complete(&p, request, result).unwrap();
    consumer
        .deliver_workspace(&WorkspaceEvent::Delivery {
            event: router.poll(&c, 1).pop().unwrap(),
        })
        .unwrap();
    consumer.dispatch(&[]).unwrap();
    assert!(
        consumer
            .take_logs()
            .iter()
            .any(|(_, text)| text.contains("\"bytes\":[104,105]"))
    );
    assert!(!consumer.has_workspace_events());
    assert_eq!(router.pending_count(), 0);
}

#[test]
fn a_command_starts_work_returns_and_resumes_when_the_host_completes_it() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance.put_snapshot(5, String::from("hello 中 world"));

    // Round 1: the guest reads the snapshot, asks for an edit and returns while it is pending.
    let status = instance
        .dispatch(&[command(
            "example.tools.uppercase",
            Some(5),
            vec![selection(0, 5), selection(6, 9)],
        )])
        .unwrap();
    assert_eq!(status, RoundStatus::Pending);
    let accepted = instance.state().accepted.clone();
    assert_eq!(accepted.len(), 1);
    assert_eq!(
        (
            accepted[0].call,
            accepted[0].sequence,
            accepted[0].edit_count
        ),
        (7, 1, 2)
    );

    // The instance can serve another request while the first edit is unconfirmed.
    let status = instance
        .dispatch(&[command("example.tools.unknown", None, vec![])])
        .unwrap();
    assert_eq!(status, RoundStatus::Pending);

    // Round 2: the host reports the commit; the guest finishes.
    let done = Inbound::OperationComplete((
        accepted[0].operation,
        Completion::Committed(CommittedReceipt {
            transaction: 3,
            version: 4,
        }),
    ));
    assert_eq!(instance.dispatch(&[done]).unwrap(), RoundStatus::Idle);
    assert!(
        instance
            .state()
            .logs
            .iter()
            .any(|(_, text)| text.contains("committed as 3"))
    );
}

#[test]
fn the_guest_only_reads_what_the_snapshot_holds() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance.put_snapshot(5, String::from("abc"));
    instance
        .dispatch(&[command(
            "example.tools.uppercase",
            Some(5),
            vec![selection(0, 99)],
        )])
        .unwrap();
    assert!(
        instance.state().accepted[0].edit_count == 0,
        "an out-of-range read yields no edit"
    );
    assert!(
        instance
            .state()
            .logs
            .iter()
            .any(|(_, text)| text.contains("outside the snapshot"))
    );
}

#[test]
fn a_looping_guest_is_interrupted_by_the_epoch_deadline() {
    let (runtime, component) = runtime();
    let mut instance = runtime
        .instantiate(
            &component,
            Limits {
                round_ticks: 5,
                ..Limits::default()
            },
        )
        .unwrap();
    let started = Instant::now();
    let error = instance
        .dispatch(&[command("example.tools.spin", None, vec![])])
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::DeadlineExceeded, "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "interrupted promptly, took {:?}",
        started.elapsed()
    );
}

#[test]
fn memory_hoarding_hits_the_store_limit() {
    let (runtime, component) = runtime();
    let limits = Limits {
        memory_bytes: 64 * 1024 * 1024,
        round_ticks: 200,
        ..Limits::default()
    };
    let mut instance = runtime.instantiate(&component, limits).unwrap();
    let error = instance
        .dispatch(&[command("example.tools.hog", None, vec![])])
        .unwrap_err();
    assert!(
        matches!(
            error.kind,
            ErrorKind::LimitExceeded | ErrorKind::ExtensionFailed
        ),
        "{error}"
    );
}

#[test]
fn a_trap_fails_only_that_instance() {
    let (runtime, component) = runtime();
    let mut broken = runtime.instantiate(&component, Limits::default()).unwrap();
    let error = broken
        .dispatch(&[command("example.tools.trap", None, vec![])])
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::ExtensionFailed);

    // A fresh instance of the same component (a new activation generation) works.
    let mut fresh = runtime.instantiate(&component, Limits::default()).unwrap();
    assert_eq!(
        fresh
            .dispatch(&[command("example.tools.unknown", None, vec![])])
            .unwrap(),
        RoundStatus::Idle
    );
}

#[test]
fn pending_operation_capacity_is_bounded() {
    let (runtime, component) = runtime();
    let mut instance = runtime
        .instantiate(
            &component,
            Limits {
                pending_operations: 1,
                ..Limits::default()
            },
        )
        .unwrap();
    instance.put_snapshot(1, String::from("ab"));
    instance.put_snapshot(2, String::from("cd"));
    instance
        .dispatch(&[command(
            "example.tools.uppercase",
            Some(1),
            vec![selection(0, 1)],
        )])
        .unwrap();
    instance
        .dispatch(&[command(
            "example.tools.uppercase",
            Some(2),
            vec![selection(0, 1)],
        )])
        .unwrap();
    assert_eq!(instance.state().accepted.len(), 1);
    assert!(
        instance
            .state()
            .logs
            .iter()
            .any(|(_, text)| text.contains("too many pending"))
    );
}

fn provider_request(kind: ProviderKind, text: &str) -> Inbound {
    Inbound::ProviderRequest(ProviderRequest {
        request: 41,
        provider: "example.tools.provider".into(),
        kind,
        snapshot: 9,
        document: 1,
        version: 3,
        length: text.len() as u64,
        range: None,
        cursor: None,
        trigger: None,
        item: None,
        context: None,
    })
}

#[test]
fn a_diagnostics_provider_answers_the_request_it_was_given() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    let text = "fine\nTODO: later\nTODO again\n";
    instance.put_snapshot(9, String::from(text));
    instance
        .dispatch(&[provider_request(ProviderKind::Diagnostics, text)])
        .unwrap();
    let provided = instance.take_provided();
    let [Provided::Diagnostics { request, items }] = provided.as_slice() else {
        panic!("{provided:?}");
    };
    assert_eq!(*request, 41, "the answer names its request");
    let starts: Vec<u64> = items.iter().map(|d| d.range.start).collect();
    assert_eq!(starts, [5, 17]);
    assert!(
        items
            .iter()
            .all(|d| d.severity == 2 && d.message == "TODO found")
    );
}

#[test]
fn a_formatting_provider_answers_with_edits_against_the_snapshot() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    let text = "a  \nb\r\nc \t\n";
    instance.put_snapshot(9, String::from(text));
    instance
        .dispatch(&[provider_request(ProviderKind::Formatting, text)])
        .unwrap();
    let provided = instance.take_provided();
    let [Provided::Edits { request, edits }] = provided.as_slice() else {
        panic!("{provided:?}");
    };
    assert_eq!(*request, 41);
    let ranges: Vec<(u64, u64)> = edits.iter().map(|e| (e.range.start, e.range.end)).collect();
    assert_eq!(ranges, [(1, 3), (8, 10)]);
    assert!(edits.iter().all(|e| e.text.is_empty()));
}

#[test]
fn a_completion_provider_offers_items_and_resolves_one_back_to_its_origin() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance.put_snapshot(9, String::from("lo"));
    let mut ask = provider_request(ProviderKind::Completion, "lo");
    if let Inbound::ProviderRequest(request) = &mut ask {
        request.cursor = Some(2);
        request.trigger = Some(".".into());
    }
    instance.dispatch(&[ask]).unwrap();
    let provided = instance.take_provided();
    let [
        Provided::Completions {
            request,
            items,
            incomplete,
        },
    ] = provided.as_slice()
    else {
        panic!("{provided:?}");
    };
    assert_eq!(*request, 41);
    assert!(!incomplete);
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["loog_hello", "loog_world"]);
    assert_eq!(items[0].insert_text.as_deref(), Some("loog_hello()"));

    // The opaque data comes back unchanged with the resolve request.
    let mut resolve = provider_request(ProviderKind::CompletionResolve, "lo");
    if let Inbound::ProviderRequest(request) = &mut resolve {
        request.request = 42;
        request.item = Some(items[1].clone());
    }
    instance.put_snapshot(9, String::from("lo"));
    instance.dispatch(&[resolve]).unwrap();
    let provided = instance.take_provided();
    let [
        Provided::Completions {
            request,
            items: resolved,
            ..
        },
    ] = provided.as_slice()
    else {
        panic!("{provided:?}");
    };
    assert_eq!(*request, 42);
    assert_eq!(resolved[0].label, "loog_world");
    assert_eq!(resolved[0].documentation.as_deref(), Some("docs for world"));
    let _: Option<&WireCompletionItem> = resolved.first();
}

#[test]
fn a_guest_without_the_ports_is_denied_storage_and_files() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance.put_settings(std::collections::BTreeMap::from([(
        "example.tools.spec".to_owned(),
        r#"{"op":"set","scope":"user","key":"a","value":"b"}"#.to_owned(),
    )]));
    instance
        .dispatch(&[command("example.tools.op", None, vec![])])
        .unwrap();
    let logs: Vec<_> = instance.state().logs.iter().map(|l| l.1.clone()).collect();
    assert!(logs.iter().any(|l| l.contains("not granted")), "{logs:?}");
}

#[test]
fn a_guest_can_start_and_cancel_a_task_and_see_only_the_folders_it_was_given() {
    use loog_extension_host::RootRef;
    use std::collections::BTreeMap;
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance.put_roots(vec![RootRef {
        id: 7,
        name: "project".into(),
        path: "/project".into(),
    }]);
    instance.put_settings(BTreeMap::from([(
        "example.tools.task".to_owned(),
        r#"{"program":"tool","args":["--check"],"cwd":"sub"}"#.to_owned(),
    )]));
    instance
        .dispatch(&[command("example.tools.run", None, vec![])])
        .unwrap();
    let started = instance.take_started_tasks();
    assert_eq!(started.len(), 1, "logs: {:?}", instance.state().logs);
    let request = &started[0].request;
    assert_eq!(
        (
            request.root,
            request.program.as_str(),
            request.args.as_slice()
        ),
        (7, "tool", ["--check".to_owned()].as_slice())
    );
    assert_eq!(request.cwd.as_deref(), Some("sub"));

    instance
        .dispatch(&[command("example.tools.cancel", None, vec![])])
        .unwrap();
    assert_eq!(instance.take_cancelled_tasks(), [started[0].task]);
}

#[test]
fn an_instance_cannot_have_more_tasks_running_than_its_limit() {
    use loog_extension_host::RootRef;
    use std::collections::BTreeMap;
    let (runtime, component) = runtime();
    let mut instance = runtime
        .instantiate(
            &component,
            Limits {
                tasks: 1,
                ..Limits::default()
            },
        )
        .unwrap();
    instance.put_roots(vec![RootRef {
        id: 1,
        name: "p".into(),
        path: "/p".into(),
    }]);
    instance.put_settings(BTreeMap::from([(
        "example.tools.task".to_owned(),
        r#"{"program":"t"}"#.to_owned(),
    )]));
    instance
        .dispatch(&[command("example.tools.run", None, vec![])])
        .unwrap();
    instance
        .dispatch(&[command("example.tools.run", None, vec![])])
        .unwrap();
    assert_eq!(instance.take_started_tasks().len(), 1);
    assert!(
        instance
            .state()
            .logs
            .iter()
            .any(|(_, t)| t.contains("too many running tasks")),
        "{:?}",
        instance.state().logs
    );
    // Freeing the slot lets the next one in.
    instance.task_ended();
    instance
        .dispatch(&[command("example.tools.run", None, vec![])])
        .unwrap();
    assert_eq!(instance.take_started_tasks().len(), 1);
}

#[test]
fn side_effects_are_refused_while_a_save_participant_runs_and_allowed_again_after_its_answer() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance.put_snapshot(5, String::from("hello"));

    // Another callback tries to edit while a save request (99) is open.
    instance.begin_save(99);
    instance
        .dispatch(&[command(
            "example.tools.uppercase",
            Some(5),
            vec![selection(0, 5)],
        )])
        .unwrap();
    assert!(instance.take_accepted().is_empty());
    assert!(
        instance
            .state()
            .logs
            .iter()
            .any(|(_, text)| text.contains("not allowed while a save participant runs")),
        "{:?}",
        instance.state().logs
    );

    // Ending the request (a timeout, say) lifts the restriction.
    instance.end_save(99);
    instance.put_snapshot(5, String::from("hello"));
    instance
        .dispatch(&[command(
            "example.tools.uppercase",
            Some(5),
            vec![selection(0, 5)],
        )])
        .unwrap();
    assert_eq!(instance.take_accepted().len(), 1);
}

#[test]
fn a_save_participant_answers_with_edits_and_that_answer_lifts_the_restriction() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    let text = "a  \nb\n";
    instance.put_snapshot(9, String::from(text));
    instance.begin_save(41);
    instance
        .dispatch(&[provider_request(ProviderKind::Save, text)])
        .unwrap();
    let provided = instance.take_provided();
    let [Provided::Edits { request, edits }] = provided.as_slice() else {
        panic!("{provided:?}");
    };
    assert_eq!((*request, edits.len()), (41, 1));
    instance.put_snapshot(5, String::from("hello"));
    instance
        .dispatch(&[command(
            "example.tools.uppercase",
            Some(5),
            vec![selection(0, 5)],
        )])
        .unwrap();
    assert_eq!(
        instance.take_accepted().len(),
        1,
        "the answer ended the restriction"
    );
}

#[test]
fn a_rust_widget_uses_general_node_operations_and_receives_its_events() {
    use loog_extension_host::{UiEvent, UiEventPayload};
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[Inbound::RunCommand(CommandContext {
            call: 7,
            command: "example.tools.widget".into(),
            snapshot: None,
            selections: vec![],
            selection_precondition: None,
        })])
        .unwrap();
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].description.background, Some(0x334455));
    let node = nodes[0].node;
    let click = || {
        Inbound::UiEvent(UiEvent {
            node,
            id: "ext.example.example-status".into(),
            payload: UiEventPayload::Click,
        })
    };
    instance.dispatch(&[click()]).unwrap();
    instance.dispatch(&[]).unwrap();
    let updated = instance.take_ui_snapshot().unwrap();
    assert_eq!(updated[0].description.text.as_deref(), Some("Ready"));
    assert_eq!(updated[0].description.background, Some(0x228844));
    instance.dispatch(&[click()]).unwrap();
    instance.dispatch(&[]).unwrap();
    assert!(instance.take_ui_snapshot().unwrap().is_empty());
}

#[test]
fn relative_ui_placement_crosses_the_versioned_component_interface() {
    use loog_extension_host::{UiEvent, UiEventPayload, UiRelation, UiTarget};
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[Inbound::RunCommand(CommandContext {
            call: 8,
            command: "example.tools.relative-widget".into(),
            snapshot: None,
            selections: vec![],
            selection_precondition: None,
        })])
        .unwrap();
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    assert_eq!(nodes.len(), 1);
    let node = nodes[0].node;
    let placement = nodes[0].placement.as_ref().unwrap();
    assert!(matches!(&placement.target, UiTarget::PublicId(id) if id == "demo.cursor"));
    assert!(matches!(placement.relation, UiRelation::Before));
    assert_eq!(placement.order, 100);
    let click = Inbound::UiEvent(UiEvent {
        node,
        id: "relative-status".into(),
        payload: UiEventPayload::Click,
    });
    instance.dispatch(std::slice::from_ref(&click)).unwrap();
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    assert_eq!(nodes[0].node, node);
    let placement = nodes[0].placement.as_ref().unwrap();
    assert!(matches!(&placement.target, UiTarget::PublicId(id) if id == "demo.encoding"));
    assert!(matches!(placement.relation, UiRelation::After));
    instance.dispatch(&[click]).unwrap();
    instance.dispatch(&[]).unwrap();
    assert!(instance.take_ui_snapshot().unwrap().is_empty());
}

#[test]
fn motion_crosses_the_versioned_component_interface_as_data() {
    use loog_extension_host::{
        MotionDirection, MotionEasing, MotionProperty, UiEvent, UiEventPayload,
    };
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[Inbound::RunCommand(CommandContext {
            call: 9,
            command: "example.tools.motion".into(),
            snapshot: None,
            selections: vec![],
            selection_precondition: None,
        })])
        .unwrap();
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    assert_eq!(nodes.len(), 1);
    let motion = &nodes[0].motion;
    let (_, animation) = motion.animation.as_ref().expect("the animation arrived");
    assert_eq!(animation.duration_ms, 800);
    assert_eq!(animation.iterations, None, "endless unless asked otherwise");
    assert!(matches!(animation.direction, MotionDirection::Normal));
    assert_eq!(animation.tracks.len(), 2);
    assert!(matches!(
        animation.tracks[0].property,
        MotionProperty::Rotation
    ));
    assert_eq!(
        animation.tracks[1]
            .keyframes
            .iter()
            .map(|key| (key.offset, key.value))
            .collect::<Vec<_>>(),
        [(0.0, 1.0), (0.5, 0.5), (1.0, 1.0)]
    );
    assert!(matches!(
        animation.tracks[1].easing,
        MotionEasing::CubicBezier(_)
    ));
    assert_eq!(motion.smoothing.len(), 1);
    assert_eq!(motion.smoothing[0].duration_ms, 120);
    assert!(matches!(
        motion.resting.as_slice(),
        [(MotionProperty::TranslateX, value)] if *value == 6.0
    ));
    let node = nodes[0].node;
    instance
        .dispatch(&[Inbound::UiEvent(UiEvent {
            node,
            id: "motion-icon".into(),
            payload: UiEventPayload::Click,
        })])
        .unwrap();
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    assert!(
        nodes[0].motion.animation.is_none(),
        "stopped by the extension"
    );
    assert_eq!(nodes[0].motion.resting.len(), 1, "its resting values stay");
}

fn pairs(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn a_confirmed_link_crosses_the_interface_and_its_answer_comes_back() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance.set_link_formatter(std::sync::Arc::new(|route, params| {
        Ok(format!("loog://ext/example.tools/{route}?{}", params.len()))
    }));
    assert!(!instance.has_link_events());
    instance
        .deliver_link(1, "connect".into(), pairs(&[("host", "a"), ("port", "22")]))
        .unwrap();
    instance.deliver_link(2, "fail".into(), Vec::new()).unwrap();
    instance
        .deliver_link(3, "format".into(), Vec::new())
        .unwrap();
    instance
        .deliver_link(4, "silent".into(), Vec::new())
        .unwrap();
    assert!(instance.has_link_events());
    instance.dispatch(&[]).unwrap();
    assert!(!instance.has_link_events(), "the guest read them all");

    let logs: Vec<String> = instance
        .state()
        .logs
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert!(logs.contains(&"link 1 connect 2".to_owned()), "{logs:?}");
    assert!(
        logs.iter()
            .any(|text| text == "formatted Ok(\"loog://ext/example.tools/connect?1\")"),
        "{logs:?}"
    );
    let done = instance.take_link_completions();
    // The silent link has not been answered; the others were, in the order they were read.
    assert_eq!(done.iter().map(|c| c.id).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(done[1].failure.as_deref(), Some("no such server"));
    assert!(done[0].failure.is_none() && done[2].failure.is_none());
}

#[test]
fn a_guest_that_does_not_read_its_links_cannot_make_the_host_queue_more_than_eight() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    for link in 0..8 {
        instance
            .deliver_link(link, "connect".into(), Vec::new())
            .unwrap();
    }
    assert!(
        instance
            .deliver_link(9, "connect".into(), Vec::new())
            .is_err()
    );
}

#[test]
fn a_notification_crosses_the_interface_and_what_the_person_did_comes_back() {
    use loog_extension_host::NotificationRequest;
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[command("example.tools.notify", None, vec![])])
        .unwrap();
    let requests = instance.take_notification_requests();
    assert_eq!(requests.len(), 1);
    let NotificationRequest::Raise { key, notification } = &requests[0] else {
        panic!("a raise was asked for");
    };
    assert_eq!(
        (key.as_str(), notification.title.as_str()),
        ("sync", "Sync failed")
    );
    assert_eq!(notification.actions[0].id, "retry");

    // The person ran the action, then dismissed it; the guest reads both in order.
    instance
        .deliver_notification_action("sync".into(), "retry".into())
        .unwrap();
    assert!(instance.has_notification_events());
    instance.dispatch(&[]).unwrap();
    assert!(!instance.has_notification_events());
    instance
        .deliver_notification_dismissed("sync".into())
        .unwrap();
    instance.dispatch(&[]).unwrap();
    let logs: Vec<String> = instance
        .state()
        .logs
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert!(
        logs.contains(&"notification action sync retry".to_owned()),
        "{logs:?}"
    );
    assert!(
        logs.contains(&"notification dismissed sync".to_owned()),
        "{logs:?}"
    );

    // A dismissed key is no longer live: there is nothing to run an action on.
    assert!(
        instance
            .deliver_notification_action("sync".into(), "retry".into())
            .is_err()
    );
}

#[test]
fn a_recent_entry_crosses_the_interface_and_what_the_person_did_comes_back() {
    use loog_extension_host::RecentRequest;
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[
            command("example.tools.recent", None, vec![]),
            command("example.tools.unrecent", None, vec![]),
        ])
        .unwrap();
    let requests = instance.take_recent_requests();
    assert!(matches!(&requests[..], [
        RecentRequest::Remember { key, entry },
        RecentRequest::Forget { key: forgotten },
    ] if key == "box-1" && entry.label == "Box" && forgotten == "box-1"));

    // The person chose an entry the extension has not seen since it started, then removed it.
    instance.deliver_recent_activated("box-1".into()).unwrap();
    assert!(instance.has_recent_events());
    instance.dispatch(&[]).unwrap();
    assert!(!instance.has_recent_events());
    instance.deliver_recent_removed("box-1".into()).unwrap();
    instance.dispatch(&[]).unwrap();
    let logs: Vec<String> = instance
        .state()
        .logs
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert!(
        logs.contains(&"recent activated box-1".to_owned()),
        "{logs:?}"
    );
    assert!(
        logs.contains(&"recent removed box-1".to_owned()),
        "{logs:?}"
    );
}

#[test]
fn a_guest_withdraws_its_notification_by_key() {
    use loog_extension_host::NotificationRequest;
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[
            command("example.tools.notify", None, vec![]),
            command("example.tools.unnotify", None, vec![]),
        ])
        .unwrap();
    let requests = instance.take_notification_requests();
    assert!(matches!(&requests[..], [
        NotificationRequest::Raise { .. },
        NotificationRequest::Withdraw { key },
    ] if key == "sync"));
}

fn logs_of(instance: &loog_extension_host::Instance) -> Vec<String> {
    instance
        .state()
        .logs
        .iter()
        .map(|(_, text)| text.clone())
        .collect()
}

#[test]
fn a_guest_reads_selection_events_in_order_and_a_stale_lease_refuses_its_edit() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    // Nothing is focused, so there is nothing to lease.
    instance
        .dispatch(&[command("example.tools.lease", None, vec![])])
        .unwrap();
    instance.deliver_selection(Some(7), vec![(0, 0, false)]);
    assert!(instance.has_selection_events());
    instance.deliver_selection(Some(7), vec![(2, 5, true)]);
    instance.deliver_selection(Some(9), vec![(1, 1, false)]);
    instance
        .dispatch(&[command("example.tools.lease", None, vec![])])
        .unwrap();
    assert!(!instance.has_selection_events());
    let logs = logs_of(&instance);
    let relevant: Vec<&str> = logs
        .iter()
        .map(String::as_str)
        .filter(|line| {
            line.starts_with("focus") || line.starts_with("selection") || line.starts_with("lease")
        })
        .collect();
    // The unread changes of one round merge, so the guest sees focus moves in order and
    // only the latest selection.
    assert_eq!(
        relevant,
        [
            "lease none",
            "focus Some(7)",
            "focus Some(9)",
            "selection 9 gen 3 n 1 first Some((1, 1))",
            "lease 3",
        ],
        "{logs:?}"
    );
    // The lease holds while the selection stays, and fails once it moves.
    instance
        .dispatch(&[command("example.tools.leased-edit:3", None, vec![])])
        .unwrap();
    instance.deliver_selection(Some(9), vec![(4, 4, false)]);
    instance
        .dispatch(&[command("example.tools.leased-edit:3", None, vec![])])
        .unwrap();
    let logs = logs_of(&instance);
    assert!(
        logs.contains(&"leased edit accepted".to_owned()),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.starts_with("leased edit refused")),
        "{logs:?}"
    );
}

#[test]
fn a_guest_reads_the_keys_a_rule_sent_to_its_hook_in_order() {
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance.deliver_hook("example.tools.mode".into(), "h".into());
    instance.deliver_hook("example.tools.mode".into(), "ctrl+k d".into());
    assert!(instance.has_hook_events());
    instance.dispatch(&[]).unwrap();
    assert!(!instance.has_hook_events());
    let logs = logs_of(&instance);
    let hooks: Vec<&str> = logs
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("hook"))
        .collect();
    assert_eq!(
        hooks,
        [
            "hook example.tools.mode keys h",
            "hook example.tools.mode keys ctrl+k d"
        ]
    );
}

#[test]
fn a_guest_calls_a_command_answers_an_invocation_and_hears_how_its_call_ended() {
    use loog_extension_host::{CommandDelivery, CommandRequest};
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[command(
            r#"example.tools.call:other.ext.open|{"path":"a.rs"}"#,
            None,
            vec![],
        )])
        .unwrap();
    let requests = instance.take_command_requests();
    assert_eq!(
        requests,
        [CommandRequest::Call {
            call: 1,
            command: "other.ext.open".into(),
            args: r#"{"path":"a.rs"}"#.into()
        }]
    );
    // The application delivers the answer; the call finishes once.
    instance.deliver_command(CommandDelivery::Completed {
        call: 1,
        outcome: Ok(r#"{"lines":3}"#.into()),
    });
    instance.deliver_command(CommandDelivery::Completed {
        call: 1,
        outcome: Ok("stale".into()),
    });
    // Someone calls a command of this extension: the guest answers with the arguments.
    instance.deliver_command(CommandDelivery::Invoked {
        call: 40,
        command: "example.tools.echo".into(),
        args: "[1,2]".into(),
    });
    instance.deliver_command(CommandDelivery::Cancelled { call: 41 });
    assert!(instance.has_command_events());
    instance.dispatch(&[]).unwrap();
    assert!(!instance.has_command_events());
    let logs = logs_of(&instance);
    for expected in [
        "call started 1",
        r#"completed 1 Ok("{\"lines\":3}")"#,
        "invoked 40 example.tools.echo [1,2]",
        "cancelled 41",
    ] {
        assert!(logs.contains(&expected.to_owned()), "{expected}: {logs:?}");
    }
    assert!(!logs.iter().any(|line| line.contains("stale")), "{logs:?}");
    assert_eq!(
        instance.take_command_requests(),
        [CommandRequest::Respond {
            call: 40,
            outcome: Ok("[1,2]".into())
        }]
    );
    // A refusal is immediate.
    instance
        .dispatch(&[command(
            &format!("example.tools.call:x.y.z|{}", "a".repeat(70_000)),
            None,
            vec![],
        )])
        .unwrap();
    assert!(
        logs_of(&instance)
            .iter()
            .any(|l| l.starts_with("call refused"))
    );
}

#[test]
fn a_guest_offers_items_to_run_and_is_told_which_one_was_chosen() {
    use loog_extension_host::RunnableChange;
    let (runtime, component) = runtime();
    let mut instance = runtime.instantiate(&component, Limits::default()).unwrap();
    instance
        .dispatch(&[command("example.tools.offer", None, vec![])])
        .unwrap();
    let changes = instance.take_runnable_changes();
    let [
        RunnableChange {
            set,
            items: Some(items),
        },
    ] = &changes[..]
    else {
        panic!("{changes:?}")
    };
    assert_eq!(set, "example.tools.tests");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].group, ["tests", "unit"]);
    assert_eq!(items[1].label, "Second");

    instance.deliver_runnable_choice("example.tools.tests".into(), "b".into());
    assert!(instance.has_runnable_events());
    instance
        .dispatch(&[command("example.tools.unoffer", None, vec![])])
        .unwrap();
    assert!(!instance.has_runnable_events());
    assert!(logs_of(&instance).contains(&"run example.tools.tests b".to_owned()));
    assert_eq!(
        instance.take_runnable_changes(),
        [RunnableChange {
            set: "example.tools.tests".into(),
            items: None
        }]
    );
}
