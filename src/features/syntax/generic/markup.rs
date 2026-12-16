//! HTML, XML, Vue and Svelte: tags, attributes, entities, and the script and
//! style they embed.
use super::code::{self, Emit};
use super::rules::{Inner, Outer, Rules, State, builtin};
use super::style;
use crate::domain::language::Family;
use crate::features::highlighting::HighlightId as H;

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.')
}

pub(super) fn line(src: &str, rules: &Rules, st: &mut State, emit: &mut Emit) {
    let mut at = 0;
    while at < src.len() {
        at = match st.outer {
            Outer::Comment => comment(src, at, st, emit),
            Outer::Tag(kind) => tag(src, at, kind, rules, st, emit),
            Outer::Script => embedded(src, at, "script", rules, st, emit),
            Outer::Style => embedded(src, at, "style", rules, st, emit),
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
            *c == '<'
                || *c == '&'
                || template.is_some_and(|t| rest[*i..].starts_with(t))
        })
        .map_or(rest.len(), |(i, _)| i);
    if next > 0 {
        return at + next;
    }
    if rest.starts_with("<!--") {
        st.outer = Outer::Comment;
        let end = rest[4..].find("-->");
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
        let end = rest.find("]]>").map_or(rest.len(), |e| e + 3);
        emit(at..at + 9, H::KEYWORD);
        emit(at + 9..at + end, H::STRING);
        return at + end;
    }
    if rest.starts_with('&') {
        let len = rest[1..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .unwrap_or(rest.len() - 1);
        if len > 0 && rest[1 + len..].starts_with(';') {
            emit(at..at + len + 2, H::STRING_ESCAPE);
            return at + len + 2;
        }
        return at + 1;
    }
    if rest.starts_with('<') {
        return open_tag(src, at, rules, st, emit);
    }
    // A template expression.
    let (open, close) = if rest.starts_with("{{") { (2, "}}") } else { (1, "}") };
    let Some(end) = rest[open..].find(close) else {
        return at + open;
    };
    let body = &rest[open..open + end];
    emit(at..at + open, H::OPERATOR);
    let mut inner_at = at + open;
    let mut inner = body;
    if open == 1
        && let Some(marker) = body.chars().next().filter(|c| matches!(c, '#' | '/' | ':' | '@'))
    {
        let len = body[1..].find(|c: char| !c.is_alphanumeric()).unwrap_or(body.len() - 1);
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
    let kind = if rules.family != Family::Xml && !rest.starts_with("</") {
        match word.to_ascii_lowercase().as_str() {
            "script" => 1,
            "style" => 2,
            _ => 0,
        }
    } else {
        0
    };
    let class = if special { H::KEYWORD } else { H::TAG };
    emit(at + lead..at + lead + len, class);
    st.outer = Outer::Tag(kind);
    at + lead + len
}

/// Attributes up to the tag's `>`.
fn tag(src: &str, at: usize, kind: u8, rules: &Rules, st: &mut State, emit: &mut Emit) -> usize {
    // An attribute value that began on an earlier line.
    if let Inner::Str { quote, .. } = st.inner {
        return match src[at..].find(quote) {
            Some(end) => {
                st.inner = Inner::Normal;
                emit(at..at + end + 1, H::STRING);
                at + end + 1
            }
            None => {
                emit(at..src.len(), H::STRING);
                src.len()
            }
        };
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
            match kind {
                1 => Outer::Script,
                2 => Outer::Style,
                _ => Outer::Plain,
            }
        } else {
            Outer::Plain
        };
        st.inner = Inner::Normal;
        return at + len;
    }
    if c == '=' {
        emit(at..at + 1, H::OPERATOR);
        return at + 1;
    }
    if c == '"' || c == '\'' {
        return match rest[1..].find(c) {
            Some(end) => {
                emit(at..at + end + 2, H::STRING);
                at + end + 2
            }
            None => {
                emit(at..src.len(), H::STRING);
                st.inner = Inner::Str {
                    quote: c,
                    triple: false,
                    interpolate: false,
                };
                src.len()
            }
        };
    }
    if c == '{' && matches!(rules.family, Family::Svelte) {
        if let Some(end) = rest.find('}') {
            emit(at..at + 1, H::OPERATOR);
            if let Some(js) = builtin("javascript") {
                code::run(&rest[1..end], at + 1, &js, &mut State::default(), emit);
            }
            emit(at + end..at + end + 1, H::OPERATOR);
            return at + end + 1;
        }
    }
    let len = rest
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '=' | '>' | '"' | '\'' | '/'))
        .unwrap_or(rest.len())
        .max(c.len_utf8());
    let name = &rest[..len];
    let after = rest[len..].trim_start();
    if !after.starts_with('=') {
        emit(at..at + len, if name.starts_with('/') { H::PUNCTUATION } else { H::ATTRIBUTE });
        return at + len;
    }
    // A name with a value; directive values are code.
    emit(at..at + len, H::ATTRIBUTE);
    let directive = matches!(rules.family, Family::Vue | Family::Svelte)
        && (name.starts_with(['@', ':', '#']) || name.starts_with("v-") || name.contains(':'));
    let eq = rest.len() - after.len();
    emit(at + eq..at + eq + 1, H::OPERATOR);
    let value = &after[1..];
    let skipped = value.len() - value.trim_start().len();
    let value_at = at + eq + 1 + skipped;
    let value = value.trim_start();
    let quote = value.chars().next().filter(|q| *q == '"' || *q == '\'');
    if directive
        && let Some(q) = quote
        && let Some(end) = value[1..].find(q)
        && let Some(js) = builtin("javascript")
    {
        emit(value_at..value_at + 1, H::STRING);
        code::run(&value[1..1 + end], value_at + 1, &js, &mut State::default(), emit);
        emit(value_at + 1 + end..value_at + 2 + end, H::STRING);
        return value_at + 2 + end;
    }
    value_at.min(src.len())
}

/// Script or style content up to its closing tag.
fn embedded(src: &str, at: usize, tag: &str, rules: &Rules, st: &mut State, emit: &mut Emit) -> usize {
    let _ = rules;
    let rest = &src[at..];
    let close = format!("</{tag}");
    let end = rest
        .to_ascii_lowercase()
        .find(&close)
        .unwrap_or(rest.len());
    let body = &rest[..end];
    if !body.is_empty() {
        let language = if tag == "script" { "javascript" } else { "css" };
        if let Some(inner) = builtin(language) {
            if tag == "script" {
                code::run(body, at, &inner, st, emit);
            } else {
                style::run(body, at, &inner, st, emit);
            }
        }
    }
    if end < rest.len() {
        st.outer = Outer::Plain;
        st.inner = Inner::Normal;
        st.depth = 0;
        st.kinds = 0;
        st.params = 0;
    }
    at + end
}
