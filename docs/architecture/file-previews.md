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
`protocol` of `1`, a list of lowercase file suffixes, a `program` rooted at
`${extension}/` or a declared `${runtime.<name>}/` dependency, and optional
fixed `args`. The package declares `process.execute-tool`. Loog resolves the
program with its existing package permission and runtime rules.

## Requests

The host writes a four-byte little-endian JSON byte length followed by the UTF-8
JSON message. The first message is `open`. Exactly `length` file bytes follow
it. The remaining messages carry no extra bytes.

| Kind | Fields |
| --- | --- |
| `open` | `viewport: {width, height}`, `length` |
| `resize` | `viewport: {width, height}` |
| `pointer` | `x`, `y`, `phase` (`down`, `up`, `move`), optional `button` (`primary`, `secondary`, `middle`) |
| `wheel` | `x` and `y` deltas |
| `key` | `key` (character or named key), `ctrl`, `shift`, `alt`, `meta` |

Viewport dimensions and pointer coordinates use physical framebuffer pixels.
The host sends viewport dimensions between 1 and 2048 per edge. A file
snapshot is at most 64 MiB. The host may coalesce pointer motion.

## Replies

For each request, write two little-endian unsigned 32-bit integers for width
and height, followed by exactly `width * height * 4` premultiplied BGRA bytes,
in row order from top to bottom. Respond to `open` and `resize` with a frame
matching the requested viewport. To acknowledge an input that did not change
the view, return eight zero bytes.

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
