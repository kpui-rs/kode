// @author kongweiguang

//! Unit tests for Winc-exact commit graph geometry (`12px` lane, `1.5px` stroke, `6px` arcs,
//! hollow `HEAD` `r=4.0`, merge `r=2.75`, ordinary `r=3.25`, `0.55` premixed fade).

use super::*;
use crate::workbench_app::emit::diff::ribbons::{BezierRibbon, build_ribbon_polygon};

#[test]
fn row_vector_commands_emit_winc_rounded_arc_and_small_merge_dot() {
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
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            VectorCommand::StrokePolyline { points, stroke_width, .. }
                if points.len() == CORNER_STEPS + 3 && (stroke_width.0 - 1.5).abs() < f32::EPSILON
        )),
        "lane change must emit Winc 6-step rounded arc at 1.5px stroke"
    );
    let circles: Vec<f32> = cmds
        .iter()
        .filter_map(|c| match c {
            VectorCommand::FillCircle { radius, .. } => Some(radius.0),
            _ => None,
        })
        .collect();
    assert_eq!(
        circles,
        vec![MERGE_NODE_RADIUS_PX],
        "Winc merge commit emits a single solid r=2.75 dot"
    );
}

#[test]
fn row_vector_commands_use_theme_ten_lane_palette() {
    use crate::theme::kode_theme_presets::{lanes_dark, lanes_light};
    assert_eq!(lane_color(0, true, 1.0), lanes_dark()[0]);
    assert_eq!(lane_color(9, true, 1.0), lanes_dark()[9]);
    assert_eq!(lane_color(0, false, 1.0), lanes_light()[0]);
    assert_ne!(lane_color(0, true, 1.0), lane_color(9, true, 1.0));
    assert_eq!(LANE_WIDTH_PX, 12.0);
    assert_eq!(GRAPH_LINE_PX, 1.5);
    assert_eq!(CORNER_RADIUS_PX, 6.0);
    assert_eq!(UNRELATED_EDGE_ALPHA, 0.55);

    let layout = GraphRowLayout {
        node_lane: 9,
        color_index: 9,
        active_lanes: 10,
        overflowed: false,
        incoming_lanes: Vec::new(),
        outgoing_lanes: Vec::new(),
        edges: Vec::new(),
    };
    let commands = build_row_vector_commands(
        &layout,
        RowGraphStyle {
            is_merge_commit: false,
            is_dark: true,
        },
        Color::BLACK,
    );
    assert!(commands.iter().any(|cmd| matches!(
        cmd,
        VectorCommand::FillCircle { color, radius, .. }
            if *color == lanes_dark()[9] && (radius.0 - NODE_RADIUS_PX).abs() < f32::EPSILON
    )));
}

#[test]
fn head_marker_emits_hollow_four_px_circle() {
    let layout = GraphRowLayout {
        node_lane: 0,
        color_index: 0,
        active_lanes: 1,
        overflowed: false,
        incoming_lanes: Vec::new(),
        outgoing_lanes: Vec::new(),
        edges: Vec::new(),
    };
    let commands = build_row_vector_commands_with_head(
        &layout,
        RowGraphStyle {
            is_merge_commit: false,
            is_dark: true,
        },
        RowNodeStyle {
            is_head: true,
            background: Color::BLACK,
            highlight_lane: Some(0),
        },
    );
    let circles: Vec<(f32, Color)> = commands
        .iter()
        .filter_map(|cmd| match cmd {
            VectorCommand::FillCircle { radius, color, .. } => Some((radius.0, *color)),
            _ => None,
        })
        .collect();
    assert_eq!(circles.len(), 2);
    assert_eq!(circles[0].0, HEAD_NODE_RADIUS_PX);
    assert_eq!(circles[1].0, HEAD_NODE_RADIUS_PX - GRAPH_LINE_PX);
    assert_eq!(circles[1].1, Color::BLACK);
}

#[test]
fn non_highlighted_lanes_premix_with_row_background() {
    let bg = Color::from_rgba8_unpremultiplied(0x29, 0x2A, 0x30, 0xFF);
    let layout = GraphRowLayout {
        node_lane: 0,
        color_index: 0,
        active_lanes: 2,
        overflowed: false,
        incoming_lanes: vec![0, 1],
        outgoing_lanes: vec![0, 1],
        edges: Vec::new(),
    };
    let commands = build_row_vector_commands_with_head(
        &layout,
        RowGraphStyle {
            is_merge_commit: false,
            is_dark: true,
        },
        RowNodeStyle {
            is_head: false,
            background: bg,
            highlight_lane: Some(0),
        },
    );
    let faded_line = commands.iter().find_map(|cmd| match cmd {
        VectorCommand::Line { from, color, .. } if from.x.0 > 12.0 => Some(*color),
        _ => None,
    });
    assert_eq!(
        faded_line,
        Some(blend_over(
            bg,
            kpui::kit::with_alpha(lane_color(1, true, 1.0), GRAPH_FADED_ALPHA)
        ))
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
