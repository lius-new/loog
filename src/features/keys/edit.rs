//! Changing the user's `keymap.json` from the Keymap page.
//!
//! The file is hand-written JSONC, so every change is a small text edit that
//! leaves comments, ordering and the user's own spelling of other entries
//! alone. Entries are found by what they mean (their place and parsed key
//! sequence), not by how they happen to be written.

use std::fmt;
use std::ops::Range;

use serde_json::{Value, json};

use super::actions::Action;
use super::chord::Keystroke;
use super::rules::{EntryRef, Keymap, Rule, ScopeSpec};
use super::when::When;
use crate::features::settings::jsonc;

/// The layer id of the user's file.
pub const USER_LAYER: &str = "user";

/// Where a rule applies: the scopes it names and its condition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// Sorted scope names; `["*"]` for everywhere.
    pub scopes: Vec<String>,
    /// The condition in its normalized spelling.
    pub when: Option<String>,
}

impl Place {
    pub fn new(scopes: &[&str], when: Option<&str>) -> Self {
        let mut scopes: Vec<String> = scopes.iter().map(|s| (*s).to_owned()).collect();
        scopes.sort();
        scopes.dedup();
        Self {
            scopes,
            when: when.map(|source| {
                When::parse(source).map_or_else(|_| source.to_owned(), |when| when.to_string())
            }),
        }
    }

    pub fn of(rule: &Rule) -> Self {
        match &rule.scope {
            ScopeSpec::Any => Self {
                scopes: vec!["*".to_owned()],
                when: rule.when.as_ref().map(ToString::to_string),
            },
            ScopeSpec::Names(names) => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                Self::new(
                    &names,
                    rule.when.as_ref().map(ToString::to_string).as_deref(),
                )
            }
        }
    }

    fn scope_value(&self) -> Value {
        match self.scopes.as_slice() {
            [one] => json!(one),
            many => json!(many),
        }
    }

    fn rule_value(&self) -> serde_json::Map<String, Value> {
        let mut rule = serde_json::Map::new();
        rule.insert("scope".to_owned(), self.scope_value());
        if let Some(when) = &self.when {
            rule.insert("when".to_owned(), json!(when));
        }
        rule
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.scopes.join(", "))?;
        if let Some(when) = &self.when {
            write!(f, " when {when}")?;
        }
        Ok(())
    }
}

/// The binding a row of the Keymap page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub action: Action,
    pub place: Place,
    /// Empty for an action that has no key.
    pub keys: Vec<Keystroke>,
    /// The id of the layer the binding comes from.
    pub layer: String,
}

impl Row {
    pub fn is_user(&self) -> bool {
        self.layer == USER_LAYER
    }

    /// The row for a bound entry of `keymap`.
    pub fn of(keymap: &Keymap, at: EntryRef) -> Option<Self> {
        let entry = keymap.entry(at);
        Some(Self {
            action: entry.action?,
            place: Place::of(keymap.rule(at)),
            keys: entry.keys.clone(),
            layer: keymap.layer_info(at).id.clone(),
        })
    }
}

/// The layers below the user's, which the user's file changes: what undoing a
/// change goes back to, and where a new binding is put.
pub fn lower(keymap: &Keymap) -> Keymap {
    Keymap::new(
        keymap
            .layers()
            .iter()
            .filter(|layer| layer.info.id != USER_LAYER)
            .cloned()
            .collect(),
    )
}

/// Give `row` the keystrokes `keys`: its old key stops working and the new one
/// runs the action. A row without a key just gains one.
pub fn rebind(text: &str, row: &Row, keys: &[Keystroke]) -> Result<String, String> {
    let mut text = text.to_owned();
    if !row.keys.is_empty() && row.keys != keys {
        text = unbind(&text, row)?;
    }
    bind(&text, &row.place, keys, row.action)
}

/// Stop `row` from running its action. A binding of a layer below is switched
/// off with an unbinding; one the user wrote is deleted.
pub fn unbind(text: &str, row: &Row) -> Result<String, String> {
    if row.keys.is_empty() {
        return Ok(text.to_owned());
    }
    if row.is_user() {
        return remove_binds(text, &row.place, |keys, _| keys == row.keys);
    }
    let text = ensure_rules(text)?;
    for rule in read_rules(&text)? {
        if rule.place.as_ref() == Some(&row.place)
            && rule
                .binds
                .iter()
                .any(|(spelling, _)| same_keys(spelling, &row.keys))
        {
            return Err(format!(
                "{} is used by a binding of your own in keymap.json",
                Keystroke::sequence_label(&row.keys)
            ));
        }
    }
    write_unbind(&text, &row.place, &row.keys)
}

