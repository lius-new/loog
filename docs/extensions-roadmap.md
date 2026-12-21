# Extensions: state and roadmap

Originally reviewed on 2026-10-31; SDK/client cleanup updated on 2026-11-04.
Other roadmap evidence below retains its original review scope.
The development guide is [tests/extensions/README.md](../tests/extensions/README.md)
and the binding guide is in [sdk/README.md](../sdk/README.md). The
contract is `wit/loog-extension/world.wit`; it is a candidate and **not frozen**.

Keep the states apart. An *implementation gap* has an identifiable source
limitation. *Blocked* work cannot be done until evidence that does not exist yet
is produced. When closing an item, record the source commit, platform and
toolchain, the command, the inputs and the result; "the code is written" is not
evidence.

## What works today

| Area | State |
| --- | --- |
| Packages | Folder with `manifest.json` under the per-user `extensions` directory; manifest checked on load (ids, paths, capabilities, events, settings, servers). Resource-only packages need no component. |
| Runtime | Wasmtime component model, one instance per package, bounded rounds (`dispatch`), epoch interruption, memory limits, precompiled component cache. Rust and JavaScript guests run on **Windows x64 only**. |
| Commands, edits | Commands and `extension.run` key bindings, captured document and selection, atomic edits through the shared workspace transaction, one undo step. |
| Providers | Diagnostics, formatting, completion (+ resolve), save participants, hover, definition, document outline, signature help, inlay hints, code actions. Answers join the language servers' replies, so the existing UI shows them. |
| Host abilities | Settings (user and project), storage, bounded file read and find, bounded `GET`, create/rename/delete files with undo on failure, tasks (programs without a shell), published diagnostics. |
| Trust and grants | Folders are untrusted by default; the innermost open folder decides. Loog asks about each open folder nobody has decided on, one at a time, and remembers the answer, a "no" included. While open folders are declined the title bar shows a "Restricted" note; clicking it asks again. Running programs needs the package grant and a trusted folder; nothing else is asked per folder. |
| Language servers | A package's declared servers start only where all three of those hold, and are stopped at once when any of them changes. |
| Data resources | Themes (palette, terminal colors, syntax styles), snippets (completion list) and language packs (`tree-sitter.json` inside the package, refreshed after extension operations). Each file is accepted or rejected on its own, with the reason. |
| Management | `workspace.show_extensions`, `ReloadExtensions`, `RetryExtensions`, `StopExtensions`, trust and tool commands. |

## Blocked

