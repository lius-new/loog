//! Every example in `examples/extensions` is built and driven through the real host, so the
//! examples cannot drift from the contracts they teach.
use loog_extension_host::{
    CanvasPhase, CommandContext, CommandDelivery, CommandRequest, ContextValue, DocumentRef,
    DocumentView, Inbound, Limits, NotificationRequest, OutputChannel, Runtime, TaskExit,
    TaskOutput, UiEvent, UiEventPayload, UiNode, UiParent,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use wasmtime::component::Component;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Build every example once and return the component of `crate_name` (`example_modal_keys`).
fn component_bytes(crate_name: &str) -> Vec<u8> {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    let target = BUILT.get_or_init(|| {
        let root = repo();
        let target = root.join("target/extension-examples");
        let status = Command::new("cargo")
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-unknown-unknown",
                "--workspace",
                "--exclude",
                "componentize",
                "--target-dir",
            ])
            .arg(&target)
            .current_dir(root.join("examples/extensions"))
            .status()
            .expect("cargo is available");
        assert!(status.success(), "the examples failed to build");
        target
    });
    let module =
        std::fs::read(target.join(format!("wasm32-unknown-unknown/release/{crate_name}.wasm")))
            .unwrap();
    wit_component::ComponentEncoder::default()
        .module(&module)
        .unwrap()
        .validate(true)
        .encode()
        .unwrap()
}

fn instantiate(crate_name: &str) -> loog_extension_host::Instance {
    let runtime = Runtime::new().unwrap();
    let component: Component = runtime.compile(&component_bytes(crate_name)).unwrap();
    runtime.instantiate(&component, Limits::default()).unwrap()
}

fn command(name: &str) -> Inbound {
    Inbound::RunCommand(CommandContext {
        call: 1,
        command: name.into(),
        snapshot: None,
        selections: vec![],
        selection_precondition: None,
    })
}

fn logs(instance: &loog_extension_host::Instance) -> Vec<String> {
    instance
        .state()
        .logs
        .iter()
        .map(|(_, text)| text.clone())
        .collect()
}

fn event(node: u64, id: &str, payload: UiEventPayload) -> Inbound {
    Inbound::UiEvent(UiEvent {
        node,
        id: id.into(),
        payload,
    })
}

fn find<'a>(nodes: &'a [UiNode], id: &str) -> &'a UiNode {
    nodes
        .iter()
        .find(|node| node.description.id == id)
        .unwrap_or_else(|| panic!("no node {id}"))
}

fn text_of(nodes: &[UiNode], id: &str) -> String {
    find(nodes, id).description.text.clone().unwrap_or_default()
}

fn document(id: u64, text: &str) -> DocumentView {
    DocumentView {
        reference: DocumentRef {
            document: id,
            lifecycle: 1,
            path: "/project/a.txt".into(),
            language: "Text".into(),
            variant: None,
            version: 1,
        },
        text: Some(Arc::new(text.to_owned())),
    }
}

