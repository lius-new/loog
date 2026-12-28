//! The folders that stay at the top of the file tree while what they hold is
//! scrolled past them.

use crate::ui::explorer::Row;

/// The folders held over `rows` of `height`, scrolled by `scroll`: which row
/// each is and how far below the top of the list it stands, the outermost
/// first. A folder stands one row under the one it is in, and what follows its
/// last row pushes it out.
pub(crate) fn pinned(rows: &[Row], scroll: f32, height: f32) -> Vec<(usize, f32)> {
    pinned_of(rows.len(), |at| rows[at].depth, |at| rows[at].is_dir && rows[at].expanded, scroll, height)
}

/// [`pinned`] for any tree of rows: `depth` of each, and whether it is an open
/// folder.
pub(crate) fn pinned_of(
    count: usize,
    depth_of: impl Fn(usize) -> usize,
    open: impl Fn(usize) -> bool,
    scroll: f32,
    height: f32,
) -> Vec<(usize, f32)> {
    if scroll <= 0.0 {
        return Vec::new();
    }
    // The last row to have reached the place it would be held at.
    let reached = (0..count).take_while(|&at| at.saturating_sub(depth_of(at)) as f32 * height < scroll);
    let Some(last) = reached.last() else { return Vec::new() };
    let mut chain = Vec::new();
    if open(last) {
        chain.push(last);
    }
    let mut depth = depth_of(last);
    for at in (0..last).rev() {
        if depth_of(at) < depth {
            depth = depth_of(at);
            chain.push(at);
        }
    }
    chain
        .into_iter()
        .rev()
        .filter_map(|at| {
            let depth = depth_of(at);
            let end = (at + 1..count).find(|&next| depth_of(next) <= depth).unwrap_or(count);
            let top = (depth as f32 * height).min(end as f32 * height - scroll - height);
            (top > -height && at as f32 * height - scroll < top).then_some((at, top))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(depth: usize, is_dir: bool) -> Row {
        Row { path: Default::default(), name: String::new(), depth, is_dir, expanded: is_dir }
    }

    #[test]
    fn folders_stack_and_are_pushed_out() {
        // a/ { b/ { two files } file }, c/ { file }
        let rows = [row(0, true), row(1, true), row(2, false), row(2, false), row(1, false), row(0, true), row(1, false)];
        assert_eq!(pinned(&rows, 0.0, 10.0), []);
        assert_eq!(pinned(&rows, 5.0, 10.0), [(0, 0.0), (1, 10.0)]);
        // The inner folder is pushed up by what follows it, the outer stays.
        assert_eq!(pinned(&rows, 25.0, 10.0), [(0, 0.0), (1, 5.0)]);
        assert_eq!(pinned(&rows, 45.0, 10.0), [(0, -5.0)]);
        assert_eq!(pinned(&rows, 55.0, 10.0), [(5, 0.0)]);
    }
}

/// How far the guides of a list have come in for the pointer over `area`.
pub(crate) fn guides_pointed(ui: &mut loog_ui::core::Ui, name: &str, area: loog_render::Rect, covered: bool) -> f32 {
    let (x, y) = ui.hover_at();
    let on = !covered && area.contains(x, y);
    ui.fade(loog_ui::core::id(name), loog_ui::motion::channel::HOVER, on, loog_ui::motion::HOVER)
}

/// Which guides of a tree show. The one of the row in front is brighter and
/// always there; the others come while the pointer is over the list.
#[derive(Default)]
pub(crate) struct Guides {
    /// How far the pointer's arrival has brought the others in.
    pointed: f32,
    /// The guide of the row in front, and the rows it runs beside.
    active: Option<(usize, std::ops::Range<usize>)>,
}

impl Guides {
    /// For rows of these depths, with `current` the row in front and whether it
    /// is an open folder, which then has its own guide. `level` gives the guide
    /// a folder's row has, or the top of the tree for `None`.
    pub(crate) fn new(
        pointed: f32,
        count: usize,
        depth: impl Fn(usize) -> usize,
        current: Option<(usize, bool)>,
        level: impl Fn(Option<usize>) -> Option<usize>,
    ) -> Self {
        let active = current.and_then(|(at, open)| {
            let folder = if open { Some(at) } else { (0..at).rev().find(|&up| depth(up) < depth(at)) };
            let start = folder.map_or(0, |folder| folder + 1);
            let end = folder.and_then(|folder| (start..count).find(|&row| depth(row) <= depth(folder))).unwrap_or(count);
            Some((level(folder.map(&depth))?, start..end))
        });
        Self { pointed, active }
    }

    /// The colour of the guide at `level` beside `row`, if it shows.
    pub(crate) fn color(&self, row: usize, level: usize) -> Option<loog_render::Color> {
        if self.active.as_ref().is_some_and(|(own, rows)| *own == level && rows.contains(&row)) {
            Some(crate::ui::theme::c().text_ghost)
        } else {
            (self.pointed > 0.0).then(|| crate::ui::theme::c().border.fade(self.pointed))
        }
    }
}
