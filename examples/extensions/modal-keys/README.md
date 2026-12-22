# Example: Modal Keys

The smallest extension that owns input. **Modal Keys: Toggle Mode** turns a normal mode on
and off. In normal mode `x` deletes the character under the caret and `i` enters insert mode;
`Escape` returns from insert mode. Only the keys the layer binds are taken; a real modal mode
binds every printable key.

Shows `input.mode` (context key), `extension.key` rules in a package layer, `loog:input/hooks`,
and `loog:editor/selection` with a selection lease, which refuses an edit made from a caret that
has moved. Turn Vim off first: Vim's layer sits above package layers.
