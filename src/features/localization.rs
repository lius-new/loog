//! Display-language catalogs and the `tr` lookup.
//!
//! A catalog maps the English text the application contains to its replacement. The
//! application knows no language by name: catalogs come from packages that contribute
//! `locales`, and the user's `ui_language` setting picks one by its tag. Text without a
//! replacement is shown as written, so an incomplete catalog never breaks the interface.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

/// Most entries a catalog may hold.
pub const MAX_ENTRIES: usize = 20_000;
/// Longest source text a catalog may translate, in bytes.
pub const MAX_KEY_BYTES: usize = 512;
/// Longest replacement, in bytes.
pub const MAX_VALUE_BYTES: usize = 4096;

/// The replacements of one display language.
pub type Messages = Arc<HashMap<String, String>>;

/// A display language a package offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locale {
    /// Language tag the user selects with, such as `fr-CA`.
    pub tag: String,
    /// The language's own name, as the package gives it.
    pub label: String,
    pub messages: Messages,
}

/// Whether `tag` is spelled as a language tag: 2 to 35 ASCII letters, digits and `-`,
/// starting with a letter, without empty parts.
pub fn valid_tag(tag: &str) -> bool {
    (2..=35).contains(&tag.len())
        && tag.starts_with(|c: char| c.is_ascii_alphabetic())
        && tag
            .split('-')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Read a catalog: a JSON object whose values are all text. An entry that translates
/// nothing (empty key or value) is skipped; any other violation rejects the file.
pub fn parse(text: &str) -> Result<Messages, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
    let serde_json::Value::Object(entries) = value else {
        return Err("a locale file must be a JSON object".to_owned());
    };
    if entries.len() > MAX_ENTRIES {
        return Err(format!("more than {MAX_ENTRIES} entries"));
    }
    let mut messages = HashMap::with_capacity(entries.len());
    for (key, value) in entries {
        let serde_json::Value::String(value) = value else {
            return Err(format!("the value of {key:?} is not text"));
        };
        if key.len() > MAX_KEY_BYTES {
            return Err("a source text is longer than 512 bytes".to_owned());
        }
        if value.len() > MAX_VALUE_BYTES {
            return Err(format!("the text for {key:?} is longer than 4096 bytes"));
        }
        if !key.is_empty() && !value.is_empty() {
            messages.insert(key, value);
        }
    }
    Ok(Arc::new(messages))
}

/// The active table. Replacement text lives for the rest of the process so a lookup
/// hands out `&'static str` without copying; it is rebuilt only when the chosen
/// catalog's content changes.
type Table = HashMap<&'static str, &'static str>;

struct State {
    available: Vec<Locale>,
    wanted: Option<String>,
    source: Option<Messages>,
    table: Option<Arc<Table>>,
    /// Lowercased tags already offered to the person; `None` until the first set of
    /// languages arrives, which is the baseline and is never announced.
    announced: Option<Vec<String>>,
}

static STATE: RwLock<State> = RwLock::new(State {
    available: Vec::new(),
    wanted: None,
    source: None,
    table: None,
    announced: None,
});
static REVISION: AtomicU64 = AtomicU64::new(0);

fn recompute(state: &mut State) {
    let chosen = state.wanted.as_deref().and_then(|wanted| {
        state
            .available
            .iter()
            .find(|locale| locale.tag.eq_ignore_ascii_case(wanted))
            .map(|locale| locale.messages.clone())
    });
    let same = match (&chosen, &state.source) {
        (None, None) => true,
        (Some(new), Some(old)) => Arc::ptr_eq(new, old) || new == old,
        _ => false,
    };
    if same {
        return;
    }
    state.table = chosen.as_ref().map(|messages| {
        Arc::new(
            messages
                .iter()
                .map(|(key, value)| {
                    let key: &'static str = Box::leak(key.clone().into_boxed_str());
                    let value: &'static str = Box::leak(value.clone().into_boxed_str());
                    (key, value)
                })
                .collect(),
        )
    });
    state.source = chosen;
    REVISION.fetch_add(1, Ordering::Release);
}

/// Make exactly these display languages available. When two offer the same tag, the
/// first in the given order is used.
pub fn set_available(locales: Vec<Locale>) {
    let mut seen = std::collections::HashSet::new();
    let locales: Vec<Locale> = locales
        .into_iter()
        .filter(|locale| seen.insert(locale.tag.to_ascii_lowercase()))
        .collect();
    let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
    state.available = locales;
    recompute(&mut state);
}

/// Choose the display language by tag; `None` selects the application's own text. A
/// tag nobody offers (yet) leaves the application's own text in place.
pub fn select(tag: Option<&str>) {
    let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
    if state.wanted.as_deref() != tag {
        state.wanted = tag.map(str::to_owned);
    }
    recompute(&mut state);
}

