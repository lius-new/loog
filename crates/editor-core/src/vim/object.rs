//! Text objects: words, quoted strings, bracket blocks and paragraphs.

use std::ops::Range;

use crate::text::TextBuffer;

use super::motion::{class, find_unmatched};

/// The range a text object covers, and whether it is made of whole lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    pub range: Range<usize>,
    pub linewise: bool,
}

impl Selected {
    fn chars(range: Range<usize>) -> Self {
        Self {
            range,
            linewise: false,
        }
    }
}

/// `iw`, `aw`, `iW`, `aW` on the cursor's line.
pub fn word(
    buffer: &TextBuffer,
    offset: usize,
    count: usize,
    around: bool,
    big: bool,
) -> Option<Selected> {
    let line = buffer.line_range(buffer.line_of(offset));
    if line.is_empty() {
        return None;
    }
    let offset = offset.min(buffer.prev_grapheme(line.end));
    let class_at = |at: usize| {
        if at >= line.end {
            0
        } else {
            class(buffer, at, big)
        }
    };
    let run_end = |mut at: usize| {
        let run = class_at(at);
        while at < line.end && class_at(at) == run {
            at = buffer.next_grapheme(at);
        }
        at
    };
    let own = class_at(offset);
    let mut start = offset;
    while start > line.start && class_at(buffer.prev_grapheme(start)) == own {
        start = buffer.prev_grapheme(start);
    }
    let mut end = run_end(offset);
    if around {
        if own == 0 || (end < line.end && class_at(end) == 0) {
            // Blanks and the following word, or a word and its trailing blanks.
            end = run_end(end);
        } else {
            while start > line.start && class_at(buffer.prev_grapheme(start)) == 0 {
                start = buffer.prev_grapheme(start);
            }
        }
    }
    for _ in 1..count {
        if end >= line.end {
            break;
        }
        end = run_end(end);
        if around && end < line.end && class_at(end) == 0 {
            end = run_end(end);
        }
    }
    Some(Selected::chars(start..end))
}

/// `i"`, `a"` and the other quotes, within the cursor's line.
pub fn quote(buffer: &TextBuffer, offset: usize, quote: char, around: bool) -> Option<Selected> {
    let line = buffer.line_range(buffer.line_of(offset));
    let text = &buffer.text()[line.clone()];
    let mut quotes = Vec::new();
    let mut escaped = false;
    for (index, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            quotes.push(line.start + index);
        }
    }
    let (open, close) = quotes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (pair[0], pair[1]))
        .find(|&(open, close)| offset >= open && offset <= close)
        .or_else(|| {
            quotes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| (pair[0], pair[1]))
                .find(|&(open, _)| open > offset)
        })?;
    let quote_len = quote.len_utf8();
    if !around {
        return Some(Selected::chars(open + quote_len..close));
    }
    let mut start = open;
    let mut end = close + quote_len;
    let blank = |at: usize| matches!(buffer.text()[at..].chars().next(), Some(' ' | '\t'));
    if end < line.end && blank(end) {
        while end < line.end && blank(end) {
            end += 1;
        }
    } else {
        while start > line.start && blank(start - 1) {
            start -= 1;
        }
    }
    Some(Selected::chars(start..end))
}

/// `i(`, `a(` and the other bracket blocks around the cursor. An inner block
/// spanning lines covers only the lines between the brackets.
pub fn bracket(
    buffer: &TextBuffer,
    offset: usize,
    open: char,
    close: char,
    count: usize,
    around: bool,
) -> Option<Selected> {
    let text = buffer.text();
    let at = |offset: usize| text[offset..].chars().next();
    let mut start = if at(offset) == Some(open) {
        offset
    } else if at(offset) == Some(close) {
        find_unmatched(text, offset, open, close, false)?
    } else {
        enclosing_open(text, offset, open, close)?
    };
    for _ in 1..count {
        start = enclosing_open(text, start, open, close)?;
    }
    let end = find_unmatched(text, start, open, close, true)?;
    if around {
        return Some(Selected::chars(start..end + close.len_utf8()));
    }
    let mut inner_start = start + open.len_utf8();
    let mut inner_end = end;
    let after_open = buffer.line_of(inner_start);
    let close_line = buffer.line_of(end);
    let opens_line =
        inner_start == buffer.line_end(buffer.line_of(start)) && after_open < close_line;
    let closes_line = close_line > buffer.line_of(start)
        && text[buffer.line_start(close_line)..end]
            .chars()
            .all(|c| c == ' ' || c == '\t');
    if opens_line {
        inner_start = buffer.line_start(buffer.line_of(start) + 1);
    }
    if closes_line {
        inner_end = buffer.line_start(close_line);
    }
    Some(Selected {
        linewise: opens_line && closes_line && inner_start < inner_end,
        range: inner_start..inner_end.max(inner_start),
    })
}

