//! Changing the user's `keymap.json` from the Keymap page.
//!
//! The file is hand-written JSONC, so every change is a small text edit that
//! leaves comments, ordering and the user's own spelling of other entries
//! alone. Entries are found by what they mean (their context and parsed
//! keystrokes), not by how they happen to be written.

use std::ops::Range;

use serde_json::{Value, json};

use super::action::Action;
use super::bindings::{Binding, BindingSource};
use super::context::ContextPredicate;
use super::keystroke::Keystroke;
use crate::features::settings::jsonc;

/// The binding a row of the Keymap page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub action: Action,
    /// Context text as the page shows it; empty for none.
    pub context: String,
    /// Empty for an action that has no key.
    pub keys: Vec<Keystroke>,
    pub source: BindingSource,
}

/// Give `row` the keystrokes `keys`: its old key stops working and the new one
/// runs the action. A row without a key just gains one.
pub fn rebind(text: &str, row: &Row, keys: &[Keystroke]) -> Result<String, String> {
    let mut text = text.to_owned();
    if !row.keys.is_empty() && row.keys != keys {
        text = unbind(&text, row)?;
    }
    bind(&text, &row.context, keys, row.action)
}

/// Stop `row` from running its action. A built-in binding is switched off with
/// a `null`; one the user wrote is deleted.
pub fn unbind(text: &str, row: &Row) -> Result<String, String> {
    if row.keys.is_empty() {
        return Ok(text.to_owned());
    }
    match row.source {
        BindingSource::Default => bind(text, &row.context, &row.keys, Action::NoAction),
        BindingSource::User => remove(text, &row.context, |keys, _| keys == row.keys),
    }
}

/// Undo every change the user made to `action` in `context`: their own
/// bindings for it go, and the built-in ones they switched off come back.
pub fn reset(
    text: &str,
    action: Action,
    context: &str,
    defaults: &[Binding],
) -> Result<String, String> {
    let mut text = remove(text, context, |_, value| {
        Action::from_json(value).is_ok_and(|found| found == action)
    })?;
    for binding in defaults {
        if binding.action == action && normal(&binding.context_label()) == normal(context) {
            let keys = &binding.keystrokes;
            text = remove(&text, context, |found, value| {
                found == keys.as_slice() && value.is_null()
            })?;
        }
    }
    Ok(text)
}

