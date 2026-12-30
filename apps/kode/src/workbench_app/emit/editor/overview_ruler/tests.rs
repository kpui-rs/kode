// @author kongweiguang
#![cfg(test)]
#![deny(unsafe_code)]

//! Unit tests for the editor right-edge `OverviewRuler` geometry, bucketing, and emission.

use std::collections::BTreeMap;

use super::*;
use crate::workbench_app::emit::editor::gutter_bars::GitHunkInfo;
use crate::workbench_app::theme::UiTheme;

fn diag(line: u64, is_error: bool) -> ProblemItemView {
    ProblemItemView {
        path: "big.rs".to_owned(),
        line,
        column: 1,
        message: "msg".to_owned(),
        is_error,
        severity: if is_error {
            crate::workbench_app::lsp::sync::DiagnosticSeverityKind::Error
        } else {
            crate::workbench_app::lsp::sync::DiagnosticSeverityKind::Warning
        },
        source: None,
        code: None,
    }
}

fn test_route() -> Route<u64> {
    let mut registry = kpui::kernel::Registry::new();
    let domain = registry
        .domain(
            kpui::kernel::ValueState(0_u64),
            (|_: &mut kpui::kernel::ValueState<u64>, _: u64, _: &mut kpui::kernel::Tx| Ok(()))
                as kpui::kernel::Reducer<kpui::kernel::ValueState<u64>, u64>,
        )
        .unwrap_or_else(|e| panic!("domain: {e:?}"));
    registry
        .route(domain.mailbox(), |v: u64| v)
        .unwrap_or_else(|e| panic!("route: {e:?}"))
}

#[test]
fn marker_positions_are_monotonic_and_bounded() {
    let y0 = marker_top_px(1, 100, 202.0);
    let y1 = marker_top_px(51, 100, 202.0);
    let y2 = marker_top_px(100, 100, 202.0);
    assert_eq!(y0, 0.0);
    assert!(y0 < y1 && y1 < y2);
    assert!(y2 <= 200.0);
    assert_eq!(marker_top_px(0, 100, 202.0), 0.0);
    assert_eq!(marker_top_px(10, 0, 202.0), 0.0);
    assert_eq!(marker_top_px(10, 100, f32::NAN), 0.0);
}

#[test]
fn short_two_line_modified_file_emits_crisp_bounded_stripe_at_top_origin() {
    let mut statuses = BTreeMap::new();
    statuses.insert(1_u64, GitLineStatus::Modified);
    let hunk = GitHunkInfo {
        start_line: 1,
        end_line: 1,
        status: GitLineStatus::Modified,
        removed_lines: vec!["pub fn alpha() -> i32 { 1 }".to_owned()],
        added_lines: vec!["pub fn alpha() -> i32 { 99 }".to_owned()],
    };
    let snap = GitGutterSnapshot::new(1, 1, statuses).with_hunks(vec![hunk]);
    let input = EditorOverviewInput {
        total_lines: 2,
        visible_rows: 40,
        total_display_rows: 2,
        track_height_px: 800.0,
        diagnostics: &[],
        find_active: false,
        find_match_lines: &[],
        git_gutter: Some(&snap),
    };
    let route = test_route();
    let dark = UiTheme::Dark.colors();
    let ruler = build_editor_overview_ruler(&input, dark, route)
        .unwrap_or_else(|| panic!("expected overview ruler for modified 2-line file"));

    assert_eq!(ruler.width_px(), OVERVIEW_MARK_WIDTH_PX);
    assert!(ruler.width_px() <= 4.0);
    let marks = ruler.marks();
    assert_eq!(marks.len(), 1);
    let geom = ruler
        .compute_mark_geometry(&marks[0], 800.0)
        .unwrap_or_else(|| panic!("expected valid mark geometry"));
    assert_eq!(geom.y_px(), 0.0);
    assert!(
        geom.height_px() >= MIN_EDITOR_OVERVIEW_MARK_H_PX
            && geom.height_px() <= MAX_OVERVIEW_LINE_SLOT_H_PX,
        "2-line file single-line mark height {} must stay crisp and bounded",
        geom.height_px()
    );

    // Even when visible_rows is artificially tiny (2 rows in an 800px track), height stays capped.
    let tight_input = EditorOverviewInput {
        visible_rows: 2,
        ..input
    };
    let tight_ruler = build_editor_overview_ruler(&tight_input, dark, route)
        .unwrap_or_else(|| panic!("expected tight ruler"));
    let tight_geom = tight_ruler
        .compute_mark_geometry(&tight_ruler.marks()[0], 800.0)
        .unwrap_or_else(|| panic!("expected tight geom"));
    assert_eq!(tight_geom.y_px(), 0.0);
    assert!(
        tight_geom.height_px() <= MAX_OVERVIEW_LINE_SLOT_H_PX,
        "tight viewport single-line mark height {} must remain capped",
        tight_geom.height_px()
    );

    // Diagnostic point marker on a 2-line file renders strictly as a 3px point tick.
    let err_diags = vec![diag(1, true)];
    let diag_input = EditorOverviewInput {
        diagnostics: &err_diags,
        git_gutter: None,
        ..input
    };
    let diag_ruler = build_editor_overview_ruler(&diag_input, dark, route)
        .unwrap_or_else(|| panic!("expected diagnostic ruler"));
    let diag_geom = diag_ruler
        .compute_mark_geometry(&diag_ruler.marks()[0], 800.0)
        .unwrap_or_else(|| panic!("expected diagnostic geom"));
    assert_eq!(diag_geom.y_px(), 0.0);
    assert_eq!(diag_geom.height_px(), MIN_EDITOR_OVERVIEW_MARK_H_PX);
}

