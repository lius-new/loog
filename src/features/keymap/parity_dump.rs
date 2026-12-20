//! TEMPORARY. Writes `src/features/keys/tests/parity.json`: what the current key
//! system does, as data, for the rewrite to reproduce (docs/architecture/keymap.md,
//! "Parity harness"). Delete this file, and its `mod` line, together with the
//! module that it tests. Run with:
//!
//! `cargo test --bin Loog parity_dump -- --ignored`

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Value, json};

use super::action::{ACTIONS, Action};
use super::bindings::{Binding, Keymap};
use super::context_stack::{ContextFacts, context_stack};
use super::dispatcher::{DispatchResult, Replay, dispatch_key, flush};
use super::keymap_file::{default_keymap, defaults};
use super::keystroke::Keystroke;

fn chord(keystroke: &Keystroke) -> String {
    let mut parts = Vec::new();
    if keystroke.modifiers.ctrl {
        parts.push("ctrl".to_owned());
    }
    if keystroke.modifiers.alt {
        parts.push("alt".to_owned());
    }
    if keystroke.modifiers.shift {
        parts.push("shift".to_owned());
    }
    if keystroke.modifiers.platform {
        parts.push("meta".to_owned());
    }
    parts.push(if keystroke.key == "+" {
        "plus".to_owned()
    } else {
        keystroke.key.clone()
    });
    parts.join("+")
}

fn sequence_text(sequence: &[Keystroke]) -> String {
    sequence.iter().map(chord).collect::<Vec<_>>().join(" ")
}

fn actions_json(actions: &[Action]) -> Vec<String> {
    actions.iter().map(|action| format!("{action:?}")).collect()
}

fn replay_json(replay: &Replay) -> Value {
    let mut entry = json!({ "key": chord(&replay.keystroke) });
    if !replay.actions.is_empty() {
        entry["actions"] = json!(actions_json(&replay.actions));
    }
    entry
}

/// One dispatch step. Empty fields are left out; an empty object is "unclaimed".
fn step_json(result: &DispatchResult) -> Value {
    let mut step = serde_json::Map::new();
    if !result.pending.is_empty() {
        step.insert("pending".into(), json!(sequence_text(&result.pending)));
        if result.pending_has_binding {
            step.insert("pending_has_binding".into(), json!(true));
        }
    }
    if !result.actions.is_empty() {
        step.insert("actions".into(), json!(actions_json(&result.actions)));
    }
    if !result.replay.is_empty() {
        step.insert(
            "replay".into(),
            Value::Array(result.replay.iter().map(replay_json).collect()),
        );
    }
    Value::Object(step)
}

fn is_unclaimed(step: &Value) -> bool {
    step.as_object().is_some_and(serde_json::Map::is_empty)
}

fn base() -> ContextFacts {
    ContextFacts {
        surface: "editor",
        extension: None,
        vim_mode: "normal",
        trust: false,
        highlight_menu: false,
        language_services_menu: false,
        close: false,
        overwrite: false,
        clone: false,
        stash: false,
        confirm: false,
        branch: false,
        palette: false,
        commit: false,
        search: false,
        search_results: false,
        other_input: false,
        terminal: false,
        output_selection: false,
        editor: false,
        vim_active: false,
        menu: false,
        popup: false,
        snippet: false,
        snippet_choice: false,
        signature: false,
        language_peek: false,
    }
}

fn facts_json(facts: &ContextFacts) -> Value {
    json!({
        "surface": facts.surface,
        "extension": facts.extension,
        "vim_mode": facts.vim_mode,
        "trust": facts.trust,
        "highlight_menu": facts.highlight_menu,
        "language_services_menu": facts.language_services_menu,
        "close": facts.close,
        "overwrite": facts.overwrite,
        "clone": facts.clone,
        "stash": facts.stash,
        "confirm": facts.confirm,
        "branch": facts.branch,
        "palette": facts.palette,
        "commit": facts.commit,
        "search": facts.search,
        "search_results": facts.search_results,
        "other_input": facts.other_input,
        "terminal": facts.terminal,
        "output_selection": facts.output_selection,
        "editor": facts.editor,
        "vim_active": facts.vim_active,
        "menu": facts.menu,
        "popup": facts.popup,
        "snippet": facts.snippet,
        "snippet_choice": facts.snippet_choice,
        "signature": facts.signature,
        "language_peek": facts.language_peek,
    })
}

