// @author kongweiguang

//! WP-E4 UI-model tests: 10-lane canvas graph, hover highlight, placement toggle, rebase modal.

use kode_git::{GraphEdgeKey, GraphRowLayout, MAX_VISIBLE_LANES, RebaseAction, RebasePlan, RebasePlanItem};

use super::super::{GitLogController, LogPlacement};
use crate::theme::kode_theme_presets::{lanes_dark, lanes_light};
use crate::workbench_app::emit::bottom::git_log::canvas_graph::{
    EDGE_STROKE_HOVER_PX, EDGE_STROKE_IDLE_PX, RowGraphStyle, UNRELATED_EDGE_ALPHA,
    build_row_canvas_paths, lane_color, resolve_edge_style,
};
use crate::workbench_app::emit::overlays::interactive_rebase::{
    InteractiveRebaseState, REBASE_DIALOG_H_PX, REBASE_DIALOG_W_PX,
};

#[test]
fn canvas_graph_ten_lane_ssot_palette_and_hover_highlight() {
    assert_eq!(MAX_VISIBLE_LANES, 10);
    assert_eq!(lane_color(0, true, 1.0), lanes_dark()[0]);
    assert_eq!(lane_color(9, true, 1.0), lanes_dark()[9]);
    assert_eq!(lane_color(0, false, 1.0), lanes_light()[0]);
    assert_eq!(lane_color(9, false, 1.0), lanes_light()[9]);
    assert_ne!(lane_color(0, true, 1.0), lane_color(9, true, 1.0));

    let active_edge = GraphEdgeKey {
        from_oid: "aaa".to_owned(),
        to_oid: "bbb".to_owned(),
        from_lane: 0,
        to_lane: 1,
        color_index: 2,
        is_merge: true,
    };
    let other_edge = GraphEdgeKey {
        from_oid: "ccc".to_owned(),
        to_oid: "ddd".to_owned(),
        from_lane: 2,
        to_lane: 2,
        color_index: 4,
        is_merge: false,
    };

    let idle = resolve_edge_style(&active_edge, None);
    assert_eq!(idle.width_px, EDGE_STROKE_IDLE_PX);
    assert_eq!(idle.alpha, 1.0);

    let hi = resolve_edge_style(&active_edge, Some(&active_edge));
    assert_eq!(hi.width_px, EDGE_STROKE_HOVER_PX);
    assert_eq!(hi.alpha, 1.0);
    assert!(hi.highlighted);

    let dim = resolve_edge_style(&other_edge, Some(&active_edge));
    assert_eq!(dim.width_px, EDGE_STROKE_IDLE_PX);
    assert_eq!(dim.alpha, UNRELATED_EDGE_ALPHA);

    let row = GraphRowLayout {
        node_lane: 0,
        active_lanes: 2,
        incoming_lanes: vec![0],
        outgoing_lanes: vec![0, 1],
        overflowed: false,
        color_index: 0,
        edges: vec![active_edge.clone(), other_edge],
    };
    let paths = build_row_canvas_paths(
        &row,
        24.0,
        RowGraphStyle {
            is_merge_commit: true,
            is_dark: true,
        },
        Some(&active_edge),
    );
    assert_eq!(paths.len(), 3);
}

#[test]
fn interactive_rebase_state_keys_move_and_validation() {
    assert_eq!(REBASE_DIALOG_W_PX, 640.0);
    assert_eq!(REBASE_DIALOG_H_PX, 460.0);
    let plan = RebasePlan {
        base_oid: "0".repeat(40),
        items: vec![
            RebasePlanItem {
                oid: "1".repeat(40),
                short_oid: "1111111".to_owned(),
                author: "Alice".to_owned(),
                action: RebaseAction::Pick,
                original_subject: "first".to_owned(),
                edited_message: None,
                pushed: false,
            },
            RebasePlanItem {
                oid: "2".repeat(40),
                short_oid: "2222222".to_owned(),
                author: "Bob".to_owned(),
                action: RebaseAction::Pick,
                original_subject: "second".to_owned(),
                edited_message: None,
                pushed: true,
            },
        ],
    };
    let mut state = InteractiveRebaseState::new(plan);
    assert!(state.can_start());
    assert!(state.handle_action_key('d'));
    assert_eq!(state.plan.items[0].action, RebaseAction::Drop);
    assert!(state.handle_move_key(1));
    assert_eq!(state.selected_row, 1);
    assert_eq!(state.plan.items[1].action, RebaseAction::Drop);
    state.selected_row = 0;
    assert!(state.handle_action_key('d'));
    assert!(!state.can_start());
    assert!(state.handle_action_key('r'));
    assert!(state.can_start());
}

#[test]
fn git_log_controller_unlimited_rows_placement_and_debounce() {
    assert!(GitLogController::visible_graph_rows_for(600.0) >= 20);
    let dir = std::env::temp_dir().join(format!("kode-wp-e4-norepo-{}", std::process::id()));
    let mut ctrl = GitLogController::new(dir);
    assert_eq!(ctrl.placement(), LogPlacement::BottomPanel);
    assert_eq!(ctrl.toggle_placement(), LogPlacement::EditorTab);
    assert_eq!(ctrl.toggle_placement(), LogPlacement::BottomPanel);

    for (i, q) in ["a", "ab", "abc", "abcd", "abcde"].iter().enumerate() {
        let _ = ctrl.queue_text_filter(q, (i as u64) * 20);
    }
    assert!(ctrl.poll_filter_debounce(379).is_none());
    assert!(ctrl.poll_filter_debounce(380).is_some());
}
