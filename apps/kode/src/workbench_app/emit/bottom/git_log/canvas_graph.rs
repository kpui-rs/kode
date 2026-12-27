// @author kongweiguang

//! 10-lane `kpui::canvas` Bezier commit graph geometry, SSOT palette, and live `VectorCommand` emission.

use kode_git::{GraphEdgeKey, GraphRowLayout, MAX_VISIBLE_LANES};
use kpui::canvas::CanvasPath;
use kpui::prelude::{NodeKey, SlotWriter, StyleId};
use kpui::types::{Color, Point, Px, VectorCommand};

use super::GIT_LOG_COMMIT_ROW_HEIGHT_PX as ROW_HEIGHT_PX;
pub(crate) use crate::workbench_app::chrome::tokens::{
    GRAPH_EDGE_STROKE_HOVER_PX as EDGE_STROKE_HOVER_PX,
    GRAPH_EDGE_STROKE_IDLE_PX as EDGE_STROKE_IDLE_PX, GRAPH_LANE_WIDTH_PX as LANE_WIDTH_PX,
    GRAPH_MERGE_NODE_RADIUS_PX as MERGE_NODE_RADIUS_PX, GRAPH_NODE_RADIUS_PX as NODE_RADIUS_PX,
    GRAPH_UNRELATED_EDGE_ALPHA as UNRELATED_EDGE_ALPHA,
};
use crate::workbench_app::chrome::tokens::{
    GRAPH_EDGE_STROKE_PX as EDGE_STROKE_PX, GRAPH_MERGE_DOT_RADIUS_PX as MERGE_DOT_RADIUS_PX,
    GRAPH_MERGE_RING_GAP_PX as MERGE_RING_GAP_PX,
};

const IDEA_LANE_PALETTE: [Color; 6] = [
    Color::from_rgba8_unpremultiplied(0x5B, 0x8F, 0xF9, 0xFF),
    Color::from_rgba8_unpremultiplied(0x9B, 0x7B, 0xF7, 0xFF),
    Color::from_rgba8_unpremultiplied(0x52, 0xB7, 0x88, 0xFF),
    Color::from_rgba8_unpremultiplied(0xE0, 0xA4, 0x58, 0xFF),
    Color::from_rgba8_unpremultiplied(0xE0, 0x6C, 0x75, 0xFF),
    Color::from_rgba8_unpremultiplied(0x56, 0xB6, 0xC2, 0xFF),
];

/// Returns the existing theme palette color used by retained `CanvasPath` APIs.
#[must_use]
pub(crate) fn lane_color(lane_index: u8, is_dark: bool, alpha: f32) -> Color {
    let table = if is_dark {
        crate::theme::kode_theme_presets::lanes_dark()
    } else {
        crate::theme::kode_theme_presets::lanes_light()
    };
    let base = table[(lane_index as usize) % MAX_VISIBLE_LANES];
    kpui::kit::with_alpha(base, alpha.clamp(0.0, 1.0))
}

/// Returns one of the six IDEA New UI lane colors for the live Git Log canvas.
#[must_use]
pub(crate) fn idea_lane_color(lane_index: u8, alpha: f32) -> Color {
    let base = IDEA_LANE_PALETTE[(lane_index as usize) % IDEA_LANE_PALETTE.len()];
    kpui::kit::with_alpha(base, alpha.clamp(0.0, 1.0))
}

/// Visual stroke parameters resolved for one edge after applying hover highlight state.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Retained CanvasPath hover-style API")
)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedEdgeStyle {
    pub(crate) width_px: f32,
    pub(crate) alpha: f32,
    pub(crate) highlighted: bool,
}

/// Resolves stroke width and opacity for `edge` given the currently hovered edge key.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Retained CanvasPath hover-style API")
)]
#[must_use]
pub(crate) fn resolve_edge_style(
    edge: &GraphEdgeKey,
    hovered: Option<&GraphEdgeKey>,
) -> ResolvedEdgeStyle {
    match hovered {
        None => ResolvedEdgeStyle {
            width_px: EDGE_STROKE_IDLE_PX,
            alpha: 1.0,
            highlighted: false,
        },
        Some(active) if active == edge => ResolvedEdgeStyle {
            width_px: EDGE_STROKE_HOVER_PX,
            alpha: 1.0,
            highlighted: true,
        },
        Some(_) => ResolvedEdgeStyle {
            width_px: EDGE_STROKE_IDLE_PX,
            alpha: UNRELATED_EDGE_ALPHA,
            highlighted: false,
        },
    }
}

/// Lightweight tooltip payload shown when hovering a continuous Bezier lane edge.
#[allow(
    dead_code,
    reason = "Consumed by hover tooltip emitter once canvas hit-testing lands"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GraphEdgeTooltip {
    pub(crate) short_oid: String,
    pub(crate) subject: String,
    pub(crate) branch_hint: Option<String>,
}

/// Builds a `kpui::canvas::CanvasPath` cubic Bezier curve for one row's outgoing edge.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained CanvasPath edge API"))]
#[must_use]
pub(crate) fn build_edge_bezier_path(
    edge: &GraphEdgeKey,
    row_top_y: f32,
    hovered: Option<&GraphEdgeKey>,
    is_dark: bool,
) -> Option<CanvasPath> {
    let style = resolve_edge_style(edge, hovered);
    let x1 = (f32::from(edge.from_lane) + 0.5) * LANE_WIDTH_PX;
    let x2 = (f32::from(edge.to_lane) + 0.5) * LANE_WIDTH_PX;
    let y1 = row_top_y + ROW_HEIGHT_PX * 0.5;
    let y2 = row_top_y + ROW_HEIGHT_PX;
    let mid_y = (y1 + y2) * 0.5;
    let color = lane_color(edge.color_index, is_dark, style.alpha);
    CanvasPath::new()
        .move_to(Point::new(Px(x1), Px(y1)))
        .and_then(|p| {
            p.cubic_to(
                Point::new(Px(x1), Px(mid_y)),
                Point::new(Px(x2), Px(mid_y)),
                Point::new(Px(x2), Px(y2)),
            )
        })
        .and_then(|p| p.with_stroke(color, Px(style.width_px)))
        .ok()
}

