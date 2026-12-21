# Input hooks (P3.1, P3.3)

Status: design, awaiting review. Nothing here is implemented. Candidate contract.

## Measurement first

One warm guest round (`dispatch`) of the Rust test guest takes about 19 µs at the median
and 21 µs at the 95th percentile; the first round after instantiation took 0.35 ms. Command:
`cargo test -p loog-extension-host --test measure -- --ignored --nocapture` on a debug host
build (the guest is an optimized wasm module), Windows x64, 2026-12-21. This is the guest
alone. The path a keystroke would take also crosses the job queue to the extension worker
and back to the UI thread, which is measured next.

The queue crossing was measured the same day with `cargo test -p loog --bin Loog --
--ignored --nocapture measure_queue_round_trip` (debug build, Windows x64, 200 runs, an idle
machine): from submitting a command on the UI side to the first event back at the UI side,
p50 **0.21 ms**, p95 **0.35 ms**, max 0.53 ms, with the command's own guest work included. It
excludes the application's event loop waking for the event (the test reads the channel
directly) and a loaded machine, so the real figure is higher by the wake latency; it is two
orders of magnitude under the 8 ms target, which leaves room for both.

## Target

A key handled by a hook must reach its decision within **one frame (8 ms at 120 Hz) at the
95th percentile, including both queue crossings**, or the hook is not allowed on that key.
The guest's own share is budgeted at 2 ms per call. A hook that exceeds its budget three
times in a row is switched off for the session and the user is told.

## Design

- **Input modes are key-engine facts.** A mode is a name in the key engine's context, like
  `vim.normal` today. A layer's rules may test it with `when`. The engine, not a guest,
  decides which rule matches; a hook never intercepts raw keys.
- **A hook** is declared on a *rule*, not on the keyboard: a rule whose action is
  `extension.hook` with a hook id. When that rule matches, the host sends the key and the
  focused document's caret to the extension and waits for one answer within the budget:
  `handled`, `pass` (continue to the next rule), or a list of edits applied as one undo group.
  Waiting is bounded; on timeout the answer is `pass`.
- **Ordering.** Hooks run in layer order: Loog, package layers, then the user. The first
  `handled` stops the chain. Two hooks on the same key in the same layer are a reported
  conflict, resolved by the user's choice, not by load order.
- **Cancellation.** A newer key cancels an unanswered hook; its late answer is dropped, not
  applied.
- **Undo.** Edits from one hook call are one undo group, joined to the group of the typing
  burst that surrounds it.
- **Disabling** the extension removes its rules (they are in a package layer) and the
  built-in behaviour returns with no other step.

## P3.2: what was built (2026-12-21)

The smallest hook differs from the design above in one way: **it does not wait**. The key
rule consumes the key and sends it; the extension answers by acting. This avoids blocking the
UI thread and needs no `pass` answer, and the stale-edit protection of `loog:editor/selection`
(P0.2) is what keeps a late answer from landing in the wrong place. A hook that wants the
next rule to see a key is not possible; a mode that must pass keys through binds only the keys
it owns.

- **Interface** `loog:input/hooks`: `poll() -> list<key-event { hook, keys }>`, at most 64
  queued, `keys` at most 128 bytes. The manifest declares `contributes.hooks` (namespaced
  ids) and the `input` capability; hooks need a component.
- **Rule action** `{ "do": "extension.key", "with": "<hook id>" }`: consume the key and send
  the keys that matched the rule (pending keys and this one, in key file notation).
- **Input mode** as a key-engine fact: an extension sets the context key `input.mode` to
  text. The first running extension by id that does owns input, and the focus path gets an
  `input_mode` scope with facts `owner` and `name` inside the editor, so a rule can say
  `"scope": "input_mode", "when": "input_mode.name == 'normal'"`. Stopping or disabling the
  extension removes the scope on the next update.
- **Where the rules live**: a package layer (`contributes.keymaps`), above Loog's bindings and
  below Vim. The Vim layer still wins above it while Vim is on, so a mode owner is used with
  Vim off. Vim stays built in and the default.
- **Disabling** the extension removes its layer and its mode; the built-in behaviour returns.

Not built: the guest round-trip budget (2 ms) and the three-strikes switch-off, because with
no waiting a slow extension cannot stall a key; its edits only arrive late. Undo grouping of a
hook's edits with the typing burst, and conflict reporting for two hooks on one key, are open.
Tests: queue, action id, manifest rules, scope matching, running-extension and grant checks,
and mode ownership. No guest test (it needs a rebuilt test guest) and no check in the real
application.

## P3.3: should built-in Vim move to an extension?

**Decision: no, not now.** The built-in Vim runs in the UI thread in microseconds and works
before any extension host starts; an extension would add two queue crossings to every
keystroke and make editing depend on extension startup (the JavaScript runtime alone costs
9.2 s to compile cold). It could be reconsidered only if the measured crossing cost is far
below one frame and a Rust guest starts before the first document opens. Revisit when P3.2
has produced that measurement.
