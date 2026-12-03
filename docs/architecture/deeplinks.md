# Deep links

Status: design, not implemented. Written 2026-12-03 against `d886632`.

A deep link is a request from outside the window ("open this file at line 12",
"show this table row in the SQLite preview", "install this extension") that Loog
turns into navigation. Three things deliver one: the `loog://` URL scheme that
the operating system hands to Loog, the command line (`loog file:12:5`), and the
single-instance channel that hands a later launch to the window that is already
running. They all produce the same typed request, so a rule is written once.

The boundary in [Shared extension UI](shared-extension-ui.md) applies. Loog
routes its own capabilities (files, pages, search, clone, Git, resources). It
never contains a plugin ID, a plugin's location grammar, or a plugin's words.
What a preview or an extension does with a location is the extension's.

## Principles

1. **A link navigates; the user decides.** A link may take the user to a place
   where an action is one click away (a prefilled clone dialog, an extension's
   install page). It never performs the action. It never runs a program, trusts a
   folder, writes a setting, imports a package or sends text to a terminal.
2. **One request type.** URL, command line and pipe all become `Launch`. The
   application layer has one function that applies a request.
3. **Origin is part of the request.** A request from the command line is the
   user's own. A request from a URL is not: it may come from any web page. Only
   the command line can carry `--trust`. The origin travels through the pipe.
4. **Opaque means opaque.** A preview's `target`, an extension route's
   parameters and a provider's resource path are carried as given, bounded, and
   never interpreted, joined or normalized by Loog.
5. **Old and new Loogs coexist.** The pipe and the preview protocol are
   extended additively. A mismatch degrades to "opens its own window" or "drops
   the target and says so", never to a crash or a silent wrong action.

## URL grammar

```
loog://<route>[/<subpath>][?<query>]
```

Percent-encoded UTF-8, as in RFC 3986. Rules the parser enforces:

- The scheme is matched case-insensitively. The whole URL is at most 8 KiB.
  Raw whitespace, `"` and control characters make the URL invalid; they must be
  percent-encoded.
- A query key may appear once. Unknown keys of a Loog route are ignored, so a
  link written for a newer Loog still opens in an older one. Unknown routes are
  an error that names the route.
- Paths are absolute native paths. A relative path, or one longer than 4096
  bytes, is rejected. Windows paths are written `C%3A%5Cdir%5Cfile.rs` or with
  forward slashes.
- Positions are 1-based `line` and `column` (columns count characters, like the
  status bar). Out-of-range values are clamped after the file loads.

### Routes

| Route | Parameters | Effect |
| --- | --- | --- |
| `open` | `path`, `line`, `column`, `endLine`, `endColumn`, `view` (`text` or `preview`), `target` | Open a file, or a folder, and place the caret or the preview. |
| `resource` | `provider`, `instance`, `path`, plus the `open` parameters | Open a file that a resource provider owns. |
| `search` | `q`, `regex`, `case`, `word`, `include`, `exclude` | Show Search with these options and run it. |
| `page/<name>` | `query` for `extensions`; `install`, `version` for `extensions` | Show a page or panel. |
| `clone` | `url` | Open the clone dialog with the URL filled in. |
| `git/commit` | `repo`, `sha` | Show a commit in the history of an open repository. |
| `ext/<id>/<route>` | the extension's own | Hand the link to an extension. |

`<name>` of `page` is a closed list that maps to existing actions: `settings`,
`extensions`, `keymap`, `source-control`, `search`, `output`, `problems`. It is
not a way to run an arbitrary action.

## Requests

```rust
pub struct Launch {
    pub origin: Origin,            // Cli | Url
    pub new_window: bool,          // --new-window
    pub trust: bool,               // --trust; only with Origin::Cli
    pub requests: Vec<Request>,
}

pub enum Request {
    Open(OpenTarget),              // file or provider resource
    Folder(PathBuf),
    Page(Page),
    Search(SearchQuery),
    Clone(CloneUrl),
    GitCommit { repo: PathBuf, sha: String },
    Extension { id: String, route: String, params: Vec<(String, String)> },
}

pub struct OpenTarget {
    pub resource: ResourceTarget,  // Native(PathBuf) | Provided { provider, instance, path }
    pub position: Option<Range>,   // line/column of the text view
    pub view: Option<View>,        // Text | Preview
    pub target: Option<String>,    // opaque, for a preview
}
```

