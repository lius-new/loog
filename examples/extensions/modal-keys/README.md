# Example: Modal Keys

An extension that owns input. **Modal Keys: Toggle Mode** turns a normal mode on and off; the
status bar shows the mode. Turn Vim off first: Vim's layer sits above package layers.

| Normal mode | Does | Where it lives |
| --- | --- | --- |
| `h` `j` `k` `l`, `w` `b`, `0` `$`, `g g` `G` | move | application actions, bound as data |
| `u`, `d d` | undo, delete line | application actions |
| `x` `D` `J` `~` | delete character, delete to end of line, join lines, switch case | the extension |
| `i`, `Escape` | enter and leave insert mode | the extension |
| other typing keys | nothing | bound to a no-op hook |

Shows `input.mode` (context key), `extension.key` rules in a package layer, `loog:input/hooks`,
`loog:editor/selection` with a selection lease (an edit made from a caret that has moved is
refused) and a status bar node.