/// Visual options for building one commit row's retained `CanvasPath` list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowGraphStyle {
    pub(crate) is_merge_commit: bool,
    pub(crate) is_dark: bool,
}

/// Per-row marker inputs kept together to preserve the canvas emitter's narrow signature.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowNodeStyle {
    pub(crate) is_head: bool,
    pub(crate) background: Color,
}

/// Builds the retained `CanvasPath` list for one commit row (edges + node dot / merge ring).
#[cfg_attr(not(test), allow(dead_code, reason = "Retained CanvasPath row API"))]
#[must_use]
pub(crate) fn build_row_canvas_paths(
    layout: &GraphRowLayout,
    row_top_y: f32,
    opts: RowGraphStyle,
    hovered: Option<&GraphEdgeKey>,
) -> Vec<CanvasPath> {
    let mut paths = Vec::with_capacity(layout.edges.len() + 1);
    for edge in &layout.edges {
        if let Some(path) = build_edge_bezier_path(edge, row_top_y, hovered, opts.is_dark) {
            paths.push(path);
        }
    }
    let cx = (f32::from(layout.node_lane) + 0.5) * LANE_WIDTH_PX;
    let cy = row_top_y + ROW_HEIGHT_PX * 0.5;
    let radius = if opts.is_merge_commit {
        MERGE_NODE_RADIUS_PX
    } else {
        NODE_RADIUS_PX
    };
    let color = lane_color(layout.color_index, opts.is_dark, 1.0);
    if let Ok(dot) = CanvasPath::new()
        .dot(Point::new(Px(cx), Px(cy)), Px(radius))
        .map(|p| p.with_fill(color))
    {
        paths.push(dot);
    }
    paths
}

/// Emits one commit row's live GPU `SlotKind::Canvas` Bezier lane rails and commit dot(s).
pub(super) fn emit_row_graph_canvas(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    layout: &GraphRowLayout,
    lanes: usize,
    opts: RowGraphStyle,
    marker: RowNodeStyle,
) {
    let width = (lanes.clamp(1, MAX_VISIBLE_LANES) as f32) * LANE_WIDTH_PX;
    let commands = build_row_vector_commands_with_head(layout, opts, marker);
    writer.canvas(node, style, commands);
    if let Ok(ov) = kpui::types::LayoutOverride::new_checked(
        width,
        ROW_HEIGHT_PX,
        0.0,
        0.0,
        kpui::types::LayoutOverrideFlags::FIXED_W | kpui::types::LayoutOverrideFlags::FIXED_H,
    ) {
        writer.set_layout_override(ov);
    }
}

/// Converts a `GraphRowLayout` into slot-local `VectorCommand` cubic Bezier rails and dots.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "Retained vector row API for Git Log graph checks")
)]
pub(crate) fn build_row_vector_commands(
    layout: &GraphRowLayout,
    opts: RowGraphStyle,
    card_bg: Color,
) -> Vec<VectorCommand> {
    build_row_vector_commands_with_head(
        layout,
        opts,
        RowNodeStyle {
            is_head: false,
            background: card_bg,
        },
    )
}

/// Converts one row into vector rails and commit markers, including the optional current-HEAD rings.
fn build_row_vector_commands_with_head(
    layout: &GraphRowLayout,
    opts: RowGraphStyle,
    marker: RowNodeStyle,
) -> Vec<VectorCommand> {
    let mut commands = Vec::with_capacity(layout.edges.len() + layout.incoming_lanes.len() + 3);
    append_incoming_rails(layout, &mut commands);
    append_outgoing_edges(layout, &mut commands);
    append_commit_marker(layout, opts, marker, &mut commands);
    commands
}

/// Emits vertical pass-through rails for lanes that continue through the row.
fn append_incoming_rails(layout: &GraphRowLayout, commands: &mut Vec<VectorCommand>) {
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
fn append_outgoing_edges(layout: &GraphRowLayout, commands: &mut Vec<VectorCommand>) {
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
                points: sample_cubic_bezier((x1, y1), (x1, mid_y), (x2, mid_y), (x2, y2), 8),
                stroke_width: EDGE_STROKE_PX,
                color,
            });
        }
    }
}

/// Emits the HEAD, merge, or ordinary node marker for one commit row.
fn append_commit_marker(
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

/// Samples a cubic Bezier curve into `segments + 1` slot-local points for capsule rendering.
fn sample_cubic_bezier(
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
    segments: usize,
) -> Vec<Point<Px>> {
    (0..=segments)
        .map(|i| {
            let t = i as f32 / segments.max(1) as f32;
            let u = 1.0 - t;
            let b0 = u * u * u;
            let b1 = 3.0 * u * u * t;
            let b2 = 3.0 * u * t * t;
            let b3 = t * t * t;
            Point::new(
                Px(b0 * p0.0 + b1 * p1.0 + b2 * p2.0 + b3 * p3.0),
                Px(b0 * p0.1 + b1 * p1.1 + b2 * p2.1 + b3 * p3.1),
            )
        })
        .collect()
}

#[cfg(test)]
#[path = "canvas_graph/tests.rs"]
mod wp_p2_tests;
