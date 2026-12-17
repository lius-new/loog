//! The scan for languages written as statements and expressions, and for
//! configuration files, which read the same way.
//!
//! It decides from shape, line by line: a name followed by `(` is a function, a
//! capitalised name a type, a name after a word that declares one is that
//! declaration. It is wrong now and then where a grammar would not be; the lists
//! in the description keep that rare.
use super::rules::{Inner, Rules, State, TYPE_INTRODUCERS};
use crate::domain::language::{AtName, SigilName};
use crate::features::highlighting::HighlightId as H;
use std::ops::Range;

pub(super) type Emit<'a> = dyn FnMut(Range<usize>, H) + 'a;

/// Scans `src`, which starts at `base` in the line the spans refer to.
pub(super) fn run(src: &str, base: usize, rules: &Rules, st: &mut State, emit: &mut Emit) {
    if base == 0 {
        scan(src, rules, st, emit);
    } else {
        let mut shifted = |r: Range<usize>, c: H| emit(r.start + base..r.end + base, c);
        scan(src, rules, st, &mut shifted);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Prev {
    None,
    Dot,
    Scope,
    Declare,
    TypeName,
    Module,
}

struct Cx {
    /// Only blanks so far.
    first: bool,
    prev: Prev,
    /// The last token can end an expression, so `/` divides.
    operand: bool,
    /// A statement starts here.
    stmt: bool,
    /// A name, `{` or `,` just came, so `key:` may follow.
    after_sep: bool,
    /// The next `(` opens the parameters of the declaration just named.
    params_next: bool,
    /// A parenthesis that came right after a declaring word is open.
    receiver: bool,
    /// The word being read stands where a type does (see `type_position`).
    type_pos: bool,
    /// End of a recognized Java type argument list on this line.
    java_type_args_end: usize,
}

/// Whether the capitalised word at `at` stands where a type does, in a language
/// where a capital does not say so: after a name (`s Server`), after `*` or
/// `&` that touch it, after `]` (`[]Item`), after a `.`, or before a `{` that
/// touches it (`Item{}`).
fn type_position(src: &str, at: usize, end: usize, operand: bool) -> bool {
    let before = &src[..at];
    let trimmed = before.trim_end();
    let spaced = trimmed.len() != before.len();
    let Some(last) = trimmed.chars().next_back() else {
        return false;
    };
    let touching_brace = src[end..].starts_with('{');
    if spaced {
        return touching_brace || operand && is_word(last);
    }
    match last {
        '.' | ']' => true,
        '*' | '&' => {
            let ahead = trimmed[..trimmed.len() - 1].chars().next_back();
            ahead.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | ',' | '[' | ']'))
                && (last == '*' || touching_brace)
        }
        _ => touching_brace,
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn scan(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    let mut at = 0;
    let mut cx = Cx {
        first: true,
        prev: Prev::None,
        operand: false,
        stmt: true,
        after_sep: true,
        params_next: false,
        receiver: false,
        type_pos: false,
        java_type_args_end: 0,
    };
    if rules.pod && matches!(st.inner, Inner::Normal | Inner::Pod) {
        let heading = src.starts_with('=') && src[1..].starts_with(|c: char| c.is_ascii_alphabetic());
        if st.inner == Inner::Pod || heading {
            st.inner = if src.starts_with("=cut") { Inner::Normal } else { Inner::Pod };
            if !src.is_empty() {
                emit(0..src.len(), H::COMMENT);
            }
            return;
        }
    }
    if st.inner != Inner::Normal {
        at = resume(src, rules, st, emit);
        cx.first = false;
        cx.operand = true;
        cx.stmt = false;
        cx.after_sep = false;
    }
    while at < src.len() {
        at = step(src, at, rules, st, &mut cx, emit);
    }
}

/// Continues a construct from an earlier line; the index after it, or the end.
fn resume(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) -> usize {
    match st.inner {
        Inner::Normal | Inner::Pod => 0,
        Inner::Comment { depth, doc } => block_comment(src, 0, 0, depth, doc, rules, st, emit),
        Inner::Str {
            quote,
            triple,
            interpolate,
        } => match string_body(src, 0, quote, triple, interpolate, rules, emit) {
            Some(end) => {
                st.inner = Inner::Normal;
                end
            }
            None => src.len(),
        },
        Inner::Long(index) => {
            let close = rules.long.get(index as usize).map_or("", |(_, c)| c.as_str());
            match src.find(close).filter(|_| !close.is_empty()) {
                Some(at) => {
                    st.inner = Inner::Normal;
                    emit(0..at + close.len(), H::STRING);
                    at + close.len()
                }
                None => {
                    emit(0..src.len(), H::STRING);
                    src.len()
                }
            }
        }
        Inner::Heredoc {
            hash,
            len,
            indented,
            expands,
        } => {
            let lead = src.len() - src.trim_start_matches([' ', '\t']).len();
            let start = if indented { lead } else { 0 };
            let word = src[start..]
                .find(|c: char| !is_word(c))
                .unwrap_or(src.len() - start);
            if word == len as usize && word_hash(&src[start..start + word]) == hash {
                st.inner = Inner::Normal;
                emit(start..start + word, H::CONSTANT);
                return start + word;
            }
            if expands {
                // A string with no quote to end it: the line is all body.
                let _ = string_body(src, 0, '\0', false, true, rules, emit);
            } else if !src.is_empty() {
                emit(0..src.len(), H::STRING);
            }
            src.len()
        }
        Inner::Scalar(indent) => {
            let lead = src.len() - src.trim_start_matches([' ', '\t']).len();
            if src.trim().is_empty() || lead > indent as usize {
                if lead < src.len() {
                    emit(lead..src.len(), H::STRING);
                }
                src.len()
            } else {
                st.inner = Inner::Normal;
                0
            }
        }
    }
}

fn word_hash(word: &str) -> u32 {
    word.bytes()
        .fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// `<<WORD`, `<<-WORD`, `<<~WORD`, `<<'WORD'`, `<<"WORD"` and `<<<WORD` at the
/// start of `rest`: how many bytes the opening takes, where the word is in it,
/// and what the state becomes. A bare lower-case word is not taken (`a <<b`).
fn heredoc_open(rest: &str, rules: &Rules) -> Option<(usize, Range<usize>, Inner)> {
    let mut at = rest.strip_prefix("<<")?.len();
    at = rest.len() - at;
    if rest[at..].starts_with('<') {
        at += 1;
    }
    let mut indented = rest[..at].ends_with("<<<");
    if rest[at..].starts_with(['-', '~']) {
        indented = true;
        at += 1;
    }
    let quote = rest[at..].chars().next().filter(|q| matches!(q, '\'' | '"'));
    let sure = quote.is_some() || indented;
    if quote.is_some() {
        at += 1;
    }
    let word = &rest[at..];
    let len = word.find(|c: char| !is_word(c)).unwrap_or(word.len());
    if len == 0 || len > 40 || word.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if !sure && !word.starts_with(|c: char| c.is_ascii_uppercase() || c == '_') {
        return None;
    }
    let mut end = at + len;
    if let Some(q) = quote {
        if !rest[end..].starts_with(q) {
            return None;
        }
        end += 1;
    }
    let expands = quote != Some('\'') && !rules.interpolation.is_empty();
    Some((
        end,
        at..at + len,
        Inner::Heredoc {
            hash: word_hash(&rest[at..at + len]),
            len: len as u8,
            indented,
            expands,
        },
    ))
}

/// A Ruby-style `%w[..]`, `%r{..}i` or `%(..)` that ends on this line: its length.
fn percent_literal(rest: &str) -> Option<(usize, bool)> {
    let kind = rest[1..].chars().next()?;
    let (open_at, regex) = if "wWiIqQrsx".contains(kind) {
        (2, kind == 'r')
    } else {
        (1, false)
    };
    let open = rest[open_at..].chars().next()?;
    if !"([{<|!/^".contains(open) {
        return None;
    }
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        other => other,
    };
    let mut depth = 1;
    let mut chars = rest[open_at + 1..].char_indices();
    while let Some((i, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if ch == close && close != open {
            depth -= 1;
            if depth == 0 {
                return Some((open_at + 1 + i + 1, regex));
            }
        } else if ch == open && close != open {
            depth += 1;
        } else if ch == close {
            return Some((open_at + 1 + i + 1, regex));
        }
    }
    None
}

/// A block comment whose delimiter's search starts at `from`; it is drawn from `start`.
#[allow(clippy::too_many_arguments)]
fn block_comment(
    src: &str,
    start: usize,
    from: usize,
    depth: u8,
    doc: bool,
    rules: &Rules,
    st: &mut State,
    emit: &mut Emit,
) -> usize {
    let class = if doc { H::COMMENT_DOCUMENTATION } else { H::COMMENT };
    let Some((open, close)) = &rules.block_comment else {
        st.inner = Inner::Normal;
        return start;
    };
    let mut depth = depth.max(1);
    let mut pos = from;
    loop {
        let rest = &src[pos..];
        let closing = rest.find(close.as_str());
        let opening = if rules.nested { rest.find(open.as_str()) } else { None };
        match (opening, closing) {
            (Some(o), c) if c.is_none_or(|c| o < c) => {
                depth = depth.saturating_add(1);
                pos += o + open.len();
            }
            (_, Some(c)) => {
                pos += c + close.len();
                depth -= 1;
                if depth == 0 {
                    st.inner = Inner::Normal;
                    comment_runs(src, start..pos, class, emit);
                    return pos;
                }
            }
            _ => {
                st.inner = Inner::Comment { depth, doc };
                comment_runs(src, start..src.len(), class, emit);
                return src.len();
            }
        }
    }
}

/// A comment, with the `@tag` words of documentation drawn apart.
fn comment_runs(src: &str, range: Range<usize>, class: H, emit: &mut Emit) {
    if range.is_empty() {
        return;
    }
    if class != H::COMMENT_DOCUMENTATION {
        emit(range, class);
        return;
    }
    let text = &src[range.clone()];
    let mut from = 0;
    let mut chars = text.char_indices().peekable();
    let mut previous = ' ';
    while let Some((i, c)) = chars.next() {
        if (c == '@' || c == '\\') && !is_word(previous) && previous != '\\' {
            let word = text[i + 1..]
                .find(|ch: char| !ch.is_ascii_alphabetic())
                .unwrap_or(text.len() - i - 1);
            if word > 0 {
                emit(range.start + from..range.start + i, class);
                emit(range.start + i..range.start + i + 1 + word, H::ATTRIBUTE);
                from = i + 1 + word;
                while chars.peek().is_some_and(|(j, _)| *j < from) {
                    chars.next();
                }
            }
        }
        previous = c;
    }
    emit(range.start + from..range.end, class);
}

/// The class a sigil's names are drawn as.
fn sigil_class(name: SigilName) -> H {
    match name {
        SigilName::Variable => H::VARIABLE,
        SigilName::Builtin => H::VARIABLE_BUILTIN,
        SigilName::Parameter => H::VARIABLE_PARAMETER,
        SigilName::Property => H::PROPERTY,
        SigilName::Constant => H::CONSTANT,
    }
}

fn number_end(rest: &str) -> usize {
    let b = rest.as_bytes();
    let prefixed = b.len() > 1
        && b[0] == b'0'
        && matches!(b[1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O');
    let mut i = 0;
    while i < b.len() {
        let ch = b[i];
        let more = ch.is_ascii_alphanumeric()
            || ch == b'_'
            || (ch == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
            || ((ch == b'+' || ch == b'-')
                && !prefixed
                && i > 0
                && matches!(b[i - 1], b'e' | b'E')
                && b.get(i + 1).is_some_and(u8::is_ascii_digit));
        if !more {
            break;
        }
        i += 1;
    }
    i
}

/// The end of `rest`'s string (after the closing `quote`), if it ends on this line.
fn string_extent(rest: &str, quote: char, rules: &Rules) -> Option<usize> {
    let escapes = !(quote == '\'' && rules.raw_single);
    let mut chars = rest.char_indices().skip(1);
    while let Some((at, ch)) = chars.next() {
        if ch == '\\' && escapes {
            chars.next();
        } else if ch == quote {
            return Some(at + ch.len_utf8());
        }
    }
    None
}

/// Draws the inside of a string from `from`; the index after the closing
/// delimiter, or `None` when the string goes on past the line.
fn string_body(
    src: &str,
    from: usize,
    quote: char,
    triple: bool,
    interpolate: bool,
    rules: &Rules,
    emit: &mut Emit,
) -> Option<usize> {
    let delimiter = if triple { 3 } else { 1 };
    let mut seg = from;
    let mut i = from;
    while i < src.len() {
        let rest = &src[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if c == '\\' && !(quote == '\'' && rules.raw_single) {
            let len = escape_len(rest);
            emit(seg..i, H::STRING);
            emit(i..i + len, H::STRING_ESCAPE);
            i += len;
            seg = i;
            continue;
        }
        if c == quote && (!triple || rest.starts_with(&quote.to_string().repeat(3))) {
            let end = i + delimiter * quote.len_utf8();
            emit(seg..end, H::STRING);
            return Some(end);
        }
        if interpolate && let Some(end) = interpolation(src, i, seg, rules, emit) {
            i = end;
            seg = end;
            continue;
        }
        i += c.len_utf8();
    }
    emit(seg..src.len(), H::STRING);
    None
}

fn escape_len(rest: &str) -> usize {
    let b = rest.as_bytes();
    let hex = |n: usize, from: usize| {
        from + b[from..]
            .iter()
            .take(n)
            .take_while(|c| c.is_ascii_hexdigit())
            .count()
    };
    match b.get(1) {
        None => 1,
        Some(b'x') => hex(2, 2),
        Some(b'u') if b.get(2) == Some(&b'{') => rest.find('}').map_or(2, |e| e + 1),
        Some(b'u') => hex(4, 2),
        Some(b'U') => hex(8, 2),
        Some(b'0'..=b'7') => 1 + b[1..].iter().take(3).take_while(|c| (b'0'..=b'7').contains(c)).count(),
        Some(_) => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
    }
}

/// An expression inside a string at `i`; draws the string up to it and the
/// expression, and returns where the string goes on.
fn interpolation(
    src: &str,
    i: usize,
    seg: usize,
    rules: &Rules,
    emit: &mut Emit,
) -> Option<usize> {
    let rest = &src[i..];
    for marker in &rules.interpolation {
        match marker.as_str() {
            "$" => {
                let name = rest.strip_prefix('$')?;
                if name.starts_with('{') || name.starts_with('(') {
                    continue;
                }
                let len = name
                    .find(|c: char| !is_word(c))
                    .unwrap_or(name.len());
                if len == 0 || name.starts_with(|c: char| c.is_ascii_digit()) {
                    continue;
                }
                emit(seg..i, H::STRING);
                let class = rules
                    .sigils
                    .iter()
                    .find(|s| s.char == '$')
                    .map_or(H::VARIABLE, |s| sigil_class(s.name));
                emit(i..i + 1 + len, class);
                return Some(i + 1 + len);
            }
            open if rest.starts_with(open) => {
                if open == "{" && rest.starts_with("{{") {
                    continue;
                }
                let inner = i + open.len();
                let close = matching_brace(src, inner)?;
                emit(seg..i, H::STRING);
                emit(i..inner, H::OPERATOR);
                let body = &src[inner..close];
                if open == "{" {
                    // `{value:>5}`: the value is code, the rest a format.
                    let split = body.find([':', '!']).unwrap_or(body.len());
                    run(&body[..split], inner, rules, &mut State::default(), emit);
                    emit(inner + split..close, H::STRING_ESCAPE);
                } else {
                    run(body, inner, rules, &mut State::default(), emit);
                }
                emit(close..close + 1, H::OPERATOR);
                return Some(close + 1);
            }
            _ => {}
        }
    }
    None
}

/// The `}` that closes the brace opened just before `from`, on this line.
fn matching_brace(src: &str, from: usize) -> Option<usize> {
    let mut depth = 1;
    for (at, c) in src[from..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(from + at);
                }
            }
            _ => {}
        }
    }
    None
}

fn regex_end(rest: &str) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1).peekable();
    let mut class = false;
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => class = true,
            ']' => class = false,
            '/' if !class => {
                let flags = rest[at + 1..]
                    .find(|ch: char| !ch.is_ascii_alphabetic())
                    .unwrap_or(rest.len() - at - 1);
                return (at > 1).then_some(at + 1 + flags);
            }
            _ => {}
        }
    }
    None
}

