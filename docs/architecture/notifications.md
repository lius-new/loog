# Notifications

Status: implemented (2026-12-10, designed against `c83187c2`). The sections below are the
design; [As built](#as-built) lists where the code differs from it.

A notification is something Loog or an extension tells the person that stays until it
is dealt with: a failure with its cause, a question with an answer, a task in progress.
It is not a toast. A toast is one short line that confirms something and goes away; it
is unchanged by this design. A notification can be long, carries actions, and can be
read again after it was first seen.

The boundary in [Shared extension UI](shared-extension-ui.md) applies. Loog owns the
notification surfaces and the words around them. An extension describes a notification
as data and never draws one, and Loog never contains a plugin ID, a plugin's wording or
a plugin-specific rule.

## Why

Today a failure is a toast. The toast cuts a long cause with an ellipsis and disappears,
so the person cannot read why a Git pull failed. A toast also cannot offer "Retry" or
"Show in Output". Output keeps the full text, but it is a log: it does not say which
items still need an answer.

The prototypes in [`docs/prototypes/notification-center-attention`](../prototypes/notification-center-attention/index.html)
(chosen), [`notification-center-styles`](../prototypes/notification-center-styles/index.html)
and [`notification-center-explore`](../prototypes/notification-center-explore/index.html)
show the decided shape and the shapes that were rejected.

## Decisions

1. **Toasts are unchanged.** They stay one short line for confirmation and guidance
   ("Copied path", "Enter a commit message"). They do not become expandable, and they do
   not write to Output.
2. **Two surfaces, no more.** The *attention line* shows one thing that needs an answer.
   The *bell popover* is the history. There is no side panel, no info bar and no
   automatically opening popover (all rejected in the prototypes).
3. **One at a time.** The attention line shows one notification and the person works
   through them in order. There is no "clear all"; every notification is dismissed on its
   own.
4. **Output stays the log.** Notifications hold the state of an issue. The durable text
   of a failure is written to Output by the code that fails (see
   [Relation to Output](#relation-to-output)). A notification never copies a whole log.
5. **Actions are a general concept.** A notification carries `ActionRef` values, plain data
   resolved by namespace, so other surfaces and later features can reuse them
   ([Actions](#actions)).
6. **Call order, newest first.** No ranking by severity. A repeated failure folds into one
   notification with a count ([Order](#order), [Repeats](#repeats)).
7. **The line never moves the layout.** It is drawn over the content at any window height
   ([Attention line](#attention-line)).
8. **No persistence in the first version.** History lives for the session. Output is the
   record that survives; notifications do not survive a restart.

## Model

A notification is plain data. It names no UI and holds no framework handle.

| Field | Meaning |
|---|---|
| `id` | Assigned by Loog; unique in the session, never reused. |
| `key` | Optional, set by the raiser. Raising again with the same key by the same owner replaces the notification (progress updates, a retry that fails again). Without a key the [fold identity](#repeats) is derived. |
| `count` | How many times this notification was raised while it was present; 1 for a first raise. See [Repeats](#repeats). |
| `severity` | `info`, `success`, `warning`, `error`. A superset of the toast kinds. |
| `source` | The raiser's name, one short label ("Git", an extension's display name). For an extension, Loog sets it from the extension's manifest. The extension cannot choose it. |
| `title` | One line. |
| `summary` | Optional short text for the attention line and a collapsed history row. |
| `details` | Optional full text (a log excerpt, a path list), monospace, copyable. |
| `actions` | Zero to four [actions](#actions), in order. The first is the default. |
| `progress` | Optional `0–100`, or indeterminate. A notification with progress is always "in progress", whatever its severity. |
| `created`, `last` | Time of the first raise and of the latest one. They differ only after a repeat. |
| `state` | `unread`, `read`; see [Lifecycle](#lifecycle). |

A notification *needs an answer* when it has at least one action or has progress. Every
other notification is informational: it goes to the history, unread, and does not appear
on the attention line.

### Bounds

These are proposed, and are checked at the one function that accepts a notification, so
Loog's own code and extensions share them. An over-long field is cut and marked, as
Output does; it never makes the notification fail.

- `title` 120 bytes, `summary` 400 bytes, `details` 8 KiB (the Output line limit),
  action `label` 32 bytes.
- At most 4 actions per notification.
- At most 100 notifications in the history. Informational and read items leave first,
  oldest first. A notification that needs an answer is never dropped to make room.

## Lifecycle

```
raised ──► unread ──► read ──► dismissed
              │          │
              └── answered (an action ran) ──► removed or replaced
```

- A notification is **unread** until the person opens it in the popover, acts on it,
  dismisses it, or steps past it on the attention line with Next.
- Running an action **answers** it. The raiser decides the outcome: the notification is
  removed, or replaced under the same key (a Retry becomes "Pulling…" with progress, then
  "Pulled 7 commits"). Loog does not decide what an action means.
- **Dismiss** removes the notification. The raiser is not told, except that an extension
  receives `dismissed(key)` so it can stop work that only existed for the notification.
- The raiser may **withdraw** a notification whose cause went away.
- Notifications do not time out. A toast does; a notification does not.

### Repeats

The same failure raised again while its notification is still present is folded into
that notification and not shown twice:

- The **fold identity** is the owner plus `key` when the raiser gave one. Otherwise it is
  the owner, `severity` and `title`. Two different causes under one title therefore fold;
  a raiser who needs them apart gives a key.
- On a repeat, `count` goes up, `last` is the time of the new raise, and `summary`,
  `details` and `actions` are taken from the newest raise. `created` and the position in
  history change as described under [Order](#order).
- A repeat of a notification that was already read makes it unread again, because it
  happened again.
- Raising a notification that was dismissed or answered creates a new one with
  `count` 1. Dismissing a folded notification removes all of its repeats.
- A repeat with a progress value is an update, not a repeat: it does not raise `count`.
  Replacement by `key` with a changed `severity` (a failure that then succeeds) is also
  not counted.
- The count is shown as `×N` after the title on the attention line and in the popover
  row. Over 99 it shows `×99+`.

### Order

Notifications are ordered by call order, newest first, on both surfaces. There is no
ranking by severity. A repeat counts as a new call and moves its notification to the
front; a replacement by key keeps its position.

## Surfaces

### Attention line

One line above the status bar, 28px, in the normal UI font, drawn over the bottom of the
content. It appears only while at least one notification needs an answer and is not drawn
otherwise.

It shows, left to right: the severity glyph, the title in bold, the summary cut to fit,
the actions as text links (the first in the accent color), `Details` when there are
details, a `1/N` counter with previous and next when more than one needs an answer, and a
close button. `Details` opens the full text in a block above the line. Close dismisses.

Order is [call order, newest first](#order). A new notification replaces the one currently shown unless the
person is reading it: if its details are open or the pointer is over the line, the line
stays and only the counter changes.

The line is drawn over the bottom of the content, not taken out of it, so the editor and
the bottom panel stay where they are when a notification appears or goes. It does not
change form with the window height; in a very short window it simply covers more.

### Bell popover

The bell sits at the right end of the status bar and exists only while the history has
something in it; with none, it is not drawn and the status bar keeps no room for it. It
shows the number of unread
notifications, in the accent color, and in the error color while an unread error exists.
Clicking it opens a popover anchored above it: a header with the title and a close
button, then one row per notification (glyph, title, source and age). A click on a row
expands it in place: summary, progress, details, then its actions and `Details`, `Copy`
and `Dismiss` as text links. There is no clear-all and no filter.

Opening the attention line's `Details` for an item that needs an answer is a shortcut to
the same expanded row.

### Keyboard

Proposed actions, named like the existing ones in
[`features/keymap/action.rs`](../../src/features/keymap/action.rs); none is bound by
default except as noted.

| Action | Effect |
|---|---|
| `workspace::ToggleNotifications` | Open or close the popover. |
| `workspace::NextNotification`, `workspace::PreviousNotification` | Move on the attention line. |
| `workspace::DismissNotification` | Dismiss the one on the attention line. |
| `workspace::RunNotificationAction` | Run its default (first) action. |

The attention line is not a keyboard trap: it never takes focus on its own.

## Actions

Actions are the part most likely to be reused and extended, so they are designed as a
general, notification-independent concept. A notification only *carries* them.

### The action reference

```
ActionRef { id, label, args, role }
```

| Field | Meaning |
|---|---|
| `id` | A stable, namespaced name: `workspace.reload_extensions` (a key action) or `output::Show`. Key actions use the same ids as the key files. |
| `label` | What the person reads (at most 32 bytes). |
| `args` | Bounded opaque data (at most 4 KiB) that Loog carries and never interprets. |
| `role` | `default` or `secondary`. The first action is the default one. An unknown role is read as `secondary`. |

An `ActionRef` is plain data. It holds no closure, no framework handle and no reference
to the notification, so it can be compared, logged, tested and, later, stored.

`ActionRef` and its resolver live outside the notification module (proposed:
`src/domain/action.rs`). A menu, the command palette, a deep link or any later surface
can carry the same type. This design introduces the type and the resolver contract; it
does not migrate the keymap, menus or the palette, and it does not build a global command
system.

### Resolution

One function turns an `ActionRef` into something that runs:

```
resolve(&ActionRef, &Context) -> Resolution
Resolution = Run(handler) | Unavailable(reason)
```

The application layer composes resolvers by namespace, so a new kind of action is a new
resolver and never a change to the notification model:

- **Keymap actions** (`workspace::…`, `editor::…`): the existing action table.
- **Extension commands** (`extension::Run`): runs the command in the extension that raised
  the notification, and only in that extension.
- **Output** (`output::Show`, `args` names a channel): shows that Output channel.
- **Ephemeral handlers**: application code that needs context an id cannot carry
  ("retry this Git operation on this repository") registers a handler and receives an
  id of the form `notification::<id>::<n>`. The closure lives in the registry, not in the
  action, and is removed with the notification. To everything else the action is still
  plain data. Extensions cannot register handlers.

An `Unavailable` result (an extension unloaded, an unknown id after a downgrade) shows
the action disabled with the reason. It is never a toast, a panic or a silent no-op.

### Built in

`Dismiss` and `Copy` (the `details` text) belong to the surface and need no raiser.
`Show in Output` is an ordinary `output::Show` action, added only by code that wrote that
channel.

### Extension rules

An extension's actions are always commands of that extension. A notification cannot make
an extension run another extension's command, and it cannot run a keymap action the
extension could not already invoke itself. Extension `args` are carried unchanged and
delivered to the owner with the `action-run` event.

### Growing it

The shape is chosen so that these can be added later without breaking what exists, and
none is built now:

- New optional `ActionRef` fields (a confirmation prompt for a destructive action, a
  shortcut hint). A reader ignores fields it does not know.
- New `role` values.
- New namespaces and resolvers.
- A result type for a run, so a surface can show "failed" without the handler raising its
  own notification.

Until a result type exists, a handler reports its own failures: it writes Output and
raises a notification, as every failing code does ([Relation to Output](#relation-to-output)).

## Relation to Output

Output records what happened; a notification tells the person something needs them. The
split follows the call-site rule already used for failures
([`features/output`](../../src/features/output/mod.rs)):

1. The failing code writes the full cause to Output with `source_error` or
   `extension_error`.
2. It then raises a notification whose `details` is the same text and whose actions
   include `Show in Output` for that channel.

Neither writes to the other automatically. The notification layer does not know
Output exists, and Output does not know a notification was raised. A caller that wants
both does both, in one place, with the same text.

Because `details` repeats the Output text, it is bounded to 8 KiB and Output keeps the
whole log. A notification is the item to act on, never the place a log lives.

## When to use which

| Use a toast | Use a notification |
|---|---|
| One short, self-contained line | The text can be long, or has a cause worth reading again |
| Nothing to do about it | There is something to do: retry, open, update, cancel |
| Gone is fine | It should stay until dealt with, or be reviewable |

Examples: "Copied path" and "Enter a commit message" stay toasts. A failed Git pull, a
language server that stopped, an available extension update and a running clone are
notifications.

Existing `show_error` call sites that pass a dynamic cause are the migration list. The
failure sites already writing to Output (Git tasks, history, diff open, commit push,
highlighting, extension lifecycle) come first. The remaining language-service, extension
registry and explorer failures follow. A call site moves by replacing the toast with a
notification; there is no compatibility shim and no toast fallback.

## Extensions

Extensions have no toast interface today. The host raises toasts for them from its own
events (a package could not load, a command failed). This design adds a data-only
interface, `loog:notify/notifications@0.1.0`, in the same family as `loog:log/output`
and `loog:service/status`:

- `raise(key, notification)` creates or replaces one of this extension's notifications.
- `withdraw(key)` removes it.
- The host delivers `action-run(key, action-id)` and `dismissed(key)` events back, so
  the extension can react.

The application owns the line, the popover, the words around them and the glyphs. The
extension supplies the text and the actions' ids and labels, and creates no node.

Rules:

- `source` is set by the host from the extension's manifest display name. An extension
  can never label itself "Git" or "Loog".
- Each notification's `key` is scoped to its extension, so two extensions may use the
  same key.
- At most 16 live notifications per extension and 4 raises per second; a burst beyond
  that is refused with an error the extension can see, never dropped silently (as Output
  does). A refused raise leaves the previous notification.
- Unavailable during save participation, like Output and service status.
- Unloading, reloading or stopping the extension withdraws its notifications.
- The extension's own lifecycle messages that the host raises for it today (could not
  start, stopped) become notifications whose `source` is that extension and whose actions
  are the host's own (`Restart`, `Show in Output`).

There is no preexisting extension-facing path to retire, so this adds no compatibility
branch.

## State and code layout

- **Domain** (`src/domain/notification.rs`, beside `Toast`): the model above, bounds,
  ordering and the `needs_answer` rule. No framework or service handles, like the file
  today.
- **Application state**: `AppState` owns a `NotificationCenter` the way it owns the
  toast today (`chrome.toast`). Callers pass it a value; it does not call Output or any
  service.
- **UI**: the attention line and the popover are chrome built from the primitives the
  status bar, [`action_menu`](../../src/ui/action_menu.rs) and the existing popups use.
  Geometry comes from the shell arrangement, which already knows the bottom panel and
  status bar rects ([`shell/arrangement.rs`](../../src/app/shell/arrangement.rs)).
- **Extensions**: the interface lives in `wit/` with the other `loog:*` interfaces and is
  bridged by the host like Output.

## Accessibility

A new notification that needs an answer is announced once as a polite live region (its
severity, title and summary). The attention line and every popover row are reachable by
keyboard, expose their role and state (unread, expanded), and every action is a real
button with an accessible name. Color is never the only carrier of severity: the glyph
differs by shape, as in the diagnostic card.

## Testing

- Domain: bounds and truncation; call order, newest first; replacement by key keeps its
  position; history trimming never drops one that needs an answer.
- Repeats: same identity folds and raises `count`; a different title does not; a repeat
  of a read notification is unread again; a dismissed one starts over at 1; a progress
  update or a severity change is not counted; `×99+` display.
- Actions: an unknown id resolves to `Unavailable` and renders disabled; an unknown
  `role` reads as `secondary`; an ephemeral handler is removed with its notification; an
  extension action can only run its own extension's command.
- Bell: hidden with an empty history, shown after the first raise; the popover does not
  open for an empty history and closes on a press outside.
- State: raise, answer, dismiss, withdraw; the read/unread transitions; the unread count
  and its error flag.
- Rendering: the attention line collapses when nothing needs an answer; the counter and
  Next; the popover row expansion; a long details text stays within its bound.
- Extension host: key scoping, source set by the host, limits and refusal, withdrawal on
  unload, refusal during save participation.
- The existing `features::output` tests are unchanged.

Each stage below is verified with its own focused tests. Running the full suite is not
needed until the call-site migration touches many files.

## Delivery

1. Domain model and `NotificationCenter` with tests; no UI.
2. Attention line and bell popover, wired to the center; raise a notification from the
   Git failure path as the first real use.
3. Migrate the failure sites listed above.
4. The extension interface and the host bridge.
5. Keyboard actions and accessibility announcements.

Stages 1 to 3 are the user-visible change. Stage 4 is independent and can follow. Release
notes are written per stage; stage 1 alone is `N/A`.

## As built

- Domain: [`domain/action.rs`](../../src/domain/action.rs) and
  [`domain/notification_center.rs`](../../src/domain/notification_center.rs).
- State, rules and views: [`ui/shell/notices.rs`](../../src/ui/shell/notices.rs). Extensions
  and services hand the window what they raise through [`app/notifications.rs`](../../src/app/notifications.rs),
  which also builds failure reports; the window resolves actions itself.
- Failure sites report through `AppState::report_failure` and
  `report_extension_failure`, which write Output and then raise, in one place. Git
  operations that can be repeated (fetch, pull, push) add `Retry` as an ephemeral
  handler. Short confirmations and refusals stay toasts.
- Extensions: [`wit/loog-extension/deps/notify`](../../wit/loog-extension/deps/notify/world.wit),
  the `notify` manifest capability, [`crates/extension-host/src/notify.rs`](../../crates/extension-host/src/notify.rs)
  and `Effect::Notifications` in the host. The interface is poll-based, like links.
- Keyboard: `workspace::ToggleNotifications`, `NextNotification`, `PreviousNotification`,
  `DismissNotification` and `RunNotificationAction`; none is bound by default.

Differences from the design:

- The attention line is an overlay, not a reserved row: it covers the bottom 28px of the
  content while it shows, so panels never move when a notification comes and goes. It
  never folds into the status bar, whatever the window height.
- The bell is hidden while the history is empty, and the status bar reserves its room
  only while it shows. Clicking nothing opens nothing, so there is no empty popover.
- A press outside the popover closes it.
- The popover scrolls by whole rows; it has no `Copy` for a row without details.
- A notification the history trimmed is not reported to its extension, so its key stays
  live until the extension withdraws it or it is dismissed.
- An extension's raise fails when the manifest lacks the `notify` capability; the failure
  is a toast, as other extension errors are.
- `Effect::Error` from an extension (the old path) is still a toast; it carries no
  extension id to attribute.

## Decided and still to check

Decided on 2026-12-10 and written into the sections above: actions are a general,
extensible reference type ([Actions](#actions)); order is call order, newest first
([Order](#order)); repeats fold into one notification with a count
([Repeats](#repeats)); the attention line is drawn over the content at any window height
and never folds ([Attention line](#attention-line)); the bell shows only while the history
has something in it.

Settled with the proposals made in review:

- **A new notification and the line being read.** The line switches to the new
  notification, unless the current one's details are open or the pointer is over the
  line. In that case the line stays and only the counter changes.
- **Fold identity.** It stays derived (owner, severity, title). A raiser that must keep
  two causes apart passes a `key`; Git puts the repository in it.
- **Persistence.** None. History lives for the session; Output is the durable record.
- **Progress.** An optional `0–100` value, or indeterminate. No cancel the raiser can
  refuse; a Cancel is an ordinary action.

## What this does not do

- It does not change toasts, Output channels or the Problems panel.
- It does not add a side panel, an info bar, a modal or a notification sound.
- It does not add do-not-disturb, per-source muting or a settings page.
- It does not let extensions place notifications anywhere other than the two surfaces
  above, choose their glyphs or colors, or target another extension's notification.
