//! Typed commands that other extensions can call, and calls to other commands.
//!
//! What it shows (`loog:commands/registry`):
//! - A command declared `public` with `args` and `result` schemas in the manifest. Loog checks
//!   the arguments before this extension sees them and the result before the caller sees it,
//!   so the guest can trust both and says so by `unwrap`ping nothing it has not been given.
//! - `when`: a command that is callable only while a context key of this extension holds.
//! - Calling a command of this extension, of another extension, and an application command
//!   (`host.<id>`). Every call ends with a `completed` event, success or not.

wit_bindgen::generate!({
    path: "../../../wit/loog-extension",
    world: "extension-workspace",
    generate_all,
});

use exports::loog::extension::guest::Guest;
use loog::commands::registry::{self, Event};
use loog::context::keys::{self, Value};
use loog::extension::host;
use loog::extension::types::{HostError, Inbound, RoundStatus};
use std::cell::RefCell;

thread_local! {
    /// Whether the `guarded` command may be called now (the context key `ready`).
    static READY: RefCell<bool> = const { RefCell::new(false) };
}

struct Extension;

fn call(command: &str, args: &str) {
    match registry::execute(command, args) {
        Ok(call) => host::log(0, &format!("call {call}: {command} {args}")),
        Err(why) => host::log(1, &format!("{command} refused: {why}")),
    }
}

/// Answer a call to one of this extension's commands. The arguments already fit the schema.
fn answer(command: &str, args: &str) -> Result<String, String> {
    let arguments: serde_json::Value = serde_json::from_str(args).map_err(|e| e.to_string())?;
    match command {
        "example.command-hub.sum" => {
            let total: f64 = arguments["numbers"]
                .as_array()
                .map(|numbers| numbers.iter().filter_map(serde_json::Value::as_f64).sum())
                .unwrap_or(0.0);
            Ok(serde_json::json!({ "total": total }).to_string())
        }
        "example.command-hub.guarded" => Ok("null".to_owned()),
        other => Err(format!("{other} is not a command of this extension")),
    }
}

impl Guest for Extension {
    fn dispatch(batch: Vec<Inbound>) -> Result<RoundStatus, HostError> {
        for message in batch {
            let Inbound::RunCommand(context) = message else {
                continue;
            };
            match context.command.as_str() {
                // Try the three kinds of call, and one the manifest forbids.
                "example.command-hub.demo" => {
                    call("example.command-hub.sum", r#"{"numbers":[1,2,3.5]}"#);
                    call("example.command-hub.sum", r#"{"numbers":"many"}"#);
                    call("example.command-hub.guarded", "null");
                    call("host.workspace.toggle_output", "null");
                    call("host.workspace.revoke_workspace_trust", "null");
                }
                // Flip the context key the `guarded` command's `when` reads.
                "example.command-hub.ready" => {
                    let ready = READY.with(|ready| {
                        let mut ready = ready.borrow_mut();
                        *ready = !*ready;
                        *ready
                    });
                    keys::set("ready", &Value::Flag(ready)).ok();
                }
                other => host::log(1, &format!("unknown command {other}")),
            }
        }
        for event in registry::poll() {
            match event {
                Event::Invoked(invocation) => {
                    let outcome = answer(&invocation.command, &invocation.args);
                    registry::respond(invocation.call, outcome.as_deref().map_err(String::as_str));
                }
                Event::Completed(done) => match done.outcome {
                    Ok(result) => host::log(0, &format!("call {} returned {result}", done.call)),
                    Err(why) => host::log(1, &format!("call {} failed: {why}", done.call)),
                },
                Event::Cancelled(call) => host::log(0, &format!("call {call} was cancelled")),
            }
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
