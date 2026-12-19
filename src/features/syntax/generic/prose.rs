//! Text with its own conventions: Markdown, reStructuredText, diffs, commit
//! messages and the pattern lists of `.gitignore` and `.gitattributes`.
use super::code::{self, Emit};
use super::rules::{Inner, Outer, Rules, State, builtin_at, builtin_index};
use crate::domain::language::Family;
use crate::features::highlighting::HighlightId as H;

pub(super) fn line(src: &str, next: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    match rules.family {
        Family::Markdown => markdown(src, next, st, emit),
        Family::Rst => rst(src, next, st, emit),
        Family::Diff => diff(src, st, emit),
        Family::Commit => commit(src, emit),
        Family::Ignore => ignore(src, emit),
        Family::Attributes => attributes(src, emit),
        Family::Latex => latex(src, rules, st, emit),
        Family::Typst => typst(src, rules, st, emit),
        _ => {}
    }
}

fn indent(src: &str) -> usize {
    src.len() - src.trim_start().len()
}

fn markdown(src: &str, next: &str, st: &mut State, emit: &mut Emit) {
    let lead = indent(src);
    let body = &src[lead..];
    if fenced_line(src, st, emit) {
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
        start_embedded(
            st,
            Outer::Fence {
                ch: '-',
                len: 3,
                lang: embedded_language("yaml"),
            },
        );
        return;
    }
    if body.is_empty() {
        return;
    }
    // Fenced code.
    let fence = body.chars().next().filter(|c| *c == '`' || *c == '~');
    if let Some(ch) = fence {
        if open_fence(src, ch, st, emit) {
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
        && (marks.chars().all(|c| c == '-')
            || marks.chars().all(|c| c == '*')
            || marks.chars().all(|c| c == '_'));
    let underline = |text: &str| {
        let t = text.trim();
        t.len() >= 2 && (t.chars().all(|c| c == '=') || t.chars().all(|c| c == '-'))
    };
    if rule
        || underline(src) && !body.starts_with(['-', '*'])
        || (underline(src) && marks.chars().all(|c| c == '='))
    {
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
        (digits > 0
            && digits < 10
            && rest[digits..].starts_with(['.', ')'])
            && rest[digits + 1..].starts_with(' '))
        .then_some(digits + 1)
    };
    if let Some(len) = marker {
        emit(at..at + len, H::OPERATOR);
        at += len;
        at += src[at..].len() - src[at..].trim_start().len();
        let task = &src[at..];
        if task.starts_with("[ ]") || task.starts_with("[x]") || task.starts_with("[X]") {
            emit(at..at + 1, H::PUNCTUATION);
            emit(
                at + 1..at + 2,
                if task.as_bytes()[1] == b' ' {
                    H::PUNCTUATION
                } else {
                    H::CONSTANT_BUILTIN
                },
            );
            emit(at + 2..at + 3, H::PUNCTUATION);
            at += 3;
        }
    }
    inline(src, at, emit);
}

fn embedded_language(name: &str) -> u16 {
    builtin_index(name.trim()).map_or(0, |i| i + 1)
}

fn start_embedded(st: &mut State, outer: Outer) {
    *st = State {
        outer,
        ..State::default()
    };
}

fn open_fence(src: &str, ch: char, st: &mut State, emit: &mut Emit) -> bool {
    let lead = indent(src);
    let body = &src[lead..];
    let run = body.chars().take_while(|c| *c == ch).count();
    if run < 3 {
        return false;
    }
    let suffix = &body[run..];
    let info = suffix.trim_start();
    if ch == '`' && info.contains('`') {
        return false;
    }
    let word = info
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '+' | '-' | '#' | '_')))
        .next()
        .unwrap_or("");
    let at = lead + run + suffix.len() - info.len();
    emit(lead..lead + run, H::PUNCTUATION);
    if !word.is_empty() {
        emit(at..at + word.len(), H::TYPE);
    }
    start_embedded(
        st,
        Outer::Fence {
            ch,
            len: run.min(255) as u8,
            lang: embedded_language(word),
        },
    );
    true
}

fn fenced_line(src: &str, st: &mut State, emit: &mut Emit) -> bool {
    let Outer::Fence { ch, len, lang } = st.outer else {
        return false;
    };
    let lead = indent(src);
    let body = &src[lead..];
    let run = body.chars().take_while(|c| *c == ch).count();
    if run >= len as usize && body[run..].trim().is_empty() {
        emit(lead..lead + run, H::PUNCTUATION);
        *st = State::default();
    } else {
        embedded_line(src, 0, lang, st, emit);
    }
    true
}

