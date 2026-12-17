//! Text with its own conventions: Markdown, reStructuredText, diffs, commit
//! messages and the pattern lists of `.gitignore` and `.gitattributes`.
use super::code::{self, Emit};
use super::rules::{Outer, Rules, State, builtin_at, builtin_index};
use crate::domain::language::Family;
use crate::features::highlighting::HighlightId as H;

pub(super) fn line(src: &str, next: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    match rules.family {
        Family::Markdown => markdown(src, next, st, emit),
        Family::Rst => rst(src, next, emit),
        Family::Diff => diff(src, emit),
        Family::Commit => commit(src, emit),
        Family::Ignore => ignore(src, emit),
        Family::Attributes => attributes(src, emit),
        _ => {}
    }
}

fn indent(src: &str) -> usize {
    src.len() - src.trim_start().len()
}

fn markdown(src: &str, next: &str, st: &mut State, emit: &mut Emit) {
    let lead = indent(src);
    let body = &src[lead..];
    if let Outer::Fence { ch, len, lang } = st.outer {
        let run = body.chars().take_while(|c| *c == ch).count();
        if run >= len as usize && body[run..].trim().is_empty() {
            emit(lead..lead + run, H::PUNCTUATION);
            st.outer = Outer::Plain;
            st.inner = super::rules::Inner::Normal;
            st.params = 0;
            return;
        }
        if lang > 0 && let Some(rules) = builtin_at(lang - 1) {
            run_embedded(src, &rules, st, emit);
        }
        return;
    }
    if st.outer == Outer::Comment {
        match src.find("-->") {
            Some(end) => {
                emit(0..end + 3, H::COMMENT);
                st.outer = Outer::Plain;
                inline(src, end + 3, emit);
            }
            None => emit(0..src.len(), H::COMMENT),
        }
        return;
    }
    // Front matter: `---` on the very first line opens YAML that ends at the next `---`.
    let first_line = std::mem::take(&mut st.kinds) == 1;
    if first_line && src.trim_end() == "---" {
        emit(0..3, H::PUNCTUATION);
        st.outer = Outer::Fence {
            ch: '-',
            len: 3,
            lang: builtin_index("yaml").map_or(0, |i| i + 1),
        };
        st.inner = super::rules::Inner::Normal;
        st.params = 0;
        return;
    }
    if body.is_empty() {
        return;
    }
    // Fenced code.
    let fence = body.chars().next().filter(|c| *c == '`' || *c == '~');
    if let Some(ch) = fence {
        let run = body.chars().take_while(|c| *c == ch).count();
        if run >= 3 {
            emit(lead..lead + run, H::PUNCTUATION);
            let info = body[run..].trim();
            let word = info
                .split(|c: char| !(c.is_alphanumeric() || matches!(c, '+' | '-' | '#' | '_')))
                .next()
                .unwrap_or("");
            if !word.is_empty() {
                let at = lead + run + (body[run..].len() - body[run..].trim_start().len());
                emit(at..at + word.len(), H::TYPE);
            }
            let lang = builtin_index(word).map_or(0, |i| i + 1);
            st.outer = Outer::Fence {
                ch,
                len: run.min(255) as u8,
                lang,
            };
            st.inner = super::rules::Inner::Normal;
            st.params = 0;
            return;
        }
    }
    // Headings.
    let hashes = body.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && (body.len() == hashes || body[hashes..].starts_with(' ')) {
        emit(lead..lead + hashes, H::KEYWORD);
        let text = lead + hashes;
        let trimmed = src[text..].trim_end_matches([' ', '#']);
        let start = text + (src[text..].len() - src[text..].trim_start().len());
        let end = text + trimmed.len();
        if start < end {
            emit(start..end, H::FUNCTION);
        }
        if end < src.len() {
            emit(end..src.len(), H::KEYWORD);
        }
        return;
    }
    // Rules and the underline of a heading.
    let marks: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    let rule = marks.len() >= 3
        && (marks.chars().all(|c| c == '-') || marks.chars().all(|c| c == '*') || marks.chars().all(|c| c == '_'));
    let underline = |text: &str| {
        let t = text.trim();
        t.len() >= 2 && (t.chars().all(|c| c == '=') || t.chars().all(|c| c == '-'))
    };
    if rule || underline(src) && !body.starts_with(['-', '*']) || (underline(src) && marks.chars().all(|c| c == '=')) {
        emit(lead..src.len(), H::PUNCTUATION);
        return;
    }
    if underline(next) && !body.starts_with(['-', '*', '+', '>', '|']) {
        emit(lead..src.trim_end().len(), H::FUNCTION);
        return;
    }
    if body.starts_with("<!--") {
        match src.find("-->") {
            Some(end) => emit(lead..end + 3, H::COMMENT),
            None => {
                emit(lead..src.len(), H::COMMENT);
                st.outer = Outer::Comment;
            }
        }
        return;
    }
    let mut at = lead;
    // Block quotes.
    while src[at..].starts_with('>') {
        emit(at..at + 1, H::PUNCTUATION);
        at += 1;
        at += src[at..].len() - src[at..].trim_start().len();
    }
    // List markers.
    let rest = &src[at..];
    let marker = if rest.starts_with(['-', '*', '+']) && rest[1..].starts_with(' ') {
        Some(1)
    } else {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        (digits > 0 && digits < 10 && rest[digits..].starts_with(['.', ')']) && rest[digits + 1..].starts_with(' '))
            .then_some(digits + 1)
    };
    if let Some(len) = marker {
        emit(at..at + len, H::OPERATOR);
        at += len;
        at += src[at..].len() - src[at..].trim_start().len();
        let task = &src[at..];
        if task.starts_with("[ ]") || task.starts_with("[x]") || task.starts_with("[X]") {
            emit(at..at + 1, H::PUNCTUATION);
            emit(at + 1..at + 2, if task.as_bytes()[1] == b' ' { H::PUNCTUATION } else { H::CONSTANT_BUILTIN });
            emit(at + 2..at + 3, H::PUNCTUATION);
            at += 3;
        }
    }
    inline(src, at, emit);
}

