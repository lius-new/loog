# Vim mode

Turn Vim mode on in **Settings → Editor → Vim mode**, or with
`"vim": { "enabled": true }` in `settings.json`. This page lists what the mode
supports and how to configure it. How Vim works with Loog's other editing
features (indentation, multiple cursors, language services) is in
[Editing](editing.md#vim-and-editor-enhancements).

## Configuration

Vim options and key mappings live in a `vimrc` file in the
[configuration folder](settings.md#configuration-files), next to `settings.json`
and `keymap.json`. Run **Open Vim Config** (`workspace.open_vim_config_file`) from
the command palette to create it from [an example](../assets/vimrc.example) and
open it. Saved changes apply immediately. Copy the file between machines to
share your setup.

The file uses Vim's syntax, so a `.vimrc` written for Vim or Neovim mostly loads
as it is. Loog reads these lines and skips the rest, reporting the first skipped
line in a message:

| Line | Meaning |
| --- | --- |
| `" text` | A comment |
| `set ignorecase smartcase hlsearch` | Options; see [Options](#options) |
| `let mapleader = " "` | The leader key, used by `<leader>` (and `maplocalleader` for `<localleader>`) |
| `nmap`, `vmap`, `xmap`, `imap`, `map`, `map!` | A key mapping in Normal, Visual (`v` and `x`), Insert mode, or Normal and Visual mode (`map`) |
| `nnoremap`, `vnoremap`, `xnoremap`, `inoremap`, `noremap`, `noremap!` | The same, written the way Vim recommends |
| `nunmap`, `vunmap`, `xunmap`, `iunmap`, `unmap` | Remove a mapping made earlier |
| `cmd1 \| cmd2` | Several commands on one line (`\|` inside a mapping is written `\\|` or `<Bar>`) |

Not supported, and reported: `<expr>` mappings, select, operator-pending and
command-line mappings (`smap`, `omap`, `cmap`), function keys and `<A-x>`/`<M-x>`
style keys in a mapping, `autocmd`, `function`, plugins (`Plug`, `packadd`), and
options not listed below. `syntax`, `filetype`, `colorscheme` and `highlight`
are ignored without a report.

### Mappings

```vim
let mapleader = " "
inoremap jk <Esc>                 " leave Insert mode with jk
nnoremap <leader>w :w<CR>         " Space w saves
vnoremap <leader>y "+y            " copy the selection to the system clipboard
nnoremap <C-h> <C-w>h
nnoremap <Space> <Nop>            " do nothing
```

- Keys are written in Vim notation: `<Esc>`, `<CR>`, `<Tab>`, `<BS>`, `<Del>`,
  `<Space>`, `<lt>`, `<Bar>`, `<Left>`/`<Right>`/`<Up>`/`<Down>`, `<Home>`,
  `<End>`, `<PageUp>`, `<PageDown>`, `<Insert>` and `<C-x>` for Ctrl with a key.
  `<leader>` and `<localleader>` are replaced when the line is read.
- A mapping applies to the mode in its command. The first key of a multi-key
  mapping waits up to one second for the next one; after that it is typed as
  usual. Mappings made in the vimrc can be several keys long in every mode.
- **Mappings are never recursive.** The keys on the right are typed as if no
  mapping existed, so `map` and `noremap` behave the same.
- `<silent>`, `<buffer>`, `<nowait>`, `<unique>` and `<script>` are accepted and
  ignored.
- A mapping in `keymap.json` for the same keys wins over one in the vimrc when its
  rule is in the `vim` scope. See
  [Key bindings](settings.md#key-bindings) for `vim.keys`, which does the same
  from `keymap.json`, and for other actions such as `editor.save`.
- Mapping commands also work on the command line (`:nnoremap ...`) and last until
  the vimrc is read again.

### Options

`:set` on the command line changes an option for the current session. A `set`
line in the vimrc is read again whenever the file or `settings.json` changes.
The forms are `option`, `nooption`, `invoption` and `option!` (toggle), and
`option?` shows the value.

| Option | Short | Meaning | In `settings.json` |
| --- | --- | --- | --- |
| `ignorecase` | `ic` | Search and `:s` ignore case | `vim.ignore_case` |
| `smartcase` | `scs` | With `ignorecase`, a capital letter in the pattern matches case | `vim.smart_case` |
| `hlsearch` | `hls` | Highlight the matches of the last search | `vim.hlsearch` (on by default) |
| `clipboard=unnamed` or `unnamedplus` | `cb` | Yanks, deletes and puts without a register use the system clipboard; `clipboard=` turns it off | `vim.system_clipboard` |

`:noh` hides the highlight until the next search.

## Commands

Normal and Visual mode keys follow Vim. This is what Loog implements.

| Area | Supported |
| --- | --- |
| Modes | Normal, Insert, Replace, Visual (character, line, block) |
| Motions | `h j k l`, `gj gk`, `w b e ge` and the `W B E gE` forms, `0 ^ $ _ + - <CR> <BS> <Space>`, `gg G`, `f F t T ; ,`, `%`, `{ }`, `H M L`, marks `'x` and `` `x ``, `/ ? n N * #` |
| Operators | `d c y > < gu gU g~`, each with a motion, a text object, a count, or doubled for lines; `D C Y S s x X r R J gJ ~ p P . u <C-r> <C-a> <C-x>` |
| Text objects | `iw aw iW aW`, `is as`, `ip ap`, `i" a" i' a' i\` a\``, `i( a( ib ab`, `i[ a[`, `i{ a{ iB aB`, `i< a<`, `it at`; with a count for nesting |
| Registers | `"a`–`"z` (and `"A`–`"Z` to append), `"0`, `"1`–`"9`, `"-`, `"_`, `"+` and `"*` (system clipboard), `".` `":` `"/` to read |
| Marks and jumps | `m{a-z}`, `'` and `` ` ``, `<C-o>`, `<C-i>`, `''` |
| Macros | `q{register}`, `@{register}`, `@@`, and `.` repeat |
| Other | `zz zt zb`, folds `zc zo zM zR zf{motion}` (and `zf` on a visual selection), `gv`, `gd gD gy gi gr K` (language services), `<C-d> <C-u> <C-f> <C-b>` |

Operators and text objects combine as in Vim: `ci"`, `dap`, `yit`, `>i{`,
`gUis`, `d2aw`.

### Ex commands

Press `:` in Normal or Visual mode. A range goes before the command: a number,
`.`, `$`, `%`, `'<,'>`, `+n`, `-n`, or two joined by `,`.

| Command | Does |
| --- | --- |
| `:w`, `:update` | Save |
| `:q`, `:q!`, `:wq`, `:x`, `:close` | Close the tab (`!` discards changes) |
| `:{n}` | Go to a line |
| `:s/pat/rep/[gi I]`, `:&`, `:&&` | Substitute; `&` repeats the last one, `&&` with its flags. The `c` flag is not supported |
| `:d [reg]`, `:y [reg]` | Delete or yank lines |
| `:m {addr}`, `:t {addr}` (`:co`) | Move or copy lines below `{addr}` (`0` is above the first line) |
| `:j[!]` | Join lines (`!` keeps the white space) |
| `:>`, `:<` | Shift lines (`:>>` shifts twice) |
| `:g/pat/cmd`, `:v/pat/cmd` (`:g!`) | Run an Ex command on the lines that match (or do not). A command that adds or removes lines is followed correctly; one undo reverses it all |
| `:normal keys` (`:norm`) | Type Normal mode keys, once or on each line of a range |
| `:sort[!] [n] [i] [u]` | Sort lines: `!` reverse, `n` by number, `i` ignore case, `u` unique |
| `:u`, `:red` | Undo and redo |
| `:reg`, `:marks`, `:k{a-z}` / `:mark` | List registers or marks; set a mark |
| `:set`, `:noh` | Options and search highlight |
| `:map` family, `:let mapleader=` | Mappings, as in the [vimrc](#mappings) |
| `:e {path}`, `:bn`, `:bp` | Open a file (a relative path starts at the active file's folder); next and previous tab |
| `:sp [path]`, `:vs [path]` (`:new`, `:vnew`) | Split the pane below or to the right, optionally opening a file |

Other commands report `E492: Not an editor command`. Ex commands are not
separated by `|` on the command line; use `:g` or the vimrc for that.

`Ctrl+C` copies and `Ctrl+X` cuts the selection in Visual mode through the `"+`
register, so IDE shortcuts keep working. `:w`, `:q` and `:wq` use Loog's own
save and tab handling, including language-server formatting on save.
