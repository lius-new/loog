# Example: Key Scheme

Data only: no component, no code. `contributes.keymaps` points at a JSONC file in the format of
the user's `keymap.json`. Loog places the layer above its own bindings and below Vim and the
user's file; disabling or removing the extension removes it. A binding that names an action
that does not exist is reported with the extension's other rejected resources and left out.

| Keys | Does |
| --- | --- |
| `Alt+Shift+Up` / `Down` | move the line |
| `Alt+Left` / `Right` | move by words |
| `Ctrl+K D` | delete the line (a two-stroke sequence) |
| `Alt+M` in a `.md` file | toggle the drawer (`when`) |
| `Alt+O` in a `.rs` file | toggle the Output panel (`when`) |
