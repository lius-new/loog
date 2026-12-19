//! Stylesheets: selectors, properties, values and at-rules, for CSS, SCSS and Less.
//!
//! A `{` opens a block of declarations, except after an at-rule that holds
//! rules (`@media`), so the scan keeps one bit per open block.
use super::code::Emit;
use super::rules::{Inner, Rules, State};
use crate::domain::language::Family;
use crate::features::highlighting::HighlightId as H;
use std::ops::Range;

pub(super) fn run(src: &str, base: usize, rules: &Rules, st: &mut State, emit: &mut Emit) {
    if base == 0 {
        scan(src, rules, st, emit);
    } else {
        let mut shifted = |r: Range<usize>, c: H| emit(r.start + base..r.end + base, c);
        scan(src, rules, st, &mut shifted);
    }
}

/// Block-holding at-rules: their `{` opens rules, not declarations.
const RULE_BLOCKS: &[&str] = &[
    "media",
    "supports",
    "layer",
    "container",
    "keyframes",
    "-webkit-keyframes",
    "document",
    "scope",
    "starting-style",
];

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Selector,
    Property,
    Value,
    AtRule,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dialect {
    Css,
    Scss,
    Less,
}

impl Dialect {
    fn accepts_at_variable(self, word: &str) -> bool {
        self == Self::Less
            && !RULE_BLOCKS.contains(&word)
            && !matches!(
                word,
                "charset"
                    | "import"
                    | "font-face"
                    | "font-feature-values"
                    | "page"
                    | "property"
                    | "namespace"
                    | "plugin"
                    | "counter-style"
                    | "starting-style"
            )
    }

    fn variable_declaration(self, text: &str) -> bool {
        let sigil = match self {
            Self::Css => return false,
            Self::Scss => '$',
            Self::Less => '@',
        };
        text.strip_prefix(sigil).is_some_and(|tail| {
            let len = tail.find(|c: char| !is_name(c)).unwrap_or(tail.len());
            len > 0 && tail[len..].trim_start().starts_with(':')
        })
    }
}

fn in_declarations(st: &State) -> bool {
    st.depth > 0 && st.kinds & (1 << (st.depth - 1).min(7)) != 0
}

