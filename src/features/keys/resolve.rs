//! Resolution: which bindings a typed sequence has now, in what order.
//!
//! Candidates are the applicable entries for exactly the typed sequence,
//! ordered by layer height, the rule's depth on the path, the specificity of
//! its condition, then position, and cut at the first unbinding.

use std::collections::HashSet;

use super::actions::Action;
use super::chord::Keystroke;
use super::rules::{EntryRef, Env, Keymap, ScopeSpec};
use super::when::When;

/// A binding that applies, with where it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub action: Action,
    pub at: EntryRef,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolution {
    /// In precedence order; the first is the winner.
    pub candidates: Vec<Candidate>,
    /// A longer binding could still match if more keys were typed.
    pub pending: bool,
}

/// How an applicable entry ranks; the greater wins. The place comes first: a
/// popup's Escape beats an input mode taking Escape back, because the popup is the
/// more specific place. In the same place the upper layer wins, then the more
/// specific condition, then the later entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    scope: usize,
    layer: usize,
    specificity: usize,
    order: usize,
}

impl Keymap {
    fn rank(&self, at: EntryRef, env: &Env) -> Option<Rank> {
        let layer = &self.layers[at.layer];
        if let Some(switch) = &layer.info.switch
            && !env.switches.contains(switch)
        {
            return None;
        }
        let rule = &layer.rules[layer.entries[at.entry].rule];
        let scope = match &rule.scope {
            ScopeSpec::Any => 0,
            ScopeSpec::Names(names) => {
                1 + names
                    .iter()
                    .filter_map(|name| env.path.depth_of(name))
                    .max()?
            }
        };
        if rule.when.as_ref().is_some_and(|when| !when.eval(env.path)) {
            return None;
        }
        Some(Rank {
            layer: at.layer,
            scope,
            specificity: rule.when.as_ref().map_or(0, When::specificity),
            order: at.entry,
        })
    }

    /// The entries whose sequence starts with a key that `typed` could match.
    fn starting_with(&self, typed: &Keystroke) -> Vec<EntryRef> {
        let mut found = self
            .by_first_key
            .get(&typed.key)
            .cloned()
            .unwrap_or_default();
        if let Some(character) = &typed.key_char
            && character != &typed.key
            && let Some(more) = self.by_first_key.get(character)
        {
            found.extend(more);
        }
        found
    }

    fn matches(typed: &[Keystroke], target: &[Keystroke]) -> bool {
        typed
            .iter()
            .zip(target)
            .all(|(typed, target)| typed.matches(target))
    }

    /// The candidates for exactly `typed`.
    fn exact(&self, typed: &[Keystroke], env: &Env) -> Vec<Candidate> {
        let Some(first) = typed.first() else {
            return Vec::new();
        };
        let mut found: Vec<(Rank, EntryRef)> = self
            .starting_with(first)
            .into_iter()
            .filter(|&at| {
                let keys = &self.entry(at).keys;
                keys.len() == typed.len() && Self::matches(typed, keys)
            })
            .filter_map(|at| self.rank(at, env).map(|rank| (rank, at)))
            .collect();
        found.sort_by_key(|b| std::cmp::Reverse(b.0));
        let mut candidates = Vec::new();
        for (_, at) in found {
            match self.entry(at).action {
                Some(action) => candidates.push(Candidate { action, at }),
                None => break,
            }
        }
        candidates
    }

    /// Candidates for `typed`, and whether it is a prefix of a longer sequence
    /// that would have candidates.
    pub fn resolve(&self, typed: &[Keystroke], env: &Env) -> Resolution {
        let candidates = self.exact(typed, env);
        let Some(first) = typed.first() else {
            return Resolution {
                candidates,
                pending: false,
            };
        };
        let mut longer: HashSet<&[Keystroke]> = HashSet::new();
        for at in self.starting_with(first) {
            let keys = self.entry(at).keys.as_slice();
            if keys.len() > typed.len() && Self::matches(typed, keys) {
                longer.insert(keys);
            }
        }
        let pending = longer
            .into_iter()
            .any(|target| !self.exact(target, env).is_empty());
        Resolution {
            candidates,
            pending,
        }
    }

