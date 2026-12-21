//! Reading key files into layers.
//!
//! A key file is JSONC holding an object with a `rules` list. A problem with
//! one entry or one rule is reported and skipped; a file that cannot be read
//! as a whole is an error.

use serde_json::{Map, Value};

use super::actions::Action;
use super::chord::Keystroke;
use super::focus_path::{VOCABULARY, Vocabulary};
use super::rules::{Layer, LayerInfo, ScopeSpec};
use super::when::When;
use crate::features::settings::jsonc::strip;

pub const FILE_NAME: &str = "keymap.json";

const LOOG: &str = include_str!("../../../assets/keymaps/loog.json");
const VIM: &str = include_str!("../../../assets/keymaps/vim.json");

pub const USER_TEMPLATE: &str = r#"// Your Loog key bindings. They apply above Loog's own and the Vim layer's.
//
// Each rule says where its keys apply and what they do:
//   - scope: where the focus is. One name, a list of names, or "*" for everywhere.
//     The scopes are listed at the top of Loog's own bindings (assets/keymaps/loog.json):
//     workspace, editor, vim, terminal, input, popup, menu, dialogs, and more.
//   - when: an optional condition on the scope, for example
//     "vim.mode in [normal, visual]" or "editor.extension == rs".
//     Combine tests with &&, ||, ! and parentheses.
//   - bind: key sequences to actions. Keys join modifiers with "+":
//     ctrl, alt, shift, meta, and mod (Cmd on macOS, Ctrl elsewhere); a sequence
//     separates keys with spaces: "mod+k mod+s". The plus key is "plus".
//     An action is an id such as "editor.save", or { "do": "pane.activate", "with": 0 }.
//   - unbind: key sequences to take back from the layers below. The focused
//     element receives them. To move a shortcut, unbind the old keys and bind new ones.
//
// The Keymap page (mod+k mod+s) lists every action and its keys, and changes them for you.
{
  "rules": [
    // {
    //   "scope": "editor",
    //   "bind": { "alt+up": "editor.move_line_up" },
    //   "unbind": ["mod+y"]
    // }
  ]
}
"#;

/// Where a file comes from: Loog's own, which declares its layer, or the user's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Bundled,
    User,
}

/// A layer read from a file, and what had to be left out of it.
#[derive(Debug)]
pub struct Loaded {
    pub layer: Layer,
    pub problems: Vec<String>,
}

fn user_info() -> LayerInfo {
    LayerInfo {
        id: "user".to_owned(),
        title: "Your keymap".to_owned(),
        switch: None,
    }
}

/// Read a key file. `Err` means the file as a whole is unusable.
pub fn load(source: &str, origin: Origin, vocabulary: &Vocabulary) -> Result<Loaded, String> {
    let stripped = strip(source);
    if stripped.trim().is_empty() {
        return match origin {
            Origin::User => Ok(Loaded {
                layer: Layer {
                    info: user_info(),
                    rules: Vec::new(),
                    entries: Vec::new(),
                },
                problems: Vec::new(),
            }),
            Origin::Bundled => Err("the file is empty".to_owned()),
        };
    }
    let value: Value = serde_json::from_str(&stripped).map_err(|error| error.to_string())?;
    let top = match value {
        Value::Object(top) => top,
        Value::Array(_) => {
            return Err(
                "a key file is an object with a \"rules\" list; a top-level list is the \
                 format of earlier versions, which is no longer read"
                    .to_owned(),
            );
        }
        _ => return Err("a key file is an object with a \"rules\" list".to_owned()),
    };
    let mut problems = Vec::new();
    for key in top.keys() {
        if key != "layer" && key != "rules" {
            problems.push(format!("unknown field `{key}` at the top level"));
        }
    }
    let info = match (origin, top.get("layer")) {
        (Origin::User, Some(_)) => {
            return Err("this file cannot declare a layer: its identity is fixed".to_owned());
        }
        (Origin::User, None) => user_info(),
        (Origin::Bundled, Some(Value::Object(header))) => header_info(header, &mut problems)?,
        (Origin::Bundled, _) => return Err("the file needs a `layer` header".to_owned()),
    };
    let mut layer = Layer {
        info,
        rules: Vec::new(),
        entries: Vec::new(),
    };
    match top.get("rules") {
        None => {}
        Some(Value::Array(rules)) => {
            for (index, rule) in rules.iter().enumerate() {
                read_rule(index + 1, rule, vocabulary, &mut layer, &mut problems);
            }
        }
        Some(_) => return Err("`rules` must be a list".to_owned()),
    }
    Ok(Loaded { layer, problems })
}

