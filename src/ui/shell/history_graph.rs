//! Which lane each commit of the history sits in, worked out from its parents.

use crate::features::git::CommitSummary;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Track {
    pub(super) lane: usize,
    pub(super) color: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Edge {
    pub(super) from: usize,
    pub(super) to: usize,
    pub(super) color: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) node: Track,
    /// A child's line reaches the node from above.
    pub(super) from_child: bool,
    /// Lanes that pass the row by.
    pub(super) passing: Vec<Track>,
    /// The node's lines to its parents.
    pub(super) edges: Vec<Edge>,
}

struct Pending<'a> {
    oid: &'a str,
    color: usize,
}

/// The first empty lane, or a new one.
fn vacant(pending: &mut Vec<Option<Pending<'_>>>) -> usize {
    pending.iter().position(Option::is_none).unwrap_or_else(|| {
        pending.push(None);
        pending.len() - 1
    })
}

/// The rows of the commits, newest first, and the number of lanes they take.
pub(super) fn layout(commits: &[CommitSummary]) -> (Vec<Row>, usize) {
    // What each lane is waiting to reach.
    let mut pending: Vec<Option<Pending<'_>>> = Vec::new();
    let mut colors = 0;
    let mut rows = Vec::with_capacity(commits.len());
    let mut lanes = 1;
    for commit in commits {
        let reserved = pending
            .iter()
            .position(|target| target.as_ref().is_some_and(|target| target.oid == commit.oid));
        let lane = reserved.unwrap_or_else(|| vacant(&mut pending));
        let color = pending[lane].take().map_or_else(
            || {
                colors += 1;
                colors - 1
            },
            |target| target.color,
        );
        let passing = pending
            .iter()
            .enumerate()
            .filter_map(|(lane, target)| Some(Track { lane, color: target.as_ref()?.color }))
            .collect();
        let mut edges = Vec::new();
        for (index, parent) in commit.parents.iter().enumerate() {
            if commit.parents[..index].contains(parent) {
                continue;
            }
            let existing = pending
                .iter()
                .position(|target| target.as_ref().is_some_and(|target| target.oid == parent));
            let to = existing.unwrap_or_else(|| {
                let to = if index == 0 && pending[lane].is_none() { lane } else { vacant(&mut pending) };
                let color = if index == 0 {
                    color
                } else {
                    colors += 1;
                    colors - 1
                };
                pending[to] = Some(Pending { oid: parent, color });
                to
            });
            let color = if index == 0 {
                color
            } else {
                pending[to].as_ref().map_or(color, |target| target.color)
            };
            edges.push(Edge { from: lane, to, color });
        }
        lanes = lanes.max(pending.len()).max(lane + 1);
        rows.push(Row {
            node: Track { lane, color },
            from_child: reserved.is_some(),
            passing,
            edges,
        });
    }
    (rows, lanes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(oid: &str, parents: &[&str]) -> CommitSummary {
        CommitSummary {
            oid: oid.into(),
            parents: parents.iter().map(|&p| p.into()).collect(),
            author: String::new(),
            author_email: String::new(),
            timestamp: 0,
            subject: String::new(),
            decorations: Vec::new(),
        }
    }

    #[test]
    fn a_merge_opens_a_lane_that_closes_at_the_fork() {
        let (rows, lanes) = layout(&[
            commit("m", &["a", "b"]),
            commit("a", &["r"]),
            commit("b", &["r"]),
            commit("r", &[]),
        ]);
        assert_eq!(lanes, 2);
        assert_eq!(rows.iter().map(|r| r.node.lane).collect::<Vec<_>>(), [0, 0, 1, 0]);
        // `b` joins the lane that already leads to the root.
        assert_eq!(rows[2].edges, [Edge { from: 1, to: 0, color: rows[2].node.color }]);
        assert!(!rows[0].from_child && rows[3].from_child);
    }
}
