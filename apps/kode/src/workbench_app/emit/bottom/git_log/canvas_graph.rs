// @author kongweiguang

//! 10-lane `kpui::canvas` Bezier commit graph geometry, SSOT palette, and live `VectorCommand` emission.

use kode_git::{GraphEdgeKey, GraphRowLayout, MAX_VISIBLE_LANES};
use kpui::canvas::CanvasPath;
use kpui::prelude::{NodeKey, SlotWriter, StyleId};
use kpui::types::{Color, Point, Px, VectorCommand};

/// Width of each graph rail column in logical pixels (`git/04` section 4.1).
pub(crate) const LANE_WIDTH_PX: f32 = 14.0;
/// Row height aligned with `TREE_ROW = 24.0`.
pub(crate) const ROW_HEIGHT_PX: f32 = 24.0;
/// Normal commit node circle radius (`8.0px` diameter).
pub(crate) const NODE_RADIUS_PX: f32 = 4.0;
/// Merge commit outer double-ring radius (`10.0px` diameter).
pub(crate) const MERGE_NODE_RADIUS_PX: f32 = 5.0;
/// Base Bezier edge stroke width.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained CanvasPath hover-style constants"))]
pub(crate) const EDGE_STROKE_IDLE_PX: f32 = 1.0;
/// Hovered Bezier edge stroke width.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained CanvasPath hover-style constants"))]
pub(crate) const EDGE_STROKE_HOVER_PX: f32 = 2.2;
/// Alpha multiplier applied to unrelated edges when one edge is hovered.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained CanvasPath hover-style constants"))]
pub(crate) const UNRELATED_EDGE_ALPHA: f32 = 0.35;

/// Base stroke width for lane pass-through lines and Bezier branch curves.
const EDGE_STROKE_PX: Px = Px(1.5); // TOKEN-ALLOW: 1.5px vector graph stroke weight
/// Inner cutout offset subtracted from `MERGE_NODE_RADIUS_PX` for merge rings.
const MERGE_RING_GAP_PX: f32 = 1.5;
/// Center dot radius inside double-ring merge commit nodes.
const MERGE_DOT_RADIUS_PX: Px = Px(2.0); // TOKEN-ALLOW: merge commit inner dot radius

/// SSOT 10-lane palette for `Kode Dark` (from `docs/blueprint/02-VISUAL-SYSTEM-AND-DESIGN-TOKENS.md` section 4.2.1).
pub(crate) const KODE_DARK_LANE_HEX: [u32; MAX_VISIBLE_LANES] = [
    0x4C9EFF, // TOKEN-ALLOW: Lane 0 canonical graph palette (5.21:1 vs #292A30)
    0x75C2B3, // TOKEN-ALLOW: Lane 1 canonical graph palette (6.90:1)
    0xE0C24C, // TOKEN-ALLOW: Lane 2 canonical graph palette (8.17:1)
    0xF97BB0, // TOKEN-ALLOW: Lane 3 canonical graph palette (5.78:1)
    0xDBB8FF, // TOKEN-ALLOW: Lane 4 canonical graph palette (8.39:1)
    0x82E6FF, // TOKEN-ALLOW: Lane 5 canonical graph palette (10.02:1)
    0x73BD79, // TOKEN-ALLOW: Lane 6 canonical graph palette (6.32:1)
    0xFFA245, // TOKEN-ALLOW: Lane 7 canonical graph palette (7.16:1)
    0xFF806C, // TOKEN-ALLOW: Lane 8 canonical graph palette (5.83:1)
    0xCF84CF, // TOKEN-ALLOW: Lane 9 canonical graph palette (5.35:1)
];