fn is_const_name(word: &str) -> bool {
    word.chars().count() >= 2
        && word.chars().any(|c| c.is_uppercase())
        && word
            .chars()
            .all(|c| c.is_uppercase() || c.is_ascii_digit() || c == '_')
}

fn is_capitalised(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_uppercase)
}

/// One token from `at`; the index after it.
fn step(
    src: &str,
    at: usize,
    rules: &Rules,
    st: &mut State,
    cx: &mut Cx,
    emit: &mut Emit,
) -> usize {
    let rest = &src[at..];
    let c = rest.chars().next().unwrap_or(' ');
    let previous = src[..at].chars().next_back();
    if c.is_whitespace() {
        return at + c.len_utf8();
    }
    let was_first = cx.first;
    cx.first = false;
    if was_first && let Some(end) = line_start(src, at, rules, st, cx, emit) {
        return end;
    }
    let was_stmt = cx.stmt;
    let was_sep = cx.after_sep;
    let was_params = cx.params_next;
    cx.stmt = false;
    cx.after_sep = false;
    cx.params_next = false;

    // Comments.
    if let Some((open, _)) = rules.block_comment.as_ref().filter(|(o, _)| !o.is_empty())
        && rest.starts_with(open.as_str())
    {
        let doc = rules
            .docs
            .iter()
            .any(|d| d.starts_with(open.as_str()) && rest.starts_with(d.as_str()))
            && !rest.starts_with(&format!("{open}{}", &rules.block_comment.as_ref().map_or("", |(_, c)| c)));
        st.inner = Inner::Comment { depth: 1, doc };
        cx.stmt = was_stmt;
        return block_comment(src, at, at + open.len(), 1, doc, rules, st, emit);
    }
    if let Some(marker) = rules.line_comment.as_deref().filter(|m| !m.is_empty())
        && rest.starts_with(marker)
        && !(marker.starts_with('#') && previous.is_some_and(|p| is_word(p) || p == '$'))
    {
        let doc = rules
            .docs
            .iter()
            .any(|d| d.starts_with(marker) && rest.starts_with(d.as_str()))
            && !rest.starts_with(&marker.repeat(4));
        let class = if doc { H::COMMENT_DOCUMENTATION } else { H::COMMENT };
        comment_runs(src, at..src.len(), class, emit);
        return src.len();
    }

    // Here-documents and Ruby's percent literals.
    if rules.heredocs
        && rest.starts_with("<<")
        && let Some((end, word, inner)) = heredoc_open(rest, rules)
    {
        emit(at..at + word.start, H::OPERATOR);
        emit(at + word.start..at + word.end, H::CONSTANT);
        if end > word.end {
            emit(at + word.end..at + end, H::OPERATOR);
        }
        st.inner = inner;
        cx.operand = true;
        return at + end;
    }
    if rules.percent_literals
        && c == '%'
        && !cx.operand
        && let Some((len, regex)) = percent_literal(rest)
    {
        let tail = if regex {
            rest[len..]
                .find(|ch: char| !ch.is_ascii_alphabetic())
                .unwrap_or(rest.len() - len)
                .min(4)
        } else {
            0
        };
        let class = if regex { H::STRING_REGEX } else { H::STRING };
        emit(at..at + len + tail, class);
        cx.operand = true;
        return at + len + tail;
    }

    // Strings.
    for (index, (open, _)) in rules.long.iter().enumerate() {
        if rest.starts_with(open.as_str()) {
            st.inner = Inner::Long(index as u8);
            emit(at..at + open.len(), H::STRING);
            let end = at + open.len();
            let close = &rules.long[index].1;
            return match src[end..].find(close.as_str()) {
                Some(found) => {
                    st.inner = Inner::Normal;
                    emit(end..end + found + close.len(), H::STRING);
                    cx.operand = true;
                    end + found + close.len()
                }
                None => {
                    emit(end..src.len(), H::STRING);
                    src.len()
                }
            };
        }
    }
    if rules.quotes.contains(&c) || rules.multi.contains(&c) {
        let apostrophe = c == '\'' && previous.is_some_and(is_word);
        if rules.lifetimes && c == '\'' && !apostrophe {
            let name = &rest[1..];
            let len = name.find(|ch: char| !is_word(ch)).unwrap_or(name.len());
            if len > 0 && !name[len..].starts_with('\'') && !name.starts_with(|ch: char| ch.is_ascii_digit()) {
                emit(at..at + 1 + len, H::ATTRIBUTE);
                return at + 1 + len;
            }
        }
        if !apostrophe {
            return string(src, at, c, rules, st, cx, was_sep, emit);
        }
        return at + c.len_utf8();
    }

    // Numbers.
    if rules.numbers && c.is_ascii_digit() && !previous.is_some_and(is_word) {
        let end = number_end(rest).max(1);
        emit(at..at + end, H::NUMBER);
        cx.operand = true;
        return at + end;
    }

    // Names with a sigil: `$name`, `@name`.
    if let Some(sigil) = rules
        .sigils
        .iter()
        .find(|s| s.char == c && !(c == ':' && previous.is_some_and(|p| is_word(p) || p == ':')))
        && !(c == ':' && rest[1..].starts_with(':'))
        && let Some((len, mut class)) = sigil_name(rest, *sigil, rules)
    {
        if sigil.char == '$' && rules.has(&rules.constants, &rest[len.0..len.1]) {
            class = H::CONSTANT_BUILTIN;
        }
        // A sigil that is a punctuation mark of its own (`:atom`) stays part of the name.
        let mark = if matches!(c, ':' | '&' | '*' | '?') { class } else { H::OPERATOR };
        emit(at..at + len.0, mark);
        emit(at + len.0..at + len.1, class);
        if len.2 > len.1 {
            emit(at + len.1..at + len.2, H::OPERATOR);
        }
        cx.operand = true;
        return at + len.2;
    }
    if let Some(kind) = rules.at
        && c == '@'
        && !previous.is_some_and(is_word)
    {
        let name = &rest[1..];
        let len = name
            .find(|ch: char| !(is_word(ch) || ch == '.'))
            .unwrap_or(name.len());
        if len > 0 {
            let class = match kind {
                AtName::Attribute => H::ATTRIBUTE,
                AtName::Keyword => H::KEYWORD,
                AtName::Macro => H::FUNCTION_MACRO,
                AtName::Builtin => H::FUNCTION_BUILTIN,
            };
            emit(at..at + 1 + len, class);
            if kind == AtName::Macro {
                cx.prev = Prev::None;
            }
            return at + 1 + len;
        }
    }
    if rules.attributes && (rest.starts_with("#[") || rest.starts_with("#![")) {
        let open = rest.find('[').unwrap_or(0) + 1;
        let mut depth = 1;
        let mut end = rest.len();
        for (i, ch) in rest[open..].char_indices() {
            match ch {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        emit(at..at + end, H::ATTRIBUTE);
        cx.stmt = was_stmt;
        return at + end;
    }
    if rules.options
        && c == '-'
        && previous.is_none_or(char::is_whitespace)
        && rest[1..].starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '-')
    {
        let len = rest
            .find(|ch: char| !(ch == '-' || ch == '_' || ch.is_ascii_alphanumeric()))
            .unwrap_or(rest.len());
        if len > 1 && !rest[..len].trim_start_matches('-').is_empty() {
            emit(at..at + len, H::ATTRIBUTE);
            return at + len;
        }
    }
    // `\#`, `\$` and `\*` are the characters themselves, not a command, math or markup.
    if rules.hash_commands && c == '\\' && rest.len() > 1 {
        let len = 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
        emit(at..at + len, H::STRING_ESCAPE);
        cx.operand = true;
        return at + len;
    }
    if rules.hash_commands && c == '#' && rest[1..].starts_with(|ch: char| ch.is_alphabetic()) {
        let name = &rest[1..];
        let len = name
            .find(|ch: char| !(is_word(ch) || ch == '.'))
            .unwrap_or(name.len());
        let class = if rules.has(&rules.keywords, &name[..len]) {
            H::KEYWORD
        } else {
            H::FUNCTION
        };
        emit(at..at + 1 + len, class);
        if rules.has(&rules.declares, &name[..len]) {
            cx.prev = Prev::Declare;
        }
        return at + 1 + len;
    }
    if rules.backslash_commands && c == '\\' {
        return command(src, at, rules, cx, emit);
    }

    // Names.
    if c.is_alphabetic() || c == '_' {
        let end = rest.find(|ch: char| !is_word(ch)).unwrap_or(rest.len());
        let word = &rest[..end];
        let stop = at + end;
        if rules.dashed_names
            && is_capitalised(word)
            && rest[end..].starts_with('-')
            && rest[end + 1..].starts_with(char::is_uppercase)
        {
            let len = rest
                .find(|ch: char| !(is_word(ch) || ch == '-'))
                .unwrap_or(rest.len());
            emit(at..at + len, H::FUNCTION);
            cx.operand = true;
            return at + len;
        }
        let after = &src[stop..];
        cx.type_pos = rules.capital_types || type_position(src, at, stop, cx.operand);
        let declared_type = rules.java_type_positions
            && is_capitalised(word)
            && java_type_position(after, at, stop, rules, cx);
        let (class, operand) =
            word_class(word, after, was_stmt, was_sep, declared_type, rules, st, cx);
        if let Some(class) = class {
            emit(at..stop, class);
        }
        cx.operand = operand;
        return stop;
    }

    // Regular expression literal.
    if c == '/'
        && rules.regex
        && !cx.operand
        && let Some(end) = regex_end(rest)
    {
        emit(at..at + end, H::STRING_REGEX);
        cx.operand = true;
        return at + end;
    }

    if !rules.symbols {
        // The argument of a command (`\usepackage{name}`) is still its argument.
        if !(cx.prev == Prev::Module && matches!(c, '{' | '[' | ',' | '}' | ']')) {
            cx.prev = Prev::None;
        }
        return at + c.len_utf8();
    }
    punctuation(src, at, c, rules, st, cx, was_stmt, was_params, emit)
}

/// A string that opens at `at`; the index after what it drew.
#[allow(clippy::too_many_arguments)]
fn string(
    src: &str,
    at: usize,
    quote: char,
    rules: &Rules,
    st: &mut State,
    cx: &mut Cx,
    was_sep: bool,
    emit: &mut Emit,
) -> usize {
    let rest = &src[at..];
    let triple = rules.triple
        && rest.starts_with(&quote.to_string().repeat(3))
        && quote != '`';
    let delimiter = if triple { 3 } else { 1 };
    let multi = triple || rules.multi.contains(&quote);
    // A key: `"name":` is a property, not a string.
    if rules.keys && rules.quoted_keys && !triple && let Some(end) = string_extent(rest, quote, rules) {
        let after = rest[end..].trim_start();
        if after.starts_with(':') && !after.starts_with("::") {
            emit(at..at + end, H::PROPERTY);
            cx.operand = false;
            return at + end;
        }
    }
    // Single quotes interpolate only where a prefix asks for it (`f'..'`).
    let interpolate = (quote != '\'' && rules.interpolation.iter().any(|m| m != "{"))
        || (rules.interpolation.iter().any(|m| m == "{")
            && src[..at]
                .chars()
                .rev()
                .take(2)
                .take_while(|ch| ch.is_alphabetic() || *ch == '$')
                .any(|ch| rules.interpolation_prefix.contains(&ch)));
    let body = at + delimiter;
    emit(at..body, H::STRING);
    match string_body(src, body, quote, triple, interpolate, rules, emit) {
        Some(end) => {
            cx.operand = true;
            end
        }
        None if multi => {
            st.inner = Inner::Str {
                quote,
                triple,
                interpolate,
            };
            src.len()
        }
        None => {
            // No closing quote on this line: it was a stray one, not a string.
            let _ = was_sep;
            body
        }
    }
}

/// `$name`, `${name}`, `$(name)` and the one-character forms: the length of
/// the sigil (and its opening bracket), of the name, and of the closing one.
fn sigil_name(
    rest: &str,
    sigil: crate::domain::language::Sigil,
    _rules: &Rules,
) -> Option<(( usize, usize, usize), H)> {
    let lead = sigil.char.len_utf8();
    let name = &rest[lead..];
    let class = sigil_class(sigil.name);
    if name.starts_with('{') {
        let close = name.find('}')?;
        let inner = &name[1..close];
        if inner.is_empty() || inner.len() > 64 || inner.contains(char::is_whitespace) {
            return None;
        }
        let inner = inner.trim_start_matches(['#', '!']);
        let _ = inner;
        return Some(((lead + 1, lead + close, lead + close + 1), class));
    }
    if sigil.paren && name.starts_with('(') {
        let inner = &name[1..];
        let len = inner
            .find(|c: char| !(is_word(c) || c == '-' || c == '.'))
            .unwrap_or(inner.len());
        if len > 0 && inner[len..].starts_with(')') {
            return Some(((lead + 1, lead + 1 + len, lead + 2 + len), class));
        }
        return Some(((lead + 1, lead + 1, lead + 1), class));
    }
    if sigil.paren && name.starts_with(['@', '<', '^', '?', '*', '%']) {
        return Some(((lead, lead + 1, lead + 1), H::VARIABLE_BUILTIN));
    }
    if sigil.char == '$' && name.starts_with(['?', '!', '#', '$', '*', '@', '-']) {
        let rest_name = &name[1..];
        // `$#` before a name is a count: `$#array`.
        if name.starts_with('#') && rest_name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
            let len = rest_name.find(|c: char| !is_word(c)).unwrap_or(rest_name.len());
            return Some(((lead + 1, lead + 1 + len, lead + 1 + len), class));
        }
        return Some(((lead, lead + 1, lead + 1), H::VARIABLE_BUILTIN));
    }
    let mut len = name.find(|c: char| !is_word(c)).unwrap_or(name.len());
    if len == 0 {
        // The same sigil twice: Ruby `@@name`.
        if name.starts_with(sigil.char) {
            let more = &name[lead..];
            let n = more.find(|c: char| !is_word(c)).unwrap_or(more.len());
            return (n > 0).then_some(((lead * 2, lead * 2 + n, lead * 2 + n), class));
        }
        return None;
    }
    if sigil.char == '$' && name[len..].starts_with(':') && name[len + 1..].starts_with(is_word) && len <= 7 {
        len += 1 + name[len + 1..].find(|c: char| !is_word(c)).unwrap_or(name.len() - len - 1);
    }
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        len = name.find(|c: char| !c.is_ascii_digit()).unwrap_or(name.len());
        return Some(((lead, lead + len, lead + len), H::VARIABLE_BUILTIN));
    }
    Some(((lead, lead + len, lead + len), class))
}