fn scan(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    let mut at = 0;
    if st.inner
        == (Inner::Comment {
            depth: 1,
            doc: false,
        })
    {
        match src.find("*/") {
            Some(end) => {
                emit(0..end + 2, H::COMMENT);
                st.inner = Inner::Normal;
                at = end + 2;
            }
            None => {
                emit(0..src.len(), H::COMMENT);
                return;
            }
        }
    }
    let dialect = if rules.family == Family::Less {
        Dialect::Less
    } else if rules.line_comment.is_some() {
        Dialect::Scss
    } else {
        Dialect::Css
    };
    // 0 selector, 1 declaration, 2 at-rule prelude: kept in `params`.
    let mut mode = match st.params {
        1 => Mode::Value,
        2 => Mode::AtRule,
        _ => Mode::Selector,
    };
    let mut rule_block = false;
    let mut paren = 0u32;
    let mut statement_start = true;
    while at < src.len() {
        let rest = &src[at..];
        let c = rest.chars().next().unwrap_or(' ');
        if c.is_whitespace() {
            at += c.len_utf8();
            continue;
        }
        if statement_start {
            statement_start = false;
            if dialect.variable_declaration(rest) {
                mode = Mode::Property;
            } else if in_declarations(st) && mode != Mode::AtRule {
                mode = declaration_or_selector(rest, dialect);
            } else if mode != Mode::AtRule {
                mode = Mode::Selector;
            }
        }
        if let Some(body) = rest.strip_prefix("/*") {
            match body.find("*/") {
                Some(end) => {
                    emit(at..at + end + 4, H::COMMENT);
                    at += end + 4;
                }
                None => {
                    emit(at..src.len(), H::COMMENT);
                    st.inner = Inner::Comment {
                        depth: 1,
                        doc: false,
                    };
                    st.params = mode_code(mode);
                    return;
                }
            }
            continue;
        }
        if dialect != Dialect::Css && rest.starts_with("//") {
            emit(at..src.len(), H::COMMENT);
            return;
        }
        if let Some(end) = interpolation_body(rest, dialect) {
            interpolation(rest, end, at, dialect, emit);
            at += end + 1;
            continue;
        }
        match c {
            '"' | '\'' => {
                at += quoted(rest, at, c, dialect, emit);
                continue;
            }
            '{' => {
                emit(at..at + 1, H::PUNCTUATION);
                let parent_declarations = in_declarations(st);
                let declarations = !(rule_block && !parent_declarations);
                st.depth = st.depth.saturating_add(1).min(8);
                let bit = 1u8 << (st.depth - 1).min(7);
                if declarations {
                    st.kinds |= bit;
                } else {
                    st.kinds &= !bit;
                }
                rule_block = false;
                mode = Mode::Selector;
                statement_start = true;
                paren = 0;
                at += 1;
                continue;
            }
            '}' => {
                emit(at..at + 1, H::PUNCTUATION);
                if st.depth > 0 {
                    let bit = 1u8 << (st.depth - 1).min(7);
                    st.kinds &= !bit;
                    st.depth -= 1;
                }
                mode = Mode::Selector;
                statement_start = true;
                at += 1;
                continue;
            }
            ';' => {
                emit(at..at + 1, H::PUNCTUATION);
                mode = Mode::Selector;
                statement_start = true;
                rule_block = false;
                at += 1;
                continue;
            }
            _ => {}
        }
        at = match mode {
            Mode::Selector => selector(src, at, dialect, emit),
            Mode::Property => property(src, at, &mut mode, dialect, emit),
            Mode::Value | Mode::AtRule => {
                if mode == Mode::AtRule && paren == 0 && c == ':' {
                    selector(src, at, dialect, emit)
                } else {
                    value(src, at, &mut paren, dialect, mode == Mode::AtRule, emit)
                }
            }
        };
        // An at-rule opens its own mode.
        if mode == Mode::Selector && src[..at].trim_end().ends_with(|ch: char| is_name(ch)) {
            let word = at_rule_word(&src[..at]);
            if let Some(word) = word.filter(|word| !dialect.accepts_at_variable(word)) {
                rule_block = RULE_BLOCKS.contains(&word);
                mode = Mode::AtRule;
            }
        }
    }
    st.params = mode_code(mode);
}

fn mode_code(mode: Mode) -> u8 {
    match mode {
        Mode::Value => 1,
        Mode::AtRule => 2,
        _ => 0,
    }
}

/// The name of the at-rule the statement so far began with, if it did.
fn at_rule_word(statement: &str) -> Option<&str> {
    let start = statement.rfind(['{', '}', ';']).map_or(0, |i| i + 1);
    let part = statement[start..].trim_start();
    let word = part.strip_prefix('@')?;
    let len = word.find(|c: char| !is_name(c)).unwrap_or(word.len());
    (len == word.len()).then_some(&word[..len])
}

/// In a block of declarations, does this statement start a declaration or a nested rule?
fn declaration_or_selector(rest: &str, dialect: Dialect) -> Mode {
    if rest.starts_with('@') && !dialect.variable_declaration(rest) {
        return Mode::AtRule;
    }
    let name_end = rest.find(|c: char| !is_name(c)).unwrap_or(rest.len());
    // A nested property block starts with a name and a colon directly before
    // the brace; a pseudo selector such as `a:hover {` has a name after it.
    if dialect == Dialect::Scss
        && name_end > 0
        && rest[name_end..]
            .trim_start()
            .strip_prefix(':')
            .is_some_and(|tail| tail.trim_start().starts_with('{'))
    {
        return Mode::Property;
    }
    let mut at = 0;
    while at < rest.len() {
        let tail = &rest[at..];
        if let Some(end) = interpolation_body(tail, dialect) {
            at += end + 1;
            continue;
        }
        let c = tail.chars().next().expect("inside the statement");
        match c {
            '{' => return Mode::Selector,
            ';' | '}' => break,
            '"' | '\'' => at += string_end(tail, c).unwrap_or(tail.len()),
            _ => at += c.len_utf8(),
        }
    }
    Mode::Property
}