fn embedded_line(src: &str, base: usize, lang: u16, st: &mut State, emit: &mut Emit) {
    let Some(rules) = lang.checked_sub(1).and_then(builtin_at) else {
        return;
    };
    let mut shifted = |r: std::ops::Range<usize>, c| emit(r.start + base..r.end + base, c);
    let emit = &mut shifted;
    match rules.family {
        Family::Css | Family::Scss | Family::Less => super::style::run(src, 0, &rules, st, emit),
        Family::Html | Family::Xml | Family::Vue | Family::Svelte => {
            std::mem::swap(&mut st.outer, &mut st.embedded_outer);
            super::markup::line(src, &rules, st, emit);
            std::mem::swap(&mut st.outer, &mut st.embedded_outer);
        }
        // The enclosing fence owns `outer`; use only the lexical scanner for
        // embedded TeX and Typst, as for other code.
        Family::Code | Family::Latex | Family::Typst => code::run(src, 0, &rules, st, emit),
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
                let word_before = src[..at]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric);
                if (c == '_' && word_before) || rest[run..].starts_with(' ') && run < 3 && c != '~'
                {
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
                    if let Some(reference) = after.strip_prefix('[')
                        && let Some(end) = reference.find(']')
                    {
                        let label = at + close + 2;
                        emit(at..at + 1, H::PUNCTUATION);
                        emit(at + 1..at + close, H::FUNCTION);
                        emit(at + close..label, H::PUNCTUATION);
                        emit(label..label + end, H::FUNCTION);
                        emit(label + end..label + end + 1, H::PUNCTUATION);
                        at = label + end + 1;
                        continue;
                    }
                    if after.starts_with(' ') || after.is_empty() {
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
                let separator = len >= 3 && src[at + len..].trim_start().starts_with(['|'])
                    || src[..at].trim_end().ends_with('|') && len >= 3;
                if separator {
                    emit(at..at + len, H::PUNCTUATION);
                }
                at += len;
            }
            _ => at += c.len_utf8(),
        }
    }
}

fn typst(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    if fenced_line(src, st, emit) || st.inner == Inner::Normal && open_fence(src, '`', st, emit) {
        return;
    }
    code::run(src, 0, rules, st, emit);
}

/// A TeX argument bounded by braces or brackets, with escaped delimiters.
fn tex_argument(text: &str, open: char, close: char) -> Option<(usize, usize)> {
    let start = indent(text);
    let body = text[start..].strip_prefix(open)?;
    let mut depth = 1;
    let mut escaped = false;
    for (i, c) in body.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        if c == '\\' {
            escaped = true;
        } else if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some((start + 1, start + 1 + i));
            }
        }
    }
    None
}

fn latex(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    let body = src.trim_start();
    if let Outer::LatexCode { minted, lang } = st.outer {
        let close = if minted {
            "\\end{minted}"
        } else {
            "\\end{lstlisting}"
        };
        if body.starts_with(close) {
            *st = State::default();
        } else {
            embedded_line(src, 0, lang, st, emit);
            return;
        }
    }
    if st.inner == Inner::Normal {
        if let Some(rest) = body.strip_prefix("\\begin{lstlisting}") {
            let lang = tex_argument(rest, '[', ']')
                .map(|(start, end)| &rest[start..end])
                .and_then(|options| {
                    options.split(',').find_map(|option| {
                        let (key, value) = option.split_once('=')?;
                        (key.trim() == "language").then_some(value.trim().trim_matches(['{', '}']))
                    })
                })
                .map_or(0, embedded_language);
            code::run(src, 0, rules, st, emit);
            start_embedded(
                st,
                Outer::LatexCode {
                    minted: false,
                    lang,
                },
            );
            return;
        }
        if let Some(rest) = body.strip_prefix("\\begin{minted}") {
            let args = tex_argument(rest, '[', ']').map_or(rest, |(_, end)| &rest[end + 1..]);
            let lang = tex_argument(args, '{', '}')
                .map_or(0, |(start, end)| embedded_language(&args[start..end]));
            code::run(src, 0, rules, st, emit);
            start_embedded(st, Outer::LatexCode { minted: true, lang });
            return;
        }
        if let Some(rest) = body.strip_prefix("\\usepackage")
            && let Some((_, options)) = tex_argument(rest, '[', ']')
            && let Some((start, end)) = tex_argument(&rest[options + 1..], '{', '}')
        {
            let base = src.len() - rest.len() + options + 1;
            code::run(&src[..base + start], 0, rules, st, emit);
            let mut at = base + start;
            for name in src[at..base + end].split(',') {
                let begin = at + indent(name);
                emit(begin..begin + name.trim().len(), H::MODULE);
                at += name.len() + 1;
            }
            code::run(&src[base + end..], base + end, rules, st, emit);
            return;
        }
    }
    code::run(src, 0, rules, st, emit);
}