/// A LaTeX-style `\name`, or `\` and one symbol.
fn command(src: &str, at: usize, rules: &Rules, cx: &mut Cx, emit: &mut Emit) -> usize {
    let rest = &src[at + 1..];
    let len = rest
        .find(|c: char| !(c.is_alphabetic() || c == '@'))
        .unwrap_or(rest.len());
    if len == 0 {
        let next = rest.chars().next().map_or(0, char::len_utf8);
        emit(at..at + 1 + next, H::STRING_ESCAPE);
        return at + 1 + next;
    }
    let name = &rest[..len];
    let class = if rules.has(&rules.keywords, name) {
        H::KEYWORD
    } else {
        H::FUNCTION
    };
    emit(at..at + 1 + len, class);
    if rules.has(&rules.modules, name) {
        cx.prev = Prev::Module;
    }
    at + 1 + len
}

/// What a word is, and whether it can end an expression.
#[allow(clippy::too_many_arguments)]
fn word_class(
    word: &str,
    after: &str,
    stmt: bool,
    sep: bool,
    declared_type: bool,
    rules: &Rules,
    st: &mut State,
    cx: &mut Cx,
) -> (Option<H>, bool) {
    let prev = std::mem::replace(&mut cx.prev, Prev::None);
    let call = after.starts_with('(') || generic_call(after);
    let scope = after.starts_with("::");
    let capital = is_capitalised(word);
    let constant = is_const_name(word);

    // Values of a settings file: only the listed words are anything.
    if rules.plain_words {
        let class = rules.has(&rules.constants, word).then_some(H::CONSTANT_BUILTIN);
        return (class, true);
    }

    // Prose with commands in it (LaTeX, Typst): words are words, whatever they spell.
    if !rules.symbols && !matches!(prev, Prev::Module | Prev::Declare) {
        return (call.then_some(H::FUNCTION), true);
    }

    if constant && declared_type {
        return (Some(H::TYPE), true);
    }

    if prev == Prev::Dot {
        let class = if call {
            H::FUNCTION_METHOD
        } else if constant {
            H::CONSTANT
        } else if capital {
            H::TYPE
        } else {
            H::PROPERTY
        };
        return (Some(class), true);
    }
    if prev == Prev::Scope {
        let class = if scope {
            Some(H::MODULE)
        } else if call {
            Some(H::FUNCTION)
        } else if constant {
            Some(H::CONSTANT)
        } else if capital {
            Some(H::TYPE)
        } else {
            None
        };
        return (class, true);
    }
    if rules.has(&rules.keywords, word) {
        if rules.has(&rules.declares, word) {
            cx.prev = Prev::Declare;
        } else if TYPE_INTRODUCERS.contains(&word) {
            cx.prev = Prev::TypeName;
        }
        if rules.has(&rules.modules, word) {
            cx.prev = Prev::Module;
        }
        if rules.has(&rules.selves, word) || rules.has(&rules.constants, word) {
            // A word listed both ways is a value.
            return (Some(H::VARIABLE_BUILTIN), true);
        }
        return (Some(H::KEYWORD), false);
    }
    if rules.has(&rules.constants, word) {
        return (Some(H::CONSTANT_BUILTIN), true);
    }
    if rules.has(&rules.selves, word) {
        return (Some(H::VARIABLE_BUILTIN), true);
    }
    if rules.macros
        && after.starts_with('!')
        && after[1..].starts_with(['(', '[', '{'])
    {
        return (Some(H::FUNCTION_MACRO), false);
    }
    match prev {
        Prev::Declare => {
            if after.starts_with('.') || after.starts_with("::") {
                cx.prev = Prev::Declare;
                return (Some(if capital { H::TYPE } else { H::MODULE }), true);
            }
            cx.params_next = true;
            return (
                Some(if rules.has(&rules.types, word) {
                    H::TYPE_BUILTIN
                } else {
                    H::FUNCTION
                }),
                true,
            );
        }
        Prev::TypeName => return (Some(H::TYPE), true),
        Prev::Module => {
            let more = after.starts_with('.') || after.starts_with("::");
            if more || after.starts_with(',') {
                cx.prev = Prev::Module;
            }
            return (Some(if capital && !more { H::TYPE } else { H::MODULE }), true);
        }
        _ => {}
    }
    if rules.has(&rules.types, word) {
        return (Some(H::TYPE_BUILTIN), true);
    }
    if rules.has(&rules.functions, word) && (call || rules.bare_functions) {
        return (Some(H::FUNCTION_BUILTIN), false);
    }
    if scope {
        return (Some(H::MODULE), false);
    }
    if st.params > 0 && !call && !capital && !constant {
        return (Some(H::VARIABLE_PARAMETER), true);
    }
    if rules.keys && sep {
        let tail = after.trim_start();
        let colon = after.starts_with(':') && !after.starts_with("::");
        // `name = value` at the start of a statement names a variable in code but
        // a key in a settings file; inside braces or parentheses it is a key anyway.
        let assigned = tail.starts_with('=')
            && !tail.starts_with("==")
            && !tail.starts_with("=>")
            && (rules.statement_keys || !stmt);
        if colon || assigned {
            return (Some(H::PROPERTY), false);
        }
    }
    if rules.directives && stmt {
        // `NAME=value` assigns; anything else at the start is a command.
        let assigned = after.starts_with('=') && !after.starts_with("==");
        return (Some(if assigned { H::PROPERTY } else { H::FUNCTION }), false);
    }
    if call {
        return (
            Some(if capital && !constant && rules.capital_types {
                H::CONSTRUCTOR
            } else {
                H::FUNCTION
            }),
            true,
        );
    }
    if rules.upper_variables && capital {
        return (Some(H::VARIABLE), true);
    }
    if constant {
        return (Some(H::CONSTANT), true);
    }
    if capital && cx.type_pos {
        return (Some(H::TYPE), true);
    }
    if st.params > 0 {
        return (Some(H::VARIABLE_PARAMETER), true);
    }
    (None, true)
}

