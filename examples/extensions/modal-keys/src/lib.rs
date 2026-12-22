//! A small modal editing mode: an extension that owns input.
//!
//! What it shows, in order:
//! 1. `input.mode` (a context key) announces the mode, so Loog adds the `input_mode` scope to
//!    the focus path and the key layer in `keymaps/modal.json` applies only while it is set.
//! 2. Most of normal mode is data: motions, undo and delete-line are application actions bound
//!    by the layer. `extension.key` rules send the rest here (`loog:input/hooks`).
//! 3. `loog:editor/selection` says where the caret is. Before editing, the extension leases
//!    the selection it acted on and passes the lease as the edit's `selection-precondition`,
//!    so an answer that arrives after the caret moved is refused as stale.
//! 4. A node placed at `statusbar.right` shows the mode, styled by a theme color role.

wit_bindgen::generate!({
    path: "../../../wit/loog-extension",
    world: "extension-workspace",
    generate_all,
});

use exports::loog::extension::guest::Guest;
use loog::context::keys::{self, Value};
use loog::editor::selection::{self, Event, State};
use loog::extension::host;
use loog::extension::types::{
    ApplyEditRequest, ByteRange, DocumentEdits, HostError, Inbound, RoundStatus, TextEdit,
    UiDescription, UiKind, UiParent,
};
use loog::ui::style::{self, Color, ColorRole, Colors, Layout, Style, TextStyle, Weight};
use loog::ui::tree::{self, Placement, Relation, Target};
use std::cell::RefCell;

/// The longest line this example reads to find where it ends.
const LINE_LIMIT: u64 = 4096;

#[derive(Default)]
struct Mode {
    /// The mode name, or none while the extension is off.
    name: Option<&'static str>,
    /// The last selection Loog reported.
    state: Option<State>,
    /// The mode label in the status bar.
    label: Option<u64>,
    /// Per-activation edit sequence, the de-duplication key of `apply-edit`.
    sequence: u64,
}

thread_local! {
    static MODE: RefCell<Mode> = RefCell::new(Mode::default());
}

struct Extension;

fn label_description(name: &str) -> UiDescription {
    let text = format!("-- {} --", name.to_uppercase());
    UiDescription {
        id: "mode".into(),
        kind: UiKind::Text,
        text: Some(text.clone()),
        icon: None,
        foreground: None,
        background: None,
        width: Some(104.0),
        height: Some(20.0),
        padding: 0.0,
        gap: 0.0,
        visible: true,
        label: Some(text),
    }
}

/// Create, update or remove the status bar label to match the mode.
fn show_mode(name: Option<&str>) {
    let label = MODE.with(|mode| mode.borrow().label);
    match (name, label) {
        (Some(name), Some(node)) => {
            host::ui_update(node, &label_description(name)).ok();
        }
        (Some(name), None) => {
            let Ok(node) = host::ui_create(
                &UiParent::Mount("ui.detached".into()),
                &label_description(name),
            ) else {
                return;
            };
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
                        weight: Some(Weight::Bold),
                        wrap: None,
                    },
                    colors: Colors {
                        foreground: Some(Color::Role(ColorRole::Accent)),
                        background: None,
                    },
                }),
            )
            .ok();
            tree::place(
                node,
                &Placement {
                    target: Target::PublicId("statusbar.right".into()),
                    relation: Relation::Before,
                    order: 0,
                },
            )
            .ok();
            MODE.with(|mode| mode.borrow_mut().label = Some(node));
        }
        (None, Some(node)) => {
            host::ui_remove(node).ok();
            MODE.with(|mode| mode.borrow_mut().label = None);
        }
        (None, None) => {}
    }
}

fn set_mode(name: Option<&'static str>) {
    MODE.with(|mode| mode.borrow_mut().name = name);
    match name {
        Some(name) => keys::set("input.mode", &Value::Text(name.into())),
        None => keys::clear("input.mode"),
    }
    .unwrap_or_else(|error| host::log(2, &format!("cannot set the mode: {error}")));
    show_mode(name);
}

/// Read `[start, end)`, shortening the end to the previous character boundary.
fn read(snapshot: u64, start: u64, end: u64) -> Option<String> {
    (0..4)
        .filter_map(|back| end.checked_sub(back).filter(|end| *end >= start))
        .find_map(|end| host::read_range(snapshot, ByteRange { start, end }).ok())
}

