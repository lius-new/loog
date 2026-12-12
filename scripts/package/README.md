# Packaging

Node.js scripts (no npm dependencies, Node 20+) that build Loog's
distributable packages.

```bash
node scripts/package/package.mjs all                    # current OS
node scripts/package/package.mjs all --platform linux   # explicit
```

| Step | Purpose |
| --- | --- |
| `setup` | Download and verify the packaging toolchain and inputs into `.packaging/tools` (Windows: Inno Setup, MinGit; Linux: appimagetool and its runtime; macOS: checks the Xcode tools and adds both Rust targets) |
| `compile` | Prepare verified CMake/Skia using `scripts/dependencies`, then `cargo build --release --locked` (macOS: both architectures, merged with `lipo`) |
| `package` | Stage the application folder, check it, write the portable archive (Windows zip with the managed Git runtime, Linux tar.gz, macOS signed Loog.app in a zip) |
| `bundle` | Build the installers from the staged folder (Windows setup, Linux .deb and AppImage, macOS .dmg) and write `SHA256SUMS` |
| `manifest` | Write the signed update manifest `update-<platform>.json` (see [Update manifests](#update-manifests)); `all` skips it when no signing key is set |

Every step can run on its own; each checks that the previous one has run.
`--expect-version x.y.z` fails early when `Cargo.toml` has a different version
(release workflows pass the tag). `compile` builds with `LOOG_UPDATES=1`,
which turns on update checks; a plain `cargo build` has them off.

## Windows installer launch check

After the Windows `setup` step, run:

```powershell
node scripts/package/windows/launch-smoke.mjs
```

This builds an isolated copy of the production installer with a disposable GUI
probe in place of Loog. It exercises `/VERYSILENT /relaunch=1` and verifies that
the launched app, CMD and PowerShell can access a user-created directory junction
and resolve a command through it. It does not replace the installed Loog or
register shortcuts, file associations or an uninstaller. Rust and the pinned
Inno Setup toolchain are required; an alternate ISCC path may be passed as the
first argument.
The Windows release workflow runs this check before building release artifacts.

The per-user installer explicitly uses `RedirectionGuard=no`: on affected
Windows builds this installer policy reaches applications started by `[Run]`,
including both the post-install launch and the automatic update relaunch, and
blocks Scoop's `current` junctions. This setting applies to the installer; it
does not change Windows-wide mitigation settings.

## Layout

Application assembly requires `assets/registry/extensions.lock` and its signed
index snapshot. Both are generated and git-ignored: when they are missing,
packaging and staging write them from the extensions registry's live signed index
(`node scripts/package/refresh-lock.mjs` does the same on demand and checks the
signature against the application's trusted keys). The release workflow makes them
once in its verify job and hands them to every platform build, so all platforms
bundle the same index. `node scripts/package/fetch-locked.mjs` downloads and checks the
locked theme, JSON and Markdown extension packages into `.packaging/locked/`.
Local, CI and release staging all copy those packages to `extensions/` beside the
executable and copy the lock and snapshot into the adjacent `registry/` directory.
An unreachable registry or an unfetched package stops staging; it does not fall back
to test fixtures. Source builds need `node scripts/build/stage-resources.mjs` once so
the snapshot exists beside the executable.

Each extension's own repository owns its recipe, build and release, and the
[registry](https://github.com/lius-new/loog-extensions) lists them and signs the
index. Loog's repository retains
`tests/fixtures/extensions` for regression tests and the standalone
[extension validator](../../tools/ext-validate/README.md) for checking packages with
the production loaders. Cargo does not link a concrete grammar or compile grammar
sources when building the application.

Grammars are WebAssembly and are copied unchanged on every platform; a native
library never stands in for one, and a missing module, an extension whose id
differs from its folder, a resource path that leaves the package, or a link or
special file stops assembly. Nothing in them is signed on macOS; the app carries
allow-jit for Wasmtime. No Cargo profile or grammar source directory is consulted.
Consumer tests:

~~~sh
node --test scripts/package/lib/extensions.test.mjs scripts/package/lib/lock.test.mjs
~~~

All downloads, tools, staging folders and artifacts live in the git-ignored
`.packaging/` directory. Nothing is installed system-wide; delete the folder to
start clean. The one exception is `rustup target add` on macOS, which adds the
Rust targets to the toolchain. Inno Setup is installed with its own portable mode
(`/PORTABLE=1`), which writes no registry entries, shortcuts or uninstaller.

```
.packaging/
  dependencies/ verified build inputs and extracted private CMake (shared with CI)
  downloads/   verified packaging archives (reused while their SHA-256 matches)
  tools/       innosetup-<version>/, mingit-<version>/, appimagetool-<version>/
  windows/     stage/
  linux/       stage/, deb/, appimage/
  macos/       stage/Loog.app, dmg/
  dist/        final artifacts
```

## Update manifests

Loog checks `releases/latest/download/update-<platform>.json`
([Updates](../../docs/updates.md)). The `manifest` step writes it from the
packages in `dist/`: version, release page, and the URL, SHA-256 and size of
each package, signed with Ed25519.

The private key is read from `LOOG_UPDATE_SIGNING_KEY` (PEM text, the
repository secret the release workflows pass) or from the file named by
`LOOG_UPDATE_SIGNING_KEY_FILE`. To create a new key pair:

```bash
node scripts/package/package.mjs keygen
```

It writes `.packaging/update-signing-key.pem` and prints the public key.
Paste the public key into `PUBLIC_KEY` in `src/infrastructure/update.rs`,
store the PEM as the `LOOG_UPDATE_SIGNING_KEY` secret, keep an offline backup
and delete the file. A build trusts only the key it was built with: after a
key change, users of older builds have to update once by hand.

## Windows

The compile step automatically prepares a pinned private CMake and a verified
prebuilt Skia archive through [the shared dependency preparer](../dependencies/README.md).
It requires no system CMake or manual LLVM installation. Downloads and extracted
tools stay under `.packaging/dependencies`; only Cargo's child environment changes.
Linux and macOS compilation use the same logic, with separate Skia inputs for the
two macOS targets. Inno Setup and MinGit remain packaging-specific dependencies.

The installer is built with Inno Setup and modelled on Zed's Windows installer
(`windows/installer.iss`): modern wizard that follows the system light/dark
mode, an English-only interface with no language selection dialog, a welcome
page explaining the per-user install, a destination page (also shown on upgrades),
an installation-options page and a finish page that can launch Loog. The options
page starts installation directly with an Install button; there is no separate
ready-to-install confirmation page. Silent updates skip these interactive pages.

- `Loog-<version>-windows-x86_64-setup.exe`: per-user install into
  `%LOCALAPPDATA%\Programs\Loog`, no elevation. Tasks, all selected by default:
  desktop shortcut, Start menu shortcut, "Open with Loog" for files, "Open with
  Loog" for folders (folder, folder background, drive), and `loog` on the
  user's PATH (`bin\loog.cmd`), and the `loog://` link scheme
  (`HKCU\Software\Classes\loog`, run as `Loog.exe -- "%1"`). Unchecking a task on upgrade removes what it
  created earlier. Silent install: `/VERYSILENT`; custom folder: `/DIR=<path>`;
  skip tasks: `/MERGETASKS="!desktopicon,!addtopath"`. With `/VERYSILENT`,
  `/relaunch=1` starts Loog when Setup finishes; in-app updates use it. Uninstalling removes the
  installed files, shortcuts, menu entries and PATH entry, never user data.
  While Loog is running, "Open with Loog" on files (and `loog <file>...`) opens them
  as tabs in that window instead of starting another one. Launches that name a
  folder, or pass `--trust` or `--new-window`, still get a window of their own.
  A `loog://` link is handled the same way and never carries `--trust`. The portable zip
  registers nothing; check the installer with `node --test scripts/package/windows/installer.test.mjs`.
- `Loog-<version>-windows-x86_64-portable.zip`: the same application folder.
- Both carry the Visual C++ runtime DLLs Loog.exe imports (`msvcp140.dll`,
  `vcruntime140.dll`, ...) next to it, so a machine without the Visual C++
  Redistributable starts Loog instead of reporting a missing MSVCP140.dll. The
  `package` step reads the executable's imports, copies those DLLs (and the ones
  they import) from the Visual Studio redistributable folder found with
  `vswhere`, and fails when one is missing. `LOOG_VC_REDIST_DIR` may name another
  `Microsoft.VC*.CRT` folder. The CRT stays dynamic because the pinned Skia
  archives need it. Check the logic with
  `node --test scripts/package/windows/vcruntime.test.mjs`.
- Both carry MinGit under `runtime/git` with `MANIFEST.json`, `VERSION`,
  `SOURCE.txt` and Git's `LICENSE.txt`.
- Packages are not code-signed yet, so SmartScreen will warn on first run.

`Loog.exe <path>...` opens the first folder as the workspace, adds further
folders, and opens files as tabs; the Explorer entries and `loog` rely on it.

To upgrade Inno Setup or MinGit, update the version, URL and SHA-256 together
in `windows/index.mjs`. Never change the installer's `AppId`.

## Known limitations

- Windows 11 top-level context menu: "Open with Loog" only appears under
  "Show more options". The top-level menu needs an `IExplorerCommand`
  component in a signed sparse MSIX package, so it waits until Loog has code
  signing.

## Linux

Built on x86_64 Linux with `tar`, `dpkg-deb` and `dpkg-shlibdeps` (Debian
or Ubuntu: `dpkg-dev`). appimagetool and the AppImage type 2 runtime are
pinned downloads; appimagetool runs from its extracted contents, so the build
needs no FUSE, and the runtime is passed explicitly so nothing unpinned is
fetched.

- `Loog-<version>-linux-x86_64.tar.gz`: the application folder. Run
  `./install.sh` to copy it to `~/.local/lib/loog` and add `~/.local/bin/loog`,
  the menu entry and icons for the current user; `install.sh --uninstall`
  removes exactly those. `./Loog` also runs in place.
- `Loog-<version>-linux-x86_64.deb`: installs into `/opt/loog`, with
  `/usr/bin/loog`, the menu entry and hicolor icons. Depends on `git` and the
  libraries `dpkg-shlibdeps` finds; the X11/Wayland libraries winit opens at
  runtime are Recommends. Pre-release versions use `~` so they sort below the
  release.
- `Loog-<version>-linux-x86_64.AppImage`: the same folder under
  `usr/lib/loog`. It does not bundle shared libraries; it relies on the
  desktop libraries every distribution ships.
- Linux packages carry no Git runtime: Loog uses the `git` on PATH.
- `loog <path>...` detaches from the terminal, like `loog.cmd` on Windows.

The release binary requires the glibc of the build machine (the `package`
step prints it); building on ubuntu-24.04 means glibc 2.39 or newer.

To upgrade appimagetool or the runtime, update the version, URL and SHA-256
together in `linux/index.mjs`.

## macOS

Built on macOS with the Xcode Command Line Tools; nothing is downloaded.
`compile` builds `aarch64-apple-darwin` and `x86_64-apple-darwin` with
`MACOSX_DEPLOYMENT_TARGET=11.0` and merges them into one universal binary.

- `Loog-<version>-macos-universal.dmg`: Loog.app next to an Applications link,
  to drag-install.
- `Loog-<version>-macos-universal.zip`: the same Loog.app (made with `ditto`,
  which keeps the signature intact).
- The bundle id is `io.github.lius-new.loog`. `package` fails if the binary
  links anything outside `/usr/lib` and `/System/Library`, so a Homebrew
  library can never sneak in.
- No Git runtime is bundled: Loog uses the `git` on PATH (`/usr/bin/git`
  offers to install the Command Line Tools when they are missing).
- Terminal command: link `Loog.app/Contents/Resources/bin/loog` into PATH, for
  example `ln -s /Applications/Loog.app/Contents/Resources/bin/loog
  /usr/local/bin/loog`. It makes relative paths absolute and starts a new
  instance.

Signing is ad-hoc by default. Gatekeeper then blocks the downloaded app: open
it with Control-click > Open, or run `xattr -dr com.apple.quarantine
/Applications/Loog.app`. Setting `LOOG_MACOS_SIGN_IDENTITY` to a Developer ID
Application identity in the keychain signs with the hardened runtime; adding
`LOOG_MACOS_NOTARY_APPLE_ID`, `LOOG_MACOS_NOTARY_TEAM_ID` and
`LOOG_MACOS_NOTARY_PASSWORD` (an app-specific password) also notarizes and
staples the app and the disk image. `release.yml` lists the matching
repository secrets.

Loog.app declares no document types: opening a file from Finder sends an
Apple Event that Loog does not handle yet, so "Open With" would start Loog
without the file.

### Standard upstream language resources

Language staging accepts collections with tree-sitter.json and the standard
module/query layout described in [docs/languages.md](../../docs/languages.md).
Directory names may retain upstream hyphenated names. It preserves manifests,
modules and declared query paths, including arrays and grammar subdirectories;
no Loog package.json or SOURCE.md is required or generated. Standard LICENSE
files and optional PROVENANCE.md are copied when present. JSON/Markdown release
requirements are checked by grammar name rather than folder name. Legacy
package.json collections remain accepted for migration; SOURCE.md is optional.
