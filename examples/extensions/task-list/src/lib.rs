//! Things to run, offered in the command palette, with their output in a panel.
//!
//! What it shows:
//! - `loog:tasks/runnables`: sets are declared in the manifest (`contributes.runnables`); this
//!   one is listed for every document. The extension publishes its items and is told which one
//!   the person chose. Loog does not interpret `kind` and does not run anything itself.
//! - The task interface: running is the extension's own job. Output arrives as messages, a
//!   running task can be cancelled, and `task-exited` is delivered exactly once.
//! - `loog:ui`: results are the extension's own UI, here a windowed list of the output lines.
//! - `loog:notify/notifications`: a finished task raises a notification with an action.

wit_bindgen::generate!({
    path: "../../../wit/loog-extension",
    world: "extension-workspace",
    generate_all,
});

use exports::loog::extension::guest::Guest;
use loog::extension::host;
use loog::extension::types::{
    HostError, Inbound, RoundStatus, TaskExit, TaskRequest, UiDescription, UiEventPayload, UiKind,
    UiParent,
};
use loog::notify::notifications::{self, Action, Event as NotifyEvent, Notification, Severity};
use loog::tasks::runnables::{self, Event, Runnable};
use loog::ui::rows::{self, Event as RowsEvent};
use loog::ui::style::{self, Color, ColorRole, Colors, Layout, Style, TextStyle, Weight};
use loog::ui::tree::{self, Placement, Relation, Target};
use std::cell::RefCell;
use std::collections::BTreeMap;

const SET: &str = "example.task-list.tools";
const WIDTH: f32 = 560.0;
const ROW_HEIGHT: f32 = 18.0;
/// The most output lines kept; older ones are dropped.
const MAX_LINES: usize = 2000;

/// An item: a label, a second line, a group and the program it runs.
struct Item {
    id: &'static str,
    label: &'static str,
    group: &'static [&'static str],
    args: &'static [&'static str],
}

const ITEMS: [Item; 5] = [
    Item {
        id: "version",
        label: "Show the Git version",
        group: &["Git"],
        args: &["--version"],
    },
    Item {
        id: "status",
        label: "Show changed files",
        group: &["Git"],
        args: &["status", "--short", "--branch"],
    },
    Item {
        id: "log",
        label: "Show recent commits",
        group: &["Git", "History"],
        args: &["log", "--oneline", "-n", "40"],
    },
    Item {
        id: "diff",
        label: "Summarize the changes",
        group: &["Git", "History"],
        args: &["diff", "--stat", "HEAD"],
    },
    Item {
        id: "branches",
        label: "List branches",
        group: &["Git", "Branches"],
        args: &["branch", "--list", "-vv"],
    },
];

#[derive(Default)]
struct View {
    offered: bool,
    /// The item last chosen, for `Run again`.
    last: Option<&'static str>,
    /// The task that is running.
    task: Option<u64>,
    status: String,
    output: Vec<String>,
    root: Option<u64>,
    status_node: Option<u64>,
    list: Option<u64>,
    again: Option<u64>,
    cancel: Option<u64>,
    close: Option<u64>,
    row_nodes: BTreeMap<u32, u64>,
    visible: (u32, u32),
}

thread_local! {
    static VIEW: RefCell<View> = RefCell::new(View::default());
}

struct Extension;

fn publish() {
    let items: Vec<Runnable> = ITEMS
        .iter()
        .map(|item| Runnable {
            id: item.id.into(),
            label: item.label.into(),
            detail: Some(format!("git {}", item.args.join(" "))),
            group: item.group.iter().map(|name| (*name).to_owned()).collect(),
            kind: "tool".into(),
        })
        .collect();
    match runnables::publish(SET, &items) {
        Ok(()) => host::log(0, "offered the items"),
        Err(why) => host::log(1, &format!("items refused: {why}")),
    }
}

fn describe(id: &str, kind: UiKind, text: &str, width: f32, height: f32) -> UiDescription {
    UiDescription {
        id: id.into(),
        kind,
        text: (!text.is_empty()).then(|| text.into()),
        icon: None,
        foreground: None,
        background: None,
        width: Some(width),
        height: Some(height),
        padding: 0.0,
        gap: 0.0,
        visible: true,
        label: (!text.is_empty()).then(|| text.into()),
    }
}