fn header_info(
    header: &Map<String, Value>,
    problems: &mut Vec<String>,
) -> Result<LayerInfo, String> {
    let text = |name: &str| match header.get(name) {
        Some(Value::String(text)) if !text.is_empty() => Ok(Some(text.clone())),
        Some(_) => Err(format!("`layer.{name}` must be a non-empty string")),
        None => Ok(None),
    };
    for key in header.keys() {
        if !["id", "title", "switch"].contains(&key.as_str()) {
            problems.push(format!("unknown field `{key}` in `layer`"));
        }
    }
    Ok(LayerInfo {
        id: text("id")?.ok_or("`layer.id` is missing")?,
        title: text("title")?.ok_or("`layer.title` is missing")?,
        switch: text("switch")?,
    })
}

fn read_rule(
    position: usize,
    rule: &Value,
    vocabulary: &Vocabulary,
    layer: &mut Layer,
    problems: &mut Vec<String>,
) {
    let label = format!("rule {position}");
    let Value::Object(fields) = rule else {
        problems.push(format!("{label}: expected an object"));
        return;
    };
    for key in fields.keys() {
        if !["scope", "when", "bind", "unbind"].contains(&key.as_str()) {
            problems.push(format!(
                "{label}: unknown field `{key}`; the rule is left out"
            ));
            return;
        }
    }
    let scope = match read_scope(fields.get("scope"), vocabulary) {
        Ok(scope) => scope,
        Err(error) => {
            problems.push(format!("{label}: {error}"));
            return;
        }
    };
    let when = match fields.get("when") {
        None => None,
        Some(Value::String(source)) => match When::parse(source) {
            Ok(when) => {
                if let Some(unknown) = when.names().into_iter().find(|n| !vocabulary.knows_name(n))
                {
                    problems.push(format!(
                        "{label}: `when` reads `{unknown}`, which is not a scope or fact"
                    ));
                    return;
                }
                Some(when)
            }
            Err(error) => {
                problems.push(format!("{label}: `when`: {error}"));
                return;
            }
        },
        Some(_) => {
            problems.push(format!("{label}: `when` must be a string"));
            return;
        }
    };
    let binds = match fields.get("bind") {
        None => None,
        Some(Value::Object(binds)) => Some(binds),
        Some(_) => {
            problems.push(format!("{label}: `bind` must be an object"));
            return;
        }
    };
    let unbinds = match fields.get("unbind") {
        None => None,
        Some(Value::Array(unbinds)) => Some(unbinds),
        Some(_) => {
            problems.push(format!("{label}: `unbind` must be a list of key sequences"));
            return;
        }
    };
    // A rule with nothing in it is allowed: the Keymap page leaves one behind
    // when the last entry of a rule goes.

    let mut bound: Vec<(Vec<Keystroke>, Action)> = Vec::new();
    for (keys, value) in binds.into_iter().flatten() {
        let sequence = match Keystroke::parse_sequence(keys) {
            Ok(sequence) => sequence,
            Err(error) => {
                problems.push(format!("{label}: \"{keys}\": {error}"));
                continue;
            }
        };
        match Action::from_value(value) {
            Ok(action) => bound.push((sequence, action)),
            Err(error) => problems.push(format!("{label}: \"{keys}\": {}", error.0)),
        }
    }
    let mut unbound: Vec<Vec<Keystroke>> = Vec::new();
    for item in unbinds.into_iter().flatten() {
        let Value::String(keys) = item else {
            problems.push(format!("{label}: `unbind` holds key sequences as strings"));
            continue;
        };
        let sequence = match Keystroke::parse_sequence(keys) {
            Ok(sequence) => sequence,
            Err(error) => {
                problems.push(format!("{label}: \"{keys}\": {error}"));
                continue;
            }
        };
        if bound.iter().any(|(keys, _)| *keys == sequence) {
            problems.push(format!(
                "{label}: \"{keys}\" is both bound and unbound in one rule; the unbinding is left out"
            ));
            continue;
        }
        unbound.push(sequence);
    }
    if bound.is_empty() && unbound.is_empty() {
        return;
    }
    let rule = layer.add_rule_at(position, scope, when);
    for (keys, action) in bound {
        layer.bind(rule, keys, action);
    }
    for keys in unbound {
        layer.unbind(rule, keys);
    }
}

