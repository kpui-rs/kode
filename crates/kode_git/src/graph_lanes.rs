// @author kongweiguang

//! Deterministic, bounded multi-lane commit graph layout for virtualized log rows.

/// Maximum number of concurrent visual rails emitted for any commit graph row.
pub const MAX_VISIBLE_LANES: usize = 8;

/// Visual lane index used to aggregate all logical lanes beyond `MAX_VISIBLE_LANES`.
const OVERFLOW_LANE_USIZE: usize = MAX_VISIBLE_LANES - 1;
const OVERFLOW_LANE_U8: u8 = 7;

/// Visual lane layout for a single commit row in topological display order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphRowLayout {
    /// Visual lane index containing the commit node dot (`0..MAX_VISIBLE_LANES`).
    pub node_lane: u8,
    /// Number of visual lane columns active on this row (`1..=MAX_VISIBLE_LANES`).
    pub active_lanes: u8,
    /// Sorted, deduplicated visual lane indices entering from the previous row.
    pub incoming_lanes: Vec<u8>,
    /// Sorted, deduplicated visual lane indices exiting toward the next row.
    pub outgoing_lanes: Vec<u8>,
    /// `true` when at least one logical lane overflowed into lane `7`.
    pub overflowed: bool,
    /// Deterministic palette index (`0..MAX_VISIBLE_LANES`) for the commit node and rail.
    pub color_index: u8,
}

#[derive(Clone, Copy, Debug)]
struct LogicalLane<'a> {
    expected_oid: Option<&'a str>,
    color_index: u8,
}

struct LaneAllocator<'a> {
    lanes: Vec<LogicalLane<'a>>,
    next_color: u8,
}

impl<'a> LaneAllocator<'a> {
    fn new() -> Self {
        Self {
            lanes: Vec::new(),
            next_color: 0,
        }
    }

    /// Lays out one commit row without lookahead so prefixes remain stable across pages.
    fn place_commit(&mut self, oid: &'a str, parents: &'a [String]) -> GraphRowLayout {
        let (incoming_lanes, incoming_overflow) = self.project_occupied_lanes();
        let matched: Vec<usize> = self
            .lanes
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| (slot.expected_oid == Some(oid)).then_some(idx))
            .collect();

        let (node_logical, color_index) = if let Some(&primary) = matched.first() {
            let color = self.lanes[primary].color_index;
            for &dup in matched.iter().skip(1) {
                self.lanes[dup].expected_oid = None;
            }
            (primary, color)
        } else {
            let lane = self.alloc_lane();
            (lane, self.lanes[lane].color_index)
        };

        self.propagate_parents(oid, node_logical, parents);
        self.trim_trailing_empty();

        let (outgoing_lanes, outgoing_overflow) = self.project_occupied_lanes();
        let node_lane = clamp_lane(node_logical);
        let node_overflow = node_logical >= MAX_VISIBLE_LANES;
        let max_lane = incoming_lanes
            .iter()
            .chain(outgoing_lanes.iter())
            .copied()
            .fold(node_lane, u8::max);

        GraphRowLayout {
            node_lane,
            active_lanes: max_lane.saturating_add(1).min(OVERFLOW_LANE_U8 + 1),
            incoming_lanes,
            outgoing_lanes,
            overflowed: incoming_overflow || outgoing_overflow || node_overflow,
            color_index,
        }
    }

    /// Propagates first-parent continuation on the commit's rail and allocates rails for merges.
    fn propagate_parents(&mut self, oid: &'a str, node_logical: usize, parents: &'a [String]) {
        let mut assigned_primary = false;
        for parent in parents {
            let parent_oid = parent.as_str();
            if parent_oid == oid {
                continue;
            }
            if !assigned_primary {
                assigned_primary = true;
                if self.find_lane(parent_oid).is_some() {
                    self.lanes[node_logical].expected_oid = None;
                } else {
                    self.lanes[node_logical].expected_oid = Some(parent_oid);
                }
            } else if self.find_lane(parent_oid).is_none() {
                let target = self.alloc_lane();
                self.lanes[target].expected_oid = Some(parent_oid);
            }
        }
        if !assigned_primary {
            self.lanes[node_logical].expected_oid = None;
        }
    }

    fn find_lane(&self, oid: &str) -> Option<usize> {
        self.lanes
            .iter()
            .position(|slot| slot.expected_oid == Some(oid))
    }

    /// Reuses the lowest free logical slot to keep lane counts compact after merges converge.
    fn alloc_lane(&mut self) -> usize {
        let color = self.next_color % (OVERFLOW_LANE_U8 + 1);
        self.next_color = self.next_color.wrapping_add(1);
        if let Some(free) = self
            .lanes
            .iter()
            .position(|slot| slot.expected_oid.is_none())
        {
            self.lanes[free].color_index = color;
            return free;
        }
        let idx = self.lanes.len();
        self.lanes.push(LogicalLane {
            expected_oid: None,
            color_index: color,
        });
        idx
    }

    fn trim_trailing_empty(&mut self) {
        while matches!(self.lanes.last(), Some(slot) if slot.expected_oid.is_none()) {
            self.lanes.pop();
        }
    }

    fn project_occupied_lanes(&self) -> (Vec<u8>, bool) {
        let mut visible = Vec::new();
        let mut overflowed = false;
        for (idx, slot) in self.lanes.iter().enumerate() {
            if slot.expected_oid.is_none() {
                continue;
            }
            if idx >= MAX_VISIBLE_LANES {
                overflowed = true;
            }
            let lane = clamp_lane(idx);
            if visible.last().copied() != Some(lane) {
                visible.push(lane);
            }
        }
        (visible, overflowed)
    }
}