#[test]
fn ten_thousand_line_file_keeps_markers_visible_and_crisp() {
    let mut statuses = BTreeMap::new();
    statuses.insert(5_000_u64, GitLineStatus::Modified);
    let hunk = GitHunkInfo {
        start_line: 5_000,
        end_line: 5_000,
        status: GitLineStatus::Modified,
        removed_lines: vec!["old".to_owned()],
        added_lines: vec!["new".to_owned()],
    };
    let snap = GitGutterSnapshot::new(1, 1, statuses).with_hunks(vec![hunk]);
    let input = EditorOverviewInput {
        total_lines: 10_000,
        visible_rows: 40,
        total_display_rows: 10_000,
        track_height_px: 800.0,
        diagnostics: &[],
        find_active: false,
        find_match_lines: &[],
        git_gutter: Some(&snap),
    };
    let route = test_route();
    let dark = UiTheme::Dark.colors();
    let ruler = build_editor_overview_ruler(&input, dark, route)
        .unwrap_or_else(|| panic!("expected ruler for 10k-line file"));
    assert_eq!(ruler.width_px(), OVERVIEW_MARK_WIDTH_PX);
    assert_eq!(ruler.marks().len(), 1);
    let geom = ruler
        .compute_mark_geometry(&ruler.marks()[0], 800.0)
        .unwrap_or_else(|| panic!("expected valid geom"));
    assert!(
        geom.height_px() >= 2.0,
        "10k-line file marker height {} must stay >= 2px",
        geom.height_px()
    );
    assert!(
        geom.y_px() > 380.0 && geom.y_px() < 420.0,
        "line 5000/10000 should sit near track midpoint, got y={}",
        geom.y_px()
    );
}

#[test]
fn perf_20000_marks_bucket_under_cap_with_priority_and_click_routing() {
    let total = 20_000_usize;
    let diags: Vec<ProblemItemView> = (1..=200).map(|i| diag(i * 100, i == 50)).collect();
    let finds: Vec<u64> = (1..=5_000).map(|i| i * 4).collect();
    let mut statuses = BTreeMap::new();
    for line in (1_u64..=20_000).step_by(10) {
        statuses.insert(line, GitLineStatus::Added);
    }
    let hunk = GitHunkInfo {
        start_line: 10,
        end_line: 20,
        status: GitLineStatus::Modified,
        removed_lines: vec!["old".to_owned()],
        added_lines: vec!["new".to_owned()],
    };
    let snap = GitGutterSnapshot::new(0, 0, statuses).with_hunks(vec![hunk]);
    let input = EditorOverviewInput {
        total_lines: total,
        visible_rows: 40,
        total_display_rows: total,
        track_height_px: 800.0,
        diagnostics: &diags,
        find_active: true,
        find_match_lines: &finds,
        git_gutter: Some(&snap),
    };
    let route = test_route();
    let dark = UiTheme::Dark.colors();
    let ruler = build_editor_overview_ruler(&input, dark, route)
        .unwrap_or_else(|| panic!("expected overview ruler"));
    assert!(ruler.marks().len() <= MAX_EDITOR_OVERVIEW_MARKS);
    assert_eq!(ruler.width_px(), OVERVIEW_MARK_WIDTH_PX);
    assert!(
        ruler
            .marks()
            .iter()
            .any(|m| m.color() == dark.err && m.action() == Some(route.bind(5_000))),
        "expected highest-priority red error mark to preserve jump target line 5000"
    );
    assert!(
        ruler.viewport().is_none(),
        "editor overview ruler must omit viewport thumb so only emit_scrollbar renders one thumb"
    );
}

