# Recent entries

Status: implemented (2026-12-11, designed against `ba590d85`). The sections below are the
design; [As built](#as-built) lists where the code differs from it.

The recent list is what the welcome screen and the project menu offer for reopening
something the person worked on before. Today it is a list of local folders only.
This design turns it into a mechanism any extension can register entries with, so
a remote, container or cloud workspace appears in the same list and is reopened by
the extension that owns it.

The boundary in [Shared extension UI](shared-extension-ui.md) applies. Loog owns the
list, its rows and the words around them. It never contains a plugin ID, a protocol
name (WSL, SSH, Docker and so on), a plugin's wording or a plugin-specific rule.
Adding an extension that registers recent entries MUST NOT require changing Loog.

## Why

`recent_folders` is a `Vec<PathBuf>` and the type reaches everywhere it is shown or
acted on: the explorer model, the session file, the project menu
(`Choice::Recent(PathBuf)`), the welcome screen and the chrome commands
(`OpenRecent(PathBuf)`, `ForgetRecent(PathBuf)`). A workspace that is not a local
folder has no place in it. [Resource workspaces](resource-workspaces.md) says a
provider's recovery description "never becomes a local recent-path entry". That stays
true for local paths, but it also means nobody can list a remote workspace for
reopening.

The fix is not to teach Loog about each kind of remote workspace. The list stores
opaque entries, and the code that registered an entry also supplies what happens when
the entry is clicked or removed.

## Scope

This design covers the recent list only. It is not a general registry.
[Notifications](notifications.md), the command palette's retained rows and service
status keep their own interfaces and code. If another feature later needs the same
pattern, it gets its own small mechanism; nothing here is a shared container.

The one thing recent shares with them is the existing `ActionRef` type and its
resolver contract ([`domain/action.rs`](../../src/domain/action.rs)), which was
introduced as plain data so several surfaces can carry it.

## Decisions

1. **Entries are opaque data.** Loog stores and shows `label`, `detail` and `icon`.
   It never interprets what an entry points to.
2. **The registrant owns the behavior.** Clicking an entry runs the action the
   registrant supplied; removing one runs its remove action, or the default.
3. **Local folders are not special.** They are entries registered by the application
   itself, through the same list and the same action resolution.
4. **The list is one list.** One most-recently-used order across all owners. There are
   no per-owner sections.
5. **Entries are stored by Loog.** An extension is not running when the application
   starts, so Loog persists its entries and starts the extension when one is chosen.
6. **An entry is never validated by Loog, except its own.** Loog cannot tell whether
   an extension's workspace still exists. A stale entry fails when it is opened, and
   the extension reports that itself.

## Model

```
RecentEntry {
    owner,        // Application, or an extension package ID
    key,          // owner-scoped identity, at most 128 bytes
    label,        // one line, at most 120 bytes
    detail,       // optional, one line, at most 200 bytes
    icon,         // optional icon string, at most 256 bytes
    activate,     // ActionRef
    remove,       // optional ActionRef; none means "forget the entry"
    last_used,    // set by Loog
}
```

- Identity is `(owner, key)`. Remembering an existing identity replaces its text and
  moves it to the front.
- `icon` uses the existing icon string: a registered name or
  `svg-path:<width>x<height>:<path data>` (see
  [Plugin-owned vector icons](shared-extension-ui.md#plugin-owned-vector-icons)).
  An invalid icon draws empty; it never fails the entry.
- Over-long text is cut and marked, as `clip` does for actions. It never rejects the
  entry.
- `ActionRef` is carried unchanged and resolved only when the person acts. It holds no
  closure, so the entry can be written to disk.

### Bounds

Proposed; checked in the one function that accepts an entry, so the application and
extensions share them.

- 16 entries in the list. At most 8 per extension. When full, the least recently used
  entry leaves first, whoever owns it.
- Entries are ordered by `last_used`, newest first. Nothing ranks by owner.
- The welcome screen shows the first 5, as it does today. The project menu shows the
  first 8.

### Current project

The project menu marks the folder that is open now, and the application does not let
the person remove it. That rule belongs to the application's own entries: the
explorer decides which of its entries is current and refuses its removal. An
extension's entries carry no such mark in this version.

## Owners

### Application

The explorer registers one entry per local folder: `key` is the normalized path,
`label` the folder name, `icon` a folder. The page that draws the entry shows the path
(without Windows' extended-length prefix) as its second line. Its `activate` action is
`workspace::OpenRecentFolder` with the path as `args`; `remove` is absent.

Everything that is specific to a local path stays in the explorer, never in the list:

- dropping entries whose folder no longer exists when the session loads, and the toast
  when a chosen folder has gone;
- rewriting the entry when a folder is renamed and removing it when a folder is
  deleted;
- keeping the current project in the list.

The list offers `remember`, `forget`, `rewrite` and `retain` for these. It does not
know why they are called.

### Extension

An extension registers entries through `loog:recent/entries@0.1.0`, a data-only
interface in the same family as `loog:notify/notifications`:

```
remember(key, entry) -> result<_, string>
forget(key)          -> result<_, string>
poll()               -> list<event>

entry  = { label, detail?, icon? }
event  = activated(key) | removed(key)
```

- The extension supplies no `ActionRef`. Loog builds the actions: activation delivers
  `activated(key)` to the owner, and only to the owner. An entry cannot make an
  extension run another extension's command.
- `source` is set by Loog from the extension's manifest display name and is shown
  with the row. An extension cannot label itself.
- The manifest declares the `recent` capability.
- Keys are scoped to the extension, so two extensions may use the same key.
- At most 8 entries per extension and 4 `remember` calls per second. A burst beyond
  that, an over-long key and any call during save participation are refused with an
  error the extension can see, never dropped silently. A refused call leaves the
  previous entry.
- Unloading or disabling an extension does not delete its entries; see
  [Offline entries](#offline-entries). Uninstalling it does.

## Actions

Activating and removing resolve through the same function notifications use:

```
resolve(&ActionRef, &Context) -> Resolution
Resolution = Run(handler) | Unavailable(reason)
```

- `workspace::…` actions resolve through the application's action table.
- An extension's entry resolves to its own `activated(key)` event, subject to
  [Offline entries](#offline-entries).
- A surface never inspects an action's id. It asks the resolver and either runs the
  handler or draws the entry disabled with the reason.

### Remove

The X on a row removes the entry from the list. It never deletes the thing the entry
points to, and the row's accessible name says so, as it does today.

- With no `remove` action, Loog forgets the entry. For an extension's entry it then
  delivers `removed(key)`, so the extension can drop cached connection details or
  credentials it kept for that entry. The extension cannot veto the removal and the
  event is not retried.
- An application entry may carry a `remove` action when forgetting needs more than
  deleting the row.

## Offline entries

An extension is not running when the application starts. Entries are persisted with
the owner and the version of the package that registered them, and shown from stored
data (the same idea as [retained palette rows](shared-extension-ui.md#retained-rows)).

An extension's entry is available only while the extension is installed, enabled,
declares the `recent-entry` activation in its manifest and is at the stored version.
This is worked out each time the list is drawn; nothing listens for an extension being
removed, disabled or updated.

- **Available, not running**: choosing the entry starts the extension, then delivers
  `activated(key)`. Entries chosen while it starts wait, in order, up to eight. A start
  that fails drops them with the usual extension error.
- **Available, running**: `activated(key)` is delivered at once.
- **Not available**: the row is drawn disabled with the reason ("Extension not
  installed", "Extension disabled", "Extension was updated; open it once to refresh").
  The remove button still works. Nothing is started.

A stored entry can be out of date. The extension checks the key it is handed. For one
it no longer knows, it calls `forget(key)` and raises its own notification; Loog does
not guess.

## Persistence and compatibility

The session file gains `recent_entries`, a bounded list of the model above.

The old `recent_folders: Vec<PathBuf>` is still read when `recent_entries` is absent,
and its folders become application entries in the same order. Only the new field is
written afterwards, so an older Loog that opens the file sees no recents. The reader
carries a marker such as

```
// COMPAT(recent-folders-session): Earlier sessions store recent folders as bare
// paths. Read them as application entries when recent_entries is absent. Retained
// so those sessions keep their recents after an upgrade; replacement is
// recent_entries; no removal version is scheduled.
```

The session file keeps its existing size and corruption handling. A saved entry that
fails validation is dropped on its own; it never makes the file unreadable.

[Resource workspaces](resource-workspaces.md) currently says provider recovery "never
becomes a local recent-path entry". It is reworded when this ships: a provider's
workspace is still never converted to a `PathBuf`, but an extension may list it among
the recent entries it registers.

## Surfaces

The welcome screen, the project menu and any later list of recent entries render the
same fields: icon, label, detail and, for an extension, its source name. They hold
entry identities, never paths. A click sends the entry's identity; the chrome command
becomes `OpenRecent(EntryId)` and `ForgetRecent(EntryId)`, and the resolver turns it
into a handler.

- A disabled row keeps its place and takes no hover or press state; its reason is its
  tooltip and accessible description.
- Long labels and details are cut by the existing text layout, as paths are today.
- Nothing on a row's appearance depends on its owner beyond the source name and the
  icon the owner gave.

## Code layout

- **Domain** (`src/domain/recent.rs`): the entry, the list, ordering, bounds and the
  operations above. No framework or service handles, like `domain/notification.rs`.
- **Application state**: `ExplorerModel` stops owning a `Vec<PathBuf>`. The explorer
  keeps its local-folder rules and calls the list to register and update its own
  entries.
- **Persistence** (`app/workspace_session.rs`): reads and writes `recent_entries` and
  carries the compatibility reader.
- **Extensions**: the interface lives in `wit/` beside the other `loog:*` interfaces
  and is bridged by the host like notifications. Its bookkeeping (scoping, limits,
  withdrawal) is written for recent; shared helpers may be reused only if they are
  generic in themselves, not by sharing a container.
- **UI**: `ui/welcome.rs` and the project menu take entries instead of paths.

## Testing

- Domain: bounds and truncation; replacement moves to the front; the global and
  per-extension limits evict the least recently used; two owners may use one key.
- Application entries: folder entries are registered with their detail; a missing folder
  is dropped on load; rename and delete follow; the current project cannot be removed.
- Persistence: a session with only `recent_folders` loads as application entries in
  order; a new session round-trips; one bad entry is dropped without losing the rest.
- Actions: an unknown action id resolves to `Unavailable`; an extension's entry cannot
  resolve to another extension.
- Offline state: not installed, disabled, version changed and missing activation each
  draw disabled with a reason; remove still works; choosing an available entry of a
  stopped extension starts it and delivers one `activated` event; a failed start drops
  the waiting activations.
- Extension host: capability required, key scoping, source set by the host, limits and
  refusal, refusal during save participation, `removed(key)` delivery, entries kept on
  unload and deleted on uninstall.
- Rendering: disabled rows take no hover; the X is present on every row; the welcome
  screen and menu show the same entries in the same order.

Use the independent test extensions under `tests/extensions`. No test, fixture or
production code may name a particular remote plugin.

## Delivery

1. Domain list, session persistence with the compatibility reader, the application's
   own local-folder entries, and the surfaces taking entry identities. Behavior is
   unchanged for the person. Release notes: `N/A`.
2. Resolver wiring for activate and remove, and disabled rows with reasons.
3. The extension interface, the `recent` capability and `recent-entry` activation,
   the host bridge, offline entries and `removed(key)` delivery. This is the
   user-visible change and gets release notes.
4. Reword the sentence in [resource-workspaces.md](resource-workspaces.md) and add a
   short section to [shared-extension-ui.md](shared-extension-ui.md).

Each stage is verified with its own focused tests; the full suite is not needed.

## As built

- Domain: [`domain/recent.rs`](../../src/domain/recent.rs) (entries, the list, bounds and the
  stored form). Behavior: [`app/recent.rs`](../../src/app/recent.rs) (rows, resolution, open,
  forget) and [`app/recent_extensions.rs`](../../src/app/recent_extensions.rs) (what an
  extension asked for, availability, delivery). The list is held by `ExplorerModel` beside the
  roots, because the local-folder rules change both together; other owners' entries are only
  stored and shown there.
- Extensions: [`wit/loog-extension/deps/recent`](../../wit/loog-extension/deps/recent/world.wit),
  the `recent` capability, the `recent-entry` activation,
  [`crates/extension-host/src/recent.rs`](../../crates/extension-host/src/recent.rs) and
  `Effect::Recent` in the host. The interface is poll-based, like notifications and links.
  Availability and starting live in [`app/extensions/recent.rs`](../../src/app/extensions/recent.rs).
- Persistence: `recent_entries` in the session file, with the `COMPAT(recent-folders-session)`
  reader for `recent_folders`.

Differences from the design:

- The application's folder entries have no stored `detail`. The welcome page and menu show the
  folder's path, which they read from the key.
- An extension's own limit is enforced by the list: remembering a ninth entry drops that
  extension's least recently used entry rather than refusing the call.
- `removed(key)` is delivered only to a running extension; a stopped one is not started for it.
- A row that cannot be opened keeps its remove button visible without hover, so it can still be
  removed; it takes no other hover state. In the project menu such a row is disabled and shows
  its reason where the hint goes. The menu draws a tile with the label's first letter for every
  entry; it does not draw an extension's icon string.
- The project menu lists the first 8 entries and the welcome page the first 5, as designed.

## Open points

- **Limits.** 16 in total and 8 per extension are proposals. They are one constant each.
- **Current project for extensions.** An extension's entry cannot say it is the
  workspace open now. If that is needed, add an optional field later; readers ignore
  fields they do not know.
- **Grouping by source.** One list ordered by recency is the decision. If a long list
  becomes hard to scan, a group header per source name can be drawn from the existing
  field without changing the model.
- **Removal veto.** An extension cannot refuse a removal. A confirmation, if one is
  ever wanted, would be an optional field on the entry, as for `ActionRef`.

## What this does not do

- It does not change notifications, the command palette, Output or service status, and
  it adds no shared container for them.
- It does not open remote workspaces. What `activated(key)` does is the extension's
  own business, through the existing workspace and resource interfaces.
- It does not let an extension list anything but its own entries, reorder others'
  entries or choose where the list is shown.
