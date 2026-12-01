//! Request envelope for out-of-process preview sessions.
use crate::domain::preview::{Event, Viewport};
use serde_json::{Value, json};

pub(crate) fn open(viewport: Viewport, length: usize) -> Vec<u8> {
    packet(json!({"kind": "open", "viewport": dimensions(viewport), "length": length}))
}

pub(crate) fn event(event: Event) -> Vec<u8> {
    packet(match event {
        Event::Resize(viewport) => json!({"kind": "resize", "viewport": dimensions(viewport)}),
        Event::Pointer {
            x,
            y,
            button,
            phase,
        } => json!({"kind": "pointer", "phase": phase, "x": x, "y": y, "button": button}),
        Event::Wheel { x, y } => json!({"kind": "wheel", "x": x, "y": y}),
        Event::Key {
            key,
            ctrl,
            shift,
            alt,
            meta,
        } => {
            json!({"kind": "key", "key": key, "ctrl": ctrl, "shift": shift, "alt": alt, "meta": meta})
        }
    })
}

fn dimensions(viewport: Viewport) -> Value {
    json!({"width": viewport.width, "height": viewport.height})
}

fn packet(json: Value) -> Vec<u8> {
    let bytes = json.to_string();
    let mut packet = (bytes.len() as u32).to_le_bytes().to_vec();
    packet.extend_from_slice(bytes.as_bytes());
    packet
}