fn create(parent: UiParent, description: UiDescription) -> u64 {
    host::ui_create(&parent, &description).expect("the host accepts the node")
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

fn button(parent: u64, id: &str, label: &str, width: f32) -> u64 {
    let node = create(
        UiParent::Node(parent),
        describe(id, UiKind::Button, label, width, 24.0),
    );
    paint(node, None, None, Some(ColorRole::Surface));
    node
}

/// Show the output panel, creating it if it is closed.
fn open() {
    if VIEW.with(|v| v.borrow().root.is_some()) {
        return;
    }
    let mut description = describe("task-list", UiKind::Column, "", WIDTH + 24.0, 384.0);
    description.padding = 12.0;
    description.gap = 8.0;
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
    let status = create(
        UiParent::Node(root),
        describe("status", UiKind::Text, " ", WIDTH, 20.0),
    );
    paint(status, Some(Weight::Bold), Some(ColorRole::Accent), None);
    let list = create(
        UiParent::Node(root),
        describe("output", UiKind::Column, "", WIDTH, 288.0),
    );
    let bar = create(
        UiParent::Node(root),
        describe("bar", UiKind::Row, "", WIDTH, 24.0),
    );
    let mut spacing = describe("bar", UiKind::Row, "", WIDTH, 24.0);
    spacing.gap = 8.0;
    host::ui_update(bar, &spacing).ok();
    let again = button(bar, "again", "Run again", 96.0);
    let cancel = button(bar, "cancel", "Cancel", 80.0);
    let close = button(bar, "close", "Close", 80.0);
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.root = Some(root);
        v.status_node = Some(status);
        v.list = Some(list);
        v.again = Some(again);
        v.cancel = Some(cancel);
        v.close = Some(close);
    });
    show_status();
    show_output();
}

fn close() {
    let root = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.row_nodes.clear();
        v.status_node = None;
        v.list = None;
        v.again = None;
        v.cancel = None;
        v.close = None;
        v.root.take()
    });
    if let Some(root) = root {
        host::ui_remove(root).ok();
    }
}

fn show_status() {
    let (node, text) = VIEW.with(|v| {
        let v = v.borrow();
        (v.status_node, v.status.clone())
    });
    if let Some(node) = node {
        let text = if text.is_empty() {
            "Choose an item in the command palette"
        } else {
            &text
        };
        host::ui_update(node, &describe("status", UiKind::Text, text, WIDTH, 20.0)).ok();
    }
}

fn set_status(text: String) {
    host::log(0, &text);
    VIEW.with(|v| v.borrow_mut().status = text);
    show_status();
}

/// Tell the list how many lines there are and make the visible ones again.
fn show_output() {
    let Some((list, count)) = VIEW.with(|v| {
        let v = v.borrow();
        v.list.map(|list| (list, v.output.len() as u32))
    }) else {
        return;
    };
    rows::configure(
        list,
        Some(rows::Spec {
            count,
            row_height: ROW_HEIGHT,
            selected: None,
        }),
    )
    .ok();
    let old: Vec<u64> = VIEW.with(|v| {
        std::mem::take(&mut v.borrow_mut().row_nodes)
            .into_values()
            .collect()
    });
    for node in old {
        host::ui_remove(node).ok();
    }
    let (first, last) = VIEW.with(|v| v.borrow().visible);
    show_rows(first, last);
}

fn show_rows(first: u32, last: u32) {
    let Some(list) = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.visible = (first, last);
        v.list
    }) else {
        return;
    };
    let last = last.min(VIEW.with(|v| v.borrow().output.len() as u32));
    let stale: Vec<(u32, u64)> = VIEW.with(|v| {
        v.borrow()
            .row_nodes
            .iter()
            .filter(|(index, _)| **index < first || **index >= last)
            .map(|(index, node)| (*index, *node))
            .collect()
    });
    for (index, node) in stale {
        host::ui_remove(node).ok();
        VIEW.with(|v| v.borrow_mut().row_nodes.remove(&index));
    }
    for index in first..last {
        if VIEW.with(|v| v.borrow().row_nodes.contains_key(&index)) {
            continue;
        }
        let line = VIEW.with(|v| v.borrow().output[index as usize].clone());
        let node = create(
            UiParent::Node(list),
            describe(
                &format!("line-{index}"),
                UiKind::Text,
                &line,
                WIDTH,
                ROW_HEIGHT,
            ),
        );
        rows::row(node, Some(index)).ok();
        VIEW.with(|v| v.borrow_mut().row_nodes.insert(index, node));
    }
}

