//! More Ex commands: line moves and copies, `:g`, `:normal`, `:sort`, shifts,
//! joins, undo, register and mark listings, marks, and the commands that ask
//! the application to open files or split panes.

use crate::text::{Edit, EditKind, EditorMut, Selection};

use super::command::{Action, Command, Operator, Simple, Target};
use super::ex::{Lines, parse_address};
use super::motion::first_non_blank;
use super::{Host, Key, Mode, Request, ViewKey, Vim, rc, search};

impl Vim {
    /// An Ex command that is not one of the basic ones. Returns whether
    /// `name` was one of these.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ex_more(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        name: &str,
        bang: bool,
        args: &str,
        range: Option<Lines>,
        visual: Option<Lines>,
    ) -> bool {
        let current = editor.line_of(editor.cursor());
        let last_line = editor.line_count() - 1;
        let lines = range.unwrap_or((current, current));
        match name {
            "m" | "move" => self.ex_move(editor, lines, current, args, visual, true),
            "t" | "co" | "copy" => self.ex_move(editor, lines, current, args, visual, false),
            "j" | "join" => {
                let (first, last) = lines;
                editor.set_cursor(editor.line_start(first));
                self.run_simple(
                    editor,
                    host,
                    Action::Simple(Simple::Join { spaces: !bang }),
                    Some((last - first + 1).max(2)),
                );
            }
            "u" | "undo" => self.run_simple(editor, host, Action::Simple(Simple::Undo), None),
            "red" | "redo" => self.run_simple(editor, host, Action::Simple(Simple::Redo), None),
            "norm" | "normal" => self.ex_normal(editor, host, range, args),
            "sor" | "sort" => self.ex_sort(editor, range.unwrap_or((0, last_line)), bang, args),
            "g" | "global" => {
                self.ex_global(editor, host, bang, range.unwrap_or((0, last_line)), args)
            }
            "v" | "vglobal" => {
                self.ex_global(editor, host, true, range.unwrap_or((0, last_line)), args)
            }
            "reg" | "registers" | "di" | "display" => {
                let entries = self.registers.summary();
                let text = if entries.is_empty() {
                    "No registers".to_owned()
                } else {
                    entries
                        .iter()
                        .map(|(name, text)| format!("\"{name} {}", shorten(text)))
                        .collect::<Vec<_>>()
                        .join("  ")
                };
                self.show_message(text, false);
            }
            "marks" => {
                let Some(ViewKey { document, .. }) = self.view else {
                    return true;
                };
                let mut marks: Vec<_> = self
                    .marks
                    .iter()
                    .filter(|((marked, _), _)| *marked == document)
                    .map(|((_, mark), offset)| (*mark, editor.line_of(*offset) + 1))
                    .collect();
                marks.sort_unstable();
                let text = if marks.is_empty() {
                    "No marks set".to_owned()
                } else {
                    marks
                        .iter()
                        .map(|(mark, line)| format!("'{mark}:{line}"))
                        .collect::<Vec<_>>()
                        .join("  ")
                };
                self.show_message(text, false);
            }
            "ma" | "mark" | "k" => self.ex_mark(editor, lines.1, args),
            _ if name.len() == 2 && name.starts_with('k') => {
                let mark = name[1..].to_owned();
                self.ex_mark(editor, lines.1, &mark);
            }
            "e" | "edit" => {
                if args.is_empty() {
                    self.show_message("E32: No file name (use :e {file})", true);
                } else {
                    host.request(Request::Open {
                        path: args.to_owned(),
                    });
                }
            }
            "bn" | "bnext" => host.request(Request::NextTab),
            "bp" | "bprevious" | "bN" | "bNext" => host.request(Request::PreviousTab),
            "sp" | "split" | "new" => host.request(Request::Split {
                vertical: false,
                path: (!args.is_empty()).then(|| args.to_owned()),
            }),
            "vs" | "vsp" | "vsplit" | "vne" | "vnew" => host.request(Request::Split {
                vertical: true,
                path: (!args.is_empty()).then(|| args.to_owned()),
            }),
            _ => return false,
        }
        true
    }

    fn run_simple(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        action: Action,
        count: Option<usize>,
    ) {
        self.run(
            editor,
            host,
            Command {
                register: None,
                count,
                action,
            },
        );
    }

    /// `:mapping` commands and `let mapleader` typed on the command line.
    pub(super) fn ex_rc(&mut self, line: &str) {
        let mut out = rc::Rc::default();
        self.rc_parser.parse_line(line, &mut out);
        self.rc_changes.maps.append(&mut out.maps);
        if let Some(warning) = out.warnings.first() {
            self.show_message(warning.clone(), true);
        }
    }

    /// `:>` and `:<`: shift the lines once per character typed.
    pub(super) fn ex_shift(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        (first, last): Lines,
        shift: char,
        width: usize,
    ) {
        let operator = if shift == '>' {
            Operator::Indent
        } else {
            Operator::Outdent
        };
        editor.set_cursor(editor.line_start(first));
        for _ in 0..width {
            self.run_simple(
                editor,
                host,
                Action::Operate(operator, Target::Lines),
                Some(last - first + 1),
            );
        }
    }

    /// `:&` and `:&&`: repeat the last substitution.
    pub(super) fn ex_repeat_substitute(
        &mut self,
        editor: &mut EditorMut<'_>,
        lines: Lines,
        keep_flags: bool,
    ) {
        let Some((pattern, replacement, flags)) = self.last_substitute.clone() else {
            self.show_message("E35: No previous regular expression", true);
            return;
        };
        let escape = |text: &str| text.replace('/', "\\/");
        let flags = if keep_flags { flags } else { String::new() };
        let args = format!("/{}/{}/{flags}", escape(&pattern), escape(&replacement));
        self.substitute(editor, lines, &args);
    }

    /// Replace `edits` and put the cursor on the first non-blank of `line`
    /// (counted after the edit).
    fn edit_to_line(&mut self, editor: &mut EditorMut<'_>, edits: Vec<Edit>, line: usize) -> bool {
        let opened = !self.group_open;
        if opened {
            editor.begin_group();
        }
        let result = editor.edit(EditKind::Other, edits, |_, buffer| {
            let line = line.min(buffer.line_count() - 1);
            Selection::caret(first_non_blank(buffer, line))
        });
        if opened {
            editor.end_group();
        }
        match result {
            Ok(_) => true,
            Err(error) => {
                self.show_message(error.to_string(), true);
                false
            }
        }
    }

    /// The destination of `:m` and `:t`: `None` for "above the first line".
    fn destination(
        &mut self,
        editor: &mut EditorMut<'_>,
        current: usize,
        args: &str,
        visual: Option<Lines>,
    ) -> Option<Option<usize>> {
        let args = args.trim();
        if args == "0" {
            return Some(None);
        }
        match parse_address(editor, current, args, visual) {
            Ok(Some((line, rest))) if rest.trim().is_empty() => {
                if line >= editor.line_count() {
                    self.show_message("E16: Invalid range", true);
                    return None;
                }
                Some(Some(line))
            }
            Ok(_) => {
                self.show_message("E14: Invalid address", true);
                None
            }
            Err(error) => {
                self.show_message(error, true);
                None
            }
        }
    }

    /// `:m` (`moving`) and `:t`/`:copy`.
    fn ex_move(
        &mut self,
        editor: &mut EditorMut<'_>,
        (first, last): Lines,
        current: usize,
        args: &str,
        visual: Option<Lines>,
        moving: bool,
    ) {
        let Some(dest) = self.destination(editor, current, args, visual) else {
            return;
        };
        let count = last - first + 1;
        if moving && dest.is_some_and(|dest| dest >= first && dest < last) {
            self.show_message("E134: Cannot move a range of lines into itself", true);
            return;
        }
        if moving && (dest == Some(last) || first.checked_sub(1) == dest) {
            // Already there.
            if dest == Some(last) || dest.is_none() && first == 0 {
                return;
            }
            if first > 0 && dest == Some(first - 1) {
                return;
            }
        }
        let newline = editor.line_ending();
        let rows: Vec<String> = (first..=last)
            .map(|line| editor.text()[editor.line_range(line)].to_owned())
            .collect();
        let block = rows.join(newline);
        let insert = match dest {
            None => Edit::insert(0, format!("{block}{newline}")),
            Some(dest) => {
                let end = editor.line_range_with_break(dest).end;
                if end > editor.line_range(dest).end {
                    Edit::insert(end, format!("{block}{newline}"))
                } else {
                    Edit::insert(end, format!("{newline}{block}"))
                }
            }
        };
        let mut edits = vec![insert];
        if moving {
            let delete = if last + 1 < editor.line_count() {
                editor.line_start(first)..editor.line_start(last + 1)
            } else if first > 0 {
                editor.line_range(first - 1).end..editor.line_range(last).end
            } else {
                return;
            };
            edits.push(Edit::delete(delete));
            edits.sort_by_key(|edit| edit.range.start);
        }
        let above = dest.is_none_or(|dest| dest < first);
        let start = dest.map_or(0, |dest| dest + 1);
        let cursor_line = match (moving, above) {
            (true, false) => dest.unwrap_or(0),
            _ => start + count - 1,
        };
        self.edit_to_line(editor, edits, cursor_line);
    }

    /// `:k {a-z}` and `:mark {a-z}`: set a mark at the start of `line`.
    fn ex_mark(&mut self, editor: &mut EditorMut<'_>, line: usize, args: &str) {
        let mut chars = args.chars();
        match (chars.next(), chars.next(), self.view) {
            (Some(mark), None, Some(view)) if mark.is_ascii_lowercase() => {
                self.marks
                    .insert((view.document, mark), editor.line_start(line));
            }
            _ => self.show_message("E191: Argument must be a letter", true),
        }
    }

    /// Feed `keys` as Normal mode commands, and leave any mode they entered.
    fn feed_normal(&mut self, editor: &mut EditorMut<'_>, host: &mut dyn Host, keys: &[Key]) {
        for &key in keys {
            self.feed(editor, host, key);
        }
        self.command_line = None;
        self.keys.clear();
        if self.mode != Mode::Normal {
            self.feed(editor, host, Key::Esc);
        }
    }

    /// `:[range]normal {keys}`: run keys at the cursor, or on each line.
    fn ex_normal(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        range: Option<Lines>,
        keys: &str,
    ) {
        let keys = Key::parse(keys);
        let Some((first, last)) = range else {
            self.feed_normal(editor, host, &keys);
            return;
        };
        let opened = !self.group_open;
        if opened {
            editor.begin_group();
            self.group_open = true;
        }
        let (mut line, mut last) = (first, last as isize);
        while (line as isize) <= last && line < editor.line_count() {
            let before = editor.line_count() as isize;
            editor.set_cursor(editor.line_start(line));
            self.feed_normal(editor, host, &keys);
            let delta = editor.line_count() as isize - before;
            last += delta;
            line = (line as isize + 1 + delta).max(0) as usize;
        }
        if opened {
            editor.end_group();
            self.group_open = false;
        }
    }

    /// `:[range]sort[!] [n] [i] [u]`.
    fn ex_sort(
        &mut self,
        editor: &mut EditorMut<'_>,
        (first, last): Lines,
        reverse: bool,
        args: &str,
    ) {
        let (mut numeric, mut fold, mut unique) = (false, false, false);
        for flag in args.chars().filter(|c| !c.is_whitespace()) {
            match flag {
                'n' => numeric = true,
                'i' => fold = true,
                'u' => unique = true,
                other => {
                    self.show_message(format!("E474: Invalid argument: {other}"), true);
                    return;
                }
            }
        }
        let mut rows: Vec<String> = (first..=last)
            .map(|line| editor.text()[editor.line_range(line)].to_owned())
            .collect();
        let key = |row: &str| -> (Option<i128>, String) {
            if numeric {
                (number_in(row), String::new())
            } else if fold {
                (None, row.to_lowercase())
            } else {
                (None, row.to_owned())
            }
        };
        rows.sort_by(|a, b| {
            let order = key(a).cmp(&key(b));
            if reverse { order.reverse() } else { order }
        });
        if unique {
            rows.dedup_by(|a, b| key(a) == key(b));
        }
        let range = editor.line_start(first)..editor.line_range(last).end;
        let sorted = rows.join(editor.line_ending());
        if editor.text()[range.clone()] == sorted {
            return;
        }
        self.edit_to_line(editor, vec![Edit::replace(range, sorted)], first);
    }

    /// `:g/pattern/command` and `:v/pattern/command`.
    fn ex_global(
        &mut self,
        editor: &mut EditorMut<'_>,
        host: &mut dyn Host,
        invert: bool,
        (first, last): Lines,
        args: &str,
    ) {
        if self.in_global {
            self.show_message("E147: Cannot do :global recursive with a range", true);
            return;
        }
        let mut chars = args.chars();
        let Some(delimiter) = chars
            .next()
            .filter(|c| !c.is_alphanumeric() && !matches!(c, '\\' | '"' | '|' | ' '))
        else {
            self.show_message("E35: No previous regular expression", true);
            return;
        };
        let (pattern, command) = split_first(chars.as_str(), delimiter);
        let pattern = if pattern.is_empty() {
            match self.search.as_ref() {
                Some(search) => search.pattern.clone(),
                None => {
                    self.show_message("E35: No previous regular expression", true);
                    return;
                }
            }
        } else {
            pattern
        };
        let regex =
            match search::compile(&pattern, self.options.ignore_case, self.options.smart_case) {
                Ok(regex) => regex,
                Err(error) => {
                    self.show_message(error, true);
                    return;
                }
            };
        self.registers.last_search = Some(pattern.clone());
        let mut targets: Vec<usize> = (first..=last.min(editor.line_count() - 1))
            .filter(|&line| regex.is_match(&editor.text()[editor.line_range(line)]) != invert)
            .collect();
        if targets.is_empty() {
            let message = if invert {
                format!("E538: Pattern found in every line: {pattern}")
            } else {
                format!("E486: Pattern not found: {pattern}")
            };
            self.show_message(message, true);
            return;
        }
        let command = command.trim();
        if command.is_empty() || command == "p" || command == "print" {
            let count = targets.len();
            self.show_message(format!("{count} lines match"), false);
            return;
        }
        let opened = !self.group_open;
        if opened {
            editor.begin_group();
            self.group_open = true;
        }
        self.in_global = true;
        let mut index = 0;
        while index < targets.len() {
            let line = targets[index];
            if line >= editor.line_count() {
                break;
            }
            let before = editor.line_count() as isize;
            editor.set_cursor(editor.line_start(line));
            self.ex(editor, host, command, None);
            let delta = editor.line_count() as isize - before;
            if delta != 0 {
                for target in &mut targets[index + 1..] {
                    if *target > line {
                        *target = (*target as isize + delta).max(0) as usize;
                    }
                }
            }
            index += 1;
        }
        self.in_global = false;
        if opened {
            editor.end_group();
            self.group_open = false;
        }
    }
}