fn string_end(rest: &str, quote: char) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    while let Some((at, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if ch == quote {
            return Some(at + ch.len_utf8());
        }
    }
    None
}

/// Index of the closing brace of a Sass or Less interpolation.
fn interpolation_body(rest: &str, dialect: Dialect) -> Option<usize> {
    let opener = match dialect {
        Dialect::Css => return None,
        Dialect::Scss => "#{",
        Dialect::Less => "@{",
    };
    if !rest.starts_with(opener) {
        return None;
    }
    let mut at = 2;
    let mut depth = 1;
    while let Some(c) = rest[at..].chars().next() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            '"' | '\'' => {
                at += string_end(&rest[at..], c)?;
                continue;
            }
            _ => {}
        }
        at += c.len_utf8();
    }
    None
}

fn interpolation(rest: &str, end: usize, base: usize, dialect: Dialect, emit: &mut Emit) {
    emit(base..base + 2, H::OPERATOR);
    let body = &rest[2..end];
    if dialect == Dialect::Less {
        let name = body.trim();
        if !name.is_empty() && name.chars().all(is_name) {
            let start = 2 + body.len() - body.trim_start().len();
            emit(base + start..base + start + name.len(), H::VARIABLE);
        }
    } else {
        let mut paren = 0;
        let mut at = 0;
        let mut shifted = |range: Range<usize>, class| {
            emit(base + 2 + range.start..base + 2 + range.end, class);
        };
        while let Some(c) = body[at..].chars().next() {
            if matches!(c, '"' | '\'') {
                let end = at + string_end(&body[at..], c).unwrap_or(body.len() - at);
                shifted(at..end, H::STRING);
                at = end;
            } else {
                at = value(body, at, &mut paren, dialect, false, &mut shifted);
            }
        }
    }
    emit(base + end..base + end + 1, H::OPERATOR);
}

fn quoted(rest: &str, base: usize, quote: char, dialect: Dialect, emit: &mut Emit) -> usize {
    let mut start = 0;
    let mut at = 1;
    while let Some(c) = rest[at..].chars().next() {
        if c == '\\' {
            at += 1;
            at += rest[at..].chars().next().map_or(0, char::len_utf8);
        } else if c == quote {
            at += 1;
            break;
        } else if let Some(end) = interpolation_body(&rest[at..], dialect) {
            emit(base + start..base + at, H::STRING);
            interpolation(&rest[at..], end, base + at, dialect, emit);
            at += end + 1;
            start = at;
        } else {
            at += c.len_utf8();
        }
    }
    emit(base + start..base + at, H::STRING);
    at
}

