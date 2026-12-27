// @author kongweiguang

//! Vector Git graph lane palette, HEAD double-ring, Bezier ribbon, and elevation shadow tests.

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
    assert!(cmds.iter().any(
        |c| matches!(c, VectorCommand::StrokePolyline { points, .. } if points.len() == 9)
    ));
    assert_eq!(
        cmds.iter()
            .filter(|c| matches!(c, VectorCommand::FillCircle { .. }))
            .count(),
        3,
        "merge commit must emit outer ring, inner cutout, and core dot"
    );
}

/// Keeps the six IDEA lane colors stable and cycles lanes beyond six.
#[test]
fn idea_lane_palette_uses_the_six_reference_tokens() {
    let expected = [
        [0x5B, 0x8F, 0xF9, 0xFF],
        [0x9B, 0x7B, 0xF7, 0xFF],
        [0x52, 0xB7, 0x88, 0xFF],
        [0xE0, 0xA4, 0x58, 0xFF],
        [0xE0, 0x6C, 0x75, 0xFF],
        [0x56, 0xB6, 0xC2, 0xFF],
    ];
    for (index, channels) in expected.into_iter().enumerate() {
        assert_eq!(
            idea_lane_color(index as u8, 1.0).to_rgba8_premul(),
            channels
        );
    }
    assert_eq!(idea_lane_color(6, 1.0), idea_lane_color(0, 1.0));
}

/// Gives the current `HEAD` node its paired outer and inner ring with a filled center.
#[test]
fn head_marker_emits_two_rings_and_center_dot() {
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
        },
    );
    assert_eq!(
        commands
            .iter()
            .filter(|command| matches!(command, VectorCommand::StrokePolyline { .. }))
            .count(),
        2
    );
    assert_eq!(
        commands
            .iter()
            .filter(|command| matches!(command, VectorCommand::FillCircle { .. }))
            .count(),
        1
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
