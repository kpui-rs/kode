// @author kongweiguang

//! 1:1 Winc 10-lane commit graph (`12px` lane, `1.5px` stroke, `6px` arcs, `0.55` faded lines).

use core::f32::consts::{FRAC_PI_2, PI};

#[cfg(test)]
use kode_git::GraphEdgeKey;
use kode_git::{GraphRowLayout, MAX_VISIBLE_LANES};
#[cfg(test)]
use kpui::canvas::CanvasPath;
use kpui::prelude::{NodeKey, SlotWriter, StyleId};
use kpui::types::{Color, Point, Px, VectorCommand};

use super::GIT_LOG_COMMIT_ROW_HEIGHT_PX as ROW_HEIGHT_PX;
use super::winc_icons::apply_fixed_size;
use super::winc_palette::{GRAPH_FADED_ALPHA, blend_over};

/// Winc horizontal spacing between adjacent commit graph lanes (logical pixels).
pub(crate) const LANE_WIDTH_PX: f32 = 12.0;
/// Winc stroke width for commit graph rails and `HEAD` hollow circle ring (logical pixels).
pub(crate) const GRAPH_LINE_PX: f32 = 1.5;
/// Winc rounded corner radius for lane-changing edges (logical pixels).
pub(crate) const CORNER_RADIUS_PX: f32 = 6.0;
/// Number of polyline segments approximating each rounded corner arc.
const CORNER_STEPS: usize = 6;
/// Winc radius of the hollow `HEAD` commit ring (logical pixels).
pub(crate) const HEAD_NODE_RADIUS_PX: f32 = 4.0;
/// Winc radius of an ordinary solid commit dot (logical pixels).
pub(crate) const NODE_RADIUS_PX: f32 = 3.25;
/// Winc radius of a solid merge commit dot (logical pixels).
pub(crate) const MERGE_NODE_RADIUS_PX: f32 = 2.75;
/// Winc radius of the hollow `Uncommitted changes` node (logical pixels).
pub(crate) const UNCOMMITTED_NODE_RADIUS_PX: f32 = 3.75;

#[cfg(test)]
pub(crate) const EDGE_STROKE_IDLE_PX: f32 = GRAPH_LINE_PX;
#[cfg(test)]
pub(crate) const EDGE_STROKE_HOVER_PX: f32 = 2.2;
#[cfg(test)]
pub(crate) const UNRELATED_EDGE_ALPHA: f32 = GRAPH_FADED_ALPHA;

/// Returns one of the theme's ten graph lane colors for the live Git Log canvas.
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

/// Visual stroke parameters resolved for one edge after applying hover highlight state.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedEdgeStyle {
    pub(crate) width_px: f32,
    pub(crate) alpha: f32,
    pub(crate) highlighted: bool,
}

/// Resolves stroke width and opacity for `edge` given the currently hovered edge key.
#[cfg(test)]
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

/// Builds a `kpui::canvas::CanvasPath` rounded edge for one row's outgoing connection.
#[cfg(test)]
#[must_use]
pub(crate) fn build_edge_bezier_path(
    edge: &GraphEdgeKey,
    row_top_y: f32,
    hovered: Option<&GraphEdgeKey>,
    is_dark: bool,
) -> Option<CanvasPath> {
    let style = resolve_edge_style(edge, hovered);
    let x1 = lane_center_x(usize::from(edge.from_lane));
    let x2 = lane_center_x(usize::from(edge.to_lane));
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

/// Visual options for building one commit row's graph commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RowGraphStyle {
    pub(crate) is_merge_commit: bool,
    pub(crate) is_dark: bool,
}

/// Per-row marker inputs including optional active-lane fade highlighting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowNodeStyle {
    pub(crate) is_head: bool,
    pub(crate) background: Color,
    pub(crate) highlight_lane: Option<u8>,
}

/// Builds the retained `CanvasPath` list for one commit row (edges + node dot).
#[cfg(test)]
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
    let cx = lane_center_x(usize::from(layout.node_lane));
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

/// Returns the horizontal center of `lane` clamped to `MAX_VISIBLE_LANES`.
pub(crate) fn lane_center_x(lane: usize) -> f32 {
    lane.min(MAX_VISIBLE_LANES - 1) as f32 * LANE_WIDTH_PX + LANE_WIDTH_PX * 0.5
}