fn run_embedded(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    match rules.family {
        Family::Css | Family::Scss => super::style::run(src, 0, rules, st, emit),
        Family::Html | Family::Xml | Family::Vue | Family::Svelte => {
            super::markup::line(src, rules, st, emit);
        }
        Family::Code => code::run(src, 0, rules, st, emit),
        _ => {}
    }
}

/// Spans inside a line of text.
fn inline(src: &str, from: usize, emit: &mut Emit) {
    let table = src.trim_start().starts_with('|');
    let mut at = from;
    while at < src.len() {
        let rest = &src[at..];
        let c = rest.chars().next().unwrap_or(' ');
        match c {
            '\\' if rest[1..].starts_with(|ch: char| ch.is_ascii_punctuation()) => {
                emit(at..at + 2, H::STRING_ESCAPE);
                at += 2;
            }
            '`' => {
                let run = rest.chars().take_while(|ch| *ch == '`').count();
                let ticks = "`".repeat(run);
                match rest[run..].find(&ticks) {
                    Some(end) => {
                        emit(at..at + run + end + run, H::STRING);
                        at += run + end + run;
                    }
                    None => at += run,
                }
            }
            '*' | '_' | '~' => {
                let run = rest.chars().take_while(|ch| *ch == c).count();
                let word_before = src[..at].chars().next_back().is_some_and(char::is_alphanumeric);
                if (c == '_' && word_before) || rest[run..].starts_with(' ') && run < 3 && c != '~' {
                    at += run;
                    continue;
                }
                emit(at..at + run, H::PUNCTUATION);
                at += run;
            }
            '!' if rest[1..].starts_with('[') => {
                emit(at..at + 1, H::OPERATOR);
                at += 1;
            }
            '[' => {
                if let Some(close) = rest.find(']') {
                    let after = &rest[close + 1..];
                    if after.starts_with('(')
                        && let Some(end) = after.find(')')
                    {
                        emit(at..at + 1, H::PUNCTUATION);
                        emit(at + 1..at + close, H::FUNCTION);
                        emit(at + close..at + close + 2, H::PUNCTUATION);
                        emit(at + close + 2..at + close + end, H::COMMENT_DOCUMENTATION);
                        emit(at + close + end..at + close + end + 1, H::PUNCTUATION);
                        at += close + end + 1;
                        continue;
                    }
                    if after.starts_with(':') && at == indent(src) {
                        emit(at..at + close + 2, H::TYPE);
                        let url = &after[1..];
                        let blanks = url.len() - url.trim_start().len();
                        let len = url.trim_start().find(' ').unwrap_or(url.trim_start().len());
                        let start = at + close + 2 + blanks;
                        emit(start..start + len, H::COMMENT_DOCUMENTATION);
                        at = start + len;
                        continue;
                    }
                    if after.starts_with('[') || after.starts_with(' ') || after.is_empty() {
                        emit(at..at + 1, H::PUNCTUATION);
                        emit(at + 1..at + close, H::FUNCTION);
                        emit(at + close..at + close + 1, H::PUNCTUATION);
                        at += close + 1;
                        continue;
                    }
                }
                at += 1;
            }
            '<' => {
                if rest[1..].starts_with("http")
                    && let Some(end) = rest.find('>')
                {
                    emit(at..at + 1, H::PUNCTUATION);
                    emit(at + 1..at + end, H::COMMENT_DOCUMENTATION);
                    emit(at + end..at + end + 1, H::PUNCTUATION);
                    at += end + 1;
                } else if let Some(end) = rest.find('>')
                    && rest[1..].starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '/')
                    && end < 120
                {
                    let name_start = if rest[1..].starts_with('/') { 2 } else { 1 };
                    let name = rest[name_start..]
                        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
                        .unwrap_or(end - name_start)
                        .min(end - name_start);
                    emit(at..at + name_start, H::PUNCTUATION);
                    emit(at + name_start..at + name_start + name, H::TAG);
                    if at + name_start + name < at + end {
                        emit(at + name_start + name..at + end, H::ATTRIBUTE);
                    }
                    emit(at + end..at + end + 1, H::PUNCTUATION);
                    at += end + 1;
                } else {
                    at += 1;
                }
            }
            '&' => {
                let len = rest[1..]
                    .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '#'))
                    .unwrap_or(rest.len() - 1);
                if len > 0 && rest[1 + len..].starts_with(';') {
                    emit(at..at + len + 2, H::STRING_ESCAPE);
                    at += len + 2;
                } else {
                    at += 1;
                }
            }
            'h' if rest.starts_with("http://") || rest.starts_with("https://") => {
                let len = rest
                    .find(|ch: char| ch.is_whitespace() || matches!(ch, ')' | '>' | '"' | '\''))
                    .unwrap_or(rest.len());
                emit(at..at + len, H::COMMENT_DOCUMENTATION);
                at += len;
            }
            '|' if table => {
                emit(at..at + 1, H::PUNCTUATION);
                at += 1;
            }
            '-' | ':' if table && rest.starts_with(['-', ':']) => {
                let len = rest
                    .find(|ch: char| !matches!(ch, '-' | ':'))
                    .unwrap_or(rest.len());
                let separator = len >= 3 && src[at + len..].trim_start().starts_with(['|']) || src[..at].trim_end().ends_with('|') && len >= 3;
                if separator {
                    emit(at..at + len, H::PUNCTUATION);
                }
                at += len;
            }
            _ => at += c.len_utf8(),
        }
    }
}

