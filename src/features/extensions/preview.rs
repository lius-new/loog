//! Request envelope for out-of-process preview sessions.
use crate::domain::extension_ui::TextEdit;
use crate::domain::preview::{Event, Source, Viewport};
use serde_json::{Value, json};

/// What a view that declared `deeplinks` is told when it opens: that links exist, and the
/// place the opening link named, if it named one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Links<'a> {
    pub declared: bool,
    pub target: Option<&'a str>,
}

pub(crate) fn open(
    viewport: Viewport,
    source: &Source,
    protocol: u32,
    links: Links<'_>,
) -> Vec<u8> {
    let mut request = json!({
        "kind": "open",
        "viewport": dimensions(viewport),
        "source": {"path": source.path.to_string_lossy(), "length": source.length},
    });
    if let Some(modified) = source.modified {
        // A decimal string: nanoseconds since the epoch do not fit a JSON number exactly.
        request["source"]["modified"] = json!(modified.to_string());
    }
    // COMPAT(preview-protocol-v1): Existing workers receive their original open
    // packet. V2 explicitly announces the UI-capable transport. No v1 removal
    // is scheduled; drop this branch when support for v1 packages ends.
    if protocol == 2 {
        request["protocol"] = json!(protocol);
        // Tells the worker that a reply's `wake` is honoured with a `tick` event.
        request["ticks"] = json!(true);
        // Tells the worker that a reply may carry text for the system clipboard.
        request["copy"] = json!(true);
        // Tells the worker that a reply may ask for the clipboard's text.
        request["paste"] = json!(true);
        // Only a view that asked for links hears of them; `target` is its own name for a
        // place and the host never reads it.
        if links.declared {
            request["deeplinks"] = json!(true);
            if let Some(target) = links.target {
                request["target"] = json!(target);
            }
        }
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
            held,
        } => {
            let mut pointer =
                json!({"kind": "pointer", "phase": phase, "x": x, "y": y, "button": button});
            // Like wheel events, a pointer event names a modifier only while it is held.
            for (name, on) in [
                ("shift", held.shift),
                ("ctrl", held.ctrl),
                ("alt", held.alt),
                ("meta", held.meta),
            ] {
                if on {
                    pointer[name] = json!(true);
                }
            }
            pointer
        }
        Event::Wheel { x, y, ctrl, meta } => {
            let mut wheel = json!({"kind": "wheel", "x": x, "y": y});
            // Plain scrolling keeps its original packet; modifiers appear only when held.
            if ctrl {
                wheel["ctrl"] = json!(true);
            }
            if meta {
                wheel["meta"] = json!(true);
            }
            wheel
        }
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
        Event::Text { id, edit } => match edit {
            TextEdit::Commit(text) => {
                json!({"kind": "text", "id": id, "event": "commit", "text": text})
            }
            TextEdit::Preedit { text, cursor } => json!({
                "kind": "text", "id": id, "event": "preedit", "text": text,
                "cursor": cursor.map(|range| [range.start, range.end])
            }),
            TextEdit::Cancel => json!({"kind": "text", "id": id, "event": "cancel"}),
        },
        Event::Navigate(target) => json!({"kind": "navigate", "target": target}),
        Event::Tick => json!({"kind": "tick"}),
        Event::Paste(text) => json!({"kind": "paste", "text": text}),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn body(packet: &[u8]) -> Value {
        serde_json::from_slice(&packet[4..]).unwrap()
    }

    #[test]
    fn only_a_view_that_declared_links_hears_of_them_or_of_a_target() {
        let viewport = Viewport {
            width: 8,
            height: 6,
        };
        let source = Source {
            path: "a.csv".into(),
            length: 3,
            modified: None,
        };
        let declared = Links {
            declared: true,
            target: Some("sheet=2;cell=B7"),
        };
        let opened = body(&open(viewport, &source, 2, declared));
        assert_eq!(opened["deeplinks"], json!(true));
        assert_eq!(opened["target"], json!("sheet=2;cell=B7"));
        let undeclared = Links {
            declared: false,
            target: Some("x"),
        };
        let plain = body(&open(viewport, &source, 2, undeclared));
        assert!(plain.get("deeplinks").is_none() && plain.get("target").is_none());
        assert_eq!(
            body(&event(Event::Navigate("B9".into()))),
            json!({"kind": "navigate", "target": "B9"})
        );
    }

    #[test]
    fn protocol_two_announces_ticks_and_v1_keeps_its_open_packet() {
        let viewport = Viewport {
            width: 8,
            height: 6,
        };
        let source = Source {
            path: "a.csv".into(),
            length: 3,
            modified: Some(1_700_000_000_123_456_789),
        };
        assert_eq!(
            body(&open(viewport, &source, 2, Links::default()))["ticks"],
            json!(true)
        );
        assert_eq!(
            body(&open(viewport, &source, 2, Links::default()))["copy"],
            json!(true)
        );
        assert!(
            body(&open(viewport, &source, 1, Links::default()))
                .get("ticks")
                .is_none()
        );
        assert_eq!(
            body(&open(viewport, &source, 2, Links::default()))["paste"],
            json!(true)
        );
        assert!(
            body(&open(viewport, &source, 1, Links::default()))
                .get("copy")
                .is_none()
        );
        assert!(
            body(&open(viewport, &source, 1, Links::default()))
                .get("paste")
                .is_none()
        );
        // The file travels as a path: no bytes follow the message and no length sits beside it.
        assert_eq!(
            body(&open(viewport, &source, 2, Links::default()))["source"],
            json!({"path": "a.csv", "length": 3, "modified": "1700000000123456789"})
        );
        assert!(
            body(&open(viewport, &source, 2, Links::default()))
                .get("length")
                .is_none()
        );
        assert_eq!(body(&event(Event::Tick)), json!({"kind": "tick"}));
        assert_eq!(
            body(&event(Event::Paste(
                "a \"b\"
"
                .into()
            ))),
            json!({"kind": "paste", "text": "a \"b\"
"})
        );
    }

    #[test]
    fn composition_and_commit_keep_the_control_id_and_utf8_offsets() {
        let packet = |edit| {
            body(&event(Event::Text {
                id: "filter".into(),
                edit,
            }))
        };
        assert_eq!(
            packet(TextEdit::Preedit {
                text: "中文".into(),
                cursor: Some(3..6)
            }),
            json!({"kind": "text", "id": "filter", "event": "preedit", "text": "中文", "cursor": [3, 6]})
        );
        assert_eq!(
            packet(TextEdit::Commit("中文".into())),
            json!({"kind": "text", "id": "filter", "event": "commit", "text": "中文"})
        );
        assert_eq!(
            packet(TextEdit::Cancel),
            json!({"kind": "text", "id": "filter", "event": "cancel"})
        );
    }

    #[test]
    fn a_pointer_event_names_only_the_modifiers_that_are_held() {
        use crate::domain::preview::Held;
        let pointer = |held| {
            body(&event(Event::Pointer {
                x: 1.0,
                y: 2.0,
                button: Some("primary"),
                phase: "down",
                held,
            }))
        };
        assert!(pointer(Held::default()).get("shift").is_none());
        let held = pointer(Held {
            shift: true,
            ctrl: true,
            ..Default::default()
        });
        assert_eq!(
            (held["shift"].clone(), held["ctrl"].clone()),
            (json!(true), json!(true))
        );
        assert!(held.get("alt").is_none() && held.get("meta").is_none());
    }
}
