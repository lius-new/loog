# Settings and key bindings

## Configuration files

User settings (`settings.json`), key bindings (`keymap.json`) and the saved
session (`workspace.json`) live in the user configuration folder:

| Platform | Folder |
| --- | --- |
| Windows | `%APPDATA%\Loog` |
| macOS | `~/Library/Application Support/Loog` |
| Linux | `$XDG_CONFIG_HOME/loog`, or `~/.config/loog` |

On Windows, all persistent user data uses `%APPDATA%\Loog` (Roaming), including
installed extensions (including downloaded languages) under `extensions` and your
own highlight queries under `queries`. Loog does not split
user data between the Roaming and Local AppData folders.

A workspace folder can override settings in `.loog/settings.json`; the
`workspace.open_project_settings_file` action creates and opens it. Appearance
preferences, such as the theme and the interface scale, can only be set in the
user `settings.json`. Choose the theme with **Select Theme** in the command
palette (`Ctrl+Shift+P`), which lists every theme and saves the choice.

For a provider workspace, the same action opens `.loog/settings.json` in the
active document's environment. It creates a missing template using an exclusive
file creation and revision-checked initialization, and never overwrites an
existing file. Settings are read through that provider, not through a similarly
named local folder. The file accepts JSONC and is limited to 256 KiB. Monitoring
reloads changes and deletions; invalid syntax retains the last valid settings
and reports an error while leaving the file editable.

Project `editor`, `editor_languages`, `encoding` and `file_associations` apply
to that resource root. Editing precedence remains user, user language,
EditorConfig, project, project language, then manual choices. Updating settings
does not rewrite text or undo history, and encoding changes affect subsequent
reads rather than reinterpreting an open buffer. A provider terminal uses its
environment's default shell unless the project explicitly sets `default_shell`
to `system`, `bash`, `power_shell` or `cmd`; these programs must exist in that
environment. Local WSL and custom terminal profile IDs cannot select a remote
program.

## The Settings page

**Open the Settings page** in the command palette opens the page for your user settings. It starts
with a search box, the settings you changed last, and an index of areas that names what each
one holds. Open an area to see all of its settings by group. Every control writes to
`settings.json` at once, and **Reset** beside a
changed setting returns it to its default.

Typing in the search box lists matching settings with the area they belong to. Filters narrow
the list, and can be combined with words and with each other (`#terminal @changed`):

- `@changed`: settings that differ from their default.
- `@recent`: the recently changed settings, the latest first.
- `@on` and `@off`: switches that are currently on, or off.
- `#editor`, or the start of any area name such as `#term`: one area.

Typing `@` or `#` suggests the filters it can become above the results; click one, or press
Tab for the first, to type it in. A plain word that is an area name, such as `terminal`, also
suggests `#terminal`. Escape clears the box.

The changed settings listed first are remembered in the session file `workspace.json`,
newest first, and show only while they still differ from the default. A value edited in
`settings.json` by hand is applied but does not join that list.

The page does not list the colour theme or the display language: the extensions that supply
themes and language packs offer those choices, with **Select Theme** and **Select Display
Language** in the command palette.

Under Files and encoding, **File associations** and **Encodings to try** are lists: each
entry can move up or down or be removed. Encodings are added from the ones not listed yet;
a file association is a pattern and a language id typed in, checked like `settings.json` is
when it loads (an invalid pattern is refused with the reason). Rules are tried in order and
the first match wins.

## Interface size

Settings → Appearance → **Interface scale** resizes the entire app, including
tabs, sidebars, menus, icons and controls. Use **−** / **+** to choose 80%–200%
in 10 percentage point steps, relative to the operating system's display scale.
**Reset** restores automatic scaling. Changes apply immediately and persist
across restarts. Editor and terminal font sizes can still be adjusted separately.

**Ctrl + +** (or **Ctrl + =**) and **Ctrl + −** adjust the terminal font size
while the terminal has focus, and the editor font size otherwise. **Ctrl + 0**
resets that font's size. On macOS, use Command instead of Ctrl.

The same setting is available in the user `settings.json` as `"ui_scale": 120`.
Remove it or set it to `null` to restore automatic scaling. Like other appearance
preferences, it cannot be overridden by project settings.

## Interface font

Settings → Appearance → **Interface font** chooses the font of everything but
the editor and the terminal: tabs, sidebars, menus, status bar, panels, and the
prose of the Markdown preview and of documentation cards. It is an ordered list
like the editor's **Font family**. While **Same as editor font** is on, or the
list is empty, the editor's fonts are used. Every list ends in the editor's
built-in fonts, which are used alone when the editor names none. Code shown in
cards and previews always uses the editor's fonts, and size follows **Interface
scale**.

The user `settings.json` accepts it as `"ui_font_family": "Segoe UI"`. Project
settings cannot override it.

