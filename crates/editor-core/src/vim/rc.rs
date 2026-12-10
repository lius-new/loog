//! `vimrc`: the part of Vim script Loog reads.
//!
//! A line is a comment (`"`), a `set` of an option, a `let mapleader`, or a
//! key mapping (`map`, `nmap`, `inoremap`, `unmap` and their abbreviations).
//! `|` separates commands. Anything else is skipped with a warning, so a file
//! written for Vim or Neovim still loads. Mappings are never recursive: a
//! right-hand side is typed as if no mapping existed, like `noremap`.

use super::key::Key;

/// The modes a mapping applies to. Operator-pending, select and command-line
/// mappings are not supported and are dropped with a warning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapModes {
    pub normal: bool,
    pub visual: bool,
    pub insert: bool,
}

impl MapModes {
    pub fn is_empty(self) -> bool {
        !(self.normal || self.visual || self.insert)
    }
}

/// `:map {lhs} {rhs}`, with `<leader>` already replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub modes: MapModes,
    pub lhs: Vec<Key>,
    pub rhs: Vec<Key>,
}

/// An option Loog's Vim layer has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opt {
    IgnoreCase,
    SmartCase,
    HlSearch,
    Clipboard,
}

impl Opt {
    pub fn name(self) -> &'static str {
        match self {
            Opt::IgnoreCase => "ignorecase",
            Opt::SmartCase => "smartcase",
            Opt::HlSearch => "hlsearch",
            Opt::Clipboard => "clipboard",
        }
    }

    fn find(name: &str) -> Option<Self> {
        Some(match name {
            "ignorecase" | "ic" => Opt::IgnoreCase,
            "smartcase" | "scs" => Opt::SmartCase,
            "hlsearch" | "hls" => Opt::HlSearch,
            "clipboard" | "cb" => Opt::Clipboard,
            _ => return None,
        })
    }
}

/// One argument of `:set`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetArg {
    On(Opt),
    Off(Opt),
    Toggle(Opt),
    Query(Opt),
    Assign(Opt, String),
}

/// Parse one `:set` argument: `ic`, `noic`, `invic`, `ic!`, `ic?`,
/// `clipboard=unnamedplus`.
pub fn parse_set_arg(arg: &str) -> Result<SetArg, String> {
    if let Some((name, value)) = arg.split_once(['=', ':']) {
        let name = name.trim_end_matches(['+', '-', '^']);
        return match Opt::find(name) {
            Some(Opt::Clipboard) => Ok(SetArg::Assign(Opt::Clipboard, value.to_owned())),
            Some(option) => Err(format!(
                "E474: Invalid argument: {arg} ({} takes no value)",
                option.name()
            )),
            None => Err(format!("E518: Unknown option: {name}")),
        };
    }
    if let Some(name) = arg.strip_suffix('?') {
        return Opt::find(name)
            .map(SetArg::Query)
            .ok_or_else(|| format!("E518: Unknown option: {name}"));
    }
    if let Some(name) = arg.strip_suffix('!') {
        return Opt::find(name)
            .map(SetArg::Toggle)
            .ok_or_else(|| format!("E518: Unknown option: {name}"));
    }
    if let Some(option) = Opt::find(arg) {
        return Ok(SetArg::On(option));
    }
    if let Some(name) = arg.strip_prefix("inv")
        && let Some(option) = Opt::find(name)
    {
        return Ok(SetArg::Toggle(option));
    }
    if let Some(name) = arg.strip_prefix("no")
        && let Some(option) = Opt::find(name)
    {
        return Ok(SetArg::Off(option));
    }
    Err(format!("E518: Unknown option: {arg}"))
}

/// A change to the mappings, kept in the order it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MapOp {
    Map(Mapping),
    Unmap(MapModes, Vec<Key>),
}

/// What a vimrc asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rc {
    pub options: Vec<SetArg>,
    pub maps: Vec<MapOp>,
    pub warnings: Vec<String>,
}

impl Rc {
    pub fn mappings(&self) -> Vec<&Mapping> {
        self.maps
            .iter()
            .filter_map(|op| match op {
                MapOp::Map(mapping) => Some(mapping),
                MapOp::Unmap(..) => None,
            })
            .collect()
    }
}

/// Parser state that outlives one line: the leader keys.
#[derive(Clone, Debug)]
pub struct RcParser {
    pub leader: Vec<Key>,
    pub local_leader: Vec<Key>,
}

impl Default for RcParser {
    fn default() -> Self {
        Self {
            leader: vec![Key::Char('\\')],
            local_leader: vec![Key::Char('\\')],
        }
    }
}