fn read_scope(value: Option<&Value>, vocabulary: &Vocabulary) -> Result<ScopeSpec, String> {
    let names: Vec<&str> = match value {
        None => return Err("`scope` is missing; use \"*\" for everywhere".to_owned()),
        Some(Value::String(name)) => vec![name.as_str()],
        Some(Value::Array(items)) if !items.is_empty() => items
            .iter()
            .map(|item| {
                item.as_str()
                    .ok_or_else(|| "`scope` holds scope names as strings".to_owned())
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("`scope` is a name or a list of names".to_owned()),
    };
    if names.contains(&"*") {
        return if names.len() == 1 {
            Ok(ScopeSpec::Any)
        } else {
            Err("\"*\" cannot be listed with other scopes".to_owned())
        };
    }
    for name in &names {
        if !vocabulary.knows_scope(name) {
            return Err(format!(
                "unknown scope `{name}`; the scopes are {}",
                vocabulary.scope_names().join(", ")
            ));
        }
    }
    Ok(ScopeSpec::Names(
        names.into_iter().map(str::to_owned).collect(),
    ))
}

/// Read a key file a package contributes. Its layer is named by the manifest, so the file
/// declares none, like the user's. `Err` means the file as a whole is unusable.
pub fn load_contributed(
    source: &str,
    id: &str,
    title: &str,
    vocabulary: &Vocabulary,
) -> Result<Loaded, String> {
    let mut loaded = load(source, Origin::User, vocabulary)?;
    loaded.layer.info = LayerInfo {
        id: format!("ext:{id}"),
        title: title.to_owned(),
        switch: None,
    };
    Ok(loaded)
}

fn builtin(source: &str, name: &str) -> Layer {
    let loaded = load(source, Origin::Bundled, &VOCABULARY)
        .unwrap_or_else(|error| panic!("{name} does not load: {error}"));
    debug_assert!(loaded.problems.is_empty(), "{name}: {:?}", loaded.problems);
    loaded.layer
}

/// Loog's own bindings, the base layer. The file is covered by tests, so a
/// failure here is a build defect.
pub fn base_layer() -> Layer {
    builtin(LOOG, "loog.json")
}

/// The Vim layer.
pub fn vim_layer() -> Layer {
    builtin(VIM, "vim.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keys::rules::Keymap;

    fn user(source: &str) -> Result<Loaded, String> {
        load(source, Origin::User, &VOCABULARY)
    }

    #[test]
    fn the_bundled_files_load_without_problems() {
        for (source, name) in [(LOOG, "loog.json"), (VIM, "vim.json")] {
            let loaded = load(source, Origin::Bundled, &VOCABULARY).unwrap();
            assert!(loaded.problems.is_empty(), "{name}: {:?}", loaded.problems);
            assert!(!loaded.layer.entries.is_empty());
        }
        assert_eq!(base_layer().info.id, "loog");
        assert_eq!(vim_layer().info.switch.as_deref(), Some("vim"));
        assert!(base_layer().entries.len() > 150);
        assert!(vim_layer().entries.len() > 30);
    }

    #[test]
    fn the_keymap_indexes_every_entry() {
        let keymap = Keymap::new(vec![base_layer(), vim_layer()]);
        let total = base_layer().entries.len() + vim_layer().entries.len();
        assert_eq!(keymap.refs().count(), total);
    }

    #[test]
    fn bad_entries_are_reported_and_skipped() {
        let loaded = user(
            r#"{ "rules": [
                { "scope": "editor", "bind": {
                    "ctrl+q": "editor.undo",
                    "hyper+q": "editor.undo",
                    "ctrl+r": "editor.nope",
                    "ctrl+t": "pane.activate"
                } },
                { "scope": "editor", "when": "editor &&", "bind": { "ctrl+t": "editor.undo" } },
                { "scope": "nowhere", "bind": { "f5": "editor.undo" } },
                { "scope": "editor", "when": "mystery == 1", "bind": { "f5": "editor.undo" } },
                { "bind": { "f5": "editor.undo" } },
                { "scope": "editor", "bind": { "f6": "editor.undo" }, "extra": true },
                { "scope": "editor" },
                { "scope": "editor", "bind": { "f7": "editor.undo" }, "unbind": ["f7", "f8"] }
            ] }"#,
        )
        .unwrap();
        // Bound: ctrl+q, then f7 and the unbinding of f8.
        let keys: Vec<String> = loaded
            .layer
            .entries
            .iter()
            .map(|entry| Keystroke::sequence_notation(&entry.keys))
            .collect();
        // `ctrl+q` is the main modifier everywhere except macOS, where Cmd is.
        let main = if cfg!(target_os = "macos") {
            "ctrl"
        } else {
            "mod"
        };
        assert_eq!(
            keys,
            [format!("{main}+q"), "f7".to_owned(), "f8".to_owned()],
            "{:?}",
            loaded.problems
        );
        assert_eq!(loaded.problems.len(), 9, "{:#?}", loaded.problems);
    }

    #[test]
    fn rules_know_their_position_in_the_file() {
        let loaded = user(
            r#"{ "rules": [
                { "scope": "nowhere", "bind": { "f5": "editor.undo" } },
                { "scope": "editor", "bind": { "f6": "editor.undo" } }
            ] }"#,
        )
        .unwrap();
        assert_eq!(loaded.layer.rules[0].position, 2);
    }

    #[test]
    fn whole_file_failures_are_errors() {
        assert!(user("{").is_err());
        assert!(user("42").is_err());
        assert!(user(r#"{ "rules": 3 }"#).is_err());
        assert!(user(r#"{ "layer": { "id": "x", "title": "X" }, "rules": [] }"#).is_err());
        assert!(load("", Origin::Bundled, &VOCABULARY).is_err());
        assert!(load(r#"{ "rules": [] }"#, Origin::Bundled, &VOCABULARY).is_err());
        assert!(
            load(
                r#"{ "layer": { "id": "x" }, "rules": [] }"#,
                Origin::Bundled,
                &VOCABULARY
            )
            .is_err()
        );
    }

    #[test]
    fn an_old_style_list_is_reported_and_not_read() {
        let error =
            user(r#"[ { "context": "Editor", "bindings": { "ctrl-q": "editor::Undo" } } ]"#)
                .unwrap_err();
        assert!(error.contains("no longer read"), "{error}");
    }

    #[test]
    fn an_empty_file_and_comments_are_an_empty_layer() {
        for source in ["", "   \n", "// only a comment\n"] {
            let loaded = user(source).unwrap();
            assert!(loaded.layer.entries.is_empty() && loaded.problems.is_empty());
        }
    }

    #[test]
    fn a_byte_order_mark_is_ignored() {
        let loaded =
            user("\u{feff}{ \"rules\": [{ \"scope\": \"editor\", \"bind\": { \"ctrl+q\": \"editor.undo\" } }] }")
                .unwrap();
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        assert_eq!(loaded.layer.entries.len(), 1);
    }

    #[test]
    fn the_template_is_valid_and_empty() {
        let loaded = user(USER_TEMPLATE).unwrap();
        assert!(loaded.layer.entries.is_empty() && loaded.problems.is_empty());
        assert_eq!(loaded.layer.info.id, "user");
    }

    #[test]
    fn scope_lists_and_any_are_read() {
        let loaded = user(
            r#"{ "rules": [
                { "scope": ["output", "diff"], "bind": { "f5": "editor.copy" } },
                { "scope": "*", "bind": { "f6": "editor.copy" } },
                { "scope": ["*", "editor"], "bind": { "f7": "editor.copy" } }
            ] }"#,
        )
        .unwrap();
        assert_eq!(loaded.layer.rules.len(), 2);
        assert_eq!(loaded.layer.rules[1].scope, ScopeSpec::Any);
        assert_eq!(loaded.problems.len(), 1);
    }

    #[test]
    fn written_order_inside_a_rule_is_kept() {
        let loaded = user(
            r#"{ "rules": [{ "scope": "editor", "bind": {
                "mod+z": "editor.undo", "mod+shift+z": "editor.redo", "mod+y": "editor.redo"
            } }] }"#,
        )
        .unwrap();
        let actions: Vec<_> = loaded
            .layer
            .entries
            .iter()
            .map(|entry| entry.action.unwrap().name())
            .collect();
        assert_eq!(actions, ["editor.undo", "editor.redo", "editor.redo"]);
        assert_eq!(
            loaded.layer.entries[2].keys,
            Keystroke::parse_sequence("mod+y").unwrap()
        );
    }

    #[test]
    fn a_contributed_file_is_named_by_its_manifest_declares_no_layer_and_reports_bad_entries() {
        let source = r#"{ "rules": [ { "scope": "editor", "bind": {
            "alt+up": "editor.move_line_up", "alt+down": "no.such.action" } } ] }"#;
        let loaded = load_contributed(source, "acme.scheme", "Acme keys", &VOCABULARY).unwrap();
        assert_eq!(loaded.layer.info.id, "ext:acme.scheme");
        assert_eq!(loaded.layer.info.title, "Acme keys");
        assert_eq!(loaded.layer.info.switch, None);
        assert_eq!(
            loaded.layer.entries.len(),
            1,
            "the unknown action is left out"
        );
        assert_eq!(loaded.problems.len(), 1, "{:?}", loaded.problems);

        let header = r#"{ "layer": { "id": "x", "title": "x" }, "rules": [] }"#;
        assert!(load_contributed(header, "acme.scheme", "t", &VOCABULARY).is_err());
        assert!(load_contributed("[]", "acme.scheme", "t", &VOCABULARY).is_err());
    }
}
