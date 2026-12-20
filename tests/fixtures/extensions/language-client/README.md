# Native Rust language-client fixture

`extension.wasm` runs the production private Rust client against
`examples/fake_lsp.rs`. Its entry point was in `lius-new/loog-extensions` at
`language-clients/fixtures/native-ui/rust/src/lib.rs` and imported the production
client modules directly; that folder was removed when the extensions moved to their
own repositories, so only the committed binary remains (the source is in that
repository's history before commit `091630b`). It was rebuilt on 2026-12-19 from
`091630b~1` because `file-text-edit` gained a `snippet` field, which an older
component can no longer link against. Three changes were needed to build that
source against the current WIT: `snippet` on `FileTextEdit` and `group` on
`ProviderAction` in `results.rs`, and a `findings` module in the entry point. The
earlier binary (November 2026, before the motion interface) is no longer kept: a
component compiled against an older world cannot be linked once a type of that
world changes. A test-only process wrapper supplies
fake-server arguments from `example.language-fixture.options`. No language-server
binary or JavaScript engine is embedded. The committed binary lets ordinary Loog
tests run without a sibling extension checkout or a local Rust WASM build.

Build in the extension repository with `LOOG_SOURCE` pointing to this checkout:

```text
node language-clients/fixtures/native-ui/build.mjs
```

Copy `.work/client/extension.wasm`, `build.json` and `licenses/` from the fixture
directory here. The builder uses locked Cargo dependencies, componentizes the
Rust module and records hashes of the fixture, shared client, componentizer and
WIT inputs in `build.json`. Keep this README's hashes in sync after rebuilding.
The hashes describe the inputs of the current binary, which includes the three
changes above to the historical source.

- Source fingerprint: `f4763e44de785d3670e91a045f539483d40bc4edac885c08a62aaf9373d4d0ce`
- WASM SHA-256: `858b94818001845e10538140f1d58c05c074994de109b80cf8f50642638a4585`
- Rust toolchain: `rustc 1.96.0 (ac68faa20 2026-05-25)`
- Contract: `loog:extension@0.1.0` plus `loog:ui/tree@0.1.0`.
- Dependency versions: the fixture and componentizer `Cargo.lock` files in the
  extension repository; both are included in the input fingerprint.

The fixture/client sources use the extension repository's MIT OR Apache-2.0
license, retained under `licenses/loog-client-*`. Rust dependency notices and
licenses are retained in `licenses/CLIENT-NOTICES.txt` and `licenses/rust/`.
