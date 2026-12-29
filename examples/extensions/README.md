# Extension examples

One folder per example, each a complete extension with a manifest. They show the extension
platform's base interfaces and are meant to be copied. None of them is used by the application
or its tests of application code.

| Example | Kind | Shows |
| --- | --- | --- |
| [keys-scheme](keys-scheme) | data only | `contributes.keymaps`: a key layer |
| [modal-keys](modal-keys) | Rust | `input.mode`, `extension.key`, `loog:input/hooks`, `loog:editor/selection` leases, a status bar node |
| [ui-gallery](ui-gallery) | Rust | `loog:ui/style`, `rows`, `scroll`, `canvas`, `tree`, button and input events |
| [component-gallery](component-gallery) | Rust | `loog:ui/components`: the application's own components |
| [command-hub](command-hub) | Rust | `loog:commands/registry`: public typed commands, `when`, `host.` commands, a panel |
| [task-list](task-list) | Rust | `loog:tasks/runnables`, the task interface, an output panel, notifications |

All these interfaces are candidates at `0.1.0` and may change.

## Build

```sh
cd examples/extensions
cargo build --release --target wasm32-unknown-unknown --workspace --exclude componentize
cargo run -p componentize -- target/wasm32-unknown-unknown/release/example_modal_keys.wasm modal-keys/extension.wasm
node ../../scripts/extensions/package/pack.mjs modal-keys
```

Repeat the last two commands for each Rust example (the crate name has underscores:
`example_ui_gallery`, `example_command_hub`, `example_task_list`). `keys-scheme` needs no build.
Then **Import Extension** in Loog and choose the `.loogext`. The Rust guests need
`rustup target add wasm32-unknown-unknown`.

## Test

`cargo test -p loog-extension-host --test examples` builds every example and drives it through the
real host. `cargo test -p loog --bin Loog -- examples_` loads each manifest and the data example the way
the application does.
