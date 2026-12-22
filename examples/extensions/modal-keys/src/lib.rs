//! A tiny modal editing mode: the smallest extension that owns input.
//!
//! What it shows, in order:
//! 1. `input.mode` (a context key) announces the mode, so Loog adds the `input_mode` scope to
//!    the focus path and the key layer in `keymaps/modal.json` applies only while it is set.
//! 2. `extension.key` rules send the typed keys here (`loog:input/hooks`). Loog consumed the
//!    key and does not wait for an answer.
//! 3. `loog:editor/selection` says where the caret is. Before editing, the extension leases
//!    the selection it acted on and passes the lease as the edit's `selection-precondition`,
//!    so an answer that arrives after the caret moved is refused as stale and never lands in
//!    the wrong place.
//!
//! Only the keys the layer binds are consumed; a real modal mode binds every printable key.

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
};
use std::cell::RefCell;

#[derive(Default)]
struct Mode {
    /// The mode name, or none while the extension is off.
    name: Option<&'static str>,
    /// The last selection Loog reported.
    state: Option<State>,
    /// Per-activation edit sequence, the de-duplication key of `apply-edit`.
    sequence: u64,
}

thread_local! {
    static MODE: RefCell<Mode> = RefCell::new(Mode::default());
}

struct Extension;

fn set_mode(name: Option<&'static str>) {
    MODE.with(|mode| mode.borrow_mut().name = name);
    match name {
        Some(name) => keys::set("input.mode", &Value::Text(name.into())),
        None => keys::clear("input.mode"),
    }
    .unwrap_or_else(|error| host::log(2, &format!("cannot set the mode: {error}")));
}

/// The text of the character that starts at `at`, if there is one: read one to four bytes,
/// whichever is the first whole character.
fn char_at(snapshot: u64, at: u64, length: u64) -> Option<(String, u64)> {
    (1..=4u64).take_while(|n| at + n <= length).find_map(|n| {
        host::read_range(
            snapshot,
            ByteRange {
                start: at,
                end: at + n,
            },
        )
        .ok()
        .filter(|text| text.chars().count() == 1)
        .map(|text| (text, n))
    })
}

/// Delete the selected text, or the character under the caret when nothing is selected.
fn delete_under_caret(state: &State) {
    let Some(caret) = state.selections.first() else {
        return;
    };
    // Lease first: the selection this edit is computed from.
    let Some(lease) = selection::acquire() else {
        return;
    };
    let result = host::capture_document(state.document).and_then(|captured| {
        let (start, end) = (caret.range.start, caret.range.end);
        let range = if start < end {
            Some(ByteRange { start, end })
        } else {
            char_at(captured.snapshot, start, captured.length).map(|(_, n)| ByteRange {
                start,
                end: start + n,
            })
        };
        let outcome = match range {
            Some(range) => {
                let sequence = MODE.with(|mode| {
                    let mut mode = mode.borrow_mut();
                    mode.sequence += 1;
                    mode.sequence
                });
                host::apply_edit(&ApplyEditRequest {
                    title: "Delete character".into(),
                    call: 0,
                    sequence,
                    selection_precondition: Some(lease),
                    documents: vec![DocumentEdits {
                        snapshot: captured.snapshot,
                        edits: vec![TextEdit {
                            range,
                            text: String::new(),
                        }],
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

fn key(hook: &str, keys_typed: &str) {
    host::log(0, &format!("key {keys_typed} for {hook}"));
    match hook {
        "example.modal-keys.delete" => {
            let state = MODE.with(|mode| mode.borrow().state.clone());
            if let Some(state) = state {
                delete_under_caret(&state);
            }
        }
        "example.modal-keys.insert" => set_mode(Some("insert")),
        "example.modal-keys.normal" => set_mode(Some("normal")),
        _ => {}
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
            key(&event.hook, &event.keys);
        }
        Ok(RoundStatus::Idle)
    }
}

export!(Extension);