/// `<...>(` right after a name: a call with type arguments, as in `ref<Todo[]>(x)`.
/// The brackets must balance on the line and hold nothing a comparison would.
fn generic_call(after: &str) -> bool {
    generic_arguments_end(after).is_some_and(|end| after[end..].starts_with('('))
}

fn generic_arguments_end(after: &str) -> Option<usize> {
    if !after.starts_with('<') {
        return None;
    }
    let mut depth = 0usize;
    for (i, ch) in after.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            ';' | '{' | '}' | '(' | ')' | '=' => return None,
            '&' | '|' if after[i + 1..].starts_with(ch) => return None,
            _ => {}
        }
        if i > 120 {
            return None;
        }
    }
    None
}

fn java_type_position(after: &str, start: usize, end: usize, rules: &Rules, cx: &mut Cx) -> bool {
    if start < cx.java_type_args_end || java_declared_name(after, rules) {
        return true;
    }
    let tail = after.trim_start();
    if let Some(close) = generic_arguments_end(tail)
        && tail[1..close - 1]
            .chars()
            .all(|c| is_word(c) || c.is_whitespace() || "?<>,.[]&".contains(c))
        && (java_declared_name(&tail[close..], rules) || tail[close..].trim().is_empty())
    {
        cx.java_type_args_end = end + after.len() - tail.len() + close;
        return true;
    }
    false
}

