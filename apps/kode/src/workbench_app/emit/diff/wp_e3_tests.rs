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
fn diff_connector_ribbon_is_wide_bezier_column_with_curved_hunk_spans() {
    use super::ribbons::{
        CONNECTOR_WIDTH_PX, build_hunk_ribbon_commands, connector_ribbon_override,
        hunk_bezier_ribbon,
    };
    use kode_git::ConnectorKind;
    use kpui::types::{Color, VectorCommand};

    const { assert!(CONNECTOR_WIDTH_PX >= 20.0 && CONNECTOR_WIDTH_PX <= 24.0) };
    let ov = connector_ribbon_override(22.0)
        .unwrap_or_else(|| panic!("expected valid 24px connector layout override"));
    assert_eq!(ov.width_px(), CONNECTOR_WIDTH_PX);
    assert_eq!(ov.height_px(), 22.0);

    // Added hunk pinches on the left edge and fans smoothly out to full height on the right.
    let add_ribbon = hunk_bezier_ribbon(ConnectorKind::Added, 3, 22.0);
    assert!(add_ribbon.left_bottom - add_ribbon.left_top <= 4.0);
    assert_eq!(add_ribbon.right_bottom - add_ribbon.right_top, 66.0);
    // Removed hunk mirrors the funnel from full left height to a pinched right tick.
    let del_ribbon = hunk_bezier_ribbon(ConnectorKind::Removed, 2, 22.0);
    assert_eq!(del_ribbon.left_bottom - del_ribbon.left_top, 44.0);
    assert!(del_ribbon.right_bottom - del_ribbon.right_top <= 4.0);

    let cmds = build_hunk_ribbon_commands(ConnectorKind::Added, 0, 1, 22.0, Color::WHITE);
    assert!(
        cmds.iter().any(|c| matches!(c, VectorCommand::FillPolygon { points, .. } if points.len() >= 6)),
        "expected smooth filled Bezier polygon for Added hunk"
    );
    assert!(
        cmds.iter().any(|c| matches!(c, VectorCommand::StrokePolyline { .. })),
        "expected crisp border stroke along Bezier curve"
    );
}

#[test]
fn diff_vector_widgets_and_ruler_bucketing_avoid_truncation_and_unicode_checkboxes() {
    use super::gutter_widgets::{
        build_checkbox_commands, build_double_chevron_commands, build_fold_arrow_commands,
        build_word_wrap_commands, strip_fold_unicode_prefix,
    };
    use super::ribbons::{bucket_ruler_rects, layout_diff_ruler_marks};
    use kpui::types::{Color, VectorCommand};

    // Vector checkbox emits filled rect + checkmark when checked, 4 closed FillRect edges when unchecked.
    let checked = build_checkbox_commands(true, Color::WHITE, Color::WHITE, Color::WHITE);
    assert!(checked.iter().any(|c| matches!(c, VectorCommand::FillRect { .. })));
    assert!(checked.iter().any(|c| matches!(c, VectorCommand::StrokePolyline { .. })));
    let unchecked = build_checkbox_commands(false, Color::WHITE, Color::WHITE, Color::WHITE);
    assert_eq!(unchecked.len(), 4);
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for cmd in &unchecked {
        match cmd {
            VectorCommand::FillRect { rect, .. } => {
                min_x = min_x.min(rect.origin.x.0);
                max_x = max_x.max(rect.origin.x.0 + rect.size.width.0);
                min_y = min_y.min(rect.origin.y.0);
                max_y = max_y.max(rect.origin.y.0 + rect.size.height.0);
            }
            other => panic!("expected axis-aligned FillRect edge, got {other:?}"),
        }
    }
    assert!(min_x >= 0.0 && max_x <= 18.0 && min_y >= 0.0 && max_y <= 22.0);
    assert!((max_x - min_x - 12.0).abs() < 0.01 && (max_y - min_y - 12.0).abs() < 0.01);

    // Interactive >> / << arrows, word-wrap glyph, and fold double-arrow all produce vector cmds.
    let revert = build_double_chevron_commands(true, 11.0, 18.0, Color::WHITE);
    let stage = build_double_chevron_commands(false, 11.0, 18.0, Color::WHITE);
    assert_eq!(revert.len(), 2);
    assert_eq!(stage.len(), 2);
    assert!(revert.iter().all(|c| matches!(c, VectorCommand::FillPolygon { .. })));
    assert!(stage.iter().all(|c| matches!(c, VectorCommand::FillPolygon { .. })));
    assert!(build_word_wrap_commands(Color::WHITE).len() >= 3);
    assert_eq!(build_fold_arrow_commands(Color::WHITE).len(), 3);
    assert_eq!(strip_fold_unicode_prefix("↕ 42 unchanged lines"), "42 unchanged lines");
    assert_eq!(strip_fold_unicode_prefix("42 unchanged lines"), "42 unchanged lines");

    // Ensure no raw Unicode checkbox glyphs remain in the diff row emitters.
    let panes_src = include_str!("panes.rs");
    let unified_src = include_str!("unified.rs");
    assert!(!panes_src.contains('☑') && !panes_src.contains('☐'));
    assert!(!unified_src.contains('☑') && !unified_src.contains('☐'));

    // Overview ruler bucketing preserves changes near the end of a 10,000-row diff (no .take(64)).
    let marks: Vec<(usize, DiffRulerKind)> = (0..300)
        .map(|i| (i * 33, if i % 2 == 0 { DiffRulerKind::Added } else { DiffRulerKind::Deleted }))
        .collect();
    let rects = layout_diff_ruler_marks(&marks, 10_000, 600.0);
    let bucketed = bucket_ruler_rects(&rects, 64);
    assert!(bucketed.len() <= 128);
    let max_bottom = bucketed
        .iter()
        .map(|r| r.y_px + r.h_px)
        .fold(0.0_f32, f32::max);
    assert!(
        max_bottom > 560.0,
        "expected tail ruler marks near bottom of 600px track, got max_bottom={max_bottom}"
    );
}