The parser and the formatter are pure functions in `src/features/deeplink/`
with table tests. `src/app/deeplink.rs` applies a `Launch` on the UI thread.
There is no production code outside those two that knows the scheme.

### Where each request goes

- `Folder` is never forwarded. The launching process opens its own window,
  exactly as `loog .` does today. A link cannot replace or extend the workspace
  of a window that is in use.
- Everything else is forwarded to the running window if there is one, and
  otherwise this process becomes the window and applies the requests after the
  previous session is restored, as launch paths are now.
- The receiving window shows its error as a toast and writes one line (route and
  outcome, never parameters) to the Output panel's application channel. It brings
  itself to the front, as it does for forwarded files.
- At most 16 requests wait to be applied. More are dropped with one message, so a
  page that fires links in a loop cannot flood the window.

### Open

- A file already open is activated and, if a position or target was given, moved
  there. Otherwise it is opened through the existing loader and the position is
  attached to the load request, applied when the text arrives and clamped. This
  is how search results and peek targets place the caret today; the deep link
  reuses that path instead of adding a second one.
- `view` absent: the form the file would get from the explorer, which is its
  preview if an installed, enabled extension previews its suffix.
- `view=text`: the text editor. `target` is ignored.
- `view=preview` with no extension for the suffix: the file opens as text and
  the window says that no extension previews it, offering the existing
  find-an-extension flow. A request never silently changes what the user sees.
- A file open with unsaved text is never switched to a preview. The window says
  so and keeps the text. This is the rule that already protects `Open as ...`.
- A file that does not exist, or is neither a file nor a folder, is an error.
  A link never creates one.

### Command line

The same parser reads arguments, so the two forms stay in step:

```
loog src/main.rs:120:5          # path[:line[:column]]
loog --goto src/main.rs:120:5   # same, explicit
loog loog://open?path=...       # an argument that starts with loog:// is a URL
```

A trailing `:line[:column]` is split off only when the whole argument is not an
existing path, so `C:\a.txt` and a file named `a:1` keep their meaning. Options
that Loog does not know stay reserved and ignored, as now.

## Extension deep links

There are two surfaces. A preview extension needs only the first.

### 1. Preview targets (file-bound)

`loog://open?path=<file>&target=<text>` opens a file in its preview and tells the
preview where to go. Loog does not read `target`. It is a UTF-8 string of 1 to
1024 bytes without control characters.

**Manifest.** A `contributes.previews` entry opts in:

```json
{ "protocol": 2, "extensions": ["db"], "program": "${extension}/preview",
  "deeplinks": true }
```

`deeplinks` requires `protocol: 2` (the manifest validator rejects it
otherwise). An entry without it never receives a target. A link that names a
target for such a preview opens the file and says that the preview does not
support links to a place. This is the gate for older workers; no packaged worker
needs to change to keep working.

**Host to worker.** Two additive messages, sent only to entries that declare
`deeplinks`:

| Kind | Fields |
| --- | --- |
| `open` | gains optional `target` (string), present when the link carried one |
| `navigate` | `target`; sent to a live session when a link names its file again |

A session that has not started yet (an inactive restored tab) keeps the target
and sends it in `open` when it starts. A newer target replaces an older pending
one. `navigate` is not a promise: the worker answers with a frame as for any
event, and shows its own error if it cannot find the place. Loog does not report
success to the link.

**Worker to host.** Two optional fields in a protocol 2 reply header:

| Field | Meaning |
| --- | --- |
| `location` | the worker's current place, a string of 1 to 1024 bytes; an empty string clears it; omission keeps the last value |
| `copy_link` | `true` asks Loog to put the deep link for the file and the current `location` on the clipboard |