## Display language

Loog's text is English. Installing an extension that offers a display language
(category **Language Packs**) shows a notification that offers to switch to it.
**Select Display Language** in the command palette lists the languages and
**English**; the choice is saved as `"ui_language": "zh-CN"` (a language tag, or
`null` for English) in the user `settings.json`. Project settings cannot change
it. Text a language does not cover appears in English. See
[display languages](architecture/localization.md).

## Code fonts

Settings → Editor → **Font weight** adjusts the weight of code text, including
diffs and change previews. Use **−** / **+** to choose 100–900 in steps of 100;
400 is regular and 700 is bold. Changes apply immediately and persist across
restarts. Settings → Terminal has an independent **Font weight** control.

The user `settings.json` accepts the same preferences:

```json
{
  "editor_font": { "weight": 500 },
  "terminal_font": { "weight": 400 }
}
```

Both fonts default to weight 400 when the field is omitted. Numeric weights
outside 100–900 are clamped to that range; values between steps, such as 450,
can be entered in JSON. The appearance depends on the weights available in the
chosen font. Font preferences are user settings and cannot be overridden by a
project's `.loog/settings.json`. Font family, size and line height remain
independent of weight.

### Font family

Settings → Editor → **Font family** is an ordered list, like CSS `font-family`:
the first installed font draws each character and later ones fill in the
characters it lacks. Use **Add font** to pick from the fonts installed on this
computer (each is shown in its own face), **↑** / **↓** to reorder and **×** to
remove. A font that is not installed stays in the list, marked *Not installed*,
and is skipped. The built-in monospace fonts always come last, so text keeps a
monospace font even when the list is empty or none of it is installed.

Settings → Terminal has its own list. While **Same as editor font** is on, the
terminal shows the editor's list read-only; turning it off copies that list as a
starting point.

In `settings.json` a family is a comma-separated list; a single name is a list
of one. The terminal follows the editor while its `family` is empty:

```json
{
  "editor_font": { "family": "JetBrains Mono, Sarasa Mono SC" },
  "terminal_font": { "family": "" }
}
```

## Extension settings

An extension declares its settings in its manifest, and the Settings page lists them under
*Extension settings*, one entry per extension. A setting is a top-level member of
`settings.json` named by its key, such as `"example.tools.mode": "on"`. A trusted folder may
set project-scoped ones in `.loog/extension-settings.json`; the page then shows the value as
set by the folder.

```json
{ "contributes": { "settings": [ {
  "key": "example.tools.mode", "kind": "string", "default": "auto", "scope": "user",
  "title": "Mode", "description": "When the tool runs.",
  "options": [ { "value": "auto", "title": "Auto" }, { "value": "on", "title": "On" } ]
} ] } }
```

`kind` is `string`, `number` or `boolean`. A boolean is a switch, a number a stepper, a string
with `options` a list and any other string a text. The extension reads the value in force with
`get-setting` and is told of changes with `settings-changed`.

## File associations