/// The context a new binding for `action` goes in: where the built-in ones for
/// it are, else where the other actions of its namespace are bound most.
pub fn default_context(action: Action, defaults: &[Binding]) -> String {
    if let Some(own) = defaults.iter().find(|binding| binding.action == action) {
        return own.context_label();
    }
    let mut counts: Vec<(String, usize)> = Vec::new();
    for binding in defaults {
        if binding.action.namespace() != action.namespace() {
            continue;
        }
        let context = binding.context_label();
        match counts.iter_mut().find(|(known, _)| *known == context) {
            Some((_, count)) => *count += 1,
            None => counts.push((context, 1)),
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map_or_else(|| "Workspace".to_owned(), |(context, _)| context)
}

/// Write `keys: action` in `context`, replacing whatever the file already says
/// for those keys there. `Action::NoAction` writes a `null`, which switches a
/// built-in binding off; it refuses to overwrite a binding of the user's own.
pub fn bind(
    text: &str,
    context: &str,
    keys: &[Keystroke],
    action: Action,
) -> Result<String, String> {
    let value = action.to_json();
    let sections = sections(text, context)?;
    for section in &sections {
        if let Some((spelling, old)) = section
            .bindings
            .iter()
            .find(|(spelling, _)| same_keys(spelling, keys))
        {
            if action == Action::NoAction && !old.is_null() {
                return Err(format!(
                    "{} is used by a binding of your own in keymap.json",
                    Keystroke::sequence_label(keys)
                ));
            }
            return set(text, section, spelling, Some(&value));
        }
    }
    let spelling = Keystroke::sequence_syntax(keys);
    if let Some(section) = sections.last() {
        return set(text, section, &spelling, Some(&value));
    }
    let mut section = serde_json::Map::new();
    if !context.trim().is_empty() {
        section.insert("context".to_owned(), json!(context.trim()));
    }
    section.insert("bindings".to_owned(), json!({ spelling: value }));
    jsonc::push_element(text, &Value::Object(section))
        .ok_or_else(|| "keymap.json must hold an array of sections".to_owned())
}

/// Delete the entries in `context` for which `matches` holds, whatever their
/// spelling, and leave everything else in the file as it is.
pub fn remove(
    text: &str,
    context: &str,
    matches: impl Fn(&[Keystroke], &Value) -> bool,
) -> Result<String, String> {
    let mut text = text.to_owned();
    // Each pass deletes one entry and reads the file again, since offsets move.
    for _ in 0..10_000 {
        let found = sections(&text, context)?.into_iter().find_map(|section| {
            let spelling = section
                .bindings
                .iter()
                .find(|(spelling, value)| {
                    Keystroke::parse_sequence(spelling).is_ok_and(|keys| matches(&keys, value))
                })
                .map(|(spelling, _)| spelling.clone())?;
            Some((section, spelling))
        });
        let Some((section, spelling)) = found else {
            break;
        };
        text = set(&text, &section, &spelling, None)?;
    }
    Ok(text)
}

/// A section of the file whose context is the one asked for.
struct Section {
    range: Range<usize>,
    bindings: Vec<(String, Value)>,
}

fn sections(text: &str, context: &str) -> Result<Vec<Section>, String> {
    if jsonc::strip(text).trim().is_empty() {
        return Ok(Vec::new());
    }
    let (elements, _) = jsonc::array_elements(text)
        .ok_or_else(|| "keymap.json must hold an array of sections".to_owned())?;
    let wanted = normal(context);
    let mut found = Vec::new();
    for range in elements {
        let Ok(Value::Object(fields)) = serde_json::from_str(&jsonc::strip(&text[range.clone()]))
        else {
            continue;
        };
        let own = fields.get("context").and_then(Value::as_str).unwrap_or("");
        if normal(own) != wanted {
            continue;
        }
        let bindings = match fields.get("bindings") {
            Some(Value::Object(bindings)) => bindings
                .iter()
                .map(|(keys, action)| (keys.clone(), action.clone()))
                .collect(),
            _ => Vec::new(),
        };
        found.push(Section { range, bindings });
    }
    Ok(found)
}

fn set(
    text: &str,
    section: &Section,
    spelling: &str,
    value: Option<&Value>,
) -> Result<String, String> {
    let edited = jsonc::set(&text[section.range.clone()], &["bindings", spelling], value)
        .ok_or_else(|| "a keymap section must be an object".to_owned())?;
    let mut out = String::with_capacity(text.len() + edited.len());
    out.push_str(&text[..section.range.start]);
    out.push_str(&edited);
    out.push_str(&text[section.range.end..]);
    Ok(out)
}

fn same_keys(spelling: &str, keys: &[Keystroke]) -> bool {
    Keystroke::parse_sequence(spelling).is_ok_and(|parsed| parsed == keys)
}

/// A context written one way compares equal to the same one written another.
fn normal(context: &str) -> String {
    let context = context.trim();
    if context.is_empty() {
        return String::new();
    }
    ContextPredicate::parse(context).map_or_else(|_| context.to_owned(), |p| p.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keymap::keymap_file::{USER_TEMPLATE, build, default_bindings, parse};

    fn defaults() -> Vec<Binding> {
        default_bindings()
    }

    fn row_of(action: Action, context: &str, source: BindingSource, bindings: &[Binding]) -> Row {
        let binding = bindings
            .iter()
            .find(|binding| {
                binding.action == action
                    && binding.source == source
                    && binding.context_label() == context
            })
            .expect("binding exists");
        Row {
            action,
            context: binding.context_label(),
            keys: binding.keystrokes.clone(),
            source,
        }
    }

    fn keys(text: &str) -> Vec<Keystroke> {
        Keystroke::parse_sequence(text).unwrap()
    }

    /// The keymap that results from the user's file, as the app builds it.
    fn merged(text: &str) -> crate::features::keymap::bindings::Keymap {
        let outcome = parse(text, BindingSource::User).unwrap();
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        build(outcome.bindings)
    }

    #[test]
    fn every_default_context_reads_back_the_same() {
        for binding in defaults() {
            let label = binding.context_label();
            assert_eq!(normal(&label), label, "{label}");
            if !label.is_empty() {
                assert!(ContextPredicate::parse(&label).is_ok(), "{label}");
            }
        }
    }

    #[test]
    fn rebinding_a_default_switches_it_off_and_adds_the_new_key() {
        let defaults = defaults();
        let row = row_of(
            Action::SelectAll,
            "Editor",
            BindingSource::Default,
            &defaults,
        );
        let text = rebind(USER_TEMPLATE, &row, &keys("secondary-alt-a")).unwrap();
        assert!(text.contains("// Loog key bindings."), "{text}");
        let keymap = merged(&text);
        let stack = [
            crate::features::keymap::context::KeyContext::new("Workspace"),
            crate::features::keymap::context::KeyContext::new("Editor"),
        ];
        let old = keymap.bindings_for_input(&row.keys, &stack).0;
        assert!(
            old.iter()
                .all(|binding| binding.action != Action::SelectAll)
        );
        let new = keymap
            .bindings_for_input(&keys("secondary-alt-a"), &stack)
            .0;
        assert_eq!(new[0].action, Action::SelectAll);
    }

    #[test]
    fn rebinding_again_replaces_the_users_own_entry() {
        let defaults = defaults();
        let row = row_of(
            Action::SelectAll,
            "Editor",
            BindingSource::Default,
            &defaults,
        );
        let first = rebind(USER_TEMPLATE, &row, &keys("secondary-alt-a")).unwrap();
        let user_row = Row {
            keys: keys("secondary-alt-a"),
            source: BindingSource::User,
            ..row.clone()
        };
        let second = rebind(&first, &user_row, &keys("secondary-alt-b")).unwrap();
        assert!(!second.contains("alt-a"), "{second}");
        assert!(second.contains("alt-b"), "{second}");
        // The switch-off of the built-in key stays.
        let switched_off = parse(&second, BindingSource::User)
            .unwrap()
            .bindings
            .iter()
            .filter(|binding| binding.action == Action::NoAction)
            .count();
        assert_eq!(switched_off, 1, "{second}");
    }

    #[test]
    fn reset_brings_the_defaults_back() {
        let defaults = defaults();
        let row = row_of(
            Action::SelectAll,
            "Editor",
            BindingSource::Default,
            &defaults,
        );
        let changed = rebind(USER_TEMPLATE, &row, &keys("secondary-alt-a")).unwrap();
        let back = reset(&changed, Action::SelectAll, &row.context, &defaults).unwrap();
        let outcome = parse(&back, BindingSource::User).unwrap();
        assert!(outcome.bindings.is_empty(), "{back}");
    }

    #[test]
    fn unbinding_matches_the_users_spelling_and_keeps_comments() {
        let text = "// mine\n[\n  {\n    \"context\": \"Editor\", // editor keys\n    \"bindings\": {\n      \"ctrl-q\": \"editor::Undo\",\n      \"ctrl-w\": \"editor::Redo\"\n    }\n  }\n]\n";
        let row = Row {
            action: Action::Undo,
            context: "Editor".to_owned(),
            keys: keys("secondary-q"),
            source: BindingSource::User,
        };
        let out = unbind(text, &row).unwrap();
        assert!(
            out.contains("// mine") && out.contains("// editor keys"),
            "{out}"
        );
        assert!(!out.contains("ctrl-q") && out.contains("ctrl-w"), "{out}");
        assert!(parse(&out, BindingSource::User).is_ok());
    }

    #[test]
    fn a_new_binding_joins_the_section_that_has_its_context() {
        let text =
            "[\n  { \"context\": \"Editor\", \"bindings\": { \"ctrl-q\": \"editor::Undo\" } }\n]\n";
        let out = bind(text, "Editor", &keys("ctrl-w"), Action::Redo).unwrap();
        assert_eq!(out.matches("\"context\"").count(), 1, "{out}");
        assert_eq!(parse(&out, BindingSource::User).unwrap().bindings.len(), 2);
    }

    #[test]
    fn switching_off_never_overwrites_a_users_own_binding() {
        let text = "[{ \"context\": \"Editor\", \"bindings\": { \"ctrl-q\": \"editor::Undo\" } }]";
        assert!(bind(text, "Editor", &keys("ctrl-q"), Action::NoAction).is_err());
    }

    #[test]
    fn a_file_that_is_not_an_array_is_refused() {
        assert!(bind("{}", "Editor", &keys("ctrl-q"), Action::Undo).is_err());
    }

    #[test]
    fn an_empty_file_becomes_a_keymap() {
        let out = bind("", "", &keys("f9"), Action::Undo).unwrap();
        assert_eq!(parse(&out, BindingSource::User).unwrap().bindings.len(), 1);
    }

    #[test]
    fn new_bindings_go_where_their_namespace_is_bound() {
        let defaults = defaults();
        assert_eq!(
            default_context(Action::CloneRepository, &defaults),
            "Workspace"
        );
        assert_eq!(default_context(Action::Undo, &defaults), "Editor");
    }
}
