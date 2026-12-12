//! Next and previous match in a text that is not matched whole: it is read in line-aligned
//! pieces, from the caret outwards, and the search stops at the first piece that has a match.
//! Matches never cross a line (see `Matcher::matches`), so cutting at line breaks loses none.
use crate::features::search::Matcher;
use crate::features::search::stream::{ByteSource, CHUNK_BYTES};
use std::io;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

/// How far back one read goes while looking for the start of a line.
const LOOKBACK: usize = 64 * 1024;

/// A match, in offsets of the whole text.
pub(super) type Hit = Range<usize>;

/// What a search runs over: a text read by ranges, and the cancel flag it polls.
pub(super) struct Scan<'a> {
    pub matcher: &'a Matcher,
    pub source: &'a dyn ByteSource,
    pub cancel: &'a AtomicBool,
}

fn invalid(error: std::str::Utf8Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

impl Scan<'_> {
    fn total(&self) -> usize {
        self.source.len()
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Where the line holding `at` starts.
    fn line_start(&self, at: usize) -> io::Result<usize> {
        let mut end = at.min(self.total());
        loop {
            let start = end.saturating_sub(LOOKBACK);
            let bytes = self.source.read(start..end)?;
            if let Some(found) = bytes.iter().rposition(|&b| b == b'\n') {
                return Ok(start + found + 1);
            }
            if start == 0 {
                return Ok(0);
            }
            end = start;
        }
    }

    /// Where the line holding `at` ends, after its line break.
    fn line_end(&self, at: usize) -> io::Result<usize> {
        let total = self.total();
        let mut start = at.min(total);
        while start < total {
            let end = (start + LOOKBACK).min(total);
            let bytes = self.source.read(start..end)?;
            if let Some(found) = bytes.iter().position(|&b| b == b'\n') {
                return Ok(start + found + 1);
            }
            start = end;
        }
        Ok(total)
    }

    /// The whole lines from `at` on, about one chunk of them.
    fn lines_after(&self, at: usize) -> io::Result<Vec<u8>> {
        let total = self.total();
        let mut bytes = self.source.read(at..(at + CHUNK_BYTES).min(total))?;
        if at + bytes.len() < total {
            while !bytes.contains(&b'\n') {
                let from = at + bytes.len();
                let more = self.source.read(from..(from + CHUNK_BYTES).min(total))?;
                if more.is_empty() {
                    return Ok(bytes);
                }
                bytes.extend(more);
            }
            if let Some(end) = bytes.iter().rposition(|&b| b == b'\n') {
                bytes.truncate(end + 1);
            }
        }
        Ok(bytes)
    }

    /// The whole lines before `end` (which is a line start), about one chunk of them, and where
    /// they begin.
    fn lines_before(&self, end: usize) -> io::Result<(usize, Vec<u8>)> {
        let mut begin = end.saturating_sub(CHUNK_BYTES);
        loop {
            let bytes = self.source.read(begin..end)?;
            if begin == 0 {
                return Ok((0, bytes));
            }
            if let Some(found) = bytes.iter().position(|&b| b == b'\n') {
                return Ok((begin + found + 1, bytes[found + 1..].to_vec()));
            }
            begin = begin.saturating_sub(CHUNK_BYTES);
        }
    }

    /// The matches in the whole lines `bytes`, which start at `at`, as offsets of the whole text.
    /// The empty match that ends a text with a line break belongs to the next piece.
    fn hits(&self, at: usize, bytes: &[u8], limit: usize) -> io::Result<Vec<Hit>> {
        let text = std::str::from_utf8(bytes).map_err(invalid)?;
        let last = at + bytes.len() >= self.total();
        Ok(self
            .matcher
            .matches(text, self.cancel, limit)
            .into_iter()
            .filter(|hit| last || !(hit.range.is_empty() && hit.range.start == text.len()))
            .map(|hit| at + hit.range.start..at + hit.range.end)
            .collect())
    }

    /// The line holding `at`, with its line break, and where it starts.
    pub fn line(&self, at: usize) -> io::Result<(usize, String)> {
        let (start, end) = (self.line_start(at)?, self.line_end(at)?);
        let bytes = self.source.read(start..end)?;
        let text = String::from_utf8(bytes).map_err(|error| invalid(error.utf8_error()))?;
        Ok((start, text))
    }

    /// Every match with what `template` makes of it, over the whole text.
    pub fn replacements(&self, template: &str) -> io::Result<Vec<(Range<usize>, String)>> {
        let mut edits = Vec::new();
        let mut at = 0;
        while at < self.total() && !self.cancelled() {
            let bytes = self.lines_after(at)?;
            if bytes.is_empty() {
                break;
            }
            let text = std::str::from_utf8(&bytes).map_err(invalid)?;
            let last = at + bytes.len() >= self.total();
            for hit in self.matcher.matches(text, self.cancel, usize::MAX) {
                if !last && hit.range.is_empty() && hit.range.start == text.len() {
                    continue;
                }
                if let Some(new) = self.matcher.replacement(text, &hit.range, template) {
                    edits.push((at + hit.range.start..at + hit.range.end, new));
                }
            }
            at += bytes.len();
        }
        Ok(edits)
    }

    /// The first match that starts at or after `from`, wrapping round to the start of the text.
    /// With `not_empty_at`, an empty match there is the one already selected, so it is skipped.
    pub fn next(&self, from: usize, not_empty_at: Option<usize>) -> io::Result<Option<Hit>> {
        let from = from.min(self.total());
        let (start, end) = (self.line_start(from)?, self.line_end(from)?);
        let usable =
            |hit: &Hit| hit.start >= from && !(hit.is_empty() && Some(hit.start) == not_empty_at);
        let line = self.source.read(start..end)?;
        if let Some(hit) = self
            .hits(start, &line, usize::MAX)?
            .into_iter()
            .find(usable)
        {
            return Ok(Some(hit));
        }
        let mut at = end;
        while at < self.total() && !self.cancelled() {
            let bytes = self.lines_after(at)?;
            if bytes.is_empty() {
                break;
            }
            if let Some(hit) = self.hits(at, &bytes, 1)?.into_iter().next() {
                return Ok(Some(hit));
            }
            at += bytes.len();
        }
        // Round to the start: the first match anywhere before the caret's line is the answer.
        let mut at = 0;
        while at < end && !self.cancelled() {
            let bytes = self.lines_after(at)?;
            if bytes.is_empty() {
                break;
            }
            if let Some(hit) = self.hits(at, &bytes, 1)?.into_iter().next() {
                return Ok(Some(hit).filter(|hit| hit.start < from));
            }
            at += bytes.len();
        }
        Ok(None)
    }

    /// The last match that ends at or before `before`, wrapping round to the end of the text.
    /// With `not_empty_at`, an empty match there is the one already selected, so it is skipped.
    pub fn previous(&self, before: usize, not_empty_at: Option<usize>) -> io::Result<Option<Hit>> {
        let before = before.min(self.total());
        let (start, end) = (self.line_start(before)?, self.line_end(before)?);
        let line = self.source.read(start..end)?;
        let line_hits = self.hits(start, &line, usize::MAX)?;
        let earlier =
            |hit: &&Hit| hit.end <= before && !(hit.is_empty() && Some(hit.start) == not_empty_at);
        if let Some(hit) = line_hits.iter().rfind(earlier) {
            return Ok(Some(hit.clone()));
        }
        let mut upto = start;
        while upto > 0 && !self.cancelled() {
            let (begin, bytes) = self.lines_before(upto)?;
            if let Some(hit) = self.hits(begin, &bytes, usize::MAX)?.pop() {
                return Ok(Some(hit));
            }
            upto = begin;
        }
        // Round to the end: the last match after the caret is the answer. The caret's own line
        // is the last place to look, as its matches after the caret come before every later line.
        let mut upto = self.total();
        while upto > end && !self.cancelled() {
            let (begin, bytes) = self.lines_before(upto)?;
            if let Some(hit) = self.hits(begin, &bytes, usize::MAX)?.pop() {
                if hit.start >= end {
                    return Ok(Some(hit));
                }
                break;
            }
            upto = begin;
        }
        Ok(line_hits
            .iter()
            .rfind(|hit| hit.end > before && !(hit.is_empty() && Some(hit.start) == not_empty_at))
            .cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::search::SearchSpec;

    struct Text(Vec<u8>);

    impl ByteSource for Text {
        fn len(&self) -> usize {
            self.0.len()
        }
        fn read(&self, range: Range<usize>) -> io::Result<Vec<u8>> {
            Ok(self.0[range].to_vec())
        }
    }

    fn matcher(query: &str, regex: bool) -> Matcher {
        Matcher::new(&SearchSpec {
            query: query.into(),
            include: String::new(),
            exclude: String::new(),
            case_sensitive: true,
            whole_word: false,
            regex,
            include_hidden: false,
            include_ignored: false,
        })
        .unwrap()
    }

    /// A text of many lines, so that matches lie in different chunks.
    fn long(marks: &[usize]) -> (Text, Vec<usize>) {
        let mut text = String::new();
        let mut starts = Vec::new();
        for line in 0..120_000 {
            if marks.contains(&line) {
                text.push_str("aa NEEDLE bb");
                starts.push(text.len() - 9);
            } else {
                text.push_str("filler filler filler");
            }
            text.push('\n');
        }
        (Text(text.into_bytes()), starts)
    }

    #[test]
    fn next_and_previous_cross_chunks_and_wrap_round() {
        let (text, hits) = long(&[3, 60_000, 119_000]);
        let matcher = matcher("NEEDLE", false);
        let cancel = AtomicBool::new(false);
        let scan = Scan {
            matcher: &matcher,
            source: &text,
            cancel: &cancel,
        };
        let at = |n: usize| hits[n]..hits[n] + 6;
        assert_eq!(scan.next(0, None).unwrap(), Some(at(0)));
        assert_eq!(scan.next(at(0).end, None).unwrap(), Some(at(1)));
        assert_eq!(scan.next(at(2).end, None).unwrap(), Some(at(0)), "wraps");
        assert_eq!(scan.previous(at(2).start, None).unwrap(), Some(at(1)));
        assert_eq!(
            scan.previous(at(0).start, None).unwrap(),
            Some(at(2)),
            "wraps"
        );
        assert_eq!(scan.previous(at(1).end, None).unwrap(), Some(at(1)));
    }

    #[test]
    fn a_text_without_the_query_has_no_match_either_way() {
        let (text, _) = long(&[]);
        let matcher = matcher("NEEDLE", false);
        let cancel = AtomicBool::new(false);
        let scan = Scan {
            matcher: &matcher,
            source: &text,
            cancel: &cancel,
        };
        assert_eq!(scan.next(10, None).unwrap(), None);
        assert_eq!(scan.previous(10, None).unwrap(), None);
    }

    #[test]
    fn a_match_on_the_caret_line_after_the_caret_is_found_and_empty_matches_move_on() {
        let text = Text(b"ab ab ab\nzz\n".to_vec());
        let literal = matcher("ab", false);
        let cancel = AtomicBool::new(false);
        let scan = Scan {
            matcher: &literal,
            source: &text,
            cancel: &cancel,
        };
        assert_eq!(scan.next(1, None).unwrap(), Some(3..5));
        assert_eq!(scan.previous(7, None).unwrap(), Some(3..5));
        let starts = matcher("^", true);
        let scan = Scan {
            matcher: &starts,
            source: &text,
            cancel: &cancel,
        };
        assert_eq!(
            scan.next(0, Some(0)).unwrap(),
            Some(9..9),
            "off the selected one"
        );
    }
}
