// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Wave 23 tests: curved `108px` Bezier ribbons, `10px` overview ruler, moved tint, and unified fold parity.

use kode_buffer::DocumentRevision;
use kode_git::diff_engine::detect_moved_blocks;
use kode_git::{
    ConnectorKind, DiffCompareMode, DiffDocument, DiffViewLayout, RepositoryRevision,
};
use kpui::types::VectorCommand;

use super::center_gutter::{build_center_band_commands, center_bezier_ribbon_span};
use super::overview_marks::{
    MIN_OVERVIEW_TICK_H_PX, MOVED_FILL_DARK, MOVED_FILL_LIGHT, OVERVIEW_RULER_WIDTH_PX,
    OverviewMarkKind, build_overview_ruler_commands, collect_overview_ticks,
    compute_viewport_thumb, layout_overview_ticks, moved_accent_color, moved_fill_color,
    overview_mark_color, project_layout_folds, resolve_tick_jump_msg,
};
use crate::workbench_app::messages::WorkbenchMsg;
use crate::workbench_app::theme::UiTheme;

#[test]
fn bezier_center_gutter_ribbons_produce_smooth_polygons_and_strokes() {
    let dark = UiTheme::Dark.colors();
    let light = UiTheme::Light.colors();
    assert_eq!(moved_fill_color(dark), MOVED_FILL_DARK);
    assert_eq!(moved_fill_color(light), MOVED_FILL_LIGHT);
    assert_ne!(moved_accent_color(dark), moved_accent_color(light));

    for kind in [
        ConnectorKind::Added,
        ConnectorKind::Removed,
        ConnectorKind::Modified,
        ConnectorKind::Moved,
    ] {
        let cmds = build_center_band_commands(Some((kind, 0, 2)), 21.0, dark);
        let poly = cmds.iter().find_map(|c| match c {
            VectorCommand::FillPolygon { points, color } => Some((points, *color)),
            _ => None,
        });
        let (points, fill) = poly.unwrap_or_else(|| panic!("missing FillPolygon for {kind:?}"));
        assert!(
            points.len() >= 6,
            "expected curved multi-segment Bezier polygon for {kind:?}, got {} vertices",
            points.len()
        );
        for p in points {
            assert!(p.x.0 >= 0.0 && p.x.0 <= 108.0, "vertex x out of 108px gutter: {}", p.x.0);
            assert!(p.y.0 >= 0.0 && p.y.0 <= 21.0, "vertex y out of row height: {}", p.y.0);
        }
        assert!(
            cmds.iter().any(|c| matches!(c, VectorCommand::StrokePolyline { .. })),
            "expected top/bottom Bezier curve stroke for {kind:?}"
        );
        if kind == ConnectorKind::Moved {
            assert_eq!(fill, kpui::kit::with_alpha(MOVED_FILL_DARK, 0.78));
        }
    }

    let (add_lt, add_lb, add_rt, add_rb) = center_bezier_ribbon_span(ConnectorKind::Added, 3, 21.0);
    assert!(add_lb - add_lt <= 4.0);
    assert!((add_rb - add_rt - 63.0).abs() < f32::EPSILON);

    let (del_lt, del_lb, del_rt, del_rb) = center_bezier_ribbon_span(ConnectorKind::Removed, 3, 21.0);
    assert!((del_lb - del_lt - 63.0).abs() < f32::EPSILON);
    assert!(del_rb - del_rt <= 4.0);
}