#[test]
fn inactive_find_bar_hides_search_marks_and_clean_small_file_omits_ruler() {
    let finds = vec![5_u64, 15, 25];
    let route = test_route();
    let dark = UiTheme::Dark.colors();
    let inactive = EditorOverviewInput {
        total_lines: 30,
        visible_rows: 40,
        total_display_rows: 30,
        track_height_px: 600.0,
        diagnostics: &[],
        find_active: false,
        find_match_lines: &finds,
        git_gutter: None,
    };
    assert!(build_editor_overview_ruler(&inactive, dark, route).is_none());

    let active = EditorOverviewInput {
        find_active: true,
        ..inactive
    };
    let ruler = build_editor_overview_ruler(&active, dark, route)
        .unwrap_or_else(|| panic!("expected ruler when Find Bar is active"));
    assert_eq!(ruler.marks().len(), 3);
    assert!(
        ruler
            .marks()
            .iter()
            .all(|m| m.color() == SEARCH_MATCH_GOLD_DARK)
    );
    assert_eq!(ruler.marks()[1].action(), Some(route.bind(15)));
}

#[derive(Debug)]
struct GutterWakeHost {
    emit_wake: bool,
}

impl GutterWakeHost {
    const fn new() -> Self {
        Self { emit_wake: true }
    }
}

impl kpui::host::RuntimeHost for GutterWakeHost {
    fn viewport(&self) -> kpui::prelude::Size<kpui::prelude::Px> {
        kpui::prelude::Size::new(kpui::prelude::Px(1440.0), kpui::prelude::Px(900.0))
    }
    fn scale_factor(&self) -> kpui::prelude::ScaleFactor {
        kpui::prelude::ScaleFactor::STANDARD_1X
    }
    fn present(&mut self, _: &kpui::prelude::FramePlan) -> Result<(), kpui::host::HostError> {
        Ok(())
    }
    fn capabilities(&self) -> kpui::host::HostCapabilities {
        kpui::host::HostCapabilities::default()
    }
    fn next_event(&mut self) -> Result<Option<kpui::platform::PlatformEvent>, kpui::host::HostError> {
        if self.emit_wake {
            self.emit_wake = false;
            Ok(Some(kpui::platform::PlatformEvent::WakeRequested))
        } else {
            self.emit_wake = true;
            Ok(Some(kpui::platform::PlatformEvent::WindowDestroyed {
                window: kpui::prelude::WindowId::INVALID,
            }))
        }
    }
}

impl crate::fixture::host::HitTestHostExt for GutterWakeHost {}

fn init_temp_dir(label: &str) -> std::path::PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("{label}-{}-{nonce}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
    dir
}

fn init_modified_demo_repo() -> std::path::PathBuf {
    let dir = init_temp_dir("kode-w34-short");
    let run_git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&dir)
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(out.status.success(), "git {args:?} failed: {:?}", out.stderr);
    };
    run_git(&["init"]);
    run_git(&["config", "user.email", "test@example.com"]);
    run_git(&["config", "user.name", "Test"]);
    std::fs::write(dir.join("demo.rs"), "pub fn alpha() -> i32 { 1 }\n")
        .unwrap_or_else(|e| panic!("write base: {e}"));
    run_git(&["add", "demo.rs"]);
    run_git(&["commit", "-m", "init"]);
    std::fs::write(dir.join("demo.rs"), "pub fn alpha() -> i32 { 99 }\n")
        .unwrap_or_else(|e| panic!("write mod: {e}"));
    dir
}

fn find_track_quad(plan: &kpui::prelude::FramePlan) -> [f32; 4] {
    plan.quads()
        .iter()
        .find(|q| (q.bounds[2] - OVERVIEW_SCROLLBAR_WIDTH_PX).abs() <= 0.5 && q.bounds[3] >= 100.0)
        .map(|q| q.bounds)
        .unwrap_or_else(|| panic!("missing 14px unified track quad"))
}

