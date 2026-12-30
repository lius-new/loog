//! The words of a card over the code, as something that can be selected: where
//! each was drawn, and what of them is taken.

use std::ops::Range;

use loog_render::Rect;

/// A stretch of words drawn on one row.
pub(super) struct Segment {
    at: Rect,
    /// The bytes of the whole text it shows.
    bytes: Range<usize>,
    /// Where each character starts and the last ends, as bytes of the whole
    /// text and x. Empty for what was out of sight.
    edges: Vec<(usize, f32)>,
}

/// What a card said when last drawn.
#[derive(Default)]
pub(crate) struct Said {
    pub(super) text: String,
    pub(super) segments: Vec<Segment>,
    /// The part of the card the words are in.
    pub(super) area: Rect,
}

impl Said {
    /// Takes in `piece`, drawn at `at`. `width` measures a start of it, and is
    /// left out for what was not drawn.
    pub(super) fn push(&mut self, at: Rect, piece: &str, width: Option<&mut dyn FnMut(&str) -> f32>) {
        let start = self.text.len();
        self.text.push_str(piece);
        let edges = width.map_or_else(Vec::new, |width| {
            piece
                .char_indices()
                .map(|(index, _)| index)
                .chain(std::iter::once(piece.len()))
                .map(|index| (start + index, at.x + width(&piece[..index])))
                .collect()
        });
        self.segments.push(Segment { at, bytes: start..self.text.len(), edges });
    }

    /// Takes in a row whose characters' left edges, then its right edge, are
    /// `edges`; none for what was not drawn.
    pub(super) fn push_edges(&mut self, at: Rect, piece: &str, edges: Vec<f32>) {
        let start = self.text.len();
        self.text.push_str(piece);
        let offsets = piece.char_indices().map(|(index, _)| index).chain(std::iter::once(piece.len()));
        let edges = offsets.zip(edges).map(|(index, x)| (start + index, x)).collect();
        self.segments.push(Segment { at, bytes: start..self.text.len(), edges });
    }