fn selector(src: &str, at: usize, dialect: Dialect, emit: &mut Emit) -> usize {
    let rest = &src[at..];
    let c = rest.chars().next().unwrap_or(' ');
    let name_len = |from: usize| {
        rest[from..]
            .find(|ch: char| !is_name(ch))
            .unwrap_or(rest.len() - from)
    };
    match c {
        '.' | '%' => {
            let len = name_len(1);
            if len == 0 {
                emit(at..at + 1, H::PUNCTUATION);
                return at + 1;
            }
            let next = rest[1 + len..].trim_start();
            let class = if c == '.' && dialect == Dialect::Less && next.starts_with(['(', ';']) {
                H::FUNCTION
            } else {
                H::TYPE
            };
            emit(at..at + 1 + len, class);
            at + 1 + len
        }
        '#' if rest[1..].starts_with('{') => {
            emit(at..at + 2, H::OPERATOR);
            at + 2
        }
        '#' => {
            let len = name_len(1);
            emit(at..at + 1 + len, H::CONSTANT);
            at + 1 + len
        }
        ':' => {
            let colons = if rest.starts_with("::") { 2 } else { 1 };
            let len = name_len(colons);
            emit(at..at + colons + len, H::ATTRIBUTE);
            at + colons + len
        }
        '@' => {
            let len = name_len(1);
            let class = if dialect.accepts_at_variable(&rest[1..1 + len]) {
                H::VARIABLE
            } else {
                H::KEYWORD
            };
            emit(at..at + 1 + len, class);
            at + 1 + len
        }
        '$' if dialect == Dialect::Scss => {
            let len = name_len(1);
            emit(at..at + 1 + len, H::VARIABLE_PARAMETER);
            at + 1 + len
        }
        '[' => {
            let found = rest.find(']');
            let close = found.unwrap_or(rest.len());
            emit(at..at + 1, H::PUNCTUATION);
            let inner = &rest[1..close];
            let split = inner.find(|ch: char| !is_name(ch)).unwrap_or(inner.len());
            emit(at + 1..at + 1 + split, H::ATTRIBUTE);
            let tail = &inner[split..];
            let op = tail.find(['"', '\'']).unwrap_or(tail.len());
            if op > 0 {
                emit(at + 1 + split..at + 1 + split + op, H::OPERATOR);
            }
            if op < tail.len() {
                emit(at + 1 + split + op..at + 1 + inner.len(), H::STRING);
            }
            if found.is_some() {
                emit(at + close..at + close + 1, H::PUNCTUATION);
            }
            at + close + usize::from(found.is_some())
        }
        '*' | '>' | '+' | '~' | '&' | '!' | '=' | '|' | '^' | '-'
            if !rest[1..].starts_with(is_name) || c != '-' =>
        {
            let len = rest
                .find(|ch: char| !matches!(ch, '*' | '>' | '+' | '~' | '&' | '=' | '|' | '^' | '!'))
                .unwrap_or(rest.len())
                .max(1);
            emit(at..at + len, H::OPERATOR);
            at + len
        }
        '(' | ')' | ',' | '/' => {
            emit(at..at + 1, H::PUNCTUATION);
            at + 1
        }
        _ if c.is_alphabetic() || c == '-' || c == '_' => {
            let len = name_len(0).max(c.len_utf8());
            let word = &rest[..len];
            let next = &rest[len..];
            let class = if next.starts_with('(') {
                H::FUNCTION
            } else if word.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
                H::NUMBER
            } else {
                H::TAG
            };
            emit(at..at + len, class);
            at + len
        }
        _ if c.is_ascii_digit() => {
            let len = rest
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '%'))
                .unwrap_or(rest.len());
            emit(at..at + len, H::NUMBER);
            at + len
        }
        _ => at + c.len_utf8(),
    }
}

/// The property name before the `:` of a declaration.
fn property(src: &str, at: usize, mode: &mut Mode, dialect: Dialect, emit: &mut Emit) -> usize {
    let rest = &src[at..];
    let c = rest.chars().next().unwrap_or(' ');
    if c == '$' || c == '@' || c == '-' || c.is_alphabetic() || c == '_' {
        let len = rest[c.len_utf8()..]
            .find(|ch: char| !is_name(ch))
            .map_or(rest.len(), |l| l + c.len_utf8());
        let class = if c == '$' || rest.starts_with("--") {
            H::VARIABLE_PARAMETER
        } else if c == '@' && dialect == Dialect::Less {
            H::VARIABLE
        } else if c == '@' {
            H::KEYWORD
        } else {
            H::PROPERTY
        };
        emit(at..at + len, class);
        if c == '@' && class == H::KEYWORD {
            *mode = Mode::AtRule;
        }
        return at + len;
    }
    if c == ':' {
        emit(at..at + 1, H::PUNCTUATION);
        *mode = Mode::Value;
        return at + 1;
    }
    *mode = Mode::Value;
    at
}

