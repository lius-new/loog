//! Things to run, offered in the command palette.
//!
//! What it shows (`loog:tasks/runnables`):
//! - Sets are declared in the manifest (`contributes.runnables`); this one is listed for every
//!   document. A set with a language selector is listed only while the active document is in
//!   that language.
//! - The extension publishes its items, replaces them when they change, and is told which one
//!   the person chose. Loog does not interpret `kind` and does not run anything itself.
//! - Running is the extension's own job, with the task interface; results are the extension's
//!   own UI. This one logs the output, which the Output panel shows under the extension.

wit_bindgen::generate!({
    path: "../../../wit/loog-extension",
    world: "extension-workspace",
    generate_all,
});

use exports::loog::extension::guest::Guest;
use loog::extension::host;
use loog::extension::types::{HostError, Inbound, RoundStatus, TaskRequest};
use loog::tasks::runnables::{self, Event, Runnable};

const SET: &str = "example.task-list.tools";

thread_local! {
    static OFFERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct Extension;

/// The items: a label, a second line, a group, and the extension's own word for what it is.
fn items() -> Vec<Runnable> {
    let item = |id: &str, label: &str, detail: &str, group: &[&str]| Runnable {
        id: id.into(),
        label: label.into(),
        detail: Some(detail.into()),
        group: group.iter().map(|name| (*name).to_owned()).collect(),
        kind: "tool".into(),
    };
    vec![
        item("version", "Show the Git version", "git --version", &["Git"]),
        item(
            "status",
            "Show changed files",
            "git status --short",
            &["Git"],
        ),
        item(
            "branches",
            "List branches",
            "git branch --list",
            &["Git", "Branches"],
        ),
    ]
}

/// What an item runs: the program and its arguments.
fn recipe(item: &str) -> Option<(&'static str, Vec<String>)> {
    let args = |parts: &[&str]| parts.iter().map(|part| (*part).to_owned()).collect();
    match item {
        "version" => Some(("git", args(&["--version"]))),
        "status" => Some(("git", args(&["status", "--short"]))),
        "branches" => Some(("git", args(&["branch", "--list"]))),
        _ => None,
    }
}

fn publish() {
    match runnables::publish(SET, &items()) {
        Ok(()) => host::log(0, "offered the items"),
        Err(why) => host::log(1, &format!("items refused: {why}")),
    }
}

fn run(item: &str) {
    let Some((program, args)) = recipe(item) else {
        host::log(1, &format!("no such item {item}"));
        return;
    };
    let Some(root) = host::list_roots().first().map(|root| root.id) else {
        host::log(1, "open a folder first");
        return;
    };
    let request = TaskRequest {
        call: 0,
        root,
        program: program.to_owned(),
        args,
        cwd: None,
        env: Vec::new(),
        timeout_ms: Some(20_000),
    };
    match host::task_start(&request) {
        Ok(task) => host::log(0, &format!("started task {task}: {item}")),
        Err(error) => host::log(1, &format!("cannot start {item}: {}", error.message)),
    }
}

impl Guest for Extension {
    fn dispatch(batch: Vec<Inbound>) -> Result<RoundStatus, HostError> {
        // Publish on the first round, whatever started it; a command can publish again.
        if !OFFERED.replace(true) {
            publish();
        }
        for message in batch {
            match message {
                // The first command, or any later one, publishes the items.
                Inbound::RunCommand(context) if context.command == "example.task-list.refresh" => {
                    publish()
                }
                Inbound::TaskOutput(output) => host::log(0, &output.text),
                Inbound::TaskExited(exit) => {
                    host::log(0, &format!("task {} ended with {:?}", exit.task, exit.code))
                }
                _ => {}
            }
        }
        for event in runnables::poll() {
            let Event::Run(chosen) = event;
            if chosen.set == SET {
                run(&chosen.id);
            }
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