/// reStructuredText.
fn rst(src: &str, next: &str, emit: &mut Emit) {
    let lead = indent(src);
    let body = &src[lead..];
    if body.is_empty() {
        return;
    }
    let adornment = |t: &str| {
        let t = t.trim_end();
        t.len() >= 3
            && t.chars().next().is_some_and(|c| c.is_ascii_punctuation())
            && t.chars().all(|c| Some(c) == t.chars().next())
    };
    if adornment(src) {
        emit(lead..src.trim_end().len(), H::PUNCTUATION);
        return;
    }
    if lead == 0 && adornment(next) {
        emit(0..src.trim_end().len(), H::FUNCTION);
        return;
    }
    if let Some(rest) = body.strip_prefix(".. ") {
        // `.. directive:: argument`, `.. _target:` and comments.
        let directive = rest.find("::");
        if let Some(end) = directive.filter(|e| rest[..*e].chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':'))) {
            emit(lead..lead + 2, H::PUNCTUATION);
            emit(lead + 3..lead + 3 + end, H::FUNCTION_MACRO);
            emit(lead + 3 + end..lead + 5 + end, H::PUNCTUATION);
            inline_rst(src, lead + 5 + end, emit);
        } else if rest.starts_with('_') || rest.starts_with('[') {
            emit(lead..src.trim_end().len(), H::TYPE);
        } else {
            emit(lead..src.len(), H::COMMENT);
        }
        return;
    }
    // Field lists and bullets.
    let mut at = lead;
    if body.starts_with(':')
        && let Some(close) = body[1..].find(':')
        && close > 0
        && !body[1..1 + close].starts_with(' ')
    {
        emit(at..at + close + 2, H::ATTRIBUTE);
        at += close + 2;
    } else if body.starts_with(['-', '*', '+']) && body[1..].starts_with(' ') {
        emit(at..at + 1, H::OPERATOR);
        at += 1;
    } else if body.starts_with("::") && body.len() == 2 {
        emit(at..at + 2, H::PUNCTUATION);
        return;
    }
    inline_rst(src, at, emit);
}

