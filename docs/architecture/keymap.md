# Key bindings

Status: implemented (2026-12-21, `e22f97ef` and `1ddf5117`). The rewrite replaced
`src/features/keymap` and its `keymap.json` format; the engine is `src/features/keys`
(base, Vim and user layers), checked against the [parity harness](#parity-harness). Where
the text below still says "will", read it as the specification the code follows. Extension
layers are not implemented: no manifest field contributes a layer yet (see the
[extension platform plan](extension-platform-plan.md), P1).

This is the specification for rewriting Loog's key binding system from scratch. It
describes behavior and data formats; it does not describe an implementation. The
implementation is written from this document and checked against the
[parity harness](#parity-harness), not by editing the old code.

The boundary in [Shared extension UI](shared-extension-ui.md) applies. The key engine
and the application's scopes stay generic: no plugin ID, shared key, server name or
plugin-specific policy appears in production code. Extensions will reach the engine
through a generic layer contribution, never through a special case.

## Why a rewrite

The current system is a port of another editor's keymap design. Its structure
(a context stack with a predicate language, "deepest context wins", `null` meaning
"disabled", a flat file of context sections) fits that editor and has three costs for
Loog:

- Loog cannot ship more than one set of shortcuts. Vim bindings live inside the one
  default file, as `null` entries that hand keys back to Vim.
- Ordering is implicit. Which binding wins depends on context depth and file order, and
  nothing in the UI explains it.
- The code and the file format are derived from that design, which Loog wants to leave
  behind completely.

## Goals

1. Loog's own shortcuts, a Vim overlay and the user's overrides are separate **layers**
   with one clear order. A key no upper layer claims falls to the layer below, and
   Loog's own shortcuts are always the last fallback.
2. Anyone can remove or move any default shortcut.
3. The layer model is open: another set of shortcuts, such as one imitating another
   editor, can be added later as a layer without changing the engine
   ([Future: keymap schemes](#future-keymap-schemes)).
3. Every behavior of the current system is kept. See [Feature coverage](#feature-coverage).
4. The reason a key did what it did can always be explained from the rules.

## Non-goals

- Migrating existing `keymap.json` files. The new format is not read from, or written
  over, an old file.
- Layers that contain code. Version 1 layers are data only.
- Importing VS Code or IDEA keymaps. The format is meant to make that possible later.
- Remapping keys inside Vim. Vim's own key mappings stay in the `vimrc` file.
- Input method composition and list filters. They take keys before the engine, in the
  application, as they do today.

## Terms

| Term | Meaning |
| --- | --- |
| **Keystroke** | One key press with its modifiers. |
| **Sequence** | One or more keystrokes typed in a row: `mod+k mod+s`. |
| **Scope** | A named place the keyboard focus is in: `editor`, `terminal`, `popup`. |
| **Focus path** | The scopes from the outermost to the focused one, as the application reports them. |
| **Fact** | A named value the application reports, e.g. `os`, or `vim.mode`. |
| **Rule** | A scope and optional condition together with bindings and unbindings. |
| **Layer** | An ordered set of rules with an identity: base, Vim, user. |
| **Candidate** | A binding that applies to a typed sequence now, in precedence order. |
| **Unclaimed** | No binding claims the key. The focused element handles it. |

## Layers

Layers are stacked. From the top:

```
user      keymap.json in the configuration folder       always on
vim       assets/keymaps/vim.json                       while Vim mode is on
base      assets/keymaps/loog.json                      always on
```

- **Base** is Loog's own default shortcuts. It is always on and complete: every action
  that can be reached from the keyboard has its Loog key here. It is the fallback for
  everything above it.
- **Vim** is an overlay. It turns on and off with the Vim setting. It only adds to the
  base: whatever it does not mention keeps its Loog meaning.
- **User** is the user's own file, above all of them. People who are not used to a
  Loog shortcut change it here (see [Changing a shortcut](#changing-a-shortcut)).
- A layer has an `id` and a `title`. The base and the user layer are always active. An
  overlay is active while its **switch** is on; the application turns switches on and
  off (`vim` follows the Vim setting). The engine treats switch names as opaque strings
  and knows nothing about Vim.
- In the same place, a layer above wins over every layer below it
  ([Resolution](#resolution)). That is what "the upper layer covers it, otherwise the
  layer below applies" means. A more specific place wins over a higher layer: a
  popup's Escape stays, although the Vim layer takes Escape back from the editor.
- A key a layer does not mention is not affected by it. The Vim layer is mostly
  [unbindings](#rules): it takes keys back from the layers below so that Vim receives
  them. Keys that nothing claims always go to the focused element, which for the editor
  in Vim mode is Vim.
- Layer files and the user file use the same rule format. The layer's identity is in a
  `layer` header that only bundled files have.

### Changing a shortcut

Every default shortcut can be changed, as in other editors:

- **Remove** a shortcut: the user layer unbinds it, and the key goes unclaimed.
- **Move** a shortcut: remove the old key and bind the new one. The Keymap page does
  both in one step.
- **Add** a shortcut: bind another key to the action.

### Future: keymap schemes

Not in version 1. A **scheme** would be a layer between the base and Vim that imitates
another editor, picked in Settings. The layer model already fits it, so adding one
needs a new layer kind and a setting, and no change to resolution or dispatch. Two
questions are left open on purpose, because they are easy to get wrong:

- **Replace mode** (drop Loog's shortcuts and use only the scheme's) cannot be a plain
  "turn the base off". The base also holds keys that no other editor's keymap lists:
  cursor movement and text editing, navigation and confirmation in menus, popups and
  dialogs, and the hand-off of keys to the terminal and text fields. Replacing those
  would leave dialogs unusable from the keyboard. It would need the base split into
  essential keys that stay and command shortcuts that can be replaced.
- **Compatible mode** (keep Loog's shortcuts the scheme does not touch) leaves a Loog
  key active for a command the scheme moved. It would need either unbindings written
  into the scheme, or a rule that a scheme binding for an action removes Loog's keys for
  that action in the same scope.

## Focus path and facts

The application reports the focus path on every key press, built from its own state.
The engine never inspects the application.

A scope is a lowercase name, optionally with facts. Scope names are booleans in
conditions: `editor` is true when the `editor` scope is on the path.

Global facts, always available: `os` (`windows`, `macos`, `linux`) and `surface` (the
page behind any dialog: `editor`, `diff`, `markdown`, `preview`, `settings`, `keymap`,
`home`, `welcome`, `empty`).

The scopes, outermost first. A path has one root: `workspace`, or `dialog` while a modal
dialog or panel owns the keys.

```
workspace
  input         fact field = text | commit_message | search_query | search_results
  terminal
  output        text is selected in the Output list
  markdown      a Markdown document is focused
  diff          a diff is focused
  preview       an extension preview is focused (not an editor)
  editor        fact extension = file extension, lowercase
    vim           fact mode = normal | visual | insert | replace
    snippet
    snippet_choice
    signature_help
    language_peek
    popup         a list is open over the code
  menu          an editor, Explorer, tab or Source Control menu is open (deepest)

dialog
  trust_prompt  close_confirmation  overwrite_confirmation  clone_repository
  stash_switch  git_confirm  highlight_menu  language_services_menu
  command_palette  branch_picker
```

`input`, `terminal`, `output`, `markdown`, `diff`, `preview` and `editor` are mutually
exclusive children of `workspace`. `menu` can follow any of them. The overlays under
`editor` appear in the order shown. Only one dialog scope is on a path. Workspace
rules do not reach through a dialog.

Scope and fact names are part of the format users write; they are listed in the
reference section of the settings documentation once implemented.

## Rules

A rule file is JSONC with one top-level object:

```jsonc
{
  "layer": { "id": "vim", "title": "Vim", "switch": "vim" },   // bundled files only
  "rules": [
    {
      "scope": "editor",                      // a name, a list of names, or "*"
      "when": "vim.mode in [normal, visual]", // optional refinement
      "bind":   { "mod+s": "editor.save",
                  "mod+k left": { "do": "pane.split", "with": "left" } },
      "unbind": ["mod+y"]
    }
  ]
}
```

- `scope` is required. A list means "any of these"; the rule's depth is that of the
  deepest listed scope on the path. `"*"` means every path, dialogs included, at the
  lowest depth.
- `when` is a [condition](#conditions). Without one, the rule applies whenever its scope
  is on the path.
- `bind` maps a sequence to an action. The value is an action id, or
  `{ "do": id, "with": argument }` for an action with an argument.
- `unbind` lists sequences. An applicable unbinding ends the candidate list: nothing
  below it in precedence applies. The key becomes unclaimed unless a candidate above
  the unbinding exists.
- A rule needs `bind`, `unbind` or both. The same sequence may not appear in both.
- Rule order in a file is significant. Within one rule, `bind` keeps its written order.

### Conditions

```
expr  = or
or    = and { "||" and }
and   = unary { "&&" unary }
unary = "!" unary | "(" expr ")" | test
test  = name
      | name ("==" | "!=") value
      | name "in" "[" value { "," value } "]"
name  = ident { "." ident }          scope, scope.fact, or global fact
value = ident | "quoted string"
```

- A bare scope name is true when the scope is on the path. A bare fact is true when it
  is present and not `false`, `0` or empty.
- A missing fact makes `==` and `in` false and `!=` true.
- Values compare exactly. Facts are reported lowercase.
- There is no operator for ancestry. The path order and `scope` express it: a rule with
  scope `vim` already requires being below `editor`.
- A condition that does not parse rejects its rule, with the position of the error.

## Key notation

- `ctrl+shift+g`: modifiers and key joined with `+`, lowercase. Modifiers: `ctrl`,
  `alt`, `shift`, `meta` (Cmd on macOS, Windows key on Windows, Super on Linux), and
  `mod`, which is Cmd on macOS and Ctrl elsewhere. A sequence separates keystrokes with
  spaces: `mod+k mod+s`.
- Keys: a single character as the layout produces it (`a`, `,`, `\`, `[`, `` ` ``,
  `-`, `=`), or a name. Names: `plus` (the `+` key), `space`, `enter`, `tab`,
  `escape`, `backspace`, `delete`, `insert`, `home`, `end`, `pageup`, `pagedown`,
  `up`, `down`, `left`, `right`, `menu` (the context-menu key), `f1` … `f24`.
- **Identity.** A keystroke is identified by the key the layout produces. `shift` is
  part of the identity only for letters and named keys. A character typed with Shift is
  written as the character: `(`, not `shift+9`. `shift+9` is rejected with a message
  that names `(`.
- **AltGr.** On Windows AltGr reports Ctrl and Alt together. When such a chord produces
  a printable character, a rule written for that bare character also matches it
  (Ctrl+Alt+Q producing `@` matches `@`).
- **Labels.** Shortcuts shown in menus, tooltips and the Keymap page follow the
  platform: `Ctrl+Shift+G`, `⌘⇧G` on macOS. `mod` is shown as the platform key.
- Typing a keystroke that would insert text when nothing claims it is a *printable*
  keystroke: no Ctrl, Alt or Meta, and a single character or `space`.

## Actions

An action is a named command the engine can trigger. Every command reachable from the
keyboard is an action, about 185 today.

- **Id** form is `namespace.verb_object`, lowercase with underscores:
  `editor.move_to_beginning_of_line`, `workspace.toggle_terminal`. The namespaces are
  `editor`, `workspace`, `pane`, `search`, `menu`, `terminal`, `markdown`, `dialog`,
  `vim`, `symbols`, `preview`, `outline`, `git`, `extension`. The id of an existing
  action derives from its current name by changing `ns::PascalCase` to
  `ns.snake_case`; `project_symbols` becomes `symbols`.
- **Arguments.** Three actions take one: `pane.activate` (a zero-based tab index),
  `vim.keys` (keys in Vim notation, sent to Vim without being mapped again) and
  `extension.run` (a command id contributed by an extension). Other actions take none;
  an argument for them is an error, as is a missing one.
- **Ids are public.** Layer files, user files and extensions refer to them. An id never
  changes meaning, and renaming one is a breaking change that needs a release note.
- The action table lists, for each id: the id, a description for the Keymap page, and
  whether it takes an argument. The Rust enum that the application handles stays as it
  is; only the strings change.
- An unknown id rejects the binding, not the file.

## Resolution

For one typed sequence and the current focus path, the **candidates** are found like
this.

1. Take every rule of every active layer whose scope is on the path and whose condition
   holds, and every one of its `bind` entries for exactly this sequence and its
   `unbind` entries for this sequence.
2. Order them by, in this priority:
   1. the rule's depth on the path, deeper first (`*` is below `workspace`);
   2. layer height, higher first;
   3. the specificity of the condition, higher first: the number of tests in it, and
      none for a rule without one;
   4. position, later first: a later file position, or a later entry inside one rule's
      `bind`, wins.
3. Cut the list at the first unbinding. Everything below it is discarded.
4. The remaining bindings are the candidates, in order.

A sequence is **pending** when it is a strict prefix of at least one binding that
would be a candidate for the longer sequence: applicable rule, condition true, and not
cut off by an unbinding for that longer sequence.

Consequences the implementation must keep:

- A terminal that unbinds `mod+k left`, `mod+k mod+s` and the other `mod+k …` sequences
  leaves `mod+k` unclaimed there, so the shell receives it. The prefix does not wait
  for continuations that cannot run.
- A rule with a condition beats a rule for the same scope without one, whatever their
  order. That is why `input` with `field == search_query` can override `input`.
- A popup, a snippet or a peek keeps its own keys in Vim mode: they are deeper than
  `vim`, so the Vim layer's unbindings, which are at `vim`, do not reach them.
- To take a key back from the Vim layer, bind it in the `vim` scope: the user layer is
  above the Vim layer there. A rule in a shallower scope, such as `workspace`, does
  not win, because `vim` is the more specific place.

## Dispatch

The engine keeps one session per window with one pending sequence. It does not keep
a pending sequence per layer: a Vim prefix and a base prefix would otherwise contend for it.

Given the pending keystrokes `P` (empty at first) and a new keystroke `k`, let
`S = P + k`:

1. If `S` is pending, consume `k`. Remember whether `S` also has candidates. Report
   **waiting**.
2. Otherwise, if `S` has candidates, report **run** with them, and clear `P`.
3. Otherwise, if `S` is just `k`, report **unclaimed**.
4. Otherwise `P` was abandoned. Find the longest prefix `Q` of `P` that has candidates.
   Report a **replay** of `Q`'s last keystroke with those candidates. When no prefix has
   candidates, replay the first key of `P` with none, which means it goes on as the
   key that was typed. Continue with the rest of `P` plus `k` as a new `S` from step 1.
   Replays are reported in order, ahead of the outcome for `k`.

A pending sequence ends in the same way when nothing is typed:

- After 1000 ms, the sequence is **flushed**: the longest prefix with candidates
  (starting with the whole of `P`) runs, the rest replays, as in step 4.
- A change of the focus path, of the active layers, or of the keymap, flushes it first.
  After a keymap reload the pending keystrokes are dropped.
- Focus changes are compared on scope names and facts both.

The application acts on the result:

- **Run**: try the candidates in order. The first that reports it handled the action
  ends the dispatch. When none does, the key is unclaimed.
- **Unclaimed**: the key belongs to the focused element, which is how Vim, text fields
  and the terminal receive their keys.
- **Replay**: acts as above for a keystroke typed earlier. A replay without candidates
  is delivered as typed input: a printable keystroke inserts its text, anything else
  is passed on as the key it was.

The engine is pure: it holds no clock and no window. The application supplies the time
and the path, and owns the timer. A generation counter on the pending sequence tells a
late timer that it is stale.

## Package layers

A package contributes key bindings with `contributes.keymaps`: a list of
`{ "id", "title", "path" }`. The file is JSONC in the format of the user's `keymap.json`
and declares no `layer` header; its layer is `ext:<id>` and its title is the manifest's
`title` (1 to 64 characters), which is what the Keymap page shows as the origin.

- **Position.** Above Loog's own bindings and below the Vim layer: `loog`, then package
  layers, then `vim`, then the Vim mappings and `keymap.json`. Vim and the user still win,
  and a package can add or take back Loog's keys but cannot take a key from the user.
- **Order.** Packages by id, each package's layers in manifest order. Where two package
  layers bind the same key in the same place, the later one wins, as for any two layers.
- **Always on.** A package layer has no switch. Disabling or removing the package removes
  its layers; the previous resolution returns with no other step.
- **Errors.** As for the user file: a bad entry (unknown action, bad key) is reported with
  the rule and left out, and the rest loads; a file that does not parse, or declares a layer,
  is rejected whole. Both show under the package's rejected resources.
- **Data only.** No code runs. Code that reacts to keys is a separate design (plan P3).

Not decided: schemes with replace and compatible modes (see
[Future: keymap schemes](#future-keymap-schemes)), and a switch a package could name so
that a layer follows a setting.

## Files

| File | Layer | Notes |
| --- | --- | --- |
| `assets/keymaps/loog.json` | base | Replaces `default.json`. |
| `assets/keymaps/vim.json` | vim | The Vim takes-back list, split by mode. |
| `keymap.json` in the configuration folder | user | Written by the user and by the Keymap page. |

- Files are JSONC: comments and trailing commas are allowed.
- **Entry errors.** A bad condition rejects its rule. A bad key, an unknown action id or a wrong
  argument rejects that one entry in `bind` or `unbind`. The rest loads. Each problem is
  reported with the file, the rule and the entry.
- **File errors.** A file that does not parse, or whose top level is not an object with `rules`,
  is rejected entirely and reported. The previous successfully loaded user layer stays active, so a
  half-typed edit does not drop every override. When there is no previous layer the
  user layer is empty. A file in the old format (a top-level array) is this case; it is never
  read, converted or overwritten.
- Saved changes apply immediately.
- **The user file declares no layer.** A `layer` header in it is an error.
- **Template.** When the user asks for the file and none exists, a template is created
  with comments that explain scopes, conditions, key notation and action ids. An existing
  file is never replaced.

## Keymap page

The page lists every action, with the bindings that are active now. It needs:

- A row per action and active binding: action, keystrokes, scope with condition, layer.
  An action without a binding has a row too.
- A filter on the action, the keystrokes, and the scope. Typing a sequence filters by it.
- **Record keys.** Pressing keys names a binding. A keystroke within one second of the
  previous one joins it into a sequence; a later one starts again.
- **Remove**, **move** and **add** a shortcut are separate actions on a row (see
  [Changing a shortcut](#changing-a-shortcut)); moving is removing the old key and
  binding the new one in one step. They write to the user file as small text edits. They keep
  comments, order and the way the user wrote other entries. An entry is found by what it
  means: its scope, its normalized condition and its parsed keystrokes. A change of a
  binding from a lower layer writes a user rule at the same scope and condition, with an
  `unbind` of the old keys when the key changes.
- A binding that an applicable unbinding cuts is not listed as active.
- An explanation on request: for a binding, the rules above it that decide the outcome.

## Shortcut labels

`shortcut_for(action, path)` returns the keystrokes shown next to an action in menus
and tooltips. Of the bindings for the action, keep those whose sequence has this action
as its first candidate on this path. Show the one that comes last in layer and file
order, so a later binding shows over an earlier one (Redo shows `mod+y`, not
`mod+shift+z`). No result when none qualifies.

## Diagnostics

In a debug build, `LOOG_LOG_KEYS=1` prints one line per keystroke: the key, the path
(`workspace(os=windows, surface=editor) > editor(extension=rs) > vim(mode=normal)`),
the outcome, each candidate with its layer, rule position and scope, the pending
sequence and the number of replays. The line is also what the page's explanation shows.

## Feature coverage

Every item is a requirement the replacement keeps. Spelling and format change; behavior
does not, except as listed in [Intended differences](#intended-differences).

| # | Behavior of the current system | Where in this document |
| --- | --- | --- |
| 1 | Chords with Ctrl, Alt, Shift and platform key, and a platform-neutral main modifier | Key notation (`mod`) |
| 2 | Named keys, AltGr characters, printable test, platform labels | Key notation |
| 3 | Sequences with a 1 s timeout; a prefix that has its own binding runs on timeout | Dispatch |
| 4 | An abandoned sequence replays: bound prefixes act, others as typed input | Dispatch step 4 |
| 5 | The context stack, dialogs as separate roots | Focus path |
| 6 | Conditions with `&&`, `\|\|`, `!`, parentheses, `==`, `!=` | Conditions (`>` is expressed by the path) |
| 7 | Deeper context first; user over default; later first | Resolution |
| 8 | Disabling a default binding | `unbind` |
| 9 | Actions with arguments: tab index, Vim keys, extension command | Actions |
| 10 | Keys nothing claims go to the focused element; Vim takes keys back from the application bindings | Layers, Dispatch |
| 11 | JSONC, reload on save, per-entry errors, a template | Files |
| 12 | Keymap page: list, filter, record keys | Keymap page |
| 13 | Rebind, unbind, bind as text edits, found by meaning | Keymap page |
| 14 | Labels follow what would run in the current context | Shortcut labels |
| 15 | `LOOG_LOG_KEYS=1` trace | Diagnostics |
| 16 | All of the roughly 300 default bindings and every context | Scopes; layer files |
| 17 | A command that does not handle the key lets the next one try | Dispatch (Run) |
| 18 | Input composition, list filters and the workspace picker take keys before the engine | Non-goals |

## Intended differences

These change on purpose. The parity harness excludes them by name.

1. **Place, then layer.** The order is depth, then layer, then condition, then
   position. It matches the old order for everything the default bindings do.
   What is new is that the user layer outranks the base in the same place by being a
   layer, not by being later in a file.
2. **Specificity before file order.** Among rules of the same layer and depth, a rule with a condition
   wins regardless of order.
3. **`scope` is required.** A binding without a context used to apply at the deepest
   level. `"*"` now means every path at the lowest depth.
4. **`unbind` replaces `null`.** A binding cannot be disabled by giving it no action.
5. **A broken file keeps the last good user layer.**
6. **No ancestry operator.** `>` is gone; no default binding used it.
7. **Format.** New notation, new action ids, a new file layout. Old files are not read.
8. **Search fields.** `search_input` and `search_results` are one `input` scope with a `field`.
9. **Fold keys.** The old file bound `shift+[` and `shift+]` for Fold and Unfold, keys
   that are typed as `{` and `}` and so never matched. The new file binds `mod+{` and
   `mod+}`. The parity test reads the old two keys as those characters.

## Parity harness

The risk of a rewrite is a binding that stops working. To catch that without reading the
old code while writing the new one:

1. Before the old module is removed, a temporary test in it writes a data file. For each
   row: a set of application facts (the same `ContextFacts` the application already builds
   for both systems), whether Vim is on, a key sequence, and the result: the
   outcome, the ordered `Action` variants, whether it is pending.
   - The fact sets are chosen by hand: one per scope combination that exists in the
     application: 56.
   - The key sequences are every distinct sequence in the current default file, plus the
     keys nothing binds in each context, plus every prefix of a sequence.
   - A second part holds scripted sessions: typed keys with the time between them and the
     expected run, replay and flush results.
2. The file is kept as `src/features/keys/tests/parity.json`. It names Rust `Action`
   variants only, so it does not depend on how ids are spelled.
3. The new engine reproduces it through a table from the old facts to the new focus
   path. Rows marked by [Intended differences](#intended-differences) carry the expected
   new result instead.
4. The old module is deleted in the same change that makes the harness pass.

## Scenarios

The test vectors the engine is built against. Each runs on a small fixture keymap, or on
`loog.json` and `vim.json` where named.

1. `mod+s` in `editor` runs `editor.save`; in `terminal` it is unclaimed.
2. `escape` in `terminal` and in `input` is unclaimed although `workspace` binds it; in
   `input` with `field == search_query` it runs `search.cancel`.
3. `mod+k` then `mod+s` in `workspace` runs `workspace.open_keymap`. In `terminal` the
   first key is unclaimed at once, because every continuation is unbound there.
4. `mod+k` then `x`, with no such binding: `mod+k` replays as typed input, `x` is
   unclaimed.
5. Bindings `a` and `a b`: `a` waits; after 1000 ms `a` runs. `a` then `c` runs `a`,
   then `c` goes on alone.
6. Bindings `a`, `a b`, `a b c`: `a b x` runs the action of `a b`, then `x` is dispatched.
7. With Vim on: `ctrl+d` in `editor` + `vim(mode=normal)` is unclaimed (Vim receives it);
   in `vim(mode=insert)` it runs the base binding for `mod+d` on Windows and Linux.
8. A user rule `scope: vim`, `ctrl+d` bound to an action wins over the Vim layer.
9. `popup` is deeper than `editor`: `down` runs `menu.select_next`, not `editor.move_down`.
10. Under `dialog › trust_prompt`, `mod+b` is unclaimed; `enter` runs `dialog.confirm`.
11. A rule with scope `"*"` applies under a dialog and loses to every scoped rule.
12. Two rules, same layer and scope, one with `when`: the one with `when` wins in both
    file orders.
13. The first candidate returns "not handled": the second runs; when all return it, the
    key is unclaimed.
14. A change of focus path while `mod+k` is pending flushes it first.
15. AltGr: Ctrl+Alt+Q producing `@` runs a binding written `@`.
16. `shift+9` is rejected with a message that suggests `(`.
17. A file with three bindings and one invalid key loads two and reports one.
18. An old-format file (a top-level array) is reported, not read, not changed, and the
    previous user layer stays.
19. `shortcut_for(editor.redo)` is `mod+y` on `loog.json`; it follows a user rebinding at once.
20. Toggling the `vim` switch changes candidates on the next key.
21. Moving a default shortcut from the page writes an unbinding of the old key and a
    binding of the new one; afterwards the old key is unclaimed and the new key runs the
    action.

## Module layout

`src/features/keys/`, replacing `src/features/keymap/` as a whole:

| File | Content |
| --- | --- |
| `chord.rs` | Keystroke type, parse, normalization, labels |
| `scope.rs` | Focus path, facts |
| `when.rs` | Condition parser and evaluator |
| `rules.rs` | Rules, layers, compile |
| `resolve.rs` | Candidates, pending test |
| `session.rs` | The dispatch state machine |
| `actions.rs` | The action table |
| `load.rs` | Files, errors, template |
| `edit.rs` | Text edits for the Keymap page |
| `record.rs` | Key recording |
| `focus_path.rs` | The application's facts to a focus path (replaces `context_stack.rs`) |

`src/app/key_actions.rs` and `src/app/keymap_context.rs` change to the new session and
path. The other callers change their imports only.

## Plan

1. This document, reviewed.
2. The parity data file, generated from the old module.
3. The core, tested against the scenarios: chord, scope, when, rules, resolve, session.
4. The action table, `loog.json` and `vim.json`, checked by the parity harness.
5. Loading, errors, the template, Keymap page editing, recording, labels.
6. Switch the application over, delete `src/features/keymap/`, update `docs/settings.md`,
   `README.md` and `THIRD_PARTY_NOTICES.md`.

Checks are focused: the unit tests of the new module and one compile. Step 6 states in its release
note that custom `keymap.json` files must be rewritten in the new format.

## Provenance

The design is Loog's own. The ideas it draws on are general: boolean conditions on focus
state (as in several editors), layered keymaps with a parent (as in IDEs), and cascade
ordering (as in style sheets). No source code, file format or naming of another editor is
used. The behavior to keep was taken from Loog's current default bindings and
application, and is pinned by the parity data rather than by reading the old code
again. The old module and its entry in `THIRD_PARTY_NOTICES.md` are removed together,
after confirming no file in the new module mentions its origin.

## Open questions

- Whether the user file may use `"*"`. This document allows it.
- Schemes and their migration modes. See [Future: keymap schemes](#future-keymap-schemes).

## Extension hooks

A rule may send the typed keys to an extension: `{ "do": "extension.key", "with": "vendor.name.hook" }`.
The key is consumed. Inside the editor the focus path gains an `input_mode` scope (facts `owner`
and `name`) while an extension announces an input mode, so a package layer can bind keys only
for that mode. See [extension input hooks](extension-input-hooks.md).
