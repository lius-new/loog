//! Text buffer: lines.

use super::*;

impl TextBuffer {
    // ---- Lines ---------------------------------------------------------------

    pub fn line_count(&self) -> usize {
        self.file
            .as_ref()
            .map_or_else(|| self.lines.len(), |file| file.line_count())
    }

    /// The line containing `offset`. A line break belongs to the line it ends.
    pub fn line_of(&self, offset: usize) -> usize {
        if let Some(file) = &self.file {
            return file.line_of(offset);
        }
        self.lines.line_of(&self.text, offset.min(self.text.len()))
    }

    /// `offset` as a row and a byte column. Rows count LF bytes, matching
    /// parsers such as Tree-sitter; a CRLF pair is one break.
    pub fn byte_point(&self, offset: usize) -> crate::text::revision::BytePoint {
        let offset = offset.min(self.len());
        let row = self.line_of(offset);
        crate::text::revision::BytePoint {
            row,
            column: offset - self.line_start(row),
        }
    }

    pub fn line_start(&self, line: usize) -> usize {
        if let Some(file) = &self.file {
            return file.line_start(self.last_line_at_most(line));
        }
        self.lines.start(&self.text, self.last_line_at_most(line))
    }

    /// Where a line's content ends, before its line break.
    pub fn line_end(&self, line: usize) -> usize {
        if let Some(file) = &self.file {
            let line = self.last_line_at_most(line);
            let start = file.line_start(line);
            if line + 1 >= file.line_count() {
                return file.len();
            }
            // Before the line break: the LF, and a CR in front of it.
            let end = file.line_start(line + 1) - 1;
            let cr = end > start && file.read(end - 1..end).is_ok_and(|byte| byte == [13]);
            return end - usize::from(cr);
        }
        self.lines
            .content_end(&self.text, self.last_line_at_most(line))
    }

