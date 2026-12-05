//! Opt-in acceptance through the production native consumers and a real component.
use super::*;
use crate::app::test_support::SavingUi;
use crate::features::extensions::ui::{Node, Origin, Payload};
use loog_workspace_api::{Answer, FileInfo, Operation, ProviderPath, ScopeId};
use std::time::{Duration, Instant};
#[path = "resource_fixture_acceptance.rs"]
mod independent_provider;
mod language_flow;
#[path = "resource_multi_acceptance.rs"]
mod multiple_environments;
#[path = "resource_node_acceptance.rs"]
mod node_language;
mod real_provider;
#[path = "resource_image_acceptance.rs"]
mod resource_image;
#[path = "resource_markdown_acceptance.rs"]
mod resource_markdown;
#[path = "resource_options_acceptance.rs"]
mod resource_options;
#[path = "resource_process_acceptance.rs"]
mod resource_process;
#[path = "resource_project_acceptance.rs"]
mod resource_project;
#[path = "resource_search_acceptance.rs"]
mod resource_search;
use self::language_flow::*;
mod terminal_flow;
use self::terminal_flow::*;

// Keep independent phases in independent stack frames. Debug builds retain
// many large AppState snapshot temporaries in this end-to-end fixture.
#[inline(never)]
fn phase(work: impl FnOnce()) {
    work();
}

#[track_caller]
fn wait(ui: &SavingUi, mut ready: impl FnMut(&AppState) -> bool) {
    wait_for(ui, Duration::from_secs(45), &mut ready);
}
#[track_caller]
fn wait_for(ui: &SavingUi, timeout: Duration, mut ready: impl FnMut(&AppState) -> bool) {
    let deadline = Instant::now() + timeout;
    loop {
        ui.tasks.run_all();
        if ready(&ui.state.get()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "native resource acceptance timed out: {} status: {:?} watches: {:?}",
            ui.runtime
                .extensions()
                .map(|host| host.report())
                .unwrap_or_default(),
            status(&ui.state.get().extension_widgets.roots()),
            ui.state
                .get()
                .explorer
                .resources
                .roots
                .iter()
                .map(|root| (
                    root.descriptor.scope,
                    root.watch.handle,
                    root.watch.error.clone()
                ))
                .collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn status(nodes: &[Arc<Node>]) -> Option<String> {
    nodes.iter().find_map(|node| {
        if node.origin.id.as_ref() == "status" {
            node.properties.text.clone()
        } else {
            status(&node.children)
        }
    })
}
fn origin(nodes: &[Arc<Node>], id: &str) -> Option<Origin> {
    nodes.iter().find_map(|node| {
        if node.origin.id.as_ref() == id {
            Some(node.origin.clone())
        } else {
            origin(&node.children, id)
        }
    })
}
fn event(ui: &SavingUi, host: &ExtensionHost, id: &str, payload: Payload) {
    let app = ui.state.get();
    let source = origin(&app.extension_widgets.roots(), id).expect("plugin UI control");
    host.ui_event(&app, source, payload);
}
#[track_caller]
fn request(ui: &SavingUi, host: &ExtensionHost, scope: ScopeId, operation: Operation) -> Answer {
    let result = Arc::new(Mutex::new(None));
    let received = result.clone();
    host.request_resource(
        scope,
        operation,
        Box::new(move |_, value| *received.lock().unwrap() = Some(value)),
    )
    .unwrap();
    wait(ui, |_| result.lock().unwrap().is_some());

    result.lock().unwrap().take().unwrap().unwrap()
}
fn read(ui: &SavingUi, host: &ExtensionHost, scope: ScopeId, path: &ProviderPath) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let Answer::Bytes {
            bytes: chunk, eof, ..
        } = request(
            ui,
            host,
            scope,
            Operation::Read {
                path: path.clone(),
                offset: bytes.len() as u64,
                limit: 128 * 1024,
            },
        )
        else {
            panic!("read")
        };
        bytes.extend(chunk);
        if eof {
            return bytes;
        }
    }
}

fn edit_resource(
    ui: &SavingUi,
    target: crate::features::resource_tree::Target,
    kind: crate::features::resource_tree::EditKind,
    text: &str,
) {
    let scope = target.scope;
    ui.state.update(|app| {
        app.explorer.resources.edit = Some(crate::features::resource_tree::Edit { target, kind });
        app.explorer.ui.create_input.set_text(text);
    });
    crate::app::resource_edit::submit(&ui.state);
    wait(ui, |app| {
        app.explorer.resources.edit.is_none() && !app.explorer.resources.busy.contains(&scope)
    });
}

fn child_path(
    ui: &SavingUi,
    host: &ExtensionHost,
    scope: ScopeId,
    parent: ProviderPath,
    name: &str,
) -> ProviderPath {
    match request(
        ui,
        host,
        scope,
        Operation::ChildPath {
            parent,
            name: name.into(),
        },
    ) {
        Answer::Path { path } => path,
        _ => panic!("child path"),
    }
}
