//! Words of several styles flowing as one paragraph, and as much markdown as a
//! reply is written in: headings, lists, fenced code, `code` and **bold**.

use crate::chat::{self, Code};
use crate::core::{part, Behaviour, Id, Node, Ui};
use crate::kit::*;
use loog_render::{Canvas, Color, Font, Rect, Role};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Plain,
    Bold,
    Code,
    /// A source named in the sentence, drawn as a chip; its number among them.
    Chip(usize),
}

pub type Span<'a> = (&'a str, Style);

/// A piece that is not broken across lines.
struct Atom {
    span: usize,
    from: usize,
    to: usize,
    line: usize,
    x: f32,
    w: f32,
}

fn wide(ch: char) -> bool {
    ch >= '\u{2e80}'
}

/// Punctuation that stays with what comes before it.
fn closing(ch: char) -> bool {
    "，。、！？；：）」』”’》,.!?;:)]".contains(ch)
}

fn opening(ch: char) -> bool {
    "（「『“‘《([".contains(ch)
}

/// Where `text` may be broken: after spaces and around wide characters.
fn pieces(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        let Some(&(_, next)) = chars.peek() else { break };
        let may = (ch == ' ' && next != ' ') || wide(ch) || wide(next);
        if may && !closing(next) && !opening(ch) {
            out.push((from, at + ch.len_utf8()));
            from = at + ch.len_utf8();
        }
    }
    if from < text.len() {
        out.push((from, text.len()));
    }
    out
}

fn styled<R>(c: &mut Canvas<'_>, style: Style, f: impl FnOnce(&mut Canvas<'_>) -> R) -> R {
    match style {
        Style::Bold => c.font(Font::BOLD, f),
        Style::Code => c.font(Font::MONO, f),
        Style::Plain | Style::Chip(_) => f(c),
    }
}

/// Flows `spans` from `(x, y)` into lines `w` wide. Returns the height, and where
/// each chip landed with its number.
#[allow(clippy::too_many_arguments)]
pub fn flow(
    c: &mut Canvas<'_>,
    ui: &Ui,
    x: f32,
    y: f32,
    w: f32,
    size: f32,
    color: Color,
    spans: &[Span<'_>],
) -> (f32, Vec<(usize, Rect)>) {
    let t = ui.theme;
    let step = (size * 1.45).round();
    let mut atoms = Vec::new();
    let (mut pen, mut line) = (0.0, 0);
    for (i, &(text, style)) in spans.iter().enumerate() {
        let parts = match style {
            Style::Chip(_) => vec![(0, text.len())],
            _ => pieces(text),
        };
        // Code and chips stand off the words around them.
        let pad = if matches!(style, Style::Code | Style::Chip(_)) { 4.0 } else { 0.0 };
        for (n, &(from, to)) in parts.iter().enumerate() {
            let piece = &text[from..to];
            let (full, ink) = match style {
                Style::Chip(_) => {
                    let w = c.text_width(SMALL, piece) + 12.0;
                    (w + pad, w)
                }
                _ => styled(c, style, |c| {
                    let extra = if n == 0 { pad } else { 0.0 } + if n + 1 == parts.len() { pad } else { 0.0 };
                    (c.text_width(size, piece) + extra, c.text_width(size, piece.trim_end()))
                }),
            };
            let hangs = piece.chars().next().is_some_and(closing);
            if pen > 0.0 && pen + ink > w && !hangs {
                (pen, line) = (0.0, line + 1);
            }
            atoms.push(Atom { span: i, from, to, line, x: pen, w: full });
            pen += full;
        }
    }
    let mut chips = Vec::new();
    let mut at = 0;
    while at < atoms.len() {
        // A run of one style on one line is drawn in one go.
        let first = &atoms[at];
        let mut end = at + 1;
        while end < atoms.len() && atoms[end].span == first.span && atoms[end].line == first.line {
            end += 1;
        }
        let (text, style) = spans[first.span];
        let piece = text[first.from..atoms[end - 1].to].trim_end();
        // Reading from the right, the runs of a line go the other way, each
        // still written as it is.
        let run: f32 = atoms[at..end].iter().map(|a| a.w).sum();
        let left = x + if ui.rtl { (w - first.x - run).max(0.0) } else { first.x };
        let top = y + first.line as f32 * step;
        match style {
            Style::Chip(number) => {
                let r = Rect::new(left + 2.0, top + 1.0, first.w - 4.0, step - 2.0);
                c.round(r, r.h * 0.5, t.muted);
                centered(c, r, SMALL, t.muted_foreground, piece);
                chips.push((number, r));
            }
            Style::Code => styled(c, style, |c| {
                let wide = c.text_width(size, piece);
                c.round(Rect::new(left + 1.0, top, wide + 6.0, step), 4.0, t.muted);
                c.text(left + 4.0, top, size, color, piece);
            }),
            _ => styled(c, style, |c| {
                c.text(left, top, size, color, piece);
            }),
        }
        at = end;
    }
    let lines = if atoms.is_empty() { 0 } else { line + 1 };
    (lines as f32 * step, chips)
}

/// Splits `text` at `**` and backticks. A mark without its partner is kept as
/// text, so a reply reads sensibly while it is still arriving.
pub fn inline(text: &str) -> Vec<Span<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        let found = [("**", Style::Bold), ("`", Style::Code)]
            .into_iter()
            .filter_map(|(mark, style)| {
                let open = rest.find(mark)?;
                let close = rest[open + mark.len()..].find(mark)? + open + mark.len();
                (close > open + mark.len()).then_some((open, close, mark.len(), style))
            })
            .min_by_key(|f| f.0);
        let Some((open, close, mark, style)) = found else { break };
        if open > 0 {
            out.push((&rest[..open], Style::Plain));
        }
        out.push((&rest[open + mark..close], style));
        rest = &rest[close + mark..];
    }
    if !rest.is_empty() {
        out.push((rest, Style::Plain));
    }
    out
}