fn value(
    src: &str,
    at: usize,
    paren: &mut u32,
    dialect: Dialect,
    at_rule: bool,
    emit: &mut Emit,
) -> usize {
    let rest = &src[at..];
    let c = rest.chars().next().unwrap_or(' ');
    if c.is_ascii_digit()
        || (matches!(c, '.' | '-' | '+') && rest[1..].starts_with(|ch: char| ch.is_ascii_digit()))
    {
        let len = rest[1..]
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '%' || ch == '_'))
            .map_or(rest.len(), |l| l + 1);
        emit(at..at + len, H::NUMBER);
        return at + len;
    }
    if let Some(name) = rest.strip_prefix("--") {
        let len = name.find(|c: char| !is_name(c)).unwrap_or(name.len());
        if len > 0 {
            emit(at..at + len + 2, H::VARIABLE_PARAMETER);
            return at + len + 2;
        }
    }
    if dialect == Dialect::Less
        && c == '['
        && let Some(close) = rest.find(']')
    {
        let prefix = src[..at].trim_end();
        let name = prefix.rfind(|c: char| !is_name(c));
        let body = &rest[1..close];
        let key = body.trim();
        if name.is_some_and(|at| prefix[at..].starts_with('@') && at + 1 < prefix.len())
            && key.starts_with(|c: char| c.is_alphabetic() || matches!(c, '-' | '_'))
            && key.chars().all(is_name)
        {
            let key_start = at + 1 + body.len() - body.trim_start().len();
            emit(at..at + 1, H::PUNCTUATION);
            emit(key_start..key_start + key.len(), H::PROPERTY);
            emit(at + close..at + close + 1, H::PUNCTUATION);
            return at + close + 1;
        }
    }
    match c {
        '#' if rest[1..].starts_with('{') => {
            emit(at..at + 2, H::OPERATOR);
            at + 2
        }
        '#' => {
            let len = rest[1..]
                .find(|ch: char| !ch.is_ascii_alphanumeric())
                .map_or(rest.len(), |l| l + 1);
            emit(at..at + len, H::NUMBER);
            at + len
        }
        '!' => {
            let len = rest[1..]
                .find(|ch: char| !ch.is_alphabetic())
                .map_or(rest.len(), |l| l + 1);
            emit(at..at + len, H::KEYWORD);
            at + len
        }
        '$' | '@' if dialect != Dialect::Css || c == '@' => {
            let len = rest[1..]
                .find(|ch: char| !is_name(ch))
                .map_or(rest.len(), |l| l + 1);
            emit(
                at..at + len,
                if c == '$' {
                    H::VARIABLE_PARAMETER
                } else if dialect.accepts_at_variable(&rest[1..len]) {
                    H::VARIABLE
                } else {
                    H::KEYWORD
                },
            );
            at + len
        }
        '(' => {
            *paren += 1;
            emit(at..at + 1, H::PUNCTUATION);
            at + 1
        }
        ')' => {
            *paren = paren.saturating_sub(1);
            emit(at..at + 1, H::PUNCTUATION);
            at + 1
        }
        ',' | ':' | '/' => {
            emit(at..at + 1, H::PUNCTUATION);
            at + 1
        }
        '+' | '-' | '*' | '%' | '=' | '<' | '>' => {
            emit(at..at + 1, H::OPERATOR);
            at + 1
        }
        _ if c.is_alphabetic() || c == '-' || c == '_' => {
            let len = rest
                .find(|ch: char| !is_name(ch))
                .unwrap_or(rest.len())
                .max(c.len_utf8());
            let word = &rest[..len];
            let next = &rest[len..];
            if word == "url"
                && next.starts_with('(')
                && !next[1..].trim_start().starts_with(['"', '\''])
            {
                emit(at..at + len, H::FUNCTION_BUILTIN);
                let close = next.find(')').unwrap_or(next.len());
                emit(at + len..at + len + 1, H::PUNCTUATION);
                if close > 1 {
                    emit(at + len + 1..at + len + close, H::STRING);
                }
                if close < next.len() {
                    emit(at + len + close..at + len + close + 1, H::PUNCTUATION);
                }
                return at + len + (close + 1).min(next.len());
            }
            if next.starts_with('(') {
                emit(at..at + len, H::FUNCTION);
            } else if *paren > 0
                && (next.trim_start().starts_with(':')
                    || at_rule && next.trim_start().starts_with(['<', '>', '=']))
            {
                emit(at..at + len, H::PROPERTY);
            } else if matches!(
                word,
                "and" | "or" | "not" | "only" | "from" | "to" | "through"
            ) {
                emit(at..at + len, H::KEYWORD);
            } else if matches!(word, "true" | "false" | "null") {
                emit(at..at + len, H::CONSTANT_BUILTIN);
            }
            at + len
        }
        _ => at + c.len_utf8(),
    }
}
