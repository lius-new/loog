//! The new engine against what the old key system did (`tests/parity.json`,
//! written once from the old module). The data names actions by their Rust
//! variant, so it does not depend on how ids are spelled, and is only valid on
//! Windows, where the old file's `secondary` is Ctrl.

use std::collections::BTreeMap;

use serde_json::Value;

use super::actions::{ACTIONS, Action};
use super::chord::Keystroke;
use super::focus_path::{ContextFacts, focus_path};
use super::load::base_layer;
use super::rules::{Env, Keymap, Layer, ScopeSpec, Switches};
use super::session::{Step, dispatch, flush};

const PARITY: &str = include_str!("tests/parity.json");

/// Actions given a default key since the baseline was recorded: keys that did
/// nothing then may run these now.
const ADDED: &[&str] = &[
    "CloseAllItems", "CloseAllPanesItems", "FocusFirstPane", "FocusSecondPane", "FocusThirdPane",
    "IndentLines", "InsertLineAbove", "InsertLineBelow", "MarkdownPreviewToSide",
    "OutdentLines", "ReopenClosedItem", "ReplaceInFiles", "SaveWithoutExtensions",
    "SelectAllOccurrences", "SelectLanguage", "SelectLine", "SelectTheme",
    "SearchNext", "SearchPrevious", "ShowOpenTabs",
    "ActivateNextPane", "AddFolder", "ClosePane", "DiffNextChange", "DiffPreviousChange",
    "DiffToggleLayout", "ExplorerCopyPath", "ExplorerCopyRelativePath", "ExplorerNewFile",
    "ExplorerNewFolder", "ExplorerReveal", "ExplorerRevealActive", "FindReplace", "GitDiscard",
    "GitFetch", "GitOpenChanges", "GitPull", "GitPush", "GitStash", "GitSwitchBranch", "GitSwitchRepository",
    "GitToggleAll", "GitToggleFile", "GoToLine", "MoveItemToPaneDown", "MoveItemToPaneLeft",
    "MoveItemToPaneRight", "MoveItemToPaneUp", "NewFile", "OpenExplorer", "OpenExtensions",
    "OpenFile", "OpenFolder", "OpenRecent", "QuickOpen", "Quit", "SaveAll", "SaveAs",
    "TerminalClear", "TerminalClose", "TerminalMaximize", "TerminalNew", "TerminalNext",
    "TerminalPrevious", "TerminalRename", "TerminalSplit", "ToggleMarkdown",
    "ToggleNotifications", "ToggleSource",
];

/// Whether `actual` differs from before only by also offering one of
/// [`ADDED`].
fn only_added(expected: &[Value], actual: &[Value]) -> bool {
    let added = |a: &Value| a.as_str().is_some_and(|a| ADDED.contains(&a));
    expected.iter().zip(actual).all(|(was, is)| {
        let mut is = is.clone();
        if let Some(actions) = is.get_mut("actions").and_then(Value::as_array_mut) {
            actions.retain(|a| !added(a));
            if actions.is_empty() {
                is.as_object_mut().map(|step| step.remove("actions"));
            }
        }
        *was == is
    })
}

/// Keys moved to where VS Code has them, and the actions whose shortcut moved.
const MOVED_KEYS: &[&str] = &[
    "ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6", "ctrl+7", "ctrl+8", "ctrl+9",
    "alt+1", "alt+2", "alt+3", "alt+4", "alt+5", "alt+6", "alt+7", "alt+8", "alt+9",
    "ctrl+shift+h", "alt+f12", "ctrl+alt+enter", "ctrl+k ctrl+j", "f1", "ctrl+j",
];
const MOVED_ACTIONS: &[&str] = &[
    "ActivateItem(0)", "ActivateItem(1)", "ActivateItem(2)", "ActivateItem(3)",
    "ActivateItem(4)", "ActivateItem(5)", "ActivateItem(6)", "ActivateItem(7)",
    "ActivateLastItem", "ToggleGitPanel", "GoToDeclaration", "PeekDefinition",
];

/// Differences the rewrite makes on purpose (docs/architecture/keymap.md,
/// "Intended differences"), by context and sequence.
fn intended(_context: &str, sequence: &str) -> Option<&'static str> {
    if MOVED_KEYS.contains(&sequence) {
        return Some("moved to where VS Code has it");
    }
    None
}

fn surface(name: &str) -> &'static str {
    [
        "editor",
        "markdown",
        "image",
        "preview",
        "diff",
        "settings",
        "keymap",
        "extensions",
        "home",
        "welcome",
        "empty",
    ]
    .into_iter()
    .find(|known| *known == name)
    .unwrap_or_else(|| panic!("surface {name}"))
}

