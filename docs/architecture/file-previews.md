# File preview surfaces

Loog owns the editor tab, the file snapshot, input routing and the preview
process. The extension owns file decoding, state, layout and drawing. A
preview process lives for one editor view and receives the file bytes once.
Splitting a tab creates an independent session.

Installing or enabling a package registers its file associations. Loog opens
the renderer when its preview is shown, so inactive restored local tabs keep
only file metadata until they are shown. Closing the view or disabling its
extension ends the process.

## Registration

An installed extension registers `contributes.previews`. Each entry has a
`protocol` of `1` or `2`, a list of lowercase file suffixes, a `program` rooted at
`${extension}/` or a declared `${runtime.<name>}/` dependency, and optional
fixed `args`. The package declares `process.execute-tool`. Loog resolves the
program with its existing package permission and runtime rules.

An entry may also have a `label` of 1 to 32 characters, what the preview is called
in "Open as …", such as `Table`. Without one Loog says `Preview`.

Protocol 2 allows a preview session to contribute native status bar nodes. The
session owns their text, icons and behavior. Loog uses its general extension UI
renderer and mounts the active view's contribution at `statusbar.right`.
Switching views selects the new view's nodes, including when two views preview
the same file. Closing a view, failing its session or disabling its extension
removes its nodes. Declaring the contribution starts no extra process.

## Opening a file as text

A file an extension previews can also be opened as the text editor shows it, and back.
The application offers this, not the extension, because the extension is not running
while its file is shown as text. It is one action, `preview::ToggleSource`, in the tab
context menu, the command palette and the file tree's context menu, named `Open as Text` for a
file in its preview and `Open as <label>` for a file in its text. In the file tree, a file that is
not open is opened as text.

The option follows the extension's life. For a file in its text it exists only while an
extension that is installed and enabled previews the file's suffix, and it is gone when
that extension is disabled or removed. A file in its preview is switched back to its text
when its extension is disabled or removed, so no tab is left on a surface nothing draws.

The switch changes the file's document in place: its tabs, panes and views stay. Text
with changes that are not saved is not replaced by a preview, and the application says so.
Switches wait for each other and for a file being opened, so one does not cancel another.
The choice is not remembered: a restored tab, or a file opened again, is previewed when an
extension previews it.

## Requests

The host writes a four-byte little-endian JSON byte length followed by the UTF-8
JSON message. The first message is `open`. Exactly `length` file bytes follow
it. The remaining messages carry no extra bytes.

| Kind | Fields |
| --- | --- |
| `open` | `viewport: {width, height}`, `length` |
| `resize` | `viewport: {width, height}` |
| `pointer` | `x`, `y`, `phase` (`down`, `up`, `move`), optional `button` (`primary`, `secondary`, `middle`), and `shift`, `ctrl`, `alt` or `meta` set to `true` while that modifier is held |
| `wheel` | `x` and `y` deltas, and `ctrl` or `meta` set to `true` while that modifier is held |
| `key` | `key` (character or named key), `ctrl`, `shift`, `alt`, `meta` |
| `text` (protocol 2) | `id` of the registered control and `event` (`preedit`, `commit`, or `cancel`). A preedit or commit carries `text`. A preedit also carries `cursor`, a UTF-8 byte range `[start, end]` or `null`. |
| `ui` (protocol 2) | `id` from the session's published button, `event: "click"` |
| `tick` (protocol 2) | none; sent once after the `wake` delay of the last reply passes with no other event |
| `paste` | `text`, the system clipboard's text cut to the length the last reply asked for; sent once, right after a reply with `paste` |

Protocol 2 also includes `protocol: 2`, `ticks: true`, `copy: true` and `paste: true` on the
opening message. A worker that sees `ticks` may ask for a `tick`, one that sees `copy` may ask for
text to be copied, and one that sees `paste` may ask for the clipboard's text. An older host omits
them, and the worker must then work without.