#[test]
fn single_toolbar_consolidation_removes_row2_header_for_commit_diff() {
    let diff_src = include_str!("../diff.rs");
    let toolbar_src = include_str!("toolbar.rs");
    assert!(
        !diff_src.contains("emit_row2_header") && !toolbar_src.contains("emit_row2_header"),
        "commit diff must consolidate into one compact toolbar without emit_row2_header"
    );
    assert!(
        toolbar_src.contains("emit_word_wrap_button"),
        "word wrap toggle must use the vector icon button instead of a text chip"
    );
}

#[test]
fn hunk_arrows_use_local_offset_and_target_only_active_hunk_row() {
    use super::panes::active_hunk_first_row;
    use kode_buffer::DocumentRevision;
    use kode_git::{DiffCompareMode, DiffDocument, DiffSnapshot, DiffWhitespacePolicy, RepositoryRevision};

    let widgets_src = include_str!("gutter_widgets.rs");
    assert!(
        widgets_src.contains("LocalOffset::apply_box"),
        "hunk arrow buttons must use LocalOffset::apply_box to stay parent-relative and clipped"
    );
    assert!(
        !widgets_src.contains("Anchored::apply_box"),
        "hunk arrow buttons must never use OVERLAY_OFFSET (Anchored::apply_box)"
    );

    let old = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\n";
    let new = "A\nb\nc\nd\ne\nf\ng\nh\ni\nj\nK\n";
    let snap = DiffSnapshot::compute(old, new, RepositoryRevision::new(1), DocumentRevision::new(1))
        .unwrap_or_else(|e| panic!("diff failed: {e}"));
    let doc = DiffDocument::from_snapshot(
        1,
        "hunks.rs".to_owned(),
        DiffCompareMode::IndexVsWorktree,
        snap,
        DiffWhitespacePolicy::Exact,
    );
    let rows = doc.visible_rows();
    let expected = doc.hunk_row_positions();
    assert_eq!(expected.len(), 2, "fixture should contain two distinct hunks");
    assert_eq!(active_hunk_first_row(&rows, 0), Some(expected[0].1));
    assert_eq!(active_hunk_first_row(&rows, 1), Some(expected[1].1));
    assert_eq!(active_hunk_first_row(&rows, 2), None);
}

