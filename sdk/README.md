# Loog extension API bindings

The shared extension contract is `wit/loog-extension/world.wit`, with independent
UI placement and motion in `wit/loog-extension/deps/ui/world.wit`. Rust extensions generate
bindings with `wit-bindgen`; see `tests/extensions/rust-guest` for a working guest.
The previous TypeScript SDK has been removed.

The contract exposes generic document, provider, process, workspace and UI
capabilities. Language server clients, protocol initialization and server
installation rules belong to the corresponding plugins, each in its own repository.
The three official language clients use Rust WASM and do not embed a JavaScript
engine. The TypeScript language server still uses the separate Node runtime.

For rotation, scaling, translation, opacity and smoothing through Rust bindings,
see [extension motion](../docs/architecture/extension-motion.md). The host plays
the descriptions without per-frame guest calls.

For one reusable UI region shared by independent plugins, use
`loog:ui/shared@0.1.0`; see [shared UI and application
boundaries](../docs/architecture/shared-extension-ui.md). The application never
defines a particular plugin's region, status wording or state-selection policy.

Workspace providers use the typed `loog-workspace-api` operations over the
asynchronous workspace session. Persistent `ResourceRef` values contain an
environment identity and an opaque provider path; neither a consumer nor the
host may reinterpret that path with the client's filesystem rules.

Content search starts with `Operation::Search { path, options }` and returns an
owned handle. `SearchNext` consumes a bounded `SearchPage`; an empty incomplete
page asks the consumer to back off before polling again. File publications may
continue across pages, identified by their path and decoded-content hash.
Progress counters are cumulative. Consumers validate display components, UTF-8
offsets, preview sizes and total budgets before publishing results. They close
the handle with `SearchClose` after completion, error or cancellation. A lost
page receipt has an unknown outcome and must not be retried automatically.
Unloading either owner releases its live handles through the normal router.

`SearchOptions.buffers` contains only unsaved resource identities. Providers
apply their traversal and ignore policy before returning an eligible buffer
entry; consumers then search their own immutable text without transmitting it.
The portable `loog-text-core` crate supplies identical decoding, regex, glob,
preview and navigation-fingerprint rules to local consumers and provider tools.
It contains no IO, transport, environment setup or plugin selection policy.

## Notifications

`loog:notify/notifications@0.1.0` shows an item in Loog's notification center: a title, an
optional summary and details, up to four actions and an optional progress. Declare the
`notify` capability. `raise(key, notification)` creates or replaces the notification under
`key`; raising the same key and title again folds into one notification with a count.
`withdraw(key)` removes it. Each guest dispatch calls `poll` for `action-run` and
`dismissed` events. Loog labels the notification with the extension's own name and draws
it; an action runs in the extension that raised it. Limits: 16 live keys, 4 raises a
second, 120-byte titles, 8 KiB details. See
[notifications](../docs/architecture/notifications.md).

## Recent entries

`loog:recent/entries@0.1.0` adds places and projects to the recent list on the welcome screen
and in the project menu. Declare the `recent` capability and a `{ "kind": "recent-entry" }`
activation, so that choosing an entry can start the extension. `remember(key, entry)` adds or
replaces the entry under your own `key` (a `label`, an optional `detail` and an optional icon
string) and moves it to the front; `forget(key)` removes it. Each guest dispatch calls `poll`
for `activated(key)`, when the person chose the entry (open it, or `forget` a key you no longer
know), and `removed(key)`, when they took it off the list (drop what you kept for it). Loog
stores the entries, shows them while the extension is stopped, labels them with the extension's
own name, and greys an entry out when the extension is disabled, missing or updated. Limits: 8
entries per extension, 4 calls a second, 128-byte keys, 120-byte labels. See
[recent entries](../docs/architecture/recent.md).

## Links to an extension

`loog:deeplink/links@0.1.0` lets an extension answer `loog://ext/<id>/<route>` links. Declare
the route in `contributes.deeplinks`, name it in a `deeplink` activation, and list the
`deeplink` capability. Each guest dispatch calls `poll` for `received` events and ends each
with `complete`; `format` builds the link for a route so an extension never writes the scheme
itself. The application confirms every link that comes from a URL in a prompt it draws,
before the extension is started or given a parameter. See
[deep links](../docs/architecture/deeplinks.md) for limits and the prompt.
