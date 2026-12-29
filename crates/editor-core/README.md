# Loog editing core

This crate owns text, selections, exact edit/history records, ordinary editing
behaviour, semantic commands and opaque file/pane identities.
It depends only on Unicode libraries. It has no UI, Skia, filesystem,
window, clipboard implementation or PTY dependency.

```sh
cargo test --locked --offline -p loog-editor-core
```

That command selects this package without compiling Loog's binary, GUI or build
script. Application regression tests still run with:

```sh
cargo test --locked --workspace
```

`EditorMut` borrows one document and its active/peer selections for the whole
edit. The host keeps document sharing and multi-pane transactions together;
the extraction does not create separate mutable buffers per view.

The host converts platform keyboard events into `commands::Command`.
`commands::apply` handles text/selection/history commands; Copy, Cut and Paste
are intercepted by the host for clipboard access.

`diagnostics` enables a read-only undo/redo byte measurement used by application
performance tests. It is enabled through Loog's dev-dependency, not by default
in the release application.
