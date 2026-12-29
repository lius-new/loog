# Input hooks (P3.1, P3.3)

Status: implemented, candidate contract. The "Design" section is the first proposal and is
kept for its reasons; what was built is under "P3.2" and "Capture and writes".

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
  `input_mode.name`. A layer's rules may test it with `when`. The engine, not a guest,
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
  below the user's file.
- **Disabling** the extension removes its layer and its mode; the built-in behaviour returns.

Not built: the guest round-trip budget (2 ms) and the three-strikes switch-off, because with
no waiting a slow extension cannot stall a key; its edits only arrive late. Undo grouping of a
hook's edits with the typing burst, and conflict reporting for two hooks on one key, are open.
Tests: queue, action id, manifest rules, scope matching, running-extension and grant checks,
and mode ownership. A guest test reads the keys in order. No check in the real
application.

## Capture and writes (2026-12-29)

Two generic capabilities for an extension that drives editing.

**Capture.** The extension that owns input (it sets `input.mode`) may also set the context
key `input.capture` to one of its declared hooks. While it is set and the editor has focus,
these go to that hook instead of the editor, through `loog:input/hooks`:

- every typed character, as itself (`A`, `;`, `" "`);
- every key that does not type and has no Ctrl, Alt or Meta, in key file notation
  (`escape`, `shift+left`, `enter`). Function keys are not taken.

One character means typed text; more means notation. Give capture a hook of its own, so
captured keys are told apart from keys a rule sent. Shortcuts with Ctrl, Alt or Meta still
go through the key rules, user rules included; unmodified keys do not while capture is on.
Fields, the palette, the terminal, pasting and the mouse are never captured. Clearing the
key, for an insert mode, gives typing back to the editor. Keys typed before the extension
has cleared or set it go where the old value says. Losing the `input` grant, stopping or
disabling the extension ends capture.

**Writes.** `loog:editor/write` changes the focused document without a command call:
edits and selections in one step against a document version, undo and redo, and an undo
step that stays open across writes and typing (`group`). It needs `documents.read` and
`workspace.edit`. The window applies the write and answers with the new version and
selections, or a rejection. An open step is closed when the extension stops owning input; undo closes it
too. At most 64 writes are unanswered, and the key queue holds 64 events, so an extension
that keeps keys while a write is pending must drain the queue each round.

Changes made by a command's `apply-edit` are now made in the window's documents as well.

**Caret shape.** The context key `input.caret` (`block` or `underline`) changes how the
editor draws its carets, for the extension that owns input and holds `input`.

**Clipboard and view.** The write actions `copy` and `read-clipboard` also need the
`clipboard` capability; a read is answered once the window has the text. A change may say
where the view puts the primary caret (`reveal`), and every answer says how many lines the
view shows (`rows`) and which line of the document is at its top (`top`).

**Marks, saving and closing.** `highlight` marks ranges as search matches are marked, until
the text changes. `save`, `save-all` and `save-and-close` run the application's own saving
and also need `workspace.files.write`; `close` asks the person before losing changes, and
`discard-and-close` does not.

**Places.** `open` shows a file with the caret at a line and column; it needs
`workspace.files.read`, and only a file that is already open or lies inside one of the
window's folders is opened. The application commands an extension may call
(`commands.call`) now include moving between panes and tabs, splitting, going back and
forward, formatting the selection, and asking the language servers about the symbol at the
caret.

**Status bar.** A node placed at `statusbar.left` stands at the left of the status bar. A
dropdown there may be `quiet`, which draws it as a plain status item, and it opens the
application's own menu; an item of that menu may be `checked`.

The host path is checked offscreen in the real extension host; the clipboard and the window
itself are only partly tried by hand.

The first extension using them is Vim, kept in its own project (`loog-vim`): its modes are
its own engine, and it tests the built component in this host against a simulated window.

## P3.3: Vim

**Decision (2026-12-29): the built-in Vim is removed, and Vim is to be written as an
extension** with its own engine, so there is never a built-in and an extension
implementation side by side. The removed code stays in git history for reference; it is not
carried over. The application offers only generic capabilities to such an extension. The
costs to watch are the queue crossings on every keystroke and editing that depends on the
extension having started.
