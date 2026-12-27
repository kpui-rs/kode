// @author kongweiguang

//! Small vector helpers for Git Log lane rails and commit markers.

use kpui::types::{Color, Point, Px, VectorCommand};

use super::{
    EDGE_STROKE_PX, GraphRowLayout, LANE_WIDTH_PX, MERGE_DOT_RADIUS_PX,
    MERGE_NODE_RADIUS_PX, MERGE_RING_GAP_PX, NODE_RADIUS_PX, ROW_HEIGHT_PX, RowGraphStyle,
    RowNodeStyle, idea_lane_color,
};

/// Emits vertical pass-through rails for lanes that continue through the row.
pub(super) fn append_incoming_rails(layout: &GraphRowLayout, commands: &mut Vec<VectorCommand>) {
    for &lane in &layout.incoming_lanes {
        let x = (f32::from(lane) + 0.5) * LANE_WIDTH_PX;
        let to_y = if layout.outgoing_lanes.contains(&lane) {
            ROW_HEIGHT_PX
        } else {
            ROW_HEIGHT_PX * 0.5
        };
        commands.push(VectorCommand::Line {
            from: Point::new(Px(x), Px(0.0)),
            to: Point::new(Px(x), Px(to_y)),
            stroke_width: EDGE_STROKE_PX,
            color: idea_lane_color(lane, 0.9),
        });
    }
}

/// Emits straight or cubic branch edges in slot-local coordinates.
pub(super) fn append_outgoing_edges(layout: &GraphRowLayout, commands: &mut Vec<VectorCommand>) {
    for edge in &layout.edges {
        let color = idea_lane_color(edge.color_index, 1.0);
        let x1 = (f32::from(edge.from_lane) + 0.5) * LANE_WIDTH_PX;
        let x2 = (f32::from(edge.to_lane) + 0.5) * LANE_WIDTH_PX;
        let y1 = ROW_HEIGHT_PX * 0.5;
        let y2 = ROW_HEIGHT_PX;
        if (x1 - x2).abs() < 0.25 {
            commands.push(VectorCommand::Line {
                from: Point::new(Px(x1), Px(y1)),
                to: Point::new(Px(x2), Px(y2)),
                stroke_width: EDGE_STROKE_PX,
                color,
            });
        } else {
            let mid_y = (y1 + y2) * 0.5;
            commands.push(VectorCommand::StrokePolyline {
                points: super::sample_cubic_bezier((x1, y1), (x1, mid_y), (x2, mid_y), (x2, y2), 8),
                stroke_width: EDGE_STROKE_PX,
                color,
            });
        }
    }
}

/// Emits the HEAD, merge, or ordinary node marker for one commit row.
pub(super) fn append_commit_marker(
    layout: &GraphRowLayout,
    opts: RowGraphStyle,
    marker: RowNodeStyle,
    commands: &mut Vec<VectorCommand>,
) {
    let cx = (f32::from(layout.node_lane) + 0.5) * LANE_WIDTH_PX;
    let cy = ROW_HEIGHT_PX * 0.5;
    let color = idea_lane_color(layout.color_index, 1.0);
    if marker.is_head {
        append_head_marker(cx, cy, color, commands);
    } else if opts.is_merge_commit {
        append_merge_marker(cx, cy, color, marker.background, commands);
    } else {
        append_plain_marker(cx, cy, color, commands);
    }
}

/// Draws two background-independent rings and the filled HEAD center dot.
fn append_head_marker(cx: f32, cy: f32, color: Color, commands: &mut Vec<VectorCommand>) {
    commands.push(VectorCommand::StrokePolyline {
        points: sample_circle(cx, cy, MERGE_NODE_RADIUS_PX + 0.5, 16),
        stroke_width: Px(1.0),
        color,
    });
    commands.push(VectorCommand::StrokePolyline {
        points: sample_circle(cx, cy, MERGE_NODE_RADIUS_PX - 1.5, 16),
        stroke_width: Px(0.9),
        color,
    });
    commands.push(VectorCommand::FillCircle {
        center: Point::new(Px(cx), Px(cy)),
        radius: MERGE_DOT_RADIUS_PX,
        color,
    });
}

/// Draws the hollow merge marker over its active row surface.
fn append_merge_marker(
    cx: f32,
    cy: f32,
    color: Color,
    background: Color,
    commands: &mut Vec<VectorCommand>,
) {
    commands.push(VectorCommand::FillCircle {
        center: Point::new(Px(cx), Px(cy)),
        radius: Px(MERGE_NODE_RADIUS_PX),
        color,
    });
    commands.push(VectorCommand::FillCircle {
        center: Point::new(Px(cx), Px(cy)),
        radius: Px(MERGE_NODE_RADIUS_PX - MERGE_RING_GAP_PX),
        color: background,
    });
    commands.push(VectorCommand::FillCircle {
        center: Point::new(Px(cx), Px(cy)),
        radius: MERGE_DOT_RADIUS_PX,
        color,
    });
}

/// Draws an ordinary commit dot with a low-opacity outer edge.
fn append_plain_marker(cx: f32, cy: f32, color: Color, commands: &mut Vec<VectorCommand>) {
    commands.push(VectorCommand::FillCircle {
        center: Point::new(Px(cx), Px(cy)),
        radius: Px(NODE_RADIUS_PX + 0.8),
        color: kpui::kit::with_alpha(color, 0.42),
    });
    commands.push(VectorCommand::FillCircle {
        center: Point::new(Px(cx), Px(cy)),
        radius: Px(NODE_RADIUS_PX),
        color,
    });
}

/// Samples a closed circle as joined capsule segments for row-background independent rings.
fn sample_circle(cx: f32, cy: f32, radius: f32, segments: usize) -> Vec<Point<Px>> {
    let count = segments.max(3);
    let mut points: Vec<Point<Px>> = (0..count)
        .map(|index| {
            let angle = core::f32::consts::TAU * index as f32 / count as f32;
            Point::new(Px(cx + radius * angle.cos()), Px(cy + radius * angle.sin()))
        })
        .collect();
    if let Some(first) = points.first().copied() {
        points.push(first);
    }
    points
}