#[test]
fn overview_marks_ruler_positions_ticks_proportionally_and_jumps_by_direction() {
    let old = "\
fn top() {}
fn moved_block() {
    let alpha = 1;
    let beta = 2;
}
fn mid_1() {}
fn mid_2() {}
fn modified_old() {}
fn removed_only() {}
fn mid_3() {}
fn mid_4() {}
fn bottom() {}
";
    let new = "\
fn top() {}
fn mid_1() {}
fn mid_2() {}
fn modified_new() {}
fn mid_3() {}
fn mid_4() {}
    fn moved_block() {
        let alpha = 1;
        let beta = 2;
    }
fn added_only() {}
fn bottom() {}
";
    let doc = DiffDocument::compute(
        10,
        "overview.rs",
        DiffCompareMode::IndexVsWorktree,
        old,
        new,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));
    let rows = doc.visible_rows();
    let moved = detect_moved_blocks(&rows);
    let (ticks, total_visual) =
        collect_overview_ticks(&rows, &moved, DiffViewLayout::SideBySide, false);
    assert!(!ticks.is_empty());
    assert!(
        ticks.iter().any(|t| t.kind == OverviewMarkKind::Moved),
        "expected soft violet Moved tick on overview ruler"
    );

    let rects = layout_overview_ticks(&ticks, total_visual, 300.0);
    assert_eq!(rects.len(), ticks.len());
    for rect in &rects {
        assert!(rect.x_px >= 0.0 && rect.x_px + rect.w_px <= OVERVIEW_RULER_WIDTH_PX);
        assert!(rect.y_px >= 0.0 && rect.y_px + rect.h_px <= 300.01);
        assert!(rect.h_px >= MIN_OVERVIEW_TICK_H_PX);
    }

    let (thumb_y, thumb_h) = compute_viewport_thumb(2, 5, 20, 300.0);
    assert!((thumb_y - 30.0).abs() < 0.01);
    assert!((thumb_h - 75.0).abs() < 0.01);

    let dark = UiTheme::Dark.colors();
    assert_eq!(overview_mark_color(OverviewMarkKind::Added, dark), dark.git_a);
    assert_eq!(overview_mark_color(OverviewMarkKind::Modified, dark), dark.git_m);
    assert_eq!(overview_mark_color(OverviewMarkKind::Deleted, dark), dark.git_d);
    assert_eq!(
        overview_mark_color(OverviewMarkKind::Moved, dark),
        moved_accent_color(dark)
    );
    let draw_cmds = build_overview_ruler_commands(&rects, (thumb_y, thumb_h), 300.0, dark);
    assert!(draw_cmds.len() >= rects.len() + 3);
    assert!(draw_cmds.iter().all(|c| match c {
        VectorCommand::FillRect { rect, .. } => rect.size.width.0 <= OVERVIEW_RULER_WIDTH_PX,
        VectorCommand::Line { .. } => true,
        _ => true,
    }));

    assert_eq!(resolve_tick_jump_msg(0), WorkbenchMsg::DiffJumpToHunk(0));
    assert_eq!(resolve_tick_jump_msg(2), WorkbenchMsg::DiffJumpToHunk(2));
    assert_eq!(resolve_tick_jump_msg(7), WorkbenchMsg::DiffJumpToHunk(7));

    // Ensure Unified mode projects larger total visual length when Modified rows exist.
    let (_, uni_total) = collect_overview_ticks(&rows, &moved, DiffViewLayout::Unified, false);
    assert!(uni_total >= total_visual);
}

#[test]
fn overview_ticks_map_ordinals_identically_to_visible_hunks() {
    let old: String = (1..=45).map(|i| format!("let line_{i} = {i};\n")).collect();
    let new = old
        .replace("let line_2 = 2;\n", "let line_2 = 200;\n")
        .replace("let line_22 = 22;\n", "let line_22 = 220;\n")
        .replace("let line_43 = 43;\n", "let line_43 = 430;\n");
    let doc = DiffDocument::compute(
        12,
        "ordinals.rs",
        DiffCompareMode::IndexVsWorktree,
        &old,
        &new,
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));
    let rows = doc.visible_rows();
    let moved = detect_moved_blocks(&rows);
    let (ticks, _) = collect_overview_ticks(&rows, &moved, DiffViewLayout::SideBySide, false);
    let expected_hunk_count = doc.visible_hunk_ids().len();
    assert_eq!(expected_hunk_count, 3);
    assert_eq!(ticks.len(), 3);
    let ordinals: Vec<usize> = ticks.iter().map(|t| t.hunk_ordinal).collect();
    assert_eq!(ordinals, vec![0, 1, 2]);

    let mut registry = kpui::kernel::Registry::new();
    let domain = registry
        .domain(
            kpui::kernel::ValueState(0_u64),
            (|_: &mut kpui::kernel::ValueState<u64>, _: u64, _: &mut kpui::kernel::Tx| Ok(()))
                as kpui::kernel::Reducer<kpui::kernel::ValueState<u64>, u64>,
        )
        .unwrap_or_else(|e| panic!("domain: {e:?}"));
    let route = registry
        .route(domain.mailbox(), |v: u64| v)
        .unwrap_or_else(|e| panic!("route: {e:?}"));
    let dark = UiTheme::Dark.colors();
    let ruler = super::overview_marks::build_overview_ruler(&ticks, 45, 5, 10, dark, route);
    assert_eq!(
        ruler.width_px(),
        super::super::editor::overview_ruler::OVERVIEW_MARK_WIDTH_PX
    );
    assert_eq!(ruler.marks().len(), 3);
    assert_eq!(
        ruler.marks().iter().map(|m| m.action()).collect::<Vec<_>>(),
        vec![Some(route.bind(0)), Some(route.bind(1)), Some(route.bind(2))]
    );
    assert!(ruler.marks().iter().all(|m| m.color() == dark.git_m));
    assert!(ruler.viewport().is_some());

    // Short 2-row diff inside a 40-row viewport caps single-row mark height cleanly.
    let short_ticks = vec![super::overview_marks::OverviewTick {
        start_visual: 0,
        end_visual: 1,
        kind: OverviewMarkKind::Modified,
        hunk_ordinal: 0,
    }];
    let short_ruler =
        super::overview_marks::build_overview_ruler(&short_ticks, 2, 0, 40, dark, route);
    let short_geom = short_ruler
        .compute_mark_geometry(&short_ruler.marks()[0], 840.0)
        .unwrap_or_else(|| panic!("expected short diff mark geom"));
    assert_eq!(short_geom.y_px(), 0.0);
    assert!(
        short_geom.height_px()
            <= super::super::editor::overview_ruler::MAX_OVERVIEW_LINE_SLOT_H_PX + 0.01
    );
}