/// Undo every change the user made to `action`: their own bindings for it go,
/// and the bindings of the layers below that they switched off come back.
/// `lower` holds those layers.
pub fn reset(text: &str, action: Action, lower: &Keymap) -> Result<String, String> {
    let mut text = remove_all_binds(text, |_, value| {
        Action::from_value(value).is_ok_and(|found| found == action)
    })?;
    for at in lower.refs() {
        let entry = lower.entry(at);
        if entry.action == Some(action) {
            let place = Place::of(lower.rule(at));
            text = remove_unbind(&text, &place, &entry.keys)?;
        }
    }
    Ok(text)
}

/// The place a new binding for `action` goes: where the layers below bind it,
/// else where they bind the other actions of its namespace most.
pub fn default_place(action: Action, lower: &Keymap) -> Place {
    let mut counts: Vec<(Place, usize)> = Vec::new();
    let mut own = None;
    for at in lower.refs() {
        let Some(found) = lower.entry(at).action else {
            continue;
        };
        if found == action {
            own.get_or_insert_with(|| Place::of(lower.rule(at)));
        } else if found.namespace() == action.namespace() {
            let place = Place::of(lower.rule(at));
            match counts.iter_mut().find(|(known, _)| *known == place) {
                Some((_, count)) => *count += 1,
                None => counts.push((place, 1)),
            }
        }
    }
    own.or_else(|| {
        counts
            .into_iter()
            .max_by_key(|(_, count)| *count)
            .map(|(place, _)| place)
    })
    .unwrap_or_else(|| Place::new(&["workspace"], None))
}

/// Write `keys: action` at `place`, replacing whatever the file already says
/// for those keys there.
pub fn bind(
    text: &str,
    place: &Place,
    keys: &[Keystroke],
    action: Action,
) -> Result<String, String> {
    let value = action.to_value();
    let mut text = ensure_rules(text)?;
    let rules = read_rules(&text)?;
    let own: Vec<&RuleAt> = rules
        .iter()
        .filter(|rule| rule.place.as_ref() == Some(place))
        .collect();
    // Keys the same rule switched off would be rejected next to the binding.
    if let Some(rule) = own
        .iter()
        .find(|rule| rule.unbinds.iter().any(|s| same_keys(s, keys)))
    {
        let kept: Vec<&String> = rule
            .unbinds
            .iter()
            .filter(|s| !same_keys(s, keys))
            .collect();
        text = set_member(
            &text,
            rule.range.clone(),
            "unbind",
            (!kept.is_empty()).then(|| json!(kept)),
        )?;
        return bind(&text, place, keys, action);
    }
    for rule in &own {
        if let Some((spelling, _)) = rule.binds.iter().find(|(s, _)| same_keys(s, keys)) {
            return set_bind(&text, rule.range.clone(), spelling, Some(&value));
        }
    }
    let spelling = Keystroke::sequence_notation(keys);
    if let Some(rule) = own.last() {
        return set_bind(&text, rule.range.clone(), &spelling, Some(&value));
    }
    let mut rule = place.rule_value();
    rule.insert("bind".to_owned(), json!({ spelling: value }));
    push_rule(&text, Value::Object(rule))
}

/// Delete the user's bindings, at `place`, for which `matches` holds, whatever
/// their spelling.
fn remove_binds(
    text: &str,
    place: &Place,
    matches: impl Fn(&[Keystroke], &Value) -> bool,
) -> Result<String, String> {
    remove_matching(text, Some(place), matches)
}

fn remove_all_binds(
    text: &str,
    matches: impl Fn(&[Keystroke], &Value) -> bool,
) -> Result<String, String> {
    remove_matching(text, None, matches)
}

fn remove_matching(
    text: &str,
    place: Option<&Place>,
    matches: impl Fn(&[Keystroke], &Value) -> bool,
) -> Result<String, String> {
    if jsonc::strip(text).trim().is_empty() {
        return Ok(text.to_owned());
    }
    let mut text = text.to_owned();
    // Each pass deletes one entry and reads the file again, since offsets move.
    for _ in 0..10_000 {
        let found = read_rules(&text)?.into_iter().find_map(|rule| {
            if place.is_some() && rule.place.as_ref() != place {
                return None;
            }
            let spelling = rule
                .binds
                .iter()
                .find(|(spelling, value)| {
                    Keystroke::parse_sequence(spelling).is_ok_and(|keys| matches(&keys, value))
                })
                .map(|(spelling, _)| spelling.clone())?;
            Some((rule.range, spelling))
        });
        let Some((range, spelling)) = found else {
            break;
        };
        text = set_bind(&text, range, &spelling, None)?;
    }
    Ok(text)
}

