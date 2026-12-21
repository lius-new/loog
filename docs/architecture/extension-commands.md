# Typed command registry (P2.7)

Status: design, awaiting review. Nothing here is implemented. Candidate contract.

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