fn inline_rst(src: &str, from: usize, emit: &mut Emit) {
    let mut at = from;
    while at < src.len() {
        let rest = &src[at..];
        let c = rest.chars().next().unwrap_or(' ');
        match c {
            '`' => {
                let run = if rest.starts_with("``") { 2 } else { 1 };
                let ticks = "`".repeat(run);
                match rest[run..].find(&ticks) {
                    Some(end) => {
                        let mut stop = at + run + end + run;
                        if run == 1 && src[stop..].starts_with(['_']) {
                            emit(at..stop, H::FUNCTION);
                            stop += src[stop..].chars().take_while(|ch| *ch == '_').count();
                        } else {
                            emit(at..stop, if run == 2 { H::STRING } else { H::TYPE });
                        }
                        at = stop;
                    }
                    None => at += run,
                }
            }
            ':' if rest[1..].starts_with(|ch: char| ch.is_ascii_alphabetic()) => {
                let end = rest[1..].find(':').map(|e| e + 2);
                match end {
                    Some(end) if rest[1..end - 1].chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':')) && rest[end..].starts_with('`') => {
                        emit(at..at + end, H::ATTRIBUTE);
                        at += end;
                    }
                    _ => at += 1,
                }
            }
            '*' => {
                let run = if rest.starts_with("**") { 2 } else { 1 };
                match rest[run..].find(&"*".repeat(run)) {
                    Some(end) if end > 0 && !rest[run..].starts_with(' ') => {
                        emit(at..at + run, H::PUNCTUATION);
                        emit(at + run + end..at + run + end + run, H::PUNCTUATION);
                        at += run + end + run;
                    }
                    _ => at += run,
                }
            }
            '|' => {
                if let Some(end) = rest[1..].find('|').filter(|e| *e > 0 && !rest[1..1 + e].contains(' ')) {
                    emit(at..at + end + 2, H::CONSTANT);
                    at += end + 2;
                } else {
                    at += 1;
                }
            }
            'h' if rest.starts_with("http://") || rest.starts_with("https://") => {
                let len = rest
                    .find(|ch: char| ch.is_whitespace() || matches!(ch, '>' | ')'))
                    .unwrap_or(rest.len());
                emit(at..at + len, H::COMMENT_DOCUMENTATION);
                at += len;
            }
            _ => at += c.len_utf8(),
        }
    }
}

/// A unified or context diff.
fn diff(src: &str, emit: &mut Emit) {
    let c = src.chars().next();
    let all = src.len();
    if all == 0 {
        return;
    }
    if src.starts_with("diff ") || src.starts_with("Index: ") {
        emit(0..all, H::FUNCTION);
    } else if src.starts_with("+++ ") || src.starts_with("--- ") {
        emit(0..4, H::PUNCTUATION);
        emit(4..all, H::FUNCTION_BUILTIN);
    } else if src.starts_with("@@") {
        let close = src[2..].find("@@").map(|e| e + 4);
        match close {
            Some(close) => {
                emit(0..2, H::PUNCTUATION);
                emit(2..close - 2, H::NUMBER);
                emit(close - 2..close, H::PUNCTUATION);
                if close < all {
                    emit(close..all, H::FUNCTION);
                }
            }
            None => emit(0..all, H::NUMBER),
        }
    } else if c == Some('+') {
        emit(0..1, H::OPERATOR);
        emit(1..all, H::STRING);
    } else if c == Some('-') {
        emit(0..1, H::OPERATOR);
        emit(1..all, H::KEYWORD);
    } else if c == Some('!') {
        emit(0..all, H::CONSTANT);
    } else if c == Some('\\')
        || ["index ", "new file", "deleted file", "old mode", "new mode", "similarity", "rename ", "copy ", "Binary files", "***"]
            .iter()
            .any(|p| src.starts_with(p))
    {
        emit(0..all, H::COMMENT);
    }
}

