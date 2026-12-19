//! HTML, XML, Vue and Svelte: tags, attributes, entities, and the script and
//! style they embed.
use super::code::{self, Emit};
use super::rules::{Inner, Outer, Rules, State, builtin};
use super::style;
use crate::domain::language::Family;
use crate::features::highlighting::HighlightId as H;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tag {
    embedded: Option<Embedded>,
    value: Option<Attribute>,
    has_lang: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Embedded {
    tag: &'static str,
    language: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attribute {
    Text,
    Expression,
    Lang,
    Mime,
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')
}

pub(super) fn line(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    let mut at = 0;
    while at < src.len() {
        at = match st.outer {
            Outer::Comment => comment(src, at, st, emit),
            Outer::Tag(open) => tag(src, at, open, rules, st, emit),
            Outer::Embedded(block) => embedded(src, at, block, st, emit),
            Outer::Cdata => cdata(src, at, st, emit),
            Outer::Doctype { subset } => doctype(src, at, subset, st, emit),
            _ => text(src, at, rules, st, emit),
        };
    }
}

fn comment(src: &str, at: usize, st: &mut State, emit: &mut Emit) -> usize {
    match src[at..].find("-->") {
        Some(end) => {
            st.outer = Outer::Plain;
            emit(at..at + end + 3, H::COMMENT);
            at + end + 3
        }
        None => {
            emit(at..src.len(), H::COMMENT);
            src.len()
        }
    }
}

/// Content between tags: the next tag, entity or template expression.
fn text(src: &str, at: usize, rules: &Rules, st: &mut State, emit: &mut Emit) -> usize {
    let rest = &src[at..];
    let template = match rules.family {
        Family::Vue => Some("{{"),
        Family::Svelte => Some("{"),
        _ => None,
    };
    let next = rest
        .char_indices()
        .find(|(i, c)| {
            *c == '<' || *c == '&' || template.is_some_and(|t| rest[*i..].starts_with(t))
        })
        .map_or(rest.len(), |(i, _)| i);
    if next > 0 {
        return at + next;
    }
    if let Some(body) = rest.strip_prefix("<!--") {
        st.outer = Outer::Comment;
        let end = body.find("-->");
        return match end {
            Some(e) => {
                st.outer = Outer::Plain;
                emit(at..at + 4 + e + 3, H::COMMENT);
                at + 4 + e + 3
            }
            None => {
                emit(at..src.len(), H::COMMENT);
                src.len()
            }
        };
    }
    if rest.starts_with("<![CDATA[") {
        emit(at..at + 9, H::KEYWORD);
        st.outer = Outer::Cdata;
        return at + 9;
    }
    if rest.starts_with('&') {
        if let Some(len) = entity_len(rest) {
            emit(at..at + len, H::STRING_ESCAPE);
            return at + len;
        }
        return at + 1;
    }
    if rest.starts_with('<') {
        return open_tag(src, at, rules, st, emit);
    }
    // A template expression.
    let (open, close) = if rest.starts_with("{{") {
        (2, "}}")
    } else {
        (1, "}")
    };
    let Some(end) = expression_end(&rest[open..], close) else {
        return at + open;
    };
    let body = &rest[open..open + end];
    emit(at..at + open, H::OPERATOR);
    let mut inner_at = at + open;
    let mut inner = body;
    if open == 1
        && let Some(marker) = body
            .chars()
            .next()
            .filter(|c| matches!(c, '#' | '/' | ':' | '@'))
    {
        let len = body[1..]
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(body.len() - 1);
        emit(at + 1..at + 2 + len, H::KEYWORD);
        let _ = marker;
        inner_at += 1 + len;
        inner = &body[1 + len..];
    }
    if let Some(js) = builtin("javascript") {
        code::run(inner, inner_at, &js, &mut State::default(), emit);
    }
    emit(at + open + end..at + open + end + close.len(), H::OPERATOR);
    at + open + end + close.len()
}

fn entity_len(rest: &str) -> Option<usize> {
    let body = rest.strip_prefix('&')?;
    let len = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
        .unwrap_or(body.len());
    (len > 0 && body[len..].starts_with(';')).then_some(len + 2)
}

fn attribute_text(text: &str, base: usize, emit: &mut Emit) {
    let mut start = 0;
    let mut rest = text;
    while let Some(offset) = rest.find('&') {
        let at = text.len() - rest.len() + offset;
        if let Some(len) = entity_len(&text[at..]) {
            if start < at {
                emit(base + start..base + at, H::STRING);
            }
            emit(base + at..base + at + len, H::STRING_ESCAPE);
            start = at + len;
            rest = &text[start..];
        } else {
            rest = &text[at + 1..];
        }
    }
    if start < text.len() {
        emit(base + start..base + text.len(), H::STRING);
    }
}

/// Closing template delimiter outside a nested object or quoted value.
fn expression_end(body: &str, close: &str) -> Option<usize> {
    let mut depth = 0;
    let mut quote = None;
    let mut chars = body.char_indices();
    while let Some((at, ch)) = chars.next() {
        if let Some(current) = quote {
            if ch == '\\' {
                chars.next();
            } else if ch == current {
                quote = None;
            }
        } else if matches!(ch, '\'' | '"' | '`') {
            quote = Some(ch);
        } else if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            if depth > 0 {
                depth -= 1;
            } else if body[at..].starts_with(close) {
                return Some(at);
            }
        }
    }
    None
}

fn cdata(src: &str, at: usize, st: &mut State, emit: &mut Emit) -> usize {
    if let Some(end) = src[at..].find("]]>") {
        let close = at + end;
        emit(close..close + 3, H::PUNCTUATION);
        st.outer = Outer::Plain;
        close + 3
    } else {
        src.len()
    }
}

/// `<!DOCTYPE` can hold declarations whose own `>` leaves the subset open.
fn doctype(src: &str, at: usize, subset: bool, st: &mut State, emit: &mut Emit) -> usize {
    let rest = &src[at..];
    if matches!(st.inner, Inner::Comment { .. }) || rest.starts_with("<!--") {
        let skip = if matches!(st.inner, Inner::Comment { .. }) {
            0
        } else {
            4
        };
        if let Some(end) = rest[skip..].find("-->") {
            let end = at + skip + end + 3;
            emit(at..end, H::COMMENT);
            st.inner = Inner::Normal;
            return end;
        }
        emit(at..src.len(), H::COMMENT);
        st.inner = Inner::Comment {
            depth: 1,
            doc: false,
        };
        return src.len();
    }
    if let Inner::Str { quote, .. } = st.inner {
        return quoted_value(src, at, 0, quote, st, emit).0;
    }
    if let Some(open) = rest.strip_prefix("<!")
        && subset
    {
        let len = open.find(|c: char| !is_name(c)).unwrap_or(open.len());
        emit(at..at + 2, H::PUNCTUATION);
        emit(at + 2..at + 2 + len, H::KEYWORD);
        return at + 2 + len;
    }
    let c = rest.chars().next().expect("inside the document");
    if matches!(c, '"' | '\'') {
        return quoted_value(src, at, 1, c, st, emit).0;
    }
    match c {
        '[' | ']' => {
            st.outer = Outer::Doctype { subset: c == '[' };
            emit(at..at + 1, H::PUNCTUATION);
        }
        '>' => {
            if !subset {
                st.outer = Outer::Plain;
            }
            emit(at..at + 1, H::PUNCTUATION);
        }
        _ => {}
    }
    at + c.len_utf8()
}

/// `<name`, `</name`, `<!DOCTYPE`, `<?xml`: the tag's opening and name.
fn open_tag(src: &str, at: usize, rules: &Rules, st: &mut State, emit: &mut Emit) -> usize {
    let rest = &src[at..];
    let (lead, special) = if rest.starts_with("<!") || rest.starts_with("<?") {
        (2, true)
    } else if rest.starts_with("</") {
        (2, false)
    } else {
        (1, false)
    };
    let name = &rest[lead..];
    let len = name.find(|c: char| !is_name(c)).unwrap_or(name.len());
    if len == 0 {
        return at + 1;
    }
    emit(at..at + lead, H::PUNCTUATION);
    let word = &name[..len];
    let class = if special { H::KEYWORD } else { H::TAG };
    emit(at + lead..at + lead + len, class);
    if rest.starts_with("<!") && word.eq_ignore_ascii_case("doctype") {
        st.outer = Outer::Doctype { subset: false };
    } else {
        let embedded = if rules.family == Family::Xml || lead != 1 {
            None
        } else if word.eq_ignore_ascii_case("script") {
            Some(Embedded {
                tag: "script",
                language: Some("javascript"),
            })
        } else if word.eq_ignore_ascii_case("style") {
            Some(Embedded {
                tag: "style",
                language: Some("css"),
            })
        } else {
            None
        };
        st.outer = Outer::Tag(Tag {
            embedded,
            value: None,
            has_lang: false,
        });
    }
    at + lead + len
}

fn quoted_value<'a>(
    src: &'a str,
    at: usize,
    lead: usize,
    quote: char,
    st: &mut State,
    emit: &mut Emit,
) -> (usize, Option<&'a str>) {
    let start = at + lead;
    if let Some(end) = src[start..].find(quote) {
        let end = start + end;
        attribute_text(&src[at..=end], at, emit);
        st.inner = Inner::Normal;
        (end + 1, Some(&src[start..end]))
    } else {
        attribute_text(&src[at..], at, emit);
        st.inner = Inner::Str {
            quote,
            triple: false,
            interpolate: false,
        };
        (src.len(), None)
    }
}