/// A return type, field type or parameter type is followed by a declaration name.
fn java_declared_name(after_type: &str, rules: &Rules) -> bool {
    let mut tail = after_type.trim_start();
    while let Some(after_array) = tail
        .strip_prefix('[')
        .and_then(|rest| rest.trim_start().strip_prefix(']'))
    {
        tail = after_array.trim_start();
    }
    if let Some(after_varargs) = tail.strip_prefix("...") {
        tail = after_varargs.trim_start();
    }
    let end = tail.find(|c| !is_word(c)).unwrap_or(tail.len());
    let name = &tail[..end];
    name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && !rules.has(&rules.keywords, name)
        && tail[end..]
            .trim_start()
            .starts_with(['(', ')', '[', ',', '=', ';'])
}

/// Operators and punctuation.
#[allow(clippy::too_many_arguments)]
fn punctuation(
    src: &str,
    at: usize,
    c: char,
    rules: &Rules,
    st: &mut State,
    cx: &mut Cx,
    was_stmt: bool,
    was_params: bool,
    emit: &mut Emit,
) -> usize {
    let rest = &src[at..];
    let keep = cx.prev;
    cx.prev = Prev::None;
    let is_op = |ch: char| "+-*/%=<>!&|^~?".contains(ch);
    if rest.starts_with("::") {
        emit(at..at + 2, H::OPERATOR);
        cx.prev = if keep == Prev::Module { Prev::Module } else { Prev::Scope };
        return at + 2;
    }
    if is_op(c) {
        let len = rest.find(|ch: char| !is_op(ch)).unwrap_or(rest.len());
        emit(at..at + len, H::OPERATOR);
        cx.operand = false;
        cx.stmt = (rules.directives || rules.bare_functions) && rest[..len].contains(['|', '&']);
        cx.after_sep = false;
        if matches!(keep, Prev::Declare) && rest[..len].chars().all(|ch| matches!(ch, '*' | '&')) {
            cx.prev = Prev::Declare;
        }
        return at + len;
    }
    match c {
        '.' => {
            emit(at..at + 1, H::PUNCTUATION);
            let next_is_name = rest[1..].starts_with(|ch: char| ch.is_alphabetic() || ch == '_');
            cx.prev = if keep == Prev::Module {
                Prev::Module
            } else if keep == Prev::Declare {
                Prev::Declare
            } else if next_is_name {
                Prev::Dot
            } else {
                Prev::None
            };
            cx.operand = false;
        }
        '(' => {
            emit(at..at + 1, H::PUNCTUATION);
            if was_params || keep == Prev::Declare || st.params > 0 {
                st.params = st.params.saturating_add(1);
            }
            // `func (r T) Name(`: what is inside is parameters, and the name may follow.
            if keep == Prev::Declare {
                cx.receiver = true;
            }
            cx.prev = Prev::None;
            cx.operand = false;
            cx.stmt = rules.directives || rules.bare_functions;
            cx.after_sep = true;
        }
        ')' => {
            emit(at..at + 1, H::PUNCTUATION);
            st.params = st.params.saturating_sub(1);
            // `func (r T) Name(`: the name still comes; `function (x) x` has none.
            let tail = src[at + 1..].trim_start();
            let named = tail
                .find(|ch: char| !is_word(ch))
                .filter(|len| *len > 0)
                .is_some_and(|len| tail[len..].starts_with(['(', '[']));
            cx.prev = if cx.receiver && st.params == 0 && named {
                Prev::Declare
            } else {
                Prev::None
            };
            if st.params == 0 {
                cx.receiver = false;
            }
            cx.operand = true;
        }
        ']' | '}' => {
            emit(at..at + 1, H::PUNCTUATION);
            cx.operand = true;
            cx.stmt = c == '}';
        }
        '[' => {
            emit(at..at + 1, H::PUNCTUATION);
            cx.operand = false;
            cx.after_sep = true;
        }
        '{' => {
            emit(at..at + 1, H::PUNCTUATION);
            cx.operand = false;
            cx.stmt = true;
            cx.after_sep = true;
        }
        ';' => {
            emit(at..at + 1, H::PUNCTUATION);
            cx.operand = false;
            cx.stmt = true;
            cx.after_sep = true;
        }
        ',' => {
            emit(at..at + 1, H::PUNCTUATION);
            cx.operand = false;
            cx.after_sep = true;
            if keep == Prev::Module {
                cx.prev = Prev::Module;
            }
        }
        ':' => {
            emit(at..at + 1, H::PUNCTUATION);
            cx.operand = false;
        }
        _ => {}
    }
    let _ = was_stmt;
    at + c.len_utf8()
}