Loog picks a file's language from the file itself: its name and extension. To
treat other files as a language, add ordered rules to `settings.json` (or to a
workspace folder's `.loog/settings.json`):

```jsonc
"file_associations": [
  { "pattern": "**/*.custom", "language": "rust" },
  { "pattern": "scripts/*.tool", "language": "javascript" }
]
```

`language` is a language name or alias such as `rust`, `csharp`, `javascript`
or `typescript`. Rules are tried in order and the first match wins. A project's
rules apply to files in that folder and come before your own, and both come
before the built-in recognition. Changes apply to open files immediately, and a
rename picks the language for the new name.

Patterns use a small set of wildcards:

- `*` matches any run of characters within one path segment, `?` matches one.
- `**` as a whole segment matches any number of folders, including none.
- A pattern without `/` matches the file name at any depth (`*.custom`).
- A pattern with `/` matches the path below the workspace folder, from its
  start (`docs/**/*.txt`). Files outside every workspace folder only match
  patterns without `/`.
- For local files, case is ignored on Windows and macOS and respected elsewhere.
  Provider file associations use case-sensitive matching against the provider's
  relative components; a literal backslash in a target filename stays a character.
- `[ ]`, `{ }` and `\` are not supported; a rule using them is skipped.

A rule with an unknown language or an unsupported pattern is skipped and
reported; the other rules still apply.

## Language providers

Implementation and ownership are described in [Language provider architecture](architecture/lsp.md).

Install language service extensions from the Extensions page. The first component
clients support Rust, Go, JavaScript and TypeScript; syntax extensions remain
independent. Each client owns its server, project sessions, configuration and
status color block. There is no language panel. Processes require workspace trust.

The retired `language_servers` and `lsp` keys are reported as unknown. Configure a
client through its contributed settings, for example the JSON-text
`loog.lsp.rust-analyzer.configuration` and `.initialization` settings. Configuration
changes update live sessions; initialization changes restart them. Client options
are stored with other extension settings, rather than registering host servers.

### Languages

```jsonc
"languages": {
  "typescript": {
    "providers": {
      "formatting": ["loog.lsp.typescript-language-server"],
      "completion": ["loog.lsp.typescript-language-server", "..."]
    },
    "format_on_save": true,
    "code_actions_on_save": ["source.organizeImports", "source.removeUnusedImports"]
  }
}
```

`providers` selects ordered extension or provider IDs separately for each provider
kind. `"..."` includes the remaining providers in normal order; a nonempty list
without it excludes others. Absent or empty lists use normal order. Formatting
uses the first available provider. Resolve and commands retain their original
owner. `format_on_save` and
`code_actions_on_save` run before the file is written. Action kinds run in list
order, with each request using the text left by the preceding action; lazy
actions are resolved and commands finish before formatting. Each server step
has a one second limit, and the complete pipeline has a two second limit before
the file is saved anyway. Saving continues to target the original document if
you switch tabs while waiting. TypeScript Language Server 6 uses separate kinds
for sorting/combining imports and removing unused imports, as in this example.

### Behaviour

```jsonc
"language_features": {
  "hover_delay_ms": 500,             // how long the pointer rests before hover opens
  "completion": {
    "auto": true,                    // open the list while typing; false = only the key
    "accept_on": "enter_and_tab",    // enter_and_tab | enter | tab
    "words_fallback": true           // complete words of the file without a server
  },
  "inlay_hints": false,
  "semantic_highlighting": "combined",   // combined | off
  "max_document_bytes": 8388608          // larger files are not sent to servers
}
```

These settings are only read from your own `settings.json`: a project's
`.loog/settings.json` cannot choose which program Loog runs.

### Keys

| Key | Action |
| --- | --- |
| Ctrl+Space | Show completions |
| Ctrl+Space in a choice placeholder | Reopen the snippet's choices |
| Ctrl+Shift+Space | Signature help |
| Alt+Up / Alt+Down | Previous / next overload while signature help offers several |
| Ctrl+K Ctrl+I | Hover |
| F12 / Ctrl+F12 / Ctrl+Shift+F12 / Alt+F12 | Definition / implementation / type definition / declaration |
| Shift+F12 | References |
| F2 | Rename |
| Ctrl+. | Code actions |
| Shift+Alt+F | Format file |
| Ctrl+K Ctrl+F | Format selection |
| F8 / Shift+F8 | Next / previous problem |
| Ctrl+Shift+O / Ctrl+T | Symbols in the file / in the workspace |
| Alt+Left / Alt+Right | Back / forward |
| Shift+Alt+Right / Left | Grow / shrink the selection by syntax |

A lightbulb appears in the gutter when the caret or selection rests for 350 ms
and a language server offers an enabled code action. Click it to open the cached
list, or press Ctrl+. to request actions explicitly. Discovery never applies an
edit. The bulb and its menu expire when the selection, open documents,
diagnostics, or server registrations change. Empty, disabled-only, and failed
automatic results stay quiet; explicit menus retain disabled actions and their
reasons. The bulb has its own lane beside line numbers and Git change marks and
keeps the editor's caret and focus when clicked.

Signature help also offers up/down buttons when the call has several overloads.
Switching updates the parameter highlight and documentation without moving the
caret. The selection is retained while help refreshes, including when the server
reorders its signatures; if it disappears, the server's current choice is used.
The buttons keep focus in the editor, and the completion list's Up/Down keys still
move through completions. Customize these bindings in the `SignatureHelp` context
with `editor.previous_signature` and `editor.next_signature`.

Snippet placeholders can offer a list of values. Up/Down and PageUp/PageDown move
through it; Enter, Tab, or a click chooses a value and updates its mirrors in one
undo step. Tab then moves to the next placeholder, and Shift+Tab goes back.
Escape dismisses the list so you can type your own value; Ctrl+Space reopens it
at the current choice. This uses `editor.show_snippet_choices` in the
`SnippetChoice` context. The list keeps focus in the editor and its confirmation
keys are independent of `lsp.completion.accept_on`. Undo/Redo ends the snippet
session; Escape outside the list also ends it.

Snippets can transform variables when inserted and placeholder mirrors when Tab
leaves the current placeholder. For example, `${1:name} ${1/(.*)/${1:/upcase}/}`
turns the second `name` into `NAME` on Tab. Capture references, conditional formats,
and common case conversions are supported. Unknown variable names become editable
placeholders; repeated names share their value. Known variables without an
available value use their default or an empty string. Invalid or over-budget
transforms preserve the input value; regular expression behavior is not fully
compatible with ECMAScript UTF-16 semantics.

## Key bindings

Shortcuts come from layers: Loog's own bindings, those of extensions and, on
top, your `keymap.json`. The **Keymap** page
(Ctrl + K Ctrl + S, or Settings → Keyboard → Open Keymap) opens in its own tab
and lists every action with its bindings and the layer each comes from; filter it
by action, keystroke or scope. Rows can be rebound, switched off or reset there.
To edit your `keymap.json` in the [configuration folder](#configuration-files)
by hand, run **Open Keymap File** (`workspace.open_keymap_file`) from the command
palette. Saved changes apply immediately;
entries with mistakes are reported and skipped. A `keymap.json` in the format
of earlier versions (a top-level array) is no longer read and must be rewritten.

```jsonc
{
  "rules": [
    {
      "scope": "editor",                      // where the rules apply
      "bind": {
        "alt+up": "editor.move_to_beginning", // keystrokes → action
        "mod+k mod+d": { "do": "pane.activate", "with": 0 } // sequences, arguments
      },
      "unbind": ["mod+y"]                     // switch a built-in key off
    }
  ]
}
```

- **Keystrokes** join modifiers with `+`: `ctrl`, `alt`, `shift`, `meta`, and
  `mod` (Command on macOS, Ctrl elsewhere). Separate a sequence with spaces.
  Write the + key as `plus`; punctuation is written as typed (`mod+{`).
- **Scopes** follow where the focus is: `workspace` (always), `editor`,
  `terminal`, `input`, `menu`, `popup`, `dialog` and others; `"*"` means any. A
  rule can add a `when` condition such as `editor.extension == rs` or
  `os == windows`.
- **Precedence**: a binding in a deeper scope wins, then a higher layer, then a
  more specific `when`, then a later entry.

The built-in bindings are in [`assets/keymaps/loog.json`](../assets/keymaps/loog.json).
`LOOG_LOG_KEYS=1` in a debug build prints how each keystroke resolved.

## Markdown reading

Use `"markdown": {"font_size": 16, "line_height": 26, "max_width": 840}` in user
or project settings. See [Markdown reading](markdown.md) for ranges, actions
and resource policy.

## Indentation and line endings

Click **Spaces/Tab** in the status bar to choose two spaces, four spaces or tabs
for this open document. Tab display width is a separate choice (2, 4 or 8).
These choices last until the document closes. The menu also opens user and
project defaults. Settings JSON accepts:

```json
{
  "editor": {
    "indent_size": 4,
    "tab_width": 8,
    "use_tabs": false,
    "auto_pairs": true,
    "new_file_line_ending": "lf"
  },
  "editor_languages": {
    "go": { "use_tabs": true },
    "python": { "indent_size": 4 }
  }
}
```

Both objects are allowed in `.loog/settings.json`. Widths accept 1–16.
Effective precedence, highest first: a temporary document choice; project
language overrides; project editor overrides; matching `.editorconfig` rules;
what the file itself shows (below); user language overrides; user editor defaults.
Unspecified fields inherit.
EditorConfig supports directory inheritance with `root=true`, file globs,
`indent_style`, `indent_size` (including `tab`), `tab_width`, `end_of_line`
(`lf`/`crlf`) and `unset`. Changes inside watched workspace folders refresh in
the background. Reopen files outside a watched folder to reread their rules.

Opening a file detects its indentation from its first 2000 lines: tabs when most
indented lines start with one, otherwise spaces with the step most often seen
between levels (2, 4 and so on). The status bar shows the result. A file with
fewer than four indented lines, or spaces with no repeated step, keeps the
configured defaults for what it does not show. The guess is made once and does
not follow later edits; reopen the file to judge it again.

Enter carries indentation and opens an indented middle line between brackets;
typing a closer on an indented empty line removes one indentation step. Tab and
Shift-Tab affect touched lines, preserving selection direction. A selection
ending at the next line's start excludes that line.

Click **LF**, **CRLF** or **Mixed** to normalize a file's newlines. Conversion is
one undo step, follows selections in split views, and keeps the final-newline
shape, character encoding and BOM. It changes the buffer; Save and Save All
write the converted bytes. Empty and single-line documents can choose future
newlines without adding text. Enter, paste, completion snippets and formatting
respect the document's convention. Mixed files retain their actual text until
an explicit conversion. Opening an existing file never normalizes its content.

The default and EditorConfig `end_of_line` apply only to documents that have not
contained a line break. Existing line breaks establish the convention. A manual
choice persists in the restored session, including empty documents. Closing and
reopening from disk detects the saved bytes again. A clean external reload
redetects disk line endings; external changes to unsaved text keep the existing
conflict flow. Git's automatic line-ending settings are independent.