    /// A line's content, without its line break.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        self.line_start(line)..self.line_end(line)
    }

    /// A line including its line break.
    pub fn line_range_with_break(&self, line: usize) -> Range<usize> {
        let line = self.last_line_at_most(line);
        if let Some(file) = &self.file {
            return file.line_start(line)..file.line_start(line + 1);
        }
        self.lines.start(&self.text, line)
            ..self
                .lines
                .next_start(&self.text, line)
                .unwrap_or(self.text.len())
    }

    /// A line's content, without its line break.
    pub fn line(&self, line: usize) -> &str {
        &self.text[self.line_range(line)]
    }

    /// The character that ends before `offset`, if any.
    pub(crate) fn char_before(&self, offset: usize) -> Option<char> {
        let offset = self.char_floor(offset);
        if let Some(file) = &self.file {
            return file
                .text(offset.saturating_sub(4)..offset)
                .chars()
                .next_back();
        }
        self.text[..offset].chars().next_back()
    }

    /// The character that starts at `offset`, if any.
    pub(crate) fn char_after(&self, offset: usize) -> Option<char> {
        let offset = self.char_floor(offset);
        if let Some(file) = &self.file {
            return file
                .text(offset..offset.saturating_add(4).min(file.len()))
                .chars()
                .next();
        }
        self.text[offset..].chars().next()
    }

    /// The text from `offset` to the end of its line, line break included.
    pub fn rest_of_line(&self, offset: usize) -> std::borrow::Cow<'_, str> {
        let offset = offset.min(self.len());
        self.slice(
            offset
                ..self
                    .line_range_with_break(self.line_of(offset))
                    .end
                    .max(offset),
        )
    }

    /// A line's content, read from the file for a file-backed buffer.
    pub fn line_text(&self, line: usize) -> std::borrow::Cow<'_, str> {
        self.slice(self.line_range(line))
    }

    pub fn lines(&self) -> impl Iterator<Item = &str> + '_ {
        (0..self.line_count()).map(|line| self.line(line))
    }

    pub(super) fn last_line_at_most(&self, line: usize) -> usize {
        line.min(self.line_count() - 1)
    }

    /// Zero-based line and character column of an offset.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        if self.file.is_some() {
            let offset = self.char_floor(offset);
            let line = self.line_of(offset);
            let (start, proxy) = self.line_proxy(line);
            return (line, proxy.line_col(offset - start).1);
        }
        let offset = self.char_floor(offset);
        let line = self.line_of(offset);
        let position =
            self.lines
                .position_by(line, offset - self.lines.start(&self.text, line), |p| {
                    p.byte
                });
        (
            line,
            position.chars
                + self.text[self.lines.start(&self.text, line) + position.byte..offset]
                    .chars()
                    .count(),
        )
    }

    /// The offset of a character column, clamped to the line's content.
    pub fn offset_at_char_column(&self, line: usize, column: usize) -> usize {
        if self.file.is_some() {
            let (start, proxy) = self.line_proxy(line);
            return start + proxy.offset_at_char_column(0, column);
        }
        let range = self.line_range(line);
        let position = self
            .lines
            .position_by(self.last_line_at_most(line), column, |p| p.chars);
        self.text[range.start + position.byte..range.end]
            .char_indices()
            .nth(column.saturating_sub(position.chars))
            .map_or(range.end, |(offset, _)| {
                range.start + position.byte + offset
            })
    }

    /// The line break the document uses, judged by its first line.
    pub fn line_ending(&self) -> &'static str {
        self.chosen_line_ending()
            .map_or(self.ending, |ending| ending.text())
    }
    pub fn needs_default_line_ending(&self) -> bool {
        !self.observed_ending && self.chosen_line_ending().is_none()
    }
    pub fn chosen_line_ending(&self) -> Option<crate::text::options::LineEnding> {
        crate::text::options::LineEnding::from_code(self.metadata)
    }
    pub fn file_options(&self) -> crate::text::options::FileOptions {
        self.file_options
    }
    /// The indentation the document's own lines show, if they show one. It is judged from the
    /// lines the document had when first asked and does not follow later edits.
    pub fn detected_indent(&self) -> Option<crate::text::indent_style::DetectedIndent> {
        *self.detected_indent.get_or_init(|| {
            let count = self
                .line_count()
                .min(crate::text::indent_style::SAMPLE_LINES);
            let lines: Vec<_> = (0..count).map(|line| self.line_text(line)).collect();
            crate::text::indent_style::detect(lines.iter().map(|line| &**line))
        })
    }
    pub fn initialize_file_options(&mut self, options: crate::text::options::FileOptions) {
        self.file_options = options;
    }
    pub fn matching_brackets(&self, cursor: usize) -> Option<(usize, usize)> {
        if self.file.is_some() {
            return None;
        }
        let pairs = self
            .bracket_index
            .get_or_init(|| crate::text::brackets::index(self.text(), &self.options.language));
        let cursor = self.grapheme_floor(cursor);
        for at in [cursor, self.prev_grapheme(cursor)] {
            if let Ok(index) = pairs.binary_search_by_key(&at, |&(open, _)| open) {
                return Some(pairs[index]);
            }
        }
        None
    }
    pub fn options(&self) -> &crate::text::options::EditingOptions {
        &self.options
    }
    pub fn configure(&mut self, options: crate::text::options::EditingOptions) {
        let options = options.clamped();
        if options.tab_width != self.options.tab_width && self.file.is_none() {
            self.lines = Arc::new(LineIndex::with_tab_width(self.text(), options.tab_width));
        }
        if self.options.language != options.language {
            self.bracket_index = Arc::default();
        }
        self.options = options;
    }
    pub fn initialize_line_ending(&mut self, ending: crate::text::options::LineEnding) {
        self.metadata = (self.metadata & !crate::text::options::ENDING_MASK) | ending.code();
    }
    pub fn line_ending_label(&self) -> &'static str {
        if self.file.is_none() && self.lines.mixed_endings() {
            "Mixed"
        } else if self.line_ending() == "\r\n" {
            "CRLF"
        } else {
            "LF"
        }
    }
}
