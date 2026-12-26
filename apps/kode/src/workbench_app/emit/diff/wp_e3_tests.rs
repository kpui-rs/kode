// @author kongweiguang

//! WP-E3 deterministic UI-logic tests: `DiffCross`, sync/async threshold, `108px` geometry, ruler, combined diff, and 3-pane merge.

use std::time::{Duration, Instant};

use super::combined::{CombinedDiffFileEntry, CombinedDiffIndex};
use super::header::{DiffCrossDir, DiffCrossState, RediffGenerationGate, RediffStrategy};
use super::image_view::ImageDiffViewState;
use super::merge_3pane::{
    DockCollapseSnapshot, MERGE_FOOTER_HEIGHT_PX, MERGE_PANE_MIN_W_PX, MERGE_TRANSFER_RIBBON_W_PX,
    auto_stage_args_for_resolved, merge_transfer_ribbon,
};
use super::ribbons::{
    BezierRibbon, CENTER_BEZIER_WIDTH_PX, CENTER_COLUMN_WIDTH_PX, CHECKBOX_SLOT_WIDTH_PX,
    DiffRulerKind, HUNK_REVERT_ANIM_MS, HunkRevertAnim, LEFT_LN_WIDTH_PX, RIGHT_LN_WIDTH_PX,
    RULER_TRACK_WIDTH_PX, layout_diff_ruler_marks,
};

#[test]
fn diff_cross_double_press_guard() {
    let mut cross = DiffCrossState::new();
    let t0 = Instant::now();
    // First press arms without crossing.
    assert!(!cross.try_cross(DiffCrossDir::Next, t0));
    assert_eq!(cross.active_hint(t0 + Duration::from_millis(200)), Some(DiffCrossDir::Next));
    // Timeout (> 1.8s) disarms and does NOT cross.
    let t_timeout = t0 + Duration::from_millis(2_000);
    assert!(!cross.try_cross(DiffCrossDir::Next, t_timeout));
    // Double press within 500ms crosses to next file and resets state.
    let t_confirm = t_timeout + Duration::from_millis(500);
    assert!(cross.try_cross(DiffCrossDir::Next, t_confirm));
    assert_eq!(cross.active_hint(t_confirm), None);
}

#[test]
fn sync_vs_async_rediff_threshold() {
    assert_eq!(RediffStrategy::for_line_count(2_999), RediffStrategy::SyncInPlace);
    assert_eq!(RediffStrategy::for_line_count(3_000), RediffStrategy::SyncInPlace);
    assert_eq!(RediffStrategy::for_line_count(3_001), RediffStrategy::AsyncHeavyRead);

    let mut gate = RediffGenerationGate::default();
    let g1 = gate.next_generation();
    let g2 = gate.next_generation();
    assert!(!gate.accept(g1));
    assert!(gate.accept(g2));
}

#[test]
fn center_column_108px_and_dual_lane_ruler_bounds() {
    assert_eq!(
        LEFT_LN_WIDTH_PX + CENTER_BEZIER_WIDTH_PX + RIGHT_LN_WIDTH_PX + CHECKBOX_SLOT_WIDTH_PX,
        108.0
    );
    assert_eq!(CENTER_COLUMN_WIDTH_PX, 108.0);
    let ribbon = BezierRibbon::new(36.0, 18.0, 10.0, 40.0, 20.0, 60.0);
    assert_eq!(ribbon.top_point(0.0), (36.0, 10.0));
    assert_eq!(ribbon.top_point(1.0), (54.0, 20.0));
    assert_eq!(ribbon.bottom_point(0.5).0, 45.0);

    let anim = HunkRevertAnim {
        hunk_id: 7,
        started_ms: 100.0,
    };
    let (mid, running) = anim.sample(100.0 + HUNK_REVERT_ANIM_MS * 0.5);
    assert!(running && (mid - 0.5).abs() < 0.01);
    let (end, done) = anim.sample(100.0 + HUNK_REVERT_ANIM_MS);
    assert!(!done && end == 0.0);

    let rects = layout_diff_ruler_marks(
        &[
            (0, DiffRulerKind::Deleted),
            (10, DiffRulerKind::Conflict),
            (25, DiffRulerKind::Added),
            (49, DiffRulerKind::Modified),
        ],
        50,
        200.0,
    );
    assert_eq!(rects.len(), 4);
    for rect in rects {
        assert!(rect.x_px >= 0.0 && rect.x_px + rect.w_px <= RULER_TRACK_WIDTH_PX);
    }
}

