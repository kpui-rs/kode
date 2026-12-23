// @author kongweiguang

//! Deterministic commit lanes and retained Bézier merge paths.

use std::collections::HashMap;

use kpui::canvas::CanvasPath;
use kpui::types::{Color, Point, Px};

/// Commit identity with parents ordered from primary to secondary ancestry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitNode {
    /// Stable repository commit identifier.
    pub id: u64,
    /// Parent commit IDs; merge and octopus parents remain in input order.
    pub parents: Vec<u64>,
}

/// One commit positioned in deterministic graph coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedCommit {
    /// Stable commit identifier.
    pub id: u64,
    /// Horizontal lane assigned by the graph builder.
    pub lane: usize,
    /// Content-space x coordinate.
    pub x: f32,
    /// Content-space y coordinate.
    pub y: f32,
}

/// Retained curve joining a child commit to one parent commit.
#[derive(Clone, Debug, PartialEq)]
pub struct CommitEdge {
    /// Child commit ID.
    pub child: u64,
    /// Parent commit ID.
    pub parent: u64,
    /// Lane occupied by the parent endpoint.
    pub parent_lane: usize,
    /// Retained cubic Bézier path command sequence.
    pub path: CanvasPath,
}

/// Structured graph layout failure.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphError {
    /// Lane or row spacing was non-finite or non-positive.
    InvalidSpacing,
    /// The input contains the same commit ID more than once.
    DuplicateCommit(u64),
    /// A generated retained curve failed geometry validation.
    InvalidPath,
}

/// Deterministic node, lane, and retained edge output for one commit history slice.
#[derive(Clone, Debug, PartialEq)]
pub struct CommitGraph {
    nodes: Vec<PositionedCommit>,
    edges: Vec<CommitEdge>,
    lane_count: usize,
}

impl CommitGraph {
    /// Returns commits in the caller's stable history order.
    #[must_use]
    pub fn nodes(&self) -> &[PositionedCommit] {
        &self.nodes
    }

    /// Returns one retained Bézier path for every parent relationship.
    #[must_use]
    pub fn edges(&self) -> &[CommitEdge] {
        &self.edges
    }

    /// Returns the number of horizontal lanes required by this graph.
    #[must_use]
    pub const fn lane_count(&self) -> usize {
        self.lane_count
    }
}

/// Places newest-first commits into stable lanes and emits curves for all merge parents.
pub fn build_commit_graph(
    commits: &[CommitNode],
    lane_width: f32,
    row_height: f32,
) -> Result<CommitGraph, GraphError> {
    if !lane_width.is_finite() || lane_width <= 0.0 || !row_height.is_finite() || row_height <= 0.0
    {
        return Err(GraphError::InvalidSpacing);
    }
    let mut positions_by_id = HashMap::<u64, PositionedCommit>::with_capacity(commits.len());
    let mut planned_lane = HashMap::<u64, usize>::new();
    let mut positioned = Vec::with_capacity(commits.len());
    let mut next_lane = 0_usize;
    for (row, commit) in commits.iter().enumerate() {
        if positions_by_id.contains_key(&commit.id) {
            return Err(GraphError::DuplicateCommit(commit.id));
        }
        let lane = planned_lane.remove(&commit.id).unwrap_or_else(|| {
            let lane = next_lane;
            next_lane = next_lane.saturating_add(1);
            lane
        });
        next_lane = next_lane.max(lane.saturating_add(1));
        let node = PositionedCommit {
            id: commit.id,
            lane,
            x: lane as f32 * lane_width,
            y: row as f32 * row_height,
        };
        positions_by_id.insert(commit.id, node);
        positioned.push(node);
        plan_parent_lanes(
            commit,
            lane,
            &positions_by_id,
            &mut planned_lane,
            &mut next_lane,
        );
    }
    let lane_count = next_lane.max(
        planned_lane
            .values()
            .copied()
            .max()
            .unwrap_or(0)
            .saturating_add(1),
    );
    let edges = build_edges(
        commits,
        &positions_by_id,
        &planned_lane,
        lane_width,
        row_height,
    )?;
    Ok(CommitGraph {
        nodes: positioned,
        edges,
        lane_count,
    })
}

/// Assigns the first unseen parent to the current lane and reserves distinct lanes for merge parents.
fn plan_parent_lanes(
    commit: &CommitNode,
    child_lane: usize,
    positioned: &HashMap<u64, PositionedCommit>,
    planned: &mut HashMap<u64, usize>,
    next_lane: &mut usize,
) {
    for (parent_index, parent) in commit.parents.iter().copied().enumerate() {
        if positioned.contains_key(&parent) || planned.contains_key(&parent) {
            continue;
        }
        let lane = if parent_index == 0 {
            child_lane
        } else {
            let lane = *next_lane;
            *next_lane = next_lane.saturating_add(1);
            lane
        };
        planned.insert(parent, lane);
    }
}

/// Builds one cubic path per parent, including parents outside the loaded history slice.
fn build_edges(
    commits: &[CommitNode],
    positioned: &HashMap<u64, PositionedCommit>,
    planned: &HashMap<u64, usize>,
    lane_width: f32,
    row_height: f32,
) -> Result<Vec<CommitEdge>, GraphError> {
    let mut edges = Vec::new();
    for (row, commit) in commits.iter().enumerate() {
        let Some(child) = positioned.get(&commit.id).copied() else {
            continue;
        };
        for parent in commit.parents.iter().copied() {
            let parent_lane = positioned.get(&parent).map_or_else(
                || planned.get(&parent).copied().unwrap_or(child.lane),
                |node| node.lane,
            );
            let endpoint = positioned
                .get(&parent)
                .copied()
                .unwrap_or(PositionedCommit {
                    id: parent,
                    lane: parent_lane,
                    x: parent_lane as f32 * lane_width,
                    y: row.saturating_add(1) as f32 * row_height,
                });
            let path = edge_path(child, endpoint)?;
            edges.push(CommitEdge {
                child: commit.id,
                parent,
                parent_lane,
                path,
            });
        }
    }
    Ok(edges)
}

/// Records a smooth, stable retained curve between two node centers.
fn edge_path(child: PositionedCommit, parent: PositionedCommit) -> Result<CanvasPath, GraphError> {
    let middle_y = (child.y + parent.y) * 0.5;
    let start = point(child.x, child.y);
    let control_a = point(child.x, middle_y);
    let control_b = point(parent.x, middle_y);
    let end = point(parent.x, parent.y);
    CanvasPath::new()
        .move_to(start)
        .and_then(|path| path.cubic_to(control_a, control_b, end))
        .and_then(|path| {
            path.with_stroke(
                Color::from_rgba8_unpremultiplied(96, 168, 255, 255),
                Px(2.0),
            )
        })
        .map_err(|_| GraphError::InvalidPath)
}

/// Converts finite layout coordinates to the KPUI content-space point type.
fn point(x: f32, y: f32) -> Point<Px> {
    Point::new(Px(x), Px(y))
}

#[cfg(test)]
mod tests;