/// The unmatched `open` before `offset`, skipping nested pairs.
fn enclosing_open(text: &str, offset: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (index, c) in text[..offset].char_indices().rev() {
        if c == close {
            depth += 1;
        } else if c == open {
            if depth == 0 {
                return Some(index);
            }
            depth -= 1;
        }
    }
    None
}

/// `ip` and `ap`: runs of non-blank (or blank) lines; `ap` adds the blank
/// lines after the paragraph, or before it at the end of the text.
pub fn paragraph(
    buffer: &TextBuffer,
    offset: usize,
    count: usize,
    around: bool,
) -> Option<Selected> {
    let blank = |line: usize| buffer.line_range(line).is_empty();
    let last = buffer.line_count() - 1;
    let run_end = |line: usize| {
        let mut end = line;
        while end < last && blank(end + 1) == blank(line) {
            end += 1;
        }
        end
    };
    let line = buffer.line_of(offset);
    let mut first = line;
    while first > 0 && blank(first - 1) == blank(line) {
        first -= 1;
    }
    let mut end = run_end(line);
    let mut runs = if around { 2 } else { 1 };
    runs += (count - 1) * if around { 2 } else { 1 };
    runs -= 1;
    let mut extended = false;
    while runs > 0 && end < last {
        end = run_end(end + 1);
        runs -= 1;
        extended = true;
    }
    if around && !extended && !blank(line) {
        while first > 0 && blank(first - 1) {
            first -= 1;
        }
    }
    Some(Selected {
        range: buffer.line_start(first)..buffer.line_range_with_break(end).end,
        linewise: true,
    })
}

/// `is` and `as`. A sentence ends at `.`, `!` or `?` (and any closing
/// brackets or quotes after it) followed by white space, and at a blank line.
/// The white space between sentences counts as an item for `is`.
pub fn sentence(
    buffer: &TextBuffer,
    offset: usize,
    count: usize,
    around: bool,
) -> Option<Selected> {
    let blank = |line: usize| buffer.line_range(line).is_empty();
    let line = buffer.line_of(offset);
    if blank(line) {
        return None;
    }
    let last = buffer.line_count() - 1;
    let (mut first, mut end) = (line, line);
    while first > 0 && !blank(first - 1) {
        first -= 1;
    }
    while end < last && !blank(end + 1) {
        end += 1;
    }
    let region = buffer.line_start(first)..buffer.line_range(end).end;
    let text = &buffer.text()[region.clone()];
    // Alternating sentences and white space, as offsets into `text`.
    let mut items: Vec<(Range<usize>, bool)> = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if !matches!(c, '.' | '!' | '?') {
            continue;
        }
        let mut stop = index + c.len_utf8();
        while let Some(&(next, closer)) = chars.peek() {
            if matches!(closer, ')' | ']' | '"' | '\'' | '.' | '!' | '?') {
                stop = next + closer.len_utf8();
                chars.next();
            } else {
                break;
            }
        }
        if stop == text.len() || text[stop..].starts_with(char::is_whitespace) {
            items.push((start..stop, false));
            let white_end = stop
                + text[stop..]
                    .find(|c: char| !c.is_whitespace())
                    .unwrap_or(text.len() - stop);
            if white_end > stop {
                items.push((stop..white_end, true));
            }
            start = white_end;
            while chars.peek().is_some_and(|&(next, _)| next < white_end) {
                chars.next();
            }
        }
    }
    if start < text.len() {
        items.push((start..text.len(), false));
    }
    let at = offset - region.start;
    let index = items
        .iter()
        .position(|(range, _)| range.contains(&at))
        .or_else(|| items.len().checked_sub(1))?;
    let (mut first_item, mut last_item) = (index, index);
    if around {
        let is_white = items[index].1;
        // On white space, `as` is the white space and the sentence after it.
        let sentences = count;
        let mut seen = usize::from(!is_white);
        while seen < sentences + usize::from(is_white) && last_item + 1 < items.len() {
            last_item += 1;
            if !items[last_item].1 {
                seen += 1;
            }
        }
        // A sentence with no white space after it takes the white space before.
        if !items[last_item].1
            && first_item > 0
            && items[first_item - 1].1
            && last_item + 1 >= items.len()
        {
            first_item -= 1;
        } else if last_item + 1 < items.len() && items[last_item + 1].1 {
            last_item += 1;
        }
    } else {
        last_item = (index + count - 1).min(items.len() - 1);
    }
    let range = items[first_item].0.start..items[last_item].0.end;
    Some(Selected::chars(
        region.start + range.start..region.start + range.end,
    ))
}