/// Emits one commit row's live Winc-exact GPU `SlotKind::Canvas` lane arcs and commit dot.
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
    apply_fixed_size(writer, width, ROW_HEIGHT_PX);
}

/// Parameters describing Winc's hollow `Uncommitted changes` Row 0 graph node.
#[derive(Clone, Copy, Debug)]
pub(super) struct UncommittedNodeStyle {
    pub(super) lanes: usize,
    pub(super) head_lane: usize,
    pub(super) head_color_index: u8,
    pub(super) connect_down: bool,
    pub(super) is_dark: bool,
    pub(super) row_bg: Color,
}

/// Emits Winc's hollow `r=3.75` `Uncommitted changes` node on the `HEAD` lane with optional
/// downward connector into row 0.
pub(super) fn emit_uncommitted_graph_canvas(
    writer: &mut SlotWriter,
    node: NodeKey,
    style: StyleId,
    spec: UncommittedNodeStyle,
) {
    let width = (spec.lanes.clamp(1, MAX_VISIBLE_LANES) as f32) * LANE_WIDTH_PX;
    let cx = lane_center_x(spec.head_lane);
    let cy = ROW_HEIGHT_PX * 0.5;
    let ink = lane_color(spec.head_color_index, spec.is_dark, 1.0);
    let mut commands = Vec::with_capacity(3);
    if spec.connect_down {
        let faded = blend_over(spec.row_bg, kpui::kit::with_alpha(ink, GRAPH_FADED_ALPHA));
        commands.push(VectorCommand::Line {
            from: Point::new(Px(cx), Px(cy)),
            to: Point::new(Px(cx), Px(ROW_HEIGHT_PX)),
            stroke_width: Px(GRAPH_LINE_PX),
            color: faded,
        });
    }
    commands.push(VectorCommand::FillCircle {
        center: Point::new(Px(cx), Px(cy)),
        radius: Px(UNCOMMITTED_NODE_RADIUS_PX),
        color: ink,
    });
    commands.push(VectorCommand::FillCircle {
        center: Point::new(Px(cx), Px(cy)),
        radius: Px(UNCOMMITTED_NODE_RADIUS_PX - GRAPH_LINE_PX),
        color: spec.row_bg,
    });
    writer.canvas(node, style, commands);
    apply_fixed_size(writer, width, ROW_HEIGHT_PX);
}

/// Converts a `GraphRowLayout` into slot-local Winc rounded-arc `VectorCommand` primitives.
#[cfg(test)]
pub(crate) fn build_row_vector_commands(
    layout: &GraphRowLayout,
    opts: RowGraphStyle,
    row_bg: Color,
) -> Vec<VectorCommand> {
    build_row_vector_commands_with_head(
        layout,
        opts,
        RowNodeStyle {
            is_head: false,
            background: row_bg,
            highlight_lane: None,
        },
    )
}

/// Builds Winc graph commands: faded lines first, highlighted active line on top, then commit dot.
fn build_row_vector_commands_with_head(
    layout: &GraphRowLayout,
    opts: RowGraphStyle,
    marker: RowNodeStyle,
) -> Vec<VectorCommand> {
    let mut commands = Vec::with_capacity(layout.edges.len() + layout.incoming_lanes.len() + 3);
    let mid_y = ROW_HEIGHT_PX * 0.5;
    let is_faded = |lane: u8| marker.highlight_lane.is_some_and(|h| h != lane);
    let resolve_ink = |color_idx: u8, lane: u8| {
        let ink = lane_color(color_idx, opts.is_dark, 1.0);
        if is_faded(lane) {
            blend_over(marker.background, kpui::kit::with_alpha(ink, GRAPH_FADED_ALPHA))
        } else {
            ink
        }
    };
    for pass_faded in [true, false] {
        for &lane in &layout.incoming_lanes {
            if is_faded(lane) != pass_faded {
                continue;
            }
            let x = lane_center_x(usize::from(lane));
            let to_y = if layout.outgoing_lanes.contains(&lane) {
                ROW_HEIGHT_PX
            } else {
                mid_y
            };
            commands.push(VectorCommand::Line {
                from: Point::new(Px(x), Px(0.0)),
                to: Point::new(Px(x), Px(to_y)),
                stroke_width: Px(GRAPH_LINE_PX),
                color: resolve_ink(lane, lane),
            });
        }
        for edge in &layout.edges {
            if is_faded(edge.from_lane) != pass_faded {
                continue;
            }
            let color = resolve_ink(edge.color_index, edge.from_lane);
            let pts = winc_rounded_edge(
                (lane_center_x(usize::from(edge.from_lane)), mid_y),
                (lane_center_x(usize::from(edge.to_lane)), ROW_HEIGHT_PX),
                false,
            );
            if pts.len() == 2 {
                commands.push(VectorCommand::Line {
                    from: pts[0],
                    to: pts[1],
                    stroke_width: Px(GRAPH_LINE_PX),
                    color,
                });
            } else {
                commands.push(VectorCommand::StrokePolyline {
                    points: pts,
                    stroke_width: Px(GRAPH_LINE_PX),
                    color,
                });
            }
        }
    }
    append_winc_marker(layout, opts, marker, resolve_ink, &mut commands);
    commands
}