/// The text of the character that starts at `at`, and its length in bytes.
fn char_at(snapshot: u64, at: u64, length: u64) -> Option<(char, u64)> {
    let text = read(snapshot, at, (at + 4).min(length))?;
    let first = text.chars().next()?;
    Some((first, first.len_utf8() as u64))
}

/// What a hook does to the text: the range to replace and the replacement.
fn change(
    hook: &str,
    snapshot: u64,
    length: u64,
    start: u64,
    end: u64,
) -> Option<(ByteRange, String)> {
    let line = || read(snapshot, start, (start + LINE_LIMIT).min(length));
    match hook {
        "example.modal-keys.delete" => {
            let end = if start < end {
                end
            } else {
                start + char_at(snapshot, start, length)?.1
            };
            Some((ByteRange { start, end }, String::new()))
        }
        "example.modal-keys.delete-to-end" => {
            let rest = line()?;
            let bytes = rest.find(['\r', '\n']).unwrap_or(rest.len()) as u64;
            (bytes > 0).then(|| {
                (
                    ByteRange {
                        start,
                        end: start + bytes,
                    },
                    String::new(),
                )
            })
        }
        "example.modal-keys.join" => {
            let rest = line()?;
            let at = rest.find('\n')?;
            let from = if rest[..at].ends_with('\r') {
                at - 1
            } else {
                at
            };
            let indent =
                rest[at + 1..].len() - rest[at + 1..].trim_start_matches([' ', '\t']).len();
            Some((
                ByteRange {
                    start: start + from as u64,
                    end: start + (at + 1 + indent) as u64,
                },
                " ".into(),
            ))
        }
        "example.modal-keys.toggle-case" => {
            let (c, bytes) = char_at(snapshot, start, length)?;
            let flipped: String = if c.is_lowercase() {
                c.to_uppercase().collect()
            } else {
                c.to_lowercase().collect()
            };
            (flipped != c.to_string()).then(|| {
                (
                    ByteRange {
                        start,
                        end: start + bytes,
                    },
                    flipped,
                )
            })
        }
        _ => None,
    }
}

/// Make the edit `hook` means, from the selection the person is looking at.
fn edit(hook: &str, state: &State) {
    let Some(caret) = state.selections.first() else {
        return;
    };
    // Lease first: the selection this edit is computed from.
    let Some(lease) = selection::acquire() else {
        return;
    };
    let result = host::capture_document(state.document).and_then(|captured| {
        let outcome = match change(
            hook,
            captured.snapshot,
            captured.length,
            caret.range.start,
            caret.range.end,
        ) {
            Some((range, text)) => {
                let sequence = MODE.with(|mode| {
                    let mut mode = mode.borrow_mut();
                    mode.sequence += 1;
                    mode.sequence
                });
                host::apply_edit(&ApplyEditRequest {
                    title: "Modal edit".into(),
                    call: 0,
                    sequence,
                    selection_precondition: Some(lease),
                    documents: vec![DocumentEdits {
                        snapshot: captured.snapshot,
                        edits: vec![TextEdit { range, text }],
                    }],
                })
                .map(|_| ())
            }
            None => Ok(()),
        };
        host::release_snapshot(captured.snapshot);
        outcome
    });
    selection::release(lease);
    if let Err(error) = result {
        // A refused edit is normal here: the caret moved, so the lease is stale.
        host::log(1, &format!("edit not applied: {}", error.message));
    }
}

fn key(hook: &str) {
    match hook {
        "example.modal-keys.insert" => set_mode(Some("insert")),
        "example.modal-keys.normal" => set_mode(Some("normal")),
        "example.modal-keys.ignore" => {}
        other => {
            if let Some(state) = MODE.with(|mode| mode.borrow().state.clone()) {
                edit(other, &state);
            }
        }
    }
}

impl Guest for Extension {
    fn dispatch(batch: Vec<Inbound>) -> Result<RoundStatus, HostError> {
        for message in batch {
            if let Inbound::RunCommand(context) = message {
                match context.command.as_str() {
                    // One command turns the mode on and off.
                    "example.modal-keys.toggle" => {
                        let on = MODE.with(|mode| mode.borrow().name.is_some());
                        set_mode(if on { None } else { Some("normal") });
                    }
                    other => host::log(1, &format!("unknown command {other}")),
                }
            }
        }
        for event in selection::poll() {
            if let Event::Changed(state) = event {
                MODE.with(|mode| mode.borrow_mut().state = Some(state));
            }
        }
        for event in loog::input::hooks::poll() {
            key(&event.hook);
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
