# Extension contribution points and context keys

Status: draft design note (2026-12-21), P2.1 of the [extension platform plan](extension-platform-plan.md).
Nothing here is implemented. Every interface is a candidate (`0.1.x`) until a named
driver ships on it.

This note first held a design for five fixed "surface" kinds, user-owned placement and a
dock prototype. That was withdrawn: it fixed where extension UI may live before any
driver needed it, which is the opposite of the plan's goal (a broad base, not a concrete
design). What stays is the record of what exists, the one generic mechanism that fixes no
position (context keys and `when`), and the rules for adding a contribution point later.

The boundary in [Shared extension UI](shared-extension-ui.md) applies. A contribution
point and a context key are general mechanisms. The application never names an
extension, a plugin kind, a shared key or a plugin's state.

## What exists

- **Public targets.** `statusbar.right`, `statusbar.start`, `statusbar.extensions`,
  `statusbar.problems` and `window.overlays`. An extension places a root at one with
  `loog:ui/tree` (`public-id`, `before`/`after`/`append`, `order`). `window.overlays`
  centers whatever is placed there and routes its clicks; the owner supplies visibility
  and dismissal (`overlays` in `src/ui/extension_widgets.rs`).
- **Preview surface.** A preview worker draws in an editor tab and can publish native
  status nodes at `statusbar.right`.
- **Context.** The only application context an extension can be matched against is the
  active document's path (`contexts` of a shared region).
- **Commands.** An extension declares commands and `extension.run` bindings. There is no
  `menus` contribution and no way to say "show this only when X".
- **Layout** is owned by `app/shell/arrangement.rs`.

## Position: base first, contribution points one at a time

- The base is the content primitive: a stronger node tree
  ([extension-node-tree.md](extension-node-tree.md)) and a pixel surface that is a node
  kind placed with the existing `tree.place`, not a new frame.
- No frame, dock, panel or overlay kind is designed ahead of need. `public-id`,
  `tree.place` and `window.overlays` stay as they are.
- A new contribution point (a place an extension may put a root or an action) is added
  only when a driver cannot be written without it. Each one is small, versioned
  separately, a `candidate` until that driver ships, and gets its own short note with:
  the driver that needs it, what the host owns (focus, dismissal, persistence, if any),
  what the extension owns, and its cost.
- Placement policy (who may move what) is decided with the first contribution point that
  needs it, not before.

## Context keys and `when`

This is the one mechanism that does not fix a position, so it can be built early.

A **context key** is a named value, bool, number or string, that menus, contribution
points and key bindings test with a `when` expression. It replaces the document-path-only
context for anything but shared regions, which keep theirs.

- **Namespaces.** `host.*` is written only by the application and describes host state:
  `host.editor.focused`, `host.editor.hasSelection`, `host.document.language`,
  `host.document.environment`, `host.panel.focused` and similar. An extension writes
  only keys under its own id (`<extension-id>.<name>`); the host refuses any other. The
  host never defines a key for one extension's benefit.
- **Expressions.** `!`, `&&`, `||`, `==`, `!=`, `in`, parentheses, and string, number and
  bool literals. No calls, no regular expressions. An expression is data in the
  manifest, validated at install.
- **Evaluation** is host-side, on change, with no callback to the extension. A key an
  extension sets is a side effect, unavailable during save participation, like service
  status.
- **Limits** (to be confirmed by measurement): keys per extension, key and value length,
  expression length and depth. They are bounded and refused with an error, never
  truncated.
- **Menus** are not designed here. Whether the host predefines menu places, or an
  extension declares its own, is decided with the first driver that needs a menu.

## Compatibility

- `loog:ui/tree` and the legacy `statusbar.*` mounts keep working with their existing
  `COMPAT` markers. This note schedules no removal.
- New manifest fields are optional. A manifest without them loads as before. Packages
  that declare them need an `engines.loog` minimum that supports them, as `theme` does for
  previews.
- Context keys are an independent, versioned interface. The base ABI does not change.

## What is still open

1. **Which contribution point comes first.** Decided by the first driver that is blocked,
   not in advance.
2. **Which `host.*` keys ship first.** Only those a driver needs.
3. **Whether a contribution can be shown without its extension running** (a persisted
   record) or only after activation. Decide with the first persistent one.
4. **Extension-to-extension contribution** to another extension's places. Not proposed.

## Order

1. Context keys and `when` evaluation (P2.2): data only, the first user-visible result.
2. Everything else waits for a driver.

One compile and one focused test per step: manifest validation and the evaluator in the
extension host crate.