fn append(text: &str) {
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.output.extend(text.lines().map(str::to_owned));
        let extra = v.output.len().saturating_sub(MAX_LINES);
        v.output.drain(..extra);
    });
    show_output();
}

fn run(id: &str) {
    let Some(item) = ITEMS.iter().find(|item| item.id == id) else {
        host::log(1, &format!("no such item {id}"));
        return;
    };
    open();
    if VIEW.with(|v| v.borrow().task.is_some()) {
        set_status("A task is already running: cancel it first".into());
        return;
    }
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.last = Some(item.id);
        v.output.clear();
    });
    show_output();
    let Some(root) = host::list_roots().first().map(|root| root.id) else {
        set_status("Open a folder first".into());
        return;
    };
    let request = TaskRequest {
        call: 0,
        root,
        program: "git".into(),
        args: item.args.iter().map(|arg| (*arg).to_owned()).collect(),
        cwd: None,
        env: Vec::new(),
        timeout_ms: Some(20_000),
    };
    match host::task_start(&request) {
        Ok(task) => {
            VIEW.with(|v| v.borrow_mut().task = Some(task));
            set_status(format!("Running: git {}", item.args.join(" ")));
        }
        Err(error) => set_status(format!("Cannot start: {}", error.message)),
    }
}

fn exited(exit: TaskExit) {
    let id = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.task = None;
        v.last.unwrap_or_default()
    });
    let (severity, outcome) = if let Some(error) = &exit.error {
        (Severity::Error, format!("could not run: {}", error.message))
    } else if exit.cancelled {
        (Severity::Warning, "was cancelled".into())
    } else if exit.code == Some(0) {
        (Severity::Success, "finished".into())
    } else {
        (Severity::Error, format!("failed with {:?}", exit.code))
    };
    set_status(format!("git {id} {outcome}"));
    let notification = Notification {
        severity,
        title: format!("git {id} {outcome}"),
        summary: None,
        details: None,
        actions: vec![Action {
            id: "show".into(),
            label: "Show output".into(),
        }],
        progress: None,
    };
    if let Err(why) = notifications::raise("task", &notification) {
        host::log(1, &format!("no notification: {why}"));
    }
}

fn click(node: u64) {
    let (again, cancel, close_button, last, task) = VIEW.with(|v| {
        let v = v.borrow();
        (v.again, v.cancel, v.close, v.last, v.task)
    });
    if Some(node) == again {
        match last {
            Some(id) => run(id),
            None => set_status("Nothing has run yet".into()),
        }
    } else if Some(node) == cancel {
        match task {
            Some(task) => host::task_cancel(task),
            None => set_status("Nothing is running".into()),
        }
    } else if Some(node) == close_button {
        close();
    }
}

impl Guest for Extension {
    fn dispatch(batch: Vec<Inbound>) -> Result<RoundStatus, HostError> {
        // Publish on the first round, whatever started it; a command can publish again.
        if !VIEW.with(|v| std::mem::replace(&mut v.borrow_mut().offered, true)) {
            publish();
        }
        for message in batch {
            match message {
                Inbound::RunCommand(context) => match context.command.as_str() {
                    "example.task-list.refresh" => publish(),
                    "example.task-list.open" => open(),
                    other => host::log(1, &format!("unknown command {other}")),
                },
                Inbound::UiEvent(event) if matches!(event.payload, UiEventPayload::Click) => {
                    click(event.node)
                }
                Inbound::TaskOutput(output) => append(&output.text),
                Inbound::TaskExited(exit) => exited(exit),
                _ => {}
            }
        }
        for event in runnables::poll() {
            let Event::Run(chosen) = event;
            if chosen.set == SET {
                run(&chosen.id);
            }
        }
        for event in rows::poll() {
            if let RowsEvent::Range(range) = event {
                show_rows(range.first, range.last);
            }
        }
        for event in notifications::poll() {
            if let NotifyEvent::ActionRun(action) = event
                && action.action == "show"
            {
                open();
            }
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
