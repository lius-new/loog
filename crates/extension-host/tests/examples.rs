//! Every example in `examples/extensions` is built and driven through the real host, so the
//! examples cannot drift from the contracts they teach.
use loog_extension_host::{
    CanvasPhase, CommandContext, CommandDelivery, CommandRequest, ContextValue, DocumentRef,
    DocumentView, Inbound, Limits, Runtime, UiParent,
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
fn modal_keys_owns_input_and_edits_from_a_leased_selection() {
    let mut instance = instantiate("example_modal_keys");
    instance.put_documents(vec![document(1, "éa")], &[]);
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

    // The caret is before "é" (two bytes): `x` deletes the whole character.
    instance.deliver_selection(Some(1), vec![(0, 0, false)]);
    instance.dispatch(&[]).unwrap();
    instance.deliver_hook("example.modal-keys.delete".into(), "x".into());
    instance.dispatch(&[]).unwrap();
    let edits = instance.take_accepted();
    let [edit] = &edits[..] else {
        panic!("{edits:?}")
    };
    assert!(
        edit.selection_precondition.is_some(),
        "the edit carries a lease"
    );
    let change = &edit.documents[0].edits[0];
    assert_eq!((change.range.start, change.range.end), (0, 2));
    assert_eq!(change.text, "");

    // `i` enters insert mode, `Escape` returns.
    instance.deliver_hook("example.modal-keys.insert".into(), "i".into());
    instance.dispatch(&[]).unwrap();
    assert_eq!(
        instance.take_context_keys(),
        Some(vec![(
            "input.mode".to_owned(),
            ContextValue::Text("insert".into())
        )])
    );
    instance.deliver_hook("example.modal-keys.normal".into(), "escape".into());
    instance.dispatch(&[]).unwrap();
    assert_eq!(
        instance.take_context_keys(),
        Some(vec![(
            "input.mode".to_owned(),
            ContextValue::Text("normal".into())
        )])
    );

    // Toggling again gives the keys back.
    instance
        .dispatch(&[command("example.modal-keys.toggle")])
        .unwrap();
    assert_eq!(instance.take_context_keys(), Some(vec![]));
}

#[test]
fn ui_gallery_builds_its_panel_and_answers_the_list_and_the_canvas() {
    let mut instance = instantiate("example_ui_gallery");
    instance
        .dispatch(&[command("example.ui-gallery.open")])
        .unwrap();
    let nodes = instance.take_ui_snapshot().expect("the panel is published");
    let by_id = |id: &str| nodes.iter().find(|node| node.description.id == id).unwrap();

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

    // Selecting a row and pressing the canvas redraw and report.
    instance.deliver_rows_selected(list_node, 4002);
    instance.deliver_canvas_pointer(canvas_node, 100.0, 50.0, CanvasPhase::Down, None);
    instance.dispatch(&[]).unwrap();
    let nodes = instance.take_ui_snapshot().unwrap();
    let canvas = nodes.iter().find(|n| n.node == canvas_node).unwrap();
    assert_eq!(
        canvas.canvas.as_ref().unwrap().revision,
        2,
        "the canvas was redrawn"
    );
    let status = nodes.iter().find(|n| n.description.id == "status").unwrap();
    assert_eq!(
        status.description.text.as_deref(),
        Some("Canvas pressed at 100, 50")
    );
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

    // The demo makes five calls, in order, and logs how each ended.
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
    instance.deliver_command(CommandDelivery::Completed {
        call: 1,
        outcome: Ok(r#"{"total":6.5}"#.into()),
    });
    instance.deliver_command(CommandDelivery::Completed {
        call: 5,
        outcome: Err(
            "host.workspace.revoke_workspace_trust is not a public application command".into(),
        ),
    });
    instance.dispatch(&[]).unwrap();
    let logs = logs(&instance);
    assert!(
        logs.iter().any(|l| l == r#"call 1 returned {"total":6.5}"#),
        "{logs:?}"
    );
    assert!(
        logs.iter().any(|l| l.starts_with("call 5 failed")),
        "{logs:?}"
    );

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
        ["version", "status", "branches"]
    );
    assert_eq!(items[2].group, ["Git", "Branches"]);

    instance.deliver_runnable_choice("example.task-list.tools".into(), "version".into());
    instance.dispatch(&[]).unwrap();
    let started = instance.take_started_tasks();
    let [task] = &started[..] else {
        panic!("{started:?}\n{:?}", logs(&instance))
    };
    assert_eq!(task.request.program, "git");
    assert_eq!(task.request.args, ["--version"]);
}
