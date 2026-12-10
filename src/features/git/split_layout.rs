//! Compact side-by-side rows and their mapping to the shared diff scroll range.
use super::diff_document::{ChangesLayout, DiffDocument};
use super::diff_rows::DiffRows;
use super::diff_selection::DiffSide;
use std::ops::Range;

pub fn side_index(side: DiffSide) -> usize {
    match side {
        DiffSide::Old => 0,
        DiffSide::New => 1,
    }
}

fn side_of(index: usize) -> DiffSide {
    if index == 0 {
        DiffSide::Old
    } else {
        DiffSide::New
    }
}

/// Maps the shared side-by-side rows of one document onto what each side scrolls through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Projection {
    rows: DiffRows,
    pub changes: Vec<Range<usize>>,
}

impl Projection {
    pub(super) fn new(rows: DiffRows, changes: Vec<Range<usize>>) -> Self {
        Self { rows, changes }
    }

    /// The shared rows that have text on `side`, in order.
    pub fn rows(&self, side: DiffSide) -> SideRows<'_> {
        SideRows {
            rows: &self.rows,
            side: side_index(side),
        }
    }

    /// Fractional shared rows map continuously, including a side's empty ranges.
    pub fn position(&self, side: DiffSide, row: f32) -> f32 {
        self.rows.position(side_index(side), row)
    }
}

/// The compact rows of one side: its shared rows with text, as a sequence that is not stored.
#[derive(Clone, Copy)]
pub struct SideRows<'a> {
    rows: &'a DiffRows,
    side: usize,
}

impl SideRows<'_> {
    pub fn len(&self) -> usize {
        self.rows.side_len(self.side)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The shared row of the `compact`th row of the side.
    pub fn get(&self, compact: usize) -> Option<usize> {
        self.rows.shared_row(self.side, compact)
    }

    pub fn first(&self) -> Option<usize> {
        self.get(0)
    }

    pub fn last(&self) -> Option<usize> {
        self.len().checked_sub(1).and_then(|last| self.get(last))
    }

    /// `(compact, shared)` for the compact rows in `range`.
    pub fn range(&self, range: Range<usize>) -> impl Iterator<Item = (usize, usize)> + '_ {
        let end = range.end.min(self.len());
        (range.start..end).filter_map(|compact| Some((compact, self.get(compact)?)))
    }

    pub fn to_vec(self) -> Vec<usize> {
        self.range(0..self.len())
            .map(|(_, shared)| shared)
            .collect()
    }
}

pub struct Section<'a> {
    pub index: usize,
    pub document: &'a DiffDocument,
    pub shared: Range<usize>,
    pub shared_body: usize,
    pub top: [usize; 2],
    pub body: [usize; 2],
    pub end: [usize; 2],
    pub closed: bool,
    pub error: Option<&'a str>,
}

pub struct Layout<'a> {
    pub sections: Vec<Section<'a>>,
    pub shared_rows: usize,
    pub rows: [usize; 2],
}

impl<'a> Layout<'a> {
    pub fn new(document: &'a DiffDocument, overview: Option<&ChangesLayout>) -> Self {
        let mut out = Self {
            sections: Vec::new(),
            shared_rows: 0,
            rows: [0; 2],
        };
        if let (Some(files), Some(overview)) = (&document.sections, overview) {
            for item in &overview.sections {
                let doc = &files[item.index].document;
                let top = out.rows;
                let body = top.map(|row| row + overview.heading_rows);
                let closed = item.body_rows == 0;
                let end = std::array::from_fn(|side| {
                    body[side]
                        + if closed {
                            0
                        } else if doc.split_rows().is_empty() {
                            1
                        } else {
                            doc.split_projection().rows(side_of(side)).len()
                        }
                });
                out.sections.push(Section {
                    index: item.index,
                    document: doc,
                    shared: item.top..item.body_top + item.body_rows,
                    shared_body: item.body_top,
                    top,
                    body,
                    end,
                    closed,
                    error: files[item.index].error.as_deref(),
                });
                out.rows = end;
            }
            out.shared_rows = overview.row_count;
        } else {
            let rows =
                std::array::from_fn(|side| document.split_projection().rows(side_of(side)).len());
            out.shared_rows = document.split_rows().len();
            out.rows = rows;
            out.sections.push(Section {
                index: 0,
                document,
                shared: 0..out.shared_rows,
                shared_body: 0,
                top: [0; 2],
                body: [0; 2],
                end: rows,
                closed: false,
                error: None,
            });
        }
        out
    }