/// One paragraph with inline marks, read out as its plain words. Returns the
/// height.
#[allow(clippy::too_many_arguments)]
pub fn paragraph(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, w: f32, size: f32, color: Color, text: &str) -> f32 {
    let spans = inline(text);
    let (h, _) = flow(c, ui, x, y, w, size, color, &spans);
    let plain: String = spans.iter().map(|s| s.0).collect();
    ui.add(Node::new(id, Role::Text, &plain, Rect::new(x, y, w, h), Behaviour::Still));
    h
}

/// Draws `source` from `(x, y)`, `w` wide. Returns the height.
#[allow(clippy::too_many_arguments)]
pub fn markdown(c: &mut Canvas<'_>, ui: &mut Ui, id: Id, x: f32, y: f32, w: f32, source: &str) -> f32 {
    let t = ui.theme;
    let mut at = y;
    let mut lines = source.lines().enumerate();
    while let Some((n, line)) = lines.next() {
        if let Some(language) = line.strip_prefix("```") {
            let mut code = Vec::new();
            for (_, line) in lines.by_ref() {
                if line.starts_with("```") {
                    break;
                }
                code.push(line);
            }
            let title = if language.is_empty() { "Code" } else { language };
            let code = code.join("\n");
            let o = Code { title, source: &code, first_line: 0, highlight: &[], diff: false, most: 12 };
            at += chat::code_block(c, ui, part(id, 1000 + n), Rect::new(x, at, w, 0.0), o) + 8.0;
            continue;
        }
        if line.trim().is_empty() {
            at += 6.0;
            continue;
        }
        let heading = line.trim_start_matches('#');
        if heading.len() < line.len() && heading.starts_with(' ') {
            let size = if line.len() - heading.len() == 1 { 18.0 } else { 16.0 };
            let used = c.font(Font::BOLD, |c| flow(c, ui, x, at + 4.0, w, size, t.foreground, &[(heading.trim(), Style::Plain)]).0);
            ui.add(Node::new(part(id, n), Role::Text, heading.trim(), Rect::new(x, at + 4.0, w, used), Behaviour::Still));
            at += used + 10.0;
            continue;
        }
        let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (mark, text) = if let Some(text) = line.strip_prefix("- ") {
            (Some("•"), text)
        } else if digits > 0 && line[digits..].starts_with(". ") {
            (Some(&line[..=digits]), &line[digits + 2..])
        } else {
            (None, line)
        };
        let indent = if mark.is_some() { 20.0 } else { 0.0 };
        if let Some(mark) = mark {
            let spot = flip(ui, Rect::new(x, at, indent - 4.0, 20.0), Rect::new(x, at, w, 20.0));
            centered(c, spot, TEXT, t.foreground, mark);
        }
        let left = if ui.rtl { x } else { x + indent };
        at += paragraph(c, ui, part(id, n), left, at, w - indent, TEXT, t.foreground, text) + 4.0;
    }
    at - y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_without_a_partner_stay_text() {
        assert_eq!(inline("a **b** `c` d"), [("a ", Style::Plain), ("b", Style::Bold), (" ", Style::Plain), ("c", Style::Code), (" d", Style::Plain)]);
        assert_eq!(inline("a **b"), [("a **b", Style::Plain)]);
        assert_eq!(inline("`"), [("`", Style::Plain)]);
    }

    #[test]
    fn lines_break_after_spaces_and_between_wide_characters() {
        let parts = |s: &str| pieces(s).into_iter().map(|(a, b)| s[a..b].to_string()).collect::<Vec<_>>();
        assert_eq!(parts("two words"), ["two ", "words"]);
        assert_eq!(parts("好的。（完）"), ["好", "的。", "（完）"]);
    }
}
