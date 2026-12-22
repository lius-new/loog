//! Typed commands that other extensions can call, and calls to other commands.
//!
//! What it shows (`loog:commands/registry`):
//! - A command declared `public` with `args` and `result` schemas in the manifest. Loog checks
//!   the arguments before this extension sees them and the result before the caller sees it,
//!   so the guest can trust both and says so by `unwrap`ping nothing it has not been given.
//! - `when`: a command that is callable only while a context key of this extension holds.
//! - A panel whose buttons make each kind of call and list how it ended.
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
use loog::extension::types::{
    HostError, Inbound, RoundStatus, UiDescription, UiEventPayload, UiKind, UiParent,
};
use loog::ui::style::{self, Color, ColorRole, Colors, Layout, Style, TextStyle, Weight};
use loog::ui::tree::{self, Placement, Relation, Target};
use std::cell::RefCell;
use std::collections::BTreeMap;

const WIDTH: f32 = 420.0;
/// How many results the panel keeps in view.
const LINES: usize = 8;

/// The calls the panel's buttons and the demo command make: a label, a command and arguments.
const CALLS: [(&str, &str, &str); 5] = [
    (
        "Sum 1, 2, 3.5",
        "example.command-hub.sum",
        r#"{"numbers":[1,2,3.5]}"#,
    ),
    (
        "Sum bad arguments",
        "example.command-hub.sum",
        r#"{"numbers":"many"}"#,
    ),
    ("Guarded command", "example.command-hub.guarded", "null"),
    ("Toggle Output", "host.workspace.toggle_output", "null"),
    (
        "Not a public command",
        "host.workspace.revoke_workspace_trust",
        "null",
    ),
];

#[derive(Default)]
struct Panel {
    root: Option<u64>,
    close: Option<u64>,
    ready: Option<u64>,
    /// The button of each entry of `CALLS`.
    buttons: Vec<u64>,
    lines: Vec<u64>,
    /// The newest results, oldest first.
    history: Vec<String>,
    /// What each call in flight asked for.
    pending: BTreeMap<u64, String>,
}

thread_local! {
    static PANEL: RefCell<Panel> = RefCell::new(Panel::default());
    /// Whether the `guarded` command may be called now (the context key `ready`).
    static READY: RefCell<bool> = const { RefCell::new(false) };
}

struct Extension;

fn describe(id: &str, kind: UiKind, text: &str, width: f32, height: f32) -> UiDescription {
    UiDescription {
        id: id.into(),
        kind,
        text: Some(text.into()),
        icon: None,
        foreground: None,
        background: None,
        width: Some(width),
        height: Some(height),
        padding: 0.0,
        gap: 0.0,
        visible: true,
        label: Some(text.into()),
    }
}

fn paint(
    node: u64,
    weight: Option<Weight>,
    foreground: Option<ColorRole>,
    background: Option<ColorRole>,
) {
    style::set(
        node,
        Some(Style {
            layout: Layout {
                grow: None,
                shrink: None,
                align_self: None,
                align_items: None,
                justify: None,
                wrap: None,
            },
            text: TextStyle {
                family: None,
                size: None,
                weight,
                wrap: None,
            },
            colors: Colors {
                foreground: foreground.map(Color::Role),
                background: background.map(Color::Role),
            },
        }),
    )
    .ok();
}

fn create(parent: UiParent, description: UiDescription) -> u64 {
    host::ui_create(&parent, &description).expect("the host accepts the node")
}

fn button(parent: u64, id: &str, label: &str, width: f32) -> u64 {
    let node = create(
        UiParent::Node(parent),
        describe(id, UiKind::Button, label, width, 24.0),
    );
    paint(node, None, None, Some(ColorRole::Surface));
    node
}

fn open() {
    if PANEL.with(|p| p.borrow().root.is_some()) {
        return;
    }
    let height = 66.0 + (CALLS.len() as f32 + 1.0) * 30.0 + LINES as f32 * 22.0;
    let mut description = describe("command-hub", UiKind::Column, "", WIDTH + 24.0, height);
    description.text = None;
    description.label = None;
    description.padding = 12.0;
    description.gap = 6.0;
    let root = create(UiParent::Mount("ui.detached".into()), description);
    paint(root, None, None, Some(ColorRole::Panel));
    tree::place(
        root,
        &Placement {
            target: Target::PublicId("window.overlays".into()),
            relation: Relation::Append,
            order: 0,
        },
    )
    .ok();
    let title = create(
        UiParent::Node(root),
        describe("title", UiKind::Text, "Command Hub", WIDTH, 22.0),
    );
    paint(title, Some(Weight::Bold), Some(ColorRole::Accent), None);
    let buttons = CALLS
        .iter()
        .enumerate()
        .map(|(n, (label, ..))| button(root, &format!("call-{n}"), label, WIDTH))
        .collect();
    let ready = button(root, "ready", &ready_label(), WIDTH);
    let lines = (0..LINES)
        .map(|n| {
            let line = create(
                UiParent::Node(root),
                describe(&format!("line-{n}"), UiKind::Text, "", WIDTH, 16.0),
            );
            paint(line, None, Some(ColorRole::MutedForeground), None);
            line
        })
        .collect();
    let close = button(root, "close", "Close", 80.0);
    PANEL.with(|p| {
        let mut p = p.borrow_mut();
        p.root = Some(root);
        p.buttons = buttons;
        p.ready = Some(ready);
        p.lines = lines;
        p.close = Some(close);
    });
    show_history();
}

