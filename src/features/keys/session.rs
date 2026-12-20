//! Dispatch: the state machine that turns typed keys into actions.
//!
//! One session per window holds the one pending sequence. It does no timing and
//! touches no window: the application passes the time, the focus path and the
//! switches in, and owns the timer, using the generation counter to tell a
//! late timer that the sequence it was set for is gone.

use std::time::Duration;

use super::chord::Keystroke;
use super::resolve::Candidate;
use super::rules::{Env, Keymap, Switches};
use super::scope::FocusPath;

/// How long a pending sequence waits for its next keystroke.
pub const PENDING_TIMEOUT: Duration = Duration::from_millis(1000);

/// A keystroke from an abandoned sequence, to act on before the current one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replay {
    pub keystroke: Keystroke,
    /// The bindings for the sequence that ended at this keystroke. None means
    /// the keystroke goes on as the key that was typed.
    pub candidates: Vec<Candidate>,
}

/// What one key press did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Keystrokes still waiting for their next one. Not empty means the
    /// current key was taken as part of a sequence.
    pub pending: Vec<Keystroke>,
    /// The pending keystrokes alone are already bound: they run on timeout.
    pub pending_has_binding: bool,
    /// Bindings for the current key, in precedence order.
    pub candidates: Vec<Candidate>,
    /// Earlier keystrokes to act on, in order, before the current one.
    pub replays: Vec<Replay>,
}

impl Step {
    /// Nothing claimed the key: it belongs to the focused element.
    pub fn is_unclaimed(&self) -> bool {
        self.pending.is_empty() && self.candidates.is_empty()
    }
}

/// The longest bound prefix of `input` as one replay (the first key when none is
/// bound), and the keys left after it.
fn take_prefix(keymap: &Keymap, env: &Env, mut input: Vec<Keystroke>) -> (Vec<Keystroke>, Replay) {
    for last in (0..input.len()).rev() {
        let candidates = keymap.resolve(&input[..=last], env).candidates;
        if !candidates.is_empty() {
            let keystroke = input
                .drain(..=last)
                .next_back()
                .expect("a prefix is not empty");
            return (
                input,
                Replay {
                    keystroke,
                    candidates,
                },
            );
        }
    }
    let keystroke = input.remove(0);
    (
        input,
        Replay {
            keystroke,
            candidates: Vec::new(),
        },
    )
}

/// Process `key` after the `pending` keystrokes.
pub fn dispatch(keymap: &Keymap, env: &Env, pending: Vec<Keystroke>, key: Keystroke) -> Step {
    let mut replays = Vec::new();
    let mut typed = pending;
    typed.push(key);
    loop {
        let resolution = keymap.resolve(&typed, env);
        if resolution.pending {
            return Step {
                pending_has_binding: !resolution.candidates.is_empty(),
                pending: typed,
                candidates: Vec::new(),
                replays,
            };
        }
        if !resolution.candidates.is_empty() {
            return Step {
                candidates: resolution.candidates,
                replays,
                ..Step::default()
            };
        }
        if typed.len() == 1 {
            return Step {
                replays,
                ..Step::default()
            };
        }
        // The sequence did not lead anywhere: act on what came before this key,
        // then start again with the key alone.
        let last = typed.pop().expect("a sequence is not empty");
        let (rest, replay) = take_prefix(keymap, env, typed);
        replays.push(replay);
        typed = rest;
        typed.push(last);
    }
}

/// Resolve a pending sequence that ended without another key.
pub fn flush(keymap: &Keymap, env: &Env, pending: Vec<Keystroke>) -> Vec<Replay> {
    let mut replays = Vec::new();
    let mut rest = pending;
    while !rest.is_empty() {
        let (next, replay) = take_prefix(keymap, env, rest);
        replays.push(replay);
        rest = next;
    }
    replays
}

/// The pending sequence of one window.
#[derive(Clone, Debug, Default)]
pub struct Session {
    pending: Vec<Keystroke>,
    /// The path the pending keys were typed in.
    pending_path: Option<FocusPath>,
    generation: u64,
}

impl Session {
    pub fn pending(&self) -> &[Keystroke] {
        &self.pending
    }