/// Parse a whole vimrc.
pub fn parse(source: &str) -> (Rc, RcParser) {
    let mut parser = RcParser::default();
    let mut rc = Rc::default();
    for (index, line) in source.trim_start_matches('\u{feff}').lines().enumerate() {
        let before = rc.warnings.len();
        parser.parse_line(line, &mut rc);
        for warning in &mut rc.warnings[before..] {
            *warning = format!("line {}: {warning}", index + 1);
        }
    }
    (rc, parser)
}

/// Commands that mean nothing in Loog and need no warning.
const IGNORED: &[&str] = &[
    "syntax",
    "syn",
    "filetype",
    "colorscheme",
    "colo",
    "scriptencoding",
    "scriptenc",
    "highlight",
    "hi",
    "echo",
    "echom",
    "silent",
    "runtime",
    "packadd",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Map,
    Unmap,
}

/// Mapping commands: name, kind, modes (`n` Normal, `v` Visual, `i` Insert,
/// `s`/`o`/`c`/`l` unsupported).
const MAP_COMMANDS: &[(&str, Kind, &str)] = &[
    ("map", Kind::Map, "nvo"),
    ("nm", Kind::Map, "n"),
    ("nmap", Kind::Map, "n"),
    ("vm", Kind::Map, "v"),
    ("vmap", Kind::Map, "v"),
    ("xm", Kind::Map, "v"),
    ("xmap", Kind::Map, "v"),
    ("im", Kind::Map, "i"),
    ("imap", Kind::Map, "i"),
    ("sm", Kind::Map, "s"),
    ("smap", Kind::Map, "s"),
    ("om", Kind::Map, "o"),
    ("omap", Kind::Map, "o"),
    ("cm", Kind::Map, "c"),
    ("cmap", Kind::Map, "c"),
    ("no", Kind::Map, "nvo"),
    ("noremap", Kind::Map, "nvo"),
    ("nn", Kind::Map, "n"),
    ("nnoremap", Kind::Map, "n"),
    ("vn", Kind::Map, "v"),
    ("vnoremap", Kind::Map, "v"),
    ("xn", Kind::Map, "v"),
    ("xnoremap", Kind::Map, "v"),
    ("ino", Kind::Map, "i"),
    ("inoremap", Kind::Map, "i"),
    ("snor", Kind::Map, "s"),
    ("snoremap", Kind::Map, "s"),
    ("ono", Kind::Map, "o"),
    ("onoremap", Kind::Map, "o"),
    ("cno", Kind::Map, "c"),
    ("cnoremap", Kind::Map, "c"),
    ("unm", Kind::Unmap, "nvo"),
    ("unmap", Kind::Unmap, "nvo"),
    ("nun", Kind::Unmap, "n"),
    ("nunmap", Kind::Unmap, "n"),
    ("vu", Kind::Unmap, "v"),
    ("vunmap", Kind::Unmap, "v"),
    ("xu", Kind::Unmap, "v"),
    ("xunmap", Kind::Unmap, "v"),
    ("iu", Kind::Unmap, "i"),
    ("iunmap", Kind::Unmap, "i"),
    ("sunm", Kind::Unmap, "s"),
    ("sunmap", Kind::Unmap, "s"),
    ("ou", Kind::Unmap, "o"),
    ("ounmap", Kind::Unmap, "o"),
    ("cu", Kind::Unmap, "c"),
    ("cunmap", Kind::Unmap, "c"),
];

/// Whether `name` starts a command this module reads.
pub fn is_command(name: &str) -> bool {
    name == "let" || MAP_COMMANDS.iter().any(|(known, ..)| *known == name)
}