fn select_language(open: &mut Tag, attribute: Attribute, value: &str) {
    let Some(block) = open.embedded.as_mut() else {
        return;
    };
    let value = value.trim().to_ascii_lowercase();
    if attribute == Attribute::Lang {
        block.language = match (block.tag, value.as_str()) {
            ("script", "ts" | "tsx" | "typescript") => Some("typescript"),
            ("script", "js" | "jsx" | "javascript") => Some("javascript"),
            ("style", "css") => Some("css"),
            ("style", "scss") => Some("scss"),
            ("style", "less") => Some("less"),
            _ => None,
        };
        open.has_lang = true;
    } else if attribute == Attribute::Mime && !open.has_lang {
        let mime = value.split(';').next().unwrap_or("").trim();
        block.language = match (block.tag, mime) {
            (
                "script",
                ""
                | "module"
                | "text/javascript"
                | "application/javascript"
                | "text/ecmascript"
                | "application/ecmascript",
            ) => Some("javascript"),
            ("script", "application/json" | "importmap" | "speculationrules") => Some("json"),
            ("script", json) if json.starts_with("application/") && json.ends_with("+json") => {
                Some("json")
            }
            ("style", "" | "text/css") => Some("css"),
            _ => None,
        };
    }
}

/// Attributes up to the tag's `>`.
fn tag(
    src: &str,
    at: usize,
    mut open: Tag,
    rules: &Rules,
    st: &mut State,
    emit: &mut Emit,
) -> usize {
    // An attribute value that began on an earlier line.
    if let Inner::Str { quote, .. } = st.inner {
        let (end, value) = quoted_value(src, at, 0, quote, st, emit);
        if let Some(value) = value
            && let Some(attribute) = open.value.take()
        {
            select_language(&mut open, attribute, value);
        } else if value.is_none() && !src[at..].trim().is_empty() {
            open.value = None;
        }
        st.outer = Outer::Tag(open);
        return end;
    }
    let rest = &src[at..];
    let c = rest.chars().next().unwrap_or(' ');
    if c.is_whitespace() {
        return at + c.len_utf8();
    }
    if c == '>' || rest.starts_with("/>") || rest.starts_with("?>") {
        let len = if c == '>' { 1 } else { 2 };
        emit(at..at + len, H::PUNCTUATION);
        st.outer = if c == '>' {
            open.embedded.map_or(Outer::Plain, Outer::Embedded)
        } else {
            Outer::Plain
        };
        st.inner = Inner::Normal;
        return at + len;
    }
    if c == '{' && matches!(rules.family, Family::Svelte) {
        if let Some(end) = expression_end(&rest[1..], "}") {
            let end = end + 1;
            emit(at..at + 1, H::OPERATOR);
            if let Some(js) = builtin("javascript") {
                code::run(&rest[1..end], at + 1, &js, &mut State::default(), emit);
            }
            emit(at + end..at + end + 1, H::OPERATOR);
            open.value = None;
            st.outer = Outer::Tag(open);
            return at + end + 1;
        }
    }
    if let Some(attribute) = open.value.take() {
        if matches!(c, '"' | '\'') {
            if attribute == Attribute::Expression
                && let Some(end) = rest[1..].find(c)
                && let Some(js) = builtin("javascript")
            {
                let close = at + end + 1;
                emit(at..at + 1, H::STRING);
                code::run(
                    &src[at + 1..close],
                    at + 1,
                    &js,
                    &mut State::default(),
                    emit,
                );
                emit(close..close + 1, H::STRING);
                st.outer = Outer::Tag(open);
                return close + 1;
            }
            let (end, value) = quoted_value(src, at, 1, c, st, emit);
            if let Some(value) = value {
                select_language(&mut open, attribute, value);
            } else if rest[1..].trim().is_empty() {
                open.value = Some(attribute);
            }
            st.outer = Outer::Tag(open);
            return end;
        }
        let len = rest
            .find(|ch: char| ch.is_whitespace() || ch == '>')
            .unwrap_or(rest.len());
        select_language(&mut open, attribute, &rest[..len]);
        attribute_text(&rest[..len], at, emit);
        st.outer = Outer::Tag(open);
        return at + len;
    }
    if c == '=' {
        emit(at..at + 1, H::OPERATOR);
        return at + 1;
    }
    if matches!(c, '"' | '\'') {
        return quoted_value(src, at, 1, c, st, emit).0;
    }
    let len = rest
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '=' | '>' | '"' | '\'' | '/'))
        .unwrap_or(rest.len())
        .max(c.len_utf8());
    let name = &rest[..len];
    let after = rest[len..].trim_start();
    if !after.starts_with('=') {
        emit(
            at..at + len,
            if name.starts_with('/') {
                H::PUNCTUATION
            } else {
                H::ATTRIBUTE
            },
        );
        return at + len;
    }
    // A name with a value; directive values are code.
    emit(at..at + len, H::ATTRIBUTE);
    let directive = matches!(rules.family, Family::Vue | Family::Svelte)
        && (name.starts_with(['@', ':', '#']) || name.starts_with("v-") || name.contains(':'));
    open.value = Some(if directive {
        Attribute::Expression
    } else if matches!(rules.family, Family::Vue | Family::Svelte)
        && name.eq_ignore_ascii_case("lang")
    {
        Attribute::Lang
    } else if name.eq_ignore_ascii_case("type") {
        Attribute::Mime
    } else {
        Attribute::Text
    });
    st.outer = Outer::Tag(open);
    let eq = rest.len() - after.len();
    emit(at + eq..at + eq + 1, H::OPERATOR);
    at + eq + 1
}

/// Script or style content up to its closing tag.
fn embedded(src: &str, at: usize, block: Embedded, st: &mut State, emit: &mut Emit) -> usize {
    let rest = &src[at..];
    let end = rest
        .match_indices("</")
        .find(|(offset, _)| {
            let name = &rest[offset + 2..];
            name.get(..block.tag.len())
                .is_some_and(|part| part.eq_ignore_ascii_case(block.tag))
                && name[block.tag.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_whitespace() || matches!(c, '>' | '/'))
        })
        .map_or(rest.len(), |(offset, _)| offset);
    let body = &rest[..end];
    if !body.is_empty()
        && let Some(inner) = block.language.and_then(builtin)
    {
        if block.tag == "script" {
            code::run(body, at, &inner, st, emit);
        } else {
            style::run(body, at, &inner, st, emit);
        }
    }
    if end < rest.len() {
        *st = State::default();
    }
    at + end
}