/// Split at the first unescaped `delimiter`; `\delimiter` becomes the delimiter.
fn split_first(text: &str, delimiter: char) -> (String, String) {
    let mut pattern = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(next) if next == delimiter => pattern.push(next),
                Some(next) => {
                    pattern.push('\\');
                    pattern.push(next);
                }
                None => pattern.push('\\'),
            }
        } else if c == delimiter {
            return (pattern, chars.collect());
        } else {
            pattern.push(c);
        }
    }
    (pattern, String::new())
}

/// The first decimal number in `text`, with a leading minus sign.
fn number_in(text: &str) -> Option<i128> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let digits = text[start..]
        .find(|c: char| !c.is_ascii_digit())
        .map_or(text.len(), |end| start + end);
    let value: i128 = text[start..digits].parse().ok()?;
    Some(if text[..start].ends_with('-') {
        -value
    } else {
        value
    })
}

/// A register's text cut to fit the message line.
fn shorten(text: &str) -> String {
    const LIMIT: usize = 24;
    if text.chars().count() <= LIMIT {
        text.to_owned()
    } else {
        let head: String = text.chars().take(LIMIT).collect();
        format!("{head}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_pattern_splits_at_the_first_unescaped_delimiter() {
        assert_eq!(
            split_first("a\\/b/s/x/y/", '/'),
            ("a/b".to_owned(), "s/x/y/".to_owned())
        );
        assert_eq!(split_first("abc", '/'), ("abc".to_owned(), String::new()));
    }

    #[test]
    fn numbers_are_found_with_their_sign() {
        assert_eq!(number_in("item -12 of 30"), Some(-12));
        assert_eq!(number_in("a7"), Some(7));
        assert_eq!(number_in("none"), None);
    }
}