/// A Git commit message: the subject, comment lines and trailers.
fn commit(src: &str, emit: &mut Emit) {
    if src.starts_with('#') {
        emit(0..src.len(), H::COMMENT);
        return;
    }
    // `Signed-off-by: Name <mail>`
    if let Some(colon) = src.find(": ")
        && colon > 2
        && src[..colon].chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && src.chars().next().is_some_and(char::is_uppercase)
        && src[..colon].contains('-')
    {
        emit(0..colon, H::PROPERTY);
        emit(colon..colon + 1, H::PUNCTUATION);
        if let Some(open) = src.find('<')
            && src.ends_with('>')
        {
            emit(open..src.len(), H::STRING);
        }
        return;
    }
    // A conventional subject: `type(scope)!: summary`.
    if let Some(colon) = src.find(": ")
        && colon < 24
        && src[..colon]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '(' | ')' | '!' | '-' | '/' | '_' | ','))
        && src.chars().next().is_some_and(char::is_lowercase)
    {
        let head = &src[..colon];
        let (kind, scope) = match head.find('(') {
            Some(open) => (&head[..open], Some(open)),
            None => (head.trim_end_matches('!'), None),
        };
        emit(0..kind.len(), H::KEYWORD);
        if let Some(open) = scope
            && let Some(close) = head.find(')')
        {
            emit(open..open + 1, H::PUNCTUATION);
            emit(open + 1..close, H::VARIABLE_PARAMETER);
            emit(close..close + 1, H::PUNCTUATION);
        }
        if head.ends_with('!') {
            emit(colon - 1..colon, H::OPERATOR);
        }
        emit(colon..colon + 1, H::PUNCTUATION);
        return;
    }
    // Issue references.
    let mut at = 0;
    while let Some(found) = src[at..].find('#') {
        let start = at + found;
        let digits = src[start + 1..].chars().take_while(char::is_ascii_digit).count();
        if digits > 0 {
            emit(start..start + 1 + digits, H::NUMBER);
        }
        at = start + 1 + digits;
    }
}

/// A `.gitignore` list.
fn ignore(src: &str, emit: &mut Emit) {
    let lead = indent(src);
    let body = &src[lead..];
    if body.starts_with('#') {
        emit(lead..src.len(), H::COMMENT);
        return;
    }
    let mut at = lead;
    if body.starts_with('!') {
        emit(at..at + 1, H::OPERATOR);
        at += 1;
    }
    while at < src.len() {
        let rest = &src[at..];
        let c = rest.chars().next().unwrap_or(' ');
        match c {
            '*' | '?' => {
                let len = rest.find(|ch| ch != c).unwrap_or(rest.len());
                emit(at..at + len, H::OPERATOR);
                at += len;
            }
            '/' => {
                emit(at..at + 1, H::PUNCTUATION);
                at += 1;
            }
            '[' => match rest.find(']') {
                Some(end) => {
                    emit(at..at + end + 1, H::STRING_REGEX);
                    at += end + 1;
                }
                None => at += 1,
            },
            '\\' => {
                let len = 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                emit(at..at + len, H::STRING_ESCAPE);
                at += len;
            }
            _ => {
                let len = rest
                    .find(['*', '?', '/', '[', '\\'])
                    .unwrap_or(rest.len())
                    .max(c.len_utf8());
                if src[..at].ends_with('/') || at == lead || src[at + len..].starts_with('/') {
                    let is_dir = src[at + len..].starts_with('/');
                    emit(at..at + len, if is_dir { H::TYPE } else { H::STRING });
                }
                at += len;
            }
        }
    }
}

/// A `.gitattributes` line: a pattern and its attributes.
fn attributes(src: &str, emit: &mut Emit) {
    let lead = indent(src);
    let body = &src[lead..];
    if body.is_empty() {
        return;
    }
    if body.starts_with('#') {
        emit(lead..src.len(), H::COMMENT);
        return;
    }
    let pattern = body.find(char::is_whitespace).unwrap_or(body.len());
    let mut at = lead;
    let end = lead + pattern;
    while at < end {
        let rest = &src[at..end];
        let c = rest.chars().next().unwrap_or(' ');
        if matches!(c, '*' | '?') {
            emit(at..at + 1, H::OPERATOR);
            at += 1;
        } else if c == '/' {
            emit(at..at + 1, H::PUNCTUATION);
            at += 1;
        } else {
            let len = rest.find(['*', '?', '/']).unwrap_or(rest.len());
            emit(at..at + len, H::STRING);
            at += len;
        }
    }
    let mut at = end;
    while at < src.len() {
        let rest = &src[at..];
        let c = rest.chars().next().unwrap_or(' ');
        if c.is_whitespace() {
            at += c.len_utf8();
            continue;
        }
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..len];
        let (sign, name) = match word.chars().next() {
            Some(s @ ('-' | '!')) => (Some(s), &word[1..]),
            _ => (None, word),
        };
        if sign.is_some() {
            emit(at..at + 1, H::OPERATOR);
        }
        let name_at = at + usize::from(sign.is_some());
        match name.find('=') {
            Some(eq) => {
                emit(name_at..name_at + eq, H::ATTRIBUTE);
                emit(name_at + eq..name_at + eq + 1, H::OPERATOR);
                emit(name_at + eq + 1..at + len, H::CONSTANT);
            }
            None => emit(name_at..at + len, H::ATTRIBUTE),
        }
        at += len;
    }
}
