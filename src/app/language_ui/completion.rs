//! Candidates that extensions offer for completion.

use crate::app::state::AppState;
use crate::domain::identity::FileId;
use serde_json::Value;

pub(crate) fn offer_external(
    _app: &mut AppState,
    _file: FileId,
    _incarnation: u64,
    _word_start: usize,
    _source: u64,
    _rank: usize,
    _items: Option<(Vec<Value>, bool)>,
) {
}

pub(crate) fn offer_resolved(_app: &mut AppState, _source: u64, _raw: &Value, _item: &Value) {}

pub(crate) fn offer_snippets(
    _app: &mut AppState,
    _file: FileId,
    _incarnation: u64,
    _word_start: usize,
    _source: u64,
    _rank: usize,
    _items: Vec<Value>,
) {
}