fn close() {
    let root = PANEL.with(|p| {
        let mut p = p.borrow_mut();
        p.buttons.clear();
        p.lines.clear();
        p.ready = None;
        p.close = None;
        p.root.take()
    });
    if let Some(root) = root {
        host::ui_remove(root).ok();
    }
}

fn show_history() {
    let (lines, history) = PANEL.with(|p| {
        let p = p.borrow();
        (p.lines.clone(), p.history.clone())
    });
    for (n, node) in lines.into_iter().enumerate() {
        let text = history.get(n).map_or("", String::as_str);
        host::ui_update(
            node,
            &describe(&format!("line-{n}"), UiKind::Text, text, WIDTH, 16.0),
        )
        .ok();
    }
}

fn record(level: u8, line: String) {
    host::log(level, &line);
    PANEL.with(|p| {
        let mut p = p.borrow_mut();
        p.history.push(line);
        let extra = p.history.len().saturating_sub(LINES);
        p.history.drain(..extra);
    });
    show_history();
}

fn ready_label() -> String {
    let ready = READY.with(|ready| *ready.borrow());
    format!(
        "Ready: {} (click to toggle)",
        if ready { "yes" } else { "no" }
    )
}

fn toggle_ready() {
    let ready = READY.with(|ready| {
        let mut ready = ready.borrow_mut();
        *ready = !*ready;
        *ready
    });
    keys::set("ready", &Value::Flag(ready)).ok();
    if let Some(node) = PANEL.with(|p| p.borrow().ready) {
        host::ui_update(
            node,
            &describe("ready", UiKind::Button, &ready_label(), WIDTH, 24.0),
        )
        .ok();
    }
}

fn call(command: &str, args: &str) {
    match registry::execute(command, args) {
        Ok(call) => {
            host::log(0, &format!("call {call}: {command} {args}"));
            PANEL.with(|p| {
                p.borrow_mut().pending.insert(call, command.to_owned());
            });
        }
        Err(why) => record(1, format!("{command} refused: {why}")),
    }
}

/// The command a finished call asked for.
fn finished(call: u64) -> String {
    PANEL
        .with(|p| p.borrow_mut().pending.remove(&call))
        .unwrap_or_default()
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
            match message {
                Inbound::RunCommand(context) => match context.command.as_str() {
                    "example.command-hub.panel" => open(),
                    // Every call of the panel at once.
                    "example.command-hub.demo" => {
                        for (_, command, args) in CALLS {
                            call(command, args);
                        }
                    }
                    // Flip the context key the `guarded` command's `when` reads.
                    "example.command-hub.ready" => toggle_ready(),
                    other => host::log(1, &format!("unknown command {other}")),
                },
                Inbound::UiEvent(event) if matches!(event.payload, UiEventPayload::Click) => {
                    let (close_button, ready, index) = PANEL.with(|p| {
                        let p = p.borrow();
                        let index = p.buttons.iter().position(|b| *b == event.node);
                        (p.close, p.ready, index)
                    });
                    if Some(event.node) == close_button {
                        close();
                    } else if Some(event.node) == ready {
                        toggle_ready();
                    } else if let Some(index) = index {
                        let (_, command, args) = CALLS[index];
                        call(command, args);
                    }
                }
                _ => {}
            }
        }
        for event in registry::poll() {
            match event {
                Event::Invoked(invocation) => {
                    let outcome = answer(&invocation.command, &invocation.args);
                    registry::respond(invocation.call, outcome.as_deref().map_err(String::as_str));
                }
                Event::Completed(done) => match done.outcome {
                    Ok(result) => record(0, format!("{} returned {result}", finished(done.call))),
                    Err(why) => record(1, format!("{} failed: {why}", finished(done.call))),
                },
                Event::Cancelled(call) => record(0, format!("{} was cancelled", finished(call))),
            }
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