#[test]
fn combined_diff_prefix_sum_and_dock_collapse_restore() {
    let entries: Vec<CombinedDiffFileEntry> = (0..100)
        .map(|i| CombinedDiffFileEntry {
            path: format!("src/f{i}.rs"),
            body_row_count: 10,
            collapsed: false,
            checked: true,
        })
        .collect();
    let mut index = CombinedDiffIndex::new(entries);
    assert_eq!(index.total_rows(), 100 * 11);
    assert_eq!(index.sticky_file_at(15).unwrap().0, 1);
    assert!(index.toggle_collapse(0));
    assert_eq!(index.total_rows(), 100 * 11 - 10);
    assert_eq!(index.sticky_file_at(1).unwrap().0, 1);

    let saved = DockCollapseSnapshot::capture(true, false, true);
    assert_eq!(DockCollapseSnapshot::collapsed_for_merge(), (false, false, false));
    assert_eq!(saved.restore(), (true, false, true));
    assert_eq!(MERGE_PANE_MIN_W_PX, 240.0);
    assert_eq!(MERGE_TRANSFER_RIBBON_W_PX, 48.0);
    assert_eq!(MERGE_FOOTER_HEIGHT_PX, 44.0);
    assert_eq!(merge_transfer_ribbon(0.0, 0.0, 20.0, 5.0, 25.0).x1, 48.0);
    assert_eq!(auto_stage_args_for_resolved("a.rs"), vec!["add", "--", "a.rs"]);

    let mut img = ImageDiffViewState::default();
    img.set_split(2.0);
    assert_eq!(img.mode, kode_git::ImageDiffMode::Split(1.0));
    img.set_onion_skin(-0.5);
    assert_eq!(img.mode, kode_git::ImageDiffMode::OnionSkin(0.0));
}

#[test]
fn side_by_side_1280px_toolbar_budgets_never_overflow_or_drop_filename() {
    use super::viewport::{ToolbarBudgetInput, toolbar_path_max_chars, truncate_path_tail};

    for left_visible in [false, true] {
        for right_visible in [false, true] {
            let max_chars = toolbar_path_max_chars(ToolbarBudgetInput {
                viewport_width: 1280.0,
                left_visible,
                right_visible,
                is_commit_diff: false,
                allows_stage: true,
                allows_revert: true,
            });
            assert!(
                (8..=26).contains(&max_chars),
                "unexpected 1280px toolbar budget {max_chars} (L={left_visible}, R={right_visible})"
            );
            let truncated = truncate_path_tail(
                "crates/very_long_module_name/src/nested/handler.rs",
                max_chars,
            );
            assert!(
                truncated.chars().count() <= max_chars,
                "truncated path exceeded budget: {truncated}"
            );
            assert!(!truncated.is_empty());
        }
    }
}

#[test]
fn diff_connector_ribbon_matches_1px_divider_width() {
    use super::ribbons::{CONNECTOR_WIDTH_PX, connector_ribbon_override};
    use crate::workbench_app::chrome::tokens::SPLITTER_LINE_PX;

    assert_eq!(CONNECTOR_WIDTH_PX, SPLITTER_LINE_PX);
    assert_eq!(SPLITTER_LINE_PX, 1.0);
    let ov = connector_ribbon_override(22.0)
        .unwrap_or_else(|| panic!("expected valid 1px connector layout override"));
    assert_eq!(ov.width_px(), 1.0);
    assert_eq!(ov.height_px(), 22.0);
}