/// SSOT 10-lane palette for `Kode Light` (from `docs/blueprint/02-VISUAL-SYSTEM-AND-DESIGN-TOKENS.md` section 4.2.1).
pub(crate) const KODE_LIGHT_LANE_HEX: [u32; MAX_VISIBLE_LANES] = [
    0x0066D6, // TOKEN-ALLOW: Lane 0 canonical light graph palette (5.42:1 vs #FFFFFF)
    0x1F7A38, // TOKEN-ALLOW: Lane 1 canonical light graph palette (5.39:1)
    0x8A6200, // TOKEN-ALLOW: Lane 2 canonical light graph palette (5.49:1)
    0x9B2393, // TOKEN-ALLOW: Lane 3 canonical light graph palette (6.87:1)
    0x5B21B6, // TOKEN-ALLOW: Lane 4 canonical light graph palette (8.98:1)
    0x0E6B7A, // TOKEN-ALLOW: Lane 5 canonical light graph palette (6.17:1)
    0x166534, // TOKEN-ALLOW: Lane 6 canonical light graph palette (7.13:1)
    0xB45309, // TOKEN-ALLOW: Lane 7 canonical light graph palette (5.02:1)
    0xC41A16, // TOKEN-ALLOW: Lane 8 canonical light graph palette (5.99:1)
    0x7E22CE, // TOKEN-ALLOW: Lane 9 canonical light graph palette (6.98:1)
];

/// Returns the WCAG-verified SSOT color for `lane_index` on dark or light card backgrounds.
#[must_use]
pub(crate) fn lane_color(lane_index: u8, is_dark: bool, alpha: f32) -> Color {
    let table = if is_dark {
        &KODE_DARK_LANE_HEX
    } else {
        &KODE_LIGHT_LANE_HEX
    };
    let hex = table[(lane_index as usize) % MAX_VISIBLE_LANES];
    let r = ((hex >> 16) & 0xFF) as u8;
    let g = ((hex >> 8) & 0xFF) as u8;
    let b = (hex & 0xFF) as u8;
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_rgba8_unpremultiplied(r, g, b, a) // TOKEN-ALLOW: unpacks SSOT 10-lane hex table
}

/// Visual stroke parameters resolved for one edge after applying hover highlight state.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained CanvasPath hover-style API"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedEdgeStyle {
    pub(crate) width_px: f32,
    pub(crate) alpha: f32,
    pub(crate) highlighted: bool,
}