#[test]
fn unified_editor_right_edge_emits_single_14px_track_and_single_thumb() {
    use kpui::prelude::{HeadlessHost, LocalNodeKey, Px, Size, WindowId};
    let dir = init_temp_dir("kode-w28-unified");
    let src: String = (1..=200).map(|i| format!("let line_{i} = {i};\n")).collect();
    std::fs::write(dir.join("long.rs"), src).unwrap_or_else(|e| panic!("write: {e}"));
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        HeadlessHost::new(Size::new(Px(1280.0), Px(820.0))),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("long.rs");
    session.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenFile(id)).unwrap_or_else(|e| panic!("{e}"));
    session.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::FocusEditor).unwrap_or_else(|e| panic!("{e}"));
    let surface = NodeKey::from_str("kode/editor/surface");
    let (sb_key, ruler_key) = (surface.child(30), surface.child(31));
    let slots = session.runtime.kernel().committed_scope_slots(session.scopes.editor).unwrap_or_else(|| panic!("missing editor slots"));
    assert!(slots.iter().any(|s| s.key == sb_key), "missing scrollbar track");
    assert!(slots.iter().any(|s| s.key == sb_key.child(1)), "missing single scrollbar thumb");
    assert!(slots.iter().any(|s| s.key == ruler_key), "missing unified 14px track");
    assert!(!slots.iter().any(|s| s.key == ruler_key.child(2).child(1)), "duplicate OverviewViewport thumb must not exist");
    let sb_ov = session.runtime.kernel().committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(sb_key)).unwrap_or_else(|| panic!("missing scrollbar override"));
    let r_ov = session.runtime.kernel().committed_layout_override(session.scopes.editor, LocalNodeKey::semantic(ruler_key)).unwrap_or_else(|| panic!("missing ruler override"));
    assert!((r_ov.width_px() - OVERVIEW_SCROLLBAR_WIDTH_PX).abs() <= 0.5, "track width {} != 14.0", r_ov.width_px());
    let track_q = find_track_quad(session.runtime.frame_plan());
    let sb_left = crate::theme::metrics::STRIPE_W + crate::theme::metrics::LEFT_DOCK + sb_ov.offset_x_px();
    assert!(sb_left >= track_q[0] - 2.0 && sb_left + sb_ov.width_px() <= track_q[0] + track_q[2] + 2.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn committed_short_modified_file_emits_right_aligned_4px_mark_without_center_shift() {
    use kpui::prelude::WindowId;
    use kpui::scene::CanvasPrimitive;
    let dir = init_modified_demo_repo();
    let mut session = crate::fixture::create_workbench_runtime_with_settings(
        &kode_core::WorkbenchSettings::new(),
        crate::workbench_app::shell_state::SettingsState::default(),
        GutterWakeHost::new(),
        &dir,
        WindowId::INVALID,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let doc_id = session.runtime.state().unwrap_or_else(|e| panic!("{e}")).0.paths.borrow_mut().intern("demo.rs");
    session.dispatch_message(crate::workbench_app::messages::WorkbenchMsg::OpenFile(doc_id)).unwrap_or_else(|e| panic!("{e}"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let _ = session.runtime.run_until_close();
        let ready = session
            .runtime
            .state()
            .unwrap_or_else(|e| panic!("{e}"))
            .0
            .shell
            .w6
            .git_gutter
            .as_ref()
            .is_some_and(|s| !s.hunks().is_empty());
        if ready {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for async git_gutter hunks after 10s"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = session.runtime.rebuild_frame();
    let track_q = find_track_quad(session.runtime.frame_plan());
    let rects: Vec<[f32; 4]> = session
        .runtime
        .frame_plan()
        .canvas_primitives()
        .iter()
        .filter_map(|p| match p {
            CanvasPrimitive::FillRect { rect, .. } => {
                Some([rect.origin.x.0, rect.origin.y.0, rect.size.width.0, rect.size.height.0])
            }
            _ => None,
        })
        .collect();
    let mark = rects
        .iter()
        .copied()
        .find(|r| r[2] <= OVERVIEW_MARK_WIDTH_PX + 0.5 && r[3] >= 2.0)
        .unwrap_or_else(|| panic!("missing crisp 4px overview mark FillRect; got {rects:?}"));
    assert!((mark[2] - OVERVIEW_MARK_WIDTH_PX).abs() <= 0.5, "mark width {} != 4px", mark[2]);
    assert!(mark[3] <= MAX_OVERVIEW_LINE_SLOT_H_PX + 0.5, "mark height {} exceeds cap", mark[3]);
    assert!((mark[1] - track_q[1]).abs() <= 2.0, "mark y={} != track top y={}", mark[1], track_q[1]);
    assert!(mark[0] >= track_q[0] + OVERVIEW_MARK_OFFSET_X_PX - 1.0, "mark x={} not right-aligned", mark[0]);
    let _ = std::fs::remove_dir_all(&dir);
}
