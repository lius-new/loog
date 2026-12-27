//! One shaped line of text: the glyphs to draw and where the caret can stand.
//! Everything is in physical pixels.

use crate::atlas::GlyphMetrics;
use std::rc::Rc;

/// A font face that draws its glyphs by number.
pub trait GlyphSource {
    /// Unique among the faces of a process; part of the glyph cache key.
    fn id(&self) -> u32;
    /// Appends the coverage of `glyph`, drawn `quarters` quarters of a pixel
    /// to the right of the pen.
    fn rasterize(&self, glyph: u16, px: u16, quarters: u8, coverage: &mut Vec<u8>) -> GlyphMetrics;
}

pub struct ShapedGlyph {
    pub face: Rc<dyn GlyphSource>,
    pub glyph: u16,
    /// From the left end of the line.
    pub x: f32,
    /// Below the baseline.
    pub y: f32,
    pub advance: f32,
}

#[derive(Default)]
pub struct Line {
    pub px: u16,
    pub glyphs: Vec<ShapedGlyph>,
    /// Colour pictures are drawn by character, not by glyph number.
    pub emoji: Vec<(f32, char)>,
    /// Byte offset and x of every place the caret can stand, by byte offset.
    pub carets: Vec<(usize, f32)>,
    pub width: f32,
}

impl Line {
    /// Where the caret stands before the byte at `offset`.
    pub fn x_of(&self, offset: usize) -> f32 {
        match self.carets.binary_search_by_key(&offset, |caret| caret.0) {
            Ok(found) => self.carets[found].1,
            Err(after) => self.carets.get(after.saturating_sub(1)).map_or(0.0, |caret| caret.1),
        }
    }

    /// The byte offset whose caret stands closest to `x`.
    pub fn offset_at(&self, x: f32) -> usize {
        self.carets
            .iter()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map_or(0, |caret| caret.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_positions_and_hits_agree() {
        let line = Line { carets: vec![(0, 0.0), (1, 8.0), (4, 24.0)], width: 24.0, ..Line::default() };
        assert_eq!(line.x_of(1), 8.0);
        assert_eq!(line.x_of(2), 8.0, "inside a character stays at its start");
        assert_eq!(line.offset_at(15.0), 1);
        assert_eq!(line.offset_at(17.0), 4);
        assert_eq!(line.offset_at(-5.0), 0);
        assert_eq!(line.offset_at(500.0), 4);
    }
}
