# Task and test providers (P2.6)

Status: first slice implemented as a candidate (2026-12-21); it differs from the decision below, see "Built and not built".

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

## Built and not built

The slice that exists is `loog:tasks/runnables@0.1.0` and `contributes.runnables`. It is simpler
than the decision above in three ways, each on purpose:

- **Pushed, not asked for.** A provider kind would have meant a request per document through the
  language provider machinery, which is tied to documents and wire kinds that do not fit a
  folder-level list. Instead the extension declares sets (`contributes.runnables`: a namespaced
  id and a selector of languages), needs the `tasks` capability, and calls `publish(set, items)`
  whenever the set changes and `withdraw(set)` to remove it. Loog keeps the latest set of each
  running extension and lists the sets whose selector matches the active document's language (a
  set with no selector is always listed). An extension that wants per-folder lists publishes
  again when the folder changes.
- **Choosing tells the extension; it does not carry a launch recipe.** An item has `id`,
  `label`, `detail`, `group` (at most 4 names) and `kind` (the extension's own word, not
  interpreted). Choosing it delivers `run { set, id }` to the extension, which starts its own
  task with the existing task interface and shows the results itself. No program, arguments or
  working directory cross to the application, so Loog has nothing to validate or sandbox here
  beyond the grant it already enforces for tasks.
- **Listed in the command palette**, as rows with the extension's name and the item's group as
  the category, not in a separate "Run…" picker. This is the existing, generic palette.

Limits: 1000 items per set, ids 1 to 128 bytes and unique in the set, labels 1 to 120
characters on one line, details 200, `kind` 40. A set that fails any check changes nothing.
A stopped, disabled or replaced extension's items disappear, and choosing an item that is gone
or from an older generation is refused.

Not built: the user's default provider setting (every matching provider's items are listed, so
there is no choice to make yet), a separate "Run…" picker, listing for a folder with no document
open beyond the unselected sets, and any application-side result, re-run or watch model (by
design). Tests: item checks and replacement, manifest rules, selector filtering, grant, stale
generation and cleanup in the service, and a guest test that offers items and is told the
choice. No real driver (D2) and no check in the running application.