#[test]
fn unified_fold_projection_stays_synced_across_all_three_layouts() {
    let mut old_lines = Vec::new();
    let mut new_lines = Vec::new();
    for i in 1..=35 {
        let line = format!("fn item_{i}() {{}}\n");
        old_lines.push(line.clone());
        if i == 2 {
            new_lines.push("fn item_2_modified() {}\n".to_owned());
        } else if i == 33 {
            new_lines.push("fn item_33_modified() {}\n".to_owned());
        } else {
            new_lines.push(line);
        }
    }
    let mut doc = DiffDocument::compute(
        11,
        "folds.rs",
        DiffCompareMode::IndexVsWorktree,
        &old_lines.concat(),
        &new_lines.concat(),
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("diff failed: {e}"));

    let collapsed = doc.visible_rows();
    let (sbs_total_c, sbs_folds_c) = project_layout_folds(&collapsed, DiffViewLayout::SideBySide, false);
    let (tb_total_c, tb_folds_c) = project_layout_folds(&collapsed, DiffViewLayout::TopBottom, false);
    let (uni_total_c, uni_folds_c) = project_layout_folds(&collapsed, DiffViewLayout::Unified, false);
    assert!(!sbs_folds_c.is_empty());
    let ids = |entries: &[super::overview_marks::ProjectedFoldEntry]| -> Vec<(u64, u64, bool)> {
        entries.iter().map(|e| (e.fold_id, e.line_count, e.expanded)).collect()
    };
    assert_eq!(ids(&sbs_folds_c), ids(&tb_folds_c));
    assert_eq!(ids(&sbs_folds_c), ids(&uni_folds_c));
    // Unified splits the leading Modified row into two visual rows so the fold bar shifts +1.
    assert_eq!(uni_folds_c[0].visual_row, sbs_folds_c[0].visual_row + 1);
    assert!(uni_total_c > sbs_total_c);
    assert_eq!(sbs_total_c, tb_total_c);

    // Expanding the fold reflects identically across Side-by-Side, Top-Bottom, and Unified.
    let target_fold = sbs_folds_c[0].fold_id;
    assert_eq!(doc.toggle_fold(target_fold), Some(true));
    let expanded = doc.visible_rows();
    let (sbs_total_e, sbs_folds_e) = project_layout_folds(&expanded, DiffViewLayout::SideBySide, false);
    let (tb_total_e, tb_folds_e) = project_layout_folds(&expanded, DiffViewLayout::TopBottom, false);
    let (uni_total_e, uni_folds_e) = project_layout_folds(&expanded, DiffViewLayout::Unified, false);
    assert_eq!(ids(&sbs_folds_e), ids(&tb_folds_e));
    assert_eq!(ids(&sbs_folds_e), ids(&uni_folds_e));
    assert!(sbs_folds_e[0].expanded);
    let expected_delta = sbs_folds_e[0].line_count as usize;
    assert_eq!(sbs_total_e - sbs_total_c, expected_delta);
    assert_eq!(tb_total_e - tb_total_c, expected_delta);
    assert_eq!(uni_total_e - uni_total_c, expected_delta);
}