    /// Changes whenever the pending sequence does.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn set(&mut self, pending: Vec<Keystroke>, path: Option<FocusPath>) {
        if self.pending != pending {
            self.generation += 1;
        }
        self.pending = pending;
        self.pending_path = path;
    }

    /// Feed a key. A sequence typed in another place than the focus is now is
    /// resolved first, in the place it was typed.
    pub fn feed(&mut self, keymap: &Keymap, env: &Env, key: Keystroke) -> Step {
        let mut early = Vec::new();
        if !self.pending.is_empty() && self.pending_path.as_ref() != Some(env.path) {
            if let Some(path) = self.pending_path.take() {
                let old = Env {
                    path: &path,
                    switches: env.switches,
                };
                early = flush(keymap, &old, std::mem::take(&mut self.pending));
            }
            self.generation += 1;
        }
        let mut step = dispatch(keymap, env, std::mem::take(&mut self.pending), key);
        step.replays.splice(0..0, early);
        let path = (!step.pending.is_empty()).then(|| env.path.clone());
        self.set(step.pending.clone(), path);
        step
    }

    /// The timeout of the sequence set at `generation`, or a change of focus:
    /// resolve what is pending. Nothing when it is no longer the same sequence.
    pub fn flush(
        &mut self,
        keymap: &Keymap,
        switches: &Switches,
        generation: Option<u64>,
    ) -> Vec<Replay> {
        if self.pending.is_empty() || generation.is_some_and(|wanted| wanted != self.generation) {
            return Vec::new();
        }
        let Some(path) = self.pending_path.take() else {
            self.set(Vec::new(), None);
            return Vec::new();
        };
        let env = Env {
            path: &path,
            switches,
        };
        let replays = flush(keymap, &env, std::mem::take(&mut self.pending));
        self.generation += 1;
        replays
    }

    /// Drop what is pending, as after the keymap was reloaded.
    pub fn clear(&mut self) {
        self.set(Vec::new(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::keys::rules::test_support::*;
    use crate::features::keys::rules::{Keymap, Switches};

    fn run(keymap: &Keymap, scopes: &[&str], script: &[&str]) -> Vec<String> {
        let switches = Switches::new();
        let path = path(scopes);
        let env = Env {
            path: &path,
            switches: &switches,
        };
        let mut session = Session::default();
        let mut out = Vec::new();
        for item in script {
            if *item == "TIMEOUT" {
                let replays = session.flush(keymap, &switches, None);
                out.push(format!("timeout {}", describe_replays(&replays)));
            } else {
                let step = session.feed(keymap, &env, key(item));
                out.push(describe(&step));
            }
        }
        out
    }

    fn names(candidates: &[Candidate]) -> String {
        candidates
            .iter()
            .map(|candidate| candidate.action.name())
            .collect::<Vec<_>>()
            .join("+")
    }

    fn describe_replays(replays: &[Replay]) -> String {
        replays
            .iter()
            .map(|replay| format!("[{}:{}]", replay.keystroke, names(&replay.candidates)))
            .collect::<Vec<_>>()
            .join("")
    }

    fn describe(step: &Step) -> String {
        let mut text = String::new();
        if !step.replays.is_empty() {
            text += &describe_replays(&step.replays);
        }
        if !step.pending.is_empty() {
            let keys: Vec<String> = step.pending.iter().map(ToString::to_string).collect();
            text += &format!(
                "wait({}{})",
                keys.join(" "),
                if step.pending_has_binding {
                    ",bound"
                } else {
                    ""
                }
            );
        } else if !step.candidates.is_empty() {
            text += &format!("run({})", names(&step.candidates));
        } else {
            text += "unclaimed";
        }
        text
    }

    fn small(binds: &[(&str, &str)]) -> Keymap {
        Keymap::new(vec![layer("base", None, &[("editor", None, binds, &[])])])
    }

    #[test]
    fn a_complete_sequence_runs() {
        let keymap = small(&[("ctrl+k ctrl+s", "workspace.open_keymap")]);
        assert_eq!(
            run(&keymap, &["editor"], &["ctrl+k", "ctrl+s"]),
            ["wait(ctrl+k)", "run(workspace.open_keymap)"]
        );
    }

    #[test]
    fn a_prefix_that_leads_nowhere_is_replayed_then_the_key_goes_on_alone() {
        let keymap = small(&[("ctrl+k ctrl+s", "workspace.open_keymap")]);
        assert_eq!(
            run(&keymap, &["editor"], &["ctrl+k", "x"]),
            ["wait(ctrl+k)", "[ctrl+k:]unclaimed"]
        );
    }

    #[test]
    fn a_bound_prefix_runs_on_timeout_or_when_the_next_key_does_not_continue() {
        let keymap = small(&[("a", "editor.undo"), ("a b", "editor.redo")]);
        assert_eq!(
            run(&keymap, &["editor"], &["a", "TIMEOUT"]),
            ["wait(a,bound)", "timeout [a:editor.undo]"]
        );
        assert_eq!(
            run(&keymap, &["editor"], &["a", "c"]),
            ["wait(a,bound)", "[a:editor.undo]unclaimed"]
        );
        assert_eq!(
            run(&keymap, &["editor"], &["a", "b"]),
            ["wait(a,bound)", "run(editor.redo)"]
        );
    }

    #[test]
    fn the_longest_bound_prefix_is_replayed() {
        let keymap = small(&[
            ("a", "editor.undo"),
            ("a b", "editor.redo"),
            ("a b c", "editor.select_all"),
        ]);
        assert_eq!(
            run(&keymap, &["editor"], &["a", "b", "x"]),
            [
                "wait(a,bound)",
                "wait(a b,bound)",
                "[b:editor.redo]unclaimed"
            ]
        );
        assert_eq!(
            run(&keymap, &["editor"], &["a", "b", "x", "TIMEOUT"])[3],
            "timeout "
        );
        assert_eq!(
            run(&keymap, &["editor"], &["a", "x", "b"]),
            ["wait(a,bound)", "[a:editor.undo]unclaimed", "unclaimed"]
        );
    }

    #[test]
    fn an_unbound_prefix_with_a_repeated_first_key_starts_over() {
        let keymap = small(&[("a b", "editor.redo")]);
        assert_eq!(
            run(&keymap, &["editor"], &["a", "a", "b"]),
            ["wait(a)", "[a:]wait(a)", "run(editor.redo)"]
        );
    }

    #[test]
    fn two_sequences_in_a_row_both_run() {
        let keymap = small(&[("a b", "editor.redo"), ("a c", "editor.undo")]);
        assert_eq!(
            run(&keymap, &["editor"], &["a", "b", "a", "c"]),
            ["wait(a)", "run(editor.redo)", "wait(a)", "run(editor.undo)"]
        );
    }

    #[test]
    fn a_change_of_focus_resolves_the_pending_keys_where_they_were_typed() {
        let keymap = Keymap::new(vec![layer(
            "base",
            None,
            &[
                (
                    "editor",
                    None,
                    &[("a", "editor.undo"), ("a b", "editor.redo")],
                    &[],
                ),
                ("terminal", None, &[("x", "terminal.paste")], &[]),
            ],
        )]);
        let switches = Switches::new();
        let editor_path = path(&["workspace", "editor"]);
        let terminal_path = path(&["workspace", "terminal"]);
        let mut session = Session::default();
        let first = session.feed(
            &keymap,
            &Env {
                path: &editor_path,
                switches: &switches,
            },
            key("a"),
        );
        assert_eq!(first.pending, keys("a"));
        let second = session.feed(
            &keymap,
            &Env {
                path: &terminal_path,
                switches: &switches,
            },
            key("x"),
        );
        assert_eq!(second.replays.len(), 1);
        assert_eq!(second.replays[0].candidates[0].action.name(), "editor.undo");
        assert_eq!(names(&second.candidates), "terminal.paste");
    }

    #[test]
    fn a_late_timer_does_nothing() {
        let keymap = small(&[("a b", "editor.redo")]);
        let switches = Switches::new();
        let path = path(&["editor"]);
        let env = Env {
            path: &path,
            switches: &switches,
        };
        let mut session = Session::default();
        session.feed(&keymap, &env, key("a"));
        let stale = session.generation();
        session.feed(&keymap, &env, key("b"));
        assert!(session.flush(&keymap, &switches, Some(stale)).is_empty());
        session.feed(&keymap, &env, key("a"));
        let current = session.generation();
        assert_eq!(session.flush(&keymap, &switches, Some(current)).len(), 1);
        assert!(session.pending().is_empty());
    }

    #[test]
    fn the_generation_changes_with_the_pending_sequence() {
        let keymap = small(&[("a b", "editor.redo")]);
        let switches = Switches::new();
        let path = path(&["editor"]);
        let env = Env {
            path: &path,
            switches: &switches,
        };
        let mut session = Session::default();
        let start = session.generation();
        session.feed(&keymap, &env, key("c"));
        assert_eq!(session.generation(), start);
        session.feed(&keymap, &env, key("a"));
        assert_eq!(session.generation(), start + 1);
        session.clear();
        assert_eq!(session.generation(), start + 2);
    }
}