/// The features that only make sense at the start of a line: preprocessor
/// lines, keys, sections, targets and attributes.
fn line_start(
    src: &str,
    at: usize,
    rules: &Rules,
    st: &mut State,
    cx: &mut Cx,
    emit: &mut Emit,
) -> Option<usize> {
    let rest = &src[at..];
    let c = rest.chars().next()?;
    if rules.preprocessor && c == '#' {
        let name = rest[1..].trim_start();
        let skipped = rest.len() - name.len();
        let len = name.find(|ch: char| !is_word(ch)).unwrap_or(name.len());
        if len > 0 {
            emit(at..at + skipped + len, H::FUNCTION_MACRO);
            let after = &name[len..];
            let word = &name[..len];
            let end = at + skipped + len;
            if matches!(word, "include" | "import") {
                let blanks = after.len() - after.trim_start().len();
                if after[blanks..].starts_with('<')
                    && let Some(close) = after[blanks..].find('>')
                {
                    emit(end + blanks..end + blanks + close + 1, H::STRING);
                    return Some(end + blanks + close + 1);
                }
            }
            return Some(end);
        }
    }
    if let Some(marker) = rules.line_attribute
        && c == marker
        && rest[1..].starts_with(|ch: char| ch.is_alphabetic())
    {
        let len = rest[1..].find(|ch: char| !is_word(ch)).unwrap_or(rest.len() - 1);
        emit(at..at + 1 + len, H::ATTRIBUTE);
        return Some(at + 1 + len);
    }
    if rules.equals_headings && c == '=' {
        let marks = rest.find(|ch: char| ch != '=').unwrap_or(rest.len());
        if rest[marks..].starts_with(' ') {
            emit(at..src.len(), H::FUNCTION);
            return Some(src.len());
        }
    }
    if !(rules.keys || rules.labels) {
        return None;
    }
    // A comment is a comment, whatever it says after a colon.
    let comment = rules.line_comment.as_deref().filter(|m| !m.is_empty());
    let block = rules.block_comment.as_ref().map(|(open, _)| open.as_str()).filter(|o| !o.is_empty());
    if comment.is_some_and(|m| rest.starts_with(m)) || block.is_some_and(|o| rest.starts_with(o)) {
        return None;
    }
    if rules.keys && c == '[' {
        if let Some(end) = section(src, at, emit) {
            return Some(end);
        }
    }
    let mut at = at;
    let mut rest = rest;
    if rules.keys && rest.starts_with("- ") {
        emit(at..at + 1, H::OPERATOR);
        let blanks = rest[1..].len() - rest[1..].trim_start().len();
        at += 1 + blanks;
        rest = &src[at..];
        cx.first = false;
    }
    if rules.labels
        && let Some(end) = target(src, at, emit)
    {
        return Some(end);
    }
    if rules.keys
        && let Some((key_end, terminator)) = key(rest)
        // `name = value` is a key only where the language is a settings file.
        && (rules.statement_keys || {
            let sep = rest[key_end..].trim_start();
            sep.starts_with(':') && !sep.starts_with(":=")
        })
    {
        emit(at..at + key_end, H::PROPERTY);
        let op_start = at + key_end;
        let after_key = &src[op_start..];
        let blanks = after_key.len() - after_key.trim_start().len();
        let op = op_start + blanks;
        let class = if src[op..].starts_with(':') && !src[op..].starts_with(":=") {
            H::PUNCTUATION
        } else {
            H::OPERATOR
        };
        emit(op..op + terminator, class);
        cx.operand = false;
        cx.after_sep = false;
        let value = op + terminator;
        if rules.scalars {
            let tail = src[value..].trim();
            if matches!(tail, "|" | ">" | "|-" | ">-" | "|+" | ">+") {
                let indent = (src.len() - src.trim_start().len()) as u16;
                st.inner = Inner::Scalar(indent);
            }
        }
        return Some(value);
    }
    None
}