/// Resolves stroke width and opacity for `edge` given the currently hovered edge key.
#[cfg_attr(not(test), allow(dead_code, reason = "Retained CanvasPath hover-style API"))]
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
#[allow(dead_code, reason = "Consumed by hover tooltip emitter once canvas hit-testing lands")]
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
    card_bg: Color,
) {
    let width = (lanes.clamp(1, MAX_VISIBLE_LANES) as f32) * LANE_WIDTH_PX;
    let commands = build_row_vector_commands(layout, opts, card_bg);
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
pub(crate) fn build_row_vector_commands(
    layout: &GraphRowLayout,
    opts: RowGraphStyle,
    card_bg: Color,
) -> Vec<VectorCommand> {
    let (is_dark, is_merge) = (opts.is_dark, opts.is_merge_commit);
    let mut cmds = Vec::with_capacity(layout.edges.len() + layout.incoming_lanes.len() + 3);
    // Vertical pass-through rails connecting top edge -> bottom edge for continuing lanes.
    for &lane in &layout.incoming_lanes {
        let x = (f32::from(lane) + 0.5) * LANE_WIDTH_PX;
        let color = lane_color(lane, is_dark, 0.9);
        if layout.outgoing_lanes.contains(&lane) {
            cmds.push(VectorCommand::Line {
                from: Point::new(Px(x), Px(0.0)),
                to: Point::new(Px(x), Px(ROW_HEIGHT_PX)),
                stroke_width: EDGE_STROKE_PX,
                color,
            });
        } else {
            cmds.push(VectorCommand::Line {
                from: Point::new(Px(x), Px(0.0)),
                to: Point::new(Px(x), Px(ROW_HEIGHT_PX * 0.5)),
                stroke_width: EDGE_STROKE_PX,
                color,
            });
        }
    }
    // Smooth cubic Bezier branch/merge curves for outgoing edges.
    for edge in &layout.edges {
        let color = lane_color(edge.color_index, is_dark, 1.0);
        let x1 = (f32::from(edge.from_lane) + 0.5) * LANE_WIDTH_PX;
        let x2 = (f32::from(edge.to_lane) + 0.5) * LANE_WIDTH_PX;
        let y1 = ROW_HEIGHT_PX * 0.5;
        let y2 = ROW_HEIGHT_PX;
        if (x1 - x2).abs() < 0.25 {
            cmds.push(VectorCommand::Line {
                from: Point::new(Px(x1), Px(y1)),
                to: Point::new(Px(x2), Px(y2)),
                stroke_width: EDGE_STROKE_PX,
                color,
            });
        } else {
            let mid_y = (y1 + y2) * 0.5;
            let pts = sample_cubic_bezier((x1, y1), (x1, mid_y), (x2, mid_y), (x2, y2), 8);
            cmds.push(VectorCommand::StrokePolyline {
                points: pts,
                stroke_width: EDGE_STROKE_PX,
                color,
            });
        }
    }
    // Crisp antialiased commit node dot (or double-ring merge commit dot).
    let cx = (f32::from(layout.node_lane) + 0.5) * LANE_WIDTH_PX;
    let cy = ROW_HEIGHT_PX * 0.5;
    let color = lane_color(layout.color_index, is_dark, 1.0);
    if is_merge {
        cmds.push(VectorCommand::FillCircle {
            center: Point::new(Px(cx), Px(cy)),
            radius: Px(MERGE_NODE_RADIUS_PX),
            color,
        });
        cmds.push(VectorCommand::FillCircle {
            center: Point::new(Px(cx), Px(cy)),
            radius: Px(MERGE_NODE_RADIUS_PX - MERGE_RING_GAP_PX),
            color: card_bg,
        });
        cmds.push(VectorCommand::FillCircle {
            center: Point::new(Px(cx), Px(cy)),
            radius: MERGE_DOT_RADIUS_PX,
            color,
        });
    } else {
        cmds.push(VectorCommand::FillCircle {
            center: Point::new(Px(cx), Px(cy)),
            radius: Px(NODE_RADIUS_PX),
            color,
        });
    }
    cmds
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
mod wp_p2_tests {
    use super::*;
    use crate::workbench_app::emit::diff::ribbons::{BezierRibbon, build_ribbon_polygon};

    #[test]
    fn row_vector_commands_emit_bezier_curve_and_merge_double_ring() {
        let layout = GraphRowLayout {
            node_lane: 0,
            color_index: 0,
            active_lanes: 2,
            overflowed: false,
            incoming_lanes: vec![0, 1],
            outgoing_lanes: vec![0, 1],
            edges: vec![GraphEdgeKey {
                from_oid: "aaa".into(),
                to_oid: "bbb".into(),
                from_lane: 0,
                to_lane: 1,
                color_index: 1,
                is_merge: true,
            }],
        };
        let cmds = build_row_vector_commands(
            &layout,
            RowGraphStyle {
                is_merge_commit: true,
                is_dark: true,
            },
            Color::BLACK,
        );
        assert!(cmds.iter().any(|c| matches!(c, VectorCommand::StrokePolyline { points, .. } if points.len() == 9)));
        assert_eq!(
            cmds.iter().filter(|c| matches!(c, VectorCommand::FillCircle { .. })).count(),
            3,
            "merge commit must emit outer ring, inner cutout, and core dot"
        );
    }

    #[test]
    fn diff_bezier_ribbon_builds_closed_polygon() {
        let ribbon = BezierRibbon::new(0.0, 18.0, 1.0, 21.0, 1.0, 21.0);
        let cmd = build_ribbon_polygon(ribbon, Color::WHITE, 6);
        assert!(matches!(cmd, VectorCommand::FillPolygon { points, .. } if points.len() == 14));
    }

    #[test]
    fn settings_and_menu_emit_real_gpu_elevation_shadows() {
        let settings = kode_core::WorkbenchSettings::new();
        let host = kpui::prelude::HeadlessHost::new(kpui::types::Size::new(Px(1280.0), Px(820.0)));
        let mut session = crate::fixture::create_workbench_runtime(
            &settings,
            host,
            env!("CARGO_MANIFEST_DIR"),
            kpui::types::WindowId::INVALID,
        )
        .unwrap_or_else(|e| panic!("session init failed: {e}"));
        session
            .dispatch_message(crate::workbench_app::messages::WorkbenchMsg::ToggleSettings)
            .unwrap_or_else(|e| panic!("open settings failed: {e}"));
        assert!(
            !session.runtime.frame_plan().shadows().is_empty(),
            "Settings modal must emit at least one real ShadowInstance for shadow.hlsl"
        );
    }
}