fn write_unbind(text: &str, place: &Place, keys: &[Keystroke]) -> Result<String, String> {
    let rules = read_rules(text)?;
    let spelling = Keystroke::sequence_notation(keys);
    if let Some(rule) = rules
        .iter()
        .rev()
        .find(|rule| rule.place.as_ref() == Some(place))
    {
        if rule.unbinds.iter().any(|s| same_keys(s, keys)) {
            return Ok(text.to_owned());
        }
        let mut list: Vec<&str> = rule.unbinds.iter().map(String::as_str).collect();
        list.push(&spelling);
        return set_member(text, rule.range.clone(), "unbind", Some(json!(list)));
    }
    let mut rule = place.rule_value();
    rule.insert("unbind".to_owned(), json!([spelling]));
    push_rule(text, Value::Object(rule))
}

fn remove_unbind(text: &str, place: &Place, keys: &[Keystroke]) -> Result<String, String> {
    if jsonc::strip(text).trim().is_empty() {
        return Ok(text.to_owned());
    }
    let mut text = text.to_owned();
    for _ in 0..10_000 {
        let found = read_rules(&text)?.into_iter().find(|rule| {
            rule.place.as_ref() == Some(place) && rule.unbinds.iter().any(|s| same_keys(s, keys))
        });
        let Some(rule) = found else {
            break;
        };
        let kept: Vec<&String> = rule
            .unbinds
            .iter()
            .filter(|s| !same_keys(s, keys))
            .collect();
        text = set_member(
            &text,
            rule.range,
            "unbind",
            (!kept.is_empty()).then(|| json!(kept)),
        )?;
    }
    Ok(text)
}

/// A rule of the file, as far as editing needs to know it.
struct RuleAt {
    range: Range<usize>,
    /// `None` when the scope or condition cannot be read.
    place: Option<Place>,
    binds: Vec<(String, Value)>,
    unbinds: Vec<String>,
}

fn not_a_key_file() -> String {
    "keymap.json must be an object with a \"rules\" list; the list format of earlier versions is not read"
        .to_owned()
}

/// The text with a `rules` list in it.
fn ensure_rules(text: &str) -> Result<String, String> {
    let empty = jsonc::strip(text).trim().is_empty();
    if !empty && jsonc::member_range(text, &["rules"]).is_some() {
        return Ok(text.to_owned());
    }
    jsonc::set(text, &["rules"], Some(&json!([]))).ok_or_else(not_a_key_file)
}

fn rules_range(text: &str) -> Result<Option<Range<usize>>, String> {
    if jsonc::strip(text).trim().is_empty() {
        return Ok(None);
    }
    match jsonc::member_range(text, &["rules"]) {
        Some(range) if text.as_bytes()[range.start] == b'[' => Ok(Some(range)),
        Some(_) => Err("`rules` in keymap.json must be a list".to_owned()),
        None => match serde_json::from_str::<Value>(&jsonc::strip(text)) {
            Ok(Value::Object(_)) => Ok(None),
            _ => Err(not_a_key_file()),
        },
    }
}

fn read_rules(text: &str) -> Result<Vec<RuleAt>, String> {
    let Some(array) = rules_range(text)? else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for range in jsonc::elements_in(text, array) {
        let Ok(Value::Object(fields)) = serde_json::from_str(&jsonc::strip(&text[range.clone()]))
        else {
            continue;
        };
        let scopes: Option<Vec<&str>> = match fields.get("scope") {
            Some(Value::String(name)) => Some(vec![name.as_str()]),
            Some(Value::Array(items)) => items.iter().map(Value::as_str).collect(),
            _ => None,
        };
        let when = match fields.get("when") {
            None => Some(None),
            Some(Value::String(source)) => Some(Some(source.as_str())),
            Some(_) => None,
        };
        let place = scopes
            .zip(when)
            .map(|(scopes, when)| Place::new(&scopes, when));
        let binds = match fields.get("bind") {
            Some(Value::Object(binds)) => {
                binds.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
            }
            _ => Vec::new(),
        };
        let unbinds = match fields.get("unbind") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        };
        found.push(RuleAt {
            range,
            place,
            binds,
            unbinds,
        });
    }
    Ok(found)
}