fn facts_from(value: &Value) -> ContextFacts {
    let flag = |name: &str| value[name].as_bool().unwrap_or_else(|| panic!("{name}"));
    ContextFacts {
        input_mode: None,
        navigate: None,
        surface: surface(value["surface"].as_str().unwrap()),
        extension: value["extension"].as_str().map(str::to_owned),
        trust: flag("trust"),
        highlight_menu: flag("highlight_menu"),
        language_services_menu: flag("language_services_menu"),
        close: flag("close"),
        overwrite: flag("overwrite"),
        clone: flag("clone"),
        stash: flag("stash"),
        confirm: flag("confirm"),
        branch: flag("branch"),
        palette: flag("palette"),
        commit: flag("commit"),
        search: flag("search"),
        search_results: flag("search_results"),
        other_input: flag("other_input"),
        terminal: flag("terminal"),
        output_selection: flag("output_selection"),
        editor: flag("editor"),
        menu: flag("menu"),
        popup: flag("popup"),
        snippet: flag("snippet"),
        snippet_choice: flag("snippet_choice"),
        signature: flag("signature"),
        language_peek: flag("language_peek"),
    }
}

/// An old keystroke in the new notation. The old file wrote `shift+[` for a
/// key that is typed as `{`, which could never match; the new notation writes
/// the character.
fn translate_key(old: &str) -> Keystroke {
    let mut parts: Vec<&str> = old.split('+').collect();
    let key = parts.pop().unwrap();
    let shifted = parts.contains(&"shift");
    let key = match (shifted, key) {
        (true, "[") => "{",
        (true, "]") => "}",
        _ => key,
    };
    if shifted && matches!(key, "{" | "}") {
        parts.retain(|part| *part != "shift");
    }
    parts.push(key);
    Keystroke::parse_for(&parts.join("+"), false).unwrap_or_else(|e| panic!("{old}: {e}"))
}

fn translate(old: &str) -> Vec<Keystroke> {
    old.split(' ').map(translate_key).collect()
}