#[test]
fn modal_keys_owns_input_shows_the_mode_and_edits_from_a_leased_selection() {
    let mut instance = instantiate("example_modal_keys");
    instance.put_documents(vec![document(1, "éa one\r\n   two\n")], &[]);
    instance
        .dispatch(&[command("example.modal-keys.toggle")])
        .unwrap();
    assert_eq!(
        instance.take_context_keys(),
        Some(vec![(
            "input.mode".to_owned(),
            ContextValue::Text("normal".into())
        )])
    );
    let nodes = instance.take_ui_snapshot().unwrap();
    assert_eq!(text_of(&nodes, "mode"), "-- NORMAL --");
    assert!(
        find(&nodes, "mode").placement.is_some(),
        "in the status bar"
    );

    // What each hook makes of the text, with the caret at byte `at`.
    let mut edit = |at: u64, hook: &str| {
        instance.deliver_selection(Some(1), vec![(at, at, false)]);
        instance.dispatch(&[]).unwrap();
        instance.deliver_hook(format!("example.modal-keys.{hook}"), "x".into());
        instance.dispatch(&[]).unwrap();
        instance.take_accepted().into_iter().next().map(|edit| {
            assert!(edit.selection_precondition.is_some(), "carries a lease");
            let change = &edit.documents[0].edits[0];
            (change.range.start, change.range.end, change.text.clone())
        })
    };
    // "é" is two bytes: the whole character goes.
    assert_eq!(edit(0, "delete"), Some((0, 2, String::new())));
    // Up to the line ending, which stays.
    assert_eq!(edit(2, "delete-to-end"), Some((2, 7, String::new())));
    // The line ending and the next line's indentation become one space.
    assert_eq!(edit(0, "join"), Some((7, 12, " ".into())));
    assert_eq!(edit(2, "toggle-case"), Some((2, 3, "A".into())));
    // Swallowed keys, and a character with no case, change nothing.
    assert_eq!(edit(2, "ignore"), None);
    assert_eq!(edit(3, "toggle-case"), None);

    instance.deliver_hook("example.modal-keys.insert".into(), "i".into());
    instance.dispatch(&[]).unwrap();
    assert_eq!(
        text_of(&instance.take_ui_snapshot().unwrap(), "mode"),
        "-- INSERT --"
    );

    // Toggling again gives the keys back and takes the label away.
    instance
        .dispatch(&[command("example.modal-keys.toggle")])
        .unwrap();
    assert_eq!(instance.take_context_keys(), Some(vec![]));
    assert!(instance.take_ui_snapshot().unwrap().is_empty());
}

#[test]
fn ui_gallery_builds_its_panel_and_answers_the_list_and_the_canvas() {
    let mut instance = instantiate("example_ui_gallery");
    instance
        .dispatch(&[command("example.ui-gallery.open")])
        .unwrap();
    let nodes = instance.take_ui_snapshot().expect("the panel is published");
    let by_id = |id: &str| nodes.iter().find(|node| node.description.id == id).unwrap();

    // Drawn as the application's own controls, with the extension holding the state.
    let role = |nodes: &[_], id: &str| {
        serde_json::to_value(&find(nodes, id).control).unwrap()["role"].clone()
    };
    assert_eq!(role(&nodes, "check")["Checkbox"], "Off");
    let check = by_id("check").node;
    instance
        .dispatch(&[event(check, "check", UiEventPayload::Click)])
        .unwrap();
    let toggled = instance.take_ui_snapshot().unwrap();
    assert_eq!(role(&toggled, "check")["Checkbox"], "On");

    // Placed against a public target, styled by theme role.
    assert!(by_id("gallery").placement.is_some());
    assert!(by_id("gallery").style.is_some());
    // A list of ten thousand rows and no row nodes until the host says which are visible.
    let list = by_id("list");
    assert_eq!(list.rows.as_ref().unwrap().count, 10_000);
    assert!(!nodes.iter().any(|node| node.row.is_some()));
    assert_eq!(
        by_id("scroll").scroll.as_ref().unwrap().content_height,
        240.0
    );
    let canvas = by_id("canvas");
    assert_eq!(canvas.canvas.as_ref().unwrap().revision, 1);
    let (list_node, canvas_node) = (list.node, canvas.node);

    // The host reports rows 0 to 8 as visible: exactly those rows are made.
    instance.deliver_rows_range(list_node, 0, 8);
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    let mut rows: Vec<u32> = nodes.iter().filter_map(|node| node.row).collect();
    rows.sort();
    assert_eq!(rows, (0..8).collect::<Vec<_>>());
    assert!(
        nodes
            .iter()
            .filter(|n| n.row.is_some())
            .all(|n| matches!(n.parent, UiParent::Node(p) if p == list_node))
    );

    // Scrolling the list swaps the rows, never growing past the window.
    instance.deliver_rows_range(list_node, 4000, 4008);
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    let rows: Vec<u32> = nodes.iter().filter_map(|node| node.row).collect();
    assert_eq!(rows.len(), 8);
    assert!(rows.iter().all(|row| (4000..4008).contains(row)));

    // Typing filters the list: the numbers containing "999".
    let filter = find(&nodes, "filter").node;
    let input = UiEventPayload::Input("999".into());
    instance
        .dispatch(&[event(filter, "filter", input)])
        .unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    assert_eq!(find(&nodes, "list").rows.as_ref().unwrap().count, 19);
    assert_eq!(text_of(&nodes, "status"), "19 of 10000 rows");

    // Dragging over the canvas draws and reports.
    instance.deliver_canvas_pointer(canvas_node, 10.0, 10.0, CanvasPhase::Down, None);
    instance.dispatch(&[]).unwrap();
    instance.deliver_canvas_pointer(canvas_node, 100.0, 50.0, CanvasPhase::Move, None);
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    let canvas = nodes.iter().find(|n| n.node == canvas_node).unwrap();
    assert_eq!(
        canvas.canvas.as_ref().unwrap().revision,
        3,
        "drawn twice more"
    );
    assert_eq!(text_of(&nodes, "status"), "Drawing at 100, 50");

    let close = find(&nodes, "close").node;
    instance
        .dispatch(&[event(close, "close", UiEventPayload::Click)])
        .unwrap();
    assert!(instance.take_ui_snapshot().unwrap().is_empty());
}