fn push_rule(text: &str, rule: Value) -> Result<String, String> {
    let text = ensure_rules(text)?;
    let array = rules_range(&text)?.ok_or_else(not_a_key_file)?;
    Ok(jsonc::push_element_in(&text, array, &rule))
}

fn set_member(
    text: &str,
    rule: Range<usize>,
    key: &str,
    value: Option<Value>,
) -> Result<String, String> {
    edit_rule(text, rule, &[key], value.as_ref())
}

fn set_bind(
    text: &str,
    rule: Range<usize>,
    spelling: &str,
    value: Option<&Value>,
) -> Result<String, String> {
    edit_rule(text, rule, &["bind", spelling], value)
}

fn edit_rule(
    text: &str,
    rule: Range<usize>,
    path: &[&str],
    value: Option<&Value>,
) -> Result<String, String> {
    let edited = jsonc::set(&text[rule.clone()], path, value)
        .ok_or_else(|| "a rule in keymap.json must be an object".to_owned())?;
    let mut out = String::with_capacity(text.len() + edited.len());
    out.push_str(&text[..rule.start]);
    out.push_str(&edited);
    out.push_str(&text[rule.end..]);
    Ok(out)
}

fn same_keys(spelling: &str, keys: &[Keystroke]) -> bool {
    Keystroke::parse_sequence(spelling).is_ok_and(|parsed| parsed == keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keys::focus_path::VOCABULARY;
    use crate::features::keys::load::{Origin, USER_TEMPLATE, base_layer, load, vim_layer};
    use crate::features::keys::rules::{Env, Switches};
    use crate::features::keys::scope::{FocusPath, Scope};

    fn keys(source: &str) -> Vec<Keystroke> {
        Keystroke::parse_sequence(source).unwrap()
    }

    fn action(name: &str) -> Action {
        Action::from_name(name).unwrap()
    }

    fn lower() -> Keymap {
        Keymap::new(vec![base_layer(), vim_layer()])
    }

    /// The whole stack as the application builds it, with `text` as the user's file.
    fn stack(text: &str) -> Keymap {
        let loaded = load(text, Origin::User, &VOCABULARY).expect("the file loads");
        assert!(loaded.problems.is_empty(), "{:?}\n{text}", loaded.problems);
        Keymap::new(vec![base_layer(), vim_layer(), loaded.layer])
    }

    fn run(keymap: &Keymap, scopes: &[&str], pressed: &str) -> Option<&'static str> {
        let mut path = FocusPath::new().global("os", "windows");
        for scope in scopes {
            path.push(Scope::new(scope));
        }
        let switches = Switches::new();
        keymap
            .resolve(
                &keys(pressed),
                &Env {
                    path: &path,
                    switches: &switches,
                },
            )
            .candidates
            .first()
            .map(|candidate| candidate.action.name())
    }

    const EDITOR: &[&str] = &["workspace", "editor"];

    fn default_row(keymap: &Keymap, name: &str, scope: &str) -> Row {
        keymap
            .refs()
            .filter_map(|at| Row::of(keymap, at))
            .find(|row| row.action == action(name) && row.place.scopes == [scope])
            .unwrap_or_else(|| panic!("{name} in {scope}"))
    }

    #[test]
    fn a_binding_goes_into_the_template_and_keeps_its_comments() {
        let place = Place::new(&["editor"], None);
        let text = bind(
            USER_TEMPLATE,
            &place,
            &keys("alt+f5"),
            action("editor.undo"),
        )
        .unwrap();
        assert!(text.contains("// Your Loog key bindings"), "{text}");
        assert!(text.contains("\"alt+f5\": \"editor.undo\""), "{text}");
        assert_eq!(run(&stack(&text), EDITOR, "alt+f5"), Some("editor.undo"));
    }

    #[test]
    fn an_empty_file_becomes_a_key_file() {
        let place = Place::new(&["editor"], None);
        let text = bind("", &place, &keys("alt+f5"), action("editor.undo")).unwrap();
        assert_eq!(run(&stack(&text), EDITOR, "alt+f5"), Some("editor.undo"));
    }

    #[test]
    fn bindings_for_one_place_share_a_rule() {
        let place = Place::new(&["editor"], None);
        let text = bind("", &place, &keys("alt+f5"), action("editor.undo")).unwrap();
        let text = bind(&text, &place, &keys("alt+f6"), action("editor.redo")).unwrap();
        assert_eq!(read_rules(&text).unwrap().len(), 1, "{text}");
        let text = bind(&text, &place, &keys("alt+f5"), action("editor.redo")).unwrap();
        assert!(text.matches("alt+f5").count() == 1, "{text}");
        assert_eq!(run(&stack(&text), EDITOR, "alt+f5"), Some("editor.redo"));
    }

    #[test]
    fn a_default_binding_is_switched_off_by_an_unbinding() {
        let lower = lower();
        let row = default_row(&lower, "editor.undo", "editor");
        let text = unbind(USER_TEMPLATE, &row).unwrap();
        assert!(text.contains("unbind"), "{text}");
        let keymap = stack(&text);
        assert_eq!(
            run(&keymap, EDITOR, &Keystroke::sequence_notation(&row.keys)),
            None
        );
        // Undoing the change brings it back.
        let text = reset(&text, action("editor.undo"), &lower).unwrap();
        let keymap = stack(&text);
        assert_eq!(
            run(&keymap, EDITOR, &Keystroke::sequence_notation(&row.keys)),
            Some("editor.undo")
        );
    }

    #[test]
    fn moving_a_default_binding_unbinds_the_old_keys_and_binds_the_new_ones() {
        let lower = lower();
        let row = default_row(&lower, "editor.undo", "editor");
        let text = rebind(USER_TEMPLATE, &row, &keys("alt+f7")).unwrap();
        let keymap = stack(&text);
        assert_eq!(
            run(&keymap, EDITOR, &Keystroke::sequence_notation(&row.keys)),
            None
        );
        assert_eq!(run(&keymap, EDITOR, "alt+f7"), Some("editor.undo"));
    }

    #[test]
    fn a_users_own_binding_is_deleted_by_unbinding_it() {
        let place = Place::new(&["editor"], None);
        let text = bind("", &place, &keys("alt+f5"), action("editor.undo")).unwrap();
        let keymap = stack(&text);
        let row = keymap
            .refs()
            .filter_map(|at| Row::of(&keymap, at))
            .find(|row| row.is_user())
            .unwrap();
        let text = unbind(&text, &row).unwrap();
        assert!(!text.contains("alt+f5"), "{text}");
        assert_eq!(run(&stack(&text), EDITOR, "alt+f5"), None);
    }

    #[test]
    fn binding_keys_the_user_switched_off_removes_the_unbinding() {
        let lower = lower();
        let row = default_row(&lower, "editor.undo", "editor");
        let text = unbind(USER_TEMPLATE, &row).unwrap();
        let text = bind(&text, &row.place, &row.keys, action("editor.redo")).unwrap();
        let keymap = stack(&text);
        assert_eq!(
            run(&keymap, EDITOR, &Keystroke::sequence_notation(&row.keys)),
            Some("editor.redo")
        );
    }

    #[test]
    fn unbinding_a_default_the_user_also_rebound_in_that_place_is_refused() {
        let lower = lower();
        let row = default_row(&lower, "editor.undo", "editor");
        let text = bind("", &row.place, &row.keys, action("editor.redo")).unwrap();
        assert!(unbind(&text, &row).is_err());
    }

    #[test]
    fn reset_removes_the_users_bindings_for_the_action() {
        let place = Place::new(&["editor"], None);
        let text = bind("", &place, &keys("alt+f5"), action("editor.undo")).unwrap();
        let text = bind(&text, &place, &keys("alt+f6"), action("editor.redo")).unwrap();
        let text = reset(&text, action("editor.undo"), &lower()).unwrap();
        assert!(
            !text.contains("alt+f5") && text.contains("alt+f6"),
            "{text}"
        );
    }

    #[test]
    fn a_file_in_the_old_list_format_is_refused_and_left_alone() {
        let old = r#"[ { "context": "Editor", "bindings": { "ctrl-q": "editor::Undo" } } ]"#;
        let place = Place::new(&["editor"], None);
        assert!(bind(old, &place, &keys("alt+f5"), action("editor.undo")).is_err());
    }

    #[test]
    fn places_compare_by_meaning() {
        let a = Place::new(&["output", "diff"], Some("vim.mode == normal"));
        let b = Place::new(&["diff", "output"], Some("vim.mode  ==  normal"));
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "diff, output when vim.mode == normal");
    }

    #[test]
    fn the_default_place_is_where_the_action_is_bound() {
        let lower = lower();
        assert_eq!(
            default_place(action("editor.undo"), &lower),
            default_row(&lower, "editor.undo", "editor").place
        );
    }
}
