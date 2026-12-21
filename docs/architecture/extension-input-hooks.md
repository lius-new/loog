# Input hooks (P3.1, P3.3)

Status: design, awaiting review. Nothing here is implemented. Candidate contract.

## Measurement first

One warm guest round (`dispatch`) of the Rust test guest takes about 19 µs at the median
and 21 µs at the 95th percentile; the first round after instantiation took 0.35 ms. Command:
`cargo test -p loog-extension-host --test measure -- --ignored --nocapture` on a debug host
build (the guest is an optimized wasm module), Windows x64, 2026-12-21. This is the guest
alone. The path a keystroke would take also crosses the job queue to the extension worker
and back to the UI thread; that part is **not measured** and decides the target below.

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

## P3.2: smallest implementation

A hook rule action and one `loog:input/hooks` interface with `poll`, `answer(call, handled |
pass | edits)`. A driver (D3) owns one mode. Vim stays built in and the default. Not started:
it needs the unmeasured queue-crossing latency first.

## P3.3: should built-in Vim move to an extension?

**Decision: no, not now.** The built-in Vim runs in the UI thread in microseconds and works
before any extension host starts; an extension would add two queue crossings to every
keystroke and make editing depend on extension startup (the JavaScript runtime alone costs
9.2 s to compile cold). It could be reconsidered only if the measured crossing cost is far
below one frame and a Rust guest starts before the first document opens. Revisit when P3.2
has produced that measurement.