#[test]
fn command_hub_answers_calls_and_makes_its_own() {
    let mut instance = instantiate("example_command_hub");
    // Someone calls `sum` with arguments Loog already checked.
    instance.deliver_command(CommandDelivery::Invoked {
        call: 9,
        command: "example.command-hub.sum".into(),
        args: r#"{"numbers":[1,2,3.5]}"#.into(),
    });
    instance.dispatch(&[]).unwrap();
    assert_eq!(
        instance.take_command_requests(),
        [CommandRequest::Respond {
            call: 9,
            outcome: Ok(r#"{"total":6.5}"#.into())
        }]
    );
    // An invocation of a name it does not own is an error answer, not a trap.
    instance.deliver_command(CommandDelivery::Invoked {
        call: 10,
        command: "example.command-hub.nothing".into(),
        args: "null".into(),
    });
    instance.dispatch(&[]).unwrap();
    assert!(matches!(
        &instance.take_command_requests()[..],
        [CommandRequest::Respond {
            call: 10,
            outcome: Err(_)
        }]
    ));

    // A panel button makes one call, and its result is listed.
    instance
        .dispatch(&[command("example.command-hub.panel")])
        .unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    let button = find(&nodes, "call-0").node;
    instance
        .dispatch(&[event(button, "call-0", UiEventPayload::Click)])
        .unwrap();
    let requests = instance.take_command_requests();
    let [CommandRequest::Call { call, .. }] = &requests[..] else {
        panic!("{requests:?}")
    };
    instance.deliver_command(CommandDelivery::Completed {
        call: *call,
        outcome: Ok(r#"{"total":6.5}"#.into()),
    });
    instance.dispatch(&[]).unwrap();
    assert_eq!(
        text_of(&instance.take_ui_snapshot().unwrap(), "line-0"),
        r#"example.command-hub.sum returned {"total":6.5}"#
    );

    // The demo makes every call, in order.
    instance
        .dispatch(&[command("example.command-hub.demo")])
        .unwrap();
    let calls: Vec<String> = instance
        .take_command_requests()
        .into_iter()
        .filter_map(|request| match request {
            CommandRequest::Call { command, .. } => Some(command),
            _ => None,
        })
        .collect();
    assert_eq!(
        calls,
        [
            "example.command-hub.sum",
            "example.command-hub.sum",
            "example.command-hub.guarded",
            "host.workspace.toggle_output",
            "host.workspace.revoke_workspace_trust",
        ]
    );
    assert!(logs(&instance).iter().any(|l| l.contains("call 2:")));

    // `Toggle Ready` sets the key the guarded command's `when` reads.
    instance
        .dispatch(&[command("example.command-hub.ready")])
        .unwrap();
    assert_eq!(
        instance.take_context_keys(),
        Some(vec![("ready".to_owned(), ContextValue::Bool(true))])
    );
}

#[test]
fn task_list_offers_its_items_and_starts_the_chosen_one() {
    let mut instance = instantiate("example_task_list");
    instance.put_roots(vec![loog_extension_host::RootRef {
        id: 1,
        name: "project".into(),
        path: "/project".into(),
    }]);
    instance.dispatch(&[]).unwrap();
    let changes = instance.take_runnable_changes();
    let [change] = &changes[..] else {
        panic!("{changes:?}")
    };
    assert_eq!(change.set, "example.task-list.tools");
    let items = change.items.as_ref().unwrap();
    assert_eq!(
        items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
        ["version", "status", "log", "diff", "branches"]
    );
    assert_eq!(items[4].group, ["Git", "Branches"]);

    instance.deliver_runnable_choice("example.task-list.tools".into(), "version".into());
    instance.dispatch(&[]).unwrap();
    let started = instance.take_started_tasks();
    let [task] = &started[..] else {
        panic!("{started:?}\n{:?}", logs(&instance))
    };
    assert_eq!(task.request.program, "git");
    assert_eq!(task.request.args, ["--version"]);

    // Choosing opens the panel, which lists the output as it arrives.
    let nodes = instance.take_ui_snapshot().expect("the panel");
    let list = find(&nodes, "output").node;
    instance
        .dispatch(&[Inbound::TaskOutput(TaskOutput {
            task: task.task,
            channel: OutputChannel::Stdout,
            text: "git version 2\nsecond line\n".into(),
            truncated: false,
        })])
        .unwrap();
    instance.deliver_rows_range(list, 0, 16);
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    assert_eq!(find(&nodes, "output").rows.as_ref().unwrap().count, 2);
    assert_eq!(text_of(&nodes, "line-1"), "second line");

    // Cancel asks for the task to stop; its end is notified.
    let cancel = find(&nodes, "cancel").node;
    instance
        .dispatch(&[event(cancel, "cancel", UiEventPayload::Click)])
        .unwrap();
    assert_eq!(instance.take_cancelled_tasks(), [task.task]);
    instance
        .dispatch(&[Inbound::TaskExited(TaskExit {
            task: task.task,
            code: None,
            cancelled: true,
            timed_out: false,
            output_truncated: false,
            error: None,
        })])
        .unwrap();
    let requests = instance.take_notification_requests();
    let [NotificationRequest::Raise { notification, .. }] = &requests[..] else {
        panic!("{requests:?}")
    };
    assert_eq!(notification.title, "git version was cancelled");
}

#[test]
fn component_gallery_asks_for_each_component_and_hears_what_was_done() {
    let mut instance = instantiate("example_component_gallery");
    instance
        .dispatch(&[command("example.component-gallery.open")])
        .unwrap();
    assert_eq!(logs(&instance), Vec::<String>::new(), "no component was refused");
    let nodes = instance.take_ui_snapshot().expect("the panel is published");
    let asked = nodes.iter().filter(|node| node.component.is_some()).count();
    // The first page's, and the select of pages.
    assert_eq!(asked, 7);

    let alert = find(&nodes, "component-0").node;
    instance.deliver_component(alert, "action".into(), "null".into());
    instance.dispatch(&[]).unwrap();
    assert_eq!(text_of(&instance.take_ui_snapshot().unwrap(), "status"), "alert: action");

    // Every page is accepted whole, within what one round may change.
    let picker = find(&nodes, "pages").node;
    let counts = [6, 14, 9, 9, 7, 5, 5, 7, 5, 8, 2, 3, 3, 4, 5, 3, 3, 4];
    for page in (1..counts.len()).chain([0]) {
        instance.deliver_component(picker, "change".into(), page.to_string());
        instance.dispatch(&[]).unwrap();
        assert_eq!(logs(&instance), Vec::<String>::new(), "page {page}: no component was refused");
        let now = instance.take_ui_snapshot().unwrap();
        // The select the page was chosen in is a component too.
        assert_eq!(now.iter().filter(|node| node.component.is_some()).count(), counts[page] + 1, "page {page}");
    }
}