Loog stores `location` per view for the tab's lifetime. It is used by "Copy Loog
link" in the tab menu and by `copy_link`, so a worker never builds the scheme or
the percent-encoding. When the worker has published none, the link names the file
only.

**Convention (not enforced).** A target is a query string, `key=value&key=value`,
so one reader works for every worker. Each package documents its own keys in its
README. Examples, owned by the plugins and not known to Loog:

| Preview | Possible target |
| --- | --- |
| PDF | `page=5` |
| DOCX | `page=3`, `heading=Introduction` |
| SQLite | `table=orders&row=12&column=status` |
| CSV table | `row=40&column=3` |

`loog-extensions` gains a small helper in the shared preview library: parse a
target, publish a location, request a link. Each preview adds its own keys.

### 2. Extension routes (extension-bound)

For a link that is not a file (a plugin's own page, a command with arguments):
`loog://ext/<extension-id>/<route>?<params>`.

**Manifest.**

```json
{
  "contributes": { "deeplinks": [ { "route": "connect", "label": "Connect to a server" } ] },
  "activation": [ { "kind": "deeplink", "route": "connect" } ]
}
```

- `route` is 1 to 64 bytes of `a-z`, `0-9`, `-` and `/`; at most 16 routes.
- `label` is 1 to 64 characters, shown in the approval prompt.
- `Activation::Deeplink { route }` must name a declared route, like
  `UndeclaredCommand` today. The extension is started by a link only through it.
- The extension must declare `deeplink` in `capabilities`.

**WIT.** A new package `loog:deeplink@0.1.0`, independent of the base world as
the palette and service interfaces are:

```wit
interface links {
    record param { key: string, value: string }
    record request { id: u64, route: string, params: list<param> }
    variant outcome { done, failed(string) }
    variant event { received(request) }

    /// Called from guest dispatch; the executor schedules a round when links arrive.
    poll: func() -> list<event>;
    /// Say how a link ended. `failed` text is one line, shown to the user.
    complete: func(id: u64, outcome: outcome) -> result<_, string>;
    /// The link that reaches this extension's `route` with `params`, so an
    /// extension never builds the scheme itself.
    format: func(route: string, params: list<param>) -> result<string, string>;
}
```

Limits: 32 parameters, 128-byte keys, 4 KiB values, 16 KiB per request, 8
requests pending per extension. A link that finds the extension not installed,
disabled, or without that route is an error naming the extension and route. A link
does not install or enable anything. A handler that does not call `complete`
within 15 seconds is reported as not responding.

A link grants no capability. The extension acts only with the grants and trust it
already has, and the link cannot widen them.

**Confirmation.** Every link from a URL to an extension route is confirmed by the
user, every time, in a prompt the host draws. Nothing is remembered. An extension
cannot opt out, because the link's author, not the extension, is the party being
guarded against. Links from the command line are not asked.

- The host confirms before it starts the extension or hands it any parameter.
  Declining leaves the extension as it was; the extension is never told.
- The prompt shows the extension's name, the route's declared `label`, and the raw
  parameters (long values cut, with a way to expand). The extension supplies no
  markup, icon or wording, so a prompt cannot be made to look like something else.
- Cancel has the initial focus and Enter does not confirm. The prompt ignores
  pointer and key input for about 300 ms after it appears, so a link that arrives
  while the user is typing cannot be accepted by accident.
- One prompt is open at a time. Further links wait in the pending queue (8 per
  extension) and are asked in order. Declining one does not decline the rest.

Preview targets need no approval: opening a file in its preview is what opening
the file from Explorer does.

## Resources from providers

`loog://resource?provider=<package-id>&instance=<key>&path=<token>` names a
`ResourceRef`. The three values are carried exactly; Loog does not turn `path`
into a `PathBuf` ([Resource workspaces](resource-workspaces.md)). The link opens
only when the environment is currently registered and connected. If it is not,
the window shows the existing offline state for that environment and does
nothing else. A link never connects a provider, because connecting is the
provider's work and may need credentials. A provider that wants to be reachable
before it is connected declares an extension route. The tab shows the last path
segment as its name; the path itself is never interpreted. A `line` and `column`
in a resource link are not applied yet: the caret is placed only in local files.

## Generating links

`features::deeplink::format` is the only place that writes the scheme and the
percent-encoding. Callers:

- "Copy Loog link" in the tab menu and in the file tree's context menu. For a text
  view it includes line and column of the caret; for a preview it includes the
  published `location`; for a provider resource it writes a `resource` link.
- `copy_link` from a preview, and `format` from an extension.
- `Copy Loog link` for a commit in the history list.

A link carries an absolute local path. It identifies a place on this machine and
is not portable to another one.

## Security

| Concern | Rule |
| --- | --- |
| Command injection through the OS handler | The registered command is `Loog.exe -- "%1"`. Everything after `--` is data. A URL is recognized only if it starts with `loog://` and has no raw `"` or whitespace. |
| Credentials in clone URLs | `clone` accepts `https://`, `ssh://` and scp-style `user@host:path` only. It rejects other schemes (`file:`, `ext::`, `git://`), a URL with a password, and a URL that starts with `-`. The check is a function with its own table test, and clone passes the URL after `--` to Git. |
| Unreviewed installs | Install links name a registry ID and optional version. The Extensions page shows that registry entry, verified against the signed index. A link never carries a download URL, and the install is the user's click. |
| Trust | `--trust` is honoured only for `Origin::Cli`. A URL cannot grant, revoke or imply trust. A folder opened from a URL is untrusted until the usual question is answered. |
| Terminal and tasks | No route sends input to a terminal or starts a task. |
| Settings and keymap | No route writes them. `page/settings` opens the page. |
| Remote pipe clients | The pipe keeps `PIPE_REJECT_REMOTE_CLIENTS` and a per-user name. Its security descriptor is set explicitly to the current user instead of the default. |
| Flooding | Pending requests are capped (16, and 8 per extension). Requests above a pipe's 1 MiB are refused as today. |
| Disabling | `deeplinks.enabled` in `settings.json` (default `true`) makes Loog ignore URLs and say so. Command-line paths are unaffected. |
| Privacy | The Output line names the route and result, never the parameters, so paths and search text from a link are not logged. |

## Single instance

The channel from `d886632` is extended, not replaced.

- The pipe request becomes `{ "v": 2, "origin": "cli|url", "launch": {...} }`. A
  version 1 body (`{ "paths": [...] }`) is still accepted from an older launcher
  and treated as `Origin::Cli` with `Open` requests, marked
  `COMPAT(single-instance-paths-request)`: *supports launchers that predate typed
  requests; kept so mixed versions during an update still open files; no removal
  is scheduled.* An older window that receives a version 2 body fails to parse it,
  sends no acknowledgement, and the launcher opens its own window after its
  existing fallback. Nothing in the old window changes.
- Only the first process of a user owns the pipe. When it exits, another window
  cannot receive links. Fix: a window that does not own the pipe tries to claim it
  when it gains focus. `FILE_FLAG_FIRST_PIPE_INSTANCE` keeps that atomic.
- **Linux and macOS (launched from a shell or by a desktop file).** The same framing over a Unix
  socket at `$XDG_RUNTIME_DIR/loog/open.sock` (mode `0600`, in a `0700` directory the user
  owns; without `XDG_RUNTIME_DIR`, a per-user directory under the temporary directory). A
  stale socket is detected by a refused connection and replaced. The launcher does not forward
  `XDG_ACTIVATION_TOKEN`: lgui has no way to hand a token to the running window, so on
  Wayland the compositor decides whether the window comes to the front.
- **macOS.** LaunchServices sends one `loog://` URL to the running app as an Apple Event, so
  the URL does not use the socket. lgui delivers it through its `incoming-url` service (lgui
  commit `030bba1`), pinned in `Cargo.toml`; the handler turns it into a launch with
  `Origin::Url`.

## Registration

| Platform | What is registered | Notes |
| --- | --- | --- |
| Windows | `HKCU\Software\Classes\loog` with `URL Protocol`, `DefaultIcon` and `shell\open\command` = `"{app}\Loog.exe" -- "%1"`, from `installer.iss`, removed on uninstall | A task, selected by default, like the Explorer entries. The silent update keeps the installed tasks. Portable zip cannot register; a Settings button for the current executable is a later addition. |
| macOS | `CFBundleURLTypes` with scheme `loog` in the generated Info.plist | Takes effect when the app is first launched or moved to Applications. |
| Linux | `x-scheme-handler/loog` in `MimeType=` and `Exec=... %U` in the desktop file; `install.sh` runs `xdg-mime default loog.desktop x-scheme-handler/loog`; the `.deb` installs the desktop file and dpkg's desktop-database trigger refreshes it | `%U` hands files over as `file://` URLs, which an argument reads as the path they name. The AppImage has no registration unless the user integrates it. |

## Plan

Each step is independently shippable and has focused tests.

1. **Foundation (Windows).** `features/deeplink` parser and formatter;
   `launch.rs` recognizes URLs and `file:line:col`; pipe v2 with the COMPAT read of
   v1; `app/deeplink.rs` applies `Open` (file, position, folder policy); pipe
   handoff on focus. Tests: parser tables, formatter round trip, pipe framing,
   v1 body accepted, position clamping.
2. **Preview targets.** `deeplinks` in `PreviewDecl` with validation; `target` in
   `open`, `navigate`, `location`, `copy_link`; pending target for unstarted
   tabs; "Copy Loog link". Tests: manifest, packet builders, ordering of pending
   and live targets, reply parsing limits. A small fake worker in
   `tests/extensions` exercises the round trip. Then add the helper and the target
   keys to the DOCX, SQLite, PDF and CSV previews in `loog-extensions`.
3. **Registration (Windows).** `installer.iss` task and keys.
4. **Application routes.** `page`, `search`, `clone`, `git/commit`, `resource`,
   and the Extensions page's `install` and `query` parameters.
5. **Extension routes.** `loog:deeplink` WIT, manifest and activation, the
   host-drawn confirmation prompt and its queue, the SDK documentation and a test
   guest. Tests: the extension is not started or given parameters before
   confirmation, a declined link leaves no trace in the extension, the input
   guard window, and queue order.
6. **Other platforms.** Unix socket; Linux registration; the lgui event for
   macOS and its Info.plist entry.

Adopting targets in the DOCX, SQLite, PDF and CSV previews (in `loog-extensions`)
is a by-product of step 2, not part of the definition of done below.

## Definition of done

Decided 2026-12-03. The work ends when every criterion below holds, and not
before. Evidence has four kinds: **T** a focused unit test run on this machine
(Windows x64), **C** it compiles here, **CI** the three-host CI after the user
pushes, **M** a manual check by the user. Only **T** and **C** are claimed as
verified by the person doing the work; **CI** and **M** items are handed over as
a checklist and are never reported as done.

**Goal.** On Windows, Linux and macOS, a `loog://` link, a `file:line:col`
argument and a forwarded launch reach the running Loog window (or start one),
and every route in the table above works as specified, with extension routes
confirmed by the user each time and preview targets available to any preview that
declares `deeplinks`.

| # | Criterion | Evidence |
| --- | --- | --- |
| 1 | The URL and command-line parser and the formatter cover every route, bound and rejection in this document, including paths, `file:line:col`, the clone allow-list and `--` handling. A format then parse round trip returns the same request. | T |
| 2 | One `Launch` type carries all requests and its origin. `--trust` is honoured only from the command line. | T |
| 3 | The pipe framing carries v2 requests, still accepts a v1 body, and an unreadable body gets no acknowledgement. A window that does not own the channel claims it when it gains focus. | T |
| 4 | `open` places the caret (clamped), activates an open file, never replaces a dirty text with a preview, never creates a file, and a folder opens in its own window. | T |
| 5 | `page`, `search`, `clone`, `git/commit` and `resource` apply as specified, each with its refusal cases (unknown page, unsafe clone URL, repository not open, provider offline). | T |
| 6 | `deeplinks` in a preview declaration is validated. `target`, `navigate`, `location` and `copy_link` follow the limits and ordering rules, and a preview that does not declare `deeplinks` is never sent a target. A fake preview worker round-trips a link. | T |
| 7 | Extension routes: manifest and activation validation, the `loog:deeplink` interface and its limits, and a test guest. The extension is not started and receives no parameter before confirmation. A declined link leaves no trace in it. The confirmation queue, the input guard window and the default focus behave as specified. | T |
| 8 | "Copy Loog link" exists in the tab menu, the file tree menu and the commit list, and produces links the parser accepts. | T |
| 9 | The Windows installer registers and removes `loog://`, with the `--` guard in the command. Linux desktop file, `install.sh` and `.deb`, and the macOS Info.plist declare the scheme. The package scripts' own tests pass. | T on the generators; M on a real install |
| 10 | The Unix-socket channel and the Linux code compile and pass the tests that do not depend on the platform. The macOS open-URL path compiles against the lgui change. | CI |
| 11 | The Windows registry handler, the foreground behavior, a real browser link, and the look and feel of the confirmation prompt work on a real machine. | M |
| 12 | `docs/architecture/deeplinks.md`, `sdk/README.md`, `README.md` and `README.zh-CN.md` describe the shipped behavior. The Release Notes of each commit name the user-visible change. | review |
| 13 | Each step of the plan is one or more commits with a `Release Notes:` section and `COMPAT(...)` markers where this document names them, made after the step's focused tests pass. | git log |

**Named dependency.** macOS cannot receive a URL until lgui exposes an "open
URLs" event. Done 2026-12-03: lgui `030bba1` (pushed to `main`) adds the
`incoming-url` feature, `ApplicationContext::incoming_urls()` and, on macOS, a
`GURL` Apple event handler registered before the event loop runs. Windows and
Linux deliver nothing into it, since they start a process with the URL as an
argument. The macOS adapter was type-checked for `aarch64-apple-darwin` and has
not been run. Loog uses it from `0203fa5`: `Cargo.toml` pins that revision and
enables `incoming-url`, a handler turns each URL into a launch with `Origin::Url`, and
the generated Info.plist declares `CFBundleURLTypes`.

**Handover.** The final report lists criteria 9 to 11 as the checklist for the
user, with exact steps (what to install, what link to click, what to see), and
states which items were not run here and why. Loog cannot be built for Linux or macOS on
this machine (its C dependencies need those toolchains), so criterion 10 is proven by CI.
The Unix socket module was type-checked, with its tests, for `aarch64-apple-darwin` and
`x86_64-unknown-linux-gnu` in a separate crate; it has not been run.

Every commit needs a `Release Notes:` section with English user-facing bullets,
not `N/A`, for steps 1 to 6 as the behavior becomes reachable. Code added only for
older versions carries a `COMPAT(...)` comment with the reason, replacement and
removal condition, and says when none is scheduled. The two known cases are the
pipe v1 body above and previews that do not declare `deeplinks`
(`COMPAT(preview-deeplink-opt-in)`).

## Open questions

1. Should `loog://open?path=<folder>` ever replace the running window's
   workspace? This design says no (it opens a window, like `loog .`).
2. Decided 2026-12-03: every URL-origin link to an extension route is confirmed
   each time, with no remembered approval. Revisit only if real use shows the
   repetition to be a problem; do not add a session-wide allow without a separate
   decision.
3. Decided 2026-12-03: `install` needs no new state. The Extensions page puts the
   id in its filter and selects that entry in the list, so the detail view shows the
   registry entry and installing stays the user's click. A `version` is not used to
   pick a build; the page offers what the registry offers.
4. Decided 2026-12-03: no Settings button to register the scheme for a portable
   install. It is outside the definition of done. Windows installs from before
   the change have no `loog` handler until they are updated with the new task
   enabled.
