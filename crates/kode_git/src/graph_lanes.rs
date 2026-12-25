// @author kongweiguang

//! Deterministic, bounded 10-lane commit graph layout with cross-page incremental stability.

/// Maximum number of concurrent visual rails emitted for any commit graph row.
pub const MAX_VISIBLE_LANES: usize = 10;

/// Visual lane index used to aggregate all logical lanes beyond `MAX_VISIBLE_LANES`.
const OVERFLOW_LANE_USIZE: usize = MAX_VISIBLE_LANES - 1;
const OVERFLOW_LANE_U8: u8 = 9;

/// Stable identifier and visual metadata for one directed edge in the commit graph.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GraphEdgeKey {
    /// Source commit OID (child row at top of segment).
    pub from_oid: String,
    /// Target commit OID (parent row expected below).
    pub to_oid: String,
    /// Visual lane index where the edge originates (`0..MAX_VISIBLE_LANES`).
    pub from_lane: u8,
    /// Visual lane index where the edge enters the next row (`0..MAX_VISIBLE_LANES`).
    pub to_lane: u8,
    /// Deterministic palette index (`0..MAX_VISIBLE_LANES`).
    pub color_index: u8,
    /// `true` when the edge represents a merge or fork transition across lanes.
    pub is_merge: bool,
}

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
    /// `true` when at least one logical lane overflowed into lane `9`.
    pub overflowed: bool,
    /// Deterministic palette index (`0..MAX_VISIBLE_LANES`) for the commit node and rail.
    pub color_index: u8,
    /// Directed edges emanating from this commit or merging duplicate rails into it.
    pub edges: Vec<GraphEdgeKey>,
}

/// Serializable slot state carried across incremental page loads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogicalLaneState {
    /// Parent commit OID awaited on this logical rail, if occupied.
    pub expected_oid: Option<String>,
    /// Palette index (`0..MAX_VISIBLE_LANES`) assigned when this rail was allocated.
    pub color_index: u8,
}

/// Forward-only, zero-lookahead 10-lane allocator preserving identical output across page splits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaneAllocatorState {
    lanes: Vec<LogicalLaneState>,
    next_color: u8,
}