/// The application states worth covering: every scope combination that exists.
fn fact_sets() -> Vec<(String, ContextFacts)> {
    let mut sets: Vec<(String, ContextFacts)> = Vec::new();
    let mut add = |name: &str, edit: &dyn Fn(&mut ContextFacts)| {
        let mut facts = base();
        edit(&mut facts);
        sets.push((name.to_owned(), facts));
    };

    // Nothing focused, on each page.
    for surface in [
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
    ] {
        add(&format!("workspace.{surface}"), &|f| f.surface = surface);
    }

    // Text fields and lists that own the keyboard.
    add("input.text", &|f| f.other_input = true);
    add("input.commit_message", &|f| f.commit = true);
    add("input.search_query", &|f| f.search = true);
    add("input.search_results", &|f| {
        f.search = true;
        f.search_results = true;
    });
    add("terminal", &|f| f.terminal = true);
    add("output", &|f| f.output_selection = true);
    add("markdown", &|f| {
        f.surface = "markdown";
        f.editor = true;
    });
    add("diff", &|f| {
        f.surface = "diff";
        f.editor = true;
    });
    add("preview", &|f| {
        f.surface = "preview";
        f.editor = true;
    });

    // The editor, without and with Vim, and with each overlay.
    add("editor", &|f| f.editor = true);
    add("editor.rs", &|f| {
        f.editor = true;
        f.extension = Some("rs".to_owned());
    });
    for mode in ["normal", "visual", "insert", "replace"] {
        add(&format!("editor.vim_{mode}"), &|f| {
            f.editor = true;
            f.vim_active = true;
            f.vim_mode = mode;
        });
    }
    add("editor.snippet", &|f| {
        f.editor = true;
        f.snippet = true;
    });
    add("editor.snippet_choice", &|f| {
        f.editor = true;
        f.snippet_choice = true;
    });
    add("editor.signature_help", &|f| {
        f.editor = true;
        f.signature = true;
    });
    add("editor.language_peek", &|f| {
        f.editor = true;
        f.language_peek = true;
    });
    add("editor.popup", &|f| {
        f.editor = true;
        f.popup = true;
    });
    add("editor.all_overlays", &|f| {
        f.editor = true;
        f.snippet = true;
        f.snippet_choice = true;
        f.signature = true;
        f.language_peek = true;
        f.popup = true;
    });
    for mode in ["normal", "insert"] {
        add(&format!("editor.vim_{mode}.popup"), &|f| {
            f.editor = true;
            f.vim_active = true;
            f.vim_mode = mode;
            f.popup = true;
        });
        add(&format!("editor.vim_{mode}.snippet"), &|f| {
            f.editor = true;
            f.vim_active = true;
            f.vim_mode = mode;
            f.snippet = true;
        });
    }
    // Vim is on but the editor is not focused: Vim has no node.
    add("workspace.vim_active_unfocused", &|f| f.vim_active = true);

    // A menu is the deepest node, after any focus owner.
    add("menu.workspace", &|f| f.menu = true);
    add("menu.editor", &|f| {
        f.editor = true;
        f.menu = true;
    });
    add("menu.editor.vim_normal", &|f| {
        f.editor = true;
        f.vim_active = true;
        f.menu = true;
    });
    add("menu.terminal", &|f| {
        f.terminal = true;
        f.menu = true;
    });
    add("menu.input", &|f| {
        f.other_input = true;
        f.menu = true;
    });

    // Modal dialogs and panels are roots of their own.
    add("dialog.trust_prompt", &|f| f.trust = true);
    add("dialog.close_confirmation", &|f| f.close = true);
    add("dialog.overwrite_confirmation", &|f| f.overwrite = true);
    add("dialog.clone_repository", &|f| f.clone = true);
    add("dialog.stash_switch", &|f| f.stash = true);
    add("dialog.git_confirm", &|f| f.confirm = true);
    add("dialog.highlight_menu", &|f| f.highlight_menu = true);
    add("dialog.language_services_menu", &|f| {
        f.language_services_menu = true;
    });
    add("dialog.command_palette", &|f| f.palette = true);
    add("dialog.branch_picker", &|f| f.branch = true);
    // The first dialog wins, and a dialog hides the focus owner and any menu.
    add("dialog.trust_prompt.over_editor_menu", &|f| {
        f.trust = true;
        f.editor = true;
        f.menu = true;
    });
    add("dialog.close_confirmation.over_terminal", &|f| {
        f.close = true;
        f.terminal = true;
    });
    add("dialog.trust_and_close", &|f| {
        f.trust = true;
        f.close = true;
    });
    add("dialog.command_palette.over_vim_editor", &|f| {
        f.palette = true;
        f.editor = true;
        f.vim_active = true;
    });
    sets
}