    /// Ends a line of the text, once.
    pub(super) fn line(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    /// The place in the text nearest to a point.
    pub(super) fn offset_at(&self, x: f32, y: f32) -> usize {
        let within = |segment: &&Segment| y >= segment.at.y && y < segment.at.y + segment.at.h;
        let mut row = self.segments.iter().filter(within).peekable();
        if row.peek().is_none() {
            // Between rows or past them: the end of what is above.
            let above = self.segments.iter().filter(|segment| segment.at.y + segment.at.h <= y);
            return above.map(|segment| segment.bytes.end).max().unwrap_or(0);
        }
        let mut nearest = (f32::MAX, 0);
        for segment in row {
            for &(offset, at) in &segment.edges {
                if (at - x).abs() < nearest.0 {
                    nearest = ((at - x).abs(), offset);
                }
            }
        }
        nearest.1
    }

    /// The boxes behind what `taken` covers.
    pub(super) fn marks(&self, taken: Range<usize>) -> Vec<Rect> {
        self.segments
            .iter()
            .filter(|segment| segment.bytes.start < taken.end && taken.start < segment.bytes.end)
            .filter_map(|segment| {
                let at = |offset: usize| segment.edges.iter().find(|edge| edge.0 >= offset).or(segment.edges.last()).map(|edge| edge.1);
                let from = at(taken.start.max(segment.bytes.start))?;
                let to = at(taken.end.min(segment.bytes.end))?;
                Some(Rect::new(from, segment.at.y, to - from, segment.at.h))
            })
            .collect()
    }

    /// The word around `offset`, or the one character there.
    pub(super) fn word(&self, offset: usize) -> Range<usize> {
        let in_word = |c: char| c.is_alphanumeric() || c == '_';
        let offset = offset.min(self.text.len());
        let before: usize = self.text[..offset].chars().rev().take_while(|c| in_word(*c)).map(char::len_utf8).sum();
        let after: usize = self.text[offset..].chars().take_while(|c| in_word(*c)).map(char::len_utf8).sum();
        match (before, after) {
            (0, 0) => offset..offset + self.text[offset..].chars().next().map_or(0, char::len_utf8),
            _ => offset - before..offset + after,
        }
    }

    /// The line around `offset`.
    pub(super) fn line_around(&self, offset: usize) -> Range<usize> {
        let offset = offset.min(self.text.len());
        let start = self.text[..offset].rfind('\n').map_or(0, |at| at + 1);
        let end = self.text[offset..].find('\n').map_or(self.text.len(), |at| offset + at);
        start..end
    }

    /// `offset` moved one step: by a character or a word, or to the line above
    /// or below.
    pub(super) fn step(&self, offset: usize, forward: bool, by: Step) -> usize {
        let offset = offset.min(self.text.len());
        match (by, forward) {
            (Step::Character, true) => offset + self.text[offset..].chars().next().map_or(0, char::len_utf8),
            (Step::Character, false) => offset - self.text[..offset].chars().next_back().map_or(0, char::len_utf8),
            (Step::Word, true) => {
                let rest = &self.text[offset..];
                offset + rest.char_indices().skip_while(|(_, c)| !c.is_alphanumeric()).find(|(_, c)| !c.is_alphanumeric() && *c != '_').map_or(rest.len(), |(at, _)| at)
            }
            (Step::Word, false) => {
                let rest = &self.text[..offset];
                rest.char_indices().rev().skip_while(|(_, c)| !c.is_alphanumeric()).find(|(_, c)| !c.is_alphanumeric() && *c != '_').map_or(0, |(at, c)| at + c.len_utf8())
            }
            (Step::Row, _) => {
                let Some(segment) = self.segments.iter().find(|segment| !segment.edges.is_empty() && segment.bytes.end >= offset) else { return offset };
                let x = segment.edges.iter().find(|edge| edge.0 >= offset).or(segment.edges.last()).map_or(segment.at.x, |edge| edge.1);
                let rows = self.segments.iter().filter(|other| !other.edges.is_empty());
                let next = if forward {
                    rows.filter(|other| other.at.y > segment.at.y + 0.5).map(|other| other.at.y).fold(f32::MAX, f32::min)
                } else {
                    rows.filter(|other| other.at.y < segment.at.y - 0.5).map(|other| other.at.y).fold(f32::MIN, f32::max)
                };
                match next {
                    f32::MAX => self.text.len(),
                    f32::MIN => 0,
                    y => self.offset_at(x, y + 1.0),
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Step {
    Character,
    Word,
    Row,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said() -> Said {
        let mut said = Said::default();
        let mut wide = |start: &str| start.chars().count() as f32 * 10.0;
        said.push(Rect::new(0.0, 0.0, 50.0, 10.0), "hello", Some(&mut wide));
        said.push(Rect::new(50.0, 0.0, 60.0, 10.0), " world", Some(&mut wide));
        said.line();
        said.push(Rect::new(0.0, 10.0, 30.0, 10.0), "中文x", Some(&mut wide));
        said
    }

    #[test]
    fn a_point_finds_its_place_and_words_and_lines_are_taken_whole() {
        let said = said();
        assert_eq!(said.text, "hello world\n中文x");
        assert_eq!(said.offset_at(21.0, 5.0), 2);
        assert_eq!(said.offset_at(500.0, 5.0), 11);
        assert_eq!(said.offset_at(0.0, 500.0), said.text.len());
        assert_eq!(&said.text[said.word(8)], "world");
        assert_eq!(&said.text[said.line_around(15)], "中文x");
        assert_eq!(said.marks(2..8).len(), 2);
        assert_eq!(said.step(0, true, Step::Word), 5);
        assert_eq!(said.step(11, false, Step::Word), 6);
        assert_eq!(&said.text[..said.step(2, true, Step::Row)], "hello world\n中文");
    }
}