#[test]
fn runtime_diff_hunk_arrows_commit_local_offset_only_on_active_hunk() {
    use kode_git::{DiffCompareMode, DiffViewLayout};
    use kpui::prelude::{HeadlessHost, LocalNodeKey, NodeKey, Px, Size, WindowId};
    use std::num::NonZeroU32;

    let dir = std::env::temp_dir().join(format!("kode_diff_arrows_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(&dir).args(args).output()
            .unwrap_or_else(|e| panic!("git {args:?} failed: {e}"));
        assert!(out.status.success(), "git {args:?} stderr: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "t@t.local"]);
    git(&["config", "user.name", "t"]);
    std::fs::write(dir.join("a.rs"), "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\n").unwrap_or_else(|e| panic!("{e}"));
    git(&["add", "a.rs"]);
    git(&["commit", "-m", "init"]);
    std::fs::write(dir.join("a.rs"), "A\nb\nc\nd\ne\nf\ng\nh\ni\nj\nK\n").unwrap_or_else(|e| panic!("{e}"));

    let host = HeadlessHost::new(Size::new(Px(1280.0), Px(820.0)));
    let window = WindowId::new(1, NonZeroU32::new(1).unwrap_or(NonZeroU32::MIN));
    let mut session = crate::fixture::create_workbench_runtime(&kode_core::WorkbenchSettings::new(), host, &dir, window)
        .unwrap_or_else(|e| panic!("session init failed: {e}"));
    let (hunk0_row_id, hunk1_row_id) = {
        let st = session.runtime.state().unwrap_or_else(|e| panic!("{e}"));
        let mut c = st.0.controller.borrow_mut();
        c.git_log_mut().open_diff_path("a.rs", DiffCompareMode::IndexVsWorktree)
            .unwrap_or_else(|e| panic!("open diff failed: {e}"));
        c.git_log_mut().set_diff_layout(DiffViewLayout::SideBySide);
        c.sync_diff_active();
        let proj = c.git_log().diff_projection().unwrap_or_else(|| panic!("missing diff projection"));
        let r0 = super::panes::active_hunk_first_row(&proj.rows, 0).unwrap_or_else(|| panic!("missing hunk 0"));
        let r1 = super::panes::active_hunk_first_row(&proj.rows, 1).unwrap_or_else(|| panic!("missing hunk 1"));
        (proj.rows[r0].id().raw(), proj.rows[r1].id().raw())
    };
    let _ = session.runtime.rebuild_frame().unwrap_or_else(|e| panic!("{e}"));

    let body = NodeKey::from_str("kode/diff/root").child(4).child(20);
    let active_gutter = body.child(hunk0_row_id).child(2);
    let inactive_gutter = body.child(hunk1_row_id).child(2);
    let kernel = session.runtime.kernel();
    let slots = kernel.committed_scope_slots(session.scopes.editor).unwrap_or_default();

    let revert_btn = active_gutter.child(2);
    let stage_btn = active_gutter.child(3);
    let inactive_revert_btn = inactive_gutter.child(2);
    let inactive_stage_btn = inactive_gutter.child(3);
    for btn in [revert_btn, stage_btn, inactive_revert_btn, inactive_stage_btn] {
        let ov = kernel.committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(btn))
            .unwrap_or_else(|| panic!("expected LocalOffset on gutter control {btn:?}"));
        assert!(ov.has_local_offset() && !ov.is_overlay(), "gutter control must use LOCAL_OFFSET, not OVERLAY_OFFSET");
        assert!((0.0..=108.0).contains(&ov.offset_x_px()));
        assert!((0.0..=22.0).contains(&ov.offset_y_px()));
    }
    assert!(slots.iter().any(|s| s.key == inactive_stage_btn), "every changed hunk must emit its staging checkbox");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wave21_dual_ln_center_gutter_and_lock_icon_geometry() {
    use super::center_gutter::{
        ARROW_SLOT_X_PX, CHECKBOX_SLOT_X_PX, LEFT_LN_X_PX, RIGHT_LN_X_PX,
        build_center_band_commands, detect_line_endings, subheader_hairline_commands,
    };
    use super::gutter_widgets::build_lock_commands;
    use kode_buffer::DocumentRevision;
    use kode_git::{
        ConnectorKind, DiffCompareMode, DiffDocument, DiffSnapshot, DiffWhitespacePolicy,
        RepositoryRevision,
    };
    use kpui::types::{Color, VectorCommand};

    const { assert!(LEFT_LN_X_PX < ARROW_SLOT_X_PX) };
    const { assert!(ARROW_SLOT_X_PX + 18.0 <= RIGHT_LN_X_PX) };
    const { assert!(RIGHT_LN_X_PX + 36.0 <= CHECKBOX_SLOT_X_PX) };
    const { assert!((CHECKBOX_SLOT_X_PX + 18.0 - 108.0).abs() < f32::EPSILON) };

    let colors = crate::workbench_app::theme::UiTheme::Dark.colors();
    let eq = build_center_band_commands(None, 22.0, colors);
    assert!(!eq.is_empty() && eq.iter().all(|c| matches!(c, VectorCommand::Line { .. })));

    let add = build_center_band_commands(Some((ConnectorKind::Added, 0, 1)), 22.0, colors);
    assert!(add.iter().any(|c| matches!(c, VectorCommand::FillPolygon { .. })));
    assert!(add.iter().filter(|c| matches!(c, VectorCommand::Line { .. })).count() >= 2);

    let rem = build_center_band_commands(Some((ConnectorKind::Removed, 0, 1)), 22.0, colors);
    assert!(rem.iter().any(|c| matches!(c, VectorCommand::FillPolygon { .. })));

    let mod_cmds = build_center_band_commands(Some((ConnectorKind::Modified, 0, 2)), 22.0, colors);
    assert!(mod_cmds.iter().any(|c| matches!(c, VectorCommand::FillPolygon { .. })));

    assert_eq!(build_lock_commands(Color::WHITE).len(), 6);
    assert_eq!(subheader_hairline_commands(24.0, colors.divider).len(), 1);

    let lf_snap = DiffSnapshot::compute(
        "let x = 1;\n",
        "let x = 1;\n",
        RepositoryRevision::new(1),
        DocumentRevision::new(1),
    )
    .unwrap_or_else(|e| panic!("lf diff failed: {e}"));
    let lf_doc = DiffDocument::from_snapshot(
        1,
        "lf.rs".to_owned(),
        DiffCompareMode::IndexVsWorktree,
        lf_snap,
        DiffWhitespacePolicy::Exact,
    );
    assert_eq!(detect_line_endings(&lf_doc.visible_rows()), ("LF", "LF"));

    let crlf_snap = DiffSnapshot::compute(
        "a\n",
        "a\r\n",
        RepositoryRevision::new(1),
        DocumentRevision::new(2),
    )
    .unwrap_or_else(|e| panic!("crlf diff failed: {e}"));
    let crlf_doc = DiffDocument::from_snapshot(
        2,
        "crlf.rs".to_owned(),
        DiffCompareMode::IndexVsWorktree,
        crlf_snap,
        DiffWhitespacePolicy::Exact,
    );
    // Note: diff engine may normalize CRLF to LF or preserve `\r`; assert valid badge pair.
    let (l_eol, r_eol) = detect_line_endings(&crlf_doc.visible_rows());
    assert!(matches!(l_eol, "LF" | "CRLF") && matches!(r_eol, "LF" | "CRLF"));
}

#[test]
fn non_commit_diff_subheader_displays_right_pane_filename() {
    use super::toolbar::subheader_right_detail;
    use crate::workbench_app::controller::DiffViewData;

    let sample_diff = |is_commit_diff: bool, right_badge: &str| DiffViewData {
        path: "tests/visual/wave26_plugins_and_pillars_probe.ps1".to_owned(),
        left_badge: "Index".to_owned(),
        right_badge: right_badge.to_owned(),
        left_header: "Index".to_owned(),
        right_header: "Worktree".to_owned(),
        layout: kode_git::DiffViewLayout::SideBySide,
        ignore_whitespace: false,
        allows_stage: !is_commit_diff,
        allows_revert: !is_commit_diff,
        is_commit_diff,
        added_lines: 0,
        removed_lines: 0,
        hunk_count: 0,
        active_hunk: 0,
        file_index: 0,
        file_count: 1,
        scroll_row: 0,
        scroll_col: 0,
        word_wrap: false,
        total_rows: 0,
        summary_notice: None,
        rows: Vec::new(),
        connectors: Vec::new(),
        left_image_bytes: None,
        right_image_bytes: None,
        conflict_base_text: None,
        conflict_current_text: None,
        conflict_incoming_text: None,
        merge_session: None,
        selected_lines: std::collections::BTreeSet::new(),
        selected_line_count: 0,
        can_stage_lines: false,
        can_unstage_lines: false,
        can_revert_lines: false,
    };

    let wt = sample_diff(false, "Worktree");
    assert_eq!(
        subheader_right_detail(&wt, "…ins_and_pillars_probe.ps1"),
        Some("…ins_and_pillars_probe.ps1")
    );
    assert_eq!(subheader_right_detail(&wt, ""), None);

    let commit = sample_diff(true, "abc1234");
    assert_eq!(
        subheader_right_detail(&commit, "…ins_and_pillars_probe.ps1"),
        Some("abc1234")
    );
    let commit_empty = sample_diff(true, "");
    assert_eq!(subheader_right_detail(&commit_empty, "…short.ps1"), None);
}