/// `it` and `at`: the element enclosing `offset`; `count` goes outward.
pub fn tag(buffer: &TextBuffer, offset: usize, count: usize, around: bool) -> Option<Selected> {
    const VOID: &[&str] = &[
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source",
        "track", "wbr",
    ];
    let text = buffer.text();
    // (name, start of `<`, end after `>`) of tags still open.
    let mut open: Vec<(String, usize, usize)> = Vec::new();
    // Complete elements: open tag range and close tag range.
    let mut pairs: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let mut at = 0;
    while let Some(found) = text[at..].find('<') {
        let start = at + found;
        if text[start..].starts_with("<!--") {
            at = text[start..]
                .find("-->")
                .map_or(text.len(), |end| start + end + 3);
            continue;
        }
        let Some(length) = text[start..].find('>') else {
            break;
        };
        let end = start + length + 1;
        let inner = &text[start + 1..end - 1];
        at = end;
        let closing = inner.starts_with('/');
        let name: String = inner
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
            .collect();
        if name.is_empty() || inner.ends_with('/') && !closing {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if closing {
            if let Some(position) = open.iter().rposition(|(known, ..)| *known == lower) {
                let (_, open_start, open_end) = open[position].clone();
                open.truncate(position);
                pairs.push((open_start..open_end, start..end));
            }
        } else if !VOID.contains(&lower.as_str()) {
            open.push((lower, start, end));
        }
    }
    let mut enclosing: Vec<_> = pairs
        .into_iter()
        .filter(|(open, close)| open.start <= offset && offset < close.end)
        .collect();
    enclosing.sort_by_key(|(open, close)| close.end - open.start);
    let (open, close) = enclosing.get(count - 1)?;
    Some(Selected::chars(if around {
        open.start..close.end
    } else {
        open.end..close.start
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_and_tags() {
        let buffer = TextBuffer::new("One two.  Three four!  Five?\n\nNext.");
        let pick = |offset, count, around| {
            sentence(&buffer, offset, count, around).map(|s| buffer.text()[s.range].to_owned())
        };
        assert_eq!(pick(2, 1, false).as_deref(), Some("One two."));
        assert_eq!(pick(2, 1, true).as_deref(), Some("One two.  "));
        assert_eq!(pick(12, 1, false).as_deref(), Some("Three four!"));
        assert_eq!(
            pick(7, 1, false).as_deref(),
            Some("One two."),
            "the full stop belongs to it"
        );
        assert_eq!(
            pick(8, 1, false).as_deref(),
            Some("  "),
            "the white space between is an item"
        );
        assert_eq!(
            pick(26, 1, true).as_deref(),
            Some("  Five?"),
            "last sentence takes leading blanks"
        );
        assert_eq!(pick(2, 2, true).as_deref(), Some("One two.  Three four!  "));
        assert_eq!(pick(31, 1, false).as_deref(), Some("Next."));
        assert_eq!(pick(29, 1, false), None, "a blank line has none");

        let buffer = TextBuffer::new("<div><p class=\"a\">hi <b>there</b></p><br></div>");
        let pick = |offset, count, around| {
            tag(&buffer, offset, count, around).map(|s| buffer.text()[s.range].to_owned())
        };
        assert_eq!(pick(27, 1, false).as_deref(), Some("there"));
        assert_eq!(pick(27, 1, true).as_deref(), Some("<b>there</b>"));
        assert_eq!(pick(27, 2, false).as_deref(), Some("hi <b>there</b>"));
        assert_eq!(
            pick(2, 1, false).as_deref(),
            Some("<p class=\"a\">hi <b>there</b></p><br>")
        );
        assert_eq!(pick(0, 3, false), None);
    }

    fn text_of(buffer: &TextBuffer, selected: Option<Selected>) -> Option<String> {
        selected.map(|selected| buffer.text()[selected.range].to_owned())
    }

    #[test]
    fn words_take_trailing_or_leading_blanks() {
        let buffer = TextBuffer::new("call foo.bar  baz");
        let word =
            |offset, count, around| text_of(&buffer, word(&buffer, offset, count, around, false));
        assert_eq!(word(6, 1, false).as_deref(), Some("foo"));
        assert_eq!(
            word(6, 1, true).as_deref(),
            Some(" foo"),
            "no trailing blank"
        );
        assert_eq!(word(0, 1, true).as_deref(), Some("call "));
        assert_eq!(word(15, 1, true).as_deref(), Some("  baz"));
        assert_eq!(word(12, 1, false).as_deref(), Some("  "));
        assert_eq!(word(6, 3, false).as_deref(), Some("foo.bar"));
        assert_eq!(
            text_of(&buffer, super::word(&buffer, 6, 1, false, true)).as_deref(),
            Some("foo.bar")
        );
    }

    #[test]
    fn quotes_pair_up_from_the_line_start() {
        let buffer = TextBuffer::new(r#"x = "a \"b\"" + "c";"#);
        let quote = |offset, around| text_of(&buffer, quote(&buffer, offset, '"', around));
        assert_eq!(quote(6, false).as_deref(), Some(r#"a \"b\""#));
        assert_eq!(
            quote(0, false).as_deref(),
            Some(r#"a \"b\""#),
            "the next string"
        );
        assert_eq!(quote(17, false).as_deref(), Some("c"));
        assert_eq!(
            quote(17, true).as_deref(),
            Some(r#" "c""#),
            "leading blank at the end"
        );
        assert_eq!(quote(4, true).as_deref(), Some(r#""a \"b\"" "#));
    }

    #[test]
    fn brackets_nest_and_inner_blocks_drop_their_bracket_lines() {
        let buffer = TextBuffer::new("f(a, (b), c)");
        let block = |offset, count, around| {
            text_of(&buffer, bracket(&buffer, offset, '(', ')', count, around))
        };
        assert_eq!(block(3, 1, false).as_deref(), Some("a, (b), c"));
        assert_eq!(block(6, 1, false).as_deref(), Some("b"));
        assert_eq!(block(6, 2, true).as_deref(), Some("(a, (b), c)"));
        assert_eq!(
            block(5, 1, false).as_deref(),
            Some("b"),
            "on the open bracket"
        );
        assert_eq!(block(0, 1, false), None);

        let buffer = TextBuffer::new("fn x() {\n    body;\n    more;\n}");
        let inner = bracket(&buffer, 12, '{', '}', 1, false).unwrap();
        assert!(inner.linewise);
        assert_eq!(&buffer.text()[inner.range], "    body;\n    more;\n");
    }

    #[test]
    fn paragraphs_are_line_runs() {
        let buffer = TextBuffer::new("a\nb\n\n\nc\n\nd");
        let paragraph =
            |offset, count, around| text_of(&buffer, paragraph(&buffer, offset, count, around));
        assert_eq!(paragraph(0, 1, false).as_deref(), Some("a\nb\n"));
        assert_eq!(paragraph(0, 1, true).as_deref(), Some("a\nb\n\n\n"));
        assert_eq!(paragraph(4, 1, false).as_deref(), Some("\n\n"));
        assert_eq!(paragraph(0, 2, false).as_deref(), Some("a\nb\n\n\n"));
        assert_eq!(
            paragraph(10, 1, true).as_deref(),
            Some("\nd"),
            "blank lines before the last"
        );
    }
}