/// Every sequence the default keymap binds, every prefix of one, and keys that
/// nothing binds; plus each prefix followed by a key that does not continue it.
fn sequences() -> Vec<Vec<Keystroke>> {
    let mut seen: BTreeMap<String, Vec<Keystroke>> = BTreeMap::new();
    let mut put = |sequence: Vec<Keystroke>| {
        seen.entry(sequence_text(&sequence)).or_insert(sequence);
    };
    let probes: Vec<Keystroke> = [
        "a",
        "j",
        "x",
        "space",
        "shift-a",
        "ctrl-g",
        "alt-x",
        "ctrl-shift-x",
        "f1",
        "escape",
    ]
    .iter()
    .map(|source| Keystroke::parse(source).expect("probe parses"))
    .collect();
    for probe in &probes {
        put(vec![probe.clone()]);
    }
    let escape = Keystroke::parse("escape").expect("escape parses");
    let other = Keystroke::parse("x").expect("x parses");
    for binding in defaults() {
        let keys = &binding.keystrokes;
        for end in 1..=keys.len() {
            put(keys[..end].to_vec());
        }
        for end in 1..keys.len() {
            for extra in [&other, &escape] {
                let mut sequence = keys[..end].to_vec();
                sequence.push(extra.clone());
                put(sequence);
            }
        }
    }
    seen.into_values().collect()
}

fn run_sequence(keymap: &Keymap, stack: &[super::context::KeyContext], sequence: &[Keystroke]) -> Vec<Value> {
    let mut pending = Vec::new();
    let mut steps = Vec::new();
    for key in sequence {
        let result = dispatch_key(keymap, pending, key.clone(), stack);
        pending = result.pending.clone();
        steps.push(step_json(&result));
    }
    steps
}

/// One scripted session: keys and timeouts, as the application would see them.
enum Step {
    Key(&'static str),
    Timeout,
}

use Step::{Key, Timeout};

fn run_script(
    keymap: &Keymap,
    stack: &[super::context::KeyContext],
    steps: &[Step],
) -> Vec<Value> {
    let mut pending: Vec<Keystroke> = Vec::new();
    let mut out = Vec::new();
    for step in steps {
        match step {
            Key(source) => {
                let key = Keystroke::parse(source).expect("script key parses");
                let result = dispatch_key(keymap, std::mem::take(&mut pending), key, stack);
                pending = result.pending.clone();
                let mut value = step_json(&result);
                value["key"] = json!(source);
                out.push(value);
            }
            Timeout => {
                let replays = flush(keymap, std::mem::take(&mut pending), stack);
                out.push(json!({
                    "timeout": true,
                    "replay": replays.iter().map(replay_json).collect::<Vec<_>>(),
                }));
            }
        }
    }
    out
}

fn labels(keymap: &Keymap, stack: &[super::context::KeyContext]) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    let mut candidates: Vec<Action> = ACTIONS
        .iter()
        .filter(|meta| !meta.takes_argument)
        .filter_map(|meta| Action::from_name(meta.name).ok())
        .collect();
    candidates.extend((0..9).map(Action::ActivateItem));
    for action in candidates {
        if let Some(binding) = keymap.binding_for_action(action, stack) {
            labels.insert(format!("{action:?}"), sequence_text(&binding.keystrokes));
        }
    }
    labels
}

