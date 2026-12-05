//! Text buffer: display columns.

use super::*;

impl TextBuffer {
    // ---- Display columns -----------------------------------------------------

    /// Display column of `offset` within its line (tabs and wide characters
    /// expanded).
    pub fn display_column(&self, offset: usize) -> usize {
        if self.file.is_some() {
            let offset = self.char_floor(offset);
            let (start, proxy) = self.line_proxy(self.line_of(offset));
            return proxy.display_column(offset - start);
        }
        let offset = self.char_floor(offset);
        let line = self.line_of(offset);
        let start = self.lines.start(&self.text, line);
        let position = self.lines.position_by(line, offset - start, |p| p.byte);
        self.text[start + position.byte..offset]
            .graphemes(true)
            .fold(position.columns, |x, g| {
                x + grapheme_width_with_tab_width(g, x, self.options.tab_width)
            })
    }

    /// The last grapheme boundary of `line` whose display column does not pass
    /// `column`, so a column inside a wide character or tab rounds down.
    pub fn offset_at_display_column(&self, line: usize, column: usize) -> usize {
        if self.file.is_some() {
            let (start, proxy) = self.line_proxy(line);
            return start + proxy.offset_at_display_column(0, column);
        }
        let range = self.line_range(line);
        let position = self
            .lines
            .position_by(self.last_line_at_most(line), column, |p| p.columns);
        let mut x = position.columns;
        let mut offset = range.start + position.byte;
        for (index, grapheme) in
            self.text[range.start + position.byte..range.end].grapheme_indices(true)
        {
            let width = grapheme_width_with_tab_width(grapheme, x, self.options.tab_width);
            if x + width > column {
                break;
            }
            x += width;
            offset = range.start + position.byte + index + grapheme.len();
        }
        offset
    }

    /// The text of `line` covering display columns `left..right`. A wide
    /// character or tab that straddles either edge is included whole; a line
    /// that ends before `left` has no range.
    pub fn display_column_range(
        &self,
        line: usize,
        left: usize,
        right: usize,
    ) -> Option<Range<usize>> {
        if self.file.is_some() {
            let (start, proxy) = self.line_proxy(line);
            return proxy
                .display_column_range(0, left, right)
                .map(|range| start + range.start..start + range.end);
        }
        let range = self.line_range(line);
        let position = self
            .lines
            .position_by(self.last_line_at_most(line), left, |p| p.columns);
        let mut x = position.columns;
        let mut start = None;
        let mut end = range.start + position.byte;
        for (index, grapheme) in
            self.text[range.start + position.byte..range.end].grapheme_indices(true)
        {
            if x >= right {
                break;
            }
            let width = grapheme_width_with_tab_width(grapheme, x, self.options.tab_width);
            if x + width.max(1) > left && start.is_none() {
                start = Some(range.start + position.byte + index);
            }
            x += width;
            end = range.start + position.byte + index + grapheme.len();
        }
        start.map(|start| start..end)
    }

    pub fn line_display_width(&self, line: usize) -> usize {
        if self.file.is_some() {
            return self.line_proxy(line).1.line_display_width(0);
        }
        self.lines.width(&self.text, self.last_line_at_most(line))
    }

    pub fn max_line_display_width(&self) -> usize {
        if let Some(file) = &self.file {
            // The longest line's bytes bound its width without reading every line.
            return file.longest_line();
        }
        self.lines.max_width()
    }
}