/// The languages that appeared since this was last asked, as `(tag, label)`. The first
/// call only records what is there, so languages installed before this session are
/// never announced; a language that disappears and returns is announced again.
pub fn take_new() -> Vec<(String, String)> {
    let mut state = STATE.write().unwrap_or_else(|e| e.into_inner());
    let present: Vec<String> = state
        .available
        .iter()
        .map(|locale| locale.tag.to_ascii_lowercase())
        .collect();
    let Some(known) = state.announced.take() else {
        state.announced = Some(present);
        return Vec::new();
    };
    let fresh = state
        .available
        .iter()
        .filter(|locale| !known.contains(&locale.tag.to_ascii_lowercase()))
        .map(|locale| (locale.tag.clone(), locale.label.clone()))
        .collect();
    state.announced = Some(present);
    fresh
}

/// The languages on offer as `(tag, label)`, in the order they were given.
pub fn available() -> Vec<(String, String)> {
    let state = STATE.read().unwrap_or_else(|e| e.into_inner());
    state
        .available
        .iter()
        .map(|locale| (locale.tag.clone(), locale.label.clone()))
        .collect()
}

/// Changes whenever the text `tr` returns may have changed.
pub fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

/// The replacement for `text` in the chosen display language, or `text` itself.
pub fn tr(text: &'static str) -> &'static str {
    let state = STATE.read().unwrap_or_else(|e| e.into_inner());
    state
        .table
        .as_ref()
        .and_then(|table| table.get(text).copied())
        .unwrap_or(text)
}

/// [`tr`] for text only known at run time. A replacement is returned as an owned copy.
pub fn tr_dynamic(text: &str) -> String {
    let state = STATE.read().unwrap_or_else(|e| e.into_inner());
    state
        .table
        .as_ref()
        .and_then(|table| table.get(text).copied())
        .unwrap_or(text)
        .to_owned()
}

/// [`tr`] followed by replacing each `{name}` with its value. A placeholder without a
/// value is left as written, and values are never searched again.
pub fn tr_with(text: &'static str, values: &[(&str, &str)]) -> String {
    fill(tr(text), values)
}

fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open + 1..];
        let value = tail.find('}').and_then(|close| {
            let name = &tail[..close];
            values
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (close, *value))
        });
        match value {
            Some((close, value)) => {
                out.push_str(value);
                rest = &tail[close + 1..];
            }
            None => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
pub(crate) static TEST_TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn locale(tag: &str, pairs: &[(&str, &str)]) -> Locale {
        Locale {
            tag: tag.to_owned(),
            label: tag.to_owned(),
            messages: Arc::new(
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            ),
        }
    }

    #[test]
    fn tags_and_catalogs_are_checked() {
        assert!(valid_tag("zh-CN") && valid_tag("fr") && valid_tag("sr-Latn-RS"));
        assert!(!valid_tag("z") && !valid_tag("1x") && !valid_tag("a--b") && !valid_tag("a b"));
        let ok = parse(r#"{"Open": "Ouvrir", "": "x", "Skip": ""}"#).unwrap();
        assert_eq!(ok.len(), 1);
        assert!(parse(r#"["Open"]"#).is_err());
        assert!(parse(r#"{"Open": 3}"#).is_err());
    }

    #[test]
    fn lookup_follows_the_chosen_language_and_falls_back_to_the_text() {
        let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
        set_available(vec![
            locale("xx-One", &[("Open", "Uno")]),
            locale("xx-One", &[("Open", "Shadowed")]),
            locale("xx-Two", &[("Open", "Dos")]),
        ]);
        select(None);
        assert_eq!(tr("Open"), "Open");
        let before = revision();
        select(Some("xx-one"));
        assert_eq!(tr("Open"), "Uno");
        assert_eq!(tr("Close"), "Close", "untranslated text is unchanged");
        assert_eq!(tr_dynamic("Open"), "Uno");
        assert!(revision() > before);
        select(Some("xx-Two"));
        assert_eq!(tr("Open"), "Dos");
        select(Some("not-offered"));
        assert_eq!(tr("Open"), "Open");
        let steady = revision();
        select(Some("not-offered"));
        assert_eq!(
            revision(),
            steady,
            "choosing the same thing changes nothing"
        );
        set_available(Vec::new());
        select(None);
    }

    #[test]
    fn only_languages_that_arrive_after_the_baseline_are_announced() {
        let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
        STATE.write().unwrap().announced = None;
        set_available(vec![locale("xx-Old", &[])]);
        assert!(take_new().is_empty(), "the first set is the baseline");
        set_available(vec![locale("xx-Old", &[]), locale("xx-New", &[])]);
        assert_eq!(take_new(), [("xx-New".to_owned(), "xx-New".to_owned())]);
        assert!(take_new().is_empty());
        set_available(vec![locale("xx-Old", &[])]);
        assert!(take_new().is_empty());
        set_available(vec![locale("xx-Old", &[]), locale("xx-New", &[])]);
        assert_eq!(
            take_new().len(),
            1,
            "a language that returns is announced again"
        );
        set_available(Vec::new());
        STATE.write().unwrap().announced = None;
    }

    #[test]
    fn placeholders_are_filled_once() {
        assert_eq!(
            fill("{n} files in {dir}", &[("n", "3"), ("dir", "{n}")]),
            "3 files in {n}"
        );
        assert_eq!(fill("{missing} and {", &[]), "{missing} and {");
    }
}