impl RcParser {
    /// Parse one line, adding to `rc`.
    pub fn parse_line(&mut self, line: &str, rc: &mut Rc) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('"') {
            return;
        }
        for command in split_bar(line) {
            self.parse_command(command.trim(), rc);
        }
    }

    fn parse_command(&mut self, command: &str, rc: &mut Rc) {
        let command = command.trim_start_matches(':').trim_start();
        let name_len = command
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(command.len());
        let (name, rest) = command.split_at(name_len);
        let bang = rest.starts_with('!');
        let rest = rest.trim_start_matches('!').trim_start();
        match name {
            "" => {}
            "set" | "se" | "setlocal" | "setl" | "setglobal" | "setg" => {
                for argument in rest.split_whitespace() {
                    match parse_set_arg(argument) {
                        Ok(set) => rc.options.push(set),
                        Err(error) => rc.warnings.push(error),
                    }
                }
            }
            "let" => self.parse_let(rest, rc),
            _ if IGNORED.contains(&name) => {}
            _ => match MAP_COMMANDS.iter().find(|(known, ..)| *known == name) {
                Some((_, kind, modes)) => self.parse_map(*kind, modes, bang, rest, rc),
                None => rc.warnings.push(format!("not supported: {command}")),
            },
        }
    }

    fn parse_let(&mut self, rest: &str, rc: &mut Rc) {
        let Some((name, value)) = rest.split_once('=') else {
            rc.warnings.push(format!("not supported: let {rest}"));
            return;
        };
        let name = name.trim().trim_start_matches("g:");
        let leader = match name {
            "mapleader" => &mut self.leader,
            "maplocalleader" => &mut self.local_leader,
            _ => {
                rc.warnings.push(format!("not supported: let {rest}"));
                return;
            }
        };
        let value = value.trim();
        let inner = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')));
        let Some(inner) = inner else {
            rc.warnings.push(format!("not supported: let {rest}"));
            return;
        };
        // "\<Space>" is Vim's way to write a special key in a string.
        let keys = Key::parse(&inner.replace("\\<", "<"));
        if keys.is_empty() {
            rc.warnings.push(format!("not supported: let {rest}"));
        } else {
            *leader = keys;
        }
    }

    fn parse_map(&mut self, kind: Kind, modes: &str, bang: bool, rest: &str, rc: &mut Rc) {
        let mut rest = rest;
        // Arguments that only narrow where or how a mapping shows.
        loop {
            let lower = rest.to_ascii_lowercase();
            let Some(argument) = ["<silent>", "<buffer>", "<nowait>", "<unique>", "<script>"]
                .into_iter()
                .find(|argument| lower.starts_with(argument))
            else {
                break;
            };
            rest = rest[argument.len()..].trim_start();
        }
        if rest.to_ascii_lowercase().starts_with("<expr>") {
            rc.warnings
                .push("not supported: <expr> mappings".to_owned());
            return;
        }
        let mut selected = MapModes::default();
        let mut dropped = false;
        // `map!` is Insert and Command-line mode; `map` is Normal, Visual and
        // Operator-pending.
        let wanted = if bang { "i" } else { modes };
        for mode in wanted.chars() {
            match mode {
                'n' => selected.normal = true,
                'v' => selected.visual = true,
                'i' => selected.insert = true,
                _ => dropped = true,
            }
        }
        if selected.is_empty() {
            rc.warnings
                .push("not supported: select, operator-pending and command-line mappings".into());
            return;
        }
        let _ = dropped;
        let (lhs, rhs) = match rest.split_once(char::is_whitespace) {
            Some((lhs, rhs)) => (lhs, rhs.trim_start()),
            None => (rest, ""),
        };
        if lhs.is_empty() {
            rc.warnings.push("a mapping needs keys".to_owned());
            return;
        }
        let nop = rhs.eq_ignore_ascii_case("<nop>");
        for text in [lhs, if nop { "" } else { rhs }] {
            if let Some(unknown) = unknown_notation(&self.expand_leaders(text)) {
                rc.warnings
                    .push(format!("not supported: key {unknown} in a mapping"));
                return;
            }
        }
        let lhs = Key::parse(&self.expand_leaders(lhs));
        if kind == Kind::Unmap {
            rc.maps.push(MapOp::Unmap(selected, lhs));
            return;
        }
        let rhs = if nop {
            Vec::new()
        } else {
            Key::parse(&self.expand_leaders(rhs))
        };
        rc.maps.push(MapOp::Map(Mapping {
            modes: selected,
            lhs,
            rhs,
        }));
    }

    /// Replace `<leader>` and `<localleader>` (any case) with their keys.
    fn expand_leaders(&self, text: &str) -> String {
        let notation = |keys: &[Key]| keys.iter().map(Key::notation).collect::<String>();
        let mut out = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('<') {
            out.push_str(&rest[..start]);
            let tail = &rest[start..];
            let lower = tail.to_ascii_lowercase();
            if lower.starts_with("<leader>") {
                out.push_str(&notation(&self.leader));
                rest = &tail["<leader>".len()..];
            } else if lower.starts_with("<localleader>") {
                out.push_str(&notation(&self.local_leader));
                rest = &tail["<localleader>".len()..];
            } else {
                out.push('<');
                rest = &tail[1..];
            }
        }
        out.push_str(rest);
        out
    }
}