/// `name` before `:` or `=`: the length of the key and of its separator.
fn key(rest: &str) -> Option<(usize, usize)> {
    let mut end = None;
    for (i, ch) in rest.char_indices() {
        match ch {
            ':' => {
                let next = &rest[i + 1..];
                if next.is_empty() || next.starts_with([' ', '\t']) {
                    end = Some((i, 1));
                } else if next.starts_with('=') {
                    end = Some((i, 2));
                } else if next.starts_with(':') {
                    return None;
                } else {
                    continue;
                }
                break;
            }
            '=' => {
                if rest[i + 1..].starts_with('=') {
                    return None;
                }
                // With `=` a key is one word: `go build -x=1` is a command.
                if rest[..i].trim_end_matches([' ', '\t', '?', '+', '!']).contains([' ', '\t']) {
                    return None;
                }
                end = Some((i, 1));
                break;
            }
            '"' | '\'' | '#' | '{' | '}' | '(' | ')' | ',' | ';' | '<' | '>' | '|' | '$' | '`' => {
                return None;
            }
            '[' | ']' if i == 0 => return None,
            _ => {}
        }
        if i > 96 {
            return None;
        }
    }
    let (at, len) = end?;
    let key = rest[..at].trim_end_matches([' ', '\t', '?', '+', '!']);
    (!key.is_empty()).then_some((key.len(), len))
}