/// Emits Winc's exact commit marker: hollow `HEAD` (`r=4.0`), small merge (`r=2.75`), or ordinary (`r=3.25`).
fn append_winc_marker(
    layout: &GraphRowLayout,
    opts: RowGraphStyle,
    marker: RowNodeStyle,
    resolve_ink: impl Fn(u8, u8) -> Color,
    commands: &mut Vec<VectorCommand>,
) {
    let cx = lane_center_x(usize::from(layout.node_lane));
    let cy = ROW_HEIGHT_PX * 0.5;
    let ink = resolve_ink(layout.color_index, layout.node_lane);
    if marker.is_head {
        commands.push(VectorCommand::FillCircle {
            center: Point::new(Px(cx), Px(cy)),
            radius: Px(HEAD_NODE_RADIUS_PX),
            color: ink,
        });
        commands.push(VectorCommand::FillCircle {
            center: Point::new(Px(cx), Px(cy)),
            radius: Px(HEAD_NODE_RADIUS_PX - GRAPH_LINE_PX),
            color: marker.background,
        });
    } else {
        let radius = if opts.is_merge_commit {
            MERGE_NODE_RADIUS_PX
        } else {
            NODE_RADIUS_PX
        };
        commands.push(VectorCommand::FillCircle {
            center: Point::new(Px(cx), Px(cy)),
            radius: Px(radius),
            color: ink,
        });
    }
}

/// Computes Winc's exact `6px` rounded-corner arc polyline between `(a.0, a.1)` and `(b.0, b.1)`.
pub(crate) fn winc_rounded_edge(a: (f32, f32), b: (f32, f32), into_dot: bool) -> Vec<Point<Px>> {
    let dx = b.0 - a.0;
    if dx.abs() < 0.5 {
        return vec![Point::new(Px(a.0), Px(a.1)), Point::new(Px(b.0), Px(b.1))];
    }
    let r = CORNER_RADIUS_PX.min(dx.abs()).min((b.1 - a.1).abs());
    let side = dx.signum();
    let (center, from_angle, to_angle) = if into_dot {
        let c = (a.0 + side * r, b.1 - r);
        let start = if side > 0.0 { PI } else { 0.0 };
        (c, start, FRAC_PI_2)
    } else {
        let c = (b.0 - side * r, a.1 + r);
        let end = if side > 0.0 { 0.0 } else { -PI };
        (c, -FRAC_PI_2, end)
    };
    let mut out = Vec::with_capacity(CORNER_STEPS + 3);
    out.push(Point::new(Px(a.0), Px(a.1)));
    for i in 0..=CORNER_STEPS {
        let t = i as f32 / CORNER_STEPS as f32;
        let angle = from_angle + (to_angle - from_angle) * t;
        out.push(Point::new(
            Px(center.0 + r * angle.cos()),
            Px(center.1 + r * angle.sin()),
        ));
    }
    out.push(Point::new(Px(b.0), Px(b.1)));
    out
}

#[cfg(test)]
#[path = "canvas_graph/tests.rs"]
mod wp_p2_tests;