/// The first `<Name>` that looks like key notation but is not one the Vim
/// layer has (`<F5>`, `<A-x>`), which would otherwise be typed as characters.
fn unknown_notation(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let tail = &rest[start..];
        if let Some(end) = tail.find('>') {
            let inner = &tail[1..end];
            let notation = &tail[..=end];
            if !inner.is_empty()
                && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && Key::parse(notation).len() != 1
            {
                return Some(notation.to_owned());
            }
        }
        rest = &tail[1..];
    }
    None
}

/// Split at `|`, except `\|` and the `<Bar>` notation, which is not `|`.
fn split_bar(line: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'|') {
            chars.next();
            parts.last_mut().unwrap().push('|');
        } else if c == '|' {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(source: &str) -> Vec<Key> {
        Key::parse(source)
    }

    #[test]
    fn options_maps_and_leader_are_read() {
        let (rc, _) = parse(
            "\" comment\n\
             set ignorecase smartcase nohlsearch\n\
             let mapleader = \" \"\n\
             inoremap jk <Esc>\n\
             nnoremap <leader>w :w<CR>\n\
             vmap <silent> <Leader>y \"+y\n\
             syntax on\n\
             nmap Q :make<CR> | set ic\n",
        );
        assert_eq!(
            rc.options,
            [
                SetArg::On(Opt::IgnoreCase),
                SetArg::On(Opt::SmartCase),
                SetArg::Off(Opt::HlSearch),
                SetArg::On(Opt::IgnoreCase),
            ]
        );
        let maps = rc.mappings();
        assert_eq!(maps.len(), 4);
        assert_eq!(maps[0].lhs, keys("jk"));
        assert!(maps[0].modes.insert && !maps[0].modes.normal);
        assert_eq!(maps[1].lhs, keys("<Space>w"));
        assert_eq!(maps[1].rhs, keys(":w<CR>"));
        assert!(maps[2].modes.visual && !maps[2].modes.normal);
        assert_eq!(maps[2].lhs, keys("<Space>y"));
        assert!(rc.warnings.is_empty(), "{:?}", rc.warnings);
        let (rc, _) = parse("nmap <F5> :make<CR>");
        assert!(rc.maps.is_empty());
        assert_eq!(rc.warnings.len(), 1);
    }

    #[test]
    fn plain_map_covers_normal_and_visual_and_unmap_keeps_its_place() {
        let (rc, _) = parse("map Q gq\nunmap Q\nnunmap x");
        let maps = rc.mappings();
        assert!(maps[0].modes.normal && maps[0].modes.visual && !maps[0].modes.insert);
        assert_eq!(rc.maps.len(), 3);
        assert!(matches!(&rc.maps[1], MapOp::Unmap(modes, _) if modes.normal && modes.visual));
        assert!(matches!(&rc.maps[2], MapOp::Unmap(modes, _) if modes.normal && !modes.visual));
    }

    #[test]
    fn unsupported_lines_warn_and_do_not_stop_the_file() {
        let (rc, _) = parse(
            "set number\nPlug 'tpope/vim-surround'\nomap x y\ncnoremap a b\nnnoremap a b\n",
        );
        assert_eq!(rc.mappings().len(), 1);
        assert_eq!(rc.warnings.len(), 4, "{:?}", rc.warnings);
        assert!(rc.warnings[0].starts_with("line 1:"));
    }

    #[test]
    fn nop_and_escaped_bars_are_read() {
        let (rc, _) = parse("nnoremap <Space> <Nop>\nnnoremap a :s/x\\|y/z/<CR>");
        let maps = rc.mappings();
        assert!(maps[0].rhs.is_empty());
        assert_eq!(maps[1].rhs, keys(":s/x|y/z/<CR>"));
    }

    #[test]
    fn set_arguments() {
        assert_eq!(parse_set_arg("ic"), Ok(SetArg::On(Opt::IgnoreCase)));
        assert_eq!(parse_set_arg("noscs"), Ok(SetArg::Off(Opt::SmartCase)));
        assert_eq!(parse_set_arg("invhls"), Ok(SetArg::Toggle(Opt::HlSearch)));
        assert_eq!(parse_set_arg("hls!"), Ok(SetArg::Toggle(Opt::HlSearch)));
        assert_eq!(parse_set_arg("ic?"), Ok(SetArg::Query(Opt::IgnoreCase)));
        assert_eq!(
            parse_set_arg("clipboard=unnamedplus"),
            Ok(SetArg::Assign(Opt::Clipboard, "unnamedplus".into()))
        );
        assert!(parse_set_arg("number").is_err());
    }
}