/// reStructuredText.
fn rst(src: &str, next: &str, st: &mut State, emit: &mut Emit) {
    let lead = src
        .bytes()
        .take_while(|c| matches!(c, b' ' | b'\t'))
        .count();
    let body = &src[lead..];
    match st.outer {
        Outer::RstComment(base) => {
            if body.is_empty() || lead > base as usize {
                emit(lead..src.len(), H::COMMENT);
                return;
            }
            *st = State::default();
        }
        Outer::RstDirective {
            indent,
            lang,
            options,
            content,
        } => {
            if body.is_empty() {
                st.outer = Outer::RstDirective {
                    indent,
                    lang,
                    options: false,
                    content,
                };
                if content > 0 {
                    embedded_line(src, 0, lang, st, emit);
                }
                return;
            }
            if lead <= indent as usize || content > 0 && lead < content as usize {
                *st = State::default();
            } else if !options || !body.starts_with(':') {
                let content = if content == 0 { lead as u16 } else { content };
                st.outer = Outer::RstDirective {
                    indent,
                    lang,
                    options: false,
                    content,
                };
                let base = content as usize;
                embedded_line(&src[base..], base, lang, st, emit);
                return;
            }
        }
        _ => {}
    }
    if body.is_empty() {
        return;
    }
    let adornment = |t: &str| {
        let t = t.trim_end();
        t.len() >= 3
            && t.chars().next().is_some_and(|c| c.is_ascii_punctuation())
            && t.chars().all(|c| t.starts_with(c))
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
        // `.. directive:: argument`, `.. |substitution| replace:: text` and targets.
        let substitution = rest
            .strip_prefix('|')
            .and_then(|label| label.find('|'))
            .map_or(0, |i| i + 2);
        let directive = rest[substitution..].trim_start();
        let start = lead + 3 + rest.len() - directive.len();
        if let Some((name, argument)) = directive.split_once("::")
            && !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        {
            emit(lead..lead + 2, H::PUNCTUATION);
            if substitution > 0 {
                emit(lead + 3..lead + 3 + substitution, H::CONSTANT);
            }
            let separator = start + name.len();
            emit(start..separator, H::FUNCTION_MACRO);
            emit(separator..separator + 2, H::PUNCTUATION);
            if matches!(name, "code" | "code-block" | "sourcecode") {
                let word = argument.split_whitespace().next().unwrap_or("");
                let lang = embedded_language(word);
                let at = separator + 2 + indent(argument);
                if !word.is_empty() {
                    emit(at..at + word.len(), H::TYPE);
                }
                start_embedded(
                    st,
                    Outer::RstDirective {
                        indent: lead as u16,
                        lang,
                        options: true,
                        content: 0,
                    },
                );
            } else {
                inline_rst(src, separator + 2, emit);
            }
        } else if rest.starts_with('_') || rest.starts_with('[') {
            emit(lead..src.trim_end().len(), H::TYPE);
        } else {
            emit(lead..src.len(), H::COMMENT);
            st.outer = Outer::RstComment(lead as u16);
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
    } else {
        let count = if body.starts_with('#') {
            1
        } else {
            body.bytes().take_while(u8::is_ascii_digit).count()
        };
        if count > 0 && body[count..].starts_with(['.', ')']) && body[count + 1..].starts_with(' ')
        {
            emit(at..at + count + 1, H::OPERATOR);
            at += count + 1;
        }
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
                    Some(end)
                        if rest[1..end - 1].chars().all(|ch| {
                            ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':')
                        }) && rest[end..].starts_with('`') =>
                    {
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
                if let Some(end) = rest[1..]
                    .find('|')
                    .filter(|e| *e > 0 && !rest[1..1 + e].contains(' '))
                {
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

/// A unified or context diff, which may follow a format-patch message.
fn diff(src: &str, st: &mut State, emit: &mut Emit) {
    let c = src.chars().next();
    let all = src.len();
    if all == 0 {
        return;
    }
    if let Some(header) = src.strip_prefix("From ")
        && let Some((hash, date)) = header.split_once(' ')
        && matches!(hash.len(), 40 | 64)
        && hash.bytes().all(|c| c.is_ascii_hexdigit())
        && date == "Mon Sep 17 00:00:00 2001"
    {
        st.outer = Outer::DiffPrelude;
        return;
    }
    let header = src.starts_with("diff ") || src.starts_with("Index: ");
    if st.outer == Outer::DiffPrelude {
        if !header {
            return;
        }
        st.outer = Outer::Plain;
    }
    if header {
        emit(0..all, H::FUNCTION);
    } else if src.starts_with("+++ ") || src.starts_with("--- ") {
        emit(0..4, H::PUNCTUATION);
        emit(4..all, H::FUNCTION_BUILTIN);
    } else if let Some(body) = src.strip_prefix("@@") {
        let close = body.find("@@").map(|e| e + 4);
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
        || [
            "index ",
            "new file",
            "deleted file",
            "old mode",
            "new mode",
            "similarity",
            "rename ",
            "copy ",
            "Binary files",
            "***",
        ]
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
        && src[..colon]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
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
        && src[..colon].chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '(' | ')' | '!' | '-' | '/' | '_' | ',')
        })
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
        issue_references(src, colon + 1, emit);
        return;
    }
    issue_references(src, 0, emit);
}

fn issue_references(src: &str, mut at: usize, emit: &mut Emit) {
    while let Some(found) = src[at..].find('#') {
        let start = at + found;
        let digits = src[start + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .count();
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
                let is_dir = src[at + len..].starts_with('/');
                emit(at..at + len, if is_dir { H::TYPE } else { H::STRING });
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
    if let Some(name) = src[lead..end].strip_prefix("[attr]")
        && !name.is_empty()
    {
        emit(lead..lead + 6, H::PUNCTUATION);
        emit(lead + 6..end, H::ATTRIBUTE);
        at = end;
    }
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
