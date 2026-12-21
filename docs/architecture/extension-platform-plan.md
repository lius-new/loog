# Extension platform plan

Status: draft (2026-12-21). Nothing here is implemented. It answers
[issue #36](https://github.com/lius-new/loog/issues/36) against the code as of
`cd7ded99`, and it extends, not replaces, the [extensions roadmap](../extensions-roadmap.md).

The boundary in [Shared extension UI](shared-extension-ui.md) applies to everything
below: application capabilities are generic, and no plugin ID, shared key, server name,
status text or plugin-specific container or policy enters production application code.

## Position

Issue #36 asks that every user-facing capability have a path to being contributed,
observed, composed or replaced by an extension. The direction matches the boundary rule
above. The scope does not fit one plan, and the contract is not frozen. So:

1. Build by **driver extensions**. A contract is added only when a named, independently
   distributed extension cannot be written without it. No contract is designed for a
   list of areas.
2. Keep every new contract a **candidate** (`0.1.x`) until EXT-01 and EXT-02 close.
   Those need Linux and macOS evidence that cannot be produced from a Windows machine.
3. Decide per feature family which of the issue's four verbs it gets
   (contribute, observe, interoperate, replace). Not every family gets all four. Hot
   paths (typing, scrolling, painting) get observe and bounded enhance, never replace.

## State, checked against the code

Verified by reading the files named; "not found" means a search of the named place found
nothing, not that a full audit proved absence.

| Area | State |
| --- | --- |
| Language providers | 22 kinds in `ProviderKind`; answers join server replies. Deep. |
| Resource workspaces | `ResourceRef` and `EnvironmentKey`; SSH, WSL and Docker are extensions. Deep. |
| Data resources | Themes, snippets, language packs, highlight queries, locales. Deep. |
| Application services as data | Palette, notifications, recent list, Output, service status, deep links, settings. Deep. |
| Key bindings | The rewrite is **implemented** (`e22f97ef`); `src/features/keys` has base, Vim and user layers. `keymap.md` still says "Nothing ... is implemented yet": the header is stale. Version 1 layers are data only. **No manifest contribution of a layer was found** (`manifest.rs` has no `keymaps`/`layers`). |
| Workbench | `loog:ui/tree` places nodes next to public host nodes. `Contributes` has no view, panel, menu or status item. Layout is owned by `app/shell/arrangement.rs`. |
| Node tree | (`loog:ui/style` now adds layout, text roles and theme color roles.) `ui-kind` has seven kinds (`block`, `text`, `icon`, `button`, `row`, `column`, `text-input`); a description carries colors, size, padding and gap (`wit/loog-extension/world.wit`). No scroll, image, list, flexible layout or custom paint, although `lgui` has them. Budgets per instance: 256 nodes, depth 16, 64 operations per round; each change sends the whole node set. Public targets: `statusbar.*` and `window.overlays`. It can draw a status item or a simple dialog, not a sidebar. See [extension-node-tree.md](extension-node-tree.md). |
| Pixel surface | Preview protocol 2 lets a process draw BGRA frames in an editor tab and publish native status nodes. It is the only unbounded content primitive today, and it cannot leave the editor tab. |
| Custom documents | `previews` only: a read-only out-of-process renderer. No editable document model, dirty, save or undo contract. |
| Editor input | Commands get one captured snapshot and selection. `inbound` has document open, change, resync, close and save, but a `loog:editor/selection` interface for selection and focus (EXT-05). Vim is built in (`app/editor_vim.rs`). |
| Editor presentation | `highlights`, `inlay-hints` and `code-lens` exist. A search of `wit/` for `gutter` and `decoration` found nothing. |
| Search, Git, terminal | Built in (`features/search`, `features/git`, `features/terminal`); no extension hook found. |
| Command registry | Extensions declare commands and `extension.run` bindings. No typed registry of host commands that an extension, or another extension, can invoke. |
| Cross-extension services | `requires` and `recommends` metadata only. |
| Install and management | Commands only (EXT-07). No third-party package may be loaded before an install flow that asks first exists. |

### Corrections to the roadmap

The roadmap was reviewed in October and November. Two of its statements no longer hold
and should be corrected when this plan is accepted:

- **EXT-04** says the host does not use `crates/extension-api`. `src/app/extensions`
  imports `admission`, `budget`, `ledger` and `edit`. What remains is to find which
  prototype pieces are still unused (`scope`, `events`, `utf16`) and to take the
  measurements the item asks for.
- The key binding work in the roadmap's neighbors is finished, which removes it as a
  blocker for input extensions.

## Driver extensions

| Driver | Forces | Why |
| --- | --- | --- |
| **D1. Key scheme pack** (a layer of bindings) | Manifest layer contribution, layer ordering and removal, user-visible origin on the Keymap page | The engine already takes any list of layers. Cheapest first proof of "contribute" and "replace" with data only. |
| **D2. Task and test explorer** | A place to host a panel (the first contribution point it is blocked on), the node tree additions it needs (scroll, list, at least), context keys, a task or test provider family, a typed command registry, publishing state | No built-in feature to migrate, so no regression risk. Tests whether the provider model leaves language and workspace, and is the first user of the content primitive. |
| **D3. Modal editing** (Vim replaced by an extension) | Selection and focus events, an input hook with ordering and cancellation, transaction and undo rules, input modes as key-engine facts | The hardest and most revealing. Do not start before D1 and D2 have fixed the shape of contributions. |
| **D4. Structured data editor** (notebook or table) | An editable custom document: lifecycle, dirty, save, undo, tab integration | Largest risk; touches the document model. Last, and only with an approved design. |

Search, Git, terminal and debugging replacement are **not** drivers yet. They are built-in
features with users today; replacing them needs a migration plan of its own. Revisit after
D2 shows whether the provider model generalizes.

## UI model

Decided 2026-12-21. Data containers and fixed frames each cover little: a data container
can only show shapes the host foresaw, and a frame with no capable content cannot hold a
custom sidebar or dialog. Breadth comes from three layers together, as in other
extensible editors: an unbounded **content primitive**, many small **contribution
points** that host it, and **glue** (commands and context) that shows it without the host
knowing the extension. This plan builds the first and the glue as a base, and adds
contribution points one at a time when a driver needs them.

### Content primitive: host node tree first, pixel surface second

- **Main: strengthen the host-managed node tree.** The host keeps theme, accessibility,
  text input and layout, so extension UI looks and behaves like the rest of Loog. The
  tree today is too thin (see the state table). Growth is driven by drivers, not by a
  component wish list: each addition names the driver that cannot be written without
  it. Additions are new interfaces with their own version; the base `ui-description`
  does not change.
- **Auxiliary: generalize the pixel surface.** The protocol 2 surface becomes mountable
  in any surface, not only an editor tab. It is the escape hatch for canvases, charts and
  drag interaction until the tree can express them, and it validates the surface
  contracts early. Its cost stays with the extension (accessibility, text selection,
  theme redraw, composition input); a shared client library, as `loog-previews` already
  has for workers, spreads it.
- **Not chosen: embedded web rendering.** Its size, memory and attack surface conflict
  with the startup memory target.

### Contribution points: not designed ahead

This plan builds the base, not a set of frames. No dock, panel, overlay or menu kind is
fixed in advance, and no position is decided for extensions. Concretely:

- The existing `tree.place` with `public-id`, the `statusbar.*` targets and
  `window.overlays` stay as they are.
- The pixel surface becomes a node kind (a canvas node) placed with `tree.place` like any
  other node, rather than a new frame.
- A new contribution point (a place an extension may put a root or an action) is added
  one at a time, only when a driver cannot be written without it. Each is small,
  versioned separately and a `candidate` until that driver ships. It names who owns
  focus, dismissal and persistence, if anything needs owning. See
  [extension-surfaces.md](extension-surfaces.md).
- Placement policy (who may move what, how two extensions share a place) is decided with
  the first contribution point that needs it.

Drivers are acceptance checks for capabilities, not products. A driver passes when it
can be built from the base with no application change that names it.

### Glue

- **Context keys.** A set of facts (focus, selection, language, resource environment,
  and keys an extension publishes for its own use) that menus, surfaces and bindings
  test. Today the only context is the active document path. Host-defined keys describe
  host state only; the host never defines a key for one extension.
- **Menus and actions** are data (item, command, `when`). This is the one place where a
  data container is the right answer. Whether the host predefines menu places is decided
  with the first driver that needs one.
- **Data containers** stay for regions the host owns outright (service status, Output,
  palette, recent list). They are not the model for extension UI.

### Not planned

The host does not offer a query over its live UI tree. Needs of the form "place this
next to that" are met by contribution points added per driver; anchoring to a host
control, if a driver needs it, uses a small anchor catalog with stability levels.

## Phases

Each phase ends in something that compiles and has one focused test. Work in a phase may be
done in the order listed.

### Phase 0: groundwork

| Item | Content | Done when |
| --- | --- | --- |
| P0.1 | Correct `keymap.md` status and the roadmap's EXT-04 text. | The documents agree with the code. |
| P0.2 | **EXT-05.** Selection and focus events with a generation on the captured selection, and explicit lease release. A new interface or inbound variant that keeps the base ABI unchanged. | **Done (2026-12-21)** as `loog:editor/selection` (`acquire`, `release`, `poll`), with a guest test. A test guest receives selection changes in order and a stale generation is rejected. |
| P0.3 | List which `extension-api` pieces are used, and measure the large-edit commit time EXT-04 asks for. **Done** (2026-12-21, partial measurement): see the EXT-04 row of the roadmap. | A short table in the roadmap; measurement recorded with command and inputs. |

### Phase 1: contribute with data (D1)

| Item | Content | Done when |
| --- | --- | --- |
| P1.1 | Design note: `contributes.keymaps`, where a contributed layer sits, how the Keymap page shows its origin, how disabling removes it. **Written** (2026-12-21) as "Package layers" in [keymap.md](keymap.md). | Note reviewed. Scheme modes stay open. |
| P1.2 | Implement the manifest field and the layer load. Data only, no code. Reject unknown action ids with the reason shown. **Done** (2026-12-21): `contributes.keymaps`, layers between `loog` and `vim`. | A package with a layer changes resolution; removing the package restores the previous result. |

### Phase 2: workbench and a second provider family (D2)

Follows [UI model](#ui-model). Base only: the node tree grows, the pixel surface becomes
a node kind, and context keys arrive. Contribution points are added one at a time when a
driver is blocked, not designed here.

| Item | Content | Done when |
| --- | --- | --- |
| P2.0 | Design note: node tree growth, written as [extension-node-tree.md](extension-node-tree.md) (draft, awaiting review). Its first slice, `loog:ui/style` (layout, text roles, theme color roles), is implemented as a candidate. Start from what D2 and a short list of reference extension kinds (task runner, database client, chat panel, graph view) cannot draw today. Name the smallest additions (scroll and list first), their versioning, accessibility and theme behavior, and a per-node and per-round cost budget (the 64 operations per round limit applies). | Note reviewed. Every proposed addition names the driver that needs it. |
| P2.1 | Record, as [extension-surfaces.md](extension-surfaces.md): what exists, the rule for adding a contribution point (only when a driver is blocked, one at a time, each a candidate), and context keys. The earlier fixed-surface design and its dock prototype were withdrawn because they fixed positions in advance. | Note reviewed. No frame kind is designed. |
| P2.2 | Context keys and `when`. Data only, fixes no position: a key an extension sets and a condition on host or extension keys, evaluated host-side. Replaces the document-path-only context. Menus wait for a driver. | A test extension's condition changes with a key and is refused outside its own key namespace. |
| P2.3 | Node tree growth by what D2 and the reference kinds cannot draw: windowed list first, then scroll container, image and the rest of [extension-node-tree.md](extension-node-tree.md), each its own versioned interface. | A test extension draws a 10,000-row list that scrolls within the node budget. |
| P2.4 | Pixel surface as a node kind (a canvas node) placed with the existing `tree.place`. Record what the extension must do itself (accessibility, selection, theme). **First slice done** (2026-12-21): `loog:ui/canvas`, frames drawn by the guest. A worker process drawing into a node stays open until a driver cannot draw in the guest. | A test extension presents frames and receives pointer input on a canvas placed where `tree.place` already allows. |
| P2.5 | Contribution points on demand. When a driver is blocked on a place (a panel host, a dialog with focus rules, a menu), add that one point with its own short note, owner rules and `candidate` status. `window.overlays` already centers content and routes clicks; focus trap, Esc, IME and anchoring are added only if a driver needs them. | Each added point is named by the driver that needs it and ships with one focused test. |
| P2.6 | Task and test provider family: discovery, run, cancel, results, with resource-aware routing and a user-chosen default. Built on the existing task and process interfaces. **First slice built** (2026-12-21): `loog:tasks/runnables`, [extension-tasks.md](extension-tasks.md); the D2 acceptance run waits for D2. | D2 runs a real project's tests and shows results in its panel without application code that names it. |
| P2.7 | Typed command registry: public commands with argument and result types, availability, cancellation. **Built** (2026-12-21) as a candidate: [extension-commands.md](extension-commands.md); not shown with a real second extension, which waits for D2. | D2 invokes a host command and another extension's command. |

### Phase 3: input and editing behavior (D3)

| Item | Content | Done when |
| --- | --- | --- |
| P3.1 | **Written** (2026-12-21): [extension-input-hooks.md](extension-input-hooks.md), with the guest round measured (about 19 µs); the queue crossing is measured too (p95 0.35 ms). Was: design note on code in key layers: input modes as key-engine facts, hook preconditions, ordering, cancellation, conflict rules, undo grouping. Includes a budget for the guest round trip on a keystroke. | Note reviewed, with a measured latency target. |
| P3.2 | Implement the smallest hook that lets D3 own one mode. Vim stays built in and stays the default. **Built** (2026-12-21) without waiting for an answer: see the input-hooks note. | D3 provides a mode; disabling it restores the built-in behavior. |
| P3.3 | Decide whether built-in Vim moves to an extension. **Decided: no, not now** (see the input-hooks note). | A written decision with the measured cost. Not assumed. |

### Phase 4: custom documents and presentation (D4)

Gated on a design note that covers document lifecycle, dirty state, save, undo, tab
integration and recovery, and on decorations (gutter, inline widgets) only if D2 or D3
needs them. No work starts before the note is approved.

### Parallel: blocked items

EXT-01, EXT-02 and EXT-07 remain on the roadmap's critical path. They cannot be closed
here (no Linux or macOS), and the install flow is a product decision. Until EXT-02 closes,
every contract in this plan stays a candidate and no third-party package is promoted as
supported.

## Rules for every change in this plan

- Write the design in `docs/architecture/` before code.
- New capabilities are separate interfaces with their own version. The base ABI does not change.
- Every compatibility branch gets a `COMPAT(<reason>)` comment with its retention reason,
  replacement and removal condition. Say when no removal is scheduled.
- Drivers live in `loog-extensions`, not in this repository. No driver id appears in
  application code or tests of application code.
- One compile and one focused test per change. No broad suites unless a change needs them.
- Do not launch the application for visual checks; the user checks visuals.

## Risks

- **Contract churn.** Frozen late, candidate contracts may be rewritten. Mitigation:
  few contracts, each backed by a driver.
- **Hot paths.** A guest round trip per keystroke may be too slow. P3.1 sets a measured target
  first; if it fails, input stays data and bounded enhancement.
- **Compatibility debt.** Existing `COMPAT` markers have no removal schedule. Each new
  interface adds to them. Review the list before adding more.
- **Node tree ABI.** Every node property added becomes a contract. Mitigation: each
  addition is a separate versioned interface tied to a named driver, and stays a
  candidate until that driver ships.
- **Pixel surface cost spreads.** Opening it to more surfaces moves accessibility, theme
  and input work to more extensions. Mitigation: a shared client library, and growing
  the node tree so common needs leave the pixel path.
- **Overlay.** Focus trap, Esc, IME and key conflicts with the editor are host work, and
  the hardest contribution point. It is added only when a driver needs it.
- **JavaScript cost.** The JS runtime is 11.7 MiB with a 9.2 s cold compile. Drivers that
  need low latency should be Rust guests.
- **Scope.** The 11 areas in the issue are a capability audit, not a backlog. Areas not
  named in a phase are deferred, not accepted.

## Mapping to the issue

| Issue area | Plan |
| --- | --- |
| 1 Workbench and UI | UI model, P2.0 to P2.5 |
| 2 Editors and document types | Phase 4 |
| 3 Editing behavior and input | P0.2, P1, Phase 3 |
| 4 Editor presentation | Phase 4, only if a driver needs it |
| 5 Workspaces and resources | Already deep; resource UI contributions follow P2.5 |
| 6 Language intelligence | EXT-11, EXT-12 on the roadmap |
| 7 Replaceable services | P2.6; search, Git, terminal deferred |
| 8 Commands, state, events | P0.2, P2.2, P2.7 |
| 9 Integration services | EXT-14, EXT-15 on the roadmap |
| 10 Extension interoperability | After P2.7; services between extensions not scheduled |
| 11 Compatibility, distribution | EXT-01, EXT-02, EXT-07 on the roadmap |

## Open questions

1. Should built-in Vim ever move to an extension (P3.3), or only be replaceable?
2. Which of search, Git and terminal, if any, should become replaceable, and when?
3. Where do driver extensions get their CI, given the contract is not frozen?
4. Which node tree additions after scroll and list (image, flexible layout, custom paint)
   does the first set of drivers actually need? P2.0 answers this; do not guess earlier.

Resolved: the content primitive is the host node tree first and the generalized pixel
surface second (see [UI model](#ui-model)).