| ID | Remaining work | Completion condition |
| --- | --- | --- |
| EXT-01 | Linux x64 and macOS evidence for the Rust and JavaScript guests, process tasks (process groups) and language servers. | Run `node scripts/extensions/test.mjs` on both platforms and record the results in [the guide's platform table](../tests/extensions/README.md). A platform that was not run counts as failing. |
| EXT-02 | Freeze the public contract: signatures, budget defaults (queue, snapshot lease, receipt retention), compatibility matrix, and the final decision record for the asynchronous model. | Needs EXT-01. Then add a second contract version and fixtures for old component on new host and new component on old host (today only one version exists, so those pairs cannot be tested), and write the decision. |

## Implementation gaps

| ID | Remaining behavior | Current evidence and completion condition |
| --- | --- | --- |
| EXT-03 | Runtime verification. | JavaScript memory limit and fuel are untested; re-entry protection inside a round and the "idle wait does not hold the Store" property are not verified; binary size and memory increase of the runtime are not measured. Add tests or measurements for each. |
| EXT-04 | Prototypes partly wired in. | The host now uses `admission`, `budget`, `edit`, `error`, `events` and `ledger` of `crates/extension-api`. `scope` (scope and generation) and `utf16` are not used outside the crate. Decide whether to connect or delete them. UI-thread commit time of large edits, measured 2026-12-21 (debug build, one document, `cargo test -p loog --bin Loog -- --ignored --nocapture measure_large_edit_commit_time`): 1 MiB with 1 edit 0.7 ms; 1 MiB with 1000 edits 8.7 ms; 4 MiB with 4000 edits refused by the default admission limits in 17 µs. Not measured: background preparation, many files, long lines, many cursors. |
| EXT-05 | Selection and focus events; selection lease. | Done as `loog:editor/selection` (events, leases, stale leased edits refused). Was: only document open/change/close events. Add selection and focus events with a generation on the selection a command captured, and explicit lease release. |
| EXT-06 | Activation on language demand. | Providers wake from their declared selector, but the subscription baseline for a language-driven wake-up is missing. The first event after activation must follow a baseline. |
| EXT-07 | Management UI. | Only commands exist. Add per-extension stop/retry, a persistent "disabled" state, a page that shows permissions and failures, and a confirmation flow for grants. Local packages are currently granted everything they declare (decision record in the design notes); a real install flow must ask first, and no third-party package may be loaded before it exists. |
| EXT-08 | Debugging. | Guest errors do not consistently include source positions. Add maps, error positions in the log, and reuse of grants in a development mode. |
| EXT-09 | Resource contributions: the rest. | Official default themes and language resources are not packages; version selection between bundled and independently updated resources, a deterministic rule for conflicts other than "the user chose", and removal/fallback are unspecified. The active package set refreshes language packs and open-file recognition in the running editor. |
| EXT-10 | Language server install and update. | Declared servers run an existing program; download and install steps, pinned sources with checksums, and the official servers as package declarations are not done. They must go through the same grants as running a program. |
| EXT-11 | More language providers. | References, implementation, type definition, workspace symbols, call and type hierarchies, code lens, folding and selection ranges. Several providers for one feature are ordered by source rank only; add a user-configurable order, and one chosen formatter per language. |
| EXT-12 | Save participants. | Order is the provider id; add user-configurable order and multi-file batches. While a participant runs, only calls with side effects are refused: the instance's other callbacks are not paused. |
| EXT-13 | File operations. | Writing the content of an existing file still goes through text edits only; moves across volumes are not verified; there is no UI to recover from an interrupted run (only a note file and a recovery folder). |
| EXT-14 | Network and tasks. | `GET` only, no response headers or `POST`. Tasks run with a clean environment and a short allow list of variables; the non-Windows process-group path is untested (see EXT-01). |
| EXT-15 | Settings. | Settings files are read at start and on reload, not watched; only the first workspace folder supplies project settings. |
| EXT-16 | Workspace transaction service. | LSP and extensions share the text step; file resource steps and save transforms still live in `app/language_ui/edit.rs`. Move them so there is one implementation. |

## SDKs and performance

| ID | Remaining behavior | Current evidence and completion condition |
| --- | --- | --- |
| EXT-17 | Removed from scope (2026-11-04). | The TypeScript SDK and the three old TypeScript language clients have been removed after Rust migration. No TypeScript SDK publication is planned. |
| EXT-18 | Rust SDK. | The Rust test guest is hand written. Consider reusable Rust helpers for context, futures resuming across rounds, receipts and RAII leases; the current clients use generated WIT bindings directly. |
| EXT-19 | Performance regression. | `crates/extension-host/tests/measure.rs` is a manual, ignored measurement (Rust compile 31 ms, JavaScript component 11.7 MiB and 9.2 s cold compile). Turn it into a check with thresholds that runs in CI, and keep the precompile cache a hard requirement for JavaScript. |

## Order of work

1. EXT-01, then EXT-02: nothing else may freeze the contract before they close.
2. EXT-07 (install flow and management): required before any third-party package is installable.
3. EXT-10 and EXT-09 together: official languages and servers as packages.
4. EXT-03 to EXT-06 and EXT-16: runtime depth and the single transaction path.
5. EXT-11 to EXT-15, EXT-17 to EXT-19 as demand appears.