    /// The keys to show next to `action`: of its bindings that currently make
    /// it the first candidate, the last in layer and file order.
    pub fn shortcut_for(&self, action: Action, env: &Env) -> Option<&[Keystroke]> {
        self.by_action.get(&action)?.iter().rev().find_map(|&at| {
            let keys = self.entry(at).keys.as_slice();
            self.rank(at, env)?;
            let winner = self
                .exact(keys, env)
                .first()
                .map(|candidate| candidate.action);
            (winner == Some(action)).then_some(keys)
        })
    }

    /// A line saying where a candidate came from, for traces.
    pub fn describe(&self, candidate: &Candidate) -> String {
        let layer = &self.layers[candidate.at.layer];
        let entry = &layer.entries[candidate.at.entry];
        format!(
            "{} (layer {}, rule {}) {}",
            candidate.action.name(),
            layer.info.id,
            layer.rules[entry.rule].position,
            Keystroke::sequence_notation(&entry.keys),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keys::rules::test_support::*;
    use crate::features::keys::rules::{Keymap, Switches};

    fn env<'a>(
        path: &'a crate::features::keys::scope::FocusPath,
        switches: &'a Switches,
    ) -> Env<'a> {
        Env { path, switches }
    }

    fn winner(keymap: &Keymap, typed: &str, scopes: &[&str]) -> Option<&'static str> {
        let switches = Switches::new();
        let path = path(scopes);
        keymap
            .resolve(&keys(typed), &env(&path, &switches))
            .candidates
            .first()
            .map(|candidate| candidate.action.name())
    }

    #[test]
    fn deeper_scopes_win_and_later_entries_win_in_a_rule() {
        let keymap = Keymap::new(vec![layer(
            "base",
            None,
            &[
                (
                    "workspace",
                    None,
                    &[("ctrl+s", "workspace.open_search")],
                    &[],
                ),
                (
                    "editor",
                    None,
                    &[
                        ("ctrl+s", "editor.save"),
                        ("ctrl+y", "editor.undo"),
                        ("ctrl+z", "editor.undo"),
                    ],
                    &[],
                ),
            ],
        )]);
        assert_eq!(
            winner(&keymap, "ctrl+s", &["workspace", "editor"]),
            Some("editor.save")
        );
        assert_eq!(
            winner(&keymap, "ctrl+s", &["workspace"]),
            Some("workspace.open_search")
        );
        assert_eq!(
            winner(&keymap, "ctrl+s", &["workspace", "terminal"]),
            Some("workspace.open_search")
        );
        assert_eq!(winner(&keymap, "ctrl+q", &["workspace", "editor"]), None);
    }

    #[test]
    fn an_unbinding_ends_the_candidate_list() {
        let keymap = Keymap::new(vec![layer(
            "base",
            None,
            &[
                (
                    "workspace",
                    None,
                    &[("escape", "workspace.close_overlay")],
                    &[],
                ),
                ("terminal", None, &[], &["escape"]),
            ],
        )]);
        assert_eq!(winner(&keymap, "escape", &["workspace", "terminal"]), None);
        assert_eq!(
            winner(&keymap, "escape", &["workspace"]),
            Some("workspace.close_overlay")
        );
    }

    #[test]
    fn in_the_same_place_the_upper_layer_wins() {
        let keymap = Keymap::new(vec![
            layer(
                "base",
                None,
                &[(
                    "editor",
                    None,
                    &[("ctrl+d", "editor.select_next_occurrence")],
                    &[],
                )],
            ),
            layer("modal", Some("modal"), &[("modal", None, &[], &["ctrl+d"])]),
            layer(
                "user",
                None,
                &[("modal", None, &[("ctrl+d", "editor.find")], &[])],
            ),
        ]);
        let mut switches = Switches::new();
        switches.insert("modal".to_owned());
        let path = path(&["workspace", "editor", "modal"]);
        let first = |keymap: &Keymap, switches: &Switches| {
            keymap
                .resolve(&keys("ctrl+d"), &env(&path, switches))
                .candidates
                .first()
                .map(|c| c.action.name())
        };
        // The user's rule is in the same scope, above the switched layer: it wins.
        assert_eq!(first(&keymap, &switches), Some("editor.find"));
        // Without it, the switched layer takes the key back from the base.
        let without_user = Keymap::new(keymap.layers()[..2].to_vec());
        assert_eq!(first(&without_user, &switches), None);
        // With its switch off the layer does not apply.
        assert_eq!(
            first(&without_user, &Switches::new()),
            Some("editor.select_next_occurrence")
        );
    }

    #[test]
    fn the_more_specific_place_wins_over_a_higher_layer() {
        let keymap = Keymap::new(vec![
            layer(
                "base",
                None,
                &[("popup", None, &[("escape", "menu.cancel")], &[])],
            ),
            layer("modal", Some("modal"), &[("modal", None, &[], &["escape"])]),
            layer(
                "user",
                None,
                &[(
                    "workspace",
                    None,
                    &[("escape", "workspace.close_overlay")],
                    &[],
                )],
            ),
        ]);
        let mut switches = Switches::new();
        switches.insert("modal".to_owned());
        let first = |scopes: &[&str]| {
            let path = path(scopes);
            keymap
                .resolve(&keys("escape"), &env(&path, &switches))
                .candidates
                .first()
                .map(|c| c.action.name())
        };
        // The popup is deeper than the modal scope: its Escape stays.
        assert_eq!(
            first(&["workspace", "editor", "modal", "popup"]),
            Some("menu.cancel")
        );
        // It is deeper than the user's workspace rule: the key is taken back.
        assert_eq!(first(&["workspace", "editor", "modal"]), None);
        assert_eq!(
            first(&["workspace", "terminal"]),
            Some("workspace.close_overlay")
        );
    }

    #[test]
    fn a_condition_beats_none_in_either_order() {
        for reversed in [false, true] {
            let mut rules: Vec<RuleSpec> = vec![
                ("editor", None, &[("a", "editor.undo")], &[]),
                (
                    "editor",
                    Some("editor.extension == rs"),
                    &[("a", "editor.redo")],
                    &[],
                ),
            ];
            if reversed {
                rules.reverse();
            }
            let keymap = Keymap::new(vec![layer("base", None, &rules)]);
            let switches = Switches::new();
            let mut path = path(&["workspace"]);
            path.push(crate::features::keys::scope::Scope::new("editor").with("extension", "rs"));
            let first = keymap
                .resolve(&keys("a"), &env(&path, &switches))
                .candidates[0]
                .action
                .name();
            assert_eq!(first, "editor.redo", "reversed={reversed}");
        }
    }

    #[test]
    fn any_scope_reaches_dialogs_at_the_lowest_depth() {
        let keymap = Keymap::new(vec![layer(
            "base",
            None,
            &[
                ("*", None, &[("f1", "workspace.open_settings")], &[]),
                ("workspace", None, &[("f1", "workspace.open_keymap")], &[]),
                ("dialog", None, &[("enter", "dialog.confirm")], &[]),
            ],
        )]);
        assert_eq!(
            winner(&keymap, "f1", &["dialog", "trust_prompt"]),
            Some("workspace.open_settings")
        );
        assert_eq!(
            winner(&keymap, "f1", &["workspace"]),
            Some("workspace.open_keymap")
        );
        assert_eq!(
            winner(&keymap, "enter", &["dialog", "trust_prompt"]),
            Some("dialog.confirm")
        );
        assert_eq!(winner(&keymap, "enter", &["workspace"]), None);
    }

    #[test]
    fn a_scope_list_uses_the_deepest_scope_present() {
        let keymap = Keymap::new(vec![layer(
            "base",
            None,
            &[
                ("output,diff", None, &[("ctrl+c", "editor.copy")], &[]),
                (
                    "workspace",
                    None,
                    &[("ctrl+c", "workspace.open_search")],
                    &[],
                ),
            ],
        )]);
        assert_eq!(
            winner(&keymap, "ctrl+c", &["workspace", "diff"]),
            Some("editor.copy")
        );
        assert_eq!(
            winner(&keymap, "ctrl+c", &["workspace", "output"]),
            Some("editor.copy")
        );
        assert_eq!(
            winner(&keymap, "ctrl+c", &["workspace", "editor"]),
            Some("workspace.open_search")
        );
    }

    #[test]
    fn candidates_keep_fallbacks_in_order() {
        let keymap = Keymap::new(vec![layer(
            "base",
            None,
            &[
                ("workspace", None, &[("down", "editor.move_down")], &[]),
                ("popup", None, &[("down", "menu.select_next")], &[]),
            ],
        )]);
        let switches = Switches::new();
        let path = path(&["workspace", "editor", "popup"]);
        let names: Vec<_> = keymap
            .resolve(&keys("down"), &env(&path, &switches))
            .candidates
            .iter()
            .map(|c| c.action.name())
            .collect();
        assert_eq!(names, ["menu.select_next", "editor.move_down"]);
    }

    #[test]
    fn a_prefix_waits_only_for_continuations_that_can_run() {
        let keymap = Keymap::new(vec![layer(
            "base",
            None,
            &[
                (
                    "workspace",
                    None,
                    &[
                        ("ctrl+k ctrl+s", "workspace.open_keymap"),
                        ("ctrl+k left", "pane.split_left"),
                    ],
                    &[],
                ),
                ("terminal", None, &[], &["ctrl+k ctrl+s", "ctrl+k left"]),
            ],
        )]);
        let switches = Switches::new();
        let pending = |scopes: &[&str]| {
            let path = path(scopes);
            keymap
                .resolve(&keys("ctrl+k"), &env(&path, &switches))
                .pending
        };
        assert!(pending(&["workspace"]));
        assert!(!pending(&["workspace", "terminal"]));
    }

    #[test]
    fn altgr_characters_find_bare_bindings() {
        let keymap = Keymap::new(vec![layer(
            "base",
            None,
            &[("workspace", None, &[("@", "workspace.open_search")], &[])],
        )]);
        let switches = Switches::new();
        let path = path(&["workspace"]);
        let typed = Keystroke::from_key(
            crate::features::keys::chord::KeyInput::Character("@"),
            crate::features::keys::chord::Modifiers {
                ctrl: true,
                alt: true,
                shift: false,
                meta: false,
            },
        )
        .unwrap();
        let resolution = keymap.resolve(&[typed], &env(&path, &switches));
        assert_eq!(resolution.candidates.len(), 1);
    }

    #[test]
    fn shortcut_for_shows_the_last_binding_that_runs_the_action() {
        let keymap = Keymap::new(vec![
            layer(
                "base",
                None,
                &[(
                    "editor",
                    None,
                    &[("ctrl+shift+z", "editor.redo"), ("ctrl+y", "editor.redo")],
                    &[],
                )],
            ),
            layer(
                "user",
                None,
                &[("editor", None, &[("ctrl+u", "editor.redo")], &["ctrl+y"])],
            ),
        ]);
        let switches = Switches::new();
        let path = path(&["workspace", "editor"]);
        let env = env(&path, &switches);
        let shown = keymap.shortcut_for(action("editor.redo"), &env).unwrap();
        assert_eq!(shown, keys("ctrl+u").as_slice());
        let base_only = Keymap::new(keymap.layers()[..1].to_vec());
        let shown = base_only.shortcut_for(action("editor.redo"), &env).unwrap();
        assert_eq!(shown, keys("ctrl+y").as_slice());
        assert!(
            base_only
                .shortcut_for(action("editor.undo"), &env)
                .is_none()
        );
    }

    #[test]
    fn listing_hides_what_an_unbinding_covers() {
        let keymap = Keymap::new(vec![
            layer(
                "base",
                None,
                &[
                    (
                        "editor",
                        None,
                        &[("ctrl+y", "editor.redo"), ("ctrl+z", "editor.undo")],
                        &[],
                    ),
                    ("terminal", None, &[("ctrl+y", "terminal.paste")], &[]),
                ],
            ),
            layer("modal", Some("modal"), &[("modal", None, &[], &["ctrl+z"])]),
            layer("user", None, &[("editor", None, &[], &["ctrl+y"])]),
        ]);
        let listed: Vec<_> = keymap
            .listed()
            .into_iter()
            .map(|at| keymap.entry(at).action.unwrap().name())
            .collect();
        // The user's unbinding covers the editor's binding but not the terminal's,
        // and the other unbinding applies in a narrower scope than the binding.
        assert_eq!(listed, ["editor.undo", "terminal.paste"]);
    }
}
