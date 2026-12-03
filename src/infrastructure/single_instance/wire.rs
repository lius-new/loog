//! The bytes a launch sends to the running window, the same on every platform.
//!
//! A message is a little-endian `u32` length and a JSON body. The reply is one byte.

use crate::features::deeplink::{Batch, OpenTarget, Origin, Request};
use serde::{Deserialize, Serialize};
use std::io::Read;

/// Requests are a handful of paths; anything larger is not from Loog.
pub const MAX_REQUEST: usize = 1 << 20;
pub const ACKNOWLEDGED: u8 = b'1';

/// Version 2 of the request: everything a launch parsed.
#[derive(Serialize, Deserialize)]
struct Envelope {
    v: u32,
    batch: Batch,
}

/// COMPAT(single-instance-paths-request):
/// Supports: launchers of Loog versions before typed launches, which send
/// only the absolute paths of files.
/// Reason: during an update, or while two installs run, a launcher and the
/// window it talks to can be different versions.
/// Replacement: `Envelope`, which the current launcher sends.
/// Removal: when no Loog version that sends this body is still supported.
/// No removal version has been scheduled.
#[derive(Deserialize)]
struct LegacyRequest {
    paths: Vec<String>,
}

/// The length prefix and body of the request for `batch`.
pub fn encode(batch: &Batch) -> Option<Vec<u8>> {
    let body = serde_json::to_vec(&Envelope {
        v: 2,
        batch: batch.clone(),
    })
    .ok()?;
    let mut message = (body.len() as u32).to_le_bytes().to_vec();
    message.extend_from_slice(&body);
    Some(message)
}

pub fn read_request(mut stream: impl Read) -> Option<Batch> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length).ok()?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_REQUEST {
        return None;
    }
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).ok()?;
    decode(&body)
}

pub fn decode(body: &[u8]) -> Option<Batch> {
    if let Ok(envelope) = serde_json::from_slice::<Envelope>(body) {
        // A newer launcher's request is not guessed at.
        return (envelope.v == 2).then_some(envelope.batch);
    }
    let legacy: LegacyRequest = serde_json::from_slice(body).ok()?;
    Some(Batch {
        origin: Some(Origin::Cli),
        requests: legacy
            .paths
            .into_iter()
            .map(|path| Request::Open(OpenTarget::native(path)))
            .collect(),
        errors: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_from_an_older_launcher_is_read_as_files() {
        let batch = decode(br#"{"paths":["C:\\a.txt","D:\\b c.rs"]}"#).unwrap();
        assert_eq!(batch.origin, Some(Origin::Cli));
        assert_eq!(
            batch.requests,
            vec![
                Request::Open(OpenTarget::native(r"C:\a.txt")),
                Request::Open(OpenTarget::native(r"D:\b c.rs")),
            ]
        );
    }

    #[test]
    fn a_body_that_is_not_understood_is_refused() {
        assert!(decode(b"not json").is_none());
        assert!(decode(br#"{"v":3,"batch":{"requests":[],"errors":[]}}"#).is_none());
        assert!(decode(br#"{"v":2,"batch":{"requests":[{"nope":1}],"errors":[]}}"#).is_none());
        assert!(decode(b"{}").is_none());
    }

    #[test]
    fn a_message_round_trips_and_an_oversized_one_is_refused() {
        let batch = Batch {
            origin: Some(Origin::Url),
            requests: vec![Request::Open(OpenTarget::native("/home/me/a b.rs"))],
            errors: vec!["too long".into()],
        };
        let message = encode(&batch).unwrap();
        assert_eq!(read_request(message.as_slice()), Some(batch));
        let huge = ((MAX_REQUEST + 1) as u32).to_le_bytes();
        assert!(read_request(huge.as_slice()).is_none());
        assert!(read_request(&message[..message.len() - 1]).is_none());
    }
}