    fn position(&self, side: DiffSide, shared: f32) -> f32 {
        let index = side_index(side);
        let section = self
            .sections
            .partition_point(|item| item.shared.end as f32 <= shared);
        let Some(item) = self.sections.get(section) else {
            return self.rows[index] as f32;
        };
        if shared < item.shared_body as f32 {
            return item.top[index] as f32 + (shared - item.shared.start as f32).max(0.0);
        }
        let local = shared - item.shared_body as f32;
        item.body[index] as f32
            + if item.document.split_rows().is_empty() {
                local.min(1.0)
            } else {
                item.document.split_projection().position(side, local)
            }
    }

    /// Keep corresponding content near the viewport's upper third in phase.
    /// The stored scroll range stays shared so scrollbar dragging and refreshes
    /// use the same coordinate system as change navigation.
    pub fn offset(&self, side: DiffSide, scroll: f32, viewport: f32) -> f32 {
        let anchor = viewport / 3.0;
        let max_shared = (self.shared_rows as f32 - viewport).max(0.0);
        let max_side = (self.rows[side_index(side)] as f32 - viewport).max(0.0);
        (self.position(side, scroll.clamp(0.0, max_shared) + anchor) - anchor).clamp(0.0, max_side)
    }

    /// Resolve a compact side row back into the selection model's shared row.
    pub fn locate(&self, side: DiffSide, row: usize) -> Option<(usize, usize, bool)> {
        let index = side_index(side);
        let mut last = None;
        for item in &self.sections {
            if item.closed {
                continue;
            }
            let rows = item.document.split_projection().rows(side);
            let Some(first) = rows.first() else {
                continue;
            };
            if row < item.body[index] {
                return Some((item.index, first, false));
            }
            if row < item.end[index] {
                return Some((item.index, rows.get(row - item.body[index])?, true));
            }
            last = Some((item.index, rows.last()?, false));
        }
        last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::git::{DiffTarget, diff::parse_unified};

    fn document() -> DiffDocument {
        DiffDocument::from_unified("repo".into(), "a.txt".into(), DiffTarget::IndexToWorktree,
            parse_unified("diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,5 @@\n start\n-old\n+new\n+extra\n+more\n end\n").unwrap())
    }

    #[test]
    fn compact_rows_keep_the_original_selection_indices() {
        let doc = document();
        assert_eq!(
            doc.split_projection().rows(DiffSide::Old).to_vec(),
            [0, 1, 4]
        );
        assert_eq!(
            doc.split_projection().rows(DiffSide::New).to_vec(),
            [0, 1, 2, 3, 4]
        );
        let layout = Layout::new(&doc, None);
        assert_eq!(layout.locate(DiffSide::Old, 2), Some((0, 4, true)));
        assert_eq!(layout.locate(DiffSide::New, 3), Some((0, 3, true)));
    }

    #[test]
    fn scroll_mapping_is_continuous_and_reaches_both_ends() {
        let doc = document();
        let layout = Layout::new(&doc, None);
        assert_eq!(layout.offset(DiffSide::Old, 0.0, 1.0), 0.0);
        assert_eq!(layout.offset(DiffSide::New, 0.0, 1.0), 0.0);
        assert_eq!(layout.offset(DiffSide::Old, 4.0, 1.0), 2.0);
        assert_eq!(layout.offset(DiffSide::New, 4.0, 1.0), 4.0);
        let left = layout.offset(DiffSide::Old, 2.5, 1.0);
        let right = layout.offset(DiffSide::New, 2.5, 1.0);
        assert!(right > left);
        assert!((layout.offset(DiffSide::New, 2.51, 1.0) - right).abs() < 0.02);
    }
}
