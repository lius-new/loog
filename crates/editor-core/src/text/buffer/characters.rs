//! Text buffer: characters.

use super::*;

impl TextBuffer {
    // ---- Characters ----------------------------------------------------------

    pub(super) fn char_floor(&self, offset: usize) -> usize {
        if let Some(file) = &self.file {
            let offset = offset.min(file.len());
            let (start, line) = self.file_line(file, offset);
            let mut local = (offset - start).min(line.len());
            while !line.is_char_boundary(local) {
                local -= 1;
            }
            return start + local;
        }
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    pub fn is_grapheme_boundary(&self, offset: usize) -> bool {
        if let Some(file) = &self.file {
            if offset > file.len() {
                return false;
            }
            let (start, line) = self.file_line(file, offset);
            let local = offset - start;
            return local <= line.len()
                && line.is_char_boundary(local)
                && GraphemeCursor::new(local, line.len(), true)
                    .is_boundary(&line, 0)
                    .unwrap_or(true);
        }
        offset <= self.text.len()
            && self.text.is_char_boundary(offset)
            && GraphemeCursor::new(offset, self.text.len(), true)
                .is_boundary(&self.text, 0)
                .unwrap_or(true)
    }

    /// The nearest grapheme boundary at or before `offset`.
    pub fn grapheme_floor(&self, offset: usize) -> usize {
        let offset = self.char_floor(offset);
        if self.is_grapheme_boundary(offset) {
            return offset;
        }
        if let Some(file) = &self.file {
            // A line is graphemes by itself, apart from a CRLF pair that its break holds whole.
            let (start, line) = self.file_line(file, offset);
            return start
                + GraphemeCursor::new(offset - start, line.len(), true)
                    .prev_boundary(&line, 0)
                    .ok()
                    .flatten()
                    .unwrap_or(0);
        }
        GraphemeCursor::new(offset, self.text.len(), true)
            .prev_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    /// The grapheme boundary after `offset`, or the end of the text.
    pub fn next_grapheme(&self, offset: usize) -> usize {
        let offset = self.grapheme_floor(offset);
        if let Some(file) = &self.file {
            let (start, line) = self.file_line(file, offset);
            return start
                + GraphemeCursor::new(offset - start, line.len(), true)
                    .next_boundary(&line, 0)
                    .ok()
                    .flatten()
                    .unwrap_or(line.len());
        }
        GraphemeCursor::new(offset, self.text.len(), true)
            .next_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(self.text.len())
    }

    /// The grapheme boundary before `offset`, or the start of the text.
    pub fn prev_grapheme(&self, offset: usize) -> usize {
        let offset = self.char_floor(offset);
        if let Some(file) = &self.file {
            let (start, line) = self.file_line(file, offset);
            if offset == start {
                // The previous grapheme is in the line before.
                return match start {
                    0 => 0,
                    _ => self.prev_grapheme_in_file(file, start),
                };
            }
            return start
                + GraphemeCursor::new(offset - start, line.len(), true)
                    .prev_boundary(&line, 0)
                    .ok()
                    .flatten()
                    .unwrap_or(0);
        }
        GraphemeCursor::new(offset, self.text.len(), true)
            .prev_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    /// The boundary before the line break that ends the line before `at`, `at` being a line start.
    pub(super) fn prev_grapheme_in_file(
        &self,
        file: &crate::text::pieces::PieceText,
        at: usize,
    ) -> usize {
        let (start, line) = self.file_line(file, at - 1);
        start
            + GraphemeCursor::new(line.len().min(at - start), line.len(), true)
                .prev_boundary(&line, 0)
                .ok()
                .flatten()
                .unwrap_or(0)
    }

    /// The grapheme starting at `offset`, if any. Not for file-backed buffers (use `slice`).
    pub fn grapheme_at(&self, offset: usize) -> Option<&str> {
        let start = self.grapheme_floor(offset);
        (start < self.text.len()).then(|| &self.text[start..self.next_grapheme(start)])
    }

    /// The grapheme starting at `offset`, if any, read from the file for a file-backed buffer.
    #[cfg(test)]
    pub(crate) fn grapheme_text(&self, offset: usize) -> Option<std::borrow::Cow<'_, str>> {
        let start = self.grapheme_floor(offset);
        (start < self.len()).then(|| self.slice(start..self.next_grapheme(start)))
    }

    /// Move both ends of a selection onto grapheme boundaries.
    pub fn clamp(&self, selection: Selection) -> Selection {
        Selection {
            cursor: self.grapheme_floor(selection.cursor),
            anchor: selection.anchor.map(|anchor| self.grapheme_floor(anchor)),
            preferred_column: selection.preferred_column,
            wrap_affinity: Default::default(),
        }
    }
}