/// A Makefile-style target: `name:` not followed by `=`.
fn target(src: &str, at: usize, emit: &mut Emit) -> Option<usize> {
    let rest = &src[at..];
    let len = rest
        .find(|c: char| !(is_word(c) || matches!(c, '.' | '-' | '/' | '%' | '$' | '(' | ')' | '@')))
        .unwrap_or(rest.len());
    let after = &rest[len..];
    // `name :: Type`, a signature, ends in two colons after a space.
    let signature = after.trim_start().starts_with("::") && after.starts_with(' ');
    if signature && len > 0 {
        let colons = len + (after.len() - after.trim_start().len());
        emit(at..at + len, H::FUNCTION);
        emit(at + colons..at + colons + 2, H::OPERATOR);
        return Some(at + colons + 2);
    }
    if len == 0 || !after.starts_with(':') || after[1..].starts_with(['=', ':']) {
        return None;
    }
    emit(at..at + len, H::FUNCTION);
    emit(at + len..at + len + 1, H::PUNCTUATION);
    Some(at + len + 1)
}

/// A `[section]` or `[[table]]` header on a line of its own.
fn section(src: &str, at: usize, emit: &mut Emit) -> Option<usize> {
    let rest = &src[at..];
    let open = rest.find(|c: char| c != '[')?;
    if open > 2 {
        return None;
    }
    let close = rest.find(']')?;
    let tail = &rest[close..];
    let closing = tail.find(|c: char| c != ']').unwrap_or(tail.len());
    let after = tail[closing..].trim_start();
    if !(after.is_empty() || after.starts_with(['#', ';'])) {
        return None;
    }
    let inner = &rest[open..close];
    let plain = |c: char| is_word(c) || matches!(c, '.' | '-' | ' ' | '"' | '/' | ':' | '@');
    if inner.is_empty() || !inner.chars().all(plain) {
        return None;
    }
    let quote = inner.find('"');
    if quote.is_some_and(|q| q == 0 || !inner[..q].ends_with(' ')) {
        return None;
    }
    emit(at..at + open, H::PUNCTUATION);
    let mut pos = at + open;
    let mut quoted = false;
    let mut from = pos;
    for (i, ch) in inner.char_indices() {
        if ch == '"' {
            if quoted {
                emit(from..at + open + i + 1, H::STRING);
                from = at + open + i + 1;
            } else {
                emit(from..at + open + i, H::TYPE);
                from = at + open + i;
            }
            quoted = !quoted;
        }
    }
    pos += inner.len();
    if from < pos {
        emit(from..pos, if quoted { H::STRING } else { H::TYPE });
    }
    emit(pos..at + close + closing, H::PUNCTUATION);
    Some(at + close + closing)
}
