//! Stylesheets: selectors, properties, values and at-rules, for CSS and SCSS.
//!
//! A `{` opens a block of declarations, except after an at-rule that holds
//! rules (`@media`), so the scan keeps one bit per open block.
use super::code::Emit;
use super::rules::{Inner, Rules, State};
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
    "media", "supports", "layer", "container", "keyframes", "-webkit-keyframes", "document",
    "scope", "starting-style",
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

fn in_declarations(st: &State) -> bool {
    st.depth > 0 && st.kinds & (1 << (st.depth - 1).min(7)) != 0
}

fn scan(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    let mut at = 0;
    if st.inner == (Inner::Comment { depth: 1, doc: false }) {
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
    let scss = rules.line_comment.is_some();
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
            if in_declarations(st) && mode != Mode::AtRule {
                mode = declaration_or_selector(rest);
            } else if mode != Mode::AtRule {
                mode = Mode::Selector;
            }
        }
        if rest.starts_with("/*") {
            match rest[2..].find("*/") {
                Some(end) => {
                    emit(at..at + end + 4, H::COMMENT);
                    at += end + 4;
                }
                None => {
                    emit(at..src.len(), H::COMMENT);
                    st.inner = Inner::Comment { depth: 1, doc: false };
                    st.params = mode_code(mode);
                    return;
                }
            }
            continue;
        }
        if scss && rest.starts_with("//") {
            emit(at..src.len(), H::COMMENT);
            return;
        }
        match c {
            '"' | '\'' => {
                let end = string_end(rest, c).unwrap_or(rest.len());
                emit(at..at + end, H::STRING);
                at += end;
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
            Mode::Selector => selector(src, at, scss, emit),
            Mode::Property => property(src, at, &mut mode, emit),
            Mode::Value | Mode::AtRule => {
                if c == '@' && mode == Mode::AtRule {
                    selector(src, at, scss, emit)
                } else {
                    value(src, at, &mut paren, scss, emit)
                }
            }
        };
        // An at-rule opens its own mode.
        if mode == Mode::Selector && src[..at].trim_end().ends_with(|ch: char| is_name(ch)) {
            let word = at_rule_word(&src[..at]);
            if let Some(word) = word {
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
fn declaration_or_selector(rest: &str) -> Mode {
    // A `{` that opens `#{...}` is interpolation, not a block.
    let stop = rest
        .char_indices()
        .find(|(i, c)| match c {
            '{' => !rest[..*i].ends_with('#'),
            ';' | '}' => true,
            _ => false,
        })
        .map(|(i, _)| i);
    match stop {
        Some(i) if rest[i..].starts_with('{') => {
            // `font: { family: x }` is nested properties; `a:hover {` a selector.
            Mode::Selector
        }
        _ => {
            if rest.starts_with('@') {
                Mode::AtRule
            } else {
                Mode::Property
            }
        }
    }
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

fn selector(src: &str, at: usize, scss: bool, emit: &mut Emit) -> usize {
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
            emit(at..at + 1 + len, H::TYPE);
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
            emit(at..at + 1 + len, H::KEYWORD);
            at + 1 + len
        }
        '$' if scss => {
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
        '*' | '>' | '+' | '~' | '&' | '!' | '=' | '|' | '^' | '-' if !rest[1..].starts_with(is_name) || c != '-' => {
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
fn property(src: &str, at: usize, mode: &mut Mode, emit: &mut Emit) -> usize {
    let rest = &src[at..];
    let c = rest.chars().next().unwrap_or(' ');
    if c == '$' || c == '@' || c == '-' || c.is_alphabetic() || c == '_' {
        let len = rest[c.len_utf8()..]
            .find(|ch: char| !is_name(ch))
            .map_or(rest.len(), |l| l + c.len_utf8());
        let class = if c == '$' || rest.starts_with("--") {
            H::VARIABLE_PARAMETER
        } else if c == '@' {
            H::KEYWORD
        } else {
            H::PROPERTY
        };
        emit(at..at + len, class);
        if c == '@' {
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

fn value(src: &str, at: usize, paren: &mut u32, scss: bool, emit: &mut Emit) -> usize {
    let rest = &src[at..];
    let c = rest.chars().next().unwrap_or(' ');
    if c.is_ascii_digit() || (matches!(c, '.' | '-' | '+') && rest[1..].starts_with(|ch: char| ch.is_ascii_digit())) {
        let len = rest[1..]
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '%' || ch == '_'))
            .map_or(rest.len(), |l| l + 1);
        emit(at..at + len, H::NUMBER);
        return at + len;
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
        '$' | '@' if scss || c == '@' => {
            let len = rest[1..]
                .find(|ch: char| !is_name(ch))
                .map_or(rest.len(), |l| l + 1);
            emit(
                at..at + len,
                if c == '@' { H::KEYWORD } else { H::VARIABLE_PARAMETER },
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
            if word == "url" && next.starts_with('(') && !next[1..].trim_start().starts_with(['"', '\'']) {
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
            } else if word.starts_with("--") {
                emit(at..at + len, H::VARIABLE_PARAMETER);
            } else if *paren > 0 && next.trim_start().starts_with(':') {
                emit(at..at + len, H::PROPERTY);
            } else if matches!(word, "and" | "or" | "not" | "only" | "from" | "to" | "through") {
                emit(at..at + len, H::KEYWORD);
            } else if matches!(word, "true" | "false" | "null") {
                emit(at..at + len, H::CONSTANT_BUILTIN);
            }
            at + len
        }
        _ => at + c.len_utf8(),
    }
}
