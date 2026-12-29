# Keyboard navigation outside the text

How a key scheme, from the user's `keymap.json` or an extension's package layer, can work
every part of the window. The application knows nothing about which scheme is in use.

## What was there already

Every clickable place is reached from the keyboard: `F6` goes from part to part, `Tab` and
the arrows move among its controls, `Enter` and `Space` work one, `Shift+F10` opens its
menu, `Escape` goes back to the text (`src/ui/shell/reach.rs`). Lists such as the file tree,
menus and the diff view also have keys of their own. So no feature needs a command of its
own to be usable without the pointer. What was missing is a way to bind other keys to this.

## Inventory

| Where | Keys it had | Commands for key files before |
| --- | --- | --- |
| Editor text | all editing commands | `editor.*` |
| File tree | arrows, `Home` `End`, `Enter`, `F2`, `Delete` | none |
| Search results | arrows, `Enter` | `search.*` |
| Outline, Changes, history, problems | reach: arrows, `Enter`, `Shift+F10` | none |
| Diff view | arrows, page keys, `Home` `End` | none |
| Settings, Keymap, Extensions pages | reach | open only |
| Menus and dialogs | arrows, `Enter`, `Escape` | `menu.*` |
| Panels and side bar | `F6` | show and hide |
| Terminal | all keys go to the shell | `terminal.*` |
| Open tabs | next, previous, by position | no list to pick from |

## What is added

**The `navigate` scope.** On the focus path whenever the keys are not in text: a control the
keyboard is on, the file tree, search results, a menu or dialog, the diff view, a page or
the welcome screen. Its fact `region` is `title`, `side`, `editor`, `git`, `panel`,
`status` or `over`. In it, a typed character is matched against key rules. In fields, the
editor and the terminal it is typed as before.

**The `input_owner` fact.** The extension that owns the input mode, available wherever one
does. A package's rules use it so that they apply only while its mode is on.

**Commands.**

| Command | Does |
| --- | --- |
| `navigate.up` `down` `left` `right` `first` `last` `page_up` `page_down` | what that key does here |
| `navigate.activate` `open_menu` `back` | `Enter`, `Shift+F10`, `Escape` |
| `workspace.focus_left` `right` `up` `down` | the editor pane that way, else the part of the window |
| `workspace.show_open_tabs` | a list of the open tabs to choose from |

Extensions may call the `focus_*` and `show_open_tabs` commands and those that show a
panel or page. They may not call `navigate.*`: working a control stays with a key the person
pressed, so an extension cannot confirm a question on their behalf.

While a dialog is open, the `navigate.*` and `focus_*` commands move in it without closing
it; any other command closes it, as before.

## Limits

- The terminal keeps every key for the shell. `` Ctrl+` `` leaves it.
- Fields are typed in as usual.
- Sequences in `navigate` are key rules, so a leader set in an extension's own configuration
  does not reach there; bind it in `keymap.json`.

## Commands for what the pointer does

What a button or a context menu does has a command id too, so it is in the command palette
and a key file can bind it: `explorer.*`, `git.*`, `diff.*`, `terminal.*`, `outline.*`,
`output.clear`, `extensions.*` and the `editor.select_*` status bar choices. The command
acts on what the matching control would: the row selected in the file tree while it has the
keys, otherwise the file in front.

| Keys | Command |
| --- | --- |
| `Ctrl+O`, `Ctrl+K Ctrl+O`, `Ctrl+N`, `Ctrl+R` | open a file, open a folder, new file, open recent |
| `Ctrl+P`, `Ctrl+T`, `Ctrl+G` | file by name, symbol in the workspace, go to line |
| `Ctrl+Shift+S`, `Ctrl+K S`, `Ctrl+H`, `Ctrl+Q` | save as, save all, replace, quit |
| `Alt+G` then `S` `A` `D` `O` `F` `L` `P` `B` `Z` `V` | source control: include file, include all, discard, open changes, fetch, pull, push, branch, stash, diff layout |
| `Alt+PageDown`, `Alt+PageUp` | next and previous change of a diff |
| ``Ctrl+Shift+` ``, `Ctrl+Shift+5`, `Ctrl+PageDown`, `Ctrl+PageUp`, `Ctrl+Shift+J` | terminal: new, split, next, previous, maximize |

While a terminal has the keys, the chords a shell reads stay with the shell.
