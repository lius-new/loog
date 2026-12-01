//! Shared immutable text snapshots, independent of consumers such as Search.
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
#[derive(Clone)]
pub struct DocumentSnapshot {
    pub path: PathBuf,
    pub text: Arc<String>,
    pub version: u64,
    /// For a document whose text stays in its file, where `text` is empty: its current text.
    pub pieces: Option<loog_editor_core::text::PieceText>,
}
pub fn content_hash(contents: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    contents.hash(&mut hasher);
    hasher.finish()
}

/// The same identity for bytes that are not text, such as a file a preview extension shows.
/// The domain stays free of the application's cryptography crates, so it builds on its own.
pub fn bytes_hash(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}