impl LaneAllocatorState {
    /// Creates an empty allocator state positioned before row 0.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            lanes: Vec::new(),
            next_color: 0,
        }
    }

    /// Returns the currently active logical rails awaiting continuation on the next page.
    #[must_use]
    pub fn lanes(&self) -> &[LogicalLaneState] {
        &self.lanes
    }

    /// Places one commit row in topological order without lookahead, advancing internal state.
    pub fn place_commit(&mut self, oid: &str, parents: &[String]) -> GraphRowLayout {
        let (incoming_lanes, incoming_overflow) = self.project_occupied_lanes();
        let matched: Vec<usize> = self
            .lanes
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| (slot.expected_oid.as_deref() == Some(oid)).then_some(idx))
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

        let node_lane = clamp_lane(node_logical);
        let mut edges = Vec::new();
        for &dup in matched.iter().skip(1) {
            edges.push(GraphEdgeKey {
                from_oid: oid.to_owned(),
                to_oid: oid.to_owned(),
                from_lane: clamp_lane(dup),
                to_lane: node_lane,
                color_index: self.lanes[dup].color_index,
                is_merge: true,
            });
        }

        self.propagate_parents(oid, node_logical, node_lane, color_index, parents, &mut edges);
        self.trim_trailing_empty();

        let (outgoing_lanes, outgoing_overflow) = self.project_occupied_lanes();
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
            edges,
        }
    }

    /// Lays out an ordered batch of `(oid, parent_oids)` rows continuing from current state.
    pub fn push_batch(&mut self, commits: &[(String, Vec<String>)]) -> Vec<GraphRowLayout> {
        let mut layouts = Vec::with_capacity(commits.len());
        for (oid, parents) in commits {
            layouts.push(self.place_commit(oid.as_str(), parents));
        }
        layouts
    }

    /// Propagates first-parent continuation on the commit's rail and allocates rails for merges.
    fn propagate_parents(
        &mut self,
        oid: &str,
        node_logical: usize,
        node_lane: u8,
        node_color: u8,
        parents: &[String],
        edges: &mut Vec<GraphEdgeKey>,
    ) {
        let mut assigned_primary = false;
        for parent in parents {
            let parent_oid = parent.as_str();
            if parent_oid == oid {
                continue;
            }
            if !assigned_primary {
                assigned_primary = true;
                if let Some(existing) = self.find_lane(parent_oid) {
                    self.lanes[node_logical].expected_oid = None;
                    let to_lane = clamp_lane(existing);
                    edges.push(GraphEdgeKey {
                        from_oid: oid.to_owned(),
                        to_oid: parent_oid.to_owned(),
                        from_lane: node_lane,
                        to_lane,
                        color_index: node_color,
                        is_merge: to_lane != node_lane,
                    });
                } else {
                    self.lanes[node_logical].expected_oid = Some(parent_oid.to_owned());
                    edges.push(GraphEdgeKey {
                        from_oid: oid.to_owned(),
                        to_oid: parent_oid.to_owned(),
                        from_lane: node_lane,
                        to_lane: node_lane,
                        color_index: node_color,
                        is_merge: false,
                    });
                }
            } else {
                let target = if let Some(existing) = self.find_lane(parent_oid) {
                    existing
                } else {
                    let slot = self.alloc_lane();
                    self.lanes[slot].expected_oid = Some(parent_oid.to_owned());
                    slot
                };
                edges.push(GraphEdgeKey {
                    from_oid: oid.to_owned(),
                    to_oid: parent_oid.to_owned(),
                    from_lane: node_lane,
                    to_lane: clamp_lane(target),
                    color_index: self.lanes[target].color_index,
                    is_merge: true,
                });
            }
        }
        if !assigned_primary {
            self.lanes[node_logical].expected_oid = None;
        }
    }

    fn find_lane(&self, oid: &str) -> Option<usize> {
        self.lanes
            .iter()
            .position(|slot| slot.expected_oid.as_deref() == Some(oid))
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
        self.lanes.push(LogicalLaneState {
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

/// Projects any logical lane index into `0..MAX_VISIBLE_LANES`, clamping overflow into lane `9`.
fn clamp_lane(logical: usize) -> u8 {
    u8::try_from(logical.min(OVERFLOW_LANE_USIZE)).unwrap_or(OVERFLOW_LANE_U8)
}

/// Computes deterministic, bounded 10-lane graph row layouts for `(oid, parent_oids)`.
///
/// The allocator is strictly forward-only with zero lookahead, so appending additional pages
/// of commits never mutates the lane assignment of previously laid-out rows. Active rails are
/// capped at `MAX_VISIBLE_LANES` (`10`); any overflow aggregates into lane `9` with
/// `overflowed = true`.
#[must_use]
pub fn compute_commit_graph_lanes(commits: &[(String, Vec<String>)]) -> Vec<GraphRowLayout> {
    let mut state = LaneAllocatorState::new();
    state.push_batch(commits)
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
        assert_eq!(rows[0].edges.len(), 1);
        assert_eq!(rows[0].edges[0].to_oid, "c2");
        assert_eq!(rows[2].outgoing_lanes, Vec::<u8>::new());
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
        assert_eq!(rows[0].edges.len(), 2);
        assert!(rows[0].edges[1].is_merge);
        assert_eq!(rows[2].node_lane, 1);
        assert_eq!(rows[2].outgoing_lanes, vec![0]);
        assert_ne!(rows[2].color_index, rows[1].color_index);
        assert_eq!(rows[3].node_lane, 0);
    }

    #[test]
    fn more_than_ten_concurrent_branches_aggregate_into_lane_nine() {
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
                    u8::try_from(MAX_VISIBLE_LANES).unwrap_or(10)
                );
                assert!(row.overflowed);
                assert_eq!(row.outgoing_lanes, vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
            }
        }
    }

    #[test]
    fn ten_lane_incremental_stability() {
        let mut commits = Vec::with_capacity(1_000);
        for i in 0..1_000_usize {
            let oid = format!("c{i:04}");
            let parents = if i == 999 {
                Vec::new()
            } else if i % 7 == 0 && i + 3 < 1_000 {
                vec![format!("c{:04}", i + 1), format!("c{:04}", i + 3)]
            } else {
                vec![format!("c{:04}", i + 1)]
            };
            commits.push((oid, parents));
        }

        let one_shot = compute_commit_graph_lanes(&commits);
        let mut state = LaneAllocatorState::new();
        let mut split = state.push_batch(&commits[..500]);
        let page_two = state.push_batch(&commits[500..]);
        split.extend(page_two);

        assert_eq!(one_shot.len(), 1_000);
        assert_eq!(split.len(), 1_000);
        for idx in 0..1_000 {
            assert_eq!(split[idx].node_lane, one_shot[idx].node_lane, "row {idx}");
            assert_eq!(
                split[idx].color_index, one_shot[idx].color_index,
                "color {idx}"
            );
            assert_eq!(split[idx], one_shot[idx], "layout {idx}");
        }
    }
}