fn fixture(bindings: &[(&str, &str)]) -> Keymap {
    Keymap::new(bindings.iter().map(|(keys, action)| {
        Binding::new(
            keys,
            Action::from_name(action).expect("fixture action exists"),
            Some("Editor"),
        )
    }))
}

#[test]
#[ignore = "writes src/features/keys/tests/parity.json; run on demand"]
fn parity_dump() {
    let keymap = default_keymap();
    let sets = fact_sets();
    let sequences = sequences();
    let sequence_names: Vec<String> = sequences.iter().map(|s| sequence_text(s)).collect();

    let mut out = String::new();
    out.push_str("{\n\"format\": 1,\n");
    out.push_str("\"os\": \"windows\",\n");
    out.push_str(
        "\"note\": \"Generated from the old key system. `secondary` is ctrl on Windows, so \
         the data is only valid there. A step with no fields is unclaimed.\",\n",
    );
    let _ = writeln!(out, "\"sequences\": {},", serde_json::to_string(&sequence_names).unwrap());

    out.push_str("\"contexts\": [\n");
    let mut context_lines = Vec::new();
    let mut claimed_rows = 0usize;
    for (name, facts) in &sets {
        let stack = context_stack(facts);
        let mut results: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for (index, sequence) in sequences.iter().enumerate() {
            let steps = run_sequence(&keymap, &stack, sequence);
            if steps.iter().all(is_unclaimed) {
                continue;
            }
            claimed_rows += 1;
            results.insert(index.to_string(), steps);
        }
        let entry = json!({
            "name": name,
            "facts": facts_json(facts),
            "stack": super::context_stack::describe(&stack),
            "results": results,
            "labels": labels(&keymap, &stack),
        });
        context_lines.push(serde_json::to_string(&entry).unwrap());
    }
    out.push_str(&context_lines.join(",\n"));
    out.push_str("\n],\n");

    // Scripted sessions on the default keymap.
    let editor = "editor";
    let default_scripts: Vec<(&str, &str, Vec<Step>)> = vec![
        ("prefix then timeout", "workspace.home", vec![Key("ctrl-k"), Timeout]),
        ("prefix then its second key", "workspace.home", vec![Key("ctrl-k"), Key("ctrl-s")]),
        ("prefix then a key that does not continue it", "workspace.home", vec![Key("ctrl-k"), Key("x")]),
        (
            "two sequences in a row",
            "workspace.home",
            vec![Key("ctrl-k"), Key("left"), Key("ctrl-k"), Key("right")],
        ),
        ("prefix twice", editor, vec![Key("ctrl-k"), Key("ctrl-k"), Key("ctrl-s")]),
        ("terminal hands the prefix over at once", "terminal", vec![Key("ctrl-k"), Key("left")]),
        ("terminal prefix then timeout", "terminal", vec![Key("ctrl-k"), Timeout]),
        ("editor fold sequence", editor, vec![Key("ctrl-k"), Key("ctrl-0")]),
        ("editor sequence then escape", editor, vec![Key("ctrl-k"), Key("escape")]),
        ("vim normal sequence", "editor.vim_normal", vec![Key("ctrl-k"), Key("ctrl-s")]),
        ("plain key after a timeout", editor, vec![Key("ctrl-k"), Timeout, Key("ctrl-s")]),
    ];
    let mut script_lines = Vec::new();
    for (title, set, steps) in &default_scripts {
        let facts = &sets.iter().find(|(name, _)| name == set).expect("set exists").1;
        let stack = context_stack(facts);
        script_lines.push(
            serde_json::to_string(&json!({
                "title": title,
                "keymap": "default",
                "context": set,
                "steps": steps.iter().map(|s| match s { Key(k) => json!(k), Timeout => json!("TIMEOUT") }).collect::<Vec<_>>(),
                "results": run_script(&keymap, &stack, steps),
            }))
            .unwrap(),
        );
    }

    // Prefix and replay rules, on small keymaps whose bindings are written out.
    let editor_facts = &sets.iter().find(|(name, _)| name == "editor").unwrap().1;
    let editor_stack = context_stack(editor_facts);
    let fixtures: Vec<(&str, Vec<(&str, &str)>, Vec<(&str, Vec<Step>)>)> = vec![
        (
            "a and a b",
            vec![("a", "editor::Undo"), ("a b", "editor::Redo")],
            vec![
                ("a, timeout", vec![Key("a"), Timeout]),
                ("a then c", vec![Key("a"), Key("c")]),
                ("a b", vec![Key("a"), Key("b")]),
                ("a b, timeout", vec![Key("a"), Key("b"), Timeout]),
                ("c alone", vec![Key("c")]),
            ],
        ),
        (
            "a, a b and a b c",
            vec![
                ("a", "editor::Undo"),
                ("a b", "editor::Redo"),
                ("a b c", "editor::SelectAll"),
            ],
            vec![
                ("a b x", vec![Key("a"), Key("b"), Key("x")]),
                ("a b c", vec![Key("a"), Key("b"), Key("c")]),
                ("a b, timeout", vec![Key("a"), Key("b"), Timeout]),
                ("a, timeout", vec![Key("a"), Timeout]),
                ("a b x, timeout", vec![Key("a"), Key("b"), Key("x"), Timeout]),
                ("a x b", vec![Key("a"), Key("x"), Key("b")]),
            ],
        ),
        (
            "only a b",
            vec![("a b", "editor::Redo")],
            vec![
                ("a, timeout", vec![Key("a"), Timeout]),
                ("a then c", vec![Key("a"), Key("c")]),
                ("a a b", vec![Key("a"), Key("a"), Key("b")]),
            ],
        ),
    ];
    for (title, bindings, scripts) in &fixtures {
        let fixture_keymap = fixture(bindings);
        for (script_title, steps) in scripts {
            script_lines.push(
                serde_json::to_string(&json!({
                    "title": format!("{title}: {script_title}"),
                    "keymap": {
                        "scope": "Editor",
                        "bindings": bindings.iter().map(|(keys, action)| json!([keys, action])).collect::<Vec<_>>(),
                    },
                    "context": "editor",
                    "steps": steps.iter().map(|s| match s { Key(k) => json!(k), Timeout => json!("TIMEOUT") }).collect::<Vec<_>>(),
                    "results": run_script(&fixture_keymap, &editor_stack, steps),
                }))
                .unwrap(),
            );
        }
    }
    out.push_str("\"scripts\": [\n");
    out.push_str(&script_lines.join(",\n"));
    out.push_str("\n]\n}\n");

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/features/keys/tests/parity.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &out).unwrap();
    // Sanity: the file must be valid JSON.
    let parsed: Value = serde_json::from_str(&out).expect("parity data is valid JSON");
    let distinct: BTreeSet<_> = sets.iter().map(|(name, _)| name).collect();
    assert_eq!(distinct.len(), sets.len(), "fact set names are unique");
    println!(
        "parity: {} contexts, {} sequences, {} claimed rows, {} scripts, {} bytes",
        sets.len(),
        sequence_names.len(),
        claimed_rows,
        parsed["scripts"].as_array().map_or(0, Vec::len),
        out.len()
    );
}
