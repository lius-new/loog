# Extension node tree growth

Status: draft design note (2026-12-21), P2.0 of the [extension platform plan](extension-platform-plan.md).
Nothing here is implemented. Every interface below is a candidate (`0.1.x`) until a named
driver ships on it.

The boundary in [Shared extension UI](shared-extension-ui.md) applies: nothing here names a
plugin, a plugin kind or a plugin's state. Additions are general widgets and general
layout, never a "test tree" or a "chat message".

## Why

The plan's [UI model](extension-platform-plan.md#ui-model) makes the host-managed node tree
the main content primitive for extension UI. Today it can draw a status bar item, not a
side panel. This note says what to add, in what order, what each addition costs, and what
to measure before and after. It does not decide where a tree is mounted (contribution
points are added per driver, see [extension-surfaces.md](extension-surfaces.md)) or what a canvas is (see [Not in this note](#not-in-this-note)).

## What exists

Read from the code at `cd7ded99`.

**Vocabulary.** `ui-kind` has seven kinds: `block`, `text`, `icon`, `button`, `row`,
`column`, `text-input` (`wit/loog-extension/world.wit`). Only `block`, `row`, `column`
and `button` may have children (`crates/extension-host/src/ui.rs`, `Tree::create`).

**Properties.** A description has `id`, `text`, `icon`, `foreground`, `background`
(raw RGB), `width`, `height`, `padding`, `gap`, `visible` and `label`. A container is a
flex row or column with `gap` and uniform `padding`; nothing else of the renderer's flex
layout is reachable (`container_element` in `src/ui/extension_widgets.rs`). A node cannot
grow, shrink, align, justify, wrap, be constrained to a minimum or maximum, or scroll.
Text cannot choose a weight, a size role, a monospace face, truncation or wrapping.

**Events.** `click`, `input` (at most 4096 bytes), `selection`, `visibility`, `focus`.
Continuous kinds coalesce; the queue holds 512 (`src/app/extensions/ui.rs`). There is no
scroll, key, activate, context-menu, expand or drop event.

**Budgets, per extension instance.** 256 live nodes, depth 16, 64 operations per round,
64 KiB of text in total, text and labels at most 4096 bytes each, sizes at most 4096,
`padding` and `gap` at most 128, unique node ids, at most 16 animated nodes.

**Transport.** Each change replaces the whole set: `Tree::take` clones every node and
`ExtensionWidgets::replace` swaps the extension's list. The model shares unchanged
subtrees (a test asserts `Arc::ptr_eq` for them), so the renderer is not rebuilt for
what did not change; what a single-label change still costs is the clone and the walk
of every node of the instance. That is linear in the live nodes and is not measured yet.

**Where trees go.** Public targets today: `statusbar.right`, `statusbar.start`,
`statusbar.extensions`, `statusbar.problems` and `window.overlays`, a window-sized layer
that centers what an extension places in it and leaves the owner to supply content,
visibility and dismissal (`overlays` in `src/ui/extension_widgets.rs`). So a basic
overlay target already exists; a dock panel does not.

**Substrate.** `lgui`, which draws the tree, already has a scroll view, a virtual list, an
image element, grid cells, wrapping, and custom paint. The extension tree exposes none of
them. The gap is the contract, not the renderer.

## What a driver cannot do today

| Need | Task and test explorer (D2) | Data client | Chat panel | Graph view |
| --- | --- | --- | --- | --- |
| Scroll a column larger than its panel | yes | yes | yes | no |
| Thousands of rows (more than 256 nodes) | yes | yes | yes | yes |
| Selection, keyboard navigation, activation | yes | yes | no | no |
| Expand and collapse a hierarchy | yes | maybe | no | no |
| Column layout that follows panel width | no | yes | no | no |
| Text roles: weight, mono, truncate, wrap | yes | yes | yes | no |
| Theme-following colors | yes | yes | yes | yes |
| Context menu request on a row | yes | yes | yes | no |
| Images | no | maybe | yes | no |
| Rich text runs | no | no | yes | no |
| Free drawing, pan, zoom, drag | no | no | no | yes |

D2 is the only named driver. The other columns are reference kinds that keep the choices
honest; they are not commitments, and no addition below is justified by them alone.

## Proposal

Additions come in tiers. A tier is built only when a driver is. Within a tier, items are
independent interfaces with their own version; the base `ui-description` does not change
(see [Compatibility](#compatibility)).

### Tier 1: needed by D2

**T1.1 Layout and text style. Implemented (candidate) as `loog:ui/style@0.1.0`**, one
`set(node, style)` that replaces the whole style; `none` restores the defaults. Covered:
`grow`, `shrink`, `align-self`, `align-items`, `justify`, `wrap` for containers; text
`family` (mono, sans), `size` (small, normal), `weight` (regular, semibold, bold) and
`wrap`; colors (T1.2). Not yet: minimum and maximum size, per-edge padding, truncation
and a line limit; they wait for a driver that needs them. Text roles map to the
application's text styles, so a font-size change reaches extension text without the
extension knowing.

**T1.2 Theme roles for color. Implemented (candidate)** in the same interface. The
role-to-color mapping is one function shared with the preview theme snapshot
(`role_rgb`), so a role is one color for a worker and for an extension tree. A color
may be a role name or an RGB value. Roles are the set the preview protocol already hands
to workers (`background`, `panel`, `surface`,
`foreground`, `mutedForeground`, `border`, `hover`, `selection`, `selectionForeground`,
`accent`, `accentHover`, `onAccent`, `scrollbar`, `warning`, `error`), resolved by the
host at paint time. An extension that uses roles needs no theme event and no redraw.
Raw RGB stays for data colors (a diff swatch, a syntax class).

**T1.3 Scroll container.** A node that clips its content and scrolls it, drawn by the
host's scroll view, with the host's scrollbar and wheel and touch handling. Scrolling is
retained and never calls the extension per frame. The extension may read and set the
offset, and gets a coalesced `scrolled` event for state it wants to keep.

`lgui`'s scroll view takes the content size as an argument; it does not measure flexible
children. A scroll container over free children therefore needs a content measurement
the renderer does not have today. The windowed list (T1.4) knows its content size
(`count` times `row-height`), so it is built first, and a general scroll container follows
with a measured content size, or with an explicit `content-size` the extension gives.

**T1.4 Windowed list.** A node that stands for `count` rows of known height (fixed height
first; variable height is a later item). The host owns scroll position, the visible
range, row recycling and the scrollbar. The extension owns row content:

1. It creates the list with `count` and `row-height`.
2. The host sends `range(first, last)` for the visible rows plus an overscan, coalesced.
3. The extension creates or updates the row subtrees in that range and removes the ones
   out of range. Row nodes carry their `index`.
4. Only live row nodes count toward the node budget, so a list of 100,000 rows costs as
   many nodes as are visible.

Selection, keyboard navigation (arrows, Home, End, page keys, type-ahead later) and focus
ring are the host's. The extension receives `selected(index)`, `activated(index)` and
`context-menu-requested(index, position)`; it never sees key codes for them. A hierarchy
is a list of rows with `depth` and an `expanded` flag that the extension flips on
`toggled(index)`; the host draws indentation guides if asked, and nothing else about
hierarchy.

**T1.5 Semantics.** Roles for what the new widgets are (`list`, `list-item`, `scroll-area`),
selected and expanded state, and accessible names, so a screen reader sees the same thing
as for host lists. This is not optional work after the fact: it is the reason to prefer
host-drawn content over the pixel surface.

### Tier 2: when a driver needs it

- **T2.1 Image.** From bytes the extension holds or a resource it names, with a size cap,
  decode off the UI thread and a placeholder. Reuses the host's image loader and bounded
  cache.
- **T2.2 Variable-height rows** in the windowed list, with an estimate and measured
  correction. Needed by a conversation view, not by D2.
- **T2.3 Column layout** for a list: header, column widths the host can resize, rows laid
  out against them. Needed by a table-like driver.
- **T2.4 Rich text runs** inside a `text` node: spans with weight, role color and link.
  Wrapping and selection are the host's.
- **T2.5 Drop and drag** of rows, with the payload opaque to the host.

### Tier 3: only if the pixel surface proves insufficient

**T3.1 Display list.** A retained list of drawing commands (rectangle, line, path, text,
clip, transform) the host interprets, with pointer events mapped back. The extension does
not run per frame; it replaces the list. Considered only for a driver whose drawing must
sit inside the native tree and cannot use the pixel surface. Until then the answer to
"I need to draw" is [the pixel surface](extension-platform-plan.md#content-primitive-host-node-tree-first-pixel-surface-second).

## Interface shape (sketch)

Names and records are not final.

```text
loog:ui/style@0.1.0     set-layout(node, layout), set-text(node, text-style),
                        set-colors(node, colors)           -- T1.1, T1.2
loog:ui/scroll@0.1.0    create(parent, spec) -> node, scroll-to(node, offset),
                        event scrolled(node, offset)       -- T1.3
loog:ui/rows@0.1.0      configure(node, spec), row(node, index), poll() -> events
                        event range | selected | activated  -- T1.4 (first slice;
                        toggled and context-menu come with a driver that needs them)
```

New nodes join the same instance-owned tree as base nodes, share ids and ownership, and
are placed with the existing `loog:ui/tree` interface, or at a contribution point once a driver adds one.
Events arrive through the existing inbound queue as new variants of an independent
interface, so a guest that does not import the interface never sees them.

## Budgets and transport

The existing budgets stay the defaults. These need decisions backed by measurement, not
guesses; P2.0 sets what to measure and P2.3 reports it.

- **Operations per round.** A scroll step of a windowed list may create or update several
  dozen nodes, and 64 operations per round would block it. Propose a batch operation
  whose cost is the number of changed nodes, with its own budget, separate from the
  per-call budget. The number is set from the measurement below.
- **Live nodes.** 256 is per instance. A panel and a status item should not share one
  pool. Propose the budget be per root, with a global cap per extension. The list's
  row-recycling keeps the live count near the visible count.
- **Snapshot transport.** Only if measurement 1 shows the clone and walk matter once a
  windowed list keeps a few hundred nodes live, replace the whole-set `replace` with a
  diff (created, updated and removed nodes since the last send). It is host-internal and
  has no ABI effect. The renderer already shares unchanged subtrees, so this is not
  assumed to be needed, and it is not built before the measurement.
- **No per-frame guest work.** Scrolling, selection, hover and focus are host-side. The
  extension is called only for range changes and discrete events.

Measurements, each recorded with its command and inputs when taken (one run per change,
not a suite):

1. Bytes and time to send one changed label with 50, 256 and 1,000 live nodes, before and
   after the diff transport.
2. Time from a wheel step to the next frame for a 10,000-row list whose row subtree is
   four nodes, including the guest round trip for `range`.
3. Resident memory of one idle panel of 256 nodes and of one windowed list of 100,000
   rows, against the application's startup memory target.

If measurement 2 exceeds a frame at the display's refresh rate, the overscan must grow,
or rows must be pre-built, before the interface ships.

## Compatibility

- The base `ui-description`, `ui-kind` and `ui-event` are unchanged. A guest built against
  the base keeps its meaning.
- Every new capability is a separate interface with its own version, imported by new
  components, like `loog:ui/tree` and `loog:ui/shared`. Unknown versions are rejected.
- Roles for color and text size are additive. An old extension that sets raw RGB and
  explicit sizes is unaffected.
- No new compatibility branch is added. The existing `COMPAT(legacy-ui-mount)` and
  `COMPAT(base-extension-world)` markers are untouched; this note schedules no removal.

## Application and plugin boundary check

Each addition is a general widget or general layout property: scroll, list, row, text
role. None names a plugin, a language, a server, a state or a shared key. Selection and
keyboard navigation in a list are host behavior for every list; the extension gets
indexes, not key codes. Theme roles are the application's, not a plugin's.

## Not in this note

- **Where a tree is mounted** (panel, overlay, editor tab) and how the user places it:
  not designed ahead; a contribution point is added when a driver is blocked (P2.5).
  `window.overlays` and `statusbar.*` are the only targets today.
- **Overlay focus, Esc and composition rules:** P2.5, only if a driver needs them.
- **Context keys:** P2.2. Menus wait for a driver.
- **A table widget, a chart, a canvas:** a table is T2.3 on top of the list; the rest is
  the pixel surface or T3.1.
- **Multi-line editable text.** Text editing belongs to the editor's documents. A tree
  gets only the existing single-line `text-input`.

## Done criteria for P2.0

- This note reviewed by the maintainer, with the tiers accepted or changed.
- Each Tier 1 item has its driver (D2) named and the reference extension need recorded.
- The three measurements are specified; nothing in the interface is frozen until P2.3
  has taken them.

## Order after approval

1. T1.1 and T1.2 (style and theme roles). **Done as a candidate** (2026-12-21): the host
   crate validates and stores the style (`Tree::set_style`, bounds on `grow`/`shrink` and
   RGB), the application maps it, and the renderer applies it. One host test and four
   renderer tests cover it. Text wrapping is checked on the painted node's style only:
   the test text environment has no shaper, so wrapped height is not verified. Nothing
   here was checked visually.
2. T1.4 windowed list (P2.3). **Done as a candidate** (2026-12-21): `loog:ui/rows`, fixed row
   height, an explicit list size, click select and activate, no keyboard yet, no T1.5
   semantics yet.
3. T1.3 scroll container (P2.3). **Done as a candidate** (2026-12-21): `loog:ui/scroll`,
   vertical, with the content height stated by the extension, so no measurement is
   needed. No offset read or set and no `scrolled` event yet.
   Tested against a node placed where `tree.place` already allows; no new frame.
4. Canvas (P2.4). **Done as a candidate** (2026-12-21): `loog:ui/canvas`, guest-drawn frames and pointer/wheel input.
5. Measurement 1; the diff transport only if it shows a cost.

Each step is one compile and one focused test: validation and ownership in
`crates/extension-host` (the existing tree tests), rendering in
`src/ui/extension_widgets/tests`.

## Decisions on the questions this note raised

Taken 2026-12-21 so the work can proceed; each can be reopened by a measurement.

1. **Live-node budget: per root, with a cap per extension.** A panel and a status item
   should not share one pool of 256. The numbers are set after measurement 3.
2. **List rows are free subtrees**, not a restricted template. A template is a second
   widget language; a subtree reuses the one the extension already writes. The cost is a
   guest round trip per range change, which measurement 2 bounds. If it fails, add
   overscan before adding a template.
3. **D2's first version uses fixed row height.** Result output with wrapped lines uses a
   scrolled text node, not list rows. Variable height (T2.2) waits for a driver that needs
   it.
4. **Text roles are the UI set** (`family`, `size`, `weight`), separate from the editor
   and terminal fonts, so a UI-size change does not move the editor and the reverse.

## Open questions

1. Whether minimum and maximum size and per-edge padding are needed by D2, or can wait.
2. Whether `grow` on a node without a height should be the default for `column` children
   that hold a list, to avoid the extension having to state it.
