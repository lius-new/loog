//! Breaking text into lines. Widths come from the caller, so this needs no font.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

impl Align {
    /// How far to move a line in that leaves `spare` width unused.
    pub fn offset(self, spare: f32) -> f32 {
        match self {
            Align::Start => 0.0,
            Align::Center => spare * 0.5,
            Align::End => spare,
        }
    }
}

/// Characters that may be split from their neighbours without a space.
fn ideograph(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}'
        | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}

/// Punctuation that does not start a line.
fn closing(c: char) -> bool {
    "，。、；：？！）】》」』”’,.;:?!)]}%…".contains(c)
}

/// Punctuation that does not end one.
fn opening(c: char) -> bool {
    "（【《「『“‘([{".contains(c)
}

/// Byte ranges of the lines of `text` no wider than `width`. Newlines are left
/// out; spaces stay with the line they end and do not count against its width.
/// A word wider than a whole line is cut.
pub fn wrap(text: &str, width: f32, mut advance: impl FnMut(char) -> f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut used = 0.0;
    // Where the line could end, and the width up to there.
    let mut breakable: Option<(usize, f32)> = None;
    let mut last: Option<char> = None;
    for (at, c) in text.char_indices() {
        if c == '\n' {
            lines.push(start..at);
            (start, used, breakable, last) = (at + 1, 0.0, None, None);
            continue;
        }
        if let Some(before) = last {
            let spaced = before.is_whitespace() && !c.is_whitespace();
            let between = (ideograph(before) || ideograph(c)) && !c.is_whitespace();
            if spaced || (between && !closing(c) && !opening(before)) {
                breakable = Some((at, used));
            }
        }
        let w = advance(c);
        if used + w > width && !c.is_whitespace() && at > start {
            match breakable.take() {
                Some((end, upto)) if end > start => {
                    lines.push(start..end);
                    start = end;
                    used -= upto;
                }
                _ => {
                    lines.push(start..at);
                    start = at;
                    used = 0.0;
                }
            }
            // What was carried over may itself fill the line.
            if used + w > width && at > start {
                lines.push(start..at);
                start = at;
                used = 0.0;
            }
        }
        used += w;
        last = Some(c);
    }
    lines.push(start..text.len());
    lines
}

/// `text`, or as much of it as fits followed by an ellipsis.
pub fn ellipsize(text: &str, width: f32, mut advance: impl FnMut(char) -> f32) -> String {
    if text.chars().map(&mut advance).sum::<f32>() <= width {
        return text.to_string();
    }
    let mut used = advance('…');
    let mut out = String::new();
    for c in text.chars() {
        used += advance(c);
        if used > width {
            break;
        }
        out.push(c);
    }
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: f32) -> Vec<&str> {
        wrap(text, width, |_| 1.0).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn goal_a01_wraps_words_ideographs_and_punctuation() {
        assert_eq!(lines("the quick fox", 9.0), ["the quick ", "fox"]);
        assert_eq!(lines("abcdefgh ij", 3.0), ["abc", "def", "gh ", "ij"]);
        assert_eq!(lines("一二三，四", 3.0), ["一二", "三，四"], "no line starts with a comma");
        assert_eq!(lines("一二（三）", 3.0), ["一二", "（三）"], "nor ends with a bracket");
        assert_eq!(lines("a\n\nb", 9.0), ["a", "", "b"]);
        assert_eq!(lines("", 9.0), [""]);
    }

    #[test]
    fn goal_a01_alignment() {
        assert_eq!([Align::Start, Align::Center, Align::End].map(|a| a.offset(10.0)), [0.0, 5.0, 10.0]);
    }

    #[test]
    fn goal_a01_ellipsis() {
        let one = |_| 1.0;
        assert_eq!(ellipsize("hello", 5.0, one), "hello");
        assert_eq!(ellipsize("hello world", 7.0, one), "hello…");
    }
}