/// Projects any logical lane index into `0..MAX_VISIBLE_LANES`, clamping overflow into lane `7`.
fn clamp_lane(logical: usize) -> u8 {
    u8::try_from(logical.min(OVERFLOW_LANE_USIZE)).unwrap_or(OVERFLOW_LANE_U8)
}

/// Computes deterministic, bounded graph row layouts for `(oid, parent_oids)` in display order.
///
/// The allocator is strictly forward-only with zero lookahead, so appending additional pages
/// of commits never mutates the lane assignment of previously laid-out rows. Active rails are
/// capped at `MAX_VISIBLE_LANES` (`8`); any overflow aggregates into lane `7` with
/// `overflowed = true`.
#[must_use]
pub fn compute_commit_graph_lanes(commits: &[(String, Vec<String>)]) -> Vec<GraphRowLayout> {
    let mut allocator = LaneAllocator::new();
    let mut layouts = Vec::with_capacity(commits.len());
    for (oid, parents) in commits {
        layouts.push(allocator.place_commit(oid.as_str(), parents));
    }
    layouts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(oid: &str, parents: &[&str]) -> (String, Vec<String>) {
        (
            oid.to_owned(),
            parents.iter().map(|parent| (*parent).to_owned()).collect(),
        )
    }

    fn assert_row_invariants(row: &GraphRowLayout) {
        assert!((row.node_lane as usize) < MAX_VISIBLE_LANES);
        assert!(row.active_lanes >= 1);
        assert!((row.active_lanes as usize) <= MAX_VISIBLE_LANES);
        assert!((row.color_index as usize) < MAX_VISIBLE_LANES);
        for window in row.incoming_lanes.windows(2) {
            assert!(
                window[0] < window[1],
                "incoming not sorted/deduped: {row:?}"
            );
        }
        for window in row.outgoing_lanes.windows(2) {
            assert!(
                window[0] < window[1],
                "outgoing not sorted/deduped: {row:?}"
            );
        }
        assert!(
            row.incoming_lanes
                .iter()
                .all(|&lane| (lane as usize) < MAX_VISIBLE_LANES)
        );
        assert!(
            row.outgoing_lanes
                .iter()
                .all(|&lane| (lane as usize) < MAX_VISIBLE_LANES)
        );
    }

    #[test]
    fn linear_chain_stays_on_lane_zero() {
        let commits = vec![
            commit("c3", &["c2"]),
            commit("c2", &["c1"]),
            commit("c1", &[]),
        ];
        let rows = compute_commit_graph_lanes(&commits);
        assert_eq!(rows.len(), 3);
        for row in &rows {
            assert_row_invariants(row);
            assert_eq!(row.node_lane, 0);
            assert_eq!(row.active_lanes, 1);
            assert!(!row.overflowed);
            assert_eq!(row.color_index, rows[0].color_index);
        }
        assert!(rows[0].incoming_lanes.is_empty());
        assert_eq!(rows[0].outgoing_lanes, vec![0]);
        assert_eq!(rows[1].incoming_lanes, vec![0]);
        assert_eq!(rows[1].outgoing_lanes, vec![0]);
        assert_eq!(rows[2].incoming_lanes, vec![0]);
        assert!(rows[2].outgoing_lanes.is_empty());
    }

    #[test]
    fn simple_branch_and_merge_converge_cleanly() {
        let commits = vec![
            commit("merge", &["main_a", "feat_b"]),
            commit("main_a", &["base"]),
            commit("feat_b", &["base"]),
            commit("base", &[]),
        ];
        let rows = compute_commit_graph_lanes(&commits);
        assert_eq!(rows.len(), 4);
        for row in &rows {
            assert_row_invariants(row);
            assert!(!row.overflowed);
        }
        assert_eq!(rows[0].node_lane, 0);
        assert_eq!(rows[0].outgoing_lanes, vec![0, 1]);
        assert_eq!(rows[0].active_lanes, 2);

        assert_eq!(rows[1].node_lane, 0);
        assert_eq!(rows[1].incoming_lanes, vec![0, 1]);
        assert_eq!(rows[1].outgoing_lanes, vec![0, 1]);

        assert_eq!(rows[2].node_lane, 1);
        assert_eq!(rows[2].incoming_lanes, vec![0, 1]);
        assert_eq!(rows[2].outgoing_lanes, vec![0]);
        assert_ne!(rows[2].color_index, rows[1].color_index);

        assert_eq!(rows[3].node_lane, 0);
        assert_eq!(rows[3].incoming_lanes, vec![0]);
        assert!(rows[3].outgoing_lanes.is_empty());
    }

    #[test]
    fn octopus_merge_assigns_distinct_lanes_to_all_parents() {
        let commits = vec![
            commit("octo", &["p1", "p2", "p3", "p4"]),
            commit("p1", &["root"]),
            commit("p2", &["root"]),
            commit("p3", &["root"]),
            commit("p4", &["root"]),
            commit("root", &[]),
        ];
        let rows = compute_commit_graph_lanes(&commits);
        assert_eq!(rows.len(), 6);
        for row in &rows {
            assert_row_invariants(row);
            assert!(!row.overflowed);
        }
        assert_eq!(rows[0].outgoing_lanes, vec![0, 1, 2, 3]);
        assert_eq!(rows[0].active_lanes, 4);
        assert_eq!(rows[1].node_lane, 0);
        assert_eq!(rows[2].node_lane, 1);
        assert_eq!(rows[3].node_lane, 2);
        assert_eq!(rows[4].node_lane, 3);
        assert_eq!(rows[5].node_lane, 0);
        assert!(rows[5].outgoing_lanes.is_empty());
    }

    #[test]
    fn root_and_missing_shallow_parents_and_page_prefix_stability() {
        let commits = vec![
            commit("tip_a", &["missing_parent_a"]),
            commit("orphan_root", &[]),
            commit("tip_b", &["missing_parent_b"]),
            commit("self_loop", &["self_loop"]),
        ];
        let full = compute_commit_graph_lanes(&commits);
        assert_eq!(full.len(), 4);
        for row in &full {
            assert_row_invariants(row);
            assert!(!row.overflowed);
        }
        // Prefix stability across incremental page loads.
        for prefix_len in 0..=commits.len() {
            let partial = compute_commit_graph_lanes(&commits[..prefix_len]);
            assert_eq!(partial.as_slice(), &full[..prefix_len]);
        }
        // Self-parent does not leak a lane.
        assert_eq!(full[3].outgoing_lanes, full[2].outgoing_lanes);
    }

    #[test]
    fn more_than_ten_concurrent_branches_aggregate_into_lane_seven() {
        let mut commits = Vec::new();
        for idx in 0..12_usize {
            let oid = format!("branch_{idx}");
            let parent = format!("shallow_parent_{idx}");
            commits.push((oid, vec![parent]));
        }
        let rows = compute_commit_graph_lanes(&commits);
        assert_eq!(rows.len(), 12);
        for (idx, row) in rows.iter().enumerate() {
            assert_row_invariants(row);
            if idx < MAX_VISIBLE_LANES {
                assert_eq!(row.node_lane, u8::try_from(idx).unwrap_or(OVERFLOW_LANE_U8));
                assert!(!row.overflowed);
            } else {
                assert_eq!(row.node_lane, OVERFLOW_LANE_U8);
                assert_eq!(
                    row.active_lanes,
                    u8::try_from(MAX_VISIBLE_LANES).unwrap_or(8)
                );
                assert!(row.overflowed);
                assert_eq!(row.outgoing_lanes, vec![0, 1, 2, 3, 4, 5, 6, 7]);
            }
        }
    }
}
