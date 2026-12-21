# Task and test providers (P2.6)

Status: design, awaiting review. Nothing here is implemented. Candidate contract.

## What exists

An extension with the `tasks` capability can start a program (`task-start`, no shell), read
its output (`task-output`) and its exit (`task-exited`), and cancel it. It can show results
in its own node tree. What it cannot do is let the application or another extension find,
run or choose among *what can be run*: there is no discovery, no shared result shape, and no
way for the user to say which provider handles a resource.

## Decision

Do not add a task-specific container to the application. The generic pieces are:

1. **A provider kind.** `contributes.providers` gains the kind `runnables`, with the same
   `selector` (languages, schemes, patterns) the other kinds use, so routing by resource is
   the existing resource-aware routing. A provider answers one request, `discover`, for a
   document or a folder root, and returns **runnables**.
2. **A runnable** is data: `id` (stable within the provider), `label`, optional `detail`,
   optional `group` path (`["tests", "unit"]`), a `kind` string the extension owns and the
   application does not interpret, and `launch`, one of a `task-request` (program, args, cwd,
   env) or a `command` (id and JSON arguments of a command the same extension registered).
3. **Running** goes through what exists. A `task-request` launch is run by the application as
   a task under the provider's own grants, with the same limits as `task-start`; a `command`
   launch invokes the command (see [commands](extension-commands.md)). The extension is told
   `task-output` and `task-exited` as for any task and reports results itself, in its own
   panel. The application keeps no result model: results are the extension's UI.
4. **Choosing.** Several providers may match a resource. The user's choice is a setting
   keyed by provider kind and selector match, `extensions.defaultProvider.runnables`, listed
   in the Settings page like any other setting. With no choice, every matching provider's
   runnables are offered, labelled with their provider.

## Not decided

- Where the application lists runnables. That is a contribution point and, by the plan's rule,
  waits for a driver blocked on it. Until then a runnable is reachable through the command
  palette entry "Run…", which is generic and lists labels.
- Re-run last, watch mode and result navigation. Extension UI.

## Cost and limits

`discover` runs in the guest, bounded by the usual round budget. At most 1,000 runnables per
answer, labels 1 to 120 characters, group depth 4. Discovery is requested when a resource is
opened or the user asks, never per keystroke.

## Done when

D2, in `loog-extensions`, runs a real project's tests through `runnables` and shows results in
its panel, with no application code that names it. That driver does not exist in this
repository, so this item stays a design until it does.
