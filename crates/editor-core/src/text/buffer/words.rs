//! Text buffer: words (unicode word boundaries).

use super::*;

impl TextBuffer {
    // ---- Words (Unicode word boundaries) -----------------------------------

    /// The word at `offset`: the identifier-like run around it, a run of
    /// whitespace, or a single punctuation mark. Unicode word boundaries
    /// join across `.` and `'`, so `a.rs` is cut at the dot into three.
    pub fn word_range(&self, offset: usize) -> Range<usize> {
        if self.file.is_some() {
            let offset = self.grapheme_floor(offset);
            let (start, proxy) = self.line_proxy_of(self.line_of(offset), true);
            let range = proxy.word_range((offset - start).min(proxy.len()));
            return start + range.start..start + range.end;
        }
        let offset = self.grapheme_floor(offset);
        let line = self.line_range_with_break(self.line_of(offset));
        let from = self.segmentation_start(&line, offset);
        self.word_range_cut_from(offset, from, line.end)
    }

    /// `word_range` with the line cut into words from `from` to `end`.
    pub(super) fn word_range_cut_from(
        &self,
        offset: usize,
        from: usize,
        end: usize,
    ) -> Range<usize> {
        let Some(segment) = self.text[from..end]
            .split_word_bound_indices()
            .map(|(index, segment)| from + index..from + index + segment.len())
            .find(|range| range.contains(&offset))
        else {
            return offset..offset;
        };
        let text = &self.text[segment.clone()];
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let at = offset - segment.start;
        let Some(here) = text[at..].chars().next() else {
            return segment;
        };
        if word(here) {
            let start = text[..at]
                .char_indices()
                .rev()
                .take_while(|(_, ch)| word(*ch))
                .last()
                .map_or(at, |(index, _)| index);
            let end = text[at..]
                .char_indices()
                .find(|(_, ch)| !word(*ch))
                .map_or(text.len(), |(index, _)| at + index);
            segment.start + start..segment.start + end
        } else if text.chars().all(char::is_whitespace) {
            segment
        } else {
            offset..self.next_grapheme(offset).min(segment.end)
        }
    }

    /// Where to start cutting `line` into words to find the one at `offset`. Cutting from the
    /// start of the line costs as much as the line is long, which is a great deal for a line of
    /// megabytes, so it starts after a space near `offset` instead: a space followed by a plain
    /// character is a word boundary whatever comes before it, so the cuts from there on are the
    /// same. A line with no such space near `offset` is cut from its start.
    fn segmentation_start(&self, line: &Range<usize>, offset: usize) -> usize {
        const LOOKBACK: usize = 1024;
        if offset - line.start <= LOOKBACK {
            return line.start;
        }
        let bytes = self.text.as_bytes();
        (offset - LOOKBACK..offset)
            .rev()
            .find(|&at| {
                matches!(bytes[at], b' ' | b'\t')
                    && self.text[at + 1..]
                        .chars()
                        .next()
                        .is_some_and(|next| !next.is_whitespace() && cut_between(bytes[at], next))
            })
            .map_or(line.start, |at| at + 1)
    }

    /// Where else `selected` appears within `lines`, for tinting after a
    /// selection. A selected whole word matches whole words only; single
    /// lines, blank text and very long text match nothing.
    pub fn other_occurrences(
        &self,
        selected: Range<usize>,
        lines: Range<usize>,
    ) -> Vec<Range<usize>> {
        if self.file.is_some() {
            return Vec::new();
        }
        const MAX_LEN: usize = 200;
        const MAX_FOUND: usize = 2000;
        if lines.is_empty() || selected.is_empty() || selected.len() > MAX_LEN {
            return Vec::new();
        }
        let Some(needle) = self.text.get(selected.clone()) else {
            return Vec::new();
        };
        if needle.contains(['\n', '\r']) || needle.chars().all(char::is_whitespace) {
            return Vec::new();
        }
        let whole_word = self.word_range(selected.start) == selected;
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let start = self.line_start(lines.start);
        let end = self.line_range_with_break(lines.end - 1).end;
        self.text[start..end]
            .match_indices(needle)
            .map(|(index, found)| start + index..start + index + found.len())
            .filter(|found| *found != selected)
            .filter(|found| {
                !whole_word
                    || (!self.text[..found.start]
                        .chars()
                        .next_back()
                        .is_some_and(word)
                        && !self.text[found.end..].chars().next().is_some_and(word))
            })
            .take(MAX_FOUND)
            .collect()
    }

    /// The start of the word before `from`, skipping whitespace.
    pub fn word_left(&self, from: usize) -> usize {
        if self.file.is_some() {
            // The same search as below, one line at a time, going back until a word is found.
            let from = self.char_floor(from);
            let mut line = self.line_of(from);
            let mut until = from;
            loop {
                let (start, proxy) = self.line_proxy_of(line, true);
                let found = proxy.text()[..(until - start).min(proxy.len())]
                    .split_word_bound_indices()
                    .rev()
                    .find(|(_, segment)| !segment.chars().all(char::is_whitespace));
                if let Some((index, _)) = found {
                    return start + index;
                }
                if line == 0 {
                    return 0;
                }
                line -= 1;
                until = self.line_range_with_break(line).end;
            }
        }
        self.text[..self.char_floor(from)]
            .split_word_bound_indices()
            .rev()
            .find(|(_, segment)| !segment.chars().all(char::is_whitespace))
            .map_or(0, |(index, _)| index)
    }

    /// The end of the word after `from`, skipping leading whitespace.
    pub fn word_right(&self, from: usize) -> usize {
        if self.file.is_some() {
            let from = self.char_floor(from);
            let mut line = self.line_of(from);
            let mut at = from;
            let (mut found, mut end, mut leading_space) = (false, from, None);
            loop {
                let (start, proxy) = self.line_proxy_of(line, true);
                let rest = &proxy.text()[(at - start).min(proxy.len())..];
                let leading = *leading_space
                    .get_or_insert_with(|| rest.chars().next().is_some_and(char::is_whitespace));
                for (index, segment) in rest.split_word_bound_indices() {
                    let space = segment.chars().all(char::is_whitespace);
                    if (found || leading) && !space {
                        return end;
                    }
                    end = at + index + segment.len();
                    if !space {
                        found = true;
                    }
                }
                if line + 1 >= self.line_count() {
                    return end;
                }
                line += 1;
                at = self.line_start(line);
            }
        }
        let from = self.char_floor(from);
        let rest = &self.text[from..];
        let mut end = 0;
        let mut found = false;
        let leading_space = rest.chars().next().is_some_and(char::is_whitespace);
        for (index, segment) in rest.split_word_bound_indices() {
            let space = segment.chars().all(char::is_whitespace);
            if (found || leading_space) && !space {
                break;
            }
            end = index + segment.len();
            if !space {
                found = true;
            }
        }
        from + end
    }
}

/// Whether a space or tab followed by `next` is cut in two by the word rules, so that a mark
/// that joins to what comes before it is not mistaken for the start of a word.
fn cut_between(space: u8, next: char) -> bool {
    let mut pair = String::with_capacity(5);
    pair.push(space as char);
    pair.push(next);
    pair.split_word_bound_indices().count() == 2
}
