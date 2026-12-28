//! The folders that stay at the top of the file tree while what they hold is
//! scrolled past them.

use crate::ui::explorer::Row;

/// The folders held over `rows` of `height`, scrolled by `scroll`: which row
/// each is and how far below the top of the list it stands, the outermost
/// first. A folder stands one row under the one it is in, and what follows its
/// last row pushes it out.
pub(crate) fn pinned(rows: &[Row], scroll: f32, height: f32) -> Vec<(usize, f32)> {
    if scroll <= 0.0 {
        return Vec::new();
    }
    // The last row to have reached the place it would be held at.
    let reached = rows.iter().enumerate().take_while(|(at, row)| at.saturating_sub(row.depth) as f32 * height < scroll);
    let Some((last, row)) = reached.last() else { return Vec::new() };
    let mut chain = Vec::new();
    if row.is_dir && row.expanded {
        chain.push(last);
    }
    let mut depth = row.depth;
    for at in (0..last).rev() {
        if rows[at].depth < depth {
            depth = rows[at].depth;
            chain.push(at);
        }
    }
    chain
        .into_iter()
        .rev()
        .filter_map(|at| {
            let depth = rows[at].depth;
            let end = rows[at + 1..].iter().position(|row| row.depth <= depth).map_or(rows.len(), |more| at + 1 + more);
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
