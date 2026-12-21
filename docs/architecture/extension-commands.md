# Typed command registry (P2.7)

Status: implemented as a candidate (2026-12-21), minus the points listed under "Built and not built".

## What exists

`contributes.commands` declares `{ id, title }`. The user runs a command from the palette or
a key, and the extension receives `command-context` (call, command, snapshot, selections).
There are no arguments, no result, no availability condition, and an extension cannot invoke
a command, its own or another's.

## Decision

A new interface `loog:commands/registry`, so the base ABI does not change.

- **Declared.** A command may add `args` and `result`, each a JSON Schema subset (object with
  typed properties, no references), and `when`, a condition in the same language as
  [context keys](shared-extension-ui.md#context-keys-and-when). `public: true` lets other
  extensions call it; the default is private to its own extension.
- **Invoked.** `execute(command, args-json) -> result<call-id, host-error>`. The answer
  arrives through `poll` as `{ call, outcome }`, where outcome is a JSON result or an error,
  and the call can be cancelled. The host validates arguments and result against the schema
  and enforces `when` before and not after the callee runs.
- **Host commands.** The application's own commands are callable the same way under the
  `host.` namespace, but only those the application marks as public with a schema. The first
  set is small and chosen by a driver, not by this note.
- **Grants.** Calling another extension's command needs the capability `commands.call`,
  and the user sees it in the extension's permission list. A callee cannot see who called
  unless it declares that it wants the caller id.
- **Limits.** 16 calls in flight per extension, arguments and results up to 64 KiB, call
  depth 4 (so a cycle ends), and the callee's own command budget applies to the callee.

## Not decided

Streaming results, and the versioning of a public command's schema across extension updates
(for now a schema change is a breaking change and the manifest's version says so).

## Done when

D2 invokes a host command and another extension's command. The driver lives in
`loog-extensions`; until it exists this stays a design.

## Built and not built

Built (`loog:commands/registry@0.1.0`, `contributes.commands` fields, capability
`commands.call`):

- `public`, `args`, `result` and `when` on a command declaration, checked when the manifest
  loads: a schema must belong to the subset in `features/extensions/schema.rs` (types `null`,
  `boolean`, `integer`, `number`, `string`, `array` with `items`, `object` with `properties` and
  `required`; nothing else, nesting at most 6), and `when` must parse.
- `execute`, `cancel`, `respond`, `poll` for the guest. The application routes by the number it
  gives the callee, checks the grant, `public`, that the callee is running, the arguments, the
  `when` over the callee's own context keys, the nesting depth (4) and, on the way back, the
  result. Per extension 16 calls in flight, arguments and results 64 KiB.
- Stopping or replacing an extension fails the calls it was answering and withdraws the calls it
  made.
- **Application commands** `host.<id>`: a fixed list of nine view toggles that take no
  arguments and return `null` (`HOST_COMMANDS` in `src/app/extensions/commands.rs`); each is an
  action id of the key engine run through `AppState::apply`. The list is deliberately small;
  more are added when a driver needs them, with a schema when they take arguments.

Not built: a caller identity for the callee (the callee cannot see who called), streaming
results, a deadline for a call that is never answered (the caller can cancel; an unanswered
call holds one of its 16 slots until then or until an extension stops), and listing commands
with their schemas for the Keymap page. Tests: schema, manifest, host queue, a guest test that
calls, answers and hears a completion, and service tests for routing, refusal, `when`, depth
and cleanup. The driver (D2 in `loog-extensions`) is not in this repository, so "D2 invokes a
host command and another extension's command" is shown only with a test guest and the
service, not with a second real package.