fn text(sequence: &[Keystroke]) -> String {
    sequence
        .iter()
        .map(Keystroke::exact_notation)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The old data's text for keys, normalized through the new notation.
fn normal(old: &str) -> String {
    text(&translate(old))
}

fn names(candidates: &[super::resolve::Candidate]) -> Vec<String> {
    candidates
        .iter()
        .map(|candidate| format!("{:?}", candidate.action))
        .collect()
}

/// A step in the shape the data uses, with keys in the new notation.
fn describe_step(step: &Step) -> Value {
    let mut out = serde_json::Map::new();
    if !step.pending.is_empty() {
        out.insert("pending".into(), text(&step.pending).into());
        if step.pending_has_binding {
            out.insert("pending_has_binding".into(), true.into());
        }
    }
    if !step.candidates.is_empty() {
        out.insert("actions".into(), names(&step.candidates).into());
    }
    if !step.replays.is_empty() {
        out.insert("replay".into(), replays_json(&step.replays));
    }
    Value::Object(out)
}

fn replays_json(replays: &[super::session::Replay]) -> Value {
    Value::Array(
        replays
            .iter()
            .map(|replay| {
                let mut out = serde_json::Map::new();
                out.insert(
                    "key".into(),
                    text(std::slice::from_ref(&replay.keystroke)).into(),
                );
                if !replay.candidates.is_empty() {
                    out.insert("actions".into(), names(&replay.candidates).into());
                }
                Value::Object(out)
            })
            .collect(),
    )
}

/// The expected step from the data, with keys in the new notation.
fn expected_step(old: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for (key, value) in old.as_object().unwrap() {
        match key.as_str() {
            "pending" => {
                out.insert(key.clone(), normal(value.as_str().unwrap()).into());
            }
            "replay" => {
                let replays = value
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|replay| {
                        let mut entry = replay.as_object().unwrap().clone();
                        entry.insert("key".into(), normal(replay["key"].as_str().unwrap()).into());
                        Value::Object(entry)
                    })
                    .collect();
                out.insert(key.clone(), Value::Array(replays));
            }
            // Only the sequence under test, which the caller already knows.
            "key" | "timeout" => {}
            _ => {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(out)
}

fn keymap() -> Keymap {
    Keymap::new(vec![base_layer()])
}

#[test]
fn every_state_and_sequence_behaves_as_before() {
    let data: Value = serde_json::from_str(PARITY).unwrap();
    let keymap = keymap();
    let sequences: Vec<&str> = data["sequences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    let mut mismatches = Vec::new();
    let mut checked = 0usize;
    for context in data["contexts"].as_array().unwrap() {
        let name = context["name"].as_str().unwrap();
        let facts = facts_from(&context["facts"]);
        let path = focus_path(&facts);
        let switches = Switches::new();
        let env = Env {
            path: &path,
            switches: &switches,
        };
        let results = context["results"].as_object().unwrap();
        for (index, old_sequence) in sequences.iter().enumerate() {
            let sequence = translate(old_sequence);
            let mut pending = Vec::new();
            let mut actual = Vec::new();
            for key in &sequence {
                let step = dispatch(&keymap, &env, pending, key.clone());
                pending = step.pending.clone();
                actual.push(describe_step(&step));
            }
            let expected: Vec<Value> = match results.get(&index.to_string()) {
                Some(steps) => steps
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(expected_step)
                    .collect(),
                None => vec![Value::Object(Default::default()); sequence.len()],
            };
            checked += 1;
            if actual != expected && intended(name, old_sequence).is_none() && !only_added(&expected, &actual) {
                mismatches.push(format!(
                    "{name}: {old_sequence}\n  was:  {}\n  is:   {}",
                    serde_json::to_string(&expected).unwrap(),
                    serde_json::to_string(&actual).unwrap(),
                ));
            }
        }
    }
    assert!(checked > 5000, "{checked}");
    assert!(
        mismatches.is_empty(),
        "{} of {checked} differ:\n{}",
        mismatches.len(),
        mismatches
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn labels_show_the_same_shortcuts() {
    let data: Value = serde_json::from_str(PARITY).unwrap();
    let keymap = keymap();
    let mut actions: Vec<Action> = ACTIONS
        .iter()
        .filter(|meta| !meta.takes_argument)
        .map(|meta| Action::from_name(meta.name).unwrap())
        .collect();
    actions.extend((0..9).map(Action::ActivateItem));
    let mut mismatches = Vec::new();
    for context in data["contexts"].as_array().unwrap() {
        let name = context["name"].as_str().unwrap();
        let facts = facts_from(&context["facts"]);
        let path = focus_path(&facts);
        let switches = Switches::new();
        let env = Env {
            path: &path,
            switches: &switches,
        };
        let expected: BTreeMap<String, String> = context["labels"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(action, keys)| (action.clone(), normal(keys.as_str().unwrap())))
            .collect();
        let mut actual: BTreeMap<String, String> = actions
            .iter()
            .filter_map(|&action| {
                keymap
                    .shortcut_for(action, &env)
                    .map(|keys| (format!("{action:?}"), text(keys)))
            })
            .collect();
        actual.retain(|action, _| expected.contains_key(action) || !ADDED.contains(&action.as_str()));
        let mut expected = expected;
        expected.retain(|action, _| !MOVED_ACTIONS.contains(&action.as_str()));
        actual.retain(|action, _| !MOVED_ACTIONS.contains(&action.as_str()));
        if actual != expected {
            let differing: Vec<String> = expected
                .keys()
                .chain(actual.keys())
                .filter(|action| expected.get(*action) != actual.get(*action))
                .map(|action| {
                    format!(
                        "{action}: was {:?}, is {:?}",
                        expected.get(action),
                        actual.get(action)
                    )
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            mismatches.push(format!("{name}: {}", differing.join("; ")));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// `editor::SelectAll` as the old fixtures spell it, in the new id form.
fn new_id(old: &str) -> String {
    let (namespace, name) = old.split_once("::").unwrap();
    let mut snake = String::new();
    for (index, c) in name.chars().enumerate() {
        if c.is_uppercase() && index > 0 {
            snake.push('_');
        }
        snake.extend(c.to_lowercase());
    }
    format!("{namespace}.{snake}")
}

#[test]
fn scripted_sessions_behave_as_before() {
    let data: Value = serde_json::from_str(PARITY).unwrap();
    let contexts: BTreeMap<&str, &Value> = data["contexts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c))
        .collect();
    let default_keymap = keymap();
    let mut mismatches = Vec::new();
    for script in data["scripts"].as_array().unwrap() {
        let title = script["title"].as_str().unwrap();
        let keymap = if script["keymap"].is_string() {
            default_keymap.clone()
        } else {
            let mut layer = Layer::new("fixture", "fixture", None);
            let rule = layer.add_rule(ScopeSpec::named(&["editor"]), None);
            for pair in script["keymap"]["bindings"].as_array().unwrap() {
                let keys = Keystroke::parse_sequence(pair[0].as_str().unwrap()).unwrap();
                let action = Action::from_name(&new_id(pair[1].as_str().unwrap())).unwrap();
                layer.bind(rule, keys, action);
            }
            Keymap::new(vec![layer])
        };
        let facts = facts_from(&contexts[script["context"].as_str().unwrap()]["facts"]);
        let path = focus_path(&facts);
        let switches = Switches::new();
        let env = Env {
            path: &path,
            switches: &switches,
        };
        let mut pending: Vec<Keystroke> = Vec::new();
        let mut actual = Vec::new();
        for step in script["steps"].as_array().unwrap() {
            let step = step.as_str().unwrap();
            if step == "TIMEOUT" {
                let replays = flush(&keymap, &env, std::mem::take(&mut pending));
                actual.push(serde_json::json!({ "replay": replays_json(&replays) }));
            } else {
                let key = Keystroke::parse_for(&step.replace('-', "+"), false).unwrap();
                let result = dispatch(&keymap, &env, std::mem::take(&mut pending), key);
                pending = result.pending.clone();
                actual.push(describe_step(&result));
            }
        }
        let expected: Vec<Value> = script["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|result| {
                let mut step = expected_step(result);
                if result.get("timeout").is_some() {
                    step = serde_json::json!({ "replay": step["replay"].clone() });
                }
                step
            })
            .collect();
        if actual != expected {
            mismatches.push(format!(
                "{title}\n  was: {}\n  is:  {}",
                serde_json::to_string(&expected).unwrap(),
                serde_json::to_string(&actual).unwrap()
            ));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
