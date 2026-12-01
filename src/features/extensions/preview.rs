//! Request envelope for out-of-process preview sessions.
use crate::domain::preview::{Event, Viewport};
use serde_json::{Value, json};

pub(crate) fn open(viewport: Viewport, length: usize, protocol: u32) -> Vec<u8> {
    let mut request = json!({"kind": "open", "viewport": dimensions(viewport), "length": length});
    // COMPAT(preview-protocol-v1): Existing workers receive their original open
    // packet. V2 explicitly announces the UI-capable transport. No v1 removal
    // is scheduled; drop this branch when support for v1 packages ends.
    if protocol == 2 {
        request["protocol"] = json!(protocol);
    }
    packet(request)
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
        Event::UiClick(id) => json!({"kind": "ui", "id": id, "event": "click"}),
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
