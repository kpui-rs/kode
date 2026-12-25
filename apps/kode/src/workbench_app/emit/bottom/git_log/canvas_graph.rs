// @author kongweiguang

//! 10-lane `kpui::canvas` Bezier commit graph geometry, SSOT palette, and hover highlight state.

#![cfg_attr(not(test), allow(dead_code, reason = "Geometry consumed by RetainedCanvas integration"))]

use kode_git::{GraphEdgeKey, GraphRowLayout, MAX_VISIBLE_LANES};
use kpui::canvas::CanvasPath;
use kpui::types::{Color, Point, Px};

/// Width of each graph rail column in logical pixels (`git/04` section 4.1).
pub(crate) const LANE_WIDTH_PX: f32 = 14.0;
/// Row height aligned with `TREE_ROW = 24.0`.
pub(crate) const ROW_HEIGHT_PX: f32 = 24.0;
/// Normal commit node circle radius (`8.0px` diameter).
pub(crate) const NODE_RADIUS_PX: f32 = 4.0;
/// Merge commit outer double-ring radius (`10.0px` diameter).
pub(crate) const MERGE_NODE_RADIUS_PX: f32 = 5.0;
/// Base Bezier edge stroke width.
pub(crate) const EDGE_STROKE_IDLE_PX: f32 = 1.0;
/// Hovered Bezier edge stroke width.
pub(crate) const EDGE_STROKE_HOVER_PX: f32 = 2.2;
/// Alpha multiplier applied to unrelated edges when one edge is hovered.
pub(crate) const UNRELATED_EDGE_ALPHA: f32 = 0.35;

/// SSOT 10-lane palette for `Kode Dark` (from `docs/blueprint/02-VISUAL-SYSTEM-AND-DESIGN-TOKENS.md` section 4.2.1).
pub(crate) const KODE_DARK_LANE_HEX: [u32; MAX_VISIBLE_LANES] = [
    0x4C9EFF, // Lane 0 (5.21:1 vs #292A30)
    0x75C2B3, // Lane 1 (6.90:1)
    0xE0C24C, // Lane 2 (8.17:1)
    0xF97BB0, // Lane 3 (5.78:1)
    0xDBB8FF, // Lane 4 (8.39:1)
    0x82E6FF, // Lane 5 (10.02:1)
    0x73BD79, // Lane 6 (6.32:1)
    0xFFA245, // Lane 7 (7.16:1)
    0xFF806C, // Lane 8 (5.83:1)
    0xCF84CF, // Lane 9 (5.35:1)
];

/// SSOT 10-lane palette for `Kode Light` (from `docs/blueprint/02-VISUAL-SYSTEM-AND-DESIGN-TOKENS.md` section 4.2.1).
pub(crate) const KODE_LIGHT_LANE_HEX: [u32; MAX_VISIBLE_LANES] = [
    0x0066D6, // Lane 0 (5.42:1 vs #FFFFFF)
    0x1F7A38, // Lane 1 (5.39:1)
    0x8A6200, // Lane 2 (5.49:1)
    0x9B2393, // Lane 3 (6.87:1)
    0x5B21B6, // Lane 4 (8.98:1)
    0x0E6B7A, // Lane 5 (6.17:1)
    0x166534, // Lane 6 (7.13:1)
    0xB45309, // Lane 7 (5.02:1)
    0xC41A16, // Lane 8 (5.99:1)
    0x7E22CE, // Lane 9 (6.98:1)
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
    Color::from_rgba8_unpremultiplied(r, g, b, a)
}

/// Visual stroke parameters resolved for one edge after applying hover highlight state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedEdgeStyle {
    pub(crate) width_px: f32,
    pub(crate) alpha: f32,
    pub(crate) highlighted: bool,
}

/// Resolves stroke width and opacity for `edge` given the currently hovered edge key.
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