A preview is not an editor. While one is shown, the editor's shortcuts (copy, cut, paste, select
all, undo and the rest) and the shortcuts that change the editor or terminal font do not apply, so
those keys reach the preview as `key` messages and it decides what they mean. The application's own
shortcuts, such as the drawer, the palette and the tabs, still work. The preview reads the clipboard
and writes to it itself through `paste` and `copy`; it does not depend on any particular key.
A primary-button press in a preview is followed until it is released. While it
lasts, pointer moves and the release reach the preview wherever the pointer is,
including outside the preview and the window, as coordinates that are negative
or beyond the viewport. A drag therefore does not stop at an edge.

Viewport dimensions and pointer coordinates use physical framebuffer pixels.
The host sends viewport dimensions between 1 and 2048 per edge. A file
snapshot is at most 64 MiB. The host may coalesce pointer motion.

## Replies

For protocol 1, write two little-endian unsigned 32-bit integers for width
and height, followed by exactly `width * height * 4` premultiplied BGRA bytes,
in row order from top to bottom. Respond to `open` and `resize` with a frame
matching the requested viewport. To acknowledge an input that did not change
the view, return eight zero bytes.

For protocol 2, write a little-endian unsigned 32-bit JSON byte length followed
by a UTF-8 object containing `width`, `height` and optional `status`. Append the
same BGRA pixels when the dimensions are nonzero. Both dimensions must be zero
to omit the frame. The first reply and each resize still require a frame.
Omit `status` to leave the previous publication in place. A `status` object has
a `gap` in logical pixels and an `items` list, which can be empty to clear the
publication. An item provides a session-local `id`, a `kind` of `text`,
`button` or `icon`, and optional `text`, `label`, `icon` and `width`.
The JSON header is limited to 16 KiB and the list to 16 items. Loog routes
button events only to the current owner. The worker decides whether the click
updates the UI, the frame, or both.

A protocol 2 reply header may also carry `wake`, a delay in milliseconds from 1
to 5000. If no other event arrives within that time, Loog sends one `tick` and
the worker replies as for any event. Each reply replaces the previous request,
so a worker repeats `wake` for as long as it wants timed events. This lets a
view hide transient controls without a second channel for unsolicited frames.

A protocol 2 reply header may carry `copy`, a byte count up to 16 MiB. That many
bytes of UTF-8 text follow the pixels (after them, or after the header when
there are none), and Loog puts the text on the system clipboard. Loog does not
report whether the clipboard accepted it.

A protocol 2 reply header may also carry `paste`, a number of characters from 1 to 8192. Loog then
reads the system clipboard and sends one `paste` event with its text, cut to that length, as the
next event; an empty or unreadable clipboard gives an empty text. A worker that handles the `key`
messages of a paste shortcut asks this way, so the application needs to know no shortcut.

A protocol 2 reply may publish the **focused editable control** with
`text_input: {state: "active", id, label, caret: {x, y, height}}`. The optional
label is its accessible name. The caret uses framebuffer pixels. Use
`text_input: {state: "inactive"}` when the control loses focus or is closed.
Omission keeps the previous publication. The adapter sends the generic
[extension UI text edits](shared-extension-ui.md#text-input-for-custom-drawn-controls)
to the registered control while its surface has window focus. Once a control
has registered, printable input reaches it as `text` events.

A protocol 2 reply may set the system mouse cursor for its surface with
`cursor`, for example `"resize-horizontal"`. Send `"default"` to restore the
arrow, or omit the field to keep the current style. The cursor can change in a
reply without pixels.

Write diagnostics to stderr. On failure the process exits with a nonzero
status. Loog reports process errors in the editor tab and discards any frames
for a closed or superseded view. Stdout is reserved for the binary replies.

## Local development across repositories

During development, a local Cargo patch can point the Loog checkout at a
local lgui checkout. Keep the patch in the checkout's untracked
`.cargo/config.toml`. Test with the normal Cargo command. Cargo may rewrite
the lockfile for the local path dependency, so use a disposable build checkout
or regenerate the lockfile after removing the override.

When the changes pass local verification, push the lgui change first. Update
Loog's dependency and lockfile to reference the pushed Git revision and verify
again before pushing Loog. Preview extensions can then be published using a
Loog SDK that includes the contribution point.
